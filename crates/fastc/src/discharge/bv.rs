//! Bit-precise SMT encoding (`QF_BV`) of contract obligations (#13).
//!
//! Integers are fixed-width bitvectors, matching the C that fastC emits:
//!
//! - **Unsigned** `+ - *` wrap, and bitvector arithmetic is exactly that.
//! - **Signed** `+ - *` and negation trap on overflow. An execution that
//!   reaches a contract check therefore had no overflow in the `@requires`
//!   it passed or in the body that produced `result`, so those facts are
//!   assumed. The goal itself is evaluated by the runtime check being
//!   removed, so a proof must also show the goal's own arithmetic cannot
//!   overflow; otherwise removing the check would remove a trap.
//! - `usize` / `isize` are 32-bit on wasm32 and 64-bit elsewhere, so they
//!   are not encoded: a proof must hold on every target.

use std::collections::BTreeMap;

use crate::ast::{BinOp, Expr, UnaryOp};

/// A fixed-width integer type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IntTy {
    pub bits: u32,
    pub signed: bool,
}

/// The SMT-visible type of a variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ty {
    Bool,
    Int(IntTy),
}

/// Variable name (source form) to type.
pub(crate) type Env = BTreeMap<String, Ty>;

/// Map a discharge type label to its SMT type. `None` means the
/// obligation can't be encoded (pointer, float, target-sized int, ...).
pub(crate) fn ty_for_label(label: &str) -> Option<Ty> {
    let int = |bits, signed| Some(Ty::Int(IntTy { bits, signed }));
    match label {
        "i8" => int(8, true),
        "i16" => int(16, true),
        "i32" => int(32, true),
        "i64" => int(64, true),
        "u8" => int(8, false),
        "u16" => int(16, false),
        "u32" => int(32, false),
        "u64" => int(64, false),
        "bool" => Some(Ty::Bool),
        _ => None,
    }
}

/// An integer expression's type, or `None` while it is still an untyped
/// literal (literals take their type from the context, as in fastC).
enum Inferred {
    Bool,
    Int(Option<IntTy>),
}

fn unify(a: Option<IntTy>, b: Option<IntTy>) -> Result<Option<IntTy>, String> {
    match (a, b) {
        (Some(x), Some(y)) if x != y => Err("mixed integer types in one expression".into()),
        (Some(x), _) | (_, Some(x)) => Ok(Some(x)),
        (None, None) => Ok(None),
    }
}

fn infer(e: &Expr, env: &Env) -> Result<Inferred, String> {
    match e {
        Expr::IntLit { .. } => Ok(Inferred::Int(None)),
        Expr::BoolLit { .. } => Ok(Inferred::Bool),
        Expr::Ident { name, .. } => match env.get(name) {
            Some(Ty::Bool) => Ok(Inferred::Bool),
            Some(Ty::Int(t)) => Ok(Inferred::Int(Some(*t))),
            None => Err(format!("`{}` has no SMT type", name)),
        },
        Expr::Paren { inner, .. } => infer(inner, env),
        Expr::Unary { op, operand, .. } => match (op, infer(operand, env)?) {
            (UnaryOp::Neg, Inferred::Int(t)) => Ok(Inferred::Int(t)),
            (UnaryOp::Not, Inferred::Bool) => Ok(Inferred::Bool),
            _ => Err("unsupported unary operator".into()),
        },
        Expr::Binary { op, lhs, rhs, .. } => {
            let (l, r) = (infer(lhs, env)?, infer(rhs, env)?);
            match (op, l, r) {
                (BinOp::Add | BinOp::Sub | BinOp::Mul, Inferred::Int(a), Inferred::Int(b)) => {
                    Ok(Inferred::Int(unify(a, b)?))
                }
                (
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
                    Inferred::Int(a),
                    Inferred::Int(b),
                ) => {
                    unify(a, b)?;
                    Ok(Inferred::Bool)
                }
                (
                    BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or,
                    Inferred::Bool,
                    Inferred::Bool,
                ) => Ok(Inferred::Bool),
                _ => Err(format!("unsupported operator {:?}", op)),
            }
        }
        _ => Err("expression outside the SMT subset".into()),
    }
}

/// Default for integer expressions made only of literals (`3 > 2`).
const DEFAULT_INT: IntTy = IntTy {
    bits: 64,
    signed: true,
};

fn int_of(e: &Expr, env: &Env, ctx: Option<IntTy>) -> Result<IntTy, String> {
    match infer(e, env)? {
        Inferred::Int(t) => Ok(unify(t, ctx)?.unwrap_or(DEFAULT_INT)),
        Inferred::Bool => Err("expected an integer".into()),
    }
}

fn bv_literal(value: i128, t: IntTy) -> Result<String, String> {
    let w = t.bits;
    let (lo, hi) = if t.signed {
        (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
    } else {
        (0, (1i128 << w) - 1)
    };
    if value < lo || value > hi {
        return Err(format!(
            "literal {} does not fit {}{}",
            value,
            if t.signed { "i" } else { "u" },
            w
        ));
    }
    let bits = value.rem_euclid(1i128 << w);
    Ok(format!("(_ bv{} {})", bits, w))
}

/// Encoder state: collects the no-overflow side conditions of every
/// signed operation it encodes.
pub(crate) struct Encoder<'a> {
    env: &'a Env,
    /// Side conditions: each signed `+ - *` / negation doesn't overflow.
    pub no_overflow: Vec<String>,
}

impl<'a> Encoder<'a> {
    pub fn new(env: &'a Env) -> Self {
        Self {
            env,
            no_overflow: Vec::new(),
        }
    }

    /// Encode a boolean expression.
    pub fn bool_expr(&mut self, e: &Expr) -> Result<String, String> {
        match infer(e, self.env)? {
            Inferred::Bool => self.encode(e, None),
            Inferred::Int(_) => Err("expected a boolean".into()),
        }
    }

    /// Encode an integer expression at type `t`.
    pub fn int_expr(&mut self, e: &Expr, t: IntTy) -> Result<String, String> {
        let t = int_of(e, self.env, Some(t))?;
        self.encode(e, Some(t))
    }

    fn encode(&mut self, e: &Expr, ctx: Option<IntTy>) -> Result<String, String> {
        match e {
            Expr::IntLit { value, .. } => bv_literal(*value, ctx.unwrap_or(DEFAULT_INT)),
            Expr::BoolLit { value, .. } => Ok(value.to_string()),
            Expr::Ident { name, .. } => Ok(super::smt::smt_name(name)),
            Expr::Paren { inner, .. } => self.encode(inner, ctx),
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => Ok(format!("(not {})", self.encode(operand, None)?)),
            Expr::Unary {
                op: UnaryOp::Neg,
                operand,
                ..
            } => {
                let t = int_of(operand, self.env, ctx)?;
                // A negated literal is a constant, not an operation.
                if let Expr::IntLit { value, .. } = &**operand {
                    let neg = value.checked_neg().ok_or("literal out of range")?;
                    return bv_literal(neg, t);
                }
                let x = self.encode(operand, Some(t))?;
                if t.signed {
                    let min = bv_literal(-(1i128 << (t.bits - 1)), t)?;
                    self.no_overflow.push(format!("(distinct {} {})", x, min));
                }
                Ok(format!("(bvneg {})", x))
            }
            Expr::Unary { .. } => Err("unsupported unary operator".into()),
            Expr::Binary { op, lhs, rhs, .. } => match op {
                BinOp::And | BinOp::Or => {
                    let (l, r) = (self.encode(lhs, None)?, self.encode(rhs, None)?);
                    let f = if *op == BinOp::And { "and" } else { "or" };
                    Ok(format!("({} {} {})", f, l, r))
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul => {
                    let t = int_of(e, self.env, ctx)?;
                    let (l, r) = (self.encode(lhs, Some(t))?, self.encode(rhs, Some(t))?);
                    let f = match op {
                        BinOp::Add => "bvadd",
                        BinOp::Sub => "bvsub",
                        _ => "bvmul",
                    };
                    if t.signed {
                        // Exact iff the operation in a wider type agrees
                        // with the sign-extended narrow result.
                        let ext = if *op == BinOp::Mul { t.bits } else { 1 };
                        let sx = |v: &str| format!("((_ sign_extend {}) {})", ext, v);
                        self.no_overflow.push(format!(
                            "(= {} ({} {} {}))",
                            sx(&format!("({} {} {})", f, l, r)),
                            f,
                            sx(&l),
                            sx(&r)
                        ));
                    }
                    Ok(format!("({} {} {})", f, l, r))
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let (li, ri) = (infer(lhs, self.env)?, infer(rhs, self.env)?);
                    if let (Inferred::Bool, Inferred::Bool) = (&li, &ri) {
                        let (l, r) = (self.encode(lhs, None)?, self.encode(rhs, None)?);
                        return match op {
                            BinOp::Eq => Ok(format!("(= {} {})", l, r)),
                            BinOp::Ne => Ok(format!("(distinct {} {})", l, r)),
                            _ => Err("ordering on booleans".into()),
                        };
                    }
                    let t = match (li, ri) {
                        (Inferred::Int(a), Inferred::Int(b)) => unify(a, b)?.unwrap_or(DEFAULT_INT),
                        _ => return Err("comparison of mismatched types".into()),
                    };
                    let (l, r) = (self.encode(lhs, Some(t))?, self.encode(rhs, Some(t))?);
                    let s = t.signed;
                    let f = match op {
                        BinOp::Eq => "=",
                        BinOp::Ne => "distinct",
                        BinOp::Lt if s => "bvslt",
                        BinOp::Le if s => "bvsle",
                        BinOp::Gt if s => "bvsgt",
                        BinOp::Ge if s => "bvsge",
                        BinOp::Lt => "bvult",
                        BinOp::Le => "bvule",
                        BinOp::Gt => "bvugt",
                        _ => "bvuge",
                    };
                    Ok(format!("({} {} {})", f, l, r))
                }
                _ => Err(format!("unsupported operator {:?}", op)),
            },
            _ => Err("expression outside the SMT subset".into()),
        }
    }
}

/// `(and c1 c2 ... e)`, or just `e`.
pub(crate) fn and_all(conds: &[String], e: &str) -> String {
    if conds.is_empty() {
        e.to_string()
    } else {
        format!("(and {} {})", conds.join(" "), e)
    }
}

/// SMT sort for a type.
pub(crate) fn sort(t: Ty) -> String {
    match t {
        Ty::Bool => "Bool".to_string(),
        Ty::Int(i) => format!("(_ BitVec {})", i.bits),
    }
}

/// Render a model value (`#x0000000a`, `#b1010`, `true`) as a JSON
/// literal, reading bitvectors as signed or unsigned per `ty`.
pub(crate) fn model_value(raw: &str, ty: Ty) -> Option<String> {
    match ty {
        Ty::Bool => matches!(raw, "true" | "false").then(|| raw.to_string()),
        Ty::Int(t) => {
            let bits = match (raw.strip_prefix("#x"), raw.strip_prefix("#b")) {
                (Some(h), _) => u128::from_str_radix(h, 16).ok()?,
                (_, Some(b)) => u128::from_str_radix(b, 2).ok()?,
                _ => return None,
            };
            if t.signed && t.bits < 128 && bits >> (t.bits - 1) & 1 == 1 {
                Some(((bits as i128) - (1i128 << t.bits)).to_string())
            } else {
                Some(bits.to_string())
            }
        }
    }
}
