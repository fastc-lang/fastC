//! Bit-precise SMT encoding (`QF_BV`) of VIR expressions (#13, #20).
//!
//! Integers are fixed-width bitvectors, matching the C that fastC emits.
//! Encoding an expression yields its term plus two kinds of side facts:
//!
//! - **Trap facts** ([`Encoder::traps`]): conditions under which the
//!   expression does *not* trap. Signed `+ - *` trap on overflow (fastC
//!   lowers them to `__builtin_*_overflow` checks), and division and
//!   remainder trap on a zero divisor and, signed, on `MIN / -1` and
//!   `MIN % -1` (since 1.3, #149). An execution that gets past the expression satisfied
//!   them, so verification may *assume* them for code that already ran;
//!   for a goal whose runtime check is being removed they must be
//!   *proven*, since removing the check removes its traps too.
//! - **Definedness facts** ([`Encoder::ub`]): conditions under which the
//!   expression is not undefined behaviour in C. Negating the minimum
//!   signed value traps since v1.0 (#40), but not inside `unsafe` and not
//!   for a negated literal, so it is treated as undefined
//!   (conservatively).
//!   These are never assumed: they must always be proven. An
//!   operation runs only after its operands, so its definedness fact is
//!   conditioned on its operands not having trapped.
//!
//! The right operand of `&&` / `||` is evaluated only when the left one
//! doesn't decide the result, and since v1.0 (#56) so are its overflow
//! and division checks (lowering used to hoist them in front of the `if`
//! that implements the short circuit). Trap facts and definedness facts
//! of the right operand are therefore *guarded* by the left operand
//! ([`Encoder::traps`], [`Encoder::ub`]), both where they are assumed and
//! where a goal must meet them. (Before 1.3 a goal had to meet them
//! unguarded, which was conservative for proofs but produced spurious
//! counterexamples, #93.) [`Encoder::traps_all`] keeps the unguarded
//! trap facts, which tell where an operation's operands may have
//! trapped.
//!
//! - **Unsigned** `+ - *` and negation wrap, exactly as bitvectors do, at
//!   every width: since 1.3 (#149) the C converts each `u8` / `u16`
//!   result, which it computes in `int`, back to its type. `i8` / `i16`
//!   results are converted back too, after their overflow checks, so they
//!   are exact at their width like `i32` / `i64`.
//! - **`usize`** is 32-bit on wasm32 and 64-bit elsewhere, and a proof
//!   must hold on every target. It is a 64-bit bitvector here, and every
//!   query is checked in two worlds, told apart by the boolean [`W32`]:
//!   in the 32-bit world every `usize` input is at most `2^32 - 1` (see
//!   `vir::vc::Query::script`), and `usize` `+ - *` and conversions into
//!   `usize` are reduced modulo 2^32, so they wrap as wasm32 does. A
//!   counterexample in that world says so (`usize_bits: 32`).
//! - **Shifts and bitwise operators** (#163) are bitvector operations at
//!   the type's width: `bvshl` (wrapping at a `u8` / `u16` width, as the C
//!   converts back), `bvashr` / `bvlshr`, `bvand`, `bvor`, `bvxor`, `bvnot`.
//!   A shift traps on a count outside `[0, width)` (the width of `usize`
//!   is 32 in the 32-bit world) and a signed `<<` on a value that doesn't
//!   fit, which shifting back exposes: `(x << n) >> n != x`.

use crate::vir::{ArithOp, BitOp, CmpOp, Expr, IntTy, Ty};

/// The SMT boolean that selects the 32-bit `usize` world.
pub(crate) const W32: &str = "w.usize32";

/// Encoder state: the side facts of everything encoded so far.
#[derive(Debug, Default)]
pub(crate) struct Encoder {
    /// Short-circuit guards in force.
    guards: Vec<String>,
    /// No-trap conditions, guarded by short-circuit context: safe to assume
    /// for an expression that was evaluated.
    pub traps: Vec<String>,
    /// The same conditions unguarded: what a goal must satisfy.
    pub traps_all: Vec<String>,
    /// No-undefined-behaviour conditions, unguarded. Never assumed.
    pub ub: Vec<String>,
}

impl Encoder {
    pub fn new() -> Self {
        Self::default()
    }

    fn guarded(&self, fact: String) -> String {
        if self.guards.is_empty() || crate::fault::active("bv-short-circuit-unguarded") {
            fact
        } else {
            format!("(=> {} {})", and_all(&self.guards), fact)
        }
    }

    fn trap(&mut self, fact: String) {
        let f = self.guarded(fact.clone());
        self.traps.push(f);
        self.traps_all.push(fact);
    }

    /// Record that the operation is defined only if `fact` holds. Its
    /// operands are evaluated first, so the fact matters only when they
    /// didn't trap: `since` is where the operands' trap facts start.
    fn undefined(&mut self, fact: String, since: usize) {
        let f = self.guarded(implies(&self.traps_all[since..], &fact));
        self.ub.push(f);
    }

    /// Encode `e` as an SMT term, collecting its side facts.
    pub fn encode(&mut self, e: &Expr) -> Result<String, String> {
        Ok(match e {
            Expr::Bool(b) => b.to_string(),
            Expr::Int(v, t) => bv_literal(*v, *t)?,
            Expr::Var(v) => v.name.clone(),
            Expr::Not(a) => format!("(not {})", self.encode(a)?),
            Expr::Neg(a, t) => {
                let since = self.traps_all.len();
                let x = self.encode(a)?;
                if t.signed && !crate::fault::active("bv-neg-min-defined") {
                    self.undefined(
                        format!("(distinct {} {})", x, bv_literal(t.min(), *t)?),
                        since,
                    );
                }
                format!("(bvneg {})", x)
            }
            Expr::Arith(op, a, b, t) => {
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                let f = arith_fn(*op, *t);
                if let Some(fact) = arith_trap(*op, &l, &r, *t)? {
                    self.trap(fact);
                }
                let res = format!("({} {} {})", f, l, r);
                // `usize` wraps at the target's width.
                if t.size && matches!(op, ArithOp::Add | ArithOp::Sub | ArithOp::Mul) {
                    wrap32(&res)
                } else {
                    res
                }
            }
            Expr::Cmp(op, a, b) => {
                let ty = a.ty();
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                let s = matches!(ty, Ty::Int(IntTy { signed: true, .. }))
                    && !crate::fault::active("bv-signed-cmp-unsigned");
                let f = match op {
                    CmpOp::Eq => "=",
                    CmpOp::Ne => "distinct",
                    CmpOp::Lt if s => "bvslt",
                    CmpOp::Le if s => "bvsle",
                    CmpOp::Gt if s => "bvsgt",
                    CmpOp::Ge if s => "bvsge",
                    CmpOp::Lt => "bvult",
                    CmpOp::Le => "bvule",
                    CmpOp::Gt => "bvugt",
                    CmpOp::Ge => "bvuge",
                };
                let f = match f {
                    "bvslt" if crate::fault::active("bv-lt-as-le") => "bvsle",
                    "bvult" if crate::fault::active("bv-lt-as-le") => "bvule",
                    f => f,
                };
                format!("({} {} {})", f, l, r)
            }
            Expr::And(a, b) | Expr::Or(a, b) => {
                let l = self.encode(a)?;
                let is_and = matches!(e, Expr::And(..));
                self.guards.push(if is_and {
                    l.clone()
                } else {
                    format!("(not {})", l)
                });
                let r = self.encode(b);
                self.guards.pop();
                format!("({} {} {})", if is_and { "and" } else { "or" }, l, r?)
            }
            Expr::Cast(a, from, to) => {
                let x = self.encode(a)?;
                let wide = if to.bits > from.bits {
                    let ext = if from.signed && !crate::fault::active("bv-cast-sign-extend") {
                        "sign_extend"
                    } else {
                        "zero_extend"
                    };
                    format!("((_ {} {}) {})", ext, to.bits - from.bits, x)
                } else if to.bits < from.bits {
                    format!("((_ extract {} 0) {})", to.bits - 1, x)
                } else {
                    x
                };
                // Into a `usize`: modulo 2^32 in the 32-bit world.
                if to.size && !from.size {
                    wrap32(&wide)
                } else {
                    wide
                }
            }
            Expr::Bit(op, a, b, t) => {
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                if let Some(fact) = shift_trap(*op, &l, &r, *t)? {
                    self.trap(fact);
                }
                let f = match op {
                    BitOp::And => "bvand",
                    BitOp::Or => "bvor",
                    BitOp::Xor => "bvxor",
                    BitOp::Shl => "bvshl",
                    BitOp::Shr if t.signed && !crate::fault::active("bv-shr-logical") => "bvashr",
                    BitOp::Shr => "bvlshr",
                };
                let res = format!("({} {} {})", f, l, r);
                // A `usize` `<<` wraps at the target's width.
                if t.size && *op == BitOp::Shl {
                    wrap32(&res)
                } else {
                    res
                }
            }
            Expr::BitNot(a, t) => {
                let x = self.encode(a)?;
                let res = format!("(bvnot {})", x);
                if t.size { wrap32(&res) } else { res }
            }
        })
    }
}

/// The condition under which the shift `l op r` at `t` does not trap in
/// the C fastC emits (#149, #163), or `None` for `& | ^`: the count is in
/// `[0, width)`, and a signed `<<` loses nothing (shifting the result back
/// gives `l`). This is the condition a removed shift check must be proven
/// to satisfy.
pub(crate) fn shift_trap(op: BitOp, l: &str, r: &str, t: IntTy) -> Result<Option<String>, String> {
    if !matches!(op, BitOp::Shl | BitOp::Shr) {
        return Ok(None);
    }
    let width = if t.size {
        format!(
            "(ite {} {} {})",
            W32,
            bv_literal(32, t)?,
            bv_literal(64, t)?
        )
    } else {
        bv_literal(t.bits as i128, t)?
    };
    let off_by_one = crate::fault::active("bv-shift-count-off-by-one");
    let count = if t.signed {
        format!(
            "(and (bvsge {} {}) ({} {} {}))",
            r,
            bv_literal(0, t)?,
            if off_by_one { "bvsle" } else { "bvslt" },
            r,
            width
        )
    } else {
        format!(
            "({} {} {})",
            if off_by_one { "bvule" } else { "bvult" },
            r,
            width
        )
    };
    Ok(Some(
        if op == BitOp::Shl && t.signed && !crate::fault::active("bv-shl-signed-overflow-dropped") {
            format!(
                "(and {} (= (bvashr (bvshl {} {}) {}) {}))",
                count, l, r, r, l
            )
        } else {
            count
        },
    ))
}

/// The SMT function of `op` at `t`.
fn arith_fn(op: ArithOp, t: IntTy) -> &'static str {
    match (op, t.signed) {
        (ArithOp::Add, _) => "bvadd",
        (ArithOp::Sub, _) => "bvsub",
        (ArithOp::Mul, _) => "bvmul",
        (ArithOp::Div, true) => "bvsdiv",
        (ArithOp::Div, false) => "bvudiv",
        (ArithOp::Rem, true) => "bvsrem",
        (ArithOp::Rem, false) => "bvurem",
    }
}

/// The condition under which the top operation `l op r` at `t` does not
/// trap in the C fastC emits, or `None` when it never traps: signed
/// `+ - *` overflow (`__builtin_*_overflow`), a zero divisor and signed
/// `MIN / -1` / `MIN % -1`. This is
/// the condition a removed check must be proven to satisfy (#63).
pub(crate) fn arith_trap(
    op: ArithOp,
    l: &str,
    r: &str,
    t: IntTy,
) -> Result<Option<String>, String> {
    let f = arith_fn(op, t);
    Ok(match op {
        ArithOp::Add if t.signed && crate::fault::active("bv-add-overflow-dropped") => None,
        ArithOp::Div | ArithOp::Rem if t.signed && crate::fault::active("bv-div-min-minus-one") => {
            Some(format!("(distinct {} {})", r, bv_literal(0, t)?))
        }
        ArithOp::Div | ArithOp::Rem if !t.signed && crate::fault::active("bv-div-zero-dropped") => {
            None
        }
        ArithOp::Add | ArithOp::Sub | ArithOp::Mul if t.signed => {
            // Exact iff the operation in a wider type agrees with the
            // sign-extended narrow result.
            let ext = if op == ArithOp::Mul && !crate::fault::active("bv-mul-overflow-narrow") {
                t.bits
            } else {
                1
            };
            let sx = |v: &str| format!("((_ sign_extend {}) {})", ext, v);
            Some(format!(
                "(= {} ({} {} {}))",
                sx(&format!("({} {} {})", f, l, r)),
                f,
                sx(l),
                sx(r)
            ))
        }
        // A zero divisor; signed, also `MIN / -1` and `MIN % -1` (#149).
        ArithOp::Div | ArithOp::Rem if t.signed => Some(format!(
            "(and (distinct {} {}) (not (and (= {} {}) (= {} {}))))",
            r,
            bv_literal(0, t)?,
            l,
            bv_literal(t.min(), t)?,
            r,
            bv_literal(-1, t)?
        )),
        ArithOp::Div | ArithOp::Rem => Some(format!("(distinct {} {})", r, bv_literal(0, t)?)),
        _ => None,
    })
}

/// A 64-bit `usize` value as the target computes it: reduced modulo 2^32
/// in the 32-bit world ([`W32`]), where every `usize` input is below
/// 2^32 and so `+ - *` on them wrap exactly like this.
fn wrap32(v: &str) -> String {
    if crate::fault::active("bv-usize-no-wrap32") {
        return v.to_string();
    }
    format!(
        "(ite {} ((_ zero_extend 32) ((_ extract 31 0) {})) {})",
        W32, v, v
    )
}

/// `(and c1 c2 ...)`, `c1` alone, or `true` for none.
pub(crate) fn and_all(conds: &[String]) -> String {
    match conds {
        [] => "true".to_string(),
        [one] => one.clone(),
        many => format!("(and {})", many.join(" ")),
    }
}

/// `(=> (and hyps) body)`, or `body` when there are no hypotheses.
pub(crate) fn implies(hyps: &[String], body: &str) -> String {
    if hyps.is_empty() {
        body.to_string()
    } else {
        format!("(=> {} {})", and_all(hyps), body)
    }
}

/// The bitvector constant `value` at type `t`; an error if it doesn't fit.
pub(crate) fn bv_literal(value: i128, t: IntTy) -> Result<String, String> {
    if value < t.min() || value > t.max() {
        return Err(format!("literal {} does not fit {}", value, t.name()));
    }
    let bits = value.rem_euclid(1i128 << t.bits);
    Ok(format!("(_ bv{} {})", bits, t.bits))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::Var;

    fn var(n: &str, t: IntTy) -> Expr {
        Expr::Var(Var {
            name: n.to_string(),
            ty: Ty::Int(t),
        })
    }

    #[test]
    fn signed_ops_trap_and_unsigned_ops_wrap() {
        let u32_ = IntTy::new(32, false);
        let mut enc = Encoder::new();
        enc.encode(&Expr::Arith(
            ArithOp::Add,
            Box::new(var("a", u32_)),
            Box::new(var("b", u32_)),
            u32_,
        ))
        .unwrap();
        assert!(enc.traps.is_empty() && enc.ub.is_empty());
        enc.encode(&Expr::Arith(
            ArithOp::Add,
            Box::new(var("x", IntTy::I32)),
            Box::new(var("y", IntTy::I32)),
            IntTy::I32,
        ))
        .unwrap();
        assert_eq!(enc.traps.len(), 1);
        assert!(enc.ub.is_empty());
    }

    #[test]
    fn signed_negation_is_undefined_not_a_trap() {
        let mut enc = Encoder::new();
        enc.encode(&Expr::Neg(Box::new(var("x", IntTy::I32)), IntTy::I32))
            .unwrap();
        assert!(enc.traps.is_empty());
        assert_eq!(enc.ub, vec!["(distinct x (_ bv2147483648 32))".to_string()]);
    }

    #[test]
    fn short_circuit_guards_only_assumable_trap_facts() {
        let mut enc = Encoder::new();
        let gt = Expr::Cmp(
            CmpOp::Gt,
            Box::new(var("x", IntTy::I32)),
            Box::new(Expr::Int(0, IntTy::I32)),
        );
        let sum = Expr::Cmp(
            CmpOp::Gt,
            Box::new(Expr::Arith(
                ArithOp::Add,
                Box::new(var("x", IntTy::I32)),
                Box::new(Expr::Int(1, IntTy::I32)),
                IntTy::I32,
            )),
            Box::new(Expr::Int(0, IntTy::I32)),
        );
        enc.encode(&Expr::Or(Box::new(gt), Box::new(sum))).unwrap();
        assert_eq!(enc.traps.len(), 1);
        assert!(
            enc.traps[0].starts_with("(=> (not (bvsgt x (_ bv0 32)))"),
            "{}",
            enc.traps[0]
        );
        assert!(enc.traps_all[0].starts_with("(= "), "{}", enc.traps_all[0]);
    }
}
