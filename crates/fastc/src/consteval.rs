//! Evaluation of `const` initializers (#163, since 1.4).
//!
//! A `const` initializer is evaluated by fastC, with the semantics of the
//! same operations in a function body, at the declared type's width: `+ -
//! *` and negation must not overflow (signed, and since 1.6 unsigned: RFC
//! 0033), nor signed `<<`, `/` and `%` must not divide by zero (nor,
//! signed, `MIN` by `-1`), and a shift count must be in `[0, width)`. A
//! body traps on these; a constant can't trap, so each is a compile-time
//! error ([`check_file`]). Unsigned `<<` wraps, `>>` of a negative value
//! is arithmetic, and a cast to an unsigned type wraps. (A
//! cast to a signed type the value doesn't fit is implementation-defined in
//! C; such a constant is not evaluated, and the C compiler decides.)
//!
//! The C backend then emits the folded value rather than the expression
//! ([`Table::eval`] via `Lower`), so the C compiler never evaluates fastC
//! arithmetic under C's rules (where `1 << 40` in `int`, or `65536 * 65536`,
//! is undefined).
//!
//! `usize` / `isize` constants are evaluated at 64 and at 32 bits (the
//! widths of the supported targets): an error at either width is an error,
//! and the value is folded only when both agree.

use std::collections::HashMap;

use crate::ast::{BinOp, ConstExpr, Item, PrimitiveType, TypeExpr, UnaryOp};
use crate::diag::CompileError;

/// An integer type, as constants see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    /// Width on a 64-bit target.
    pub bits: u32,
    pub signed: bool,
    /// `usize` / `isize`: 32 bits wide on a 32-bit target.
    pub size: bool,
}

impl Kind {
    const I32: Kind = Kind {
        bits: 32,
        signed: true,
        size: false,
    };
    const I64: Kind = Kind {
        bits: 64,
        signed: true,
        size: false,
    };

    /// The integer type `ty` names, if it is one.
    pub fn of(ty: &TypeExpr) -> Option<Kind> {
        let TypeExpr::Primitive(p) = ty else {
            return None;
        };
        let k = |bits, signed, size| Some(Kind { bits, signed, size });
        match p {
            PrimitiveType::I8 => k(8, true, false),
            PrimitiveType::I16 => k(16, true, false),
            PrimitiveType::I32 => k(32, true, false),
            PrimitiveType::I64 => k(64, true, false),
            PrimitiveType::U8 => k(8, false, false),
            PrimitiveType::U16 => k(16, false, false),
            PrimitiveType::U32 => k(32, false, false),
            PrimitiveType::U64 => k(64, false, false),
            PrimitiveType::Usize => k(64, false, true),
            PrimitiveType::Isize => k(64, true, true),
            _ => None,
        }
    }

    fn width(self, w32: bool) -> u32 {
        if self.size && w32 { 32 } else { self.bits }
    }

    fn min(self, w32: bool) -> i128 {
        if self.signed {
            -(1i128 << (self.width(w32) - 1))
        } else {
            0
        }
    }

    fn max(self, w32: bool) -> i128 {
        if self.signed {
            (1i128 << (self.width(w32) - 1)) - 1
        } else {
            (1i128 << self.width(w32)) - 1
        }
    }

    fn fits(self, v: i128, w32: bool) -> bool {
        v >= self.min(w32) && v <= self.max(w32)
    }

    /// `v` is a value of this type on 32- and 64-bit targets alike, so
    /// `cast` leaves it unchanged everywhere.
    pub fn holds(self, v: i128) -> bool {
        self.fits(v, true) && self.fits(v, false)
    }

    /// `v` reduced into this type, two's complement.
    fn wrap(self, v: i128, w32: bool) -> i128 {
        let m = 1i128 << self.width(w32);
        let r = v.rem_euclid(m);
        if self.signed && r > self.max(w32) {
            r - m
        } else {
            r
        }
    }

    fn name(self) -> String {
        if self.size {
            return if self.signed { "isize" } else { "usize" }.to_string();
        }
        format!("{}{}", if self.signed { "i" } else { "u" }, self.bits)
    }
}

/// The value of a constant expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    Int(i128),
    Bool(bool),
}

/// The type of a constant expression node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int(Kind),
    Bool,
}

/// Every `const` of a program, by qualified name (`m::X`), with the
/// module it is declared in (its initializer's names resolve there).
#[derive(Debug, Default, Clone)]
pub struct Table {
    consts: HashMap<String, (TypeExpr, ConstExpr, Vec<String>)>,
}

/// Why a constant can't be evaluated: an error, or something it doesn't
/// evaluate (floats, strings, an unknown name, a literal that doesn't fit
/// a 32-bit `usize`), which is left to the C compiler as before.
enum Stop {
    Error(String),
    Skip,
}

type R<T> = Result<T, Stop>;

fn err<T>(msg: impl Into<String>) -> R<T> {
    Err(Stop::Error(msg.into()))
}

impl Table {
    /// Collect every `const` in `items` (modules included).
    pub fn new(items: &[Item]) -> Table {
        let mut t = Table::default();
        t.collect(items, &mut Vec::new());
        t
    }

    fn collect(&mut self, items: &[Item], path: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Const(c) => {
                    let mut key = path.join("::");
                    if !key.is_empty() {
                        key.push_str("::");
                    }
                    key.push_str(&c.name);
                    self.consts
                        .insert(key, (c.ty.clone(), c.value.clone(), path.clone()));
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        self.collect(body, path);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }

    /// The constant `name` as referenced from module `path`: a qualified
    /// name directly, else the innermost enclosing module's.
    fn lookup(&self, name: &str, path: &[String]) -> Option<&(TypeExpr, ConstExpr, Vec<String>)> {
        if name.contains("::") {
            return self.consts.get(name);
        }
        (0..=path.len()).rev().find_map(|d| {
            let key = if d == 0 {
                name.to_string()
            } else {
                format!("{}::{}", path[..d].join("::"), name)
            };
            self.consts.get(&key)
        })
    }

    /// The value of `expr`, of declared type `ty`, written in module
    /// `path`, if it is an integer or `bool` constant fastC evaluates and
    /// the value is the same on every target. `Err` with a message when
    /// evaluating it overflows, divides by zero or shifts out of range.
    pub fn eval(
        &self,
        expr: &ConstExpr,
        ty: &TypeExpr,
        path: &[String],
    ) -> Result<Option<Value>, String> {
        let ty = match ty {
            TypeExpr::Primitive(PrimitiveType::Bool) => Ty::Bool,
            t => match Kind::of(t) {
                Some(k) => Ty::Int(k),
                None => return Ok(None),
            },
        };
        let mut values = Vec::new();
        for w32 in [false, true] {
            let ev = Eval {
                table: self,
                w32,
                depth: 0,
            };
            match ev.value(expr, Some(ty), path) {
                Ok(v) => values.push(v),
                Err(Stop::Error(m)) => {
                    let m = if w32 && !values.is_empty() {
                        format!("{} (on a target with a 32-bit `usize` / `isize`)", m)
                    } else {
                        m
                    };
                    return Err(m);
                }
                Err(Stop::Skip) => return Ok(None),
            }
        }
        Ok((values[0] == values[1]).then_some(values[0]))
    }

    /// The value of the constant named `name` (qualified), if fastC
    /// evaluates it. Errors count as no value.
    pub fn value_of(&self, name: &str) -> Option<Value> {
        let (ty, expr, path) = self.consts.get(name)?;
        self.eval(expr, ty, path).ok().flatten()
    }
}

struct Eval<'a> {
    table: &'a Table,
    w32: bool,
    depth: usize,
}

impl Eval<'_> {
    /// The type of a node where it says: a constant, a cast, a comparison
    /// or logical operator, or arithmetic over one of those.
    fn own(&self, e: &ConstExpr, path: &[String]) -> Option<Ty> {
        match e {
            ConstExpr::BoolLit(_) => Some(Ty::Bool),
            ConstExpr::Ident(n) => {
                let (ty, _, _) = self.table.lookup(n, path)?;
                match ty {
                    TypeExpr::Primitive(PrimitiveType::Bool) => Some(Ty::Bool),
                    t => Kind::of(t).map(Ty::Int),
                }
            }
            ConstExpr::Cast { ty, .. } => Kind::of(ty).map(Ty::Int),
            ConstExpr::Paren(inner) => self.own(inner, path),
            ConstExpr::Unary {
                op: UnaryOp::Not, ..
            } => Some(Ty::Bool),
            ConstExpr::Unary { operand, .. } => self.own(operand, path),
            ConstExpr::Binary { op, lhs, rhs } => match op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => Some(Ty::Bool),
                _ => self.own(lhs, path).or_else(|| self.own(rhs, path)),
            },
            _ => None,
        }
    }

    /// A literal-only expression is `i32` (as in a body), or `i64` when a
    /// literal in it doesn't fit `i32`.
    fn untyped(e: &ConstExpr) -> Kind {
        fn big(e: &ConstExpr) -> bool {
            match e {
                ConstExpr::IntLit(n) => *n > i32::MAX as i128 || *n < i32::MIN as i128,
                ConstExpr::Paren(i) | ConstExpr::Unary { operand: i, .. } => big(i),
                ConstExpr::Binary { lhs, rhs, .. } => big(lhs) || big(rhs),
                _ => false,
            }
        }
        if big(e) { Kind::I64 } else { Kind::I32 }
    }

    fn value(&self, e: &ConstExpr, ctx: Option<Ty>, path: &[String]) -> R<Value> {
        let ty = self
            .own(e, path)
            .or(ctx)
            .unwrap_or(Ty::Int(Self::untyped(e)));
        match ty {
            Ty::Bool => self.boolean(e, path).map(Value::Bool),
            Ty::Int(k) => self.int(e, k, path).map(Value::Int),
        }
    }

    fn boolean(&self, e: &ConstExpr, path: &[String]) -> R<bool> {
        match e {
            ConstExpr::BoolLit(b) => Ok(*b),
            ConstExpr::Paren(inner) => self.boolean(inner, path),
            ConstExpr::Ident(n) => match self.constant(n, path)? {
                Value::Bool(b) => Ok(b),
                Value::Int(_) => Err(Stop::Skip),
            },
            ConstExpr::Unary {
                op: UnaryOp::Not,
                operand,
            } => Ok(!self.boolean(operand, path)?),
            ConstExpr::Binary { op, lhs, rhs } => match op {
                // Short-circuit, as in a body.
                BinOp::And => Ok(self.boolean(lhs, path)? && self.boolean(rhs, path)?),
                BinOp::Or => Ok(self.boolean(lhs, path)? || self.boolean(rhs, path)?),
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let t = self
                        .own(lhs, path)
                        .or_else(|| self.own(rhs, path))
                        .unwrap_or_else(|| {
                            Ty::Int(Self::untyped(&ConstExpr::Binary {
                                op: *op,
                                lhs: lhs.clone(),
                                rhs: rhs.clone(),
                            }))
                        });
                    let (l, r) = (
                        self.value(lhs, Some(t), path)?,
                        self.value(rhs, Some(t), path)?,
                    );
                    Ok(match (l, r) {
                        (Value::Int(a), Value::Int(b)) => match op {
                            BinOp::Eq => a == b,
                            BinOp::Ne => a != b,
                            BinOp::Lt => a < b,
                            BinOp::Le => a <= b,
                            BinOp::Gt => a > b,
                            _ => a >= b,
                        },
                        (Value::Bool(a), Value::Bool(b)) => match op {
                            BinOp::Eq => a == b,
                            BinOp::Ne => a != b,
                            _ => return Err(Stop::Skip),
                        },
                        _ => return Err(Stop::Skip),
                    })
                }
                _ => Err(Stop::Skip),
            },
            _ => Err(Stop::Skip),
        }
    }

    /// The value of the constant `name`, at its declared type.
    fn constant(&self, name: &str, path: &[String]) -> R<Value> {
        if self.depth > 64 {
            return Err(Stop::Skip);
        }
        let (ty, expr, at) = self.table.lookup(name, path).ok_or(Stop::Skip)?;
        let ty = match ty {
            TypeExpr::Primitive(PrimitiveType::Bool) => Ty::Bool,
            t => Ty::Int(Kind::of(t).ok_or(Stop::Skip)?),
        };
        let inner = Eval {
            table: self.table,
            w32: self.w32,
            depth: self.depth + 1,
        };
        inner.value(expr, Some(ty), at).map_err(|s| match s {
            Stop::Error(m) => Stop::Error(format!("in `{}`: {}", name, m)),
            Stop::Skip => Stop::Skip,
        })
    }

    fn int(&self, e: &ConstExpr, k: Kind, path: &[String]) -> R<i128> {
        let w = self.w32;
        match e {
            ConstExpr::IntLit(n) => {
                if k.fits(*n, w) {
                    Ok(*n)
                } else if k.size && w && k.fits(*n, false) {
                    // Fits a 64-bit `usize` only: target-dependent.
                    Err(Stop::Skip)
                } else {
                    err(format!("the literal {} does not fit `{}`", n, k.name()))
                }
            }
            ConstExpr::Paren(inner) => self.int(inner, k, path),
            ConstExpr::Ident(n) => match self.constant(n, path)? {
                Value::Int(v) if k.fits(v, w) => Ok(v),
                _ => Err(Stop::Skip),
            },
            ConstExpr::Cast { expr, .. } => {
                let from = match self.own(expr, path) {
                    Some(Ty::Int(f)) => f,
                    Some(Ty::Bool) => return Err(Stop::Skip),
                    None => Self::untyped(expr),
                };
                let v = self.int(expr, from, path)?;
                // To an unsigned type: modulo 2^N. To a signed one that it
                // doesn't fit: implementation-defined in C, so not
                // evaluated (the C compiler decides, as before).
                if k.signed && !k.fits(v, w) {
                    return Err(Stop::Skip);
                }
                Ok(k.wrap(v, w))
            }
            ConstExpr::Unary { op, operand } => match op {
                // `-N` for the literal `N`: `-2147483648` is an `i32`.
                UnaryOp::Neg if matches!(**operand, ConstExpr::IntLit(_)) => {
                    let ConstExpr::IntLit(n) = **operand else {
                        unreachable!()
                    };
                    let v = -n;
                    if k.fits(v, w) {
                        Ok(v)
                    } else {
                        err(format!("the literal {} does not fit `{}`", v, k.name()))
                    }
                }
                UnaryOp::Neg => {
                    let v = self.int(operand, k, path)?;
                    // Signed `-MIN`, and unsigned `-x` for any `x` but 0
                    // (RFC 0033), don't fit.
                    if (k.signed && v == k.min(w)) || (!k.signed && v != 0) {
                        return err(format!("`-({})` overflows `{}`", v, k.name()));
                    }
                    Ok(-v)
                }
                UnaryOp::BitNot => {
                    let v = self.int(operand, k, path)?;
                    Ok(k.wrap(!v, w))
                }
                UnaryOp::Not => Err(Stop::Skip),
            },
            ConstExpr::Binary { op, lhs, rhs } => {
                let l = self.int(lhs, k, path)?;
                let r = self.int(rhs, k, path)?;
                self.binary(*op, l, r, k)
            }
            _ => Err(Stop::Skip),
        }
    }

    fn binary(&self, op: BinOp, l: i128, r: i128, k: Kind) -> R<i128> {
        let w = self.w32;
        let name = k.name();
        let sym = match op {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            _ => "",
        };
        let overflow = || err(format!("`{} {} {}` overflows `{}`", l, sym, r, name));
        // Unsigned too, since 1.6 (RFC 0033).
        let arith = |v: Option<i128>| -> R<i128> {
            let v = v.ok_or(Stop::Skip)?;
            if k.fits(v, w) { Ok(v) } else { overflow() }
        };
        match op {
            BinOp::Add => arith(l.checked_add(r)),
            BinOp::Sub => arith(l.checked_sub(r)),
            BinOp::Mul => arith(l.checked_mul(r)),
            BinOp::Div | BinOp::Rem => {
                if r == 0 {
                    return err(format!("`{} {} 0` divides by zero", l, sym));
                }
                if k.signed && l == k.min(w) && r == -1 {
                    return overflow();
                }
                Ok(if op == BinOp::Div { l / r } else { l % r })
            }
            BinOp::Shl | BinOp::Shr => {
                let width = k.width(w) as i128;
                if r < 0 || r >= width {
                    return err(format!(
                        "the shift count {} is outside 0..{} for `{}`",
                        r, width, name
                    ));
                }
                if op == BinOp::Shr {
                    // Arithmetic for a negative signed value.
                    return Ok(l >> r);
                }
                let v = l << r;
                if k.signed && !k.fits(v, w) {
                    return overflow();
                }
                Ok(k.wrap(v, w))
            }
            BinOp::BitAnd => Ok(l & r),
            BinOp::BitOr => Ok(l | r),
            BinOp::BitXor => Ok(l ^ r),
            _ => Err(Stop::Skip),
        }
    }
}

/// Reject every integer or `bool` constant whose evaluation overflows,
/// divides by zero or shifts out of range (#163).
pub fn check_file(file: &crate::ast::File, source: &str) -> Result<(), CompileError> {
    let table = Table::new(&file.items);
    let mut errors = Vec::new();
    check_items(&file.items, &table, &mut Vec::new(), source, &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

fn check_items(
    items: &[Item],
    table: &Table,
    path: &mut Vec<String>,
    source: &str,
    errors: &mut Vec<CompileError>,
) {
    for item in items {
        match item {
            Item::Const(c) => {
                if let Err(m) = table.eval(&c.value, &c.ty, path) {
                    errors.push(CompileError::type_error_with_hint(
                        format!("const '{}' can't be evaluated: {}", c.name, m),
                        c.span.clone(),
                        source,
                        "a constant is evaluated by fastC with the body's rules, where this \
                         would trap (unsigned arithmetic too, since 1.6); change the value, or \
                         use a wider type",
                    ));
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    check_items(body, table, path, source, errors);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(src: &str) -> Result<Option<Value>, String> {
        let tokens: Vec<_> = crate::lexer::Lexer::new(src).collect();
        let tokens = crate::lexer::strip_comments(tokens);
        let file = crate::parser::Parser::new(&tokens, src, "t.fc")
            .parse_file()
            .expect("parses");
        let table = Table::new(&file.items);
        let (ty, e, p) = table.consts.get("X").expect("X").clone();
        table.eval(&e, &ty, &p)
    }

    #[test]
    fn signed_and_unsigned_overflow_is_an_error() {
        assert!(eval("const X: i32 = 2147483647 + 1;").is_err());
        assert!(eval("const X: i8 = 100 + 100;").is_err());
        // RFC 0033: unsigned `+ - *` trap in a body, so here they are errors.
        assert!(eval("const X: u8 = 200 + 100;").is_err());
        assert!(eval("const X: u32 = 65536 * 65536;").is_err());
        assert!(eval("const X: u16 = 3 - 4;").is_err());
        assert_eq!(eval("const X: u8 = 200 + 55;"), Ok(Some(Value::Int(255))));
        assert_eq!(
            eval("const X: i32 = -2147483648;"),
            Ok(Some(Value::Int(i32::MIN as i128)))
        );
        assert!(eval("const X: i32 = -(-2147483648);").is_err());
    }

    #[test]
    fn division_and_shift_rules_are_the_body_s() {
        assert!(eval("const X: i32 = 1 / 0;").is_err());
        assert!(eval("const X: i64 = cast(i64, -9223372036854775807 - 1) / -1;").is_err());
        assert!(eval("const X: u32 = 1 << 32;").is_err());
        assert!(eval("const X: i32 = 1 << 31;").is_err());
        assert_eq!(
            eval("const X: i32 = -1 << 31;"),
            Ok(Some(Value::Int(i32::MIN as i128)))
        );
        assert_eq!(
            eval("const X: u64 = 1 << 40;"),
            Ok(Some(Value::Int(1 << 40)))
        );
        assert_eq!(eval("const X: u8 = 1 << 7;"), Ok(Some(Value::Int(128))));
        assert_eq!(eval("const X: u8 = 255 << 4;"), Ok(Some(Value::Int(240))));
        assert_eq!(eval("const X: i32 = -16 >> 2;"), Ok(Some(Value::Int(-4))));
        assert_eq!(eval("const X: u8 = ~1;"), Ok(Some(Value::Int(254))));
        assert_eq!(eval("const X: i16 = ~0;"), Ok(Some(Value::Int(-1))));
    }

    #[test]
    fn references_and_usize_worlds() {
        let src =
            "const A: u32 = 10;\nmod m {\n    const B: u32 = A * 3;\n}\nconst X: u32 = A + 1;";
        assert_eq!(eval(src), Ok(Some(Value::Int(11))));
        let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
        let file = crate::parser::Parser::new(&tokens, src, "t.fc")
            .parse_file()
            .expect("parses");
        // `A` inside `m` is the top-level one.
        assert_eq!(
            Table::new(&file.items).value_of("m::B"),
            Some(Value::Int(30))
        );
        assert!(eval("const A: i32 = 2147483647;\nconst X: i32 = A + 1;").is_err());
        // Below zero at either width (RFC 0033).
        assert!(eval("const X: usize = 0 - 1;").is_err());
        // Fits at 64 bits but not at 32: an error.
        assert!(eval("const X: usize = 65536 * 65536;").is_err());
        assert_eq!(eval("const X: usize = 7 << 3;"), Ok(Some(Value::Int(56))));
        assert!(eval("const X: usize = 1 << 40;").is_err());
        assert!(eval("const X: isize = 2147483647 + 1;").is_err());
        assert_eq!(
            eval("const X: bool = (3 > 2) && true;"),
            Ok(Some(Value::Bool(true)))
        );
    }
}
