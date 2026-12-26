//! Interval tier (#21, #94): cheap abstract interpretation over VIR, run
//! before Z3.
//!
//! Every integer is tracked as a range `[lo, hi]` of mathematical values
//! and every bool as "may be true / may be false". The body runs forward.
//! Branch conditions of the form `x op e`, `!c`, `a && b` and `a || b`
//! narrow the ranges on each side of an `if`, and the two sides are joined
//! afterwards. An obligation is proven when its goal evaluates to
//! "definitely true" at every point it is checked. The rules are those of
//! `docs/vir.md`:
//!
//! - code that ran didn't trap, so a signed result is clamped to its type;
//! - a goal must not trap, so its signed arithmetic must fit outright;
//! - nothing may be undefined: a negation that could see `MIN` makes the
//!   obligation unprovable here (signed `MIN / -1` and `MIN % -1` trap,
//!   since 1.3);
//! - the right side of `&&` / `||` is checked for traps and undefined
//!   behaviour in the unnarrowed state, as if lowering hoisted its checks
//!   (it did before v1.0; it no longer does, so this is conservative).
//!
//! **Loops** (#94) run to a fixpoint at their head. Each round assumes
//! the loop's invariants and its refined variables' facts (the C checks
//! them there, or they were proven), runs the condition, the body and the
//! step, and joins the state at the back edge into the head. A bound that
//! keeps growing is *widened* to the next threshold: a constant of the
//! function (or one more or less than it), or else the bound of the
//! variable's type, so the iteration ends. One *narrowing* round then
//! recovers what widening overshot, and is kept only if it is still a
//! post-fixpoint. Goals inside the loop are checked in a last round, from
//! the final head state, which covers every iteration.
//!
//! **`usize`** is checked at both of its widths, as in `discharge::bv`:
//! the analysis runs with 64-bit `usize` and, when the function uses
//! `usize`, again with 32-bit `usize`. In each run it is an unsigned type
//! of that width, which wraps.
//!
//! **Shifts and bitwise operators** (#163) follow the body's rules: a
//! shift count outside the width, or a signed `<<` that overflows, traps
//! (assumed not to have happened in code that ran, required of a goal),
//! and `& | ^ ~` give the bounds their operands allow.
//!
//! The analysis is sound but incomplete. It is relational only about
//! strict inequalities between two variables that a branch established
//! (`i < s.len`, kept until either is assigned), which is what a guarded
//! index into a slice needs (#155); `result >= a` after `return a` is out
//! of reach, and whatever it can't prove goes to Z3.

use std::collections::HashMap;

use super::{ArithOp, BitOp, CheckGoal, CmpOp, Expr, Function, IntTy, Loop, Site, Stmt, Ty, Var};
use crate::ast::Span;

/// A range of mathematical integer values, `lo <= hi`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Iv {
    lo: i128,
    hi: i128,
}

impl Iv {
    fn within(self, r: Iv) -> bool {
        self.lo >= r.lo && self.hi <= r.hi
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
    /// The elements of a slice (RFC 0012): not tracked.
    Elems,
    /// A float (RFC 0020): not tracked. Every float operation is left to
    /// the SMT tier, so only a variable's value can be one.
    Float,
}

impl Val {
    fn join(self, o: Val) -> Option<Val> {
        match (self, o) {
            (Val::Int(a), Val::Int(b)) => Some(Val::Int(a.hull(b))),
            (Val::Bool(t1, f1), Val::Bool(t2, f2)) => Some(Val::Bool(t1 || t2, f1 || f2)),
            (Val::Elems, Val::Elems) => Some(Val::Elems),
            (Val::Float, Val::Float) => Some(Val::Float),
            _ => None,
        }
    }

    /// Is every value of `self` also a value of `o`?
    fn le(self, o: Val) -> bool {
        match (self, o) {
            (Val::Int(a), Val::Int(b)) => a.within(b),
            (Val::Bool(t1, f1), Val::Bool(t2, f2)) => (!t1 || t2) && (!f1 || f2),
            (Val::Elems, Val::Elems) | (Val::Float, Val::Float) => true,
            _ => false,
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

/// Variable ranges, and the facts `x < y` known between two variables,
/// under keys made by [`lt_key`] (never a variable's name) holding
/// `Val::Bool(true, false)`. Joins keep a fact only when both sides have
/// it, and assigning either variable drops it.
type Env = HashMap<String, Val>;

/// Prefix of the key of a fact `x < y`.
const LT: &str = "\u{0}lt";

/// The key of the fact `x < y`.
fn lt_key(x: &str, y: &str) -> String {
    format!("{}\u{0}{}\u{0}{}", LT, x, y)
}

/// Is `x < y` known?
fn known_lt(env: &Env, x: &str, y: &str) -> bool {
    env.contains_key(&lt_key(x, y))
}

/// Set `name` to `v`, forgetting every fact about its old value.
fn set(env: &mut Env, name: &str, v: Val) {
    if env.keys().any(|k| k.starts_with(LT)) && !crate::fault::active("iv-lt-fact-kept") {
        env.retain(|k, _| !k.starts_with(LT) || k.split('\u{0}').skip(2).all(|part| part != name));
    }
    env.insert(name.to_string(), v);
}

/// Rounds of a loop's fixpoint that widen to thresholds; after them,
/// growing bounds go straight to their type's bounds, so the fixpoint
/// takes at most a couple more rounds per variable.
const THRESHOLD_ROUNDS: usize = 12;

/// Rounds of a loop's fixpoint before giving up (a backstop).
const MAX_ROUNDS: usize = 200;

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

/// Where `break` and `continue` lead, for the innermost loop.
#[derive(Default)]
struct Exits {
    brk: Option<Env>,
    cont: Option<Env>,
}

/// One run of the analysis over a function.
struct An<'a> {
    goal: Goal<'a>,
    /// The 32-bit `usize` world (see the module docs).
    w32: bool,
    /// Are goals checked? Off while a loop's head state is still growing.
    checking: bool,
    /// Widening thresholds: the function's constants, each `- 1`, `+ 0`
    /// and `+ 1`, sorted.
    thresholds: Vec<i128>,
    /// The type of every integer variable, for widening to its bounds.
    types: HashMap<String, IntTy>,
    exits: Vec<Exits>,
}

/// `[min, max]` of `t` in a world.
fn full(t: IntTy, w32: bool) -> Iv {
    Iv {
        lo: t.min(),
        hi: if t.size && w32 {
            IntTy::SIZE_MAX_ALL
        } else {
            t.max()
        },
    }
}

fn top(ty: Ty, w32: bool) -> Val {
    match ty {
        Ty::Bool => Val::Bool(true, true),
        Ty::Int(t) => Val::Int(full(t, w32)),
        Ty::Elems(_) => Val::Elems,
        Ty::Float(_) => Val::Float,
    }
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

impl An<'_> {
    fn eval(&self, e: &Expr, env: &Env, mode: Mode) -> Result<Val, Stop> {
        Ok(match e {
            Expr::Bool(b) => Val::Bool(*b, !*b),
            Expr::Int(v, t) => {
                if !(Iv { lo: *v, hi: *v }).within(full(*t, self.w32)) {
                    return Err(Stop::Unprovable);
                }
                Val::Int(Iv { lo: *v, hi: *v })
            }
            Expr::Var(v) => *env.get(&v.name).ok_or(Stop::Unprovable)?,
            Expr::Not(a) => match self.eval(a, env, mode)? {
                Val::Bool(t, f) => Val::Bool(f, t),
                _ => return Err(Stop::Unprovable),
            },
            Expr::Neg(a, t) => {
                let a = int(self.eval(a, env, mode)?)?;
                if t.size {
                    return Err(Stop::Unprovable);
                }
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
                } else if mode == Mode::Goal {
                    // Unsigned `-x` traps unless `x` is 0 (RFC 0033).
                    return Err(Stop::Unprovable);
                } else if a.contains(0) {
                    // It ran, so `x` was 0.
                    Val::Int(Iv { lo: 0, hi: 0 })
                } else {
                    return Err(Stop::Unreachable);
                }
            }
            Expr::Arith(op, a, b, t) => {
                let a = int(self.eval(a, env, mode)?)?;
                let b = int(self.eval(b, env, mode)?)?;
                Val::Int(self.arith(*op, a, b, *t, mode)?)
            }
            Expr::Wrap(op, a, b, t) => {
                let a = int(self.eval(a, env, mode)?)?;
                let b = int(self.eval(b, env, mode)?)?;
                Val::Int(self.wrapping(*op, a, b, *t)?)
            }
            Expr::Cmp(op, x, y) => {
                let (a, b) = (self.eval(x, env, mode)?, self.eval(y, env, mode)?);
                match (a, b) {
                    (Val::Int(a), Val::Int(b)) => {
                        let (t, f) = cmp(*op, a, b);
                        // A known `x < y` (or `y < x`) decides it.
                        let known = match (&**x, &**y) {
                            (Expr::Var(vx), Expr::Var(vy)) if known_lt(env, &vx.name, &vy.name) => {
                                Some(matches!(op, CmpOp::Lt | CmpOp::Le | CmpOp::Ne))
                            }
                            (Expr::Var(vx), Expr::Var(vy)) if known_lt(env, &vy.name, &vx.name) => {
                                Some(matches!(op, CmpOp::Gt | CmpOp::Ge | CmpOp::Ne))
                            }
                            _ => None,
                        };
                        match known {
                            Some(v) => Val::Bool(v, !v),
                            None => Val::Bool(t, f),
                        }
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
                let (t1, f1) = boolean(self.eval(a, env, mode)?)?;
                // Evaluated in the unnarrowed state, as if lowering hoisted
                // the right side's checks (conservative since v1.0's #56).
                let (t2, f2) = match self.eval(b, env, mode) {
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
            Expr::Cast(a, _, to) => {
                let a = int(self.eval(a, env, mode)?)?;
                let range = full(*to, self.w32);
                // A value that doesn't fit wraps (to an unsigned type,
                // `usize` included) or is implementation-defined (to a
                // signed one, which VIR only allows when it always fits).
                if a.within(range) {
                    Val::Int(a)
                } else if crate::fault::active("iv-cast-clamped") {
                    Val::Int(a.meet(range).unwrap_or(range))
                } else {
                    Val::Int(range)
                }
            }
            // The same bits as `to`: the value when it is one of `to`'s.
            Expr::BitCast(a, _, to) => {
                let a = int(self.eval(a, env, mode)?)?;
                let range = full(*to, self.w32);
                Val::Int(if a.within(range) { a } else { range })
            }
            Expr::Bit(op, a, b, t) => {
                let a = int(self.eval(a, env, mode)?)?;
                let b = int(self.eval(b, env, mode)?)?;
                Val::Int(self.bit(*op, a, b, *t, mode)?)
            }
            Expr::BitNot(a, t) => {
                let a = int(self.eval(a, env, mode)?)?;
                let range = full(*t, self.w32);
                // `~x` is `-x - 1` signed, `MAX - x` unsigned.
                Val::Int(if t.signed {
                    Iv {
                        lo: -a.hi - 1,
                        hi: -a.lo - 1,
                    }
                } else {
                    Iv {
                        lo: range.hi - a.hi,
                        hi: range.hi - a.lo,
                    }
                })
            }
            // Elements are not tracked: a read is any value of its type,
            // once its index is in range (RFC 0012).
            Expr::Select {
                arr,
                index,
                len,
                elem,
            } => {
                self.eval(arr, env, mode)?;
                self.element(index, len, env, mode)?;
                Val::Int(full(*elem, self.w32))
            }
            Expr::Store {
                arr,
                index,
                len,
                value,
                ..
            } => {
                self.eval(arr, env, mode)?;
                self.element(index, len, env, mode)?;
                self.eval(value, env, mode)?;
                Val::Elems
            }
            Expr::Quant {
                all,
                var,
                lo,
                hi,
                body,
            } => self.quant(*all, var, lo, hi, body, env, mode)?,
            // Floats (RFC 0020) are the SMT tier's: this tier proves
            // nothing that evaluates one.
            Expr::Float(..)
            | Expr::FNeg(..)
            | Expr::FArith(..)
            | Expr::FCast(..)
            | Expr::FTest(..)
            | Expr::Bits(..)
            | Expr::FromBits(..) => return Err(Stop::Unprovable),
            // A call inlined into a contract (RFC 0023).
            Expr::Let { var, value, body } => {
                let v = self.eval(value, env, mode)?;
                let mut inner = env.clone();
                inner.insert(var.name.clone(), v);
                self.eval(body, &inner, mode)?
            }
            // Decided only when the condition is: the branch it takes.
            Expr::Ite { cond, then_, else_ } => match boolean(self.eval(cond, env, mode)?)? {
                (true, false) => self.eval(then_, env, mode)?,
                (false, true) => self.eval(else_, env, mode)?,
                _ => return Err(Stop::Unprovable),
            },
            // A callee's `@requires`: a goal must show it holds; code that
            // ran had it hold.
            Expr::Guard { cond, body } => {
                match boolean(self.eval(cond, env, mode)?)? {
                    (true, false) => {}
                    (false, true) => return Err(Stop::Unreachable),
                    _ if mode == Mode::Goal => return Err(Stop::Unprovable),
                    _ => {}
                }
                self.eval(body, env, mode)?
            }
        })
    }

    /// An element index `index` into a slice of length `len`: in range,
    /// which a goal must show and code that ran had.
    fn element(&self, index: &Expr, len: &Expr, env: &Env, mode: Mode) -> Result<(), Stop> {
        let i = int(self.eval(index, env, mode)?)?;
        let n = int(self.eval(len, env, mode)?)?;
        let below = match (index, len) {
            (Expr::Var(x), Expr::Var(y)) => known_lt(env, &x.name, &y.name),
            _ => false,
        };
        let in_range = i.lo >= 0 && (below || i.hi < n.lo);
        if mode == Mode::Goal && !in_range && !crate::fault::active("iv-select-unchecked") {
            return Err(Stop::Unprovable);
        }
        if i.hi < 0 || i.lo >= n.hi {
            // Always out of range: this always traps.
            return Err(Stop::Unreachable);
        }
        Ok(())
    }

    /// `forall(var in lo..hi, body)` / `exists(..)` (RFC 0012). Decided
    /// only when the range is empty, or when the body has one value for
    /// every index in it (and, for a goal, never traps): anything else is
    /// left to Z3.
    #[allow(clippy::too_many_arguments)]
    fn quant(
        &self,
        all: bool,
        var: &Var,
        lo: &Expr,
        hi: &Expr,
        body: &Expr,
        env: &Env,
        mode: Mode,
    ) -> Result<Val, Stop> {
        let l = int(self.eval(lo, env, mode)?)?;
        let h = int(self.eval(hi, env, mode)?)?;
        let Ty::Int(t) = var.ty else {
            return Err(Stop::Unprovable);
        };
        // May the range be empty, may it hold an index?
        let may_empty = h.lo <= l.hi;
        let may_hold = l.lo < h.hi;
        let unknown = Val::Bool(true, true);
        if !may_hold {
            return Ok(Val::Bool(all, !all));
        }
        let Some(range) = (Iv {
            lo: l.lo,
            hi: h.hi - 1,
        })
        .meet(full(t, self.w32)) else {
            return Ok(Val::Bool(all, !all));
        };
        let mut inner = env.clone();
        set(&mut inner, &var.name, Val::Int(range));
        if let Expr::Var(hv) = hi {
            inner.insert(lt_key(&var.name, &hv.name), Val::Bool(true, false));
        }
        let (t1, f1) = match self.eval(body, &inner, mode) {
            Ok(Val::Bool(t1, f1)) => (t1, f1),
            Ok(_) => return Err(Stop::Unprovable),
            // A goal's body must not trap; code that ran may have stopped
            // before an iteration that would.
            Err(e) if mode == Mode::Goal => return Err(e),
            Err(_) => return Ok(unknown),
        };
        Ok(if all {
            Val::Bool(may_empty || t1, may_hold && f1)
        } else {
            Val::Bool(may_hold && t1, may_empty || f1)
        })
    }

    /// A bitwise operator or a shift at `t` (#163). A shift's count must be
    /// in `[0, width)` and a signed `<<` must fit: required of a goal,
    /// assumed of code that ran.
    fn bit(&self, op: BitOp, a: Iv, b: Iv, t: IntTy, mode: Mode) -> Result<Iv, Stop> {
        let range = full(t, self.w32);
        let nonneg = a.lo >= 0 && b.lo >= 0;
        // The smallest `2^k - 1` at or above `v >= 0`.
        let ones = |v: i128| -> i128 {
            if v <= 0 {
                0
            } else {
                (1i128 << (128 - v.leading_zeros())) - 1
            }
        };
        match op {
            BitOp::And if nonneg => Ok(Iv {
                lo: 0,
                hi: a.hi.min(b.hi),
            }),
            BitOp::And if a.lo >= 0 => Ok(Iv { lo: 0, hi: a.hi }),
            BitOp::And if b.lo >= 0 => Ok(Iv { lo: 0, hi: b.hi }),
            BitOp::Or if nonneg => Ok(Iv {
                lo: a.lo.max(b.lo),
                hi: ones(a.hi.max(b.hi)),
            }),
            BitOp::Xor if nonneg => Ok(Iv {
                lo: 0,
                hi: ones(a.hi.max(b.hi)),
            }),
            BitOp::And | BitOp::Or | BitOp::Xor => Ok(range),
            BitOp::Shl | BitOp::Shr => {
                let width = if t.size && self.w32 {
                    32
                } else {
                    t.bits as i128
                };
                let valid = Iv {
                    lo: 0,
                    hi: width - 1,
                };
                if !b.within(valid) && mode == Mode::Goal {
                    return Err(Stop::Unprovable);
                }
                // Code that ran had its count in range.
                let n = b.meet(valid).ok_or(Stop::Unreachable)?;
                let mut out: Option<Iv> = None;
                for x in [a.lo, a.hi] {
                    for k in [n.lo, n.hi] {
                        let v = if op == BitOp::Shr {
                            x >> k
                        } else {
                            x.checked_mul(1i128 << k).ok_or(Stop::Unprovable)?
                        };
                        let p = Iv { lo: v, hi: v };
                        out = Some(out.map_or(p, |o| o.hull(p)));
                    }
                }
                let exact = out.expect("four corners");
                if exact.within(range) {
                    Ok(exact)
                } else if op == BitOp::Shl && !t.signed {
                    // Wraps.
                    Ok(range)
                } else if mode == Mode::Goal {
                    Err(Stop::Unprovable)
                } else {
                    // A signed `<<` that ran didn't overflow.
                    exact.meet(range).ok_or(Stop::Unreachable)
                }
            }
        }
    }

    /// Wrapping unsigned `a op b` (RFC 0033): the exact range when it
    /// fits, else every value of the type.
    fn wrapping(&self, op: ArithOp, a: Iv, b: Iv, t: IntTy) -> Result<Iv, Stop> {
        let range = full(t, self.w32);
        let exact = match op {
            ArithOp::Add => a.lo.checked_add(b.lo).zip(a.hi.checked_add(b.hi)),
            ArithOp::Sub => a.lo.checked_sub(b.hi).zip(a.hi.checked_sub(b.lo)),
            ArithOp::Mul if a.lo >= 0 && b.lo >= 0 => {
                a.lo.checked_mul(b.lo).zip(a.hi.checked_mul(b.hi))
            }
            _ => return Err(Stop::Unprovable),
        }
        .map(|(lo, hi)| Iv { lo, hi });
        Ok(match exact {
            Some(x) if x.within(range) => x,
            Some(x) if crate::fault::active("iv-unsigned-clamped") => {
                x.meet(range).unwrap_or(range)
            }
            _ => range,
        })
    }

    fn arith(&self, op: ArithOp, a: Iv, b: Iv, t: IntTy, mode: Mode) -> Result<Iv, Stop> {
        let range = full(t, self.w32);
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
                    .map(|(lo, hi)| Iv {
                        lo,
                        hi: if crate::fault::active("iv-add-hi-off-by-one") {
                            (hi - 1).max(lo)
                        } else {
                            hi
                        },
                    })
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
                // Signed `MIN / -1` and `MIN % -1` trap (#149). Code that
                // ran didn't (the quotient's range is clamped below).
                if t.signed && a.contains(t.min()) && b.contains(-1) && mode == Mode::Goal {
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
                        let m = p.lo.abs().max(p.hi.abs())
                            - if crate::fault::active("iv-rem-bound") {
                                2
                            } else {
                                1
                            };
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
        // Every operation here traps when its result doesn't fit: unsigned
        // `+ - *` too, since 1.6 (RFC 0033).
        match exact {
            Some(x) if x.within(range) => Ok(x),
            _ if !t.signed
                && !matches!(op, ArithOp::Div | ArithOp::Rem)
                && crate::fault::active("iv-unsigned-overflow-wraps") =>
            {
                Ok(range)
            }
            _ if mode == Mode::Goal => Err(Stop::Unprovable),
            // Code that ran didn't trap: its result fits.
            Some(x) => x.meet(range).ok_or(Stop::Unreachable),
            None => Ok(range),
        }
    }

    /// Narrow `env` assuming `cond` evaluates to `truth`. `None` when that
    /// is impossible.
    fn refine(&self, env: &Env, cond: &Expr, truth: bool) -> Option<Env> {
        match self.eval(cond, env, Mode::Exec) {
            Ok(Val::Bool(t, f)) if !(if truth { t } else { f }) => return None,
            Err(Stop::Unreachable) => return None,
            _ => {}
        }
        match cond {
            Expr::Not(a) => self.refine(env, a, !truth),
            Expr::Var(v) if v.ty == Ty::Bool => {
                let mut out = env.clone();
                out.insert(v.name.clone(), Val::Bool(truth, !truth));
                Some(out)
            }
            Expr::And(a, b) if truth => self.refine(&self.refine(env, a, true)?, b, true),
            Expr::Or(a, b) if !truth => self.refine(&self.refine(env, a, false)?, b, false),
            Expr::And(a, b) => join_opt(
                self.refine(env, a, false),
                self.refine(env, a, true)
                    .and_then(|e| self.refine(&e, b, false)),
            ),
            Expr::Or(a, b) => join_opt(
                self.refine(env, a, true),
                self.refine(env, a, false)
                    .and_then(|e| self.refine(&e, b, true)),
            ),
            Expr::Cmp(op, l, r) => {
                let op = if truth { *op } else { negate(*op) };
                let mut out = env.clone();
                // Remember `x < y` between two variables (#155).
                if let (Expr::Var(x), Expr::Var(y)) = (&**l, &**r)
                    && matches!(x.ty, Ty::Int(_))
                    && x.name != y.name
                {
                    match op {
                        CmpOp::Lt => {
                            out.insert(lt_key(&x.name, &y.name), Val::Bool(true, false));
                        }
                        CmpOp::Gt => {
                            out.insert(lt_key(&y.name, &x.name), Val::Bool(true, false));
                        }
                        _ => {}
                    }
                }
                if let (Expr::Var(x), Ok(Val::Int(bound))) = (&**l, self.eval(r, env, Mode::Exec)) {
                    narrow(&mut out, x, op, bound)?;
                }
                if let (Expr::Var(y), Ok(Val::Int(bound))) = (&**r, self.eval(l, &out, Mode::Exec))
                {
                    narrow(&mut out, y, flip(op), bound)?;
                }
                Some(out)
            }
            _ => Some(env.clone()),
        }
    }

    /// Does the safety check `goal` hold in `env`? Its operands ran
    /// (their traps are assumed); only the check's own condition is the
    /// goal. `Err(Stop::Unreachable)`: no execution gets this far.
    fn check_holds(&self, goal: &CheckGoal, env: &Env) -> Result<bool, Stop> {
        match goal {
            CheckGoal::Op(Expr::Arith(op, a, b, t)) => {
                let a = int(self.eval(a, env, Mode::Exec)?)?;
                let b = int(self.eval(b, env, Mode::Exec)?)?;
                Ok(self.arith(*op, a, b, *t, Mode::Goal).is_ok())
            }
            CheckGoal::Op(Expr::Neg(a, t)) => {
                let a = int(self.eval(a, env, Mode::Exec)?)?;
                Ok(if t.signed {
                    !a.contains(t.min())
                } else {
                    a == (Iv { lo: 0, hi: 0 })
                })
            }
            CheckGoal::Op(Expr::Bit(op, a, b, t)) => {
                let a = int(self.eval(a, env, Mode::Exec)?)?;
                let b = int(self.eval(b, env, Mode::Exec)?)?;
                Ok(self.bit(*op, a, b, *t, Mode::Goal).is_ok())
            }
            CheckGoal::Op(_) | CheckGoal::Unproven(_) => Ok(false),
            CheckGoal::InRange { index, len, .. } => {
                let i = int(self.eval(index, env, Mode::Exec)?)?;
                let n = int(self.eval(len, env, Mode::Exec)?)?;
                // `i < len` from a branch (#155), or by the bounds.
                let below = match (index, len) {
                    (Expr::Var(x), Expr::Var(y)) => known_lt(env, &x.name, &y.name),
                    _ => false,
                };
                if crate::fault::active("iv-bounds-le") {
                    return Ok(i.lo >= 0 && (below || i.hi <= n.lo));
                }
                Ok(i.lo >= 0 && (below || i.hi < n.lo))
            }
            // `lo <= hi <= len` (RFC 0022), from the bounds alone.
            CheckGoal::SubRange { lo, hi, len, .. } => {
                let l = int(self.eval(lo, env, Mode::Exec)?)?;
                let h = int(self.eval(hi, env, Mode::Exec)?)?;
                let n = int(self.eval(len, env, Mode::Exec)?)?;
                Ok(l.hi <= h.lo && h.hi <= n.lo)
            }
        }
    }

    /// Is `goal` definitely true (without traps or undefined behaviour)?
    fn holds(&self, goal: &Expr, env: &Env) -> bool {
        let mode = if crate::fault::active("iv-goal-exec-mode") {
            Mode::Exec
        } else {
            Mode::Goal
        };
        matches!(self.eval(goal, env, mode), Ok(Val::Bool(true, false)))
    }

    /// Evaluate code that runs: `Ok(None)` when it always traps.
    fn ran(&self, e: &Expr, env: &Env) -> Result<Option<Val>, ()> {
        match self.eval(e, env, Mode::Exec) {
            Ok(v) => Ok(Some(v)),
            Err(Stop::Unreachable) => Ok(None),
            Err(Stop::Unprovable) => Err(()),
        }
    }

    /// Run `stmts` from `env`. `Ok(None)`: no execution falls through.
    /// `Err(())`: a check failed, or something could be undefined.
    fn exec(&mut self, stmts: &[Stmt], env: Env) -> Result<Option<Env>, ()> {
        let mut env = env;
        for s in stmts {
            match s {
                Stmt::Assign { var, value } => {
                    let v = match self.ran(value, &env) {
                        Ok(Some(v)) => v,
                        Ok(None) => return Ok(None),
                        // The value of an inlined call (#285) this tier
                        // can't decide: any value of its type, as a call's
                        // result (the callee's own checks are its own).
                        Err(()) if has_inlined(value) => top(var.ty, self.w32),
                        Err(()) => return Err(()),
                    };
                    set(&mut env, &var.name, v);
                }
                Stmt::Eval(e) => {
                    if self.ran(e, &env)?.is_none() {
                        return Ok(None);
                    }
                }
                Stmt::Assume(e) => {
                    match self.ran(e, &env) {
                        Ok(Some(_)) => {}
                        Ok(None) => return Ok(None),
                        // The value of an inlined call (RFC 0023, #285)
                        // this tier can't decide: a fact it can't use,
                        // dropped (it then knows less, never more).
                        Err(()) if has_inlined(e) => continue,
                        Err(()) => return Err(()),
                    }
                    match self.refine(&env, e, true) {
                        Some(n) => env = n,
                        None => return Ok(None),
                    }
                }
                Stmt::If { cond, then_, else_ } => {
                    if self.ran(cond, &env)?.is_none() {
                        return Ok(None);
                    }
                    let t = match self.refine(&env, cond, true) {
                        Some(e) => self.exec(then_, e)?,
                        None => None,
                    };
                    let f = match self.refine(&env, cond, false) {
                        Some(e) => self.exec(else_, e)?,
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
                            Some(a) => match self.ran(a, &env)? {
                                Some(v) => vals.push(Some(v)),
                                None => return Ok(None),
                            },
                            None => vals.push(None),
                        }
                    }
                    if self.checking
                        && let Goal::Call {
                            site: target,
                            params,
                            requires,
                        } = &self.goal
                        && *target == site
                    {
                        let mut callee = Env::new();
                        for (pos, var) in params.iter() {
                            // A slice's elements are not tracked (RFC 0012).
                            if matches!(var.ty, Ty::Elems(_)) {
                                callee.insert(var.name.clone(), Val::Elems);
                                continue;
                            }
                            let Some(Some(v)) = vals.get(*pos) else {
                                return Err(());
                            };
                            callee.insert(var.name.clone(), *v);
                        }
                        if !self.holds(requires, &callee) {
                            return Err(());
                        }
                    }
                    if let Some(d) = dest {
                        set(&mut env, &d.name, top(d.ty, self.w32));
                    }
                }
                Stmt::Assert { site, cond } => {
                    if self.checking
                        && let Goal::Point(target) = &self.goal
                        && *target == site
                        && !self.holds(cond, &env)
                    {
                        return Err(());
                    }
                    if self.ran(cond, &env)?.is_none() {
                        return Ok(None);
                    }
                    match self.refine(&env, cond, true) {
                        Some(n) => env = n,
                        None => return Ok(None),
                    }
                }
                Stmt::Check { site, goal: check } => {
                    if self.checking
                        && let Goal::Check(target) = &self.goal
                        && *target == site
                    {
                        return match self.check_holds(check, &env) {
                            Ok(true) | Err(Stop::Unreachable) => Ok(None),
                            Ok(false) | Err(Stop::Unprovable) => Err(()),
                        };
                    }
                }
                Stmt::Ghost { var, value } => {
                    // Nothing is assumed about ghost code: it must not trap.
                    match self.eval(value, &env, Mode::Goal) {
                        Ok(v) => {
                            set(&mut env, &var.name, v);
                        }
                        Err(_) => return Err(()),
                    }
                }
                Stmt::Loop(l) => match self.run_loop(l, env)? {
                    Some(after) => env = after,
                    None => return Ok(None),
                },
                Stmt::Break => {
                    let x = self.exits.last_mut().ok_or(())?;
                    x.brk = join_opt(x.brk.take(), Some(env));
                    return Ok(None);
                }
                Stmt::Continue => {
                    let x = self.exits.last_mut().ok_or(())?;
                    x.cont = join_opt(x.cont.take(), Some(env));
                    return Ok(None);
                }
                Stmt::Return(value) => {
                    let v = match value {
                        Some(e) => match self.ran(e, &env)? {
                            Some(v) => Some(v),
                            None => return Ok(None),
                        },
                        None => None,
                    };
                    if self.checking
                        && let Goal::Ensures { goal, result } = &self.goal
                    {
                        let mut at = env.clone();
                        if let (Some(r), Some(v)) = (result, v) {
                            at.insert(r.name.clone(), v);
                        }
                        if !self.holds(goal, &at) {
                            return Err(());
                        }
                    }
                    return Ok(None);
                }
            }
        }
        Ok(Some(env))
    }

    /// One round of `l` from the head state `head`: the state at the back
    /// edge (after the step), and the state after the loop.
    fn round(&mut self, l: &Loop, head: &Env) -> Result<(Option<Env>, Option<Env>), ()> {
        // At the head: the refined variables' facts, then the invariants,
        // each like an `assume` (the C checks them there, or they were
        // proven).
        let facts: Vec<Stmt> = l
            .havoc
            .iter()
            .filter_map(|(_, fact)| fact.clone().map(Stmt::Assume))
            .chain(
                l.invariants
                    .iter()
                    .filter_map(|(_, inv)| inv.as_ref().ok().cloned().map(Stmt::Assume)),
            )
            .collect();
        let Some(h) = self.exec(&facts, head.clone())? else {
            return Ok((None, None));
        };
        // The checks of the condition's operations hold at this head (#403);
        // the head is a post-fixpoint when `checking` is on.
        for s in &l.cond_checks {
            if let Stmt::Check { site, goal: check } = s
                && self.checking
                && let Goal::Check(target) = &self.goal
                && *target == site
                && !matches!(
                    self.check_holds(check, &h),
                    Ok(true) | Err(Stop::Unreachable)
                )
            {
                return Err(());
            }
        }
        if self.ran(&l.cond, &h)?.is_none() {
            return Ok((None, None));
        }
        let leave = self.refine(&h, &l.cond, false);
        let enter = self.refine(&h, &l.cond, true);
        self.exits.push(Exits::default());
        let fell = match enter {
            Some(b) => self.exec(&l.body, b),
            None => Ok(None),
        };
        let exits = self.exits.pop().unwrap_or_default();
        let back = match join_opt(fell?, exits.cont) {
            Some(e) => self.exec(&l.step, e)?,
            None => None,
        };
        Ok((back, join_opt(leave, exits.brk)))
    }

    /// The head state of `l` entered from `entry`: a post-fixpoint, so it
    /// covers every iteration.
    fn head(&mut self, l: &Loop, entry: &Env) -> Result<Env, ()> {
        // Widen until entry ⊑ head and round(head) ⊑ head.
        let mut head = entry.clone();
        let mut rounds = 0;
        loop {
            let (back, _) = self.round(l, &head)?;
            let joined = match back {
                Some(b) => join(&head, &b),
                None => head.clone(),
            };
            let next = self.widen(&head, &joined, rounds < THRESHOLD_ROUNDS);
            if next == head {
                break;
            }
            head = next;
            rounds += 1;
            if rounds > MAX_ROUNDS {
                return Err(());
            }
        }
        // One narrowing round, kept only if it is still a post-fixpoint.
        let (back, _) = self.round(l, &head)?;
        let narrowed = join_opt(Some(entry.clone()), back).unwrap_or_default();
        let (again, _) = self.round(l, &narrowed)?;
        let stable = again.is_none_or(|a| le(&a, &narrowed)) && le(entry, &narrowed);
        Ok(if stable { narrowed } else { head })
    }

    /// Run a loop from `entry`: to a fixpoint at its head with goals
    /// unchecked, then once more with them checked. The state after it,
    /// if anything leaves it.
    fn run_loop(&mut self, l: &Loop, entry: Env) -> Result<Option<Env>, ()> {
        let checking = self.checking;
        self.checking = false;
        let head = if crate::fault::active("iv-loop-one-round") {
            Ok(entry.clone())
        } else {
            self.head(l, &entry)
        };
        self.checking = checking;
        let (_, after) = self.round(l, &head?)?;
        Ok(after)
    }

    /// `joined` with every bound that grew past `old` moved out to the
    /// next threshold (when `thresholds` is set), or else to the bound of
    /// the variable's type.
    fn widen(&self, old: &Env, joined: &Env, thresholds: bool) -> Env {
        let none: &[i128] = &[];
        let steps = if thresholds {
            &self.thresholds[..]
        } else {
            none
        };
        joined
            .iter()
            .map(|(k, v)| {
                let w = match (old.get(k), v, self.types.get(k)) {
                    (Some(Val::Int(o)), Val::Int(n), Some(t)) => {
                        let range = full(*t, self.w32);
                        let lo = if n.lo < o.lo {
                            steps
                                .iter()
                                .rev()
                                .copied()
                                .find(|&c| c <= n.lo && c >= range.lo)
                                .unwrap_or(range.lo)
                        } else {
                            n.lo
                        };
                        let hi = if n.hi > o.hi {
                            steps
                                .iter()
                                .copied()
                                .find(|&c| c >= n.hi && c <= range.hi)
                                .unwrap_or(range.hi)
                        } else {
                            n.hi
                        };
                        Val::Int(Iv {
                            lo: lo.min(n.lo),
                            hi: hi.max(n.hi),
                        })
                    }
                    _ => *v,
                };
                (k.clone(), w)
            })
            .collect()
    }
}

/// Is every state of `a` a state of `b`? (`b`'s variables must all be in
/// `a`.)
fn le(a: &Env, b: &Env) -> bool {
    b.iter()
        .all(|(k, vb)| a.get(k).is_some_and(|va| va.le(*vb)))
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
            hi: if crate::fault::active("iv-narrow-le-off-by-one") {
                bound.hi - 1
            } else {
                bound.hi
            },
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

/// What a function mentions: its constants (widening thresholds), the
/// types of its integer variables, and whether it uses `usize`.
#[derive(Default)]
struct Mentions {
    consts: Vec<i128>,
    types: HashMap<String, IntTy>,
    size: bool,
}

impl Mentions {
    fn int(&mut self, t: IntTy) {
        self.size |= t.size;
    }

    fn var(&mut self, v: &Var) {
        if let Ty::Int(t) = v.ty {
            self.int(t);
            self.types.insert(v.name.clone(), t);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Bool(_) => {}
            Expr::Int(v, t) => {
                self.consts.push(*v);
                self.int(*t);
            }
            Expr::Var(v) => self.var(v),
            Expr::Not(a) => self.expr(a),
            Expr::Neg(a, t) => {
                self.int(*t);
                self.expr(a);
            }
            Expr::Arith(_, a, b, t) | Expr::Wrap(_, a, b, t) => {
                self.int(*t);
                self.expr(a);
                self.expr(b);
            }
            Expr::Cmp(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Cast(a, from, to) | Expr::BitCast(a, from, to) => {
                self.int(*from);
                self.int(*to);
                self.expr(a);
            }
            Expr::Bit(_, a, b, t) => {
                self.int(*t);
                self.expr(a);
                self.expr(b);
            }
            Expr::BitNot(a, t) => {
                self.int(*t);
                self.expr(a);
            }
            Expr::Select {
                arr, index, len, ..
            } => {
                self.expr(arr);
                self.expr(index);
                self.expr(len);
            }
            Expr::Store {
                arr,
                index,
                len,
                value,
                ..
            } => {
                self.expr(arr);
                self.expr(index);
                self.expr(len);
                self.expr(value);
            }
            Expr::Quant {
                var, lo, hi, body, ..
            } => {
                self.var(var);
                self.expr(lo);
                self.expr(hi);
                self.expr(body);
            }
            Expr::Float(..) => {}
            Expr::FNeg(a, _) | Expr::FTest(_, a, _) | Expr::FromBits(a, _) => self.expr(a),
            Expr::Bits(a, t) => {
                self.int(t.bits_ty());
                self.expr(a);
            }
            Expr::FCast(a, from, to) => {
                for t in [from, to] {
                    if let Ty::Int(i) = t {
                        self.int(*i);
                    }
                }
                self.expr(a);
            }
            Expr::FArith(_, a, b, _) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Let { var, value, body } => {
                self.var(var);
                self.expr(value);
                self.expr(body);
            }
            Expr::Ite { cond, then_, else_ } => {
                self.expr(cond);
                self.expr(then_);
                self.expr(else_);
            }
            Expr::Guard { cond, body } => {
                self.expr(cond);
                self.expr(body);
            }
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match s {
                Stmt::Assign { var, value } | Stmt::Ghost { var, value } => {
                    self.var(var);
                    self.expr(value);
                }
                Stmt::Call {
                    args, elems, dest, ..
                } => {
                    args.iter().flatten().for_each(|a| self.expr(a));
                    elems.iter().flatten().for_each(|a| self.expr(a));
                    if let Some(d) = dest {
                        self.var(d);
                    }
                }
                Stmt::Eval(e) | Stmt::Assume(e) | Stmt::Assert { cond: e, .. } => self.expr(e),
                Stmt::Check { goal, .. } => match goal {
                    CheckGoal::Op(e) => self.expr(e),
                    CheckGoal::InRange { index, len, .. } => {
                        self.expr(index);
                        self.expr(len);
                    }
                    CheckGoal::SubRange { lo, hi, len, .. } => {
                        self.expr(lo);
                        self.expr(hi);
                        self.expr(len);
                    }
                    CheckGoal::Unproven(_) => {}
                },
                Stmt::Return(e) => e.iter().for_each(|e| self.expr(e)),
                Stmt::If { cond, then_, else_ } => {
                    self.expr(cond);
                    self.stmts(then_);
                    self.stmts(else_);
                }
                Stmt::Loop(l) => {
                    l.invariants
                        .iter()
                        .filter_map(|(_, i)| i.as_ref().ok())
                        .for_each(|i| self.expr(i));
                    for (v, fact) in &l.havoc {
                        self.var(v);
                        fact.iter().for_each(|f| self.expr(f));
                    }
                    self.expr(&l.cond);
                    self.stmts(&l.body);
                    self.stmts(&l.step);
                }
                Stmt::Break | Stmt::Continue => {}
            }
        }
    }
}

/// Run `body` from `f`'s entry in every world the function needs (both
/// `usize` worlds when anything in it is a `usize`), checking `goal`.
/// `also` are further expressions of the function (the goal's). In each
/// world, a void function that falls off the end must satisfy an
/// `@ensures` goal there. A state at the end, if execution can get there
/// in any world.
fn prove(f: &Function, body: &[Stmt], goal: Goal<'_>, also: &[&Expr]) -> Result<Option<Env>, ()> {
    let mut m = Mentions::default();
    for p in &f.params {
        m.var(&p.var);
    }
    if let Some(r) = &f.result {
        m.var(r);
    }
    m.stmts(body);
    for e in also {
        m.expr(e);
    }
    let mut thresholds: Vec<i128> = m
        .consts
        .iter()
        .flat_map(|&c| [c.saturating_sub(1), c, c.saturating_add(1)])
        .collect();
    thresholds.sort_unstable();
    thresholds.dedup();
    let worlds: &[bool] = if m.size && !crate::fault::active("iv-usize-64-only") {
        &[false, true]
    } else {
        &[false]
    };
    let mut an = An {
        goal,
        w32: false,
        checking: true,
        thresholds,
        types: m.types,
        exits: Vec::new(),
    };
    let mut fell = None;
    for &w32 in worlds {
        an.w32 = w32;
        let entry: Env = f
            .params
            .iter()
            .map(|p| (p.var.name.clone(), top(p.var.ty, w32)))
            .collect();
        let end = an.exec(body, entry)?;
        if let (Some(env), Goal::Ensures { goal, .. }) = (&end, &an.goal)
            && !f.returns_value
            && !an.holds(goal, env)
        {
            return Err(());
        }
        fell = fell.or(end);
    }
    Ok(fell)
}

/// A synthetic point that is the goal of a one-off check.
fn check_site() -> Site {
    Site {
        kind: super::SiteKind::Assert,
        span: 0..0,
    }
}

/// `@requires[i]` holds for every input.
pub fn requires(f: &Function, i: usize) -> bool {
    let Ok(g) = f.requires[i].as_ref() else {
        return false;
    };
    let site = check_site();
    let check = [Stmt::Assert {
        site: site.clone(),
        cond: g.clone(),
    }];
    prove(f, &check, Goal::Point(&site), &[]).is_ok()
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
    match prove(f, &stmts, g, &[goal]) {
        Err(()) => false,
        Ok(None) => true,
        // Falling off the end: invalid for a function returning a value;
        // a void function was checked there by `prove`.
        Ok(Some(_)) => !f.returns_value,
    }
}

/// The `Assert` at `site` holds in `f`'s modelled body.
pub fn point(f: &Function, site: &Site) -> bool {
    let Ok(body) = f.body.as_ref() else {
        return false;
    };
    prove(f, body, Goal::Point(site), &[]).is_ok()
}

/// The safety check at `site` never fires in `f`'s modelled body.
pub fn check(f: &Function, site: &Site) -> bool {
    let Ok(body) = f.body.as_ref() else {
        return false;
    };
    prove(f, body, Goal::Check(site), &[]).is_ok()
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
    prove(caller, body, g, &[requires]).is_ok()
}

/// The callee's `requires` holds for arguments evaluated at `caller`'s
/// entry, under its `@requires`.
pub fn call_at_entry(caller: &Function, params: &[(Var, Expr)], requires: &Expr) -> bool {
    let mut stmts: Vec<Stmt> = caller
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
    // The callee's parameters, renamed apart from the caller's, bound to
    // the arguments; then its precondition as the goal.
    let renamed = |v: &Var| Var {
        name: format!("callee.{}", v.name),
        ty: v.ty,
    };
    let mut goal = requires.clone();
    for (var, arg) in params {
        stmts.push(Stmt::Assign {
            var: renamed(var),
            value: arg.clone(),
        });
        goal = super::subst_var(&goal, &var.name, &Expr::Var(renamed(var)));
    }
    let site = check_site();
    stmts.push(Stmt::Assert {
        site: site.clone(),
        cond: goal,
    });
    prove(caller, &stmts, Goal::Point(&site), &[]).is_ok()
}

/// Does `e` hold an inlined call's parts (RFC 0023): a `let`, an `ite` or
/// a guard?
fn has_inlined(e: &Expr) -> bool {
    let mut found = false;
    super::walk(e, &mut |x| {
        found |= matches!(x, Expr::Let { .. } | Expr::Ite { .. } | Expr::Guard { .. });
    });
    found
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

    fn an() -> An<'static> {
        An {
            goal: Goal::Ensures {
                goal: &Expr::Bool(true),
                result: None,
            },
            w32: false,
            checking: true,
            thresholds: Vec::new(),
            types: HashMap::new(),
            exits: Vec::new(),
        }
    }

    fn env() -> Env {
        [("x".to_string(), top(Ty::Int(IntTy::I32), false))]
            .into_iter()
            .collect()
    }

    #[test]
    fn executed_signed_arithmetic_is_clamped_but_goals_must_fit() {
        let a = an();
        let sub = Expr::Arith(ArithOp::Sub, Box::new(lit(0)), Box::new(x()), IntTy::I32);
        let neg_env = a
            .refine(
                &env(),
                &Expr::Cmp(CmpOp::Lt, Box::new(x()), Box::new(lit(0))),
                true,
            )
            .unwrap();
        // 0 - x for x in [MIN, -1] is [1, 2^31]; having run, it is [1, MAX].
        assert_eq!(
            a.eval(&sub, &neg_env, Mode::Exec),
            Ok(Val::Int(Iv {
                lo: 1,
                hi: i32::MAX as i128
            }))
        );
        // As a goal it could trap (x = MIN), so it is not provable.
        assert_eq!(a.eval(&sub, &neg_env, Mode::Goal), Err(Stop::Unprovable));
    }

    #[test]
    fn negation_of_min_is_never_assumed_away() {
        let neg = Expr::Neg(Box::new(x()), IntTy::I32);
        assert_eq!(an().eval(&neg, &env(), Mode::Exec), Err(Stop::Unprovable));
    }

    #[test]
    fn quantifiers_are_decided_only_when_trivial() {
        // RFC 0012: an empty range, or a body with one value everywhere.
        let a = an();
        let k = Var {
            name: "q.0.k".into(),
            ty: Ty::Int(IntTy::I32),
        };
        let kv = || Box::new(Expr::Var(k.clone()));
        let quant = |all, lo: Expr, hi: Expr, body: Expr| Expr::Quant {
            all,
            var: k.clone(),
            lo: Box::new(lo),
            hi: Box::new(hi),
            body: Box::new(body),
        };
        let empty = quant(true, lit(5), lit(2), Expr::Bool(false));
        assert_eq!(
            a.eval(&empty, &env(), Mode::Goal),
            Ok(Val::Bool(true, false))
        );
        let none = quant(false, lit(5), lit(2), Expr::Bool(true));
        assert_eq!(
            a.eval(&none, &env(), Mode::Goal),
            Ok(Val::Bool(false, true))
        );
        // `k >= 0` for every `k` in `0..x`, whatever `x` is.
        let nonneg = Expr::Cmp(CmpOp::Ge, kv(), Box::new(lit(0)));
        let all = quant(true, lit(0), x(), nonneg.clone());
        assert_eq!(a.eval(&all, &env(), Mode::Goal), Ok(Val::Bool(true, false)));
        // But some `k` only when the range can't be empty.
        let some = quant(false, lit(0), x(), nonneg);
        assert_eq!(a.eval(&some, &env(), Mode::Goal), Ok(Val::Bool(true, true)));
        // A body that depends on `k` is left to Z3.
        let small = Expr::Cmp(CmpOp::Lt, kv(), Box::new(lit(3)));
        let q = quant(true, lit(0), x(), small);
        assert_eq!(a.eval(&q, &env(), Mode::Goal), Ok(Val::Bool(true, true)));
    }

    #[test]
    fn unsigned_overflow_traps_and_only_wrapping_ops_wrap() {
        // RFC 0033: a checked unsigned `+` must fit as a goal, and code
        // that ran fits; a wrapping one covers the full range.
        let u = IntTy::new(32, false);
        let a = Iv { lo: 1, hi: u.max() };
        assert_eq!(
            an().arith(ArithOp::Add, a, a, u, Mode::Goal),
            Err(Stop::Unprovable)
        );
        assert_eq!(
            an().arith(ArithOp::Add, a, a, u, Mode::Exec),
            Ok(Iv { lo: 2, hi: u.max() })
        );
        assert_eq!(
            an().arith(
                ArithOp::Sub,
                Iv { lo: 0, hi: 3 },
                Iv { lo: 1, hi: 1 },
                u,
                Mode::Goal
            ),
            Err(Stop::Unprovable)
        );
        assert_eq!(an().wrapping(ArithOp::Add, a, a, u), Ok(full(u, false)));
        let small = Iv { lo: 1, hi: 5 };
        assert_eq!(
            an().wrapping(ArithOp::Mul, small, small, u),
            Ok(Iv { lo: 1, hi: 25 })
        );
    }

    #[test]
    fn safety_checks_hold_only_when_the_operation_cannot_trap() {
        let a = an();
        let small = a
            .refine(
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
        assert_eq!(a.check_holds(&inc, &small), Ok(true));
        assert_eq!(a.check_holds(&inc, &env()), Ok(false));
        let neg = CheckGoal::Op(Expr::Neg(Box::new(x()), IntTy::I32));
        assert_eq!(a.check_holds(&neg, &small), Ok(true));
        assert_eq!(a.check_holds(&neg, &env()), Ok(false));
        let len = |n| Expr::Int(n, IntTy::USIZE);
        let in4 = CheckGoal::InRange {
            index: x(),
            len: len(4),
            of: "len 4".into(),
        };
        assert_eq!(a.check_holds(&in4, &small), Ok(true));
        let in3 = CheckGoal::InRange {
            index: x(),
            len: len(3),
            of: "len 3".into(),
        };
        assert_eq!(a.check_holds(&in3, &small), Ok(false));
        assert_eq!(a.check_holds(&in4, &env()), Ok(false));
    }

    #[test]
    fn shift_goals_need_their_count_in_range_and_signed_results_to_fit() {
        let a = an();
        let u = IntTy::new(32, false);
        let iv = |lo, hi| Iv { lo, hi };
        assert_eq!(
            a.bit(BitOp::Shl, iv(0, 10), iv(0, 40), u, Mode::Goal),
            Err(Stop::Unprovable)
        );
        assert_eq!(
            a.bit(BitOp::Shl, iv(0, 10), iv(0, 31), u, Mode::Goal),
            Ok(full(u, false))
        );
        assert_eq!(
            a.bit(BitOp::Shl, iv(0, 10), iv(0, 3), u, Mode::Goal),
            Ok(iv(0, 80))
        );
        // Code that ran had its count in range.
        assert_eq!(
            a.bit(BitOp::Shr, iv(0, 1024), iv(0, 40), u, Mode::Exec),
            Ok(iv(0, 1024))
        );
        let i = IntTy::I32;
        assert_eq!(
            a.bit(BitOp::Shl, iv(-1000, 1000), iv(0, 7), i, Mode::Goal),
            Ok(iv(-128000, 128000))
        );
        assert_eq!(
            a.bit(BitOp::Shl, full(i, false), iv(1, 1), i, Mode::Goal),
            Err(Stop::Unprovable)
        );
        assert_eq!(
            a.bit(BitOp::Shr, iv(-16, 16), iv(2, 2), i, Mode::Goal),
            Ok(iv(-4, 4))
        );
        // `usize` is 32 bits wide in the 32-bit world.
        let mut w = an();
        w.w32 = true;
        assert_eq!(
            w.bit(BitOp::Shl, iv(0, 1), iv(0, 40), IntTy::USIZE, Mode::Goal),
            Err(Stop::Unprovable)
        );
        assert_eq!(
            a.bit(BitOp::And, iv(0, 300), iv(0, 255), u, Mode::Goal),
            Ok(iv(0, 255))
        );
        assert_eq!(
            a.bit(BitOp::Or, iv(4, 5), iv(0, 9), u, Mode::Goal),
            Ok(iv(4, 15))
        );
    }

    #[test]
    fn a_branch_fact_proves_a_slice_index_until_either_side_changes() {
        let a = an();
        let var = |n: &str| Var {
            name: n.into(),
            ty: Ty::Int(IntTy::USIZE),
        };
        let (i, len) = (var("i"), var("s/len"));
        let mut env: Env = [
            (i.name.clone(), top(Ty::Int(IntTy::USIZE), false)),
            (len.name.clone(), top(Ty::Int(IntTy::USIZE), false)),
        ]
        .into_iter()
        .collect();
        let goal = CheckGoal::InRange {
            index: Expr::Var(i.clone()),
            len: Expr::Var(len.clone()),
            of: "slice s".into(),
        };
        assert_eq!(a.check_holds(&goal, &env), Ok(false));
        let lt = Expr::Cmp(
            CmpOp::Lt,
            Box::new(Expr::Var(i.clone())),
            Box::new(Expr::Var(len.clone())),
        );
        env = a.refine(&env, &lt, true).unwrap();
        assert_eq!(a.check_holds(&goal, &env), Ok(true));
        assert_eq!(a.eval(&lt, &env, Mode::Goal), Ok(Val::Bool(true, false)));
        // The negated guard says nothing about `i < len`.
        let other = a.refine(&env, &lt, false);
        assert!(other.is_none_or(|e| a.check_holds(&goal, &e) == Ok(false)));
        set(&mut env, &len.name, top(Ty::Int(IntTy::USIZE), false));
        assert_eq!(a.check_holds(&goal, &env), Ok(false));
    }

    #[test]
    fn division_by_a_possible_zero_is_a_goal_failure() {
        let a = Iv { lo: 0, hi: 10 };
        let b = Iv { lo: 0, hi: 2 };
        assert_eq!(
            an().arith(ArithOp::Div, a, b, IntTy::I32, Mode::Goal),
            Err(Stop::Unprovable)
        );
        assert_eq!(
            an().arith(ArithOp::Div, a, b, IntTy::I32, Mode::Exec),
            Ok(Iv { lo: 0, hi: 10 })
        );
    }

    #[test]
    fn usize_is_checked_and_wraps_at_the_width_of_each_world() {
        let s = IntTy::USIZE;
        let mut a = an();
        let small = Iv { lo: 0, hi: 10 };
        let big = Iv {
            lo: 0,
            hi: IntTy::SIZE_MAX_ALL,
        };
        let sum = Iv {
            lo: 0,
            hi: IntTy::SIZE_MAX_ALL + 10,
        };
        // Fits 64 bits but not 32: exact in one world; in the other it
        // traps (RFC 0033), so code that ran fits, and a goal fails.
        assert_eq!(a.arith(ArithOp::Add, big, small, s, Mode::Exec), Ok(sum));
        assert_eq!(a.arith(ArithOp::Add, big, small, s, Mode::Goal), Ok(sum));
        a.w32 = true;
        assert_eq!(a.arith(ArithOp::Add, big, small, s, Mode::Exec), Ok(big));
        assert_eq!(
            a.arith(ArithOp::Add, big, small, s, Mode::Goal),
            Err(Stop::Unprovable)
        );
        // A wrapping `+` covers the 32-bit range there.
        assert_eq!(a.wrapping(ArithOp::Add, big, small, s), Ok(big));
        // Below zero: in both worlds, a checked `-` that ran was not, and
        // a wrapping one covers the full range.
        a.w32 = false;
        assert_eq!(a.arith(ArithOp::Sub, small, big, s, Mode::Exec), Ok(small));
        assert_eq!(a.wrapping(ArithOp::Sub, small, big, s), Ok(full(s, false)));
    }

    #[test]
    fn widening_jumps_to_the_next_threshold_or_the_type_bound() {
        let mut a = an();
        a.thresholds = vec![0, 9, 10, 11];
        a.types.insert("x".into(), IntTy::I32);
        let env_of = |lo, hi| -> Env {
            [("x".to_string(), Val::Int(Iv { lo, hi }))]
                .into_iter()
                .collect()
        };
        let old = env_of(0, 1);
        assert_eq!(
            a.widen(&old, &env_of(0, 2), true)["x"],
            Val::Int(Iv { lo: 0, hi: 9 })
        );
        assert_eq!(
            a.widen(&old, &env_of(0, 2), false)["x"],
            Val::Int(Iv {
                lo: 0,
                hi: i32::MAX as i128
            })
        );
        assert_eq!(
            a.widen(&old, &env_of(-1, 12), true)["x"],
            Val::Int(Iv {
                lo: i32::MIN as i128,
                hi: i32::MAX as i128
            })
        );
    }
}
