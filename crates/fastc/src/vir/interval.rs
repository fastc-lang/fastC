//! Interval tier (#21): cheap abstract interpretation over VIR, run before
//! Z3.
//!
//! Every integer is tracked as a range `[lo, hi]` of mathematical values
//! and every bool as "may be true / may be false". The body runs forward
//! once. Branch conditions of the form `x op e`, `!c`, `a && b` and
//! `a || b` narrow the ranges on each side of an `if`, and the two sides
//! are joined afterwards. An obligation is proven when its goal evaluates
//! to "definitely true" at every point it is checked. The rules are those
//! of `docs/vir.md`:
//!
//! - code that ran didn't trap, so a signed result is clamped to its type;
//! - a goal must not trap, so its signed arithmetic must fit outright;
//! - nothing may be undefined: a negation that could see `MIN`, or a
//!   division that could see `MIN / -1`, makes the obligation unprovable
//!   here;
//! - the right side of `&&` / `||` is checked for traps and undefined
//!   behaviour in the unnarrowed state, as if lowering hoisted its checks
//!   (it did before v1.0; it no longer does, so this is conservative).
//!
//! The analysis is sound but incomplete. It is relational about nothing
//! (`result >= a` after `return a` is out of reach), and whatever it can't
//! prove goes to Z3.

use std::collections::HashMap;

use super::{ArithOp, CheckGoal, CmpOp, Expr, Function, IntTy, Site, Stmt, Ty, Var};
use crate::ast::Span;

/// A range of mathematical integer values, `lo <= hi`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Iv {
    lo: i128,
    hi: i128,
}

impl Iv {
    fn full(t: IntTy) -> Iv {
        Iv {
            lo: t.min(),
            hi: t.max(),
        }
    }

    fn within(self, t: IntTy) -> bool {
        self.lo >= t.min() && self.hi <= t.max()
    }

    fn contains(self, v: i128) -> bool {
        self.lo <= v && v <= self.hi
    }

    fn meet(self, o: Iv) -> Option<Iv> {
        let r = Iv {
            lo: self.lo.max(o.lo),
            hi: self.hi.min(o.hi),
        };
        (r.lo <= r.hi).then_some(r)
    }

    fn hull(self, o: Iv) -> Iv {
        Iv {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        }
    }
}

/// An abstract value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Val {
    Int(Iv),
    /// May be true, may be false.
    Bool(bool, bool),
}

impl Val {
    fn top(ty: Ty) -> Val {
        match ty {
            Ty::Bool => Val::Bool(true, true),
            Ty::Int(t) => Val::Int(Iv::full(t)),
        }
    }

    fn join(self, o: Val) -> Option<Val> {
        match (self, o) {
            (Val::Int(a), Val::Int(b)) => Some(Val::Int(a.hull(b))),
            (Val::Bool(t1, f1), Val::Bool(t2, f2)) => Some(Val::Bool(t1 || t2, f1 || f2)),
            _ => None,
        }
    }
}

/// Why evaluation stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// A side condition could not be ruled out: not provable here.
    Unprovable,
    /// Every execution traps here: nothing after it runs.
    Unreachable,
}

/// Code that ran (its traps are assumed) or a goal (its traps must be
/// ruled out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Exec,
    Goal,
}

type Env = HashMap<String, Val>;

fn eval(e: &Expr, env: &Env, mode: Mode) -> Result<Val, Stop> {
    Ok(match e {
        Expr::Bool(b) => Val::Bool(*b, !*b),
        Expr::Int(v, t) => {
            if !(Iv { lo: *v, hi: *v }).within(*t) {
                return Err(Stop::Unprovable);
            }
            Val::Int(Iv { lo: *v, hi: *v })
        }
        Expr::Var(v) => *env.get(&v.name).ok_or(Stop::Unprovable)?,
        Expr::Not(a) => match eval(a, env, mode)? {
            Val::Bool(t, f) => Val::Bool(f, t),
            _ => return Err(Stop::Unprovable),
        },
        Expr::Neg(a, t) => {
            let a = int(eval(a, env, mode)?)?;
            if t.signed {
                if a.contains(t.min()) {
                    return Err(Stop::Unprovable);
                }
                Val::Int(Iv {
                    lo: -a.hi,
                    hi: -a.lo,
                })
            } else if a == (Iv { lo: 0, hi: 0 }) {
                Val::Int(a)
            } else if a.lo > 0 {
                let m = 1i128 << t.bits;
                Val::Int(Iv {
                    lo: m - a.hi,
                    hi: m - a.lo,
                })
            } else {
                Val::Int(Iv::full(*t))
            }
        }
        Expr::Arith(op, a, b, t) => {
            let a = int(eval(a, env, mode)?)?;
            let b = int(eval(b, env, mode)?)?;
            Val::Int(arith(*op, a, b, *t, mode)?)
        }
        Expr::Cmp(op, a, b) => {
            let (a, b) = (eval(a, env, mode)?, eval(b, env, mode)?);
            match (a, b) {
                (Val::Int(a), Val::Int(b)) => {
                    let (t, f) = cmp(*op, a, b);
                    Val::Bool(t, f)
                }
                (Val::Bool(t1, f1), Val::Bool(t2, f2)) => {
                    let same = (t1 && t2) || (f1 && f2);
                    let diff = (t1 && f2) || (f1 && t2);
                    match op {
                        CmpOp::Eq => Val::Bool(same, diff),
                        CmpOp::Ne => Val::Bool(diff, same),
                        _ => return Err(Stop::Unprovable),
                    }
                }
                _ => return Err(Stop::Unprovable),
            }
        }
        Expr::And(a, b) | Expr::Or(a, b) => {
            let is_and = matches!(e, Expr::And(..));
            let (t1, f1) = boolean(eval(a, env, mode)?)?;
            // Evaluated in the unnarrowed state, as if lowering hoisted the
            // right side's checks (conservative since v1.0's #56).
            let (t2, f2) = match eval(b, env, mode) {
                Ok(v) => boolean(v)?,
                // Under short-circuit evaluation this side may not run.
                Err(Stop::Unreachable) if mode == Mode::Exec => (false, false),
                Err(s) => return Err(s),
            };
            if is_and {
                Val::Bool(t1 && t2, f1 || f2)
            } else {
                Val::Bool(t1 || t2, f1 && f2)
            }
        }
        Expr::Cast(a, _from, to) => {
            let a = int(eval(a, env, mode)?)?;
            Val::Int(if a.within(*to) { a } else { Iv::full(*to) })
        }
    })
}

fn int(v: Val) -> Result<Iv, Stop> {
    match v {
        Val::Int(i) => Ok(i),
        _ => Err(Stop::Unprovable),
    }
}

fn boolean(v: Val) -> Result<(bool, bool), Stop> {
    match v {
        Val::Bool(t, f) => Ok((t, f)),
        _ => Err(Stop::Unprovable),
    }
}

/// `(may be true, may be false)` for `a op b`.
fn cmp(op: CmpOp, a: Iv, b: Iv) -> (bool, bool) {
    let overlap = a.lo <= b.hi && b.lo <= a.hi;
    let both_same_point = a.lo == a.hi && b.lo == b.hi && a.lo == b.lo;
    match op {
        CmpOp::Lt => (a.lo < b.hi, a.hi >= b.lo),
        CmpOp::Le => (a.lo <= b.hi, a.hi > b.lo),
        CmpOp::Gt => (a.hi > b.lo, a.lo <= b.hi),
        CmpOp::Ge => (a.hi >= b.lo, a.lo < b.hi),
        CmpOp::Eq => (overlap, !both_same_point),
        CmpOp::Ne => (!both_same_point, overlap),
    }
}

fn arith(op: ArithOp, a: Iv, b: Iv, t: IntTy, mode: Mode) -> Result<Iv, Stop> {
    let full = Iv::full(t);
    let corners = |f: fn(i128, i128) -> Option<i128>, xs: [i128; 2], ys: [i128; 2]| {
        let mut out: Option<Iv> = None;
        for x in xs {
            for y in ys {
                let v = f(x, y)?;
                out = Some(match out {
                    None => Iv { lo: v, hi: v },
                    Some(i) => i.hull(Iv { lo: v, hi: v }),
                });
            }
        }
        out
    };
    let exact = match op {
        ArithOp::Add => {
            a.lo.checked_add(b.lo)
                .zip(a.hi.checked_add(b.hi))
                .map(|(lo, hi)| Iv { lo, hi })
        }
        ArithOp::Sub => {
            a.lo.checked_sub(b.hi)
                .zip(a.hi.checked_sub(b.lo))
                .map(|(lo, hi)| Iv { lo, hi })
        }
        ArithOp::Mul => corners(i128::checked_mul, [a.lo, a.hi], [b.lo, b.hi]),
        ArithOp::Div | ArithOp::Rem => {
            if b.contains(0) && mode == Mode::Goal {
                return Err(Stop::Unprovable);
            }
            if t.signed && a.contains(t.min()) && b.contains(-1) {
                return Err(Stop::Unprovable);
            }
            // Divisors other than 0, by sign.
            let parts: Vec<Iv> = [
                Iv {
                    lo: b.lo,
                    hi: b.hi.min(-1),
                },
                Iv {
                    lo: b.lo.max(1),
                    hi: b.hi,
                },
            ]
            .into_iter()
            .filter(|p| p.lo <= p.hi)
            .collect();
            if parts.is_empty() {
                // The divisor is always 0: this always traps.
                return Err(Stop::Unreachable);
            }
            let mut out: Option<Iv> = None;
            for p in parts {
                let r = if op == ArithOp::Div {
                    corners(i128::checked_div, [a.lo, a.hi], [p.lo, p.hi])
                } else {
                    let m = p.lo.abs().max(p.hi.abs()) - 1;
                    Some(Iv {
                        lo: if a.lo >= 0 { 0 } else { a.lo.max(-m) },
                        hi: if a.hi <= 0 { 0 } else { a.hi.min(m) },
                    })
                };
                out = match (out, r) {
                    (_, None) => None,
                    (None, Some(r)) => Some(r),
                    (Some(o), Some(r)) => Some(o.hull(r)),
                };
            }
            out
        }
    };
    let traps = t.signed || matches!(op, ArithOp::Div | ArithOp::Rem);
    match exact {
        Some(x) if x.within(t) => Ok(x),
        // Unsigned + - * wrap.
        _ if !t.signed && !matches!(op, ArithOp::Div | ArithOp::Rem) => Ok(full),
        _ if traps && mode == Mode::Goal => Err(Stop::Unprovable),
        // Code that ran didn't trap: its result fits.
        Some(x) => x.meet(full).ok_or(Stop::Unreachable),
        None => Ok(full),
    }
}

/// Narrow `env` assuming `cond` evaluates to `truth`. `None` when that is
/// impossible.
fn refine(env: &Env, cond: &Expr, truth: bool) -> Option<Env> {
    match eval(cond, env, Mode::Exec) {
        Ok(Val::Bool(t, f)) if !(if truth { t } else { f }) => return None,
        Err(Stop::Unreachable) => return None,
        _ => {}
    }
    match cond {
        Expr::Not(a) => refine(env, a, !truth),
        Expr::Var(v) if v.ty == Ty::Bool => {
            let mut out = env.clone();
            out.insert(v.name.clone(), Val::Bool(truth, !truth));
            Some(out)
        }
        Expr::And(a, b) if truth => refine(&refine(env, a, true)?, b, true),
        Expr::Or(a, b) if !truth => refine(&refine(env, a, false)?, b, false),
        Expr::And(a, b) => join_opt(
            refine(env, a, false),
            refine(env, a, true).and_then(|e| refine(&e, b, false)),
        ),
        Expr::Or(a, b) => join_opt(
            refine(env, a, true),
            refine(env, a, false).and_then(|e| refine(&e, b, true)),
        ),
        Expr::Cmp(op, l, r) => {
            let op = if truth { *op } else { negate(*op) };
            let mut out = env.clone();
            if let (Expr::Var(x), Ok(Val::Int(bound))) = (&**l, eval(r, env, Mode::Exec)) {
                narrow(&mut out, x, op, bound)?;
            }
            if let (Expr::Var(y), Ok(Val::Int(bound))) = (&**r, eval(l, &out, Mode::Exec)) {
                narrow(&mut out, y, flip(op), bound)?;
            }
            Some(out)
        }
        _ => Some(env.clone()),
    }
}

/// `!(a op b)` as `a op' b`.
fn negate(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Lt => CmpOp::Ge,
        CmpOp::Le => CmpOp::Gt,
        CmpOp::Gt => CmpOp::Le,
        CmpOp::Ge => CmpOp::Lt,
        CmpOp::Eq => CmpOp::Ne,
        CmpOp::Ne => CmpOp::Eq,
    }
}

/// `a op b` as `b op' a`.
fn flip(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Lt => CmpOp::Gt,
        CmpOp::Le => CmpOp::Ge,
        CmpOp::Gt => CmpOp::Lt,
        CmpOp::Ge => CmpOp::Le,
        other => other,
    }
}

/// Narrow `x` so that `x op v` can hold for some `v` in `bound`.
fn narrow(env: &mut Env, x: &Var, op: CmpOp, bound: Iv) -> Option<()> {
    let Some(Val::Int(cur)) = env.get(&x.name).copied() else {
        return Some(());
    };
    let next = match op {
        CmpOp::Lt => cur.meet(Iv {
            lo: i128::MIN,
            hi: bound.hi - 1,
        })?,
        CmpOp::Le => cur.meet(Iv {
            lo: i128::MIN,
            hi: bound.hi,
        })?,
        CmpOp::Gt => cur.meet(Iv {
            lo: bound.lo + 1,
            hi: i128::MAX,
        })?,
        CmpOp::Ge => cur.meet(Iv {
            lo: bound.lo,
            hi: i128::MAX,
        })?,
        CmpOp::Eq => cur.meet(bound)?,
        CmpOp::Ne if bound.lo == bound.hi => {
            let c = bound.lo;
            let mut n = cur;
            if n.lo == c {
                n.lo += 1;
            }
            if n.hi == c {
                n.hi -= 1;
            }
            (n.lo <= n.hi).then_some(n)?
        }
        CmpOp::Ne => cur,
    };
    env.insert(x.name.clone(), Val::Int(next));
    Some(())
}

fn join(a: &Env, b: &Env) -> Env {
    a.iter()
        .filter_map(|(k, v)| Some((k.clone(), v.join(*b.get(k)?)?)))
        .collect()
}

fn join_opt(a: Option<Env>, b: Option<Env>) -> Option<Env> {
    match (a, b) {
        (Some(a), Some(b)) => Some(join(&a, &b)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// What is being proven.
enum Goal<'a> {
    Ensures {
        goal: &'a Expr,
        result: Option<&'a Var>,
    },
    Call {
        site: &'a Span,
        params: &'a [(usize, Var)],
        requires: &'a Expr,
    },
    /// The `Assert` at this site.
    Point(&'a Site),
    /// The safety check at this site (#63, #88).
    Check(&'a Site),
}

/// Does the safety check `goal` hold in `env`? Its operands ran (their
/// traps are assumed); only the check's own condition is the goal.
/// `Err(Stop::Unreachable)`: no execution gets this far.
fn check_holds(goal: &CheckGoal, env: &Env) -> Result<bool, Stop> {
    match goal {
        CheckGoal::Op(Expr::Arith(op, a, b, t)) => {
            let a = int(eval(a, env, Mode::Exec)?)?;
            let b = int(eval(b, env, Mode::Exec)?)?;
            Ok(arith(*op, a, b, *t, Mode::Goal).is_ok())
        }
        CheckGoal::Op(Expr::Neg(a, t)) => {
            let a = int(eval(a, env, Mode::Exec)?)?;
            Ok(!(t.signed && a.contains(t.min())))
        }
        CheckGoal::Op(_) => Ok(false),
        CheckGoal::InRange { index, len } => {
            let i = int(eval(index, env, Mode::Exec)?)?;
            Ok(i.lo >= 0 && i.hi < *len)
        }
    }
}

/// Is `goal` definitely true (without traps or undefined behaviour)?
fn holds(goal: &Expr, env: &Env) -> bool {
    matches!(eval(goal, env, Mode::Goal), Ok(Val::Bool(true, false)))
}

/// Run `stmts` from `env`. `Ok(None)`: no execution falls through.
/// `Err(())`: a check failed.
fn exec(stmts: &[Stmt], env: Env, goal: &Goal<'_>) -> Result<Option<Env>, ()> {
    let mut env = env;
    for s in stmts {
        let ran = |e: &Expr, env: &Env| match eval(e, env, Mode::Exec) {
            Ok(v) => Ok(Some(v)),
            Err(Stop::Unreachable) => Ok(None),
            Err(Stop::Unprovable) => Err(()),
        };
        match s {
            Stmt::Assign { var, value } => {
                let Some(v) = ran(value, &env)? else {
                    return Ok(None);
                };
                env.insert(var.name.clone(), v);
            }
            Stmt::Eval(e) => {
                if ran(e, &env)?.is_none() {
                    return Ok(None);
                }
            }
            Stmt::Assume(e) => {
                if ran(e, &env)?.is_none() {
                    return Ok(None);
                }
                match refine(&env, e, true) {
                    Some(n) => env = n,
                    None => return Ok(None),
                }
            }
            Stmt::If { cond, then_, else_ } => {
                if ran(cond, &env)?.is_none() {
                    return Ok(None);
                }
                let t = match refine(&env, cond, true) {
                    Some(e) => exec(then_, e, goal)?,
                    None => None,
                };
                let f = match refine(&env, cond, false) {
                    Some(e) => exec(else_, e, goal)?,
                    None => None,
                };
                match join_opt(t, f) {
                    Some(n) => env = n,
                    None => return Ok(None),
                }
            }
            Stmt::Call {
                site, args, dest, ..
            } => {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        Some(a) => match ran(a, &env)? {
                            Some(v) => vals.push(Some(v)),
                            None => return Ok(None),
                        },
                        None => vals.push(None),
                    }
                }
                if let Goal::Call {
                    site: target,
                    params,
                    requires,
                } = goal
                    && *target == site
                {
                    let mut callee = Env::new();
                    for (pos, var) in params.iter() {
                        let Some(Some(v)) = vals.get(*pos) else {
                            return Err(());
                        };
                        callee.insert(var.name.clone(), *v);
                    }
                    if !holds(requires, &callee) {
                        return Err(());
                    }
                }
                if let Some(d) = dest {
                    env.insert(d.name.clone(), Val::top(d.ty));
                }
            }
            Stmt::Assert { site, cond } => {
                if let Goal::Point(target) = goal
                    && *target == site
                    && !holds(cond, &env)
                {
                    return Err(());
                }
                if ran(cond, &env)?.is_none() {
                    return Ok(None);
                }
                match refine(&env, cond, true) {
                    Some(n) => env = n,
                    None => return Ok(None),
                }
            }
            Stmt::Check { site, goal: check } => {
                if let Goal::Check(target) = goal
                    && *target == site
                {
                    return match check_holds(check, &env) {
                        Ok(true) | Err(Stop::Unreachable) => Ok(None),
                        Ok(false) | Err(Stop::Unprovable) => Err(()),
                    };
                }
            }
            Stmt::Ghost { var, value } => {
                // Nothing is assumed about ghost code: it must not trap.
                match eval(value, &env, Mode::Goal) {
                    Ok(v) => {
                        env.insert(var.name.clone(), v);
                    }
                    Err(_) => return Err(()),
                }
            }
            // Loops are left to Z3.
            Stmt::Loop(_) | Stmt::Break | Stmt::Continue => return Err(()),
            Stmt::Return(value) => {
                let v = match value {
                    Some(e) => match ran(e, &env)? {
                        Some(v) => Some(v),
                        None => return Ok(None),
                    },
                    None => None,
                };
                if let Goal::Ensures { goal, result } = goal {
                    let mut at = env.clone();
                    if let (Some(r), Some(v)) = (result, v) {
                        at.insert(r.name.clone(), v);
                    }
                    if !holds(goal, &at) {
                        return Err(());
                    }
                }
                return Ok(None);
            }
        }
    }
    Ok(Some(env))
}

fn entry(f: &Function) -> Env {
    f.params
        .iter()
        .map(|p| (p.var.name.clone(), Val::top(p.var.ty)))
        .collect()
}

/// `@requires[i]` holds for every input.
pub fn requires(f: &Function, i: usize) -> bool {
    f.requires[i].as_ref().is_ok_and(|g| holds(g, &entry(f)))
}

/// Every `return` of `f` satisfies `@ensures[i]`, assuming `extra` on
/// entry. Needs a modelled body.
pub fn ensures(f: &Function, i: usize, extra: &[Expr]) -> bool {
    let (Ok(goal), Ok(body)) = (f.ensures[i].as_ref(), f.body.as_ref()) else {
        return false;
    };
    let g = Goal::Ensures {
        goal,
        result: f.result.as_ref(),
    };
    let mut stmts: Vec<Stmt> = extra.iter().cloned().map(Stmt::Assume).collect();
    stmts.extend(body.iter().cloned());
    match exec(&stmts, entry(f), &g) {
        Err(()) => false,
        Ok(None) => true,
        // Falling off the end: invalid for a function returning a value;
        // a void function must satisfy the clause there too.
        Ok(Some(env)) => !f.returns_value && holds(goal, &env),
    }
}

/// The `Assert` at `site` holds in `f`'s modelled body.
pub fn point(f: &Function, site: &Site) -> bool {
    let Ok(body) = f.body.as_ref() else {
        return false;
    };
    exec(body, entry(f), &Goal::Point(site)).is_ok()
}

/// The safety check at `site` never fires in `f`'s modelled body.
pub fn check(f: &Function, site: &Site) -> bool {
    let Ok(body) = f.body.as_ref() else {
        return false;
    };
    exec(body, entry(f), &Goal::Check(site)).is_ok()
}

/// The callee's `requires` holds at `site` in `caller`'s modelled body.
pub fn call(caller: &Function, site: &Span, params: &[(usize, Var)], requires: &Expr) -> bool {
    let Ok(body) = caller.body.as_ref() else {
        return false;
    };
    let g = Goal::Call {
        site,
        params,
        requires,
    };
    exec(body, entry(caller), &g).is_ok()
}

/// The callee's `requires` holds for arguments evaluated at `caller`'s
/// entry, under its `@requires`.
pub fn call_at_entry(caller: &Function, params: &[(Var, Expr)], requires: &Expr) -> bool {
    let assumes: Vec<Stmt> = caller
        .param_facts
        .iter()
        .cloned()
        .chain(
            caller
                .requires
                .iter()
                .filter_map(|r| r.as_ref().ok().cloned()),
        )
        .map(Stmt::Assume)
        .collect();
    let none = Goal::Ensures {
        goal: &Expr::Bool(true),
        result: None,
    };
    let env = match exec(&assumes, entry(caller), &none) {
        Ok(Some(env)) => env,
        // No input passes the caller's @requires: nothing to check.
        Ok(None) => return true,
        Err(()) => return false,
    };
    let mut callee = Env::new();
    for (var, arg) in params {
        match eval(arg, &env, Mode::Exec) {
            Ok(v) => {
                callee.insert(var.name.clone(), v);
            }
            Err(Stop::Unreachable) => return true,
            Err(Stop::Unprovable) => return false,
        }
    }
    holds(requires, &callee)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x() -> Expr {
        Expr::Var(Var {
            name: "x".into(),
            ty: Ty::Int(IntTy::I32),
        })
    }

    fn lit(v: i128) -> Expr {
        Expr::Int(v, IntTy::I32)
    }

    fn env() -> Env {
        [("x".to_string(), Val::top(Ty::Int(IntTy::I32)))]
            .into_iter()
            .collect()
    }

    #[test]
    fn executed_signed_arithmetic_is_clamped_but_goals_must_fit() {
        let sub = Expr::Arith(ArithOp::Sub, Box::new(lit(0)), Box::new(x()), IntTy::I32);
        let neg_env = refine(
            &env(),
            &Expr::Cmp(CmpOp::Lt, Box::new(x()), Box::new(lit(0))),
            true,
        )
        .unwrap();
        // 0 - x for x in [MIN, -1] is [1, 2^31]; having run, it is [1, MAX].
        assert_eq!(
            eval(&sub, &neg_env, Mode::Exec),
            Ok(Val::Int(Iv {
                lo: 1,
                hi: i32::MAX as i128
            }))
        );
        // As a goal it could trap (x = MIN), so it is not provable.
        assert_eq!(eval(&sub, &neg_env, Mode::Goal), Err(Stop::Unprovable));
    }

    #[test]
    fn negation_of_min_is_never_assumed_away() {
        let neg = Expr::Neg(Box::new(x()), IntTy::I32);
        assert_eq!(eval(&neg, &env(), Mode::Exec), Err(Stop::Unprovable));
    }

    #[test]
    fn unsigned_overflow_wraps_to_the_full_range() {
        let u = IntTy {
            bits: 32,
            signed: false,
        };
        let a = Iv { lo: 1, hi: u.max() };
        assert_eq!(arith(ArithOp::Add, a, a, u, Mode::Goal), Ok(Iv::full(u)));
    }

    #[test]
    fn safety_checks_hold_only_when_the_operation_cannot_trap() {
        let small = refine(
            &env(),
            &Expr::And(
                Box::new(Expr::Cmp(CmpOp::Ge, Box::new(x()), Box::new(lit(0)))),
                Box::new(Expr::Cmp(CmpOp::Lt, Box::new(x()), Box::new(lit(4)))),
            ),
            true,
        )
        .unwrap();
        let inc = CheckGoal::Op(Expr::Arith(
            ArithOp::Add,
            Box::new(x()),
            Box::new(lit(1)),
            IntTy::I32,
        ));
        assert_eq!(check_holds(&inc, &small), Ok(true));
        assert_eq!(check_holds(&inc, &env()), Ok(false));
        let neg = CheckGoal::Op(Expr::Neg(Box::new(x()), IntTy::I32));
        assert_eq!(check_holds(&neg, &small), Ok(true));
        assert_eq!(check_holds(&neg, &env()), Ok(false));
        let in4 = CheckGoal::InRange { index: x(), len: 4 };
        assert_eq!(check_holds(&in4, &small), Ok(true));
        let in3 = CheckGoal::InRange { index: x(), len: 3 };
        assert_eq!(check_holds(&in3, &small), Ok(false));
        assert_eq!(check_holds(&in4, &env()), Ok(false));
    }

    #[test]
    fn division_by_a_possible_zero_is_a_goal_failure() {
        let a = Iv { lo: 0, hi: 10 };
        let b = Iv { lo: 0, hi: 2 };
        assert_eq!(
            arith(ArithOp::Div, a, b, IntTy::I32, Mode::Goal),
            Err(Stop::Unprovable)
        );
        assert_eq!(
            arith(ArithOp::Div, a, b, IntTy::I32, Mode::Exec),
            Ok(Iv { lo: 0, hi: 10 })
        );
    }
}
