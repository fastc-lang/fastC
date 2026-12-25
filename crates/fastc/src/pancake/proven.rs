//! Which functions the HOL4 proof of the lowering covers (#234, M2b).
//!
//! `formal-hol4/pancake/vir_to_pan_stmtScript.sml` defines
//! `compile_stmt` / `compile_block` (and `vir_to_pan_expScript.sml`,
//! `compile_exp`), a transcription of what [`super::FnEmit`] emits for a
//! subset of VIR, and proves it correct against Pancake's semantics
//! (`compile_stmt_correct`): when VIR runs a statement to an outcome, the
//! emitted Pancake ends the same way, a trap included (the `fc_trap` FFI
//! call). [`covered`] tells whether a function's body is inside that
//! subset, so that a reader of the output knows which functions the proof
//! speaks about.
//!
//! What "covered" means, and does not:
//!
//! - it is decided on the VIR the backend lowers, by the same case split
//!   as the HOL4 definitions (`compile_block` returns `SOME` exactly for
//!   these functions' bodies);
//! - the proof is about the HOL4 transcription, not this Rust code: that
//!   the two emit the same Pancake (up to the parser's source
//!   annotations) is by review until M2c checks it;
//! - it is about the body's statements, from a state that holds the
//!   function's variables: the prologue (declarations, parameters), calls
//!   and the composition with the Pancake compiler's theorem are not
//!   proven yet (RFC 0013, tracking table).

use crate::vir::{ArithOp, CheckGoal, Expr, Function, IntTy, Stmt};

/// `Ok` when `f`'s body is inside the proven translation; otherwise the
/// first construct that is not, as a phrase.
pub fn covered(f: &Function) -> Result<(), String> {
    if !f.requires.is_empty() {
        return Err("a @requires (contract checks are not proven yet)".into());
    }
    if !f.ensures.is_empty() {
        return Err("an @ensures (contract checks are not proven yet)".into());
    }
    let body = f
        .body
        .as_ref()
        .map_err(|_| "a body the verification IR does not model".to_string())?;
    block(body)
}

fn block(b: &[Stmt]) -> Result<(), String> {
    b.iter().try_for_each(stmt)
}

/// `compile_stmt`.
fn stmt(s: &Stmt) -> Result<(), String> {
    match s {
        Stmt::Assign { value, .. } | Stmt::Eval(value) => expr(value),
        Stmt::If { cond, then_, else_ } => {
            expr(cond)?;
            block(then_)?;
            block(else_)
        }
        Stmt::Return(v) => v.as_ref().map_or(Ok(()), expr),
        // Facts: nothing is emitted.
        Stmt::Assume(_) => Ok(()),
        Stmt::Check {
            goal: CheckGoal::Op(_),
            ..
        } => Ok(()),
        Stmt::Check { .. } => Err("a bounds check".into()),
        Stmt::Break | Stmt::Continue => Ok(()),
        Stmt::Loop(l) => {
            if !l.invariants.is_empty() {
                return Err("an @invariant (contract checks are not proven yet)".into());
            }
            if breaks(&l.step) || super::continues(&l.step) {
                return Err("a break or continue in a loop's step".into());
            }
            if !l.step.is_empty() && super::continues(&l.body) {
                return Err("a loop whose body continues and whose step is not empty".into());
            }
            expr(&l.cond)?;
            block(&l.body)?;
            block(&l.step)
        }
        Stmt::Call { .. } => Err("a call".into()),
        Stmt::Assert { .. } => Err("an @assert or refinement check".into()),
        Stmt::Ghost { .. } => Err("ghost code".into()),
    }
}

/// Does `body` break its own loop (not a nested one)?
fn breaks(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Break => true,
        Stmt::If { then_, else_, .. } => breaks(then_) || breaks(else_),
        _ => false,
    })
}

/// The casts `cast_exp` covers: those that keep the bits or mask them.
fn keeps_bits(from: IntTy, to: IntTy) -> bool {
    (from.bits == to.bits && from.signed == to.signed)
        || (from.bits < to.bits && (to.signed || !from.signed))
        || to.bits >= 64
}

fn cast_ok(from: IntTy, to: IntTy) -> bool {
    keeps_bits(from, to) || !to.signed
}

/// `compile_pure`: lowered to a Pancake expression with no statement.
fn pure(e: &Expr) -> bool {
    match e {
        Expr::Bool(_) | Expr::Int(..) | Expr::Var(_) => true,
        Expr::Not(a) => pure(a),
        Expr::Cmp(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) => pure(a) && pure(b),
        Expr::Cast(a, from, to) => cast_ok(*from, *to) && pure(a),
        Expr::Wrap(op, a, b, t) => {
            !t.signed
                && matches!(op, ArithOp::Add | ArithOp::Sub | ArithOp::Mul)
                && pure_atom(a)
                && pure_atom(b)
        }
        _ => false,
    }
}

/// Pure, and lowered to a name or a literal (`is_atom`).
fn pure_atom(e: &Expr) -> bool {
    match e {
        Expr::Bool(_) | Expr::Int(..) | Expr::Var(_) => true,
        Expr::Cast(a, from, to) => keeps_bits(*from, *to) && pure_atom(a),
        _ => false,
    }
}

/// `compile_exp`.
fn expr(e: &Expr) -> Result<(), String> {
    if pure(e) {
        return Ok(());
    }
    match e {
        Expr::Not(a) => expr(a),
        Expr::Cmp(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) => {
            expr(a)?;
            expr(b)
        }
        Expr::Cast(a, from, to) => {
            if cast_ok(*from, *to) {
                expr(a)
            } else {
                Err("a narrowing cast to a signed type".into())
            }
        }
        Expr::Neg(a, t) => {
            if t.signed {
                expr(a)
            } else {
                Err("unsigned negation".into())
            }
        }
        Expr::Arith(op, a, b, t) => {
            if !t.signed {
                return Err(match op {
                    ArithOp::Div | ArithOp::Rem => "unsigned / or %",
                    _ => "checked unsigned + - *",
                }
                .into());
            }
            match op {
                ArithOp::Add | ArithOp::Sub => {}
                ArithOp::Mul if t.bits <= 32 => {}
                ArithOp::Mul => return Err("64-bit signed * (fc_smul64)".into()),
                ArithOp::Div | ArithOp::Rem => return Err("signed / or %".into()),
            }
            expr(a)?;
            expr(b)
        }
        Expr::Wrap(..) => Err("wrapping arithmetic outside the pure fragment".into()),
        Expr::Bit(..) | Expr::BitNot(..) => Err("a bitwise operator or a shift".into()),
        Expr::BitCast(..) => Err("bit_cast".into()),
        _ => Err("an expression outside the integer core".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::{Ty, Var};

    fn int(v: i128) -> Expr {
        Expr::Int(v, IntTy::I32)
    }

    fn var(n: &str) -> Expr {
        Expr::Var(Var {
            name: n.into(),
            ty: Ty::Int(IntTy::I32),
        })
    }

    #[test]
    fn checked_signed_arithmetic_is_covered() {
        let add = Expr::Arith(
            ArithOp::Add,
            Box::new(var("a")),
            Box::new(int(1)),
            IntTy::I32,
        );
        assert_eq!(expr(&add), Ok(()));
        let mul64 = Expr::Arith(
            ArithOp::Mul,
            Box::new(var("a")),
            Box::new(var("b")),
            IntTy::new(64, true),
        );
        assert!(expr(&mul64).unwrap_err().contains("fc_smul64"));
        let div = Expr::Arith(
            ArithOp::Div,
            Box::new(var("a")),
            Box::new(var("b")),
            IntTy::I32,
        );
        assert!(expr(&div).is_err());
    }

    #[test]
    fn unsigned_arithmetic_requires_wrapping_and_atoms() {
        let u = IntTy::new(32, false);
        let x = Expr::Var(Var {
            name: "x".into(),
            ty: Ty::Int(u),
        });
        let checked = Expr::Arith(ArithOp::Add, Box::new(x.clone()), Box::new(x.clone()), u);
        assert!(expr(&checked).is_err());
        let atoms = Expr::Wrap(ArithOp::Add, Box::new(x.clone()), Box::new(x.clone()), u);
        assert_eq!(expr(&atoms), Ok(()));
        let nested = Expr::Wrap(ArithOp::Add, Box::new(atoms), Box::new(x), u);
        assert!(expr(&nested).is_err());
    }
}
