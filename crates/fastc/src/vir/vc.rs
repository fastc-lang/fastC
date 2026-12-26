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

use crate::discharge::bv::{self, Encoder, Pol, Quants, and_all, implies};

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
    /// When `vc` instantiated a quantifier (RFC 0012), which only ever
    /// asks more, the same query with SMT quantifiers: asked when `vc` is
    /// not proven, for the verdict.
    pub exact: Option<Box<Query>>,
    /// When not empty, the queries the solver asks instead of `vc`: the
    /// same obligation one exit at a time (RFC 0012). It holds when every
    /// part does.
    pub split: Vec<Query>,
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
        // The fresh constants of float encodings (RFC 0020), named in
        // order of appearance.
        let (vc, fresh) = bv::canonical_fresh(&self.vc);
        // Quantifiers and slices' elements (RFC 0012) leave `QF_BV`: Z3
        // then picks its solver for arrays and quantified bitvectors.
        // Floats (RFC 0020) are `QF_BVFP`, or `QF_ABVFP` with arrays.
        let floats = self.uses_floats();
        let arrays = self.decls.iter().any(|d| matches!(d.ty, Ty::Elems(_)));
        let quantified = vc.contains("(forall ") || vc.contains("(exists ");
        match (floats, arrays, quantified) {
            (_, _, true) => {}
            (false, false, false) => out.push_str("(set-logic QF_BV)\n"),
            (false, true, false) => {}
            (true, false, false) => out.push_str("(set-logic QF_BVFP)\n"),
            (true, true, false) => out.push_str("(set-logic QF_ABVFP)\n"),
        }
        for d in &self.decls {
            let _ = writeln!(out, "(declare-const {} {})", d.symbol, bv::sort(d.ty));
        }
        for (symbol, sort) in &fresh {
            let _ = writeln!(out, "(declare-const {} {})", symbol, sort);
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
        if sizes.is_empty() && !vc.contains(bv::W32) {
            let _ = writeln!(out, "(assert (not {}))", vc);
        } else {
            let _ = writeln!(out, "(declare-const {} Bool)", bv::W32);
            if crate::fault::active("vc-usize-64-only") {
                let _ = writeln!(out, "(assert (not {}))", bv::W32);
            }
            let _ = writeln!(out, "(assert (=> {} {}))", bv::W32, and_all(&sizes));
            let _ = writeln!(out, "(assert (not {}))", vc);
        }
        // The first elements of every named slice, as constants a model
        // shows (RFC 0012). Each is defined by an equation, so they don't
        // change what is satisfiable.
        for (symbol, _, d) in self.probes() {
            let Ty::Elems(t) = d.ty else { continue };
            let i = symbol.rsplit('.').next().unwrap_or("0");
            let _ = writeln!(
                out,
                "(declare-const {} {})\n(assert (= {} (select {} (_ bv{} 64))))",
                symbol,
                bv::sort(Ty::Int(t)),
                symbol,
                d.symbol,
                i
            );
        }
        out.push_str("(check-sat)\n");
        // Only answered after `sat`; after `unsat` Z3 prints an error line,
        // which is never read.
        out.push_str("(get-model)\n");
        out
    }

    /// Does the query reason about floats (RFC 0020)?
    pub fn uses_floats(&self) -> bool {
        self.decls.iter().any(|d| matches!(d.ty, Ty::Float(_)))
            || self.vc.contains("FloatingPoint")
            || self.vc.contains("(_ to_fp")
    }

    /// Does the query use quantifiers or arrays (RFC 0012)?
    pub fn beyond_qf_bv(&self) -> bool {
        self.decls.iter().any(|d| matches!(d.ty, Ty::Elems(_)))
            || self.vc.contains("(forall ")
            || self.vc.contains("(exists ")
    }

    /// The probes of the elements of the named slices (RFC 0012), for the
    /// first [`ELEMENT_PROBES`] indexes: each one's SMT symbol, its source
    /// name (such as `s[0]`) and the slice's elements.
    pub fn probes(&self) -> Vec<(String, String, &Decl)> {
        let mut out = Vec::new();
        for (k, d) in self.decls.iter().enumerate() {
            let (Ty::Elems(_), Some(source)) = (d.ty, &d.source) else {
                continue;
            };
            let base = source.trim_end_matches("[]");
            for i in 0..ELEMENT_PROBES {
                out.push((format!("e.{}.{}", k, i), format!("{}[{}]", base, i), d));
            }
        }
        out
    }
}

/// How many elements of each slice a counterexample shows (RFC 0012). A
/// counterexample with a longer slice is reported as inconclusive: its
/// other elements are not known.
pub const ELEMENT_PROBES: usize = 8;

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
    /// The `@decreases` measure of the loop with this span is defined
    /// whenever its body starts, and non-negative there whenever the
    /// iteration reaches a back edge (#294).
    DecBound(&'a Span),
    /// The measure of the loop with this span is smaller at every back
    /// edge than where the iteration's body started (#294).
    DecStep(&'a Span),
    /// The recursive call at `site`: `old`, the caller's measure on entry,
    /// is non-negative there, and the callee's measure (over its `params`,
    /// bound to the arguments) is below it (#294).
    DecCall {
        site: &'a Span,
        params: &'a [(usize, Var)],
        measure: &'a [Expr],
        old: &'a [Var],
    },
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum InvariantMode {
    Normal,
    Independent,
    // Diagnostic only. Never use this weaker query to discharge a goal.
    Definedness,
}

struct Gen<'a> {
    goal: Goal<'a>,
    fresh: Vec<Decl>,
    /// How quantifiers are encoded (RFC 0012): replaced where they can be
    /// (see `bv::QuantState`), or `None` as SMT quantifiers.
    quants: Option<Quants>,
    result: Option<&'a Var>,
    /// For each enclosing loop: what `break` and `continue` lead to.
    loops: Vec<(String, String)>,
    /// Did the VC havoc anything (go through a loop)?
    havocked: bool,
    invariant_mode: InvariantMode,
    // Diagnostic replay only: guard assertions by their cast ranges,
    // except at the optional site whose range failure we are isolating.
    cast_probe: Option<CastProbe<'a>>,
    /// The symbols of call results the VC leaves free and reads.
    called: Vec<String>,
    /// Checking an `@ensures` one `return` at a time (RFC 0012): the
    /// position, in the order the generator meets them, of the only
    /// `return` whose goal is checked, and how many it has met.
    split: Option<usize>,
    returns: usize,
}

impl<'a> Gen<'a> {
    fn new(goal: Goal<'a>, result: Option<&'a Var>) -> Self {
        Gen {
            goal,
            fresh: Vec::new(),
            quants: None,
            result,
            loops: Vec::new(),
            havocked: false,
            invariant_mode: InvariantMode::Normal,
            cast_probe: None,
            called: Vec::new(),
            split: None,
            returns: 0,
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
                | Goal::DecBound(_)
                | Goal::DecStep(_)
                | Goal::DecCall { .. }
        )
    }
}

/// `D → (U ∧ (T → body))` for the side facts collected in `enc`, where
/// `D` defines the fresh constants of float encodings (RFC 0020; see
/// `discharge::bv`), which hold by construction.
fn guard(enc: Encoder, body: &str) -> String {
    let inner = implies(&enc.traps, body);
    let checked = if enc.ub.is_empty() {
        inner
    } else {
        let mut all = enc.ub;
        all.push(inner);
        and_all(&all)
    };
    implies(&enc.defs, &checked)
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
        // Unsigned negation traps unless its operand is 0 (RFC 0033).
        CheckGoal::Op(Expr::Neg(a, t)) => {
            let x = enc.encode(a)?;
            bv::neg_trap(&x, *t)?.ok_or("the operation never traps")?
        }
        CheckGoal::Op(Expr::Bit(op, a, b, t)) => {
            let l = enc.encode(a)?;
            let r = enc.encode(b)?;
            bv::shift_trap(*op, &l, &r, *t)?.ok_or("the operation never traps")?
        }
        // A float division's zero divisor, and a float conversion that
        // does not fit its integer type (RFC 0020).
        CheckGoal::Op(Expr::FArith(op, a, b, t)) => {
            enc.encode(a)?;
            let r = enc.encode(b)?;
            bv::float_div_trap(*op, &bv::as_fp(&r, *t), *t).ok_or("the operation never traps")?
        }
        CheckGoal::Op(Expr::FCast(a, Ty::Float(f), Ty::Int(i))) => {
            let x = enc.encode(a)?;
            bv::float_to_int_trap(&bv::as_fp(&x, *f), *f, *i)?.ok_or("the operation never traps")?
        }
        CheckGoal::Op(_) => return Err("not a checked operation".into()),
        CheckGoal::Unproven(why) => return Err(why.clone()),
        CheckGoal::SubRange { lo, hi, len, .. } => {
            for e in [lo, hi, len] {
                if e.ty() != Ty::Int(super::IntTy::USIZE) {
                    return Err("a sub-slice bound is not a usize".into());
                }
            }
            let (l, h, n) = (enc.encode(lo)?, enc.encode(hi)?, enc.encode(len)?);
            if crate::fault::active("vc-subrange-goal-true") {
                "true".to_string()
            } else {
                format!("(and (bvule {} {}) (bvule {} {}))", l, h, h, n)
            }
        }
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
    required_in(e, None, false)
}

/// [`required`], encoding quantifiers with `quants` when it is set (RFC
/// 0012; see `bv::QuantState`): a goal is at positive polarity.
fn required_in(e: &Expr, quants: Option<&Quants>, probe: bool) -> Result<String, String> {
    let mut enc = match quants {
        Some(q) => Encoder::with(q, Pol::Pos),
        None => Encoder::new(),
    };
    let g = enc.encode(e)?;
    if probe {
        guard_casts(&mut enc);
    }
    let mut all = enc.ub;
    if !crate::fault::active("vc-goal-traps-dropped") {
        all.extend(enc.traps);
    }
    all.extend(enc.goal_traps);
    all.push(g);
    Ok(implies(&enc.defs, &and_all(&all)))
}

impl Gen<'_> {
    /// Meet a `return`: is its goal the one checked (always, unless the
    /// query is split)?
    fn this_return(&mut self) -> bool {
        let k = self.returns;
        self.returns += 1;
        self.split.is_none_or(|s| s == k)
    }

    /// A goal: [`required_in`] with this query's quantifier state.
    fn required(&self, e: &Expr) -> Result<String, String> {
        required_in(e, self.quants.as_ref(), false)
    }

    fn invariant_goal(&self, e: &Expr) -> Result<String, String> {
        if self.invariant_mode != InvariantMode::Definedness {
            return self.required(e);
        }
        // Ask for the range side conditions without requiring the
        // predicate itself. A false predicate need not mean a bad cast.
        let mut enc = match &self.quants {
            Some(q) => Encoder::with(q, Pol::Pos),
            None => Encoder::new(),
        };
        enc.encode(e)?;
        Ok(implies(&enc.defs, &and_all(&enc.ub)))
    }

    /// An encoder for an assumption (negative polarity, RFC 0012).
    fn assumed(&self) -> Encoder {
        match &self.quants {
            Some(q) => Encoder::with(q, Pol::Neg),
            None => Encoder::new(),
        }
    }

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
                // A value nothing after reads (#285: the result of a
                // transparent call the goal doesn't depend on): only its
                // trap facts matter, so a model never rests on what it
                // read.
                if !reads(&q, &var.name) {
                    return Ok(guard(enc, &q));
                }
                guard(enc, &format!("(let (({} {})) {})", var.name, t, q))
            }
            Stmt::Assume(e) => {
                let mut enc = self.assumed().relevant_to(&q);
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
                site,
                callee,
                args,
                elems,
                dest,
            } => {
                let mut enc = Encoder::new();
                let terms = args
                    .iter()
                    .map(|a| a.as_ref().map(|a| enc.encode(a)).transpose())
                    .collect::<Result<Vec<_>, _>>()?;
                let elem_terms = elems
                    .iter()
                    .map(|a| a.as_ref().map(|a| enc.encode(a)).transpose())
                    .collect::<Result<Vec<_>, _>>()?;
                let dec_goal;
                let target = match &self.goal {
                    Goal::Call {
                        site: t,
                        params,
                        requires,
                    } if *t == site => Some((*params, *requires)),
                    Goal::DecCall {
                        site: t,
                        params,
                        measure,
                        old,
                    } if *t == site => {
                        let new: Vec<Expr> = measure.to_vec();
                        let old: Vec<Expr> = old.iter().cloned().map(Expr::Var).collect();
                        dec_goal = Expr::And(
                            Box::new(non_negative(&old)?),
                            Box::new(lex_less(&new, &old)),
                        );
                        Some((*params, &dec_goal))
                    }
                    _ => None,
                };
                let body = match target {
                    Some((params, requires)) => {
                        let mut binds = Vec::new();
                        for (pos, var) in params.iter() {
                            let from = if matches!(var.ty, Ty::Elems(_)) {
                                &elem_terms
                            } else {
                                &terms
                            };
                            let Some(Some(t)) = from.get(*pos) else {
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
                            self.required(requires)?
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
                            if reads(&q, &d.name) && callee != super::FRESH_VEC_ELEMS {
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
                let probe = site.kind == super::SiteKind::Assert
                    && self.cast_probe.is_some_and(|p| p.keep != Some(&site.span));
                if matches!(self.goal, Goal::Point(target) if target == site) {
                    required_in(cond, self.quants.as_ref(), probe)?
                } else {
                    let mut enc = self.assumed().relevant_to(&q);
                    let t = enc.encode(cond)?;
                    if probe {
                        guard_casts(&mut enc);
                    }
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
                let defs = std::mem::take(&mut enc.defs);
                let mut all = enc.ub;
                all.extend(enc.traps);
                all.push(format!("(let (({} {})) {})", var.name, t, q));
                implies(&defs, &and_all(&all))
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
                    return self.invariant_goal(inv.as_ref().map_err(Clone::clone)?);
                }
                let preserved = match self.goal {
                    Goal::InvPreserved(target) => l
                        .invariants
                        .iter()
                        .find(|(s, _)| s == target)
                        .map(|(_, inv)| inv.as_ref().map_err(Clone::clone)),
                    _ => None,
                };
                // A check of the condition's operations (#403): it holds
                // on entry, and at every back edge given that it held at
                // the head (the C performs it at every head).
                let head_check = match self.goal {
                    Goal::Check(target) => l.cond_checks.iter().find_map(|s| match s {
                        Stmt::Check { site, goal } if site == target => Some(goal),
                        _ => None,
                    }),
                    _ => None,
                };
                let entry_check = match head_check {
                    Some(goal) => Some(check_required(goal)?),
                    None => None,
                };
                // A goal about this loop's measure (#294), at every back
                // edge, over its values captured where the body started:
                // they are non-negative (bound), or the measure is now
                // smaller (step). The bound's capture is ghost code, so the
                // measure must be defined there.
                let mut prefix: Vec<Stmt> = Vec::new();
                let mut step_goal: Option<String> = None;
                match self.goal {
                    Goal::DecBound(target) | Goal::DecStep(target) if *target == l.span => {
                        let bound = matches!(self.goal, Goal::DecBound(_));
                        let m = l.decreases.as_ref().ok_or("the loop has no measure")?;
                        let (capture, old) =
                            measure_capture(m, &format!("d.{}", self.fresh.len()), bound)?;
                        let goal = if bound {
                            non_negative(&old)?
                        } else {
                            measure_less(m, &old)?
                        };
                        prefix = capture;
                        step_goal = Some(if crate::fault::active("term-step-goal-true") {
                            "true".to_string()
                        } else {
                            self.required(&goal)?
                        });
                    }
                    _ => {}
                }
                let target_loop = preserved.is_some();
                let (post, exit, brk) = match (preserved, step_goal) {
                    _ if head_check.is_some() => (
                        check_required(head_check.ok_or("no check")?)?,
                        "true".to_string(),
                        "true".to_string(),
                    ),
                    (Some(inv), _) => (
                        self.invariant_goal(inv?)?,
                        "true".to_string(),
                        "true".to_string(),
                    ),
                    (None, Some(goal)) => (goal, "true".to_string(), "true".to_string()),
                    (None, None) => ("true".to_string(), q.clone(), q),
                };
                let cont = self.block(&l.step, post)?;
                self.loops.push((brk, cont.clone()));
                let body = self.block(&l.body, cont);
                self.loops.pop();
                let body = self.block(&prefix, body?)?;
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
                            // A sibling's undefined cast can fail the VC before the
                            // actual goal. Retry without sibling assumptions only
                            // at the target loop (a stronger induction obligation).
                            .filter(|(span, _)| {
                                self.invariant_mode != InvariantMode::Independent
                                    || !target_loop
                                    || matches!(self.goal, Goal::InvPreserved(s) if s == span)
                            })
                            .filter_map(|(_, inv)| inv.as_ref().ok().cloned().map(Stmt::Assume)),
                    )
                    .collect();
                let headed = self.block(&head, iter)?;
                let mut binds = Vec::new();
                for (v, _) in &l.havoc {
                    let h = format!("h.{}", self.fresh.len());
                    self.fresh.push(Decl {
                        symbol: h.clone(),
                        source: Some(format!(
                            "loop.{}",
                            v.name.rsplit('.').next().unwrap_or(&v.name)
                        )),
                        ty: v.ty,
                    });
                    binds.push(format!("({} {})", v.name, h));
                }
                self.havocked = true;
                if crate::fault::active("vc-loop-no-havoc") {
                    binds.clear();
                }
                let vc = if binds.is_empty() {
                    headed
                } else {
                    format!("(let ({}) {})", binds.join(" "), headed)
                };
                match entry_check {
                    Some(entry) => format!("(and {} {})", entry, vc),
                    None => vc,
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
            Stmt::Return(value) if matches!(self.goal, Goal::Ensures(_)) && !self.this_return() => {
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
                    let body = format!("(=> (= {} {}) {})", result.name, t, self.required(g)?);
                    guard(enc, &body)
                }
                (Goal::Ensures(g), None) => self.required(g)?,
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

/// Every expression of `f` (its contract, refinement facts and body), in
/// a fixed order.
fn function_exprs<'f>(f: &'f Function, out: &mut Vec<&'f Expr>) {
    fn stmts<'f>(ss: &'f [Stmt], out: &mut Vec<&'f Expr>) {
        for s in ss {
            match s {
                Stmt::Assign { value: e, .. }
                | Stmt::Ghost { value: e, .. }
                | Stmt::Eval(e)
                | Stmt::Assume(e)
                | Stmt::Assert { cond: e, .. } => out.push(e),
                Stmt::Return(e) => out.extend(e.iter()),
                Stmt::Call { args, elems, .. } => out.extend(args.iter().chain(elems).flatten()),
                Stmt::If { cond, then_, else_ } => {
                    out.push(cond);
                    stmts(then_, out);
                    stmts(else_, out);
                }
                Stmt::Loop(l) => {
                    out.extend(l.invariants.iter().filter_map(|(_, i)| i.as_ref().ok()));
                    out.extend(l.havoc.iter().filter_map(|(_, f)| f.as_ref()));
                    out.push(&l.cond);
                    stmts(&l.cond_checks, out);
                    stmts(&l.body, out);
                    stmts(&l.step, out);
                }
                Stmt::Check { goal, .. } => match goal {
                    CheckGoal::Op(e) => out.push(e),
                    CheckGoal::InRange { index, len, .. } => {
                        out.push(index);
                        out.push(len);
                    }
                    CheckGoal::SubRange { lo, hi, len, .. } => {
                        out.push(lo);
                        out.push(hi);
                        out.push(len);
                    }
                    CheckGoal::Unproven(_) => {}
                },
                Stmt::Break | Stmt::Continue => {}
            }
        }
    }
    out.extend(f.param_facts.iter());
    out.extend(f.requires.iter().filter_map(|r| r.as_ref().ok()));
    out.extend(f.ensures.iter().filter_map(|r| r.as_ref().ok()));
    if let Ok(body) = &f.body {
        stmts(body, out);
    }
}

/// The quantifier state for a query over `f` and the expressions `also`
/// (RFC 0012; see `bv::QuantState`), with the constants it declares up
/// front: the skolem constant of each quantifier occurrence, and every
/// local the candidate terms read (as a global the VC's `let`s shadow, so
/// a term is well-formed wherever it is used). `None` when there is no
/// quantifier, or under the fault that keeps them as SMT quantifiers.
fn quants_for(f: Option<&Function>, also: &[&Expr]) -> Option<(Quants, Vec<Decl>)> {
    let mut exprs = Vec::new();
    if let Some(f) = f {
        function_exprs(f, &mut exprs);
    }
    exprs.extend(also.iter().copied());
    let mut st = bv::QuantState::default();
    let mut decls = Vec::new();
    let mut indexes: Vec<(u32, String)> = Vec::new();
    let mut vars: Vec<(u32, String)> = Vec::new();
    let mut locals: Vec<(String, Ty)> = Vec::new();
    for e in &exprs {
        super::walk(e, &mut |x| match x {
            Expr::Quant { all, var, .. } => {
                let id = st.ids.len();
                if let std::collections::hash_map::Entry::Vacant(v) = st.ids.entry(var.name.clone())
                {
                    v.insert(id);
                    // Only an `exists` is ever assumed with a skolem
                    // constant of its own.
                    if let (Ty::Int(t), false) = (var.ty, *all) {
                        let name = format!("sk.{}", id);
                        st.candidates.push((t.bits, name.clone()));
                        decls.push(Decl {
                            symbol: name,
                            source: None,
                            ty: var.ty,
                        });
                    }
                }
            }
            Expr::Select { index, .. } => {
                let mut bound = false;
                super::walk(index, &mut |y| {
                    bound |= matches!(y, Expr::Var(v) if v.name.starts_with("q."));
                });
                if !bound
                    && let Ty::Int(t) = index.ty()
                    && let Ok(term) = Encoder::new().encode(index)
                {
                    let pos = (64, bv::widen64(&term, t));
                    if !indexes.contains(&pos) {
                        indexes.push(pos);
                    }
                    // The variables an index reads: instances near an
                    // element the function touches.
                    super::walk(index, &mut |y| {
                        if let Expr::Var(v) = y
                            && let Ty::Int(t) = v.ty
                        {
                            let c = (t.bits, v.name.clone());
                            if !vars.contains(&c) {
                                vars.push(c);
                                if v.name.starts_with("l.") {
                                    locals.push((v.name.clone(), v.ty));
                                }
                            }
                        }
                    });
                }
            }
            _ => {}
        });
    }
    if st.ids.is_empty() {
        return None;
    }
    st.candidates.extend(indexes);
    st.candidates.extend(vars);
    for (name, ty) in locals {
        decls.push(Decl {
            symbol: name,
            source: None,
            ty,
        });
    }
    Some((std::rc::Rc::new(std::cell::RefCell::new(st)), decls))
}

/// The constants encoding made for quantifiers (RFC 0012), and whether
/// one was instantiated. A witness is named in a counterexample (`k
/// (witness)`, the index that breaks the clause) when it is the only one
/// for its quantifier.
fn quant_decls(q: &Quants) -> (Vec<Decl>, bool) {
    let st = q.borrow();
    let mut per: std::collections::HashMap<(String, usize), usize> = Default::default();
    for (_, _, w) in &st.fresh {
        if let Some(w) = w {
            *per.entry(w.clone()).or_insert(0) += 1;
        }
    }
    let decls = st
        .fresh
        .iter()
        .map(|(symbol, ty, w)| Decl {
            symbol: symbol.clone(),
            source: w
                .as_ref()
                .filter(|w| per.get(*w) == Some(&1))
                .map(|(k, _)| format!("{} (witness)", k)),
            ty: *ty,
        })
        .collect();
    (decls, st.instantiated)
}

/// Build a query with quantifiers replaced (RFC 0012), and, when one was
/// instantiated, the same query with SMT quantifiers as its `exact`
/// fallback. `build(exact)` makes one; it reports whether it instantiated
/// a quantifier.
fn with_exact(build: impl Fn(bool) -> Result<(Query, bool), String>) -> Result<Query, String> {
    let (mut q, instantiated) = build(false)?;
    if instantiated && let Ok((e, _)) = build(true) {
        q.exact = Some(Box::new(e));
    }
    Ok(q)
}

/// Install the quantifier state for `f` (and `also`) in `g`, declaring
/// its constants in `decls`. With `exact`, witnesses and skolem
/// constants still replace the quantifiers they can (the same formula),
/// but none is instantiated: the rest stay SMT quantifiers.
fn install(
    g: &mut Gen<'_>,
    decls: &mut Vec<Decl>,
    f: Option<&Function>,
    also: &[&Expr],
    exact: bool,
) {
    if let Some((q, d)) = quants_for(f, also) {
        q.borrow_mut().exact = exact;
        decls.extend(d);
        g.quants = Some(q);
    }
}

/// Declare the constants `g` made for quantifiers; whether it
/// instantiated one.
fn finish(g: &Gen<'_>, decls: &mut Vec<Decl>) -> bool {
    match &g.quants {
        Some(q) => {
            let (d, instantiated) = quant_decls(q);
            decls.extend(d);
            instantiated
        }
        None => false,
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
    with_exact(|exact| {
        let mut g = Gen::new(Goal::Ensures(&Expr::Bool(true)), None);
        let mut decls = decls.clone();
        let also: Vec<&Expr> = assumptions.iter().chain([goal]).collect();
        install(&mut g, &mut decls, None, &also, exact);
        let post = g.required(goal)?;
        let vc = g.block(&assumes, post)?;
        let instantiated = finish(&g, &mut decls);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: false,
                interval: false,
                result_free: None,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
    })
}

impl Gen<'_> {
    /// `assume` the refined parameters' facts and every lowerable
    /// `@requires`, then `post`.
    fn under_requires(&mut self, f: &Function, post: String) -> Result<String, String> {
        let assumes: Vec<Stmt> = f
            .param_facts
            .iter()
            .cloned()
            .chain(f.requires.iter().filter_map(|r| r.as_ref().ok().cloned()))
            .map(Stmt::Assume)
            .collect();
        self.block(&assumes, post)
    }
}

/// Is `@requires[i]` true for every input?
pub fn requires_query(f: &Function, i: usize) -> Result<Query, String> {
    let goal = f.requires[i].as_ref().map_err(Clone::clone)?;
    with_exact(|exact| {
        let mut g = Gen::new(Goal::Ensures(&Expr::Bool(true)), None);
        let mut decls = param_decls(f);
        install(&mut g, &mut decls, Some(f), &[], exact);
        let vc = g.required(goal)?;
        let instantiated = finish(&g, &mut decls);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: false,
                interval: super::interval::requires(f, i),
                result_free: None,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
    })
}

/// Does every `return` of `f` satisfy `@ensures[i]`, given its
/// `@requires` and the extra entry assumptions `extra` (a candidate
/// precondition)? When the body isn't modelled, `result` is left free.
pub fn ensures_query(f: &Function, i: usize, extra: &[Expr]) -> Result<Query, String> {
    let mut q = with_exact(|exact| ensures_query_in(f, i, extra, exact, None))?;
    // A quantified clause over a body with several exits is checked one
    // exit at a time (RFC 0012): each query then carries only the
    // instances that exit needs, which Z3 decides far faster than all of
    // them at once. The clause holds when it holds at every exit.
    if let (Ok(goal), Ok(body)) = (&f.ensures[i], &f.body)
        && bv::has_quant(goal)
    {
        let exits = count(body, &|s| matches!(s, Stmt::Return(_))) + usize::from(!f.returns_value);
        if exits > 1 {
            for k in 0..exits {
                q.split.push(with_exact(|exact| {
                    ensures_query_in(f, i, extra, exact, Some(k))
                })?);
            }
        }
    }
    Ok(q)
}

fn ensures_query_in(
    f: &Function,
    i: usize,
    extra: &[Expr],
    exact: bool,
    split: Option<usize>,
) -> Result<(Query, bool), String> {
    let goal = f.ensures[i].as_ref().map_err(Clone::clone)?;
    let mut decls = param_decls(f);
    for r in f.result.iter().chain(&f.result_elems) {
        decls.push(Decl {
            symbol: r.name.clone(),
            source: Some(super::source_label(&r.name, "result")),
            ty: r.ty,
        });
    }
    // The payload of an `opt` / `res` result (#285): a modelled body
    // assigns it before every `return`, so its value on entry is never
    // part of a model; unmodelled, it is as free as `result`.
    if let Some(r) = &f.result_payload {
        decls.push(Decl {
            symbol: r.name.clone(),
            source: f
                .body
                .is_err()
                .then(|| super::source_label(&r.name, "result")),
            ty: r.ty,
        });
    }
    let extra_exprs = extra;
    let also: Vec<&Expr> = extra.iter().collect();
    let extra: Vec<Stmt> = extra.iter().cloned().map(Stmt::Assume).collect();
    match &f.body {
        Ok(body) => {
            let mut g = Gen::new(Goal::Ensures(goal), f.result.as_ref());
            g.split = split;
            install(&mut g, &mut decls, Some(f), &also, exact);
            // Falling off the end of a function that returns a value is
            // not a valid execution. A void function falling off the end
            // runs no `@ensures` check in the generated C, but the clause
            // is still required there, so a proof means what it says on
            // every exit.
            // The end is the last exit of a split query (encoded first,
            // before any `return` is met).
            let returns = count(body, &|s| matches!(s, Stmt::Return(_)));
            let end = if f.returns_value {
                "false".to_string()
            } else if crate::fault::active("vc-void-falloff-true")
                || split.is_some_and(|k| k != returns)
            {
                "true".to_string()
            } else {
                g.required(goal)?
            };
            let vc = g.block(body, end)?;
            let vc = g.block(&extra, vc)?;
            decls.extend(std::mem::take(&mut g.fresh));
            let instantiated = finish(&g, &mut decls);
            let result_free = unconstrained(f, &g, &vc);
            Ok((
                Query {
                    decls,
                    vc,
                    body_modelled: true,
                    interval: super::interval::ensures(f, i, extra_exprs),
                    result_free,
                    exact: None,
                    split: Vec::new(),
                },
                instantiated,
            ))
        }
        Err(why) => {
            // The clause reads the slices' elements at the `return`, and
            // the body may have written them: there they are unknown (RFC
            // 0012), so a model proves nothing.
            let mut goal = goal.clone();
            let mut wrote = false;
            for p in f.params.iter().filter(|p| matches!(p.var.ty, Ty::Elems(_))) {
                if !mentions(&goal, &p.var.name) || crate::fault::active("vc-unmodelled-elems-kept")
                {
                    continue;
                }
                let h = format!("h.{}", decls.len());
                decls.push(Decl {
                    symbol: h.clone(),
                    source: None,
                    ty: p.var.ty,
                });
                goal = super::subst_var(
                    &goal,
                    &p.var.name,
                    &Expr::Var(Var {
                        name: h,
                        ty: p.var.ty,
                    }),
                );
                wrote = true;
            }
            let goal = &goal;
            let mut g = Gen::new(Goal::Ensures(goal), None);
            let mut also = also;
            also.push(goal);
            install(&mut g, &mut decls, Some(f), &also, exact);
            let goal_smt = g.required(goal)?;
            let post = g.block(&extra, goal_smt)?;
            if !f.params_stable {
                let instantiated = finish(&g, &mut decls);
                // The clause reads the parameters at `return`, and the
                // body may have changed them: nothing is known about
                // them there, so no @requires is assumed and a model
                // proves nothing.
                return Ok((
                    Query {
                        decls,
                        vc: post,
                        body_modelled: false,
                        interval: false,
                        result_free: Some(format!(
                            "the function body is not modelled ({}), and its parameters may \
                             not keep their entry values, so `result` is unconstrained",
                            why
                        )),
                        exact: None,
                        split: Vec::new(),
                    },
                    instantiated,
                ));
            }
            let vc = g.under_requires(f, post)?;
            let instantiated = finish(&g, &mut decls);
            let mentions = wrote
                || f.result
                    .iter()
                    .chain(&f.result_elems)
                    .chain(&f.result_payload)
                    .any(|r| mentions(goal, &r.name));
            Ok((
                Query {
                    decls,
                    vc,
                    body_modelled: false,
                    interval: false,
                    result_free: mentions.then(|| {
                        format!(
                            "the function body is not modelled ({}), so `result` (and the \
                             elements of every slice at the `return`) is unconstrained",
                            why
                        )
                    }),
                    exact: None,
                    split: Vec::new(),
                },
                instantiated,
            ))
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
    with_exact(|exact| {
        let mut g = Gen::new(
            Goal::Call {
                site,
                params,
                requires,
            },
            None,
        );
        let mut decls = param_decls(caller);
        install(&mut g, &mut decls, Some(caller), &[requires], exact);
        let vc = g
            .block(body, "true".to_string())
            .map_err(|why| match &caller.len_note {
                Some(note) if why.contains("an argument VIR does not model") => {
                    format!("{}: {}", why, note)
                }
                _ => why,
            })?;
        decls.extend(std::mem::take(&mut g.fresh));
        let instantiated = finish(&g, &mut decls);
        let result_free = unconstrained(caller, &g, &vc);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: true,
                interval: super::interval::call(caller, site, params, requires),
                result_free,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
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

/// Does the SMT text `s` read the variable `sym`: mention it other than
/// as the name a `let` binds (right after a `(`, where a variable is
/// never applied as a function)? A later `let` of the same name hides the
/// value, so it is not a read (RFC 0012: a slice's elements are often
/// forgotten and bound again before anything reads them).
fn reads(s: &str, sym: &str) -> bool {
    let bytes = s.as_bytes();
    let boundary = |c: u8| c.is_ascii_whitespace() || c == b'(' || c == b')';
    let mut from = 0;
    while let Some(k) = s[from..].find(sym) {
        let at = from + k;
        let end = at + sym.len();
        let whole =
            (at == 0 || boundary(bytes[at - 1])) && (end == bytes.len() || boundary(bytes[end]));
        if whole && !(at > 0 && bytes[at - 1] == b'(') {
            return true;
        }
        from = end;
    }
    false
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
pub(crate) const LOOP_MODEL: &str = "the model is a loop state the invariants allow, which may not be \
                          reachable; strengthen the @invariant clauses";

/// Does the `Assert` at `site` hold whenever it is reached, given the
/// `@requires` and the extra entry assumptions `extra`? Needs a modelled
/// body.
pub fn point_query(f: &Function, site: &Site, extra: &[Expr]) -> Result<Query, String> {
    point_vc(f, site, extra, None)
}

#[derive(Clone, Copy)]
struct CastProbe<'a> {
    keep: Option<&'a Span>,
}

// In the diagnostic replay only, stop the path at an out-of-range
// conversion. Never assume away mixed or unrelated definedness facts.
fn guard_casts(enc: &mut Encoder) {
    if enc.ub.len() == enc.ub_casts {
        enc.defs.append(&mut enc.ub);
    }
}

/// Diagnostic only. Never discharge an obligation with this query.
pub(crate) fn assert_cast_probe(
    f: &Function,
    site: &Site,
    keep: Option<&Span>,
) -> Result<Query, String> {
    point_vc(f, site, &[], Some(CastProbe { keep }))
}

fn point_vc(
    f: &Function,
    site: &Site,
    extra: &[Expr],
    cast_probe: Option<CastProbe<'_>>,
) -> Result<Query, String> {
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
    let assumes: Vec<Stmt> = extra.iter().cloned().map(Stmt::Assume).collect();
    let also: Vec<&Expr> = extra.iter().collect();
    with_exact(|exact| {
        let mut g = Gen::new(Goal::Point(site), None);
        g.cast_probe = cast_probe;
        let mut decls = param_decls(f);
        install(&mut g, &mut decls, Some(f), &also, exact);
        let vc = g.block(body, "true".to_string())?;
        let vc = g.block(&assumes, vc)?;
        decls.extend(std::mem::take(&mut g.fresh));
        let instantiated = finish(&g, &mut decls);
        let result_free = unconstrained(f, &g, &vc);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: true,
                interval: extra.is_empty() && super::interval::point(f, site),
                result_free,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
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
    with_exact(|exact| {
        let mut g = Gen::new(Goal::Check(site), None);
        let mut decls = param_decls(f);
        install(&mut g, &mut decls, Some(f), &[], exact);
        let vc = g.block(body, "true".to_string())?;
        decls.extend(std::mem::take(&mut g.fresh));
        let instantiated = finish(&g, &mut decls);
        let result_free = unconstrained(f, &g, &vc);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: true,
                interval: super::interval::check(f, site),
                result_free,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
    })
}

/// Does the invariant with span `inv` hold on entry to its loop
/// (`preserved == false`), or is it preserved by every iteration?
pub fn invariant_query(f: &Function, inv: &Span, preserved: bool) -> Result<Query, String> {
    invariant_vc(f, inv, preserved, InvariantMode::Normal)
}

pub(crate) fn invariant_vc(
    f: &Function,
    inv: &Span,
    preserved: bool,
    invariant_mode: InvariantMode,
) -> Result<Query, String> {
    let body = f.body.as_ref().map_err(Clone::clone)?;
    let found = count(body, &|s| match s {
        Stmt::Loop(l) => l.invariants.iter().any(|(s, _)| s == inv),
        _ => false,
    });
    if found != 1 {
        return Err("the loop is not modelled".into());
    }
    with_exact(|exact| {
        let goal = if preserved {
            Goal::InvPreserved(inv)
        } else {
            Goal::InvEntry(inv)
        };
        let mut g = Gen::new(goal, None);
        g.invariant_mode = invariant_mode;
        let mut decls = param_decls(f);
        install(&mut g, &mut decls, Some(f), &[], exact);
        let vc = g.block(body, "true".to_string())?;
        decls.extend(std::mem::take(&mut g.fresh));
        let instantiated = finish(&g, &mut decls);
        let result_free = unconstrained(f, &g, &vc);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: true,
                interval: false,
                result_free,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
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
                    Stmt::Loop(l) => {
                        count(&l.cond_checks, pred) + count(&l.body, pred) + count(&l.step, pred)
                    }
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
    let mut g = Gen::new(Goal::Ensures(&Expr::Bool(true)), None);
    let vc = g.under_requires(caller, guard(enc, &body))?;
    Ok(Query {
        decls: param_decls(caller),
        vc,
        body_modelled: false,
        interval: super::interval::call_at_entry(caller, params, requires),
        result_free: None,
        exact: None,
        split: Vec::new(),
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
        exact: None,
        split: Vec::new(),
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
    let mut found = false;
    super::walk(e, &mut |x| {
        found |= matches!(x, Expr::Var(v) if v.name == name);
    });
    found
}

/// `new <lex old` (#294): the first component that differs is smaller.
/// Components are compared at their own type (both sides have it).
pub fn lex_less(new: &[Expr], old: &[Expr]) -> Expr {
    let mut acc: Option<Expr> = None;
    for (n, o) in new.iter().zip(old).rev() {
        let less = Expr::Cmp(super::CmpOp::Lt, Box::new(n.clone()), Box::new(o.clone()));
        acc = Some(match acc {
            None => less,
            Some(rest) => {
                let eq = Expr::Cmp(super::CmpOp::Eq, Box::new(n.clone()), Box::new(o.clone()));
                Expr::Or(
                    Box::new(less),
                    Box::new(Expr::And(Box::new(eq), Box::new(rest))),
                )
            }
        });
    }
    acc.unwrap_or(Expr::Bool(false))
}

/// The lowered components of an explicit measure, or why not.
pub fn measure_components(m: &super::Measure) -> Result<Vec<Expr>, String> {
    match &m.kind {
        super::MeasureKind::Explicit(cs) => cs
            .iter()
            .map(|c| {
                c.clone()
                    .map_err(|why| format!("the measure is not modelled: {}", why))
            })
            .collect(),
        super::MeasureKind::Gap { .. } => Err("an inferred measure has no components".into()),
    }
}

/// Every component of `old` is non-negative (#294): where the measure
/// is compared, it must be bounded below.
pub fn non_negative(old: &[Expr]) -> Result<Expr, String> {
    let mut acc: Option<Expr> = None;
    for c in old.iter().rev() {
        let super::Ty::Int(t) = c.ty() else {
            return Err("a measure component is not an integer".into());
        };
        let zero = if crate::fault::active("term-bound-unchecked") {
            Expr::Int(t.min(), t)
        } else {
            Expr::Int(0, t)
        };
        let ge = Expr::Cmp(super::CmpOp::Ge, Box::new(c.clone()), Box::new(zero));
        acc = Some(match acc {
            None => ge,
            Some(rest) => Expr::And(Box::new(ge), Box::new(rest)),
        });
    }
    acc.ok_or_else(|| "the measure is empty".into())
}

/// The statements that capture a loop's measure where an iteration's
/// body starts (into fresh variables named `prefix.k`), and those
/// variables. As ghost code (`ghost`), the capture requires the measure
/// to be defined; otherwise it assumes it (another obligation requires
/// it).
pub fn measure_capture(
    m: &super::Measure,
    prefix: &str,
    ghost: bool,
) -> Result<(Vec<Stmt>, Vec<Expr>), String> {
    let parts: Vec<Expr> = match &m.kind {
        super::MeasureKind::Explicit(_) => measure_components(m)?,
        super::MeasureKind::Gap { lo, hi } => vec![lo.clone(), hi.clone()],
    };
    let mut stmts = Vec::new();
    let mut old = Vec::new();
    for (k, e) in parts.iter().enumerate() {
        let var = Var {
            name: format!("{}.{}", prefix, k),
            ty: e.ty(),
        };
        stmts.push(if ghost {
            Stmt::Ghost {
                var: var.clone(),
                value: e.clone(),
            }
        } else {
            Stmt::Assign {
                var: var.clone(),
                value: e.clone(),
            }
        });
        old.push(Expr::Var(var));
    }
    Ok((stmts, old))
}

/// The measure `m` now is below its captured values `old` (#294):
/// lexicographically for an explicit measure; for a gap, `lo` has not
/// gone down, `hi` has not gone up, and one of them moved.
pub fn measure_less(m: &super::Measure, old: &[Expr]) -> Result<Expr, String> {
    match &m.kind {
        super::MeasureKind::Explicit(_) => Ok(lex_less(&measure_components(m)?, old)),
        super::MeasureKind::Gap { lo, hi } => {
            let [lo0, hi0] = old else {
                return Err("a gap has two parts".into());
            };
            let cmp =
                |op, a: &Expr, b: &Expr| Expr::Cmp(op, Box::new(a.clone()), Box::new(b.clone()));
            use super::CmpOp::{Ge, Gt, Le, Lt};
            let keeps = Expr::And(Box::new(cmp(Ge, lo, lo0)), Box::new(cmp(Le, hi, hi0)));
            let moves = if crate::fault::active("term-gap-no-progress") {
                Expr::Bool(true)
            } else {
                Expr::Or(Box::new(cmp(Gt, lo, lo0)), Box::new(cmp(Lt, hi, hi0)))
            };
            Ok(Expr::And(Box::new(keeps), Box::new(moves)))
        }
    }
}

/// The loop with span `span` in `stmts`, nested ones included.
pub fn find_loop<'s>(stmts: &'s [Stmt], span: &Span) -> Option<&'s super::Loop> {
    for s in stmts {
        match s {
            Stmt::Loop(l) if &l.span == span => return Some(l),
            Stmt::Loop(l) => {
                if let Some(x) = find_loop(&l.body, span).or_else(|| find_loop(&l.step, span)) {
                    return Some(x);
                }
            }
            Stmt::If { then_, else_, .. } => {
                if let Some(x) = find_loop(then_, span).or_else(|| find_loop(else_, span)) {
                    return Some(x);
                }
            }
            _ => {}
        }
    }
    None
}

/// Is the measure of the loop with span `span` defined where each
/// iteration's body starts and non-negative there at every back edge
/// (`step == false`), or smaller at every back edge than where the body
/// started (`step == true`)? (#294)
pub fn loop_measure_query(f: &Function, span: &Span, step: bool) -> Result<Query, String> {
    let body = f.body.as_ref().map_err(Clone::clone)?;
    if count(body, &|s| matches!(s, Stmt::Loop(l) if &l.span == span)) != 1 {
        return Err("the loop is not modelled".into());
    }
    with_exact(|exact| {
        let goal = if step {
            Goal::DecStep(span)
        } else {
            Goal::DecBound(span)
        };
        let mut g = Gen::new(goal, None);
        let mut decls = param_decls(f);
        install(&mut g, &mut decls, Some(f), &[], exact);
        let vc = g.block(body, "true".to_string())?;
        decls.extend(std::mem::take(&mut g.fresh));
        let instantiated = finish(&g, &mut decls);
        let result_free = unconstrained(f, &g, &vc);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: true,
                interval: false,
                result_free,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
    })
}

/// At the call `site` in `caller` (to a function of its call-graph
/// cycle), is the callee's `measure` over its `params` (bound to the
/// arguments) lexicographically below the caller's measure on entry, and
/// that non-negative, on every path that reaches the call (#294)?
pub fn call_measure_query(
    caller: &Function,
    site: &Span,
    params: &[(usize, Var)],
    measure: &[Expr],
) -> Result<Query, String> {
    let body = caller.body.as_ref().map_err(Clone::clone)?;
    if count_sites(body, site) != 1 {
        return Err("the call site is not unique in the modelled body".into());
    }
    let mine = measure_components(
        caller
            .decreases
            .as_ref()
            .ok_or("the caller has no measure")?,
    )?;
    if mine.len() != measure.len() || mine.iter().zip(measure).any(|(a, b)| a.ty() != b.ty()) {
        return Err(
            "the caller's and the callee's measures differ in length or component types".into(),
        );
    }
    // The caller's measure on entry, captured (as ghost code: it must be
    // defined) before anything runs.
    let (capture, old): (Vec<Stmt>, Vec<Var>) = mine
        .iter()
        .enumerate()
        .map(|(k, e)| {
            let var = Var {
                name: format!("d.entry.{}", k),
                ty: e.ty(),
            };
            (
                Stmt::Ghost {
                    var: var.clone(),
                    value: e.clone(),
                },
                var,
            )
        })
        .unzip();
    with_exact(|exact| {
        let mut g = Gen::new(
            Goal::DecCall {
                site,
                params,
                measure,
                old: &old,
            },
            None,
        );
        let mut decls = param_decls(caller);
        install(&mut g, &mut decls, Some(caller), &[], exact);
        let vc = g.block(body, "true".to_string())?;
        let vc = g.block(&capture, vc)?;
        // The ghost capture precedes the body's entry assumptions. Its
        // arithmetic must be defined on legal inputs (e.g. high - low
        // under low <= high), before any parameter is reassigned.
        let vc = g.under_requires(caller, vc)?;
        decls.extend(std::mem::take(&mut g.fresh));
        let instantiated = finish(&g, &mut decls);
        let result_free = unconstrained(caller, &g, &vc);
        Ok((
            Query {
                decls,
                vc,
                body_modelled: true,
                interval: false,
                result_free,
                exact: None,
                split: Vec::new(),
            },
            instantiated,
        ))
    })
}
