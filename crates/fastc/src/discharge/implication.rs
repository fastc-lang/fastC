//! Clause implication with the bit-precise encoder, for comparing two
//! versions of a contract (`fastc diff`, #25).
//!
//! `assumptions ⇒ goal` is checked by asserting every assumption and the
//! negated goal, under the same `QF_BV` semantics as discharge: signed
//! arithmetic in an assumption did not overflow (it would have trapped),
//! and the goal only holds if its own arithmetic doesn't overflow either.

use std::collections::BTreeMap;

use crate::ast::Expr;

use super::{bv, smt};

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

/// Does `assumptions ⇒ goal` hold for every value of the variables in
/// `vars` (name and type label, `result` included where relevant)?
pub fn check_implication(
    vars: &[(String, String)],
    assumptions: &[Expr],
    goal: &Expr,
    budget_ms: u64,
) -> Implication {
    let backend = smt::SmtBackend::detect();
    let Some(z3) = backend.z3_path() else {
        return Implication::Unknown("z3 not on PATH".to_string());
    };
    let mut env = bv::Env::new();
    for (name, label) in vars {
        if let Some(ty) = bv::ty_for_label(label) {
            env.insert(name.clone(), ty);
        }
    }

    let mut script = format!("(set-option :timeout {})\n(set-logic QF_BV)\n", budget_ms);
    for (name, ty) in &env {
        script.push_str(&format!(
            "(declare-const {} {})\n",
            smt::smt_name(name),
            bv::sort(*ty)
        ));
    }
    for a in assumptions {
        let mut enc = bv::Encoder::new(&env);
        // An assumption we can't encode would make the check too weak to
        // trust a counterexample, so the whole check is undecided.
        match enc.bool_expr(a) {
            Ok(e) => script.push_str(&format!("(assert {})\n", bv::and_all(&enc.no_overflow, &e))),
            Err(why) => {
                return Implication::Unknown(format!(
                    "`{}` is outside the SMT subset: {}",
                    crate::fmt::expr_to_source(a),
                    why
                ));
            }
        }
    }
    let mut enc = bv::Encoder::new(&env);
    let g = match enc.bool_expr(goal) {
        Ok(g) => g,
        Err(why) => {
            return Implication::Unknown(format!(
                "`{}` is outside the SMT subset: {}",
                crate::fmt::expr_to_source(goal),
                why
            ));
        }
    };
    script.push_str(&format!(
        "(assert (not {}))\n(check-sat)\n(get-model)\n",
        bv::and_all(&enc.no_overflow, &g)
    ));

    match smt::run_z3(z3, &script, &env, budget_ms) {
        smt::SmtResult::Proven => Implication::Holds,
        smt::SmtResult::Failed { model, .. } => Implication::Fails { model },
        smt::SmtResult::Timeout => Implication::Unknown("z3 timed out".to_string()),
        smt::SmtResult::Unsupported(why) | smt::SmtResult::Inconclusive(why) => {
            Implication::Unknown(why)
        }
    }
}
