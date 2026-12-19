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
//! where the goal `G` (or the callee's `@requires`, `R`) is required with
//! its own traps and definedness: `U(G) ∧ T(G) ∧ G`. Traps in code that
//! already ran are assumptions (the path ended otherwise); undefined
//! behaviour is never assumed away. Substitution is SMT `let`, so the
//! formula stays linear in straight-line code; `if` duplicates its
//! continuation, and a formula over [`MAX_VC_BYTES`] is refused.

use std::fmt::Write as _;

use crate::discharge::bv::{self, Encoder, and_all, implies};

use super::{Expr, Function, Stmt, Ty, Var};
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
    /// parameters an unmodelled body may change): why. A model is then
    /// not a counterexample, only an inconclusive answer.
    pub result_free: Option<String>,
}

impl Query {
    /// The `QF_BV` script asking for a counterexample.
    pub fn script(&self, budget_ms: u64) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "(set-option :timeout {})", budget_ms);
        out.push_str("(set-logic QF_BV)\n");
        for d in &self.decls {
            let _ = writeln!(out, "(declare-const {} {})", d.symbol, bv::sort(d.ty));
        }
        let _ = writeln!(out, "(assert (not {}))", self.vc);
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
}

struct Gen<'a> {
    goal: Goal<'a>,
    fresh: Vec<Decl>,
    result: Option<&'a Var>,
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

/// A goal that must hold outright: `U(G) ∧ T(G) ∧ G`, with `T` unguarded
/// by short circuits (the generated checks run either way).
fn required(e: &Expr) -> Result<String, String> {
    let mut enc = Encoder::new();
    let g = enc.encode(e)?;
    let mut all = enc.ub;
    all.extend(enc.traps_all);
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
                guard(
                    enc,
                    &format!("(and (=> {} {}) (=> (not {}) {}))", c, w1, c, w2),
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
                        let r = required(requires)?;
                        if binds.is_empty() {
                            r
                        } else {
                            format!("(let ({}) {})", binds.join(" "), r)
                        }
                    }
                    None => match dest {
                        Some(d) => {
                            let h = format!("h.{}", self.fresh.len());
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
                (Goal::Call { .. }, Some(v)) => {
                    let mut enc = Encoder::new();
                    enc.encode(v)?;
                    guard(enc, "true")
                }
                (Goal::Call { .. }, None) => "true".to_string(),
            },
        })
    }
}

fn param_decls(f: &Function) -> Vec<Decl> {
    f.params
        .iter()
        .map(|p| Decl {
            symbol: p.var.name.clone(),
            source: Some(p.source.clone()),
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
    let mut g = Gen {
        goal: Goal::Ensures(&Expr::Bool(true)),
        fresh: Vec::new(),
        result: None,
    };
    Ok(Query {
        decls,
        vc: g.block(&assumes, required(goal)?)?,
        body_modelled: false,
        interval: false,
        result_free: None,
    })
}

/// `assume` every lowerable `@requires`, then `post`.
fn under_requires(f: &Function, post: String) -> Result<String, String> {
    let assumes: Vec<Stmt> = f
        .requires
        .iter()
        .filter_map(|r| r.as_ref().ok().cloned().map(Stmt::Assume))
        .collect();
    let mut g = Gen {
        goal: Goal::Ensures(&Expr::Bool(true)),
        fresh: Vec::new(),
        result: None,
    };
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
            source: Some("result".to_string()),
            ty: r.ty,
        });
    }
    let extra_exprs = extra;
    let extra: Vec<Stmt> = extra.iter().cloned().map(Stmt::Assume).collect();
    match &f.body {
        Ok(body) => {
            let mut g = Gen {
                goal: Goal::Ensures(goal),
                fresh: Vec::new(),
                result: f.result.as_ref(),
            };
            // Falling off the end of a function that returns a value is
            // not a valid execution. A void function falling off the end
            // runs no `@ensures` check in the generated C, but the clause
            // is still required there, so a proof means what it says on
            // every exit.
            let end = if f.returns_value {
                "false".to_string()
            } else {
                required(goal)?
            };
            let mut stmts = extra;
            stmts.extend(body.iter().cloned());
            let vc = g.block(&stmts, end)?;
            decls.extend(g.fresh);
            Ok(Query {
                decls,
                vc,
                body_modelled: true,
                interval: super::interval::ensures(f, i, extra_exprs),
                result_free: None,
            })
        }
        Err(why) => {
            let mut g = Gen {
                goal: Goal::Ensures(goal),
                fresh: Vec::new(),
                result: None,
            };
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
                    result_free: Some(format!("{}; it also changes its parameters", why)),
                });
            }
            let vc = under_requires(f, post)?;
            let mentions = f.result.as_ref().is_some_and(|r| mentions(goal, &r.name));
            Ok(Query {
                decls,
                vc,
                body_modelled: false,
                interval: false,
                result_free: mentions.then(|| why.clone()),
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
    let mut g = Gen {
        goal: Goal::Call {
            site,
            params,
            requires,
        },
        fresh: Vec::new(),
        result: None,
    };
    let vc = g.block(body, "true".to_string())?;
    let mut decls = param_decls(caller);
    decls.extend(g.fresh);
    Ok(Query {
        decls,
        vc,
        body_modelled: true,
        interval: super::interval::call(caller, site, params, requires),
        result_free: None,
    })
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
        .requires
        .iter()
        .filter_map(|r| r.as_ref().ok())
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
    stmts
        .iter()
        .map(|s| match s {
            Stmt::Call { site: s, .. } if s == site => 1,
            Stmt::If { then_, else_, .. } => count_sites(then_, site) + count_sites(else_, site),
            _ => 0,
        })
        .sum()
}

/// Does `e` mention the variable `name`?
pub fn mentions(e: &Expr, name: &str) -> bool {
    match e {
        Expr::Var(v) => v.name == name,
        Expr::Bool(_) | Expr::Int(..) => false,
        Expr::Not(a) | Expr::Neg(a, _) | Expr::Cast(a, _, _) => mentions(a, name),
        Expr::Arith(_, a, b, _) | Expr::Cmp(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) => {
            mentions(a, name) || mentions(b, name)
        }
    }
}
