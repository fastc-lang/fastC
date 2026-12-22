//! Typing the integer builtins of RFC 0024: `bit_cast(T, x)` and
//! `mul_hi(a, b)`.
//!
//! - `bit_cast(T, x)` reads the bits of the integer `x` as the integer type
//!   `T` of the same width: `i8` / `u8`, `i16` / `u16`, `i32` / `u32`,
//!   `i64` / `u64` (and each type to itself). Two's complement, so
//!   `bit_cast(i32, 0xFFFFFFFF)` is `-1`. A literal `x` takes the type of
//!   the same width and the other signedness. `usize` / `isize` are left
//!   out (their width depends on the target), and so are floats: the
//!   float forms belong to RFC 0020.
//! - `mul_hi(a, b)` is the high half of the exact double-width product of
//!   two unsigned integers of one type (`u8` .. `u64`). A literal operand
//!   takes the other operand's type.
//!
//! Both are total (they never trap), so they are allowed in contracts.

use crate::ast::{Expr, IntFn, PrimitiveType as P, Span, TypeExpr};

use super::{TypeChecker, int_range};

/// `(bits, signed)` of a fixed-width integer type.
fn fixed_width(ty: &TypeExpr) -> Option<(u32, bool)> {
    let TypeExpr::Primitive(p) = ty else {
        return None;
    };
    Some(match p {
        P::I8 => (8, true),
        P::I16 => (16, true),
        P::I32 => (32, true),
        P::I64 => (64, true),
        P::U8 => (8, false),
        P::U16 => (16, false),
        P::U32 => (32, false),
        P::U64 => (64, false),
        _ => return None,
    })
}

/// The fixed-width integer type with `bits` and `signed`.
fn int_of(bits: u32, signed: bool) -> P {
    match (bits, signed) {
        (8, true) => P::I8,
        (16, true) => P::I16,
        (32, true) => P::I32,
        (64, true) => P::I64,
        (8, false) => P::U8,
        (16, false) => P::U16,
        (32, false) => P::U32,
        _ => P::U64,
    }
}

fn is_literal(e: &Expr) -> bool {
    super::contracts::literal_value(e).is_some()
}

fn is_float(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Primitive(p) if p.is_float())
}

impl TypeChecker<'_> {
    /// The type of `op(args)`; reports misuse.
    pub(super) fn int_fn_ty(&mut self, op: &IntFn, args: &[Expr], span: &Span) -> TypeExpr {
        match op {
            IntFn::BitCast(target) => self.bit_cast_ty(target, &args[0], span),
            IntFn::MulHi => self.mul_hi_ty(&args[0], &args[1], span),
        }
    }

    /// A literal operand where the context fixes its type `p`: elaborated
    /// in a body (RFC 0010), recorded in a contract (spec layer).
    fn int_fn_literal(&mut self, e: &Expr, p: P) -> TypeExpr {
        if !self.in_contract {
            return self.type_literal(e, p);
        }
        let target = TypeExpr::Primitive(p);
        if let (Some(v), Some((lo, hi))) = (super::contracts::literal_value(e), int_range(&p))
            && !(lo..=hi).contains(&v)
        {
            self.error_with_hint(
                format!("integer literal {} does not fit {}", v, p),
                e.span(),
                format!("`{}` holds {} to {}", p, lo, hi),
            );
            return TypeExpr::Void;
        }
        self.record_literal_ty(e, &target);
        target
    }

    fn record_literal_ty(&mut self, e: &Expr, ty: &TypeExpr) {
        self.record_type(e, ty);
        match e {
            Expr::Paren { inner, .. } => self.record_literal_ty(inner, ty),
            Expr::Unary { operand, .. } => self.record_literal_ty(operand, ty),
            _ => {}
        }
    }

    /// `bit_cast(target, x)`: between integers of one width (RFC 0024), or,
    /// when the target or `x` is a float, between a float and its bits
    /// (RFC 0020, [`TypeChecker::float_bit_cast_ty`]). One builtin: which
    /// it is follows from the types.
    fn bit_cast_ty(&mut self, target: &TypeExpr, value: &Expr, span: &Span) -> TypeExpr {
        // To a float: an integer literal takes the type of the float's
        // bits (`bit_cast(f64, 0x7ff0000000000000)`, RFC 0010's C2 rule).
        if let TypeExpr::Primitive(p) = target
            && let Some(bits) = super::float_bits_type(*p)
        {
            let bits = TypeExpr::Primitive(bits);
            let source = if !self.in_contract {
                self.infer_expected(value, &bits)
            } else if let TypeExpr::Primitive(b) = bits
                && is_literal(value)
            {
                self.int_fn_literal(value, b)
            } else {
                self.infer_expr(value)
            };
            return self.float_bit_cast_ty(target, &source, span);
        }
        let Some((bits, signed)) = fixed_width(target) else {
            let hint = if matches!(target, TypeExpr::Primitive(P::Usize | P::Isize)) {
                "the width of usize / isize depends on the target; bit_cast to u64 / i64 \
                 (or u32 / i32) and convert with cast(T, x)"
            } else {
                "bit_cast reinterprets an integer as another integer type of the same width: \
                 i8/u8, i16/u16, i32/u32, i64/u64"
            };
            self.infer_expr(value);
            self.error_with_hint(
                format!("`bit_cast` to `{}` is not supported", target),
                span.clone(),
                hint,
            );
            return TypeExpr::Void;
        };
        let source = if is_literal(value) {
            self.int_fn_literal(value, int_of(bits, !signed))
        } else {
            self.infer_expr(value)
        };
        if matches!(source, TypeExpr::Void) {
            return target.clone();
        }
        // The bits of a float (RFC 0020).
        if is_float(&source) {
            return self.float_bit_cast_ty(target, &source, span);
        }
        match fixed_width(&source) {
            Some((b, _)) if b == bits => {}
            Some((b, s)) => {
                self.error_with_hint(
                    format!(
                        "`bit_cast` from `{}` to `{}` changes the width ({} bits to {})",
                        source, target, b, bits
                    ),
                    span.clone(),
                    format!(
                        "bit_cast keeps every bit, so both types have one width: \
                         bit_cast({}, x) for the same bits, or cast({}, x) to convert the value",
                        int_of(b, !s),
                        target
                    ),
                );
            }
            None => {
                let hint = if matches!(source, TypeExpr::Primitive(P::Usize | P::Isize)) {
                    "the width of usize / isize depends on the target; cast(u64, x) first"
                } else {
                    "bit_cast reinterprets an integer as another integer type of the same width"
                };
                self.error_with_hint(
                    format!("`bit_cast` needs a fixed-width integer, got `{}`", source),
                    value.span(),
                    hint,
                );
            }
        }
        target.clone()
    }

    fn mul_hi_ty(&mut self, a: &Expr, b: &Expr, span: &Span) -> TypeExpr {
        let (ta, tb) = match (is_literal(a), is_literal(b)) {
            (true, true) => {
                self.error_with_hint(
                    "`mul_hi` of two literals has no type".to_string(),
                    span.clone(),
                    "give one operand its type: mul_hi(cast(u64, 3), 5)",
                );
                return TypeExpr::Void;
            }
            (false, false) => (self.infer_expr(a), self.infer_expr(b)),
            (true, false) => {
                let tb = self.infer_expr(b);
                let ta = match &tb {
                    TypeExpr::Primitive(p) if fixed_width(&tb).is_some() => {
                        self.int_fn_literal(a, *p)
                    }
                    _ => self.infer_expr(a),
                };
                (ta, tb)
            }
            (false, true) => {
                let ta = self.infer_expr(a);
                let tb = match &ta {
                    TypeExpr::Primitive(p) if fixed_width(&ta).is_some() => {
                        self.int_fn_literal(b, *p)
                    }
                    _ => self.infer_expr(b),
                };
                (ta, tb)
            }
        };
        if matches!(ta, TypeExpr::Void) || matches!(tb, TypeExpr::Void) {
            return TypeExpr::Void;
        }
        let unsigned = |t: &TypeExpr| matches!(fixed_width(t), Some((_, false)));
        if !unsigned(&ta) || ta != tb {
            let hint = if ta == tb && matches!(fixed_width(&ta), Some((_, true))) {
                "mul_hi is for unsigned integers; for a signed product, widen: \
                 cast(i64, a) * cast(i64, b) for i32 operands"
            } else if ta == tb && matches!(ta, TypeExpr::Primitive(P::Usize)) {
                "the width of usize depends on the target; cast both operands to u64"
            } else {
                "both operands must have one unsigned type: u8, u16, u32 or u64; use cast(T, x) \
                 to convert"
            };
            self.error_with_hint(
                format!("`mul_hi` needs two operands of one unsigned type, got `{ta}` and `{tb}`"),
                span.clone(),
                hint,
            );
        }
        // On an error too: the operands' type, so nothing cascades.
        ta
    }
}

impl TypeChecker<'_> {
    /// `become e;` (RFC 0024): `e` must be a call by name. Everything that
    /// needs the callee's declaration (a fastC function, its signature,
    /// what the arguments may point to) is checked by
    /// [`crate::tailcall`], after type checking.
    pub(super) fn check_become(&mut self, value: Option<&Expr>, span: &Span) {
        let Some(value) = value else { return };
        let direct = match value {
            Expr::Call { callee, .. } => match callee.as_ref() {
                Expr::Ident { name, .. } => !matches!(
                    if name.contains("::") {
                        self.lookup_path(name).map(|s| s.kind)
                    } else {
                        self.symbols.lookup(name).map(|s| s.kind.clone())
                    },
                    Some(crate::resolve::SymbolKind::Variable)
                ),
                _ => false,
            },
            _ => false,
        };
        if self.defer_depth > 0 {
            self.error_with_hint(
                "`become` inside a `defer` block".to_string(),
                span.clone(),
                "a deferred block runs while the function returns; it can't end the function \
                 with a tail call",
            );
        } else if !direct {
            let hint = if matches!(value, Expr::Call { .. }) {
                "a guaranteed tail call names the function it calls (`become step(state, n)`); \
                 a call through a function pointer or a method call is not one. Use `return` \
                 for an ordinary call"
            } else {
                "`become` takes a call, `become f(args);`, and returns its result without \
                 growing the stack. Use `return` for any other value"
            };
            self.error_with_hint(
                "`become` needs a direct call to a function".to_string(),
                value.span(),
                hint,
            );
        }
    }
}
