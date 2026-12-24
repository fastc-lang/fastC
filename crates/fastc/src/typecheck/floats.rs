//! Type checking the float builtins of RFC 0020: `is_nan(x)`,
//! `is_finite(x)` and `signbit(x)` take any float type and are a `bool`;
//! `bit_cast(T, x)` reads the bits of `x` as `T`, between `f64` /
//! `f64ieee` and `u64`, and between `f32` / `f32ieee` and `u32`. It is
//! written like the integer `bit_cast` of RFC 0024 and parsed as one
//! [`crate::ast::IntFn::BitCast`]; `intfn.rs` sends it here when either
//! side is a float.
//!
//! On untrusted data (RFC 0025) they follow the rule for a decision and a
//! cast: `is_nan`, `is_finite` and `signbit` classify the peer's value,
//! so outside a validator they are refused like a comparison; `bit_cast`
//! to a trusted type is refused like a cast to one, and
//! `bit_cast(untrusted(u64), x)` keeps the bits untrusted (both in
//! `intfn.rs`, for every `bit_cast`).

use crate::ast::{BinOp, Expr, FloatFn, PrimitiveType, TypeExpr};
use crate::lexer::Span;

use super::{TypeChecker, float_bits_type, is_float};

impl TypeChecker<'_> {
    /// The type of a float builtin in a body, reporting a misuse.
    pub(super) fn check_float_fn(&mut self, op: &FloatFn, value: &Expr, span: &Span) -> TypeExpr {
        let ty = self.infer_expr(value);
        self.float_fn_type(op, value, &ty, span)
    }

    /// The type of a float builtin whose operand `value` has type `ty`,
    /// reporting a misuse.
    pub(super) fn float_fn_type(
        &mut self,
        op: &FloatFn,
        value: &Expr,
        ty: &TypeExpr,
        span: &Span,
    ) -> TypeExpr {
        // Untrusted data (RFC 0025): a test of the value is a decision on
        // it.
        if crate::untrusted::is_untrusted(ty) {
            let what = format!("the operand of `{}`", op.keyword());
            self.reject_untrusted(ty, value, &what);
            // Checked as the plain type: in a validator (or the prelude)
            // that is what it reads as; elsewhere the error is reported.
            let plain = crate::untrusted::erase(ty);
            return self.float_fn_type(op, value, &plain, span);
        }
        let ty = ty.clone();
        match op {
            FloatFn::IsNan | FloatFn::IsFinite | FloatFn::Signbit => {
                if !matches!(ty, TypeExpr::Void) && !is_float(&ty) {
                    self.error_with_hint(
                        format!("`{}` needs a float value, got `{}`", op.keyword(), ty),
                        span.clone(),
                        "it takes an `f32`, `f64`, `f32ieee` or `f64ieee`; an integer is \
                         never a NaN, and its sign is `x < 0`",
                    );
                }
                TypeExpr::Primitive(PrimitiveType::Bool)
            }
        }
    }

    /// The type of `bit_cast(target, x)` where `target` or `ty` (the type
    /// of `x`) is a float: the same bits between `f64` / `f64ieee` and
    /// `u64`, `f32` / `f32ieee` and `u32`. Reports a misuse.
    pub(super) fn float_bit_cast_ty(
        &mut self,
        target: &TypeExpr,
        ty: &TypeExpr,
        span: &Span,
    ) -> TypeExpr {
        let ty = ty.clone();
        if matches!(ty, TypeExpr::Void) {
            return target.clone();
        }
        let ok = match (&ty, target) {
            (TypeExpr::Primitive(from), TypeExpr::Primitive(to)) => {
                float_bits_type(*from) == Some(*to) || float_bits_type(*to) == Some(*from)
            }
            _ => false,
        };
        if !ok {
            let hint = match (&ty, target) {
                (TypeExpr::Primitive(from), _) if from.is_float() => format!(
                    "the bits of `{}` are a `{}`: write `bit_cast({}, x)`",
                    from,
                    float_bits_type(*from).map_or("u64", |p| p.name()),
                    float_bits_type(*from).map_or("u64", |p| p.name()),
                ),
                (_, TypeExpr::Primitive(to)) if to.is_float() => format!(
                    "a `{}` is made from the bits of a `{}`: write `bit_cast({}, \
                     cast({}, x))`",
                    to,
                    float_bits_type(*to).map_or("u64", |p| p.name()),
                    to,
                    float_bits_type(*to).map_or("u64", |p| p.name()),
                ),
                _ => "`bit_cast` converts between a float and the unsigned integer of \
                      its size: `f64` / `f64ieee` and `u64`, `f32` / `f32ieee` and \
                      `u32`; for a numeric conversion, use `cast(T, x)`"
                    .to_string(),
            };
            self.error_with_hint(
                format!("cannot `bit_cast` `{}` to `{}`", ty, target),
                span.clone(),
                hint,
            );
        }
        target.clone()
    }

    /// Reject `%`, the bitwise operators and shifts on floats: C has none
    /// of them for floating types, so before 1.6 they reached the C
    /// compiler as an error.
    pub(super) fn check_float_operator(&mut self, op: BinOp, ty: &TypeExpr, span: &Span) {
        if !is_float(ty) {
            return;
        }
        let (sym, hint) = match op {
            BinOp::Rem => (
                "%",
                "floats have no remainder operator; call C's `fmod` through an `extern` block",
            ),
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => (
                match op {
                    BinOp::BitAnd => "&",
                    BinOp::BitOr => "|",
                    BinOp::BitXor => "^",
                    BinOp::Shl => "<<",
                    _ => ">>",
                },
                "bitwise operators take integers; to work on a float's bits, use \
                 `bit_cast(u64, x)` (or `bit_cast(u32, x)` for a 32-bit float) and back",
            ),
            _ => return,
        };
        self.error_with_hint(
            format!("`{}` is not defined for `{}`", sym, ty),
            span.clone(),
            hint,
        );
    }
}
