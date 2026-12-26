//! Which functions the HOL4 proof of the lowering covers (#234, M2b).
//!
//! `formal-hol4/pancake/vir_to_pan_stmtScript.sml` defines
//! `compile_stmt` / `compile_block` / `compile_fun` (and
//! `vir_to_pan_expScript.sml`, `compile_exp`), a transcription of what
//! `super::FnEmit` emits for a subset of VIR, and proves it correct
//! against Pancake's semantics: when VIR runs a function's body to an
//! outcome, the emitted Pancake ends the same way, a trap included (the
//! `fc_trap` FFI call). `vir_to_pan_funScript.sml` adds the function
//! prologue (declarations, parameters) and calls between compiled
//! functions, by induction on VIR's derivation (`compile_fun_correct`,
//! `compile_block_correct`). [`covered_all`] tells which functions are
//! inside that subset, so that a reader of the output knows which
//! functions the proof speaks about.
//!
//! What "covered" means, and does not:
//!
//! - it is decided on the VIR the backend lowers, by the same case split
//!   as the HOL4 definitions (`compile_fun` returns `SOME` for these
//!   functions), and for calls by the HOL4 `code_rel`: a covered function
//!   calls only covered functions (itself included), with a modelled
//!   argument of the matching type per parameter, and stores a call's
//!   result only in a destination of the corresponding type;
//! - the proof is about the HOL4 transcription, not this Rust code: that
//!   the two emit the same Pancake (up to the parser's source annotations
//!   and the order of the declarations) is by review, and the
//!   differential test `the_proven_fragment_runs_the_same_with_both_backends`
//!   compares the two backends on random programs of the fragment;
//! - the HOL4 theorems also assume that the program is well-typed (VIR's
//!   typing, which the front end establishes) and that `fc_trap` does not
//!   return (its C stub exits);
//! - the whole-program step (the entry point, `main`'s I/O) and the
//!   composition with the Pancake compiler's theorem are not proven yet
//!   (RFC 0013, tracking table).

use std::collections::HashMap;

use crate::vir::{ArithOp, CheckGoal, Expr, Function, IntTy, Stmt, Ty};

/// For each function of `fns` (mangled name), `Ok` when it is inside the
/// proven translation, otherwise the first construct that is not, as a
/// phrase. The covered set is the largest in which every function's own
/// body is covered (`covered`) and every call goes to a function of the
/// set, with argument types matching the callee's parameters and each
/// destination matching its result type (a function may
/// call itself, or functions that call it back): the HOL4 `code_rel`.
pub fn covered_all(fns: &HashMap<String, &Function>) -> HashMap<String, Result<(), String>> {
    let mut out: HashMap<String, Result<(), String>> = HashMap::new();
    let mut calls: HashMap<String, Vec<Call>> = HashMap::new();
    for (name, f) in fns {
        let mut cs = Vec::new();
        match covered(f, &mut cs) {
            Ok(()) => {
                out.insert(name.clone(), Ok(()));
                calls.insert(name.clone(), cs);
            }
            Err(why) => {
                out.insert(name.clone(), Err(why));
            }
        }
    }
    // Remove, until none changes, every function that calls one outside
    // the set or calls one the wrong way.
    loop {
        let mut changed = false;
        let mut names: Vec<&String> = calls.keys().collect();
        names.sort();
        let mut removed = Vec::new();
        for name in names {
            if out[name].is_err() {
                continue;
            }
            for c in &calls[name] {
                let why = match (fns.get(&c.callee), out.get(&c.callee)) {
                    (Some(g), Some(Ok(()))) => {
                        if c.args.len() != g.params.len() {
                            Some(format!(
                                "a call to `{}` without one modelled argument per parameter",
                                c.callee.replace("__", "::")
                            ))
                        } else if c.args.iter().copied().ne(g.params.iter().map(|p| p.var.ty)) {
                            Some(format!(
                                "a call to `{}` with mismatched argument types",
                                c.callee.replace("__", "::")
                            ))
                        } else if c.dest.is_some() && !g.returns_value {
                            Some(format!(
                                "a call that stores the result of `{}`, which returns no value",
                                c.callee.replace("__", "::")
                            ))
                        } else if c.dest.is_some() && c.dest != g.result.as_ref().map(|v| v.ty) {
                            Some(format!(
                                "a call to `{}` with a mismatched destination type",
                                c.callee.replace("__", "::")
                            ))
                        } else {
                            None
                        }
                    }
                    _ => Some(format!(
                        "a call to `{}`, which is not in the proven translation",
                        c.callee.replace("__", "::")
                    )),
                };
                if let Some(why) = why {
                    removed.push((name.clone(), why));
                    break;
                }
            }
        }
        for (name, why) in removed {
            out.insert(name, Err(why));
            changed = true;
        }
        if !changed {
            return out;
        }
    }
}

/// The types required by `stmt_ok`'s LIST_REL and dest_ok premises.
struct Call {
    callee: String,
    args: Vec<Ty>,
    dest: Option<Ty>,
}

/// `Ok` when `f`'s own body is inside the proven translation
/// (`compile_fun`, `fun_ok` but for the callees); its calls are pushed on
/// `calls`. Otherwise the first construct that is not, as a phrase.
fn covered(f: &Function, calls: &mut Vec<Call>) -> Result<(), String> {
    if !f.requires.is_empty() {
        return Err("a @requires (contract checks are not proven yet)".into());
    }
    if !f.ensures.is_empty() {
        return Err("an @ensures (contract checks are not proven yet)".into());
    }
    // `params_ok`: every parameter modelled, at its position, under its
    // own name.
    for (i, p) in f.params.iter().enumerate() {
        if p.index != i || f.params[..i].iter().any(|q| q.var.name == p.var.name) {
            return Err("a parameter the verification IR does not model".into());
        }
    }
    if f.params.iter().any(|p| !wf_ty(p.var.ty)) || f.result.as_ref().is_some_and(|v| !wf_ty(v.ty))
    {
        return Err("a signature outside the HOL4 integer and boolean types".into());
    }
    if f.returns_value != f.result.is_some() {
        return Err("a result the verification IR does not model".into());
    }
    let body = f
        .body
        .as_ref()
        .map_err(|_| "a body the verification IR does not model".to_string())?;
    let mut cx = Cx {
        result: f.result.as_ref().map(|v| v.ty),
        calls,
    };
    cx.block(body)
}

struct Cx<'c> {
    /// `stmt_ok`'s result type `rt`.
    result: Option<Ty>,
    calls: &'c mut Vec<Call>,
}

impl Cx<'_> {
    fn block(&mut self, b: &[Stmt]) -> Result<(), String> {
        b.iter().try_for_each(|s| self.stmt(s))
    }

    /// `compile_stmt` (and `stmt_ok` for returns and calls).
    fn stmt(&mut self, s: &Stmt) -> Result<(), String> {
        match s {
            Stmt::Assign { var, value } if var.ty != value.ty() => {
                Err("an assignment with a mismatched type".into())
            }
            Stmt::Assign { value, .. } | Stmt::Eval(value) => expr(value),
            Stmt::If { cond, .. } if cond.ty() != Ty::Bool => Err("a non-boolean condition".into()),
            Stmt::If { cond, then_, else_ } => {
                expr(cond)?;
                self.block(then_)?;
                self.block(else_)
            }
            Stmt::Return(None) if self.result.is_some() => {
                Err("a return without a value in a function that returns one".into())
            }
            Stmt::Return(Some(_)) if self.result.is_none() => {
                Err("a return with a value in a function that returns none".into())
            }
            Stmt::Return(Some(e)) if Some(e.ty()) != self.result => {
                Err("a return with a mismatched result type".into())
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
                if l.cond.ty() != Ty::Bool {
                    return Err("a non-boolean loop condition".into());
                }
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
                self.block(&l.body)?;
                self.block(&l.step)
            }
            Stmt::Call {
                callee,
                args,
                elems,
                dest,
                ..
            } => {
                let k = super::key(callee);
                if super::builtin(&k).is_some() {
                    return Err(format!(
                        "a call to `{}` (an FFI call passing memory)",
                        callee
                    ));
                }
                if elems.iter().any(Option::is_some) {
                    return Err("a call that passes slice elements".into());
                }
                let mut types = Vec::with_capacity(args.len());
                for a in args {
                    let a = a
                        .as_ref()
                        .ok_or("a call argument the verification IR does not model")?;
                    expr(a)?;
                    types.push(a.ty());
                }
                self.calls.push(Call {
                    callee: k,
                    args: types,
                    dest: dest.as_ref().map(|v| v.ty),
                });
                Ok(())
            }
            Stmt::Assert { .. } => Err("an @assert or refinement check".into()),
            Stmt::Ghost { .. } => Err("ghost code".into()),
        }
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

/// `virIntsTheory.wf_ity` and `vir_to_panTheory.wf_ty`.
fn wf_ty(ty: Ty) -> bool {
    match ty {
        Ty::Bool => true,
        Ty::Int(t) if t.size => t == IntTy::USIZE,
        Ty::Int(t) => matches!(t.bits, 8 | 16 | 32 | 64),
        Ty::Elems(_) | Ty::Float(_) => false,
    }
}

/// Check operand annotations even on the `compile_pure` fast path.
fn typed(e: &Expr) -> bool {
    if !wf_ty(e.ty()) {
        return false;
    }
    match e {
        Expr::Bool(_) | Expr::Var(_) => true,
        Expr::Int(value, t) => (t.min()..=t.max()).contains(value),
        Expr::Not(a) => a.ty() == Ty::Bool && typed(a),
        Expr::Neg(a, t) | Expr::Cast(a, t, _) => a.ty() == Ty::Int(*t) && typed(a),
        Expr::And(a, b) | Expr::Or(a, b) => {
            a.ty() == Ty::Bool && b.ty() == Ty::Bool && typed(a) && typed(b)
        }
        Expr::Cmp(_, a, b) => a.ty() == b.ty() && typed(a) && typed(b),
        Expr::Arith(_, a, b, t) | Expr::Wrap(_, a, b, t) => {
            a.ty() == Ty::Int(*t) && a.ty() == b.ty() && typed(a) && typed(b)
        }
        _ => true, // Rejected with a specific reason by compile_exp below.
    }
}

fn expr(e: &Expr) -> Result<(), String> {
    if !typed(e) {
        return Err("an expression with types outside the HOL4 typing rules".into());
    }
    compile_exp(e)
}

/// `compile_exp`.
fn compile_exp(e: &Expr) -> Result<(), String> {
    if pure(e) {
        return Ok(());
    }
    match e {
        Expr::Not(a) => compile_exp(a),
        Expr::Cmp(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) => {
            compile_exp(a)?;
            compile_exp(b)
        }
        Expr::Cast(a, from, to) => {
            if cast_ok(*from, *to) {
                compile_exp(a)
            } else {
                Err("a narrowing cast to a signed type".into())
            }
        }
        Expr::Neg(a, t) => {
            if t.signed {
                compile_exp(a)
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
            compile_exp(a)?;
            compile_exp(b)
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
    fn coverage_requires_typed_calls_and_returns() {
        let i32_var = |name: &str| Var {
            name: name.into(),
            ty: Ty::Int(IntTy::I32),
        };
        let id = Function {
            name: "id".into(),
            params: vec![crate::vir::Param {
                source: "x".into(),
                index: 0,
                var: i32_var("x"),
            }],
            result: Some(i32_var("result")),
            requires: vec![],
            ensures: vec![],
            body: Ok(vec![Stmt::Return(Some(var("x")))]),
            returns_value: true,
            params_stable: true,
            param_facts: vec![],
            abstracted: None,
            assumed: vec![],
            tags: false,
            result_elems: None,
            result_payload: None,
            pure_callees: vec![],
            len_note: None,
            decreases: None,
            inlined: vec![],
        };
        let caller = |name: &str, callee: &str, arg: Expr, dest: Option<Ty>| Function {
            name: name.into(),
            body: Ok(vec![
                Stmt::Call {
                    site: 0..1,
                    callee: callee.into(),
                    args: vec![Some(arg)],
                    elems: vec![None],
                    dest: dest.map(|ty| Var {
                        name: "tmp".into(),
                        ty,
                    }),
                },
                Stmt::Return(Some(var("x"))),
            ]),
            ..id.clone()
        };
        let mut wrong_return = id.clone();
        wrong_return.name = "wrong_return".into();
        wrong_return.body = Ok(vec![Stmt::Return(Some(Expr::Bool(true)))]);
        let functions = [
            id.clone(),
            caller("good", "id", int(1), Some(Ty::Int(IntTy::I32))),
            caller("discarded", "id", int(1), None),
            caller("bad_arg", "id", Expr::Bool(false), None),
            caller("bad_dest", "id", int(1), Some(Ty::Bool)),
            caller("indirect", "bad_arg", int(1), None),
            wrong_return,
        ];
        let coverage = covered_all(&functions.iter().map(|f| (f.name.clone(), f)).collect());
        for name in ["id", "good", "discarded"] {
            assert_eq!(coverage[name], Ok(()), "{name}");
        }
        for name in ["bad_arg", "bad_dest", "indirect", "wrong_return"] {
            assert!(coverage[name].is_err(), "{name}");
        }
    }

    #[test]
    fn malformed_types_are_outside_the_proof_even_for_pure_expressions() {
        assert!(expr(&Expr::Not(Box::new(int(1)))).is_err());
        assert!(expr(&Expr::Int(1, IntTy::new(24, false))).is_err());
        assert!(expr(&Expr::Int(256, IntTy::new(8, false))).is_err());
        assert!(expr(&Expr::Int(-129, IntTy::new(8, true))).is_err());
        assert!(expr(&Expr::Int(-128, IntTy::new(8, true))).is_ok());
        assert!(expr(&Expr::Int(1, IntTy::USIZE)).is_ok());
        assert!(expr(&Expr::Cast(Box::new(int(1)), IntTy::USIZE, IntTy::USIZE)).is_err());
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
        let i64_ty = IntTy::new(64, true);
        let mul64 = Expr::Arith(
            ArithOp::Mul,
            Box::new(Expr::Int(2, i64_ty)),
            Box::new(Expr::Int(3, i64_ty)),
            i64_ty,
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
