//! Clause implication with the bit-precise encoder, for comparing two
//! versions of a contract (`fastc diff`, #25).
//!
//! `assumptions ⇒ goal` is checked over VIR, under the same `QF_BV`
//! semantics as discharge ([`crate::vir::vc::implication_query`]): signed
//! arithmetic in an assumption did not overflow (it would have trapped),
//! and the goal only holds if its own arithmetic doesn't trap and isn't
//! undefined either.

use std::collections::BTreeMap;

use super::smt;
use crate::vir::vc::{Decl, implication_query};
use crate::vir::{Expr, Var};

/// Outcome of an implication check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Implication {
    /// Every input satisfying the assumptions satisfies the goal.
    Holds,
    /// Z3 found inputs that satisfy the assumptions and violate the goal.
    /// Maps each variable (parameters, and `result`) to its value.
    Fails { model: BTreeMap<String, String> },
    /// Not decided: Z3 is missing, timed out, or a clause is outside the
    /// encodable subset. The reason says which.
    Unknown(String),
}

/// Does `assumptions ⇒ goal` hold for every value of `vars` (source
/// name and VIR variable, `result` included where relevant)?
pub fn check_implication(
    vars: &[(String, Var)],
    assumptions: &[Expr],
    goal: &Expr,
    budget_ms: u64,
) -> Implication {
    let backend = smt::SmtBackend::detect();
    if !backend.is_available() {
        return Implication::Unknown("z3 not on PATH".to_string());
    }
    let decls = vars
        .iter()
        .map(|(source, v)| Decl {
            symbol: v.name.clone(),
            source: Some(source.clone()),
            ty: v.ty,
        })
        .collect();
    let q = match implication_query(decls, assumptions, goal) {
        Ok(q) => q,
        Err(why) => return Implication::Unknown(format!("outside the SMT subset: {}", why)),
    };
    run_implication(&backend, &q, budget_ms, None)
}

/// Run an implication query ([`implication_query`]) on `backend`, with
/// its resource limit, the wall-clock safety net `budget_ms` and, when
/// `cache_root` is set, the on-disk query cache.
pub fn run_implication(
    backend: &smt::SmtBackend,
    q: &crate::vir::vc::Query,
    budget_ms: u64,
    cache_root: Option<&std::path::Path>,
) -> Implication {
    match backend.try_query(q, budget_ms, cache_root) {
        smt::SmtResult::Proven => Implication::Holds,
        smt::SmtResult::Failed { model, .. } => Implication::Fails { model },
        smt::SmtResult::Timeout => Implication::Unknown("z3 spent its resource limit".to_string()),
        smt::SmtResult::TimedOut => {
            Implication::Unknown("z3 hit the wall-clock safety net (machine load?)".to_string())
        }
        smt::SmtResult::Unsupported(why)
        | smt::SmtResult::Inconclusive(why, _)
        | smt::SmtResult::Disagreement(why) => Implication::Unknown(why),
    }
}
