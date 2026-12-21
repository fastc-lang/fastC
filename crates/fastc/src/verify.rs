//! Verification levels: how much of a program's contract surface must be
//! proven before it builds.
//!
//! | Level | Contracts at runtime | Static discharge | Build fails when |
//! |---|---|---|---|
//! | `V0` | none emitted | not attempted | never (types and capabilities only) |
//! | `V1` | every clause checked | reported only | never |
//! | `V2` | checked unless proven | syntactic, plus Z3 when available | never |
//! | `V3` | checked unless proven | syntactic and Z3 | an obligation is not proven |
//!
//! A project picks a level in `fastc.toml` (`[verification] default` and
//! `release`), the CLI can override it with `--level`, and a single
//! function can raise its own level with `@verify(V3)`. Levels only go
//! up: `@verify(V1)` inside a `V2` build has no effect.
//!
//! At `V3` the gate is [`unproven`]: every `@ensures` and every analysed
//! call site must be proven. A `@requires` clause is the function's
//! interface rather than a goal: it is never removed unless it is
//! universally true, so it keeps guarding entry against callers the
//! analysis can't see (FFI, statement forms the call-site walker skips),
//! while the call-site obligations prove that in-program callers satisfy
//! it.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use serde::Deserialize;

use crate::ast::{File, Item, Span};
use crate::diag::CompileError;
use crate::discharge::{ContractObligation, DischargeReport, ObligationKind, Status};

/// A verification level. Ordered: `V0 < V1 < V2 < V3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Deserialize)]
#[serde(try_from = "String")]
pub enum VerifyLevel {
    /// Types and capabilities only: contracts are neither proven nor
    /// checked at runtime.
    V0,
    /// Runtime contracts: every clause keeps its runtime check. Discharge
    /// still runs and reports, but never removes a check.
    V1,
    /// Static discharge with runtime fallback (the default).
    #[default]
    V2,
    /// Every obligation statically proven, or the build fails.
    V3,
}

impl VerifyLevel {
    /// All levels, lowest first.
    pub const ALL: [VerifyLevel; 4] = [
        VerifyLevel::V0,
        VerifyLevel::V1,
        VerifyLevel::V2,
        VerifyLevel::V3,
    ];

    /// `"V0"` .. `"V3"`.
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyLevel::V0 => "V0",
            VerifyLevel::V1 => "V1",
            VerifyLevel::V2 => "V2",
            VerifyLevel::V3 => "V3",
        }
    }

    /// Does this level emit runtime contract checks at all?
    pub fn checks_contracts(self) -> bool {
        self >= VerifyLevel::V1
    }

    /// May a proven obligation lose its runtime check?
    pub fn elides_proven(self) -> bool {
        self >= VerifyLevel::V2
    }
}

impl fmt::Display for VerifyLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error for a string that is not `V0`..`V3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseLevelError(pub String);

impl fmt::Display for ParseLevelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid verification level \"{}\": expected one of \"V0\", \"V1\", \"V2\", \"V3\"",
            self.0
        )
    }
}

impl std::error::Error for ParseLevelError {}

impl FromStr for VerifyLevel {
    type Err = ParseLevelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "V0" | "v0" => Ok(VerifyLevel::V0),
            "V1" | "v1" => Ok(VerifyLevel::V1),
            "V2" | "v2" => Ok(VerifyLevel::V2),
            "V3" | "v3" => Ok(VerifyLevel::V3),
            _ => Err(ParseLevelError(s.to_string())),
        }
    }
}

impl TryFrom<String> for VerifyLevel {
    type Error = ParseLevelError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// The level a compilation runs at, plus the `V3` knobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VerifyPolicy {
    /// Base level for every function; `@verify(..)` can raise it per function.
    pub level: VerifyLevel,
    /// At `V3`, accept obligations the solver gave up on (`unknown`); their
    /// runtime checks stay in.
    pub allow_unknown: bool,
}

impl VerifyPolicy {
    /// A policy at `level` with `allow_unknown = false`.
    pub fn at(level: VerifyLevel) -> Self {
        Self {
            level,
            allow_unknown: false,
        }
    }
}

/// The solver's per-query bounds (#141), as configured: `None` means "not
/// set here". Resolved in order `--prove-rlimit` / `--prove-timeout-ms`,
/// then `[verification] prove_rlimit` / `prove_timeout_ms`, then the
/// defaults ([`crate::discharge::DEFAULT_SMT_RLIMIT`],
/// [`crate::discharge::DEFAULT_SMT_TIMEOUT_MS`]).
///
/// The resource limit decides every verdict and is deterministic: the
/// same source, Z3 binary and limit give the same result on any machine
/// under any load. The timeout is only a wall-clock safety net; when it
/// fires the obligation is `unknown` with `timed_out: true`, reported as
/// a likely machine-load problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProveBudget {
    /// Z3 resource limit per query (`(set-option :rlimit N)`).
    pub rlimit: Option<u64>,
    /// Wall-clock safety net per query, in milliseconds.
    pub timeout_ms: Option<u64>,
    /// Which solver(s) decide (#90): `--solver`, `[verification] solver`.
    pub solver: Option<crate::discharge::Solver>,
}

impl ProveBudget {
    /// Each value of `self`, or `fallback`'s where `self` has none.
    pub fn or(self, fallback: ProveBudget) -> ProveBudget {
        ProveBudget {
            rlimit: self.rlimit.or(fallback.rlimit),
            timeout_ms: self.timeout_ms.or(fallback.timeout_ms),
            solver: self.solver.or(fallback.solver),
        }
    }

    /// The effective solver mode: [`crate::discharge::Solver::Z3`] (or
    /// the mode `FASTC_SOLVER` names) unless set.
    pub fn solver(self) -> crate::discharge::Solver {
        self.solver
            .unwrap_or_else(crate::discharge::Solver::fallback)
    }

    /// Why the configured solver mode cannot run, when a mode other than
    /// plain `z3` names a solver that is not installed (or a
    /// `FASTC_Z3` / `FASTC_CVC5` that is not a file). Plain `z3` stays
    /// optional, as it always was.
    pub fn solver_error(self) -> Option<String> {
        if self.solver() == crate::discharge::Solver::Z3 {
            return None;
        }
        crate::discharge::SmtBackend::detect_for(self.solver()).missing()
    }

    /// The effective resource limit.
    pub fn rlimit(self) -> u64 {
        self.rlimit
            .unwrap_or(crate::discharge::DEFAULT_SMT_RLIMIT)
            .max(1)
    }

    /// The effective wall-clock safety net, in milliseconds.
    pub fn timeout_ms(self) -> u64 {
        self.timeout_ms
            .unwrap_or(crate::discharge::DEFAULT_SMT_TIMEOUT_MS)
            .max(1)
    }

    /// Set `cfg`'s solver bounds to the effective values.
    pub fn apply(self, cfg: &mut crate::discharge::DischargeConfig) {
        cfg.smt_rlimit = self.rlimit();
        cfg.smt_budget_ms = self.timeout_ms();
        cfg.solver = self.solver();
    }
}

/// Mangled function name -> `@verify(..)` level, for every function in
/// `file` that declares one (inline `mod` bodies included, using the
/// `mod__fn` names the discharge pass reports).
pub fn declared_levels(file: &File) -> HashMap<String, VerifyLevel> {
    fn walk(items: &[Item], path: &mut Vec<String>, out: &mut HashMap<String, VerifyLevel>) {
        for item in items {
            match item {
                Item::Fn(f) => {
                    if let Some(level) = f.verify {
                        let name = if path.is_empty() {
                            f.name.clone()
                        } else {
                            format!("{}__{}", path.join("__"), f.name)
                        };
                        out.insert(name, level);
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = HashMap::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// The function an obligation belongs to, in the `mod__fn` form. A
/// call-site obligation (`caller::callN->callee`) belongs to its caller.
pub fn owner(ob: &ContractObligation) -> String {
    match ob.kind {
        ObligationKind::CallSite => {
            let left = ob.function.split("->").next().unwrap_or(&ob.function);
            let caller = left.rsplit_once("::").map(|(c, _)| c).unwrap_or(left);
            caller.replace("::", "__")
        }
        _ => ob.function.clone(),
    }
}

/// Set each obligation's effective level: the policy's base level, raised
/// by its owner's `@verify(..)`.
pub fn assign_levels(
    report: &mut DischargeReport,
    declared: &HashMap<String, VerifyLevel>,
    base: VerifyLevel,
) {
    for ob in report
        .obligations
        .iter_mut()
        .chain(report.checks.iter_mut())
    {
        let raised = declared.get(&owner(ob)).copied().unwrap_or(base);
        ob.level = base.max(raised);
    }
}

/// Keep the obligations of test functions (#190) at `V2` or below, unless
/// the test declares its own level with `@verify(..)`: running the test
/// exercises them, so an unproven check in a test fails that test rather
/// than the build.
pub fn cap_test_levels(
    report: &mut DischargeReport,
    file: &File,
    declared: &HashMap<String, VerifyLevel>,
) {
    fn walk(items: &[Item], path: &mut Vec<String>, out: &mut std::collections::HashSet<String>) {
        for item in items {
            match item {
                Item::Fn(f) if f.is_test => {
                    out.insert(if path.is_empty() {
                        f.name.clone()
                    } else {
                        format!("{}__{}", path.join("__"), f.name)
                    });
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut tests = std::collections::HashSet::new();
    walk(&file.items, &mut Vec::new(), &mut tests);
    for ob in report
        .obligations
        .iter_mut()
        .chain(report.checks.iter_mut())
    {
        let owner = owner(ob);
        if tests.contains(&owner) && !declared.contains_key(&owner) {
            ob.level = ob.level.min(VerifyLevel::V2);
        }
    }
}

/// Is this obligation acceptable at `V3`?
fn satisfies_v3(ob: &ContractObligation, allow_unknown: bool) -> bool {
    match &ob.status {
        Status::Proven { .. } => true,
        // A precondition is the function's interface, not a goal: its
        // runtime check stays at entry, and in-program callers are
        // checked by the call-site obligations.
        _ if ob.kind == ObligationKind::Requires => true,
        // A call into the prelude: the callee's entry check always stays
        // (the prelude is never discharged), so the call aborts rather
        // than proceeding on a violated precondition, as a safety check
        // does. A call shown to violate it still fails.
        Status::Runtime { .. } | Status::Unknown { .. } if ob.prelude_callee => true,
        Status::Unknown { .. } => allow_unknown || crate::fault::active("v3-unknown-passes"),
        Status::Runtime { .. } | Status::Disproved { .. } => false,
    }
}

/// Does any function of `file` carry a claim only proofs decide, at
/// every level: `@panics(never)` (#179) or an `@example` (#180)?
pub fn needs_proofs(file: &File) -> bool {
    fn walk(items: &[Item]) -> bool {
        items.iter().any(|item| match item {
            Item::Fn(f) => {
                matches!(f.panics, Some(crate::ast::PanicsAnnot::Never)) || !f.examples.is_empty()
            }
            Item::Mod(m) => m.body.as_deref().is_some_and(walk),
            _ => false,
        })
    }
    walk(&file.items)
}

/// Examples that fail the build (#180): every one the contract does not
/// entail (or that is malformed), at any level, and an undecided one at
/// `V3` unless `allow_unknown`.
pub fn failing_examples(
    report: &DischargeReport,
    allow_unknown: bool,
) -> Vec<&crate::examples::ExampleResult> {
    report
        .examples
        .iter()
        .filter(|e| {
            e.status.is_error()
                || (matches!(e.status, crate::examples::ExampleStatus::Unknown(_))
                    && e.level == VerifyLevel::V3
                    && !allow_unknown)
        })
        .collect()
}

/// `@panics(never)` functions whose claim is not proven (#179).
pub fn failing_panics(report: &DischargeReport) -> Vec<&crate::panics::FnPanics> {
    report.panics.iter().filter(|p| !p.proven).collect()
}

/// Enforce `@example` (#180): one diagnostic per failing example.
pub fn examples_gate(
    report: &DischargeReport,
    policy: &VerifyPolicy,
    source: &str,
) -> Result<(), CompileError> {
    let failing = failing_examples(report, policy.allow_unknown);
    if failing.is_empty() {
        return Ok(());
    }
    Err(CompileError::multiple(
        failing
            .into_iter()
            .map(|e| {
                CompileError::verification(
                    format!(
                        "example not entailed by the contract of `{}`: {}",
                        crate::prove::display_name(&e.function),
                        e.describe()
                    ),
                    clamp_span(&e.span, source),
                    source,
                    e.hint(),
                )
            })
            .collect(),
    ))
}

/// Obligations at `V3` that block the build, and at any level those the
/// solvers disagreed on (#90).
pub fn unproven(report: &DischargeReport, allow_unknown: bool) -> Vec<&ContractObligation> {
    report
        .obligations
        .iter()
        .filter(|o| {
            (o.level == VerifyLevel::V3 && !satisfies_v3(o, allow_unknown))
                || o.status.is_disagreement()
        })
        .collect()
}

/// Obligations that would fail a build at `level` (#142): at `V3`, every
/// obligation that is not acceptable at V3, whatever level it was
/// reported at; below `V3`, only those a `@verify(V3)` raised to V3.
/// At every level, the obligations and safety checks the solvers
/// disagreed on under `cross-check` (#90). Empty means the build would
/// pass verification.
pub fn blocking_at(
    report: &DischargeReport,
    level: VerifyLevel,
    allow_unknown: bool,
) -> Vec<&ContractObligation> {
    report
        .obligations
        .iter()
        .filter(|o| {
            ((level == VerifyLevel::V3 || o.level == VerifyLevel::V3)
                && !satisfies_v3(o, allow_unknown))
                || o.status.is_disagreement()
        })
        .chain(report.checks.iter().filter(|o| o.status.is_disagreement()))
        .collect()
}

/// The `verdict` object of the JSON reports (`fastc prove`, the MCP
/// `prove` and `review` tools): would a build at `level` pass, which
/// obligations block it, and (since 1.6, #183) the `assumptions` it rests
/// on and the `trusted` components ([`crate::assumptions`]). `source`
/// says where `level` came from.
pub fn verdict_json(
    report: &DischargeReport,
    level: VerifyLevel,
    source: &str,
    allow_unknown: bool,
) -> serde_json::Value {
    let blocking: Vec<serde_json::Value> = blocking_at(report, level, allow_unknown)
        .into_iter()
        .map(|o| {
            let mut v = serde_json::json!({
                "id": o.id,
                "function": o.function,
                "clause": o.kind.as_str(),
                "goal": crate::fmt::expr_to_source(&o.expr),
                "status": status_word(&o.status),
            });
            if let Status::Unknown {
                timed_out: true, ..
            } = o.status
            {
                v["timed_out"] = true.into();
            }
            if o.status.is_disagreement() {
                v["disagreement"] = true.into();
            }
            v
        })
        .collect();
    // `@panics(never)` and `@example` fail a build at any level.
    let panics: Vec<serde_json::Value> = failing_panics(report)
        .into_iter()
        .map(|p| p.to_json())
        .collect();
    let examples: Vec<serde_json::Value> = report
        .examples
        .iter()
        .filter(|e| {
            e.status.is_error()
                || (matches!(e.status, crate::examples::ExampleStatus::Unknown(_))
                    && (level == VerifyLevel::V3 || e.level == VerifyLevel::V3)
                    && !allow_unknown)
        })
        .map(|e| e.to_json())
        .collect();
    let mut v = serde_json::json!({
        "level": level.as_str(),
        "level_source": source,
        "passes": blocking.is_empty() && panics.is_empty() && examples.is_empty(),
        "allow_unknown": allow_unknown,
        "blocking": blocking,
        "rule": "At V3 every obligation other than a `requires` clause must be `proven` \
                 (a `requires` keeps its entry check); `runtime` and `disproved` block, \
                 and so does `unknown` unless allow_unknown is true. Below V3 only \
                 functions marked @verify(V3) are held to that.",
        // #183: what the verdict rests on.
        "assumptions": crate::assumptions::ledger_json(&crate::assumptions::ledger(
            report,
            level,
            allow_unknown,
        )),
        "trusted": crate::assumptions::trusted_json(report),
    });
    if !panics.is_empty() {
        v["panics_blocking"] = panics.into();
    }
    if !examples.is_empty() {
        v["examples_blocking"] = examples.into();
    }
    v
}

/// Does any obligation run at `V3`?
pub fn any_v3(report: &DischargeReport) -> bool {
    report
        .obligations
        .iter()
        .any(|o| o.level == VerifyLevel::V3)
}

/// One-word status for diagnostics.
pub fn status_word(status: &Status) -> &'static str {
    match status {
        Status::Proven { .. } => "proven",
        Status::Runtime { .. } => "runtime",
        Status::Unknown { .. } => "unknown",
        Status::Disproved { .. } => "disproved",
    }
}

fn kind_word(kind: ObligationKind) -> &'static str {
    kind.as_str()
}

/// One human-readable line per unproven obligation:
/// `PO-.. fn `f` ensures `goal`: disproved (counterexample a=1 result=-1)`.
pub fn describe(ob: &ContractObligation) -> String {
    let goal = crate::fmt::expr_to_source(&ob.expr);
    let detail = match &ob.status {
        Status::Disproved { model, .. } if model.is_empty() => {
            "disproved (it fails on every execution that reaches it)".to_string()
        }
        Status::Disproved { model, .. } => {
            let cx: Vec<String> = model.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            format!("disproved (counterexample {})", cx.join(" "))
        }
        Status::Unknown { reason, .. } if ob.status.is_disagreement() => {
            format!("unknown ({})", reason)
        }
        Status::Unknown {
            timed_out: false, ..
        } => "unknown (Z3 spent its resource limit)".to_string(),
        Status::Unknown {
            timed_out: true, ..
        } => "unknown (solver timed out (machine load?): the wall-clock safety net fired \
               before Z3 answered)"
            .to_string(),
        Status::Runtime { reason } => format!("runtime ({})", reason),
        Status::Proven { .. } => "proven".to_string(),
    };
    format!(
        "{} fn `{}` {} `{}`: {}",
        ob.id,
        ob.function,
        kind_word(ob.kind),
        goal,
        detail
    )
}

/// What to do about one unproven obligation.
pub fn suggestion(ob: &ContractObligation, z3_available: bool) -> String {
    if let Some(s) = &ob.suggestion {
        return format!(
            "add `@requires({})` to `{}`; Z3 confirmed it makes the goal hold",
            crate::fmt::expr_to_source(s),
            owner(ob)
        );
    }
    if !z3_available {
        return "install z3 (the SMT solver) and put it on PATH: V3 needs it for anything \
                the syntactic tier cannot prove"
            .to_string();
    }
    match (&ob.status, ob.kind) {
        (s, _) if s.is_disagreement() => "Z3 and cvc5 gave opposite answers on this query, \
             so one of them has a bug: nothing is proven from it. Please report it at \
             https://github.com/fastc-lang/fastC/issues with the saved query. Until then, \
             build with `--solver z3` or `--solver cvc5` to use one of them alone"
            .to_string(),
        (
            Status::Unknown {
                timed_out: true, ..
            },
            _,
        ) => "the machine is probably overloaded: proofs are decided by Z3's deterministic \
             resource limit, and this query hit only the wall-clock safety net. Re-run when \
             the machine is less busy, or raise --prove-timeout-ms (or `prove_timeout_ms` \
             under [verification] in fastc.toml)"
            .to_string(),
        (Status::Unknown { .. }, _) => "Z3 spent its resource limit: raise --prove-rlimit (or \
             `prove_rlimit` under [verification] in fastc.toml), split the clause into \
             smaller ones, or set `allow_unknown = true` under [verification] to accept it \
             with its runtime check"
            .to_string(),
        (Status::Disproved { .. }, ObligationKind::CallSite) => format!(
            "strengthen `{}`'s @requires so the counterexample is excluded, or guard the call",
            owner(ob)
        ),
        (Status::Disproved { .. }, ObligationKind::Refinement) => {
            "guard the value before it flows into the refined type, strengthen @requires, \
             or give its source a refined type"
                .to_string()
        }
        (Status::Disproved { .. }, ObligationKind::Assert) => {
            "strengthen @requires, or fix the code before the @assert".to_string()
        }
        (Status::Disproved { .. }, k) if k.is_invariant() => {
            "the @invariant does not hold on entry to the loop: fix the initialisation or \
             weaken the invariant"
                .to_string()
        }
        (Status::Disproved { .. }, _) => "strengthen @requires to exclude the counterexample, \
             or weaken @ensures to what the body computes"
            .to_string(),
        (_, k) if k.is_invariant() => "Z3 could not show the invariant is established and \
             preserved: strengthen it with facts about every variable the loop changes (a \
             model through a loop is only a state the invariants allow), or check that the \
             loop is otherwise modelled (see docs/vir.md)"
            .to_string(),
        _ => "the clause or its function is outside what fastC can prove today (integer and \
              boolean code; loops need @invariant clauses; see docs/vir.md); simplify it, or \
              lower this function's level"
            .to_string(),
    }
}

/// Enforce `V3`: one diagnostic per unproven obligation, each naming its
/// ID, function, goal, status, and a counterexample or suggestion. `Ok`
/// when nothing at `V3` is unproven.
pub fn gate(
    report: &DischargeReport,
    policy: &VerifyPolicy,
    source: &str,
    z3_available: bool,
) -> Result<(), CompileError> {
    let mut failing = unproven(report, policy.allow_unknown);
    failing.extend(report.checks.iter().filter(|o| o.status.is_disagreement()));
    if failing.is_empty() {
        return Ok(());
    }
    let mut errors = Vec::with_capacity(failing.len() + 1);
    if !z3_available {
        errors.push(CompileError::verification(
            "V3 needs the Z3 SMT solver, and `z3` is not on PATH",
            clamp_span(&failing[0].span, source),
            source,
            "install z3 (`brew install z3`, `apt install z3`, or `pip install z3-solver`), \
             or build at V2 with `--level V2`",
        ));
    }
    for ob in &failing {
        let what = if ob.status.is_disagreement() {
            "the solvers disagree"
        } else {
            "not proven at V3"
        };
        errors.push(CompileError::verification(
            format!("{}: {}", what, describe(ob)),
            clamp_span(&ob.span, source),
            source,
            suggestion(ob, z3_available),
        ));
    }
    Err(CompileError::multiple(errors))
}

/// Spans of clauses loaded from other modules may point past the end of
/// this file's source; drop those rather than let the renderer fail.
fn clamp_span(span: &Span, source: &str) -> Span {
    if span.end <= source.len() && span.start <= span.end {
        span.clone()
    } else {
        0..0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Expr;
    use crate::discharge::Tier;

    fn ob(function: &str, kind: ObligationKind, status: Status) -> ContractObligation {
        ContractObligation {
            id: "PO-0000000000".to_string(),
            function: function.to_string(),
            kind,
            index: 0,
            expr: Expr::BoolLit {
                value: true,
                span: 0..0,
            },
            params: Vec::new(),
            result_type: None,
            assumptions: Vec::new(),
            vc: Err("test".to_string()),
            unsigned_param_names: Vec::new(),
            status,
            suggestion: None,
            level: VerifyLevel::V3,
            span: 0..0,
            detail: None,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Vec::new(),
        }
    }

    fn unknown() -> Status {
        Status::Unknown {
            reason: "timeout".to_string(),
            timed_out: false,
        }
    }

    fn runtime() -> Status {
        Status::Runtime {
            reason: "unsupported".to_string(),
        }
    }

    #[test]
    fn v3_gate_accepts_proofs_and_preconditions_only() {
        let report = DischargeReport {
            obligations: vec![
                ob(
                    "f",
                    ObligationKind::Ensures,
                    Status::Proven { tier: Tier::Smt },
                ),
                ob("f", ObligationKind::Requires, runtime()),
                ob("f", ObligationKind::Requires, unknown()),
                ob("f", ObligationKind::Ensures, runtime()),
                ob("main::call0->f", ObligationKind::CallSite, unknown()),
            ],
            ..Default::default()
        };
        let strict = unproven(&report, false);
        assert_eq!(strict.len(), 2, "runtime ensures + unknown call site");
        let lenient = unproven(&report, true);
        assert_eq!(lenient.len(), 1, "allow_unknown accepts the unknown");
        assert_eq!(lenient[0].kind, ObligationKind::Ensures);
        assert!(gate(&report, &VerifyPolicy::at(VerifyLevel::V3), "", true).is_err());
    }

    #[test]
    fn gate_ignores_obligations_below_v3() {
        let mut o = ob("f", ObligationKind::Ensures, runtime());
        o.level = VerifyLevel::V2;
        let report = DischargeReport {
            obligations: vec![o],
            ..Default::default()
        };
        assert!(unproven(&report, false).is_empty());
        assert!(gate(&report, &VerifyPolicy::default(), "", false).is_ok());
    }

    #[test]
    fn call_sites_belong_to_their_caller_and_levels_only_rise() {
        let cs = ob(
            "util::g::call3->util::f",
            ObligationKind::CallSite,
            unknown(),
        );
        assert_eq!(owner(&cs), "util__g");
        let mut report = DischargeReport {
            obligations: vec![
                cs,
                ob("util__g", ObligationKind::Ensures, runtime()),
                ob("h", ObligationKind::Ensures, runtime()),
            ],
            ..Default::default()
        };
        let declared: HashMap<String, VerifyLevel> = [
            ("util__g".to_string(), VerifyLevel::V3),
            ("h".to_string(), VerifyLevel::V0),
        ]
        .into_iter()
        .collect();
        assign_levels(&mut report, &declared, VerifyLevel::V2);
        let levels: Vec<VerifyLevel> = report.obligations.iter().map(|o| o.level).collect();
        assert_eq!(
            levels,
            vec![VerifyLevel::V3, VerifyLevel::V3, VerifyLevel::V2],
            "@verify(V0) does not lower a V2 build"
        );
    }

    #[test]
    fn levels_parse_and_order() {
        assert_eq!("V3".parse::<VerifyLevel>().unwrap(), VerifyLevel::V3);
        assert_eq!("v0".parse::<VerifyLevel>().unwrap(), VerifyLevel::V0);
        assert!(VerifyLevel::V0 < VerifyLevel::V1);
        assert!(VerifyLevel::V2 < VerifyLevel::V3);
        let err = "V4".parse::<VerifyLevel>().unwrap_err().to_string();
        assert!(err.contains("\"V4\"") && err.contains("\"V3\""), "{}", err);
    }

    #[test]
    fn level_capabilities() {
        assert!(!VerifyLevel::V0.checks_contracts());
        assert!(VerifyLevel::V1.checks_contracts());
        assert!(!VerifyLevel::V1.elides_proven());
        assert!(VerifyLevel::V2.elides_proven());
    }
}
