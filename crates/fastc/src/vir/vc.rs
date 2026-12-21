//! Weakest-precondition VC generation over VIR.
//!
//! For a goal `G` at some program point (each `return`, for an
//! `@ensures`; one call, for a call-site precondition), the weakest
//! precondition is the condition on the function's inputs under which
//! every execution that reaches the point satisfies `G`. A query asks Z3 whether that
//! condition can be false; `unsat` means the obligation holds.
//!
//! The rules (`T(e)`: `e` does not trap; `U(e)`: `e` is not undefined;
//! both from `discharge::bv`):
//!
//! ```text
//! wp(x := e, Q)          = U(e) ∧ (T(e) → Q[x := e])
//! wp(assume e, Q)        = U(e) ∧ (T(e) ∧ e → Q)
//! wp(eval e, Q)          = U(e) ∧ (T(e) → Q)
//! wp(if c S1 S2, Q)      = U(c) ∧ (T(c) → (c → wp(S1,Q)) ∧ (¬c → wp(S2,Q)))
//! wp(d := call(a..), Q)  = U(a..) ∧ (T(a..) → Q[d := fresh])
//! wp(return e, _)        = U(e) ∧ (T(e) → G[result := e])     (@ensures)
//! wp(target call, _)     = U(a..) ∧ (T(a..) → R[params := a..]) (call site)
//! ```
//!
//! Asserts (`@assert` and refinement flows), ghost code and loops with
//! invariants (#22, #23):
//!
//! ```text
//! wp(assert e, Q)        = U(e) ∧ (T(e) ∧ e → Q)              (another goal)
//! wp(target assert e, _) = U(e) ∧ T(e) ∧ e                    (its own goal)
//! wp(ghost x := e, Q)    = U(e) ∧ T(e) ∧ Q[x := e]
//! wp(loop, Q)            = ∀ havoc. (I → U(c) ∧ (T(c) →
//!                            (c → wp(body; step, P)) ∧ (¬c → Q)))
//! ```
//!
//! where `I` is the conjunction of the invariants (each assumed like an
//! `assume`), `P` is `true` (or invariant `k`, for its preservation goal),
//! `break` continues with `Q` (or `true` for preservation) and `continue`
//! with `wp(step, P)`. The entry goal of invariant `k` is `U ∧ T ∧ I_k` at
//! the loop. A model of a VC that went through a loop havoc may be a state
//! the invariants allow but no execution reaches, so it is reported as
//! inconclusive, never as a counterexample.
//!
//! where the goal `G` (or the callee's `@requires`, `R`) is required with
//! its own traps and definedness: `U(G) ∧ T(G) ∧ G`. Traps in code that
//! already ran are assumptions (the path ended otherwise); undefined
//! behaviour is never assumed away. Substitution is SMT `let`, so the
//! formula stays linear in straight-line code; `if` duplicates its
//! continuation, and a formula over [`MAX_VC_BYTES`] is refused.

use std::fmt::Write as _;

use crate::discharge::bv::{self, Encoder, and_all, implies};

use super::{CheckGoal, Expr, Function, Site, Stmt, Ty, Var};
use crate::ast::Span;

/// VCs larger than this are not sent to the solver.
pub const MAX_VC_BYTES: usize = 1 << 20;

/// A declared SMT constant.
#[derive(Debug, Clone)]
pub struct Decl {
    pub symbol: String,
    /// Source name to report in a counterexample (`None`: internal).
    pub source: Option<String>,
    pub ty: Ty,
}

/// One verification query: `vc` must be valid.
#[derive(Debug, Clone)]
pub struct Query {
    pub decls: Vec<Decl>,
    pub vc: String,
    /// Was the function body modelled (rather than `result` left free)?
    pub body_modelled: bool,
    /// Did the interval tier already prove it (no solver needed)?
    pub interval: bool,
    /// When the goal reads state nothing constrains (`result`, or
    /// parameters an unmodelled body may change), or the path conditions
    /// were weakened (an abstracted branch condition): why, as a clause
    /// that completes "Z3 found a model, but ...". A model is then not a
    /// counterexample, only an inconclusive answer.
    pub result_free: Option<String>,
}

impl Query {
    /// The `QF_BV` script asking for a counterexample, bounded by Z3's
    /// deterministic resource limit `rlimit` (#141). There is no
    /// `:timeout` option: wall-clock time is bounded outside Z3, so the
    /// verdict never depends on how busy the machine is.
    ///
    /// A query about `usize` values asks in both of its worlds (see
    /// `discharge::bv`): the boolean `W32` selects the 32-bit one, where
    /// every `usize` input (parameter, call result or loop havoc) is at
    /// most `2^32 - 1`.
    pub fn script(&self, rlimit: u64) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "(set-option :rlimit {})", rlimit);
        out.push_str("(set-logic QF_BV)\n");
        for d in &self.decls {
            let _ = writeln!(out, "(declare-const {} {})", d.symbol, bv::sort(d.ty));
        }
        let sizes: Vec<String> = self
            .decls
            .iter()
            .filter(|d| matches!(d.ty, Ty::Int(t) if t.size))
            .map(|d| {
                format!(
                    "(bvule {} (_ bv{} 64))",
                    d.symbol,
                    super::IntTy::SIZE_MAX_ALL
                )
            })
            .collect();
        if sizes.is_empty() && !self.vc.contains(bv::W32) {
            let _ = writeln!(out, "(assert (not {}))", self.vc);
        } else {
            let _ = writeln!(out, "(declare-const {} Bool)", bv::W32);
            if crate::fault::active("vc-usize-64-only") {
                let _ = writeln!(out, "(assert (not {}))", bv::W32);
            }
            let _ = writeln!(out, "(assert (=> {} {}))", bv::W32, and_all(&sizes));
            let _ = writeln!(out, "(assert (not {}))", self.vc);
        }
        out.push_str("(check-sat)\n");
        // Only answered after `sat`; after `unsat` Z3 prints an error line,
        // which is never read.
        out.push_str("(get-model)\n");
        out
    }
}

/// What the VC is about.
enum Goal<'a> {
    /// Every `return` satisfies this `@ensures` clause.
    Ensures(&'a Expr),
    /// The call at `site` satisfies the callee's `requires`, with the
    /// callee's parameters bound to the arguments at the given positions.
    Call {
        site: &'a Span,
        params: &'a [(usize, Var)],
        requires: &'a Expr,
    },
    /// The `Assert` at this site holds.
    Point(&'a Site),
    /// The safety check at this site never fires (#63, #88).
    Check(&'a Site),
    /// The invariant with this span holds on entry to its loop.
    InvEntry(&'a Span),
    /// The invariant with this span is preserved by every iteration.
    InvPreserved(&'a Span),
}

struct Gen<'a> {
    goal: Goal<'a>,
    fresh: Vec<Decl>,
    result: Option<&'a Var>,
    /// For each enclosing loop: what `break` and `continue` lead to.
    loops: Vec<(String, String)>,
    /// Did the VC havoc anything (go through a loop)?
    havocked: bool,
    /// The symbols of call results the VC leaves free and reads.
    called: Vec<String>,
}

impl<'a> Gen<'a> {
    fn new(goal: Goal<'a>, result: Option<&'a Var>) -> Self {
        Gen {
            goal,
            fresh: Vec::new(),
            result,
            loops: Vec::new(),
            havocked: false,
            called: Vec::new(),
        }
    }

    /// Does a goal at a point end here (ignoring the continuation)?
    fn at_point(&self) -> bool {
        matches!(
            self.goal,
            Goal::Call { .. }
                | Goal::Point(_)
                | Goal::Check(_)
                | Goal::InvEntry(_)
                | Goal::InvPreserved(_)
        )
    }
}

/// `U ∧ (T → body)` for the side facts collected in `enc`.
fn guard(enc: Encoder, body: &str) -> String {
    let inner = implies(&enc.traps, body);
    if enc.ub.is_empty() {
        inner
    } else {
        let mut all = enc.ub;
        all.push(inner);
        and_all(&all)
    }
}

/// The goal of a safety check: its operands are defined, and if they
/// didn't trap, the check's own condition holds (`U(args) ∧ (T(args) →
/// C)`).
fn check_required(goal: &CheckGoal) -> Result<String, String> {
    let mut enc = Encoder::new();
    let cond = match goal {
        CheckGoal::Op(Expr::Arith(op, a, b, t)) => {
            let l = enc.encode(a)?;
            let r = enc.encode(b)?;
            bv::arith_trap(*op, &l, &r, *t)?.ok_or("the operation never traps")?
        }
        CheckGoal::Op(Expr::Neg(a, t)) if t.signed => {
            let x = enc.encode(a)?;
            format!("(distinct {} {})", x, bv::bv_literal(t.min(), *t)?)
        }
        CheckGoal::Op(Expr::Bit(op, a, b, t)) => {
            let l = enc.encode(a)?;
            let r = enc.encode(b)?;
            bv::shift_trap(*op, &l, &r, *t)?.ok_or("the operation never traps")?
        }
        CheckGoal::Op(_) => return Err("not a checked operation".into()),
        CheckGoal::Unproven(why) => return Err(why.clone()),
        CheckGoal::InRange { index, len, .. } => {
            let Ty::Int(t) = index.ty() else {
                return Err("the index is not an integer".into());
            };
            if len.ty() != Ty::Int(super::IntTy::USIZE) {
                return Err("the length is not a usize".into());
            }
            let x = enc.encode(index)?;
            let n = enc.encode(len)?;
            // Compared exactly, as the C does: a signed index is tested for
            // `< 0`, then both are compared unsigned at 64 bits.
            let wide = if t.bits < 64 {
                let ext = if t.signed {
                    "sign_extend"
                } else {
                    "zero_extend"
                };
                format!("((_ {} {}) {})", ext, 64 - t.bits, x)
            } else {
                x.clone()
            };
            let mut parts = Vec::new();
            if t.signed {
                parts.push(format!("(bvsge {} {})", x, bv::bv_literal(0, t)?));
            }
            parts.push(format!("(bvult {} {})", wide, n));
            if crate::fault::active("vc-bounds-goal-true") {
                "true".to_string()
            } else {
                and_all(&parts)
            }
        }
    };
    Ok(guard(enc, &cond))
}

/// A goal that must hold outright: `U(G) ∧ T(G) ∧ G`. The facts of the
/// right side of `&&` / `||` are guarded by the left side, as the
/// generated check evaluates it only when needed (since v1.0, #56).
/// Unguarded, they made spurious counterexamples (#93).
fn required(e: &Expr) -> Result<String, String> {
    let mut enc = Encoder::new();
    let g = enc.encode(e)?;
    let mut all = enc.ub;
    if !crate::fault::active("vc-goal-traps-dropped") {
        all.extend(enc.traps);
    }
    all.push(g);
    Ok(and_all(&all))
}

impl Gen<'_> {
    fn block(&mut self, stmts: &[Stmt], post: String) -> Result<String, String> {
        let mut q = post;
        for s in stmts.iter().rev() {
            q = self.stmt(s, q)?;
            if q.len() > MAX_VC_BYTES {
                return Err("the verification condition is too large".into());
            }
        }
        Ok(q)
    }

    fn stmt(&mut self, s: &Stmt, q: String) -> Result<String, String> {
        Ok(match s {
            Stmt::Assign { var, value } => {
                let mut enc = Encoder::new();
                let t = enc.encode(value)?;
                guard(enc, &format!("(let (({} {})) {})", var.name, t, q))
            }
            Stmt::Assume(e) => {
                let mut enc = Encoder::new();
                let t = enc.encode(e)?;
                let mut hyps = std::mem::take(&mut enc.traps);
                hyps.push(t);
                guard(enc, &implies(&hyps, &q))
            }
            Stmt::Eval(e) => {
                let mut enc = Encoder::new();
                enc.encode(e)?;
                guard(enc, &q)
            }
            Stmt::If { cond, then_, else_ } => {
                let mut enc = Encoder::new();
                let c = enc.encode(cond)?;
                let w1 = self.block(then_, q.clone())?;
                let w2 = self.block(else_, q)?;
                let not_c = if crate::fault::active("vc-else-assumes-cond") {
                    c.clone()
                } else {
                    format!("(not {})", c)
                };
                guard(
                    enc,
                    &format!("(and (=> {} {}) (=> {} {}))", c, w1, not_c, w2),
                )
            }
            Stmt::Call {
                site, args, dest, ..
            } => {
                let mut enc = Encoder::new();
                let terms = args
                    .iter()
                    .map(|a| a.as_ref().map(|a| enc.encode(a)).transpose())
                    .collect::<Result<Vec<_>, _>>()?;
                let target = match &self.goal {
                    Goal::Call {
                        site: t,
                        params,
                        requires,
                    } if *t == site => Some((*params, *requires)),
                    _ => None,
                };
                let body = match target {
                    Some((params, requires)) => {
                        let mut binds = Vec::new();
                        for (pos, var) in params.iter() {
                            let Some(Some(t)) = terms.get(*pos) else {
                                return Err(
                                    "the precondition depends on an argument VIR does not model"
                                        .into(),
                                );
                            };
                            binds.push(format!("({} {})", var.name, t));
                        }
                        let r = if crate::fault::active("vc-callsite-skipped") {
                            "true".to_string()
                        } else {
                            required(requires)?
                        };
                        if binds.is_empty() {
                            r
                        } else {
                            format!("(let ({}) {})", binds.join(" "), r)
                        }
                    }
                    None => match dest {
                        Some(d) => {
                            let h = format!("h.{}", self.fresh.len());
                            if has_token(&q, &d.name) {
                                self.called.push(h.clone());
                            }
                            self.fresh.push(Decl {
                                symbol: h.clone(),
                                source: None,
                                ty: d.ty,
                            });
                            format!("(let (({} {})) {})", d.name, h, q)
                        }
                        None => q,
                    },
                };
                guard(enc, &body)
            }
            Stmt::Assert { site, cond } => {
                let mut enc = Encoder::new();
                let t = enc.encode(cond)?;
                if matches!(self.goal, Goal::Point(target) if target == site) {
                    required(cond)?
                } else {
                    let mut hyps = std::mem::take(&mut enc.traps);
                    hyps.push(t);
                    guard(enc, &implies(&hyps, &q))
                }
            }
            Stmt::Check { site, goal } => {
                if matches!(self.goal, Goal::Check(target) if target == site) {
                    check_required(goal)?
                } else {
                    // The operation that follows has the same trap facts.
                    q
                }
            }
            Stmt::Ghost { var, value } => {
                // Ghost code may be erased, so nothing is assumed about
                // it: it must be trap-free and defined.
                let mut enc = Encoder::new();
                let t = enc.encode(value)?;
                if crate::fault::active("vc-ghost-traps-assumed") {
                    return Ok(guard(enc, &format!("(let (({} {})) {})", var.name, t, q)));
                }
                let mut all = enc.ub;
                all.extend(enc.traps);
                all.push(format!("(let (({} {})) {})", var.name, t, q));
                and_all(&all)
            }
            Stmt::Break if crate::fault::active("vc-break-true") => "true".to_string(),
            Stmt::Break => self.loops.last().ok_or("`break` outside a loop")?.0.clone(),
            Stmt::Continue => self
                .loops
                .last()
                .ok_or("`continue` outside a loop")?
                .1
                .clone(),
            Stmt::Loop(l) => {
                // The entry goal of one of this loop's invariants.
                if let Goal::InvEntry(target) = self.goal
                    && let Some((_, inv)) = l.invariants.iter().find(|(s, _)| s == target)
                {
                    return required(inv.as_ref().map_err(Clone::clone)?);
                }
                let preserved = match self.goal {
                    Goal::InvPreserved(target) => l
                        .invariants
                        .iter()
                        .find(|(s, _)| s == target)
                        .map(|(_, inv)| inv.as_ref().map_err(Clone::clone)),
                    _ => None,
                };
                let (post, exit, brk) = match preserved {
                    Some(inv) => (required(inv?)?, "true".to_string(), "true".to_string()),
                    None => ("true".to_string(), q.clone(), q),
                };
                let cont = self.block(&l.step, post)?;
                self.loops.push((brk, cont.clone()));
                let body = self.block(&l.body, cont);
                self.loops.pop();
                let body = body?;
                let mut enc = Encoder::new();
                let c = enc.encode(&l.cond)?;
                let iter = guard(
                    enc,
                    &format!("(and (=> {} {}) (=> (not {}) {}))", c, body, c, exit),
                );
                // At the head: the refined variables' facts, then the
                // invariants, each assumed like an `assume`.
                let head: Vec<Stmt> = l
                    .havoc
                    .iter()
                    .filter_map(|(_, fact)| fact.clone().map(Stmt::Assume))
                    .chain(
                        l.invariants
                            .iter()
                            .filter_map(|(_, inv)| inv.as_ref().ok().cloned().map(Stmt::Assume)),
                    )
                    .collect();
                let headed = self.block(&head, iter)?;
                let mut binds = Vec::new();
                for (v, _) in &l.havoc {
                    let h = format!("h.{}", self.fresh.len());
                    self.fresh.push(Decl {
                        symbol: h.clone(),
                        source: None,
                        ty: v.ty,
                    });
                    binds.push(format!("({} {})", v.name, h));
                }
                self.havocked = true;
                if crate::fault::active("vc-loop-no-havoc") {
                    binds.clear();
                }
                if binds.is_empty() {
                    headed
                } else {
                    format!("(let ({}) {})", binds.join(" "), headed)
                }
            }
            Stmt::Return(value) if self.at_point() && !matches!(self.goal, Goal::Call { .. }) => {
                match value {
                    Some(v) => {
                        let mut enc = Encoder::new();
                        enc.encode(v)?;
                        guard(enc, "true")
                    }
                    None => "true".to_string(),
                }
            }
            Stmt::Return(value) => match (&self.goal, value) {
                (Goal::Ensures(g), Some(v)) => {
                    let result = self
                        .result
                        .ok_or("`return` with a value VIR does not model")?;
                    let mut enc = Encoder::new();
                    let t = enc.encode(v)?;
                    // Binding `result` with `=` (not `let`) keeps it in a
                    // counterexample: the value this return produced.
                    let body = format!("(=> (= {} {}) {})", result.name, t, required(g)?);
                    guard(enc, &body)
                }
                (Goal::Ensures(g), None) => required(g)?,
                (_, Some(v)) => {
                    let mut enc = Encoder::new();
                    enc.encode(v)?;
                    guard(enc, "true")
                }
                (_, None) => "true".to_string(),
            },
        })
    }
}

fn param_decls(f: &Function) -> Vec<Decl> {
    f.params
        .iter()
        .map(|p| Decl {
            symbol: p.var.name.clone(),
            source: Some(super::source_label(&p.var.name, &p.source)),
            ty: p.var.ty,
        })
        .collect()
}

/// Does `assumptions ⇒ goal` hold for every value of `decls`? Each
/// assumption is assumed the way a `@requires` is (its trap facts hold,
/// since it was evaluated without trapping); the goal must be free of
/// traps and undefined behaviour, like any proof goal. Used to compare
/// two versions of a contract (`fastc diff`, #25).
pub fn implication_query(
    decls: Vec<Decl>,
    assumptions: &[Expr],
    goal: &Expr,
) -> Result<Query, String> {
    let assumes: Vec<Stmt> = assumptions.iter().cloned().map(Stmt::Assume).collect();
    let mut g = Gen::new(Goal::Ensures(&Expr::Bool(true)), None);
    Ok(Query {
        decls,
        vc: g.block(&assumes, required(goal)?)?,
        body_modelled: false,
        interval: false,
        result_free: None,
    })
}

/// `assume` the refined parameters' facts and every lowerable
/// `@requires`, then `post`.
fn under_requires(f: &Function, post: String) -> Result<String, String> {
    let assumes: Vec<Stmt> = f
        .param_facts
        .iter()
        .cloned()
        .chain(f.requires.iter().filter_map(|r| r.as_ref().ok().cloned()))
        .map(Stmt::Assume)
        .collect();
    let mut g = Gen::new(Goal::Ensures(&Expr::Bool(true)), None);
    g.block(&assumes, post)
}

/// Is `@requires[i]` true for every input?
pub fn requires_query(f: &Function, i: usize) -> Result<Query, String> {
    let goal = f.requires[i].as_ref().map_err(Clone::clone)?;
    Ok(Query {
        decls: param_decls(f),
        vc: required(goal)?,
        body_modelled: false,
        interval: super::interval::requires(f, i),
        result_free: None,
    })
}

/// Does every `return` of `f` satisfy `@ensures[i]`, given its
/// `@requires` and the extra entry assumptions `extra` (a candidate
/// precondition)? When the body isn't modelled, `result` is left free.
pub fn ensures_query(f: &Function, i: usize, extra: &[Expr]) -> Result<Query, String> {
    let goal = f.ensures[i].as_ref().map_err(Clone::clone)?;
    let mut decls = param_decls(f);
    if let Some(r) = &f.result {
        decls.push(Decl {
            symbol: r.name.clone(),
            source: Some(super::source_label(&r.name, "result")),
            ty: r.ty,
        });
    }
    let extra_exprs = extra;
    let extra: Vec<Stmt> = extra.iter().cloned().map(Stmt::Assume).collect();
    match &f.body {
        Ok(body) => {
            let mut g = Gen::new(Goal::Ensures(goal), f.result.as_ref());
            // Falling off the end of a function that returns a value is
            // not a valid execution. A void function falling off the end
            // runs no `@ensures` check in the generated C, but the clause
            // is still required there, so a proof means what it says on
            // every exit.
            let end = if f.returns_value {
                "false".to_string()
            } else if crate::fault::active("vc-void-falloff-true") {
                "true".to_string()
            } else {
                required(goal)?
            };
            let mut stmts = extra;
            stmts.extend(body.iter().cloned());
            let vc = g.block(&stmts, end)?;
            decls.extend(std::mem::take(&mut g.fresh));
            let result_free = unconstrained(f, &g, &vc);
            Ok(Query {
                decls,
                vc,
                body_modelled: true,
                interval: super::interval::ensures(f, i, extra_exprs),
                result_free,
            })
        }
        Err(why) => {
            let mut g = Gen::new(Goal::Ensures(goal), None);
            let post = g.block(&extra, required(goal)?)?;
            if !f.params_stable {
                // The clause reads the parameters at `return`, and the
                // body may have changed them: nothing is known about
                // them there, so no @requires is assumed and a model
                // proves nothing.
                return Ok(Query {
                    decls,
                    vc: post,
                    body_modelled: false,
                    interval: false,
                    result_free: Some(format!(
                        "the function body is not modelled ({}; it also changes its \
                         parameters), so `result` is unconstrained",
                        why
                    )),
                });
            }
            let vc = under_requires(f, post)?;
            let mentions = f.result.as_ref().is_some_and(|r| mentions(goal, &r.name));
            Ok(Query {
                decls,
                vc,
                body_modelled: false,
                interval: false,
                result_free: mentions.then(|| {
                    format!(
                        "the function body is not modelled ({}), so `result` is unconstrained",
                        why
                    )
                }),
            })
        }
    }
}

/// Is the callee precondition `requires` (over the callee's `params`,
/// each bound to the argument at its position) satisfied at the call
/// `site` in `caller`, on every path that reaches it?
pub fn call_query(
    caller: &Function,
    site: &Span,
    params: &[(usize, Var)],
    requires: &Expr,
) -> Result<Query, String> {
    let body = caller.body.as_ref().map_err(Clone::clone)?;
    if count_sites(body, site) != 1 {
        return Err("the call site is not unique in the modelled body".into());
    }
    let mut g = Gen::new(
        Goal::Call {
            site,
            params,
            requires,
        },
        None,
    );
    let vc = g.block(body, "true".to_string())?;
    let mut decls = param_decls(caller);
    decls.extend(std::mem::take(&mut g.fresh));
    let result_free = unconstrained(caller, &g, &vc);
    Ok(Query {
        decls,
        vc,
        body_modelled: true,
        interval: super::interval::call(caller, site, params, requires),
        result_free,
    })
}

/// Why a model of a VC over `f`'s body proves nothing, if it doesn't: it
/// went through a loop, a branch condition was abstracted (#127), or it
/// read a call's result, which the VC leaves free (#93: such a model
/// need not be a value the callee returns).
fn unconstrained(f: &Function, g: &Gen<'_>, vc: &str) -> Option<String> {
    if g.havocked {
        Some(LOOP_MODEL.to_string())
    } else if f.abstracted.is_some() {
        f.abstracted.clone()
    } else if g.called.iter().any(|h| has_token(vc, h)) {
        Some(CALL_MODEL.to_string())
    } else {
        None
    }
}

/// Does the SMT text `s` mention the symbol `sym`?
fn has_token(s: &str, sym: &str) -> bool {
    s.split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .any(|tok| tok == sym)
}

/// Why a model of a VC that reads an unconstrained value proves nothing.
const CALL_MODEL: &str = concat!(
    "the model may rely on a value the verifier leaves unconstrained (a call's result, ",
    "or the payload of an `opt` / `res`), so it need not be one the program produces"
);

/// Why a model of a VC through a loop proves nothing.
const LOOP_MODEL: &str = "the model is a loop state the invariants allow, which may not be \
                          reachable; strengthen the @invariant clauses";

/// Does the `Assert` at `site` hold whenever it is reached, given the
/// `@requires` and the extra entry assumptions `extra`? Needs a modelled
/// body.
pub fn point_query(f: &Function, site: &Site, extra: &[Expr]) -> Result<Query, String> {
    let body = f.body.as_ref().map_err(Clone::clone)?;
    match count(
        body,
        &|s| matches!(s, Stmt::Assert { site: t, .. } if t == site),
    ) {
        0 => {
            return Err("the point is not modelled (its value or predicate is outside VIR)".into());
        }
        1 => {}
        _ => return Err("the point is not unique in the modelled body".into()),
    }
    let mut g = Gen::new(Goal::Point(site), None);
    let mut stmts: Vec<Stmt> = extra.iter().cloned().map(Stmt::Assume).collect();
    stmts.extend(body.iter().cloned());
    let vc = g.block(&stmts, "true".to_string())?;
    let mut decls = param_decls(f);
    decls.extend(std::mem::take(&mut g.fresh));
    let result_free = unconstrained(f, &g, &vc);
    Ok(Query {
        decls,
        vc,
        body_modelled: true,
        interval: extra.is_empty() && super::interval::point(f, site),
        result_free,
    })
}

/// Does the safety check at `site` never fire, on any path that reaches
/// it (#63, #88)? Needs a modelled body, in which the check is unique.
pub fn check_query(f: &Function, site: &Site) -> Result<Query, String> {
    let body = f.body.as_ref().map_err(Clone::clone)?;
    if count(
        body,
        &|s| matches!(s, Stmt::Check { site: t, .. } if t == site),
    ) != 1
    {
        return Err("the check is not unique in the modelled body".into());
    }
    let mut g = Gen::new(Goal::Check(site), None);
    let vc = g.block(body, "true".to_string())?;
    let mut decls = param_decls(f);
    decls.extend(std::mem::take(&mut g.fresh));
    let result_free = unconstrained(f, &g, &vc);
    Ok(Query {
        decls,
        vc,
        body_modelled: true,
        interval: super::interval::check(f, site),
        result_free,
    })
}

/// Does the invariant with span `inv` hold on entry to its loop
/// (`preserved == false`), or is it preserved by every iteration?
pub fn invariant_query(f: &Function, inv: &Span, preserved: bool) -> Result<Query, String> {
    let body = f.body.as_ref().map_err(Clone::clone)?;
    let found = count(body, &|s| match s {
        Stmt::Loop(l) => l.invariants.iter().any(|(s, _)| s == inv),
        _ => false,
    });
    if found != 1 {
        return Err("the loop is not modelled".into());
    }
    let goal = if preserved {
        Goal::InvPreserved(inv)
    } else {
        Goal::InvEntry(inv)
    };
    let mut g = Gen::new(goal, None);
    let vc = g.block(body, "true".to_string())?;
    let mut decls = param_decls(f);
    decls.extend(std::mem::take(&mut g.fresh));
    let result_free = unconstrained(f, &g, &vc);
    Ok(Query {
        decls,
        vc,
        body_modelled: true,
        interval: false,
        result_free,
    })
}

/// How many statements (nested ones included) satisfy `pred`.
fn count(stmts: &[Stmt], pred: &dyn Fn(&Stmt) -> bool) -> usize {
    stmts
        .iter()
        .map(|s| {
            usize::from(pred(s))
                + match s {
                    Stmt::If { then_, else_, .. } => count(then_, pred) + count(else_, pred),
                    Stmt::Loop(l) => count(&l.body, pred) + count(&l.step, pred),
                    _ => 0,
                }
        })
        .sum()
}

/// Like [`call_query`] for a caller whose body isn't modelled but whose
/// parameters never change: `args` are lowered at entry, and only the
/// caller's `@requires` are assumed.
pub fn call_query_at_entry(
    caller: &Function,
    params: &[(Var, Expr)],
    requires: &Expr,
) -> Result<Query, String> {
    let mut enc = Encoder::new();
    let mut binds = Vec::new();
    for (var, arg) in params {
        binds.push(format!("({} {})", var.name, enc.encode(arg)?));
    }
    let r = required(requires)?;
    let body = if binds.is_empty() {
        r
    } else {
        format!("(let ({}) {})", binds.join(" "), r)
    };
    let vc = under_requires(caller, guard(enc, &body))?;
    Ok(Query {
        decls: param_decls(caller),
        vc,
        body_modelled: false,
        interval: super::interval::call_at_entry(caller, params, requires),
        result_free: None,
    })
}

/// Can the caller's `@requires` and `extra` hold together? The query's
/// "counterexample" is a witness, so `Failed` means satisfiable.
pub fn satisfiable_query(f: &Function, extra: &[Expr]) -> Result<Query, String> {
    let mut parts = Vec::new();
    for e in f
        .param_facts
        .iter()
        .chain(f.requires.iter().filter_map(|r| r.as_ref().ok()))
        .chain(extra)
    {
        parts.push(required(e)?);
    }
    Ok(Query {
        decls: param_decls(f),
        vc: format!("(not {})", and_all(&parts)),
        body_modelled: false,
        interval: false,
        result_free: None,
    })
}

fn count_sites(stmts: &[Stmt], site: &Span) -> usize {
    count(
        stmts,
        &|s| matches!(s, Stmt::Call { site: s, .. } if s == site),
    )
}

/// Does `e` mention the variable `name`?
pub fn mentions(e: &Expr, name: &str) -> bool {
    match e {
        Expr::Var(v) => v.name == name,
        Expr::Bool(_) | Expr::Int(..) => false,
        Expr::Not(a) | Expr::Neg(a, _) | Expr::Cast(a, _, _) => mentions(a, name),
        Expr::BitNot(a, _) => mentions(a, name),
        Expr::Arith(_, a, b, _)
        | Expr::Bit(_, a, b, _)
        | Expr::Cmp(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b) => mentions(a, name) || mentions(b, name),
    }
}
