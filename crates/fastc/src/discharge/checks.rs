//! Safety-check obligations (#63, #88, #163).
//!
//! Lowering to C guards signed `+ - *` and signed negation with an
//! overflow trap, `/` and `%` with a zero-divisor trap, indexing with a
//! bounds trap, and shifts with a count (and signed `<<` overflow) trap.
//! VIR places a [`Stmt::Check`] wherever the C performs one of
//! these checks on an operation it models; each becomes an obligation here:
//! "this check never fires on any path that reaches it". A proven one lets
//! lowering emit plain arithmetic or indexing, at the levels that remove
//! proven checks (V2, V3).
//!
//! These are not contract obligations. They are reported under `checks` in
//! `discharge.json` and are never "disproved": below V3 a check that may
//! fire simply stays in the C. At V3 (since 1.6, RFC 0014) an unproven one
//! fails the build, unless `[verification] allow_runtime_checks` accepts
//! it (see `crate::verify`). They are only generated when static
//! discharge is on and the function's level removes proven checks.

use std::collections::HashMap;
use std::sync::Arc;

use super::{
    ContractObligation, DischargeConfig, Lowered, ObligationKind, Status, Tier, smt::SmtBackend,
};
use crate::ast::{Expr, Span};
use crate::vir::{CheckGoal, Site, SiteKind, Stmt};

/// The safety-check obligations of one function, in body order.
pub(super) fn run_fn(
    lw: &Lowered<'_>,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
) -> Vec<ContractObligation> {
    let Ok(body) = &lw.vir.body else {
        return Vec::new();
    };
    let mut sites = Vec::new();
    collect(body, &mut sites);
    if sites.is_empty() {
        return Vec::new();
    }
    // The source of each operation, for the report.
    let mut nodes: HashMap<Span, Expr> = HashMap::new();
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(lw.decl, &mut exprs);
    for e in exprs {
        crate::vir::lower::visit(e, &mut |x| {
            if let Expr::Binary { span, .. }
            | Expr::Unary { span, .. }
            | Expr::At { span, .. }
            | Expr::Cast { span, .. }
            | Expr::SubSlice { span, .. } = x
            {
                nodes.entry(span.clone()).or_insert_with(|| x.clone());
            }
        });
    }

    let name = &lw.vir.name;
    let params = super::build_params(lw.decl);
    let mut out = Vec::new();
    for (index, (site, goal)) in sites.into_iter().enumerate() {
        let (kind, detail) = match (site.kind, goal) {
            (SiteKind::Overflow, CheckGoal::Op(op)) => (ObligationKind::Overflow, op_detail(op)),
            (SiteKind::DivZero, CheckGoal::Op(op)) => (ObligationKind::DivByZero, op_detail(op)),
            (SiteKind::Bounds, CheckGoal::InRange { of, .. })
            | (SiteKind::Bounds, CheckGoal::SubRange { of, .. }) => {
                (ObligationKind::Bounds, Some(of.clone()))
            }
            (SiteKind::Bounds, CheckGoal::Unproven(_)) => (ObligationKind::Bounds, None),
            (SiteKind::Shift, CheckGoal::Op(op)) => (ObligationKind::Shift, op_detail(op)),
            // A goal that doesn't match its site's kind: still reported
            // (the check stays in), never silently left out (#169).
            (SiteKind::Overflow, _) => (ObligationKind::Overflow, None),
            (SiteKind::DivZero, _) => (ObligationKind::DivByZero, None),
            (SiteKind::Bounds, _) => (ObligationKind::Bounds, None),
            (SiteKind::Shift, _) => (ObligationKind::Shift, None),
            // `@assert`s and refinement flows are contract-like points,
            // reported by `spec.rs`.
            (SiteKind::Assert | SiteKind::Flow, _) => continue,
            // Not a check, a marker for the reference evaluator.
            (SiteKind::Opaque, _) => continue,
        };
        // The source of the operation, or a placeholder naming the check
        // when lowering moved it (the obligation is reported either way).
        let expr = nodes
            .get(&site.span)
            .cloned()
            .unwrap_or_else(|| Expr::Ident {
                name: format!("<{} check>", kind.as_str()),
                span: site.span.clone(),
            });
        let mut ob = ContractObligation {
            id: super::obligation_id(&format!("{}#check", name), kind, &expr),
            function: name.clone(),
            kind,
            index,
            expr,
            params: params.clone(),
            result_type: None,
            assumptions: Vec::new(),
            vc: crate::vir::vc::check_query(&lw.vir, site).map(Arc::new),
            unsigned_param_names: Vec::new(),
            status: Status::Runtime {
                reason: "static discharge is disabled; enable proof checking".to_string(),
            },
            runtime_model: Default::default(),
            suggestion: None,
            level: crate::verify::VerifyLevel::default(),
            span: site.span.clone(),
            detail,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Vec::new(),
            effort: None,
        };
        // A check VIR can't state is listed, and stays (#168).
        if let CheckGoal::Unproven(why) = goal {
            ob.status = Status::Runtime {
                reason: format!("{}; the check stays in", why),
            };
        } else {
            run_check(&mut ob, cfg, smt);
        }
        out.push(ob);
    }
    out
}

/// `type i32`: the type an arithmetic check was verified at.
fn op_detail(op: &crate::vir::Expr) -> Option<String> {
    match op {
        crate::vir::Expr::Arith(_, _, _, t)
        | crate::vir::Expr::Neg(_, t)
        | crate::vir::Expr::Bit(_, _, _, t) => Some(format!("type {}", t.name())),
        // A float division's zero check, and a float conversion's range
        // check (RFC 0020): `type f64`, `type i32 from f64`.
        crate::vir::Expr::FArith(_, _, _, t) => Some(format!("type {}", t.name())),
        crate::vir::Expr::FCast(_, crate::vir::Ty::Float(f), crate::vir::Ty::Int(i)) => {
            Some(format!("type {} from {}", i.name(), f.name()))
        }
        _ => None,
    }
}

/// Every check in `stmts`, nested ones included, in order.
fn collect<'a>(stmts: &'a [Stmt], out: &mut Vec<(&'a Site, &'a CheckGoal)>) {
    for s in stmts {
        match s {
            Stmt::Check { site, goal } => out.push((site, goal)),
            Stmt::If { then_, else_, .. } => {
                collect(then_, out);
                collect(else_, out);
            }
            Stmt::Loop(l) => {
                collect(&l.cond_checks, out);
                collect(&l.body, out);
                collect(&l.step, out);
            }
            _ => {}
        }
    }
}

/// The interval tier, then Z3. A model never makes a check "disproved":
/// it stays a runtime check.
fn run_check(ob: &mut ContractObligation, cfg: &DischargeConfig, smt: Option<&SmtBackend>) {
    use super::smt::SmtResult;
    if !cfg.enable {
        return;
    }
    if ob.vc.as_ref().is_ok_and(|q| q.interval) {
        ob.status = Status::Proven {
            tier: Tier::Interval,
        };
        return;
    }
    let Some(backend) = smt else {
        ob.status = Status::Runtime {
            reason: "no SMT solver available; install Z3 and put it on PATH".into(),
        };
        return;
    };
    let (result, answers, effort) =
        backend.try_discharge_full(ob, cfg.smt_budget_ms, cfg.cache_root.as_deref());
    ob.solvers = answers;
    ob.effort = super::Effort::above(backend, effort);
    ob.status = match result {
        SmtResult::Proven => Status::Proven { tier: Tier::Smt },
        SmtResult::Disagreement(why) => super::disagreement(ob, &why),
        SmtResult::Failed { model, .. } if !model.is_empty() => {
            ob.runtime_model = model;
            Status::Runtime {
                reason: format!(
                    "it may fire on some path that reaches it (for example {}), so it stays in",
                    ob.runtime_model
                        .iter()
                        .map(|(k, v)| format!("{}={}", k, v))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            }
        }
        SmtResult::Failed { .. } => Status::Runtime {
            reason: "the check may fire on some path that reaches it, so it stays in".into(),
        },
        SmtResult::Timeout => Status::Unknown {
            reason: format!(
                "Z3 spent its resource limit (rlimit {}, adaptive effort included); the \
                 check stays in",
                effort
            ),
            timed_out: false,
        },
        SmtResult::TimedOut => Status::Unknown {
            reason: super::hint_for_timed_out(ob, cfg.smt_budget_ms),
            timed_out: true,
        },
        SmtResult::Inconclusive(reason, model) => {
            ob.runtime_model = model;
            Status::Runtime { reason }
        }
        SmtResult::Unsupported(reason) => Status::Runtime { reason },
    };
}
