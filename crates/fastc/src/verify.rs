//! Verification levels: how much of a program's contract surface must be
//! proven before it builds.
//!
//! | Level | Contracts at runtime | Static discharge | Build fails when |
//! |---|---|---|---|
//! | `V0` | none emitted | not attempted | never (types and capabilities only) |
//! | `V1` | every clause checked | reported only | never |
//! | `V2` | checked unless proven | syntactic, plus Z3 when available | never |
//! | `V3` | none left: everything proven | syntactic and Z3 | an obligation or a safety check is not proven |
//!
//! A project picks a level in `fastc.toml` (`[verification] default` and
//! `release`), the CLI can override it with `--level`, and a single
//! function can raise its own level with `@verify(V3)`. Levels only go
//! up: `@verify(V1)` inside a `V2` build has no effect.
//!
//! At `V3` the gate is [`unproven`]: every `@ensures` and every call site
//! must be proven, and (since 1.6, RFC 0014) so must every safety check
//! (overflow, division, shift, bounds) and every call into the prelude,
//! so that no runtime trap is left in V3 code: a postcondition can't hold
//! only because the body traps first. A V3 function whose generated C
//! still traps (a body the verifier does not model, a missing `return`)
//! fails the build too ([`residual_traps`]). `[verification]
//! allow_runtime_checks = true` restores the 1.5 rule (kept checks don't
//! block), and every check it accepts is listed in the verdict.
//!
//! A `@requires` clause is the function's interface rather than a goal:
//! it is never removed unless it is universally true, so it keeps guarding
//! entry against callers the analysis can't see (FFI, statement forms the
//! call-site walker skips), while the call-site obligations prove that
//! in-program callers satisfy it.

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
    /// At `V3`, accept safety checks and prelude call sites that are not
    /// proven, and V3 functions whose generated C still traps, keeping
    /// their runtime checks (the rule before 1.6, RFC 0014). Each one is
    /// listed in the verdict (`runtime_checks_allowed`).
    pub allow_runtime_checks: bool,
    /// At `V3`, also require every function to be proven to terminate
    /// (`[verification] require_termination`, #294).
    pub require_termination: bool,
}

impl VerifyPolicy {
    /// A policy at `level` with nothing allowed.
    pub fn at(level: VerifyLevel) -> Self {
        Self {
            level,
            allow_unknown: false,
            allow_runtime_checks: false,
            require_termination: false,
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
    /// Ceiling of adaptive effort (`prove_rlimit_max`): see
    /// [`crate::discharge::DischargeConfig::smt_rlimit_max`].
    pub rlimit_max: Option<u64>,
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
            rlimit_max: self.rlimit_max.or(fallback.rlimit_max),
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

    /// The effective ceiling of adaptive effort.
    pub fn rlimit_max(self) -> u64 {
        crate::discharge::effective_rlimit_max(self.rlimit(), self.rlimit_max)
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
        cfg.smt_rlimit_max = self.rlimit_max;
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
                // The prelude's `@verify(V3)` functions are proven when
                // fastC is built (RFC 0021), not in the program's build.
                Item::Fn(f) if f.span.start >= crate::diag::files::PRELUDE_BASE => {}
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
        .chain(report.termination.iter_mut())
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

/// Is this obligation (or safety check) acceptable at `V3`?
fn satisfies_v3(ob: &ContractObligation, policy: &VerifyPolicy) -> bool {
    let unknown_ok = policy.allow_unknown || crate::fault::active("v3-unknown-passes");
    // Since 1.6 (RFC 0014) a runtime trap left in V3 code blocks: a
    // safety check, or a call into the prelude whose precondition is
    // only checked on entry. `allow_runtime_checks` accepts them.
    let runtime_trap =
        ob.kind.is_safety_check() || (ob.kind == ObligationKind::CallSite && ob.prelude_callee);
    match &ob.status {
        Status::Proven { .. } => true,
        // A precondition is the function's interface, not a goal: its
        // runtime check stays at entry, and in-program callers are
        // checked by the call-site obligations.
        _ if ob.kind == ObligationKind::Requires => true,
        // Disproved but for a `@requires` the query left out (#386): it
        // blocks like the disproved obligation it would otherwise be, so
        // neither `allow_unknown` nor `allow_runtime_checks` lets it pass.
        Status::Unknown { .. } if ob.status.is_unencoded_assumption() => false,
        // A call shown to violate a prelude precondition always fails.
        Status::Runtime { .. } | Status::Unknown { .. }
            if runtime_trap
                && (policy.allow_runtime_checks
                    || crate::fault::active("v3-runtime-checks-pass")) =>
        {
            true
        }
        Status::Unknown { .. } => unknown_ok,
        Status::Runtime { .. } | Status::Disproved { .. } => false,
    }
}

/// A runtime trap left in a V3 function's generated C that no obligation
/// describes (RFC 0014): its body is not modelled by the verifier, so its
/// checks are not listed, or it can reach its end without a `return`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResidualTrap {
    /// Mangled function name.
    pub function: String,
    /// The function's level: the trap blocks at V3 (a report made at V2
    /// lists them too, so a V3 verdict can be judged from it).
    pub level: VerifyLevel,
    pub span: Span,
    /// The trap calls in its C (`fc_trap`, `fc_contract_fail: ...`).
    pub traps: Vec<String>,
    /// Why no obligation covers them, in a sentence.
    pub reason: String,
}

impl ResidualTrap {
    /// One line for a diagnostic.
    pub fn describe(&self) -> String {
        format!(
            "fn `{}` keeps {} runtime check(s) in its generated C: {}",
            crate::prove::display_name(&self.function),
            self.traps.len(),
            self.reason
        )
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "function": self.function,
            "kind": "residual_trap",
            "traps": self.traps.len(),
            "reason": self.reason,
        })
    }
}

/// The residual traps of the functions in `facts` (from lowering) that
/// remove proven checks (V2, V3): each program function whose C body (after its entry checks) still
/// calls a trap, when no unproven obligation of its own already explains
/// it (an unproven obligation blocks on its own, or under `allow_unknown`
/// is accepted with its check, which then explains the trap).
pub fn residual_traps(
    report: &DischargeReport,
    facts: &std::collections::BTreeMap<String, crate::panics::CFacts>,
) -> Vec<ResidualTrap> {
    let mut out = Vec::new();
    // The functions an unproven obligation (other than a `@requires`)
    // explains a trap of: one pass over the report, not one per function
    // (that scan was quadratic, 20 s of a build at 100K lines, #231).
    let mut explained: Option<std::collections::HashSet<String>> = None;
    for (name, f) in facts {
        let Some(level) = f.program_level.filter(|l| l.elides_proven()) else {
            continue;
        };
        if f.traps.is_empty() {
            continue;
        }
        let explained = explained.get_or_insert_with(|| {
            report
                .obligations
                .iter()
                .chain(report.checks.iter())
                .filter(|o| {
                    o.kind != ObligationKind::Requires && !matches!(o.status, Status::Proven { .. })
                })
                .map(owner)
                .collect()
        });
        if explained.contains(name) {
            continue;
        }
        let reason = if f.traps.iter().any(|t| t == crate::panics::FALLS_OFF_END) {
            "the body can reach its end without a `return`, and a non-void function traps \
             there; end every path with a `return`"
                .to_string()
        } else if let Some(why) = report.unmodelled.get(name) {
            format!(
                "the verifier does not model this body ({}), so its safety checks can't be \
                 proven; see docs/vir.md for what is modelled",
                why
            )
        } else {
            "a check lowering keeps although no unproven obligation describes it (a check \
             lowering adds on its own, or a proven one it could not match to its proof)"
                .to_string()
        };
        out.push(ResidualTrap {
            function: name.clone(),
            level,
            span: f.span.clone(),
            traps: f.traps.clone(),
            reason,
        });
    }
    out
}

/// Residual traps that would block a build at `level`: at V3 all of
/// them, below V3 those of functions a `@verify(V3)` raised; none when
/// `allow_runtime_checks` accepts them.
pub fn blocking_residual<'a>(
    report: &'a DischargeReport,
    level: VerifyLevel,
    policy: &VerifyPolicy,
) -> Vec<&'a ResidualTrap> {
    if policy.allow_runtime_checks || crate::fault::active("v3-runtime-checks-pass") {
        return Vec::new();
    }
    report
        .residual
        .iter()
        .filter(|r| level == VerifyLevel::V3 || r.level == VerifyLevel::V3)
        .collect()
}

/// Does any function of `file` carry a claim only proofs decide, at
/// every level: `@panics(never)` (#179), `@example` (#180) or `@stack` (#296)?
pub fn needs_proofs(file: &File) -> bool {
    fn walk(items: &[Item]) -> bool {
        items.iter().any(|item| match item {
            // The prelude's `@panics(never)` functions are proven when
            // fastC is built (RFC 0021).
            Item::Fn(f) if f.span.start >= crate::diag::files::PRELUDE_BASE => false,
            Item::Fn(f) => {
                f.stack_limit().is_some()
                    || matches!(f.panics, Some(crate::ast::PanicsAnnot::Never))
                    || !f.examples.is_empty()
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

/// `@panics(never)` functions whose claim is not proven (#179). A claim
/// deferred by a `@stub` (#268) is not failing: [`blocking_stubs`] holds
/// the stub itself to V3.
pub fn failing_panics(report: &DischargeReport) -> Vec<&crate::panics::FnPanics> {
    report
        .panics
        .iter()
        .filter(|p| !p.proven && !p.deferred())
        .collect()
}

/// `@panics(never)` claims deferred by a `@stub` (#268).
pub fn deferred_panics(report: &DischargeReport) -> Vec<&crate::panics::FnPanics> {
    report.panics.iter().filter(|p| p.deferred()).collect()
}

/// `@stub` functions that fail a build at `level` (#268): at V3 every
/// one; below, those a `@verify(V3)` (their own or their spec's) raised.
pub fn blocking_stubs(
    report: &DischargeReport,
    level: VerifyLevel,
) -> Vec<(&String, &crate::discharge::StubFn)> {
    report
        .stubs
        .iter()
        .filter(|(_, s)| level == VerifyLevel::V3 || s.level == VerifyLevel::V3)
        .collect()
}

/// The error for a `@stub` left in a build that must not have one.
pub fn stub_error(name: &str, why: &str, span: Span, source: &str) -> CompileError {
    CompileError::verification(
        format!(
            "`{}` is a @stub, and {}: an unfinished implementation can't be verified or \
             released",
            crate::prove::display_name(name),
            why
        ),
        clamp_span(&span, source),
        source,
        "implement it and remove `@stub`; below V3 (`--level V2`) a stub builds, with its \
         runtime checks kept and its @panics(never) deferred",
    )
}

/// Enforce `@stub` (#268): one error per stub a build at `policy`'s
/// level must not contain.
pub fn stub_gate(
    report: &DischargeReport,
    policy: &VerifyPolicy,
    source: &str,
) -> Result<(), CompileError> {
    let stubs = blocking_stubs(report, policy.level);
    if stubs.is_empty() || crate::fault::active("stub-gate-off") {
        return Ok(());
    }
    Err(CompileError::multiple(
        stubs
            .into_iter()
            .map(|(name, s)| stub_error(name, "this build is at V3", s.span.clone(), source))
            .collect(),
    ))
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

/// Obligations and safety checks at `V3` that block the build, and at
/// any level those the solvers disagreed on (#90).
pub fn unproven<'a>(
    report: &'a DischargeReport,
    policy: &VerifyPolicy,
) -> Vec<&'a ContractObligation> {
    report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .filter(|o| {
            (o.level == VerifyLevel::V3 && !satisfies_v3(o, policy)) || o.status.is_disagreement()
        })
        .chain(
            report
                .termination
                .iter()
                .filter(|o| o.level == VerifyLevel::V3 && blocks_v3_termination(o)),
        )
        .collect()
}

/// The runtime checks a V3 build accepts because of
/// `allow_runtime_checks` (RFC 0014): safety checks and prelude call
/// sites at V3 that are not proven but pass. Listed in the verdict so the
/// leniency is visible.
pub fn allowed_runtime_checks<'a>(
    report: &'a DischargeReport,
    level: VerifyLevel,
    policy: &VerifyPolicy,
) -> Vec<&'a ContractObligation> {
    if !policy.allow_runtime_checks {
        return Vec::new();
    }
    let strict = VerifyPolicy {
        allow_runtime_checks: false,
        ..*policy
    };
    report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .filter(|o| {
            (level == VerifyLevel::V3 || o.level == VerifyLevel::V3)
                && !satisfies_v3(o, &strict)
                && satisfies_v3(o, policy)
        })
        .collect()
}

/// A termination obligation (#294) that fails V3: one a written
/// `@decreases` states, not proven. It has no runtime check to fall back
/// on, so `allow_unknown` does not accept it.
pub fn blocks_v3_termination(o: &ContractObligation) -> bool {
    o.detail.as_deref() == Some(crate::discharge::EXPLICIT_MEASURE)
        && !matches!(o.status, Status::Proven { .. })
}

/// Obligations that would fail a build at `level` (#142): at `V3`, every
/// obligation that is not acceptable at V3, whatever level it was
/// reported at; below `V3`, only those a `@verify(V3)` raised to V3.
/// At every level, the obligations and safety checks the solvers
/// disagreed on under `cross-check` (#90). Empty means the build would
/// pass verification.
pub fn blocking_at<'a>(
    report: &'a DischargeReport,
    level: VerifyLevel,
    policy: &VerifyPolicy,
) -> Vec<&'a ContractObligation> {
    report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .filter(|o| {
            ((level == VerifyLevel::V3 || o.level == VerifyLevel::V3) && !satisfies_v3(o, policy))
                || o.status.is_disagreement()
        })
        .chain(report.termination.iter().filter(|o| {
            (level == VerifyLevel::V3 || o.level == VerifyLevel::V3) && blocks_v3_termination(o)
        }))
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
    policy: &VerifyPolicy,
) -> serde_json::Value {
    let allow_unknown = policy.allow_unknown;
    let mut blocking: Vec<serde_json::Value> = blocking_at(report, level, policy)
        .into_iter()
        .map(|o| {
            let mut v = serde_json::json!({
                "id": o.id,
                "function": o.function,
                "clause": o.kind.as_str(),
                "goal": crate::fmt::expr_to_source(&o.expr),
                "status": status_word(&o.status),
            });
            if !o.runtime_model.is_empty() {
                v["solver_model"] = o.model_json();
            }
            v["display_function"] = crate::prove::display_name(&o.function).into();
            if let Status::Runtime { reason } | Status::Unknown { reason, .. } = &o.status {
                v["reason"] = reason.clone().into();
                v["help"] = suggestion(o, true, is_spec_bound(report, o)).into();
            }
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
    blocking.extend(
        blocking_residual(report, level, policy)
            .into_iter()
            .map(ResidualTrap::to_json),
    );
    // Accepted only because of `allow_runtime_checks` (RFC 0014): listed
    // so the leniency is visible wherever the verdict is read.
    let allowed: Vec<serde_json::Value> = allowed_runtime_checks(report, level, policy)
        .into_iter()
        .map(|o| {
            serde_json::json!({
                "id": o.id,
                "function": o.function,
                "clause": o.kind.as_str(),
                "goal": crate::fmt::expr_to_source(&o.expr),
                "status": status_word(&o.status),
            })
        })
        .chain(
            report
                .residual
                .iter()
                .filter(|r| {
                    policy.allow_runtime_checks
                        && (level == VerifyLevel::V3 || r.level == VerifyLevel::V3)
                })
                .map(ResidualTrap::to_json),
        )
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
    let stubs: Vec<serde_json::Value> = blocking_stubs(report, level)
        .into_iter()
        .map(|(name, _)| serde_json::Value::from(crate::prove::display_name(name)))
        .collect();
    // `@alloc(..)` claims that do not hold (#295) fail at any level.
    let alloc: Vec<serde_json::Value> = report
        .alloc
        .iter()
        .filter(|a| a.user && !a.proven)
        .map(|a| a.to_json())
        .collect();
    // Termination (#294): unproven `@terminates` claims at any level, and
    // with `require_termination` every unproven function at V3.
    let termination: Vec<serde_json::Value> = report
        .terminates
        .iter()
        .filter(|t| {
            !t.proven
                && (t.claimed
                    || (policy.require_termination
                        && t.user
                        && (level == VerifyLevel::V3 || t.level == VerifyLevel::V3)))
        })
        .map(|t| t.to_json())
        .collect();
    let mut v = serde_json::json!({
        "level": level.as_str(),
        "level_source": source,
        "passes": blocking.is_empty()
            && panics.is_empty()
            && examples.is_empty()
            && stubs.is_empty()
            && alloc.is_empty()
            && termination.is_empty(),
        "allow_unknown": allow_unknown,
        "allow_runtime_checks": policy.allow_runtime_checks,
        "blocking": blocking,
        "rule": "At V3 every obligation other than a `requires` clause must be `proven` \
                 (a `requires` keeps its entry check), and so must every safety check \
                 (overflow, division, shift, bounds) and every call into the prelude: no \
                 runtime trap may remain in V3 code. `runtime` and `disproved` block, so \
                 does `unknown` unless allow_unknown is true (an `unknown` whose query left \
                 out a `requires` the verifier can't encode always blocks), and so does a V3 function \
                 whose generated C still traps (`residual_trap`). allow_runtime_checks \
                 accepts unproven safety checks, prelude calls and residual traps, and \
                 lists them under runtime_checks_allowed. Below V3 only functions marked \
                 @verify(V3) are held to that.",
        // #183: what the verdict rests on.
        "assumptions": crate::assumptions::ledger_json(&crate::assumptions::ledger(
            report, level, policy,
        )),
        "trusted": crate::assumptions::trusted_json(report),
    });
    if !allowed.is_empty() {
        v["runtime_checks_allowed"] = allowed.into();
    }
    if !panics.is_empty() {
        v["panics_blocking"] = panics.into();
    }
    if !examples.is_empty() {
        v["examples_blocking"] = examples.into();
    }
    // `@stub`s (#268): those that block this level, and every deferred
    // `@panics(never)` claim, which is not proven but blocks nothing below V3.
    if !stubs.is_empty() {
        v["stubs_blocking"] = stubs.into();
    }
    let deferred: Vec<serde_json::Value> = deferred_panics(report)
        .into_iter()
        .map(|p| p.to_json())
        .collect();
    if !deferred.is_empty() {
        v["panics_deferred"] = deferred.into();
    }
    if !alloc.is_empty() {
        v["alloc_blocking"] = alloc.into();
    }
    if !termination.is_empty() {
        v["termination_blocking"] = termination.into();
    }
    if policy.require_termination {
        v["require_termination"] = true.into();
    }
    v
}

/// Does any obligation run at `V3`?
pub fn any_v3(report: &DischargeReport) -> bool {
    report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .chain(report.termination.iter())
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

pub(crate) fn cast_failure_description(
    reason: &str,
    model: &std::collections::BTreeMap<String, String>,
) -> String {
    let values = model
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>();
    format!("{reason} {}", values.join(" "))
}

/// One human-readable line per unproven obligation:
/// `PO-.. fn `f` ensures `goal`: disproved (counterexample a=1 result=-1)`.
pub fn describe(ob: &ContractObligation) -> String {
    let goal = crate::fmt::expr_to_source(&ob.expr);
    let detail = match &ob.status {
        Status::Disproved { reason, model } if reason.starts_with(crate::discharge::CAST_RANGE) => {
            cast_failure_description(reason, model)
        }
        Status::Disproved { model, .. } if model.is_empty() => {
            "disproved (it fails on every execution that reaches it)".to_string()
        }
        Status::Disproved { model, .. } => {
            let cx: Vec<String> = model.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            format!("disproved (counterexample {})", cx.join(" "))
        }
        Status::Unknown { reason, .. }
            if ob.status.is_disagreement()
                || ob.status.is_unencoded_assumption()
                || ob.kind.is_invariant() =>
        {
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
        // A termination obligation has no runtime check to fall back on.
        Status::Runtime { reason } if ob.kind.is_termination() => {
            let why = reason.strip_prefix("not proven: ").unwrap_or(reason);
            format!("not proven ({})", why)
        }
        Status::Runtime { reason } => format!("runtime ({})", reason),
        Status::Proven { .. } => "proven".to_string(),
    };
    format!(
        "{} fn `{}` {} `{}`: {}",
        ob.id,
        crate::prove::display_name(&ob.function),
        kind_word(ob.kind),
        goal,
        detail
    )
}

/// Whether the function an obligation is about implements a spec
/// (`@implements`): its contract is the spec's, so help must not suggest
/// changing it ([`suggestion`]).
pub fn is_spec_bound(report: &DischargeReport, ob: &ContractObligation) -> bool {
    report.spec_bound.contains(&owner(ob))
}

/// What to do about one unproven obligation. `spec_bound`: the function
/// it is about implements a spec ([`is_spec_bound`]), so it can't add a
/// `@requires` or change its contract; the help then suggests fixing the
/// body or reporting to the spec's owner, never a weakening.
pub fn suggestion(ob: &ContractObligation, z3_available: bool, spec_bound: bool) -> String {
    if matches!(&ob.status, Status::Disproved { reason, .. } | Status::Runtime { reason } if reason.starts_with(crate::discharge::CAST_RANGE))
    {
        return "bound the cast operand in the implementation or use matching types".into();
    }
    let name = crate::prove::display_name(&owner(ob));
    if let Some(s) = &ob.suggestion {
        if spec_bound {
            return format!(
                "the goal holds when `{}`, but `{}` implements a spec, so it can't add that \
                 @requires: handle the other inputs in the body (a guard, a wider type, a \
                 loop @invariant). If the spec misses that precondition, stop and report \
                 this obligation and its counterexample to the spec's owner",
                crate::fmt::expr_to_source(s),
                name
            );
        }
        return format!(
            "add `@requires({})` to `{}`; Z3 confirmed it makes the goal hold",
            crate::fmt::expr_to_source(s),
            name
        );
    }
    if !z3_available {
        return "install z3 (the SMT solver) and put it on PATH: V3 needs it for anything \
                the syntactic tier cannot prove"
            .to_string();
    }
    if let Some(s) = unmodelled_body_suggestion(ob) {
        return s;
    }
    if let Some(s) = runtime_trap_suggestion(ob, spec_bound) {
        return s;
    }
    match (&ob.status, ob.kind) {
        (s, _) if s.is_unencoded_assumption() && spec_bound => format!(
            "the query left out a @requires of `{}` the verifier can't encode, so Z3's model \
             may break it. The clause is the spec's: report this obligation to the spec's \
             owner, who can restate it over integer and bool parameters, `.len` or fields \
             behind a `ref`",
            name
        ),
        (s, _) if s.is_unencoded_assumption() => format!(
            "the query left out a @requires of `{}` the verifier can't encode, so Z3's model \
             may break it: restate that clause over integer and bool parameters, `.len` or \
             fields behind a `ref`, so it is assumed and the goal can be decided (V3 needs \
             a proof)",
            name
        ),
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
        (Status::Unknown { .. }, _) if spec_bound => format!(
            "Z3 spent its resource limit, escalated up to the ceiling (`prove_rlimit_max`, \
             16x `prove_rlimit` by default): add the facts it needs as loop @invariant \
             clauses, or compute in smaller steps (a helper with its own @ensures). `{}` \
             implements a spec, so its contract is not yours to change: if it still does not \
             prove, report this obligation",
            name
        ),
        (Status::Unknown { .. }, _) => "Z3 spent its resource limit, escalated up to the \
             ceiling (`prove_rlimit_max`, 16x `prove_rlimit` by default): split the clause \
             into smaller ones, or add the facts it needs as @invariant clauses or a @requires \
             of this function. Accepting it unproven (`allow_unknown`) is the project owner's \
             decision, not a fix"
            .to_string(),
        (_, k) if k.is_termination() => "the @decreases measure is not proven: it must be \
             defined and non-negative where it is compared, and smaller at every back edge \
             (or every recursive call); fix the measure, add @invariant clauses that bound \
             what it reads, or drop the @decreases (a measure has no runtime check, so V3 \
             needs the proof)"
            .to_string(),
        (Status::Disproved { .. }, ObligationKind::CallSite) if spec_bound => format!(
            "guard the call so the counterexample is excluded (`{}` implements a spec, so it \
             can't add a @requires)",
            name
        ),
        (Status::Disproved { .. }, ObligationKind::CallSite) => format!(
            "strengthen `{}`'s @requires so the counterexample is excluded, or guard the call",
            name
        ),
        (Status::Disproved { .. }, ObligationKind::Refinement) if spec_bound => {
            "guard the value before it flows into the refined type, or give its source a \
             refined type"
                .to_string()
        }
        (Status::Disproved { .. }, ObligationKind::Refinement) => {
            "guard the value before it flows into the refined type, strengthen @requires, \
             or give its source a refined type"
                .to_string()
        }
        (Status::Disproved { .. }, ObligationKind::Assert) if spec_bound => {
            "fix the code before the @assert".to_string()
        }
        (Status::Disproved { .. }, ObligationKind::Assert) => {
            "strengthen @requires, or fix the code before the @assert".to_string()
        }
        (Status::Disproved { .. }, k) if k.is_invariant() => {
            "the @invariant does not hold on entry to the loop: fix the initialisation or \
             weaken the invariant"
                .to_string()
        }
        (Status::Disproved { .. }, _) if spec_bound => format!(
            "fix the body for the counterexample's inputs. `{}` implements a spec, so its \
             contract is fixed: if no body can meet it, stop and report this obligation and \
             its counterexample to the spec's owner",
            name
        ),
        (Status::Disproved { .. }, _) => "fix the body for the counterexample's inputs, or \
             exclude them with a @requires if the function should not accept them. If the \
             contract itself is wrong, ask before changing it"
            .to_string(),
        (Status::Runtime { reason }, _) if reason.starts_with("reference evaluator reproduced") => {
            "add the reproduced input as a regression test and fix the loop body to meet the postcondition".into()
        }
        (Status::Runtime { reason }, _) if reason.contains("leaves unconstrained") => {
            "the model relies on a value the verifier leaves unconstrained (a call's result, \
             or the payload of an `opt` / `res`): give that function an @ensures stating what \
             this goal needs (an implementation may add @ensures), or check the value before \
             relying on it"
                .to_string()
        }
        (Status::Runtime { reason }, k) if reason.contains("loop state") && !k.is_invariant() => {
            "the proof goes through a loop, and the model is a loop state the @invariant \
             clauses allow (it may not be reachable): add an @invariant that carries what this \
             goal needs to the loop's exit (a bound on the counter, a fact about what was \
             read so far), or settle the case before the loop with a guard"
                .to_string()
        }
        (_, k) if k.is_invariant() => "Z3 could not show the invariant is established and \
             preserved: strengthen it with facts about every variable the loop changes (a \
             model through a loop is only a state the invariants allow), or check that the \
             loop is otherwise modelled (see docs/vir.md)"
            .to_string(),
        _ if spec_bound => format!(
            "the clause or its function is outside what fastC can prove today (integer, \
             boolean and float code; loops need @invariant clauses; see docs/vir.md): \
             restructure the body so it is. `{}` implements a spec: if no honest change \
             proves it, stop and report this obligation to the spec's owner",
            name
        ),
        _ => "the clause or its function is outside what fastC can prove today (integer, \
              boolean and float code; loops need @invariant clauses; see docs/vir.md): \
              simplify it, or report the obligation ID (whether this function is checked at \
              a lower level is the project owner's decision)"
            .to_string(),
    }
}

/// How to restructure a body the verifier does not model (#271), from the
/// reason the obligation gives: `None` when its body is modelled or the
/// reason has no known rewrite.
fn unmodelled_body_suggestion(ob: &ContractObligation) -> Option<String> {
    let Status::Runtime { reason } = &ob.status else {
        return None;
    };
    let why = reason.split("body is not modelled (").nth(1)?;
    Some(format!(
        "the verifier does not model `{}`'s body, so nothing in it is proven: {} (see \
         docs/vir.md, \"What is not modelled\")",
        owner(ob),
        restructure(why)?
    ))
}

/// How to restructure a body the verifier does not model, from why it
/// does not (#271).
fn restructure(why: &str) -> Option<&'static str> {
    Some(if why.starts_with("`switch` is not modelled") {
        "rewrite the `switch` as an `if` / `else if` chain"
    } else if why.starts_with("`defer` is not modelled") {
        "release what the `defer` releases explicitly before each `return`"
    } else if why.starts_with("`unsafe` blocks are not modelled") {
        "move the `unsafe` block into a small helper function (with a contract on its \
         result) and call it"
    } else if why.contains("takes the address") {
        "pass `addr(x)` / `addrm(x)` straight to the call that uses it (not through a \
         local), to a function that does not return a reference; or keep the value in a \
         struct and pass the struct"
    } else if why.contains("is declared more than once") {
        "give each declaration its own name (the same name may be declared again only at \
         the same type, and not by an `if let`)"
    } else if why.contains("a call argument is not modelled") {
        "bind the argument to a local first (`let a = ...;`), then pass the local"
    } else if why.contains("call on the right of") {
        "bind the call to a local before the `&&` / `||`"
    } else if why.contains("loop condition") {
        "compute the condition into a local before the loop and at the end of its body"
    } else if why.contains("narrowing cast to a signed type") {
        "guard the value (`if x <= MAX`) before the cast, or keep it unsigned"
    } else {
        return None;
    })
}

/// The tail of every suggestion about a runtime trap at V3. Accepting
/// kept checks (`allow_runtime_checks`) is named only as the project
/// owner's decision, and not at all for a function that implements a
/// spec, whose help points at the body and the spec's owner.
fn runtime_trap_tail(spec_bound: bool) -> &'static str {
    if spec_bound {
        "V3 keeps no runtime trap (RFC 0014). This function implements a spec, so its \
         @requires is the spec's and can't be extended: exclude the inputs in the body, and \
         if no honest change does, stop and report this check's ID to the spec's owner"
    } else {
        "V3 keeps no runtime trap (RFC 0014). Whether to accept kept checks \
         (`allow_runtime_checks`, an approved setting) is the project owner's decision, \
         not a fix"
    }
}

/// An overflow check of an unsigned operation (`type u32`, `type usize`):
/// RFC 0033.
fn unsigned_check(ob: &ContractObligation) -> bool {
    ob.detail
        .as_deref()
        .and_then(|d| d.strip_prefix("type "))
        .is_some_and(|t| t.starts_with('u') && !t.contains(' '))
}

/// What to do about an unproven safety check or prelude call site, which
/// are runtime traps rather than contract goals. `None` for anything else
/// (and for a disproved prelude call, a plain contract violation). With
/// `spec_bound`, no `@requires` is suggested: the function can't add one.
fn runtime_trap_suggestion(ob: &ContractObligation, spec_bound: bool) -> Option<String> {
    if matches!(ob.status, Status::Unknown { .. }) {
        return None;
    }
    let float_check = ob.detail.as_deref().is_some_and(|d| d.contains(" f"));
    let pick = |own: &'static str, spec: &'static str| if spec_bound { spec } else { own };
    let what = match ob.kind {
        // A float division or conversion (RFC 0020).
        ObligationKind::DivByZero if float_check => pick(
            "the float division traps on a zero divisor (`0.0` or `-0.0`): add a @requires \
             that excludes it (`@requires(d != 0.0)`), guard the operation, or compute in \
             `f64ieee` / `f32ieee`, whose division gives an infinity or a NaN instead (RFC 0020)",
            "the float division traps on a zero divisor (`0.0` or `-0.0`): guard the \
             operation, or compute in `f64ieee` / `f32ieee`, whose division gives an infinity \
             or a NaN instead (RFC 0020)",
        ),
        ObligationKind::Overflow if float_check => pick(
            "the float may not fit the integer type once truncated toward zero (or may be a \
             NaN), which traps: bound it with @requires or a guard, e.g. `(x > -2147483649.0) \
             && (x < 2147483648.0)` for `i32` (a NaN fails both)",
            "the float may not fit the integer type once truncated toward zero (or may be a \
             NaN), which traps: bound it with a guard, e.g. `if ((x > -2147483649.0) && \
             (x < 2147483648.0))` for `i32` (a NaN fails both)",
        ),
        ObligationKind::DivByZero => pick(
            "the division traps on a zero divisor (and, signed, on MIN / -1): add a @requires \
             that excludes it (`@requires(d != 0)`), or guard the operation",
            "the division traps on a zero divisor (and, signed, on MIN / -1): guard the \
             operation (`if (d != 0)`)",
        ),
        // Unsigned `+ - *` and `-x` are checked since 1.6 (RFC 0033).
        ObligationKind::Overflow if unsigned_check(ob) => pick(
            "the unsigned arithmetic may overflow (or, `-`, go below zero), which traps \
             (RFC 0033): guard the operation (`if (a <= MAX - b)`, `if (a >= b)`), prove a \
             bound with @requires or a refined type, or compute in a wider type; if wrapping \
             is intended (a hash, a checksum), say so with `math::add_wrap_u32(a, b)` (and \
             `sub_wrap` / `mul_wrap`, for each unsigned type) or mark the function \
             `@overflow(wrap)`",
            "the unsigned arithmetic may overflow (or, `-`, go below zero), which traps \
             (RFC 0033): guard the operation (`if (a <= MAX - b)`, `if (a >= b)`), or \
             compute in a wider type",
        ),
        ObligationKind::Overflow => pick(
            "the signed arithmetic may overflow, which traps: guard the operation, compute in \
             a wider type, or bound the operands with @requires or a refined type when callers \
             must not pass such values",
            "the signed arithmetic may overflow, which traps: guard the operation (compare \
             against the room left, `if (b > (MAX - a))`, before computing `a + b`), or compute \
             in a wider type",
        ),
        // `at(s, lo..hi)` (RFC 0022).
        ObligationKind::Bounds if matches!(ob.expr, crate::ast::Expr::SubSlice { .. }) => pick(
            "the sub-slice may not lie inside the slice (`lo <= hi <= len`), which traps: \
             guard it (`if (hi <= s.len)`), add a @requires, or bound it with a loop \
             @invariant",
            "the sub-slice may not lie inside the slice (`lo <= hi <= len`), which traps: \
             guard it (`if (hi <= s.len)`), or bound it with a loop @invariant",
        ),
        ObligationKind::Bounds => pick(
            "the index may be out of range, which traps: guard it (`if (i < s.len)`), add \
             a @requires, or bound it with a loop @invariant",
            "the index may be out of range, which traps: guard it (`if (i < s.len)`), or \
             bound it with a loop @invariant",
        ),
        ObligationKind::Shift => pick(
            "the shift count may reach the bit width (or a signed `<<` may overflow), which \
             traps: bound the count with @requires or a guard",
            "the shift count may reach the bit width (or a signed `<<` may overflow), which \
             traps: bound the count with a guard",
        ),
        ObligationKind::CallSite
            if ob.prelude_callee && !matches!(ob.status, Status::Disproved { .. }) =>
        {
            pick(
                "the library function checks this precondition on entry and traps when it \
                 fails: guard the call (`if (i < vec::len(v))`), add a @requires, or bound the \
                 argument with a loop @invariant",
                "the library function checks this precondition on entry and traps when it \
                 fails: guard the call (`if (i < vec::len(v))`), or bound the argument with a \
                 loop @invariant",
            )
        }
        _ => return None,
    };
    Some(format!("{}. {}", what, runtime_trap_tail(spec_bound)))
}

/// Enforce `V3` on what lowering found (RFC 0014): one diagnostic per V3
/// function whose generated C still traps although no unproven
/// obligation says why ([`residual_traps`]).
pub fn residual_gate(
    report: &DischargeReport,
    policy: &VerifyPolicy,
    source: &str,
) -> Result<(), CompileError> {
    let failing = blocking_residual(report, policy.level, policy);
    if failing.is_empty() {
        return Ok(());
    }
    Err(CompileError::multiple(
        failing
            .into_iter()
            .map(|r| {
                let tail = runtime_trap_tail(report.spec_bound.contains(&r.function));
                CompileError::verification(
                    format!("not proven at V3: {}", r.describe()),
                    clamp_span(&r.span, source),
                    source,
                    match r
                        .reason
                        .split("does not model this body (")
                        .nth(1)
                        .and_then(restructure)
                    {
                        Some(fix) => format!(
                            "make the body one the verifier models: {}; then each check is \
                             proven, or remove what traps. {}",
                            fix, tail
                        ),
                        None => format!(
                            "make the body one the verifier models, so each check is proven, \
                             or remove what traps. {}",
                            tail
                        ),
                    },
                )
            })
            .collect(),
    ))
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
    let failing = unproven(report, policy);
    if failing.is_empty() {
        return Ok(());
    }
    let mut errors = Vec::with_capacity(failing.len() + 1);
    if !z3_available {
        errors.push(CompileError::verification(
            "V3 needs the Z3 SMT solver, and `z3` is not on PATH",
            clamp_span(&failing[0].span, source),
            source,
            "install z3 (`brew install z3`, `apt install z3`, or `pip install z3-solver`): \
             V3 can't pass without it",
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
            suggestion(ob, z3_available, is_spec_bound(report, ob)),
        ));
    }
    Err(CompileError::multiple(errors))
}

/// A span for a diagnostic on `source` (the entry file): kept when it
/// lies in it or in a module file or the prelude ([`crate::diag::files`]),
/// which [`CompileError::relocate`] maps to that file and line; else
/// dropped rather than let the renderer fail.
pub(crate) fn clamp_span(span: &Span, source: &str) -> Span {
    crate::diag::files::clamp_span(span, source)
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
            runtime_model: Default::default(),
            suggestion: None,
            level: VerifyLevel::V3,
            span: 0..0,
            detail: None,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Vec::new(),
            effort: None,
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

    /// Help never offers a shortcut the generated AGENTS.md forbids, and
    /// for a function implementing a spec only body changes or a report
    /// to the spec's owner (the 1.6 agent-workflow transcript).
    #[test]
    fn help_suggests_no_forbidden_shortcut() {
        let forbidden = [
            "lower this function's level",
            "build this function at V2",
            "set `allow_runtime_checks = true`",
            "weaken @ensures",
            "set `allow_unknown = true`",
        ];
        let model = || Status::Runtime {
            reason: "it may fire on some path that reaches it (for example a=1)".into(),
        };
        let mut cases = vec![
            ob("port__f", ObligationKind::Overflow, model()),
            ob("port__f", ObligationKind::DivByZero, model()),
            ob("port__f", ObligationKind::Bounds, model()),
            ob("port__f", ObligationKind::Shift, model()),
            ob("port__f", ObligationKind::Ensures, runtime()),
            ob("port__f", ObligationKind::Ensures, unknown()),
            ob(
                "port__f",
                ObligationKind::Ensures,
                Status::Disproved {
                    model: Default::default(),
                    reason: String::new(),
                },
            ),
            ob(
                "port__f",
                ObligationKind::Ensures,
                Status::Runtime {
                    reason: "the model is a loop state the invariants allow".into(),
                },
            ),
        ];
        let mut unsigned = ob("port__f", ObligationKind::Overflow, model());
        unsigned.detail = Some("type u32".into());
        for spec_bound in [false, true] {
            let help = suggestion(&unsigned, true, spec_bound);
            assert!(help.contains("unsigned arithmetic"), "{help}");
            assert_eq!(help.contains("@overflow(wrap)"), !spec_bound, "{help}");
        }
        cases.push(unsigned);
        let mut prelude = ob(
            "port::f::call0->vec::get",
            ObligationKind::CallSite,
            model(),
        );
        prelude.prelude_callee = true;
        cases.push(prelude);
        for o in &cases {
            for spec_bound in [false, true] {
                let help = suggestion(o, true, spec_bound);
                for f in forbidden {
                    assert!(!help.contains(f), "{:?} {f:?}: {help}", o.kind);
                }
                if spec_bound {
                    assert!(!help.contains("add a @requires"), "{:?}: {help}", o.kind);
                    assert!(!help.contains("with @requires"), "{:?}: {help}", o.kind);
                    assert!(
                        !help.contains("allow_runtime_checks"),
                        "{:?}: {help}",
                        o.kind
                    );
                }
            }
        }
        // A spec-bound overflow: fix the body, or report to the spec's owner.
        let help = suggestion(&cases[0], true, true);
        assert!(help.contains("guard the operation"), "{help}");
        assert!(help.contains("spec's owner"), "{help}");
        // Elsewhere `allow_runtime_checks` is only the owner's decision.
        let help = suggestion(&cases[0], true, false);
        assert!(help.contains("project owner's decision"), "{help}");
        // A Z3-confirmed @requires is not offered to a spec implementation.
        let mut with = ob("port__f", ObligationKind::Ensures, runtime());
        with.suggestion = Some(Expr::BoolLit {
            value: true,
            span: 0..0,
        });
        assert!(suggestion(&with, true, false).starts_with("add `@requires(true)`"));
        let help = suggestion(&with, true, true);
        assert!(help.contains("can't add that @requires"), "{help}");
        // Which functions are spec-bound comes from the report; a call
        // site is its caller's.
        let report = DischargeReport {
            spec_bound: ["port__f".to_string()].into_iter().collect(),
            ..Default::default()
        };
        assert!(is_spec_bound(&report, &cases[0]));
        assert!(is_spec_bound(&report, &cases[cases.len() - 1]));
        assert!(!is_spec_bound(
            &report,
            &ob("main", ObligationKind::Overflow, model())
        ));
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
        let strict = unproven(&report, &VerifyPolicy::at(VerifyLevel::V3));
        assert_eq!(strict.len(), 2, "runtime ensures + unknown call site");
        let lenient = unproven(
            &report,
            &VerifyPolicy {
                allow_unknown: true,
                ..VerifyPolicy::at(VerifyLevel::V3)
            },
        );
        assert_eq!(lenient.len(), 1, "allow_unknown accepts the unknown");
        assert_eq!(lenient[0].kind, ObligationKind::Ensures);
        assert!(gate(&report, &VerifyPolicy::at(VerifyLevel::V3), "", true).is_err());
    }

    /// RFC 0014: at V3 a safety check or a prelude call site that is not
    /// proven blocks, unless `allow_runtime_checks` accepts it, and then
    /// it is listed in the verdict.
    #[test]
    fn v3_blocks_runtime_traps_unless_allowed() {
        let mut prelude_call = ob(
            "main::call0->vec__get_i32",
            ObligationKind::CallSite,
            runtime(),
        );
        prelude_call.prelude_callee = true;
        let mut proven_call = prelude_call.clone();
        proven_call.status = Status::Proven { tier: Tier::Smt };
        let report = DischargeReport {
            obligations: vec![prelude_call, proven_call],
            checks: vec![
                ob("f", ObligationKind::DivByZero, runtime()),
                ob(
                    "f",
                    ObligationKind::Overflow,
                    Status::Proven { tier: Tier::Smt },
                ),
                ob("f", ObligationKind::Bounds, unknown()),
            ],
            ..Default::default()
        };
        let strict = VerifyPolicy::at(VerifyLevel::V3);
        let kinds: Vec<ObligationKind> =
            unproven(&report, &strict).iter().map(|o| o.kind).collect();
        assert_eq!(
            kinds,
            vec![
                ObligationKind::CallSite,
                ObligationKind::DivByZero,
                ObligationKind::Bounds
            ]
        );
        assert!(gate(&report, &strict, "", true).is_err());
        let v = verdict_json(&report, VerifyLevel::V3, "test", &strict);
        assert_eq!(v["passes"], false);
        assert!(v.get("runtime_checks_allowed").is_none());

        let allow = VerifyPolicy {
            allow_runtime_checks: true,
            ..strict
        };
        assert!(unproven(&report, &allow).is_empty());
        assert_eq!(
            allowed_runtime_checks(&report, VerifyLevel::V3, &allow).len(),
            3
        );
        let v = verdict_json(&report, VerifyLevel::V3, "test", &allow);
        assert_eq!(v["passes"], true);
        assert_eq!(v["allow_runtime_checks"], true);
        assert_eq!(
            v["runtime_checks_allowed"].as_array().map(Vec::len),
            Some(3)
        );

        // A disproved prelude call is a contract violation: never allowed.
        let mut bad = ob(
            "main::call1->vec__get_i32",
            ObligationKind::CallSite,
            Status::Disproved {
                reason: String::new(),
                model: Default::default(),
            },
        );
        bad.prelude_callee = true;
        let report = DischargeReport {
            obligations: vec![bad],
            ..Default::default()
        };
        assert_eq!(unproven(&report, &allow).len(), 1);
    }

    #[test]
    fn residual_traps_block_unless_allowed() {
        let report = DischargeReport {
            residual: vec![ResidualTrap {
                function: "main".to_string(),
                level: VerifyLevel::V3,
                span: 0..0,
                traps: vec!["fc_trap".to_string()],
                reason: "test".to_string(),
            }],
            ..Default::default()
        };
        let strict = VerifyPolicy::at(VerifyLevel::V3);
        assert!(residual_gate(&report, &strict, "").is_err());
        let v = verdict_json(&report, VerifyLevel::V3, "test", &strict);
        assert_eq!(v["passes"], false);
        let allow = VerifyPolicy {
            allow_runtime_checks: true,
            ..strict
        };
        assert!(residual_gate(&report, &allow, "").is_ok());
        let v = verdict_json(&report, VerifyLevel::V3, "test", &allow);
        assert_eq!(v["passes"], true);
        assert_eq!(v["runtime_checks_allowed"][0]["kind"], "residual_trap");
    }

    #[test]
    fn gate_ignores_obligations_below_v3() {
        let mut o = ob("f", ObligationKind::Ensures, runtime());
        o.level = VerifyLevel::V2;
        let report = DischargeReport {
            obligations: vec![o],
            ..Default::default()
        };
        assert!(unproven(&report, &VerifyPolicy::default()).is_empty());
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
