//! Typechecking `@requires` / `@ensures` clauses.
//!
//! Clauses follow the body's typing rules with one addition: an integer
//! literal takes the integer type of the operand it is combined with, so
//! `@requires(len >= 0)` works for `len: usize` without a cast. The
//! literal must fit that type (`x < 300` for `x: u8` is an error, as is
//! `n > -1` for an unsigned `n`, which C would evaluate as `n > UINT_MAX`).
//!
//! The one exception mirrors how the clause is lowered to C: a literal on
//! the *left* of an arithmetic operator is `i32`, because the generated
//! overflow check takes its type from the left operand. `0 - result` for
//! an `i64` result is therefore rejected with a hint, rather than being
//! checked at the wrong width.
//!
//! Which constructs and names a clause may use is the resolver's job
//! (`resolve_contracts`): it rejects calls, `old(...)`, `len(...)`,
//! function and module names, unknown names and a misplaced `result`
//! before typechecking runs, so each of those is reported once, by the
//! resolver. This module checks the types of what is left.

use crate::ast::{BinOp, Expr, PrimitiveType, TypeExpr, UnaryOp};
use crate::fmt::type_to_source;

use super::TypeChecker;

/// Which clause is being checked, for messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clause {
    Requires,
    Ensures,
    /// A refinement predicate (`where ...`, #22).
    Refinement,
    /// `@assert(...)` (#23).
    Assert,
    /// `@invariant(...)` (#23).
    Invariant,
    /// A component of `@decreases(...)` (#294): an integer, not a bool.
    Decreases,
    /// The expression of a named predicate (RFC 0023).
    Pred,
}

impl Clause {
    fn name(self) -> &'static str {
        match self {
            Clause::Requires => "@requires",
            Clause::Ensures => "@ensures",
            Clause::Refinement => "a refinement predicate",
            Clause::Assert => "@assert",
            Clause::Invariant => "@invariant",
            Clause::Decreases => "@decreases",
            Clause::Pred => "a predicate",
        }
    }
}

/// A clause sub-expression's type: concrete, or an integer literal still
/// waiting for its type from context. `Ty(Void)` marks an error already
/// reported, so it never cascades.
#[derive(Debug, Clone)]
enum CTy {
    Lit,
    Ty(TypeExpr),
}

const I32: TypeExpr = TypeExpr::Primitive(PrimitiveType::I32);
const BOOL: TypeExpr = TypeExpr::Primitive(PrimitiveType::Bool);

fn op_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

/// The value of an integer literal, looking through parentheses and
/// unary minus. `None` if `e` is not literal-shaped.
pub(crate) fn literal_value(e: &Expr) -> Option<i128> {
    match e {
        Expr::IntLit { value, .. } => Some(*value),
        Expr::Paren { inner, .. } => literal_value(inner),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
            ..
        } => literal_value(operand)?.checked_neg(),
        _ => None,
    }
}

/// Inclusive value range of a fixed-width integer type; `None` for
/// target-sized (`usize`, `isize`) and non-integer types.
fn int_range(ty: &TypeExpr) -> Option<(i128, i128)> {
    let TypeExpr::Primitive(p) = ty else {
        return None;
    };
    let (bits, signed) = match p {
        PrimitiveType::I8 => (8, true),
        PrimitiveType::I16 => (16, true),
        PrimitiveType::I32 => (32, true),
        PrimitiveType::I64 => (64, true),
        PrimitiveType::U8 => (8, false),
        PrimitiveType::U16 => (16, false),
        PrimitiveType::U32 => (32, false),
        PrimitiveType::U64 => (64, false),
        // usize / isize: the width depends on the target.
        _ => return None,
    };
    Some(if signed {
        (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    } else {
        (0, (1i128 << bits) - 1)
    })
}

/// Is `e` a float literal, possibly negated or parenthesized?
fn float_literal(e: &Expr) -> bool {
    match e {
        Expr::FloatLit { .. } => true,
        Expr::Paren { inner, .. } => float_literal(inner),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
            ..
        } => float_literal(operand),
        _ => false,
    }
}

impl TypeChecker<'_> {
    /// A float literal (an `f64`) next to an `f64ieee` operand takes
    /// that type (RFC 0020): the C compares or computes with the same
    /// `double` either way, so the value is the same. Never for the
    /// 32-bit floats: the C computes `x == 0.1` for a `float x` in
    /// `double`, which differs from an `f32` comparison, so a clause
    /// writes `cast(f32, 0.1)`.
    fn adapt_float_literal(&mut self, lhs: &Expr, rhs: &Expr, l: CTy, r: CTy) -> (CTy, CTy) {
        const F64: TypeExpr = TypeExpr::Primitive(PrimitiveType::F64);
        const F64IEEE: TypeExpr = TypeExpr::Primitive(PrimitiveType::F64Ieee);
        match (&l, &r) {
            (CTy::Ty(a), CTy::Ty(b)) if *a == F64 && *b == F64IEEE && float_literal(lhs) => {
                self.retype_float_literal(lhs, &F64IEEE);
                (CTy::Ty(F64IEEE), r)
            }
            (CTy::Ty(a), CTy::Ty(b)) if *a == F64IEEE && *b == F64 && float_literal(rhs) => {
                self.retype_float_literal(rhs, &F64IEEE);
                (l, CTy::Ty(F64IEEE))
            }
            _ => (l, r),
        }
    }

    /// Record `ty` for the float literal `e` and its parts, replacing the
    /// `f64` they were first given.
    fn retype_float_literal(&mut self, e: &Expr, ty: &TypeExpr) {
        if let Some(f) = &self.current_fn {
            self.types.function_mut(f).replace(e, ty);
        }
        match e {
            Expr::Paren { inner, .. } => self.retype_float_literal(inner, ty),
            Expr::Unary { operand, .. } => self.retype_float_literal(operand, ty),
            _ => {}
        }
    }

    /// Typecheck one contract clause: it must be a well-typed `bool`.
    pub(super) fn check_contract(&mut self, expr: &Expr, clause: Clause) {
        // A clause is spec layer: the body shorthand of RFC 0010 (a
        // literal typed by its context) does not apply inside it, here or
        // in a cast or `at(...)` checked by the body's rules.
        let outer = std::mem::replace(&mut self.in_contract, true);
        self.check_contract_inner(expr, clause);
        self.in_contract = outer;
    }

    /// Typecheck one component of a `@decreases` measure (#294): a
    /// well-typed integer expression, by the clause rules.
    pub(super) fn check_measure(&mut self, expr: &Expr) {
        let outer = std::mem::replace(&mut self.in_contract, true);
        let clause = Clause::Decreases;
        let ty = self.contract_ty(expr, clause);
        let ty = self.settle(expr, ty, &I32, clause);
        let integer = matches!(
            ty,
            TypeExpr::Primitive(
                PrimitiveType::I8
                    | PrimitiveType::I16
                    | PrimitiveType::I32
                    | PrimitiveType::I64
                    | PrimitiveType::U8
                    | PrimitiveType::U16
                    | PrimitiveType::U32
                    | PrimitiveType::U64
                    | PrimitiveType::Usize
                    | PrimitiveType::Isize
            )
        );
        if !matches!(ty, TypeExpr::Void) && !integer {
            self.error_with_hint(
                format!(
                    "type error in @decreases: a measure is an integer, got {}",
                    type_to_source(&ty)
                ),
                expr.span(),
                "write an integer expression that gets smaller every iteration, such as \
                 `n - i`; list several for a lexicographic order: `@decreases(a, b)`",
            );
        }
        self.in_contract = outer;
    }

    fn check_contract_inner(&mut self, expr: &Expr, clause: Clause) {
        let ty = self.contract_ty(expr, clause);
        let ty = self.settle(expr, ty, &I32, clause);
        if !matches!(ty, TypeExpr::Void) && !self.is_bool(&ty) {
            self.error_with_hint(
                format!(
                    "type error in {}: the clause must be a bool condition, got {}",
                    clause.name(),
                    type_to_source(&ty)
                ),
                expr.span(),
                "write a comparison such as `x > 0`",
            );
        }
    }

    /// Give a pending literal its type from context (`target`), checking
    /// that it fits; concrete types pass through.
    fn settle(&mut self, e: &Expr, ty: CTy, target: &TypeExpr, clause: Clause) -> TypeExpr {
        match ty {
            CTy::Ty(t) => t,
            CTy::Lit => {
                if let (Some(v), Some((lo, hi))) = (literal_value(e), int_range(target))
                    && (v < lo || v > hi)
                {
                    self.error_with_hint(
                        format!(
                            "type error in {}: integer literal {} does not fit {}",
                            clause.name(),
                            v,
                            type_to_source(target)
                        ),
                        e.span(),
                        "compare against a value the type can hold",
                    );
                    return TypeExpr::Void;
                }
                self.record_literal(e, target);
                target.clone()
            }
        }
    }

    /// Record `ty` for a literal-shaped expression and its parts.
    fn record_literal(&mut self, e: &Expr, ty: &TypeExpr) {
        self.record_type(e, ty);
        match e {
            Expr::Paren { inner, .. } => self.record_literal(inner, ty),
            Expr::Unary { operand, .. } => self.record_literal(operand, ty),
            _ => {}
        }
    }

    fn contract_ty(&mut self, e: &Expr, clause: Clause) -> CTy {
        if literal_value(e).is_some() {
            return CTy::Lit;
        }
        let ty = match e {
            Expr::Paren { inner, .. } => match self.contract_ty(inner, clause) {
                CTy::Lit => return CTy::Lit,
                CTy::Ty(t) => t,
            },
            Expr::Ident { name, span } => {
                let sym = if name.contains("::") {
                    self.lookup_path(name)
                } else {
                    self.symbols.lookup(name).cloned()
                };
                match sym {
                    Some(sym) => sym.ty,
                    // The resolver reports unknown names in a clause;
                    // this only guards against a gap there.
                    None => {
                        self.error(
                            format!("unknown name `{}` in {}", name, clause.name()),
                            span.clone(),
                        );
                        TypeExpr::Void
                    }
                }
            }
            Expr::Binary { op, lhs, rhs, span } => {
                let l = self.contract_ty(lhs, clause);
                let r = self.contract_ty(rhs, clause);
                // A clause decides nothing on untrusted data either
                // (RFC 0025).
                let what = format!("an operand of `{}` in {}", op_text(*op), clause.name());
                let mut bad = false;
                for (side, t) in [(lhs, &l), (rhs, &r)] {
                    if let CTy::Ty(t) = t {
                        bad |= self.reject_untrusted(t, side, &what);
                    }
                }
                if bad {
                    TypeExpr::Void
                } else {
                    self.contract_binary(*op, lhs, rhs, l, r, span, clause)
                }
            }
            Expr::Unary { op, operand, span } => {
                let t = self.contract_ty(operand, clause);
                if let CTy::Ty(u) = &t
                    && self.reject_untrusted(
                        u,
                        operand,
                        &format!("an operand in {}", clause.name()),
                    )
                {
                    return CTy::Ty(TypeExpr::Void);
                }
                let t = self.settle(operand, t, &I32, clause);
                let ok = matches!(t, TypeExpr::Void)
                    || match op {
                        UnaryOp::Not => self.is_bool(&t),
                        UnaryOp::Neg => self.is_numeric(&t),
                        UnaryOp::BitNot => self.is_integer(&t),
                    };
                if !ok {
                    let (sym, want) = match op {
                        UnaryOp::Not => ("!", "a bool"),
                        UnaryOp::Neg => ("-", "a number"),
                        UnaryOp::BitNot => ("~", "an integer"),
                    };
                    self.error(
                        format!(
                            "type error in {}: `{}` needs {}, got {}",
                            clause.name(),
                            sym,
                            want,
                            type_to_source(&t)
                        ),
                        span.clone(),
                    );
                    TypeExpr::Void
                } else if *op == UnaryOp::Not {
                    BOOL
                } else {
                    t
                }
            }
            Expr::Quant {
                kind,
                var,
                lo,
                hi,
                body,
                span,
                ..
            } => self.quant_ty(*kind, var, lo, hi, body, span, clause),
            // `bit_cast(T, x)` (RFC 0024, RFC 0020): its operand by the
            // clause rules, a literal taking the type of `T`'s bits.
            Expr::IntFn {
                op: crate::ast::IntFn::BitCast(target),
                args,
                span,
            } => {
                let t = self.contract_ty(&args[0], clause);
                let lit = Self::bit_cast_literal_ty(target)
                    .map(TypeExpr::Primitive)
                    .unwrap_or(I32);
                let t = self.settle(&args[0], t, &lit, clause);
                self.bit_cast_from(target, &t, &args[0], span)
            }
            // A float builtin (RFC 0020): its operand by the clause rules.
            Expr::FloatFn { op, value, span } => {
                let t = self.contract_ty(value, clause);
                let t = self.settle(value, t, &I32, clause);
                self.float_fn_type(op, value, &t, span)
            }
            // A call to a named, non-generic function (RFC 0023): each
            // argument follows the clause rules, so a literal takes its
            // parameter's type. (The resolver lets only named functions
            // through; the annotation check that they are pure.)
            Expr::Call { callee, args, span }
                if matches!(callee.as_ref(), Expr::Ident { .. })
                    && !self.callee_generic(callee) =>
            {
                match self.infer_expr(callee) {
                    TypeExpr::Fn { params, ret, .. } => {
                        if params.len() != args.len() {
                            self.error(
                                format!(
                                    "type error in {}: `{}` takes {} argument{} but {} {} given",
                                    clause.name(),
                                    crate::fmt::expr_to_source(callee),
                                    params.len(),
                                    if params.len() == 1 { "" } else { "s" },
                                    args.len(),
                                    if args.len() == 1 { "was" } else { "were" },
                                ),
                                span.clone(),
                            );
                            TypeExpr::Void
                        } else {
                            for (arg, want) in args.iter().zip(params.iter()) {
                                let got = self.contract_ty(arg, clause);
                                let got = self.settle(arg, got, want, clause);
                                if !matches!(got, TypeExpr::Void)
                                    && !self.types_compatible(want, &got)
                                {
                                    self.error_with_hint(
                                        format!(
                                            "type error in {}: an argument of `{}` is {}, the \
                                             parameter {}",
                                            clause.name(),
                                            crate::fmt::expr_to_source(callee),
                                            type_to_source(&got),
                                            type_to_source(want)
                                        ),
                                        arg.span(),
                                        "use cast(T, x) to convert",
                                    );
                                }
                            }
                            *ret
                        }
                    }
                    TypeExpr::Void => TypeExpr::Void,
                    other => {
                        self.error(
                            format!(
                                "type error in {}: `{}` is not a function, it is {}",
                                clause.name(),
                                crate::fmt::expr_to_source(callee),
                                type_to_source(&other)
                            ),
                            span.clone(),
                        );
                        TypeExpr::Void
                    }
                }
            }
            // Fields, casts, `at(...)`, other calls, ...: the body's rules
            // apply unchanged.
            other => return CTy::Ty(self.infer_expr(other)),
        };
        self.record_type(e, &ty);
        CTy::Ty(ty)
    }

    /// Does `callee` (an identifier) name a generic function?
    fn callee_generic(&self, callee: &Expr) -> bool {
        let Expr::Ident { name, .. } = callee else {
            return false;
        };
        let sym = if name.contains("::") {
            self.lookup_path(name)
        } else {
            self.symbols.lookup(name).cloned()
        };
        matches!(
            sym.map(|s| s.kind),
            Some(crate::resolve::SymbolKind::Function { generic_params, .. })
                if !generic_params.is_empty()
        )
    }

    /// `forall(i in lo..hi, body)` / `exists(..)` (RFC 0012): the bounds
    /// are integers of one type, which is `i`'s (a literal takes the other
    /// bound's type, and two literals make the range `usize`), and the
    /// body is a bool condition over `i`. The quantifier is a `bool`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn quant_ty(
        &mut self,
        kind: crate::ast::QuantKind,
        var: &str,
        lo: &Expr,
        hi: &Expr,
        body: &Expr,
        span: &crate::ast::Span,
        clause: Clause,
    ) -> TypeExpr {
        let word = kind.keyword();
        let l = self.contract_ty(lo, clause);
        let h = self.contract_ty(hi, clause);
        let usize_ = TypeExpr::Primitive(PrimitiveType::Usize);
        let void = |t: &TypeExpr| matches!(t, TypeExpr::Void);
        let ty = match (l, h) {
            (CTy::Lit, CTy::Lit) => {
                let a = self.settle(lo, CTy::Lit, &usize_, clause);
                let b = self.settle(hi, CTy::Lit, &usize_, clause);
                if void(&a) || void(&b) {
                    TypeExpr::Void
                } else {
                    usize_.clone()
                }
            }
            (CTy::Lit, CTy::Ty(t)) | (CTy::Ty(t), CTy::Lit) => {
                let lit = if literal_value(lo).is_some() { lo } else { hi };
                if void(&t) || !self.is_integer(&t) {
                    t
                } else {
                    self.settle(lit, CTy::Lit, &t, clause)
                }
            }
            (CTy::Ty(a), CTy::Ty(b)) => {
                if !void(&a) && !void(&b) && !self.types_compatible(&a, &b) {
                    self.error_with_hint(
                        format!(
                            "type error in {}: the range of `{}` goes from {} to {}",
                            clause.name(),
                            word,
                            type_to_source(&a),
                            type_to_source(&b)
                        ),
                        span.clone(),
                        "both bounds must have the same integer type; use cast(T, x) to convert",
                    );
                    TypeExpr::Void
                } else {
                    a
                }
            }
        };
        if !void(&ty) && !self.is_integer(&ty) {
            self.error_with_hint(
                format!(
                    "type error in {}: the range of `{}` must be integers, got {}",
                    clause.name(),
                    word,
                    type_to_source(&ty)
                ),
                span.clone(),
                "a quantifier ranges over the integers `lo <= i < hi`",
            );
        }
        self.symbols.enter_scope();
        let _ = self.symbols.define(crate::resolve::Symbol {
            name: var.to_string(),
            kind: crate::resolve::SymbolKind::Variable,
            ty: if void(&ty) { usize_ } else { ty },
            span: span.clone(),
        });
        let b = self.contract_ty(body, clause);
        let b = self.settle(body, b, &I32, clause);
        self.symbols.exit_scope();
        if !void(&b) && !self.is_bool(&b) {
            self.error_with_hint(
                format!(
                    "type error in {}: the condition of `{}` must be a bool, got {}",
                    clause.name(),
                    word,
                    type_to_source(&b)
                ),
                body.span(),
                "write a comparison such as `at(s, i) > 0`",
            );
        }
        BOOL
    }

    #[allow(clippy::too_many_arguments)]
    fn contract_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        l: CTy,
        r: CTy,
        span: &crate::ast::Span,
        clause: Clause,
    ) -> TypeExpr {
        let name = clause.name();
        let sym = op_text(op);
        let void = |t: &TypeExpr| matches!(t, TypeExpr::Void);
        let (l, r) = self.adapt_float_literal(lhs, rhs, l, r);
        match op {
            BinOp::And | BinOp::Or => {
                for (side, t) in [(lhs, l), (rhs, r)] {
                    let t = match t {
                        CTy::Lit => {
                            self.error(
                                format!(
                                    "type error in {}: `{}` needs bool operands, got an integer literal",
                                    name, sym
                                ),
                                side.span(),
                            );
                            continue;
                        }
                        CTy::Ty(t) => t,
                    };
                    if !void(&t) && !self.is_bool(&t) {
                        self.error(
                            format!(
                                "type error in {}: `{}` needs bool operands, got {}",
                                name,
                                sym,
                                type_to_source(&t)
                            ),
                            side.span(),
                        );
                    }
                }
                BOOL
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                match (l, r) {
                    (CTy::Lit, CTy::Lit) => {
                        self.settle(lhs, CTy::Lit, &I32, clause);
                        self.settle(rhs, CTy::Lit, &I32, clause);
                    }
                    (CTy::Lit, CTy::Ty(t)) | (CTy::Ty(t), CTy::Lit) => {
                        let lit = if literal_value(lhs).is_some() {
                            lhs
                        } else {
                            rhs
                        };
                        if void(&t) {
                        } else if self.is_integer(&t) {
                            self.settle(lit, CTy::Lit, &t, clause);
                        } else {
                            let hint = if self.is_numeric(&t) {
                                "write a float literal such as `0.0`"
                            } else {
                                "compare values of the same type"
                            };
                            self.error_with_hint(
                                format!(
                                    "type error in {}: cannot compare {} with an integer literal",
                                    name,
                                    type_to_source(&t)
                                ),
                                span.clone(),
                                hint,
                            );
                        }
                    }
                    (CTy::Ty(a), CTy::Ty(b)) => {
                        if !void(&a) && !void(&b) && !self.types_compatible(&a, &b) {
                            self.error_with_hint(
                                format!(
                                    "type error in {}: `{}` compares {} with {}",
                                    name,
                                    sym,
                                    type_to_source(&a),
                                    type_to_source(&b)
                                ),
                                span.clone(),
                                "both sides must have the same type; use cast(T, x) to convert",
                            );
                        }
                    }
                }
                BOOL
            }
            // Arithmetic and bitwise operators.
            _ => match (l, r) {
                (CTy::Lit, CTy::Lit) => {
                    self.settle(lhs, CTy::Lit, &I32, clause);
                    self.settle(rhs, CTy::Lit, &I32, clause);
                    I32
                }
                (CTy::Lit, CTy::Ty(t)) => {
                    let lhs_ty = self.settle(lhs, CTy::Lit, &I32, clause);
                    if void(&t) || void(&lhs_ty) {
                        TypeExpr::Void
                    } else if t == I32 {
                        I32
                    } else {
                        self.error_with_hint(
                            format!(
                                "type error in {}: an integer literal on the left of `{}` is i32, \
                                 but the right operand is {}",
                                name,
                                sym,
                                type_to_source(&t)
                            ),
                            span.clone(),
                            format!(
                                "put the literal on the right, or write cast({}, {}) {} ...",
                                type_to_source(&t),
                                crate::fmt::expr_to_source(lhs),
                                sym
                            ),
                        );
                        TypeExpr::Void
                    }
                }
                (CTy::Ty(t), CTy::Lit) => {
                    if void(&t) {
                        TypeExpr::Void
                    } else if self.is_integer(&t) {
                        self.settle(rhs, CTy::Lit, &t, clause);
                        t
                    } else {
                        self.error(
                            format!(
                                "type error in {}: `{}` needs integer operands of one type, \
                                 got {} and an integer literal",
                                name,
                                sym,
                                type_to_source(&t)
                            ),
                            span.clone(),
                        );
                        TypeExpr::Void
                    }
                }
                (CTy::Ty(a), CTy::Ty(b)) => {
                    if void(&a) || void(&b) {
                        TypeExpr::Void
                    } else if !self.is_numeric(&a) || !self.types_compatible(&a, &b) {
                        self.error_with_hint(
                            format!(
                                "type error in {}: `{}` needs two operands of the same numeric \
                                 type, got {} and {}",
                                name,
                                sym,
                                type_to_source(&a),
                                type_to_source(&b)
                            ),
                            span.clone(),
                            "contract arithmetic follows the body's rules: both operands \
                             must have one integer or float type",
                        );
                        TypeExpr::Void
                    } else {
                        self.check_float_operator(op, &a, span);
                        a
                    }
                }
            },
        }
    }
}
