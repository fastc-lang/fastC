//! Obligations from `@assert`, loop `@invariant`s (#23) and flows into
//! refined types (#22).
//!
//! Every such point in a function becomes an obligation, whether or not
//! VIR models the function: an unmodelled one is reported as a runtime
//! check (and fails V3), so no assert, invariant or refinement flow is
//! ever silently left out of `fastc prove`.
//!
//! - **`@assert(e)`**: `e` holds whenever the statement is reached.
//! - **a predicate's expression** (RFC 0023): it never traps, so its C
//!   can drop its checks once this is proven.
//! - **`@invariant(e)`**: two obligations, *entry* (holds when the loop
//!   is entered) and *preserved* (one iteration from a state satisfying
//!   every invariant and the condition re-establishes it). The loop head
//!   has one runtime check per invariant, removed only when both are
//!   proven.
//! - **refinement**: the value at a flow point satisfies the alias's
//!   predicate. The flows recorded by `crate::refine` (lets, assignments,
//!   returns, fields) plus one per argument of a direct call to a function
//!   with refined parameters. An argument flow in a function VIR does not
//!   model falls back, like call-site obligations do, to the caller's
//!   entry state when the caller never changes its parameters.

use std::collections::HashMap;
use std::sync::Arc;

use super::{
    ContractObligation, DischargeConfig, Lowered, ObligationKind, ObligationParam, Status, Tier,
    build_params, run_pipeline, smt::SmtBackend, syntactic,
};
use crate::ast::{Block, ElseBranch, Expr, ForInit, ForStep, Span, Stmt};
use crate::refine::{FlowKind, Refinements};
use crate::vir::{
    Ctx, Site, SiteKind,
    vc::{InvariantMode, invariant_vc},
};

/// One point to prove, found in the AST.
enum Point {
    Assert {
        cond: Expr,
        span: Span,
    },
    Invariant {
        inv: Expr,
    },
    Flow {
        value: Expr,
        alias: String,
        kind: FlowKind,
        /// Inside an `unsafe` block, where arithmetic is unchecked.
        in_unsafe: bool,
    },
}

/// The assert, invariant and refinement obligations of one function.
pub(super) fn run_fn(
    lw: &Lowered<'_>,
    refinements: Option<&Refinements>,
    ctx: &Ctx<'_>,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
) -> Vec<ContractObligation> {
    let f = lw.decl;
    let name = lw.vir.name.clone();
    let mut w = Walk {
        fn_name: &name,
        refinements,
        points: Vec::new(),
        in_unsafe: false,
    };
    w.block(&f.body);
    // A predicate's expression (RFC 0023) never traps: an `assert`
    // obligation at it, whose VIR goal is `e == e`
    // (`vir::lower::lower_function_with`).
    if let Some(e) = f.pred_body() {
        w.points.push(Point::Assert {
            cond: e.clone(),
            span: e.span(),
        });
    }
    let points = w.points;
    if points.is_empty() {
        return Vec::new();
    }

    let params = build_params(f);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut counters: HashMap<ObligationKind, usize> = HashMap::new();
    let mut out = Vec::new();
    for p in points {
        match p {
            Point::Assert { cond, span } => {
                let vc = crate::vir::vc::point_query(
                    &lw.vir,
                    &Site {
                        kind: SiteKind::Assert,
                        span: span.clone(),
                    },
                    &[],
                );
                let site = Site {
                    kind: SiteKind::Assert,
                    span: span.clone(),
                };
                let mut ob = obligation(
                    &name,
                    ObligationKind::Assert,
                    &name,
                    cond.clone(),
                    span,
                    &params,
                    vc,
                    &mut seen,
                    &mut counters,
                );
                run_pipeline(&mut ob, cfg, smt);
                if matches!(ob.status, Status::Disproved { .. })
                    && let Some(backend) = smt
                    && let Ok(candidate) = crate::vir::lower::entry_expr(lw.decl, lw.types, &cond)
                    && confirmed(lw, &site, candidate, cfg, backend)
                {
                    ob.suggestion = Some(cond);
                }
                out.push(ob);
            }
            Point::Invariant { inv } => {
                for kind in [
                    ObligationKind::InvariantEntry,
                    ObligationKind::InvariantPreserved,
                ] {
                    let vc = crate::vir::vc::invariant_query(
                        &lw.vir,
                        &inv.span(),
                        kind == ObligationKind::InvariantPreserved,
                    );
                    let mut ob = obligation(
                        &name,
                        kind,
                        &name,
                        inv.clone(),
                        inv.span(),
                        &params,
                        vc,
                        &mut seen,
                        &mut counters,
                    );
                    run_pipeline(&mut ob, cfg, smt);
                    if kind == ObligationKind::InvariantPreserved
                        && matches!(ob.status, Status::Runtime { .. })
                        && let Ok(q) =
                            invariant_vc(&lw.vir, &inv.span(), true, InvariantMode::Independent)
                        && ob.vc.as_ref().is_ok_and(|old| old.vc != q.vc)
                    {
                        let mut single = ob.clone();
                        single.vc = Ok(Arc::new(q));
                        single.runtime_model.clear();
                        run_pipeline(&mut single, cfg, smt);
                        if matches!(single.status, Status::Proven { .. })
                            || single.status.is_disagreement()
                        {
                            ob = single;
                        }
                    }
                    if let Some(backend) = smt {
                        explain_cast(lw, &mut ob, cfg, backend);
                    }
                    out.push(ob);
                }
            }
            Point::Flow {
                value,
                alias,
                kind,
                in_unsafe,
            } => {
                let Some(r) = refinements else { continue };
                let display = r
                    .defs
                    .get(&alias)
                    .map(|d| d.display.clone())
                    .unwrap_or_else(|| alias.clone());
                let goal = r.goal_for(&alias, &value).unwrap_or_else(|| value.clone());
                let span = value.span();
                let vc = if span.start >= span.end {
                    Err("the value has no source position".to_string())
                } else {
                    flow_vc(lw, ctx, &alias, &value, kind, in_unsafe)
                };
                let key = format!("{}#{}:{}", name, display, kind.as_str());
                let mut ob = obligation(
                    &key,
                    ObligationKind::Refinement,
                    &name,
                    goal,
                    span,
                    &params,
                    vc,
                    &mut seen,
                    &mut counters,
                );
                // Tier 1 on the predicate itself (true for every value of
                // the base type), or on the instance when the value is a
                // literal: never on a substituted variable, whose name could
                // mean something else at this point.
                let literal = crate::typecheck::literal_value(&value).is_some()
                    || matches!(value, Expr::BoolLit { .. });
                let syntactic_ok = cfg.syntactic
                    && r.predicate(&alias).is_some_and(|pred| {
                        let mut probe = ob.clone();
                        if literal {
                            probe.unsigned_param_names = Vec::new();
                        } else {
                            probe.expr = pred;
                            probe.unsigned_param_names = r
                                .defs
                                .get(&alias)
                                .filter(|d| super::is_unsigned_type(&d.base))
                                .map(|_| vec!["self".to_string()])
                                .unwrap_or_default();
                        }
                        syntactic::try_discharge(&probe)
                    });
                if syntactic_ok {
                    ob.status = Status::Proven {
                        tier: Tier::Syntactic,
                    };
                } else {
                    let no_syntactic = DischargeConfig {
                        syntactic: false,
                        ..cfg.clone()
                    };
                    run_pipeline(&mut ob, &no_syntactic, smt);
                }
                // Suggest the predicate, over the caller's parameters, as a
                // `@requires`, when Z3 confirms it and the value only reads
                // parameters.
                if matches!(ob.status, Status::Disproved { .. })
                    && let Some(backend) = smt
                    && let Some(Ok(pred)) = ctx.preds.get(&alias)
                    && let Ok(v) = crate::vir::lower::entry_expr(lw.decl, lw.types, &value)
                    && confirmed(
                        lw,
                        &Site {
                            kind: SiteKind::Flow,
                            span: value.span(),
                        },
                        crate::vir::subst_var(pred, crate::vir::SELF_SYMBOL, &v),
                        cfg,
                        backend,
                    )
                {
                    ob.suggestion = Some(ob.expr.clone());
                }
                out.push(ob);
            }
        }
    }
    if let Some(backend) = smt {
        explain_assert_casts(lw, &mut out, cfg, backend);
    }
    out
}

fn narrowing_casts(lw: &Lowered<'_>, expr: &Expr) -> Vec<(String, String)> {
    use crate::vir::Ty;
    let mut casts = Vec::new();
    crate::vir::lower::visit(expr, &mut |e| {
        if let Expr::Cast { ty, expr, .. } = e
            && let Some(Ty::Int(to)) = Ty::of(ty)
            && let Some(Ty::Int(from)) = lw.types.and_then(|types| types.get(expr)).and_then(Ty::of)
            && to.signed
            && (from.min() < to.min() || from.max() > to.max())
        {
            casts.push((
                crate::fmt::expr_to_source(e),
                crate::fmt::expr_to_source(expr),
            ));
        }
    });
    casts
}

/// A point VC can fail on a path that never reaches the point (#420).
/// Replay with assertion casts guarded. If that still fails, show that
/// witness. Otherwise re-enable one clause at a time to isolate a cast
/// witness. Neither replay can prove an obligation or remove a check.
fn explain_assert_casts(
    lw: &Lowered<'_>,
    obs: &mut [ContractObligation],
    cfg: &DischargeConfig,
    backend: &SmtBackend,
) {
    use super::smt::SmtResult;
    let failed = |ob: &ContractObligation| {
        ob.kind == ObligationKind::Assert && matches!(ob.status, Status::Disproved { .. })
    };
    if !obs.iter().any(failed) {
        return;
    }
    let candidates: Vec<_> = obs
        .iter()
        .enumerate()
        .filter(|(_, ob)| ob.kind == ObligationKind::Assert)
        .filter_map(|(i, ob)| {
            let casts = narrowing_casts(lw, &ob.expr);
            (!casts.is_empty()).then_some((i, ob.span.clone(), casts))
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    let mut findings = Vec::new();
    for (i, ob) in obs.iter_mut().enumerate().filter(|(_, ob)| failed(ob)) {
        let site = Site {
            kind: SiteKind::Assert,
            span: ob.span.clone(),
        };
        let probe = |keep| {
            let q = crate::vir::vc::assert_cast_probe(&lw.vir, &site, keep).ok()?;
            Some(backend.try_query(&q, cfg.smt_budget_ms, cfg.cache_root.as_deref()))
        };
        match probe(None) {
            Some(SmtResult::Failed { model, .. }) => {
                if let Status::Disproved { model: witness, .. } = &mut ob.status {
                    *witness = model;
                }
                continue;
            }
            Some(SmtResult::Proven) => {}
            _ => continue,
        }
        if let [(j, _, casts)] = candidates.as_slice()
            && let Status::Disproved { model, .. } = &ob.status
        {
            findings.push((i, *j, casts, model.clone()));
            continue;
        }
        for (j, span, casts) in candidates
            .iter()
            .filter(|c| c.0 == i)
            .chain(candidates.iter().filter(|c| c.0 != i))
        {
            if let Some(SmtResult::Failed { model, .. }) = probe(Some(span)) {
                findings.push((i, *j, casts, model));
                break;
            }
        }
    }
    for (i, j, casts, model) in findings {
        let owner = &obs[j];
        let cast = casts
            .iter()
            .map(|(c, _)| c.as_str())
            .collect::<Vec<_>>()
            .join(" or ");
        let reason = format!(
            "{}{}: the {cast} in @assert({}) may not fit",
            super::CAST_RANGE,
            owner.id,
            crate::fmt::expr_to_source(&owner.expr)
        );
        let shared = i != j && failed(owner);
        let ob = &mut obs[i];
        ob.suggestion = None;
        ob.status = if shared {
            ob.runtime_model = model;
            Status::Runtime { reason }
        } else {
            Status::Disproved { reason, model }
        };
    }
}

fn explain_cast(
    lw: &Lowered<'_>,
    ob: &mut ContractObligation,
    cfg: &DischargeConfig,
    backend: &SmtBackend,
) {
    let preserved = ob.kind == ObligationKind::InvariantPreserved;
    let reason = match &mut ob.status {
        Status::Runtime { reason }
        | Status::Unknown { reason, .. }
        | Status::Disproved { reason, .. } => reason,
        Status::Proven { .. } => return,
    };
    let casts = narrowing_casts(lw, &ob.expr);
    if casts.is_empty()
        || invariant_vc(&lw.vir, &ob.span, preserved, InvariantMode::Definedness).is_ok_and(|q| {
            matches!(
                backend.try_query(&q, cfg.smt_budget_ms, cfg.cache_root.as_deref()),
                super::smt::SmtResult::Proven
            )
        })
    {
        return;
    }
    for (cast, operand) in casts {
        reason.push_str(&format!(
            "; the {cast} in this invariant may not fit; bound {operand} or use matching types"
        ));
    }
}

/// Does assuming `candidate` on entry (over the parameters, which the
/// body must never change) prove the point at `site`, and is it
/// satisfiable together with the existing `@requires`?
fn confirmed(
    lw: &Lowered<'_>,
    site: &Site,
    candidate: crate::vir::Expr,
    cfg: &DischargeConfig,
    backend: &SmtBackend,
) -> bool {
    use super::smt::SmtResult;
    if !crate::vir::lower::params_stable(lw.decl, lw.types) {
        return false;
    }
    let extra = [candidate];
    let proves = crate::vir::vc::point_query(&lw.vir, site, &extra).is_ok_and(|q| {
        matches!(
            backend.try_query(&q, cfg.smt_budget_ms, cfg.cache_root.as_deref()),
            SmtResult::Proven
        )
    });
    proves
        && crate::vir::vc::satisfiable_query(&lw.vir, &extra).is_ok_and(|q| {
            matches!(
                backend.try_query(&q, cfg.smt_budget_ms, cfg.cache_root.as_deref()),
                SmtResult::Failed { .. }
            )
        })
}

/// The VC of a flow: the point in the modelled body, or, for an argument
/// in a caller VIR doesn't model, the caller's entry state.
fn flow_vc(
    lw: &Lowered<'_>,
    ctx: &Ctx<'_>,
    alias: &str,
    value: &Expr,
    kind: FlowKind,
    in_unsafe: bool,
) -> Result<crate::vir::vc::Query, String> {
    if in_unsafe {
        return Err("the value is in an `unsafe` block, where arithmetic is unchecked".into());
    }
    let site = Site {
        kind: SiteKind::Flow,
        span: value.span(),
    };
    match &lw.vir.body {
        Ok(_) => crate::vir::vc::point_query(&lw.vir, &site, &[]),
        Err(why) if kind == FlowKind::Arg => {
            // Only a value that reads no parameter is known at the call
            // when the parameters may change (#248).
            let mut reads_param = false;
            crate::vir::lower::visit(value, &mut |x| {
                if let crate::ast::Expr::Ident { name, .. } = x {
                    reads_param |= lw.decl.params.iter().any(|p| &p.name == name);
                }
            });
            if reads_param && !crate::vir::lower::params_stable(lw.decl, lw.types) {
                return Err(format!(
                    "the caller's body is not modelled ({}), and {}",
                    why,
                    crate::vir::lower::params_unstable_reason(lw.decl, lw.types)
                ));
            }
            let pred = ctx
                .preds
                .get(alias)
                .cloned()
                .unwrap_or_else(|| Err("unknown refinement".into()))?;
            let e = crate::vir::lower::entry_expr(lw.decl, lw.types, value)?;
            let this = crate::vir::Var {
                name: crate::vir::SELF_SYMBOL.to_string(),
                ty: e.ty(),
            };
            crate::vir::vc::call_query_at_entry(&lw.vir, &[(this, e)], &pred)
        }
        Err(why) => Err(why.clone()),
    }
}

/// A fresh obligation with a stable, unique ID: the `n`th obligation with
/// the same key and goal text in the function gets `#n` in its key.
#[allow(clippy::too_many_arguments)]
fn obligation(
    key: &str,
    kind: ObligationKind,
    function: &str,
    expr: Expr,
    span: Span,
    params: &[ObligationParam],
    vc: Result<crate::vir::vc::Query, String>,
    seen: &mut HashMap<String, usize>,
    counters: &mut HashMap<ObligationKind, usize>,
) -> ContractObligation {
    let text = format!(
        "{}\u{0}{}\u{0}{}",
        key,
        kind.as_str(),
        crate::fmt::expr_to_source(&expr)
    );
    let n = seen.entry(text).or_insert(0);
    let id_key = if *n == 0 {
        key.to_string()
    } else {
        format!("{}#{}", key, n)
    };
    *n += 1;
    let index = counters.entry(kind).or_insert(0);
    let i = *index;
    *index += 1;
    ContractObligation {
        id: super::obligation_id(&id_key, kind, &expr),
        function: function.to_string(),
        kind,
        index: i,
        expr,
        params: params.to_vec(),
        result_type: None,
        assumptions: Vec::new(),
        vc: vc.map(Arc::new),
        unsigned_param_names: Vec::new(),
        status: Status::Runtime {
            reason: "no tier matched".to_string(),
        },
        runtime_model: Default::default(),
        suggestion: None,
        level: crate::verify::VerifyLevel::default(),
        span,
        detail: None,
        assumes: Vec::new(),
        prelude_callee: false,
        solvers: Vec::new(),
        effort: None,
    }
}

/// Collects the points of one body, in source order.
struct Walk<'a> {
    fn_name: &'a str,
    refinements: Option<&'a Refinements>,
    points: Vec<Point>,
    in_unsafe: bool,
}

impl Walk<'_> {
    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
    }

    /// A recorded flow at `value` (a `let`, assignment, return or field).
    fn flow(&mut self, value: &Expr) {
        if let Some(f) = self
            .refinements
            .and_then(|r| r.flow(self.fn_name, &value.span()))
        {
            self.points.push(Point::Flow {
                value: value.clone(),
                alias: f.refinement.clone(),
                kind: f.kind,
                in_unsafe: self.in_unsafe,
            });
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { init, .. } => {
                self.expr(init);
                self.flow(init);
            }
            Stmt::GhostLet { .. } => {}
            Stmt::Assign { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
                self.flow(rhs);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b),
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s),
                    None => {}
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.block(&arm.body);
                }
            }
            Stmt::IfLet {
                expr,
                then_block,
                else_block,
                ..
            } => {
                self.expr(expr);
                self.block(then_block);
                if let Some(b) = else_block {
                    self.block(b);
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                ..
            } => {
                for inv in invariants {
                    self.points.push(Point::Invariant { inv: inv.clone() });
                }
                self.expr(cond);
                self.block(body);
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                ..
            } => {
                match init {
                    Some(ForInit::Let { init, .. }) => {
                        self.expr(init);
                        self.flow(init);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                        self.flow(rhs);
                    }
                    Some(ForInit::Call(e)) => self.expr(e),
                    None => {}
                }
                for inv in invariants {
                    self.points.push(Point::Invariant { inv: inv.clone() });
                }
                if let Some(c) = cond {
                    self.expr(c);
                }
                self.block(body);
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                        self.flow(rhs);
                    }
                    Some(ForStep::Call(e)) => self.expr(e),
                    None => {}
                }
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.expr(expr);
                for c in cases {
                    for s in &c.stmts {
                        self.stmt(s);
                    }
                }
                for s in default.iter().flatten() {
                    self.stmt(s);
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                    self.flow(v);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr),
            Stmt::Assert { cond, span } => self.points.push(Point::Assert {
                cond: cond.clone(),
                span: span.clone(),
            }),
            Stmt::Unsafe { body, .. } => {
                let was = std::mem::replace(&mut self.in_unsafe, true);
                self.block(body);
                self.in_unsafe = was;
            }
            Stmt::Defer { body, .. } | Stmt::Block(body) => self.block(body),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    /// Calls (arguments for refined parameters) and struct-literal fields,
    /// anywhere in an expression.
    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Call { callee, args, .. } => {
                let sig = match callee.as_ref() {
                    Expr::Ident { name, .. } => self
                        .refinements
                        .and_then(|r| r.signature(&name.replace("::", "__"))),
                    _ => None,
                };
                for (i, a) in args.iter().enumerate() {
                    self.expr(a);
                    if let Some(Some(alias)) = sig.and_then(|s| s.params.get(i)) {
                        self.points.push(Point::Flow {
                            value: a.clone(),
                            alias: alias.clone(),
                            kind: FlowKind::Arg,
                            in_unsafe: self.in_unsafe,
                        });
                    }
                }
                self.expr(callee);
            }
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.expr(&f.value);
                    self.flow(&f.value);
                }
            }
            Expr::Binary { lhs, rhs, .. }
            | Expr::At {
                base: lhs,
                index: rhs,
                ..
            } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Unary { operand, .. }
            | Expr::Paren { inner: operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. }
            | Expr::Cast { expr: operand, .. }
            | Expr::Some { value: operand, .. }
            | Expr::Ok { value: operand, .. }
            | Expr::Err { value: operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::Field { base: operand, .. } => self.expr(operand),
            Expr::UnwrapOr { value, default, .. } => {
                self.expr(value);
                self.expr(default);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            _ => {}
        }
    }
}
