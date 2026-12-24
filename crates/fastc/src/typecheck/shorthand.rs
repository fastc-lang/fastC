//! Type checking the body shorthand of RFC 0010 (since 1.6).
//!
//! - **C1, `let x = e;`**: `x` has the type of `e`, inferred from `e`
//!   alone. There is no inference from later uses.
//! - **C2, context-typed literals**: an integer literal takes the integer
//!   type its context fixes (an annotated `let`, an assignment's target, a
//!   `return`, a parameter (of a generic function, once the other
//!   arguments fix its type), a struct field, the other operand
//!   of a binary operator), and a float literal the float type its
//!   context expects (`f32`, and since RFC 0020 `f32ieee` and `f64ieee`).
//!   A literal that does not fit the type is an error. No other value is
//!   ever converted.
//!
//! Each use is recorded in [`crate::elaborate::Elaborations`]; the driver
//! rewrites the program into the long form (`let x: T = e;`,
//! `cast(T, 0)`) and checks it again, so every later pass sees exactly
//! what the long form would have produced. Contract clauses are spec layer
//! and keep their own literal rule (`contracts.rs`).

use crate::ast::{BinOp, Expr, PrimitiveType, TypeExpr, UnaryOp};
use crate::elaborate::is_literal;
use crate::lexer::Span;

use super::{TypeChecker, int_range};

/// Is `e` built from literals alone (`1`, `-1`, `(1 + 2)`), so that its
/// type is whatever its context makes it?
pub(super) fn literal_only(e: &Expr) -> bool {
    match e {
        _ if is_literal(e) => true,
        Expr::Paren { inner, .. } => literal_only(inner),
        Expr::Unary {
            op: UnaryOp::Neg | UnaryOp::BitNot,
            operand,
            ..
        } => literal_only(operand),
        Expr::Binary { op, lhs, rhs, .. } => {
            arithmetic(*op) && literal_only(lhs) && literal_only(rhs)
        }
        _ => false,
    }
}

/// Operators whose result has their operands' type.
fn arithmetic(op: BinOp) -> bool {
    !matches!(
        op,
        BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or
    )
}

/// Does `ty` hold `void` somewhere a value would be (`res(i32, void)`
/// from an `ok(1)` with no context)?
fn has_void(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Void | TypeExpr::Infer => true,
        TypeExpr::Ref(t)
        | TypeExpr::Mref(t)
        | TypeExpr::Raw(t)
        | TypeExpr::Rawm(t)
        | TypeExpr::Own(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Arr(t, _)
        | TypeExpr::Opt(t)
        | TypeExpr::Untrusted(t) => has_void(t),
        TypeExpr::Res(a, b) => has_void(a) || has_void(b),
        TypeExpr::NamedGeneric(_, args) => args.iter().any(has_void),
        TypeExpr::Fn { params, .. } => params.iter().any(has_void),
        TypeExpr::Primitive(_) | TypeExpr::Named(_) => false,
    }
}

/// Does `ty` name any of `names` (type parameters)?
pub(crate) fn mentions(ty: &TypeExpr, names: &[&String]) -> bool {
    match ty {
        TypeExpr::Named(n) => names.contains(&n),
        TypeExpr::Ref(t)
        | TypeExpr::Mref(t)
        | TypeExpr::Raw(t)
        | TypeExpr::Rawm(t)
        | TypeExpr::Own(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Arr(t, _)
        | TypeExpr::Opt(t)
        | TypeExpr::Untrusted(t) => mentions(t, names),
        TypeExpr::Res(a, b) => mentions(a, names) || mentions(b, names),
        TypeExpr::NamedGeneric(_, args) => args.iter().any(|a| mentions(a, names)),
        TypeExpr::Fn { params, ret, .. } => {
            params.iter().any(|p| mentions(p, names)) || mentions(ret, names)
        }
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
    }
}

/// The literal under a negation, and whether it is negated.
fn literal_parts(e: &Expr) -> Option<(&Expr, bool)> {
    match e {
        Expr::IntLit { .. } | Expr::FloatLit { .. } => Some((e, false)),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
            ..
        } => Some((operand, true)),
        _ => None,
    }
}

impl TypeChecker<'_> {
    /// The type of `let name = init;` (C1): `init`'s own type. Errors when
    /// that type is not a complete value type.
    pub(super) fn infer_let_type(&mut self, name: &str, init: &Expr, span: &Span) -> TypeExpr {
        let errors_before = self.errors.len();
        let outer = std::mem::replace(&mut self.unresolved_generic, false);
        let ty = self.infer_expr(init);
        let unresolved = std::mem::replace(&mut self.unresolved_generic, outer);
        if self.errors.len() > errors_before {
            return ty;
        }
        let shown = crate::fmt::expr_to_source(init);
        if ty == TypeExpr::Void {
            self.error_with_hint(
                format!(
                    "`let {} = ...;` needs a value, but `{}` returns nothing",
                    name, shown
                ),
                span.clone(),
                format!("call it as a statement instead: `{};`", shown),
            );
            return ty;
        }
        if unresolved || has_void(&ty) {
            self.error_with_hint(
                format!(
                    "cannot infer a complete type for `{}`: `{}` has type `{}`",
                    name, shown, ty
                ),
                span.clone(),
                format!(
                    "write the type on the binding: `let {}: <type> = {};`",
                    name, shown
                ),
            );
            return ty;
        }
        self.reject_array_types(&ty, span);
        if literal_only(init) {
            self.literal_lets.insert(name.to_string());
        }
        self.elab.lets.insert(init.span(), ty.clone());
        ty
    }

    /// The type of the literal `expr` where the context expects `p` (C2).
    /// Where the literal's own type (`i32`, `f64`) is expected, or a type
    /// it cannot take (an integer where a float is expected), nothing
    /// changes and the caller reports any mismatch as before.
    pub(super) fn type_literal(&mut self, expr: &Expr, p: PrimitiveType) -> TypeExpr {
        let Some((lit, negated)) = literal_parts(expr) else {
            return self.infer_expr(expr);
        };
        let target = TypeExpr::Primitive(p);
        let (default, fits) = match lit {
            Expr::IntLit { value, .. } => {
                let value = if negated { -*value } else { *value };
                (
                    PrimitiveType::I32,
                    self.is_integer(&target).then(|| (value, int_range(&p))),
                )
            }
            // A float literal takes any float type its context expects
            // (`f32`, and the IEEE types of RFC 0020).
            _ => (PrimitiveType::F64, p.is_float().then_some((0, None))),
        };
        let Some((value, range)) = fits else {
            return self.infer_expr(expr);
        };
        if p == default {
            return self.infer_expr(expr);
        }
        let span = expr.span();
        if let Some((lo, hi)) = range
            && !(lo..=hi).contains(&value)
        {
            // A character literal (RFC 0022) is named as written.
            let written = self
                .source
                .get(lit.span())
                .filter(|t| t.starts_with('\''))
                .map(|t| format!("character literal `{}` ({})", t, value));
            self.error_with_hint(
                format!(
                    "{} does not fit in `{}`",
                    written.unwrap_or_else(|| format!(
                        "integer literal `{}`",
                        crate::fmt::expr_to_source(expr)
                    )),
                    p
                ),
                span.clone(),
                format!("`{}` holds {} to {}", p, lo, hi),
            );
            self.record_type(expr, &target);
            return target;
        }
        // A capture desugar inlined into a closure's body comes from
        // outside the function, and keeps its binding's type; synthetic
        // nodes have no span to record.
        let inside = self.current_fn.is_some()
            && !(span.start == 0 && span.end == 0)
            && self.fn_span.start <= span.start
            && span.end <= self.fn_span.end;
        if !inside {
            return self.infer_expr(expr);
        }
        self.elab.lits.insert(span, target.clone());
        self.record_type(expr, &target);
        target
    }

    /// The type of the literal argument `arg` of a generic call, for the
    /// parameter `param` (RFC 0010): the type the other arguments fixed for
    /// it (`subst`), when that is a primitive type; else the literal's own.
    pub(super) fn infer_generic_arg(
        &mut self,
        arg: &Expr,
        param: &TypeExpr,
        generics: &[String],
        subst: &std::collections::HashMap<String, TypeExpr>,
    ) -> TypeExpr {
        let target = super::substitute(param, subst);
        let unbound: Vec<&String> = generics
            .iter()
            .filter(|g| !subst.contains_key(*g))
            .collect();
        match &target {
            TypeExpr::Primitive(_) if !mentions(&target, &unbound) => {
                self.infer_expected(arg, &target)
            }
            _ => self.infer_expr(arg),
        }
    }

    /// The type of a binary or unary expression, where `hint` is the type
    /// its context expects (or `None`). A literal operand takes the other
    /// operand's type, and two literal operands of an arithmetic operator
    /// take `hint`'s (C2). Everything else is checked as before.
    pub(super) fn infer_hinted(&mut self, expr: &Expr, hint: Option<&TypeExpr>) -> TypeExpr {
        match expr {
            Expr::Binary { op, lhs, rhs, span } => self.infer_binary(*op, lhs, rhs, span, hint),
            Expr::Unary { op, operand, span } => self.infer_unary(*op, operand, span, hint),
            _ => self.infer_expr_untracked(expr),
        }
    }

    fn infer_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        span: &Span,
        hint: Option<&TypeExpr>,
    ) -> TypeExpr {
        let shorthand = !self.in_contract;
        let (lhs_lit, rhs_lit) = (
            shorthand && literal_only(lhs),
            shorthand && literal_only(rhs),
        );
        let (lhs_ty, rhs_ty) = match (lhs_lit, rhs_lit, hint) {
            (false, true, _) => {
                let l = self.infer_expr(lhs);
                let r = self.infer_expected(rhs, &l);
                (l, r)
            }
            (true, false, _) => {
                let r = self.infer_expr(rhs);
                let l = self.infer_expected(lhs, &r);
                (l, r)
            }
            (true, true, Some(h)) if arithmetic(op) => {
                (self.infer_expected(lhs, h), self.infer_expected(rhs, h))
            }
            _ => (self.infer_expr(lhs), self.infer_expr(rhs)),
        };

        // No operator takes untrusted data: a comparison is a decision and
        // arithmetic would make a new value from it (RFC 0025).
        let what = format!("an operand of `{}`", crate::fmt::printer::binop_str(op));
        let lhs_bad = self.reject_untrusted(&lhs_ty, lhs, &what);
        let rhs_bad = self.reject_untrusted(&rhs_ty, rhs, &what);
        if lhs_bad || rhs_bad {
            return match op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => TypeExpr::Primitive(PrimitiveType::Bool),
                _ => crate::untrusted::erase(&lhs_ty),
            };
        }

        // Binary ops require same types
        if !self.types_compatible(&lhs_ty, &rhs_ty) {
            let literal_let = [lhs, rhs].into_iter().find_map(|e| match e {
                Expr::Ident { name, .. } if self.literal_lets.contains(name) => Some(name),
                _ => None,
            });
            let raw = [(&lhs_ty, rhs), (&rhs_ty, lhs)]
                .into_iter()
                .find(|(ty, e)| {
                    matches!(ty, TypeExpr::Raw(_) | TypeExpr::Rawm(_))
                        && matches!(e, Expr::IntLit { value: 0, .. })
                });
            match (raw, literal_let) {
                (Some((ty, _)), _) if matches!(op, BinOp::Eq | BinOp::Ne) => {
                    let cmp = if op == BinOp::Eq { "==" } else { "!=" };
                    let mut hint =
                        format!("compare with a typed null pointer: `ptr {cmp} null({ty})`");
                    if op == BinOp::Eq
                        && matches!(ty, TypeExpr::Raw(inner) if **inner == TypeExpr::Primitive(PrimitiveType::U8))
                    {
                        hint.push_str(" or `cli::is_null(ptr)`");
                    }
                    self.error_with_hint(
                        format!("type mismatch: expected `{lhs_ty}`, got `{rhs_ty}`"),
                        span.clone(),
                        hint,
                    );
                }
                (_, Some(name)) => {
                    let (this, other) = if matches!(lhs, Expr::Ident { name: n, .. } if n == name) {
                        (&lhs_ty, &rhs_ty)
                    } else {
                        (&rhs_ty, &lhs_ty)
                    };
                    self.error_with_hint(
                        format!("type mismatch: expected `{}`, got `{}`", lhs_ty, rhs_ty),
                        span.clone(),
                        format!(
                            "`{0}` is `{1}`: `let {0} = <literal>;` gives the literal its own \
                             type, `{1}`. Write the type you need on the binding: \
                             `let {0}: {2} = ...;`",
                            name, this, other
                        ),
                    );
                }
                (_, None) => self.error_type_mismatch(&lhs_ty, &rhs_ty, span),
            }
        }

        // Values of an enum with payloads are inspected, not compared
        // (RFC 0011).
        if matches!(op, BinOp::Eq | BinOp::Ne) && self.is_data_enum(&lhs_ty) {
            self.error_with_hint(
                format!(
                    "values of `{}` can't be compared with `{}`: its variants carry data",
                    lhs_ty,
                    if op == BinOp::Eq { "==" } else { "!=" }
                ),
                span.clone(),
                "test the variant with `is(e, E_V)`, or inspect it with `match`",
            );
        }

        match op {
            // Comparison operators return bool
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                TypeExpr::Primitive(PrimitiveType::Bool)
            }
            // Logical operators require bool and return bool
            BinOp::And | BinOp::Or => {
                if !self.is_bool(&lhs_ty) {
                    self.error(
                        format!("logical operator requires bool, got `{}`", lhs_ty),
                        span.clone(),
                    );
                }
                TypeExpr::Primitive(PrimitiveType::Bool)
            }
            // Arithmetic and bitwise operators return the same type
            _ => {
                self.check_float_operator(op, &lhs_ty, span);
                lhs_ty
            }
        }
    }

    fn infer_unary(
        &mut self,
        op: UnaryOp,
        operand: &Expr,
        span: &Span,
        hint: Option<&TypeExpr>,
    ) -> TypeExpr {
        let operand_ty = match (op, hint) {
            (UnaryOp::Neg | UnaryOp::BitNot, Some(h)) if !self.in_contract => {
                self.infer_expected(operand, h)
            }
            _ => self.infer_expr(operand),
        };
        let what = format!("the operand of `{}`", crate::fmt::printer::unaryop_str(op));
        if self.reject_untrusted(&operand_ty, operand, &what) {
            return match op {
                UnaryOp::Not => TypeExpr::Primitive(PrimitiveType::Bool),
                _ => crate::untrusted::erase(&operand_ty),
            };
        }

        match op {
            UnaryOp::Neg => {
                if !self.is_numeric(&operand_ty) {
                    self.error(
                        format!("negation requires numeric type, got `{}`", operand_ty),
                        span.clone(),
                    );
                }
                operand_ty
            }
            UnaryOp::Not => {
                if !self.is_bool(&operand_ty) {
                    self.error(
                        format!("logical not requires bool, got `{}`", operand_ty),
                        span.clone(),
                    );
                }
                TypeExpr::Primitive(PrimitiveType::Bool)
            }
            UnaryOp::BitNot => {
                if !self.is_integer(&operand_ty) {
                    self.error(
                        format!("bitwise not requires integer, got `{}`", operand_ty),
                        span.clone(),
                    );
                }
                operand_ty
            }
        }
    }
}
