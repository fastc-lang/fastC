//! `fastc prove` / `fastc obligations`: proof obligations as an API.
//!
//! Both commands run the normal compile pipeline with contract discharge
//! switched on and return the `DischargeReport`; they differ only in
//! defaults and filtering. The CLI and the MCP server share this module
//! so agents get identical answers from either.

use std::path::{Path, PathBuf};

use crate::P10Config;
use crate::diag::CompileError;
use crate::discharge::{
    ContractObligation, DischargeConfig, DischargeReport, ObligationKind, Status, Tier,
};
use crate::verify::{ProveBudget, VerifyLevel, VerifyPolicy};

/// What to prove and how.
#[derive(Debug, Clone)]
pub struct ProveRequest {
    /// Run the Z3 tier (needs `z3` on PATH). The syntactic tier always runs.
    pub smt: bool,
    /// Solver bounds set by the caller (`--prove-rlimit`,
    /// `--prove-timeout-ms`); unset ones come from the project's
    /// `[verification]`, then the defaults. See [`budget_for`].
    pub budget: ProveBudget,
    /// Keep only obligations owned by this function (call-site obligations
    /// match on their caller).
    pub function: Option<String>,
    /// Keep only obligations that are not proven.
    pub unresolved_only: bool,
    /// Leave out `@requires` clauses whose only status is "checked at
    /// runtime on entry": callers are held to them by their call-site
    /// obligations, which stay listed (#44).
    pub hide_entry_checks: bool,
    /// Verification level (`--level`). `None` uses the project's
    /// `[verification] default`, or V2 outside a project.
    pub level: Option<VerifyLevel>,
    /// Directory holding the on-disk proof caches (`.fastc/cache/`).
    /// `None` skips them; [`cache_root_for`] gives the usual root.
    pub cache_root: Option<PathBuf>,
}

impl Default for ProveRequest {
    fn default() -> Self {
        Self {
            smt: true,
            budget: ProveBudget::default(),
            function: None,
            unresolved_only: false,
            hide_entry_checks: false,
            level: None,
            cache_root: None,
        }
    }
}

/// The root of the on-disk proof caches (`<root>/.fastc/cache/`) for a
/// source file: the directory of the enclosing project's `fastc.toml`,
/// or, for a file outside any project, `fastc/proofs` in the user cache
/// directory (`$XDG_CACHE_HOME`, `~/.cache`, `~/Library/Caches`). Never
/// the file's own directory, which left an untracked `.fastc/` next to
/// every proved file (issue #128). `None` (no cache) when there is no
/// user cache directory. The caches are content-addressed, so files and
/// projects sharing a root can't see each other's stale entries.
pub fn cache_root_for(path: &Path) -> Option<PathBuf> {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = abs.parent().unwrap_or(Path::new("."));
    if let Some(root) =
        crate::deps::Manifest::find(dir).and_then(|m| m.parent().map(Path::to_path_buf))
    {
        return Some(root);
    }
    Some(crate::cache_admin::user_cache()?.join("proofs"))
}

/// Resolve the file to prove: an explicit path, or the project's
/// `src/main.fc` / `src/lib.fc` when run inside a project.
pub fn resolve_input(input: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = input {
        return Some(p.to_path_buf());
    }
    let manifest = crate::deps::Manifest::find(Path::new("."))?;
    let root = manifest.parent()?.to_path_buf();
    ["src/main.fc", "src/lib.fc"]
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.exists())
}

/// The policy `fastc prove` runs at for `filename`: `level` if given,
/// else the enclosing project's `[verification] default` (V2 outside a
/// project). `allow_unknown` always comes from the manifest. A manifest
/// that fails to load is reported by `fastc build`; here it means defaults.
pub fn policy_for(filename: &str, level: Option<VerifyLevel>) -> VerifyPolicy {
    verification_for(filename)
        .unwrap_or_default()
        .policy(false, level)
}

/// The `[verification]` table of the project enclosing `filename`, or
/// `None` outside a project (or when its manifest fails to load).
pub fn verification_for(filename: &str) -> Option<crate::deps::VerificationConfig> {
    let dir = Path::new(filename)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    crate::deps::Manifest::find(dir)
        .and_then(|m| crate::deps::Manifest::load(&m).ok())
        .map(|m| m.verification)
}

/// The solver bounds for `filename`: `overrides` (the command line), then
/// the enclosing project's `[verification] prove_rlimit` /
/// `prove_timeout_ms`. Call [`ProveBudget::rlimit`] and
/// [`ProveBudget::timeout_ms`] on the result for the effective values.
pub fn budget_for(filename: &str, overrides: ProveBudget) -> ProveBudget {
    overrides.or(verification_for(filename)
        .map(|v| v.budget())
        .unwrap_or_default())
}

/// The misleading-contract lints (#182) of `source` that need no solver
/// (`MC002` for unsigned `>= 0`, `MC003`, `MC004`, `MC005`), for `fastc
/// check`, which stays fast. `fastc prove` runs them all.
pub fn syntactic_lints(
    source: &str,
    filename: &str,
) -> Result<Vec<crate::discharge::Lint>, CompileError> {
    let cfg = DischargeConfig {
        enable: false,
        syntactic: true,
        ..DischargeConfig::default()
    };
    let policy = VerifyPolicy::at(VerifyLevel::V1);
    let report = crate::verify_with_policy(source, filename, P10Config::standard(), &cfg, &policy)?;
    Ok(report.lints)
}

/// Does the project enclosing `filename` set `[lints]
/// misleading_contracts = "deny"` (#182)? Outside a project, or when the
/// manifest fails to load, the lints only warn.
pub fn lints_deny_for(filename: &str) -> bool {
    let dir = Path::new(filename)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    crate::deps::Manifest::find(dir)
        .and_then(|m| crate::deps::Manifest::load(&m).ok())
        .is_some_and(|m| m.lints.misleading_contracts == crate::specgate::GateMode::Deny)
}

/// Where the level a file is checked at comes from: `--level` (or the MCP
/// `level` argument) when given, else the enclosing project's
/// `[verification] default`, else the V2 default outside a project. For
/// the `level_source` field of a verdict, and the review manifest.
pub fn level_source(filename: &str, level: Option<VerifyLevel>) -> &'static str {
    if level.is_some() {
        "argument"
    } else if verification_for(filename).is_some() {
        "fastc.toml [verification] default"
    } else {
        "built-in default, no fastc.toml"
    }
}

/// `report.to_json()` with a top-level `"verdict"` object
/// ([`crate::verify::verdict_json`]) for `filename` at `level` (`None`:
/// the project's level). The verdict covers the obligations in `report`,
/// so after a `function` filter it covers only that function. A top-level
/// `guarantees` object ([`crate::guarantees`]) says what the verdict
/// gives a reader.
pub fn report_json_with_verdict(
    report: &DischargeReport,
    filename: &str,
    level: Option<VerifyLevel>,
) -> String {
    let policy = policy_for(filename, level);
    crate::guarantees::with_guarantees_json(
        &report_json_at(report, &policy, level_source(filename, level)),
        report,
        &policy,
    )
}

/// [`report_json_with_verdict`] for an explicit policy: `report.to_json()`
/// with the `"verdict"` of a build at `policy`, whose level came from
/// `source`. `fastc build --bundle` (#184) uses it.
pub fn report_json_at(report: &DischargeReport, policy: &VerifyPolicy, source: &str) -> String {
    let verdict = crate::verify::verdict_json(report, policy.level, source, policy);
    let json = report.to_json();
    let body = json.trim_end();
    let body = body.strip_suffix('}').unwrap_or(body).trim_end();
    let verdict = serde_json::to_string_pretty(&verdict)
        .unwrap_or_default()
        .replace('\n', "\n  ");
    format!("{},\n  \"verdict\": {}\n}}\n", body, verdict)
}

/// `json` (a report from [`DischargeReport::to_json`]) with top-level
/// `assumptions` and `trusted` members (#183) for a build at `policy`:
/// `fastc compile --discharge-output` writes this as `discharge.json`.
pub fn with_assumptions_json(
    json: &str,
    report: &DischargeReport,
    policy: &VerifyPolicy,
) -> String {
    let body = json.trim_end();
    let body = body.strip_suffix('}').unwrap_or(body).trim_end();
    let ledger = crate::assumptions::ledger(report, policy.level, policy);
    let pretty = |v: &serde_json::Value| {
        serde_json::to_string_pretty(v)
            .unwrap_or_default()
            .replace('\n', "\n  ")
    };
    format!(
        "{},\n  \"assumptions\": {},\n  \"trusted\": {}\n}}\n",
        body,
        pretty(&crate::assumptions::ledger_json(&ledger)),
        pretty(&crate::assumptions::trusted_json(report))
    )
}

/// `json` (a report from [`report_json_with_verdict`]) with a `solver`
/// member saying which Z3 the SMT tier used ([`solver_json`]). `fastc
/// prove --output-format json` prints this; the MCP tool, whose output
/// must not depend on the machine, does not. When the report already
/// names a solver mode other than `z3` (#90), its `solver` object is
/// folded into this one, so the key appears once.
pub fn with_solver_json(json: &str) -> String {
    let mut solver = solver_json();
    let mut kept = Vec::new();
    for line in json.trim_end().lines() {
        if let Some(obj) = line.strip_prefix("  \"solver\": ") {
            if let Ok(serde_json::Value::Object(fields)) =
                serde_json::from_str::<serde_json::Value>(obj.trim_end_matches(','))
            {
                for (k, v) in fields {
                    // `version` already names Z3.
                    match k.as_str() {
                        "z3" => {}
                        "cvc5" => solver["cvc5_version"] = v,
                        _ => solver[k] = v,
                    }
                }
            }
            continue;
        }
        kept.push(line);
    }
    if solver.get("mode").is_some() {
        let cvc5 = crate::discharge::SmtBackend::detect();
        solver["cvc5"] = cvc5.cvc5_path().map(|p| p.display().to_string()).into();
    }
    let body = kept.join("\n");
    let body = body.strip_suffix('}').unwrap_or(&body).trim_end();
    let solver = serde_json::to_string_pretty(&solver)
        .unwrap_or_default()
        .replace('\n', "\n  ");
    format!("{},\n  \"solver\": {}\n}}\n", body, solver)
}

/// Changes are observational. They do not replace the build's verdict.
#[derive(serde::Serialize)]
pub struct Brittleness<'a> {
    pub runs: u32,
    pub checked: usize,
    pub changes: Vec<VerdictChange<'a>>,
}

#[derive(serde::Serialize)]
pub struct VerdictChange<'a> {
    pub id: &'a str,
    pub function: &'a str,
    pub baseline: &'static str,
    pub observed: &'static str,
    pub seed: u32,
    pub rlimit: u64,
    pub ceiling: u64,
}

pub fn brittleness(report: &DischargeReport, budget: ProveBudget, runs: u32) -> Brittleness<'_> {
    let backend = crate::discharge::SmtBackend::detect_for(budget.solver());
    let mut result = Brittleness {
        runs,
        checked: 0,
        changes: Vec::new(),
    };
    for ob in report.obligations.iter().chain(&report.checks) {
        let Ok(query) = &ob.vc else { continue };
        if ob.solvers.is_empty() {
            continue;
        }
        // A model for a precondition or safety check keeps it at runtime.
        // Compare the SMT answer even where that policy hides the model.
        let baseline = match ob.status {
            _ if ob.status.is_disagreement() => "error",
            Status::Proven { .. } => "unsat",
            Status::Unknown {
                timed_out: true, ..
            } => "timed_out",
            Status::Unknown { .. } => "unknown",
            _ if ob.solvers.iter().any(|(_, word)| word == "sat") => "sat",
            _ => "error",
        };
        result.checked += 1;
        for i in 1..=runs {
            // Multiplication by an odd constant permutes the seed space.
            // Keep the configured ceiling and base as hard upper bounds.
            let seed = i.wrapping_mul(0x9e37_79b9);
            let percent = 75 + u64::from(seed % 25);
            let scale = |n: u64| ((u128::from(n) * u128::from(percent) / 100) as u64).max(1);
            let rlimit = scale(budget.rlimit());
            let ceiling = scale(budget.rlimit_max());
            let observed = backend
                .clone()
                .with_rlimit(rlimit)
                .with_rlimit_max(Some(ceiling))
                .replay(query, budget.timeout_ms(), seed);
            if observed != baseline {
                result.changes.push(VerdictChange {
                    id: &ob.id,
                    function: &ob.function,
                    baseline,
                    observed,
                    seed,
                    rlimit,
                    ceiling,
                });
            }
        }
    }
    result
}

pub const NO_Z3_WARNING: &str =
    "warning: z3 not found on PATH. SMT proofs skipped. Install z3 or set FASTC_Z3 to its path.";

/// Which Z3 the SMT tier uses (#92), so a missing solver is never
/// silent: `{"z3": path or null, "version": "Z3 version ..." or null}`.
/// [`with_solver_json`] adds the mode and cvc5 outside the default.
pub fn solver_json() -> serde_json::Value {
    let z3 = crate::discharge::SmtBackend::detect();
    serde_json::json!({
        "z3": z3.path().map(|p| p.display().to_string()),
        "version": z3.version(),
    })
}

/// Proven suggestions (#285) for a file that fails V3: the clauses that
/// each unblock something when added ([`crate::adopt::suggest`]). Empty
/// unless the file is checked at V3 (by level or `@verify(V3)`) and
/// something blocks it, or when only one function was asked for. At most
/// `trials` candidates are proven.
pub fn suggestions(
    source: &str,
    filename: &str,
    req: &ProveRequest,
    report: &DischargeReport,
    trials: usize,
) -> Vec<crate::adopt::Suggestion> {
    if req.function.is_some() || trials == 0 {
        return Vec::new();
    }
    let policy = policy_for(filename, req.level);
    if policy.level != VerifyLevel::V3 && !crate::verify::any_v3(report) {
        return Vec::new();
    }
    let cfg = discharge_config(filename, req);
    crate::adopt::suggest(
        source,
        filename,
        report,
        &cfg,
        &policy,
        crate::adopt::Limits { trials },
    )
}

/// `json` (a report from [`report_json_with_verdict`]) with a
/// `suggestions` member (#285), when there are any.
pub fn with_suggestions_json(json: &str, suggestions: &[crate::adopt::Suggestion]) -> String {
    if suggestions.is_empty() {
        return json.to_string();
    }
    let body = json.trim_end();
    let body = body.strip_suffix('}').unwrap_or(body).trim_end();
    let items: Vec<serde_json::Value> = suggestions.iter().map(|s| s.to_json()).collect();
    let text = serde_json::to_string_pretty(&items)
        .unwrap_or_default()
        .replace('\n', "\n  ");
    format!("{},\n  \"suggestions\": {}\n}}\n", body, text)
}

/// The discharge settings of a [`ProveRequest`] for `filename`.
pub fn discharge_config(filename: &str, req: &ProveRequest) -> DischargeConfig {
    let mut cfg = DischargeConfig {
        enable: req.smt,
        syntactic: true,
        cache_root: req.cache_root.clone(),
        lint_smt: true,
        ..DischargeConfig::default()
    };
    budget_for(filename, req.budget).apply(&mut cfg);
    cfg
}

/// Run discharge over `source` and apply the request's filters.
pub fn prove_source(
    source: &str,
    filename: &str,
    req: &ProveRequest,
) -> Result<DischargeReport, CompileError> {
    let cfg = discharge_config(filename, req);
    let policy = policy_for(filename, req.level);
    let mut report =
        crate::verify_with_policy(source, filename, P10Config::standard(), &cfg, &policy)?;
    let removed = &report.entry_checks_removed;
    report.obligations.retain(|o| {
        // Call-site obligations (`caller::callN->callee`) belong to the caller.
        let owner = crate::verify::owner(o);
        // Accept `account::withdraw` as well as the mangled
        // `account__withdraw` the report uses.
        req.function
            .as_deref()
            .is_none_or(|f| owner == f || owner == f.replace("::", "__"))
            && (!req.unresolved_only || !matches!(o.status, Status::Proven { .. }))
            && !(req.unresolved_only
                && o.kind == ObligationKind::Requires
                && removed.contains(&(o.function.clone(), o.index)))
            && !(req.hide_entry_checks
                && o.kind == ObligationKind::Requires
                && matches!(o.status, Status::Runtime { .. }))
    });
    report.lints.retain(|l| {
        req.function
            .as_deref()
            .is_none_or(|f| l.function == f || l.function.replace("::", "__") == f)
    });
    let mine = |name: &str| {
        req.function
            .as_deref()
            .is_none_or(|f| name == f || name == f.replace("::", "__"))
    };
    report.examples.retain(|e| mine(&e.function));
    report.panics.retain(|p| mine(&p.function));
    report.alloc.retain(|a| mine(&a.function));
    report.termination.retain(|o| {
        mine(&o.function) && (!req.unresolved_only || !matches!(o.status, Status::Proven { .. }))
    });
    report.terminates.retain(|v| mine(&v.function));
    // The assumptions ledger (#183) of the selected function only.
    report
        .trust
        .functions
        .retain(|name, _| mine(name) || mine(&name.replace("::", "__")));
    report.stubs.retain(|name, _| mine(name));
    report.checks.retain(|o| {
        req.function
            .as_deref()
            .is_none_or(|f| o.function == f || o.function == f.replace("::", "__"))
            && (!req.unresolved_only || !matches!(o.status, Status::Proven { .. }))
    });
    Ok(report)
}

/// How many of `obs` each tier closed, and what was left: `(label,
/// count)` in a fixed order (`syntactic`, `interval`, `smt`, `runtime`,
/// `unknown`, `disproved`).
pub fn tier_shares(obs: &[ContractObligation]) -> [(&'static str, usize); 6] {
    let count = |f: &dyn Fn(&Status) -> bool| obs.iter().filter(|o| f(&o.status)).count();
    let tier = |t: Tier| count(&|s| matches!(s, Status::Proven { tier } if *tier == t));
    [
        ("syntactic", tier(Tier::Syntactic)),
        ("interval", tier(Tier::Interval)),
        ("smt", tier(Tier::Smt)),
        ("runtime", count(&|s| matches!(s, Status::Runtime { .. }))),
        ("unknown", count(&|s| matches!(s, Status::Unknown { .. }))),
        (
            "disproved",
            count(&|s| matches!(s, Status::Disproved { .. })),
        ),
    ]
}

fn report_shares(
    report: &DischargeReport,
    obs: &[ContractObligation],
) -> Vec<(&'static str, usize)> {
    let mut shares = tier_shares(obs).to_vec();
    let entries = obs
        .iter()
        .filter(|o| {
            o.kind == ObligationKind::Requires && report.entry_check_removed(&o.function, o.index)
        })
        .count();
    if entries > 0 {
        for (label, n) in &mut shares {
            if *label == "runtime" {
                *n -= entries;
            }
        }
        shares.push(("proven_at_call_sites", entries));
    }
    shares
}

/// `fastc obligations --stats`: the share of obligations, and of safety
/// checks (#63, #88), each tier closed (#94), for humans.
pub fn render_stats(report: &DischargeReport) -> String {
    let mut out = String::new();
    for (what, obs) in [
        ("obligations", &report.obligations),
        ("safety checks", &report.checks),
    ] {
        if what == "safety checks" && obs.is_empty() {
            continue;
        }
        let total = obs.len();
        out.push_str(&format!("{} {}\n", total, what));
        for (label, n) in report_shares(report, obs) {
            let pct = if total == 0 {
                0.0
            } else {
                100.0 * n as f64 / total as f64
            };
            out.push_str(&format!("  {:<10} {:>6}  {:>5.1}%\n", label, n, pct));
        }
    }
    out
}

/// `fastc obligations --stats --output-format json`:
/// `{"total": N, "syntactic": n, "interval": n, "smt": n, "runtime": n,
/// "unknown": n, "disproved": n, "checks": {"total": N, ...}}`, where
/// `checks` counts the safety checks the same way.
pub fn stats_json(report: &DischargeReport) -> String {
    let fields = |obs: &[ContractObligation]| {
        let mut f = vec![format!("\"total\": {}", obs.len())];
        for (label, n) in report_shares(report, obs) {
            f.push(format!("\"{}\": {}", label, n));
        }
        f
    };
    let mut top = fields(&report.obligations);
    top.push(format!(
        "\"checks\": {{{}}}",
        fields(&report.checks).join(", ")
    ));
    format!("{{{}}}\n", top.join(", "))
}

/// One line per obligation plus a summary, for humans.
pub fn render_text(report: &DischargeReport) -> String {
    let mut out = String::new();
    let index = crate::discharge::ReportIndex::new(report);
    for o in &report.obligations {
        let kind = o.kind.as_str();
        let mut status = match &o.status {
            Status::Proven { tier } => format!("proven ({})", tier.as_str()),
            // #87: proven at every call site, and only called directly.
            Status::Runtime { .. }
                if o.kind == ObligationKind::Requires
                    && report.entry_check_removed(&o.function, o.index) =>
            {
                "proven at every call site (entry check removed)".to_string()
            }
            Status::Runtime { reason } if reason.starts_with(crate::discharge::CAST_RANGE) => {
                format!("runtime check ({reason})")
            }
            Status::Runtime { .. } => "runtime check".to_string(),
            Status::Unknown {
                timed_out: true, ..
            } => "unknown: solver timed out (machine load?), runtime check".to_string(),
            // #386: Z3's model ignored a `@requires` it can't encode.
            Status::Unknown { .. } if o.status.is_unencoded_assumption() => {
                let missing: Vec<String> =
                    report.unencoded_for(o).iter().map(|u| u.label()).collect();
                format!("unknown: {}, runtime check", missing.join(", "))
            }
            Status::Unknown { .. } => "unknown (runtime check)".to_string(),
            Status::Disproved { reason, model }
                if reason.starts_with(crate::discharge::CAST_RANGE) =>
            {
                crate::verify::cast_failure_description(reason, model)
            }
            Status::Disproved { model, .. } => {
                let mut cx: Vec<String> =
                    model.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
                if cx.is_empty() {
                    cx.push("(every execution reaching it)".to_string());
                }
                match &o.suggestion {
                    Some(s) => format!(
                        "DISPROVED: {}  (suggest @requires({}))",
                        cx.join(" "),
                        crate::fmt::expr_to_source(s)
                    ),
                    None => format!("DISPROVED: {}", cx.join(" ")),
                }
            }
        };
        // Adaptive effort: the obligation needed more than the limit.
        if let Some(e) = o.effort {
            status.push_str(&format!(
                "  [effort {}x: rlimit {}]",
                e.rlimit / e.base.max(1),
                e.rlimit
            ));
        }
        // V2 is the default and needs no marker. At V0 nothing is checked;
        // at V1 even proven clauses keep their check.
        match (o.level, index.keeps_check(report, o)) {
            // Refinement checks are kept at every level.
            (VerifyLevel::V0, Some(_)) if o.kind != ObligationKind::Refinement => {
                status.push_str("  [V0: unchecked]")
            }
            (VerifyLevel::V1, Some(true)) if matches!(o.status, Status::Proven { .. }) => {
                status.push_str("  [V1: check kept]")
            }
            (VerifyLevel::V2, _) => {}
            (level, _) => status.push_str(&format!("  [{}]", level)),
        }
        out.push_str(&format!(
            "{}  {:<28} {:<9} {:<32} {}\n",
            o.id,
            display_name(&o.function),
            kind,
            crate::fmt::expr_to_source(&o.expr),
            status
        ));
    }
    let [syn, int, smt] = report.tier_counts();
    let entries = report.removed_entry_count();
    let by_call = if entries == 0 {
        String::new()
    } else {
        format!(", {entries} proven at call sites")
    };
    out.push_str(&format!(
        "{} obligations: {} proven ({} syntactic, {} interval, {} smt){by_call}, {} runtime, {} unknown, \
         {} disproved\n",
        report.obligations.len(),
        report.proven_count(),
        syn,
        int,
        smt,
        report.runtime_count(),
        report.unknown_count(),
        report.disproved_count()
    ));
    if !report.checks.is_empty() {
        let (removed, kept) = report.check_counts();
        out.push_str(&format!(
            "{} safety checks (overflow, division, bounds, shifts): {} removed as proven, {} kept\n",
            report.checks.len(),
            removed,
            kept
        ));
    }
    for l in &report.lints {
        out.push_str(&l.render());
        out.push('\n');
    }
    for p in &report.panics {
        if p.proven {
            out.push_str(&format!(
                "@panics(never) {}: proven (no reachable trap){}\n",
                display_name(&p.function),
                if p.assumes.is_empty() {
                    String::new()
                } else {
                    format!("; assumes {}", p.assumes.join(", "))
                }
            ));
        } else if p.deferred() {
            // #268: waits for a `@stub`; blocks nothing below V3.
            out.push_str(&format!(
                "@panics(never) {}: deferred (a @stub is not implemented yet)\n",
                display_name(&p.function)
            ));
            for b in &p.blocking {
                out.push_str(&format!("  {}\n", b.describe()));
            }
        } else {
            out.push_str(&format!(
                "@panics(never) {}: NOT proven, {} trap site(s) may be reachable\n",
                display_name(&p.function),
                p.blocking.len()
            ));
            for b in &p.blocking {
                out.push_str(&format!("  {}\n", b.describe()));
            }
        }
    }
    for e in &report.examples {
        out.push_str(&format!("{} {}\n", display_name(&e.function), e.describe()));
    }
    // `@alloc(..)` claims (#295).
    out.push_str(&crate::alloc_check::render_text(&report.alloc));
    // Termination (#294): each function with a loop or recursion, or a
    // `@terminates` claim, and what keeps the unproven ones back.
    out.push_str(&crate::termination::render_text(&report.terminates));
    for o in report
        .termination
        .iter()
        .filter(|o| matches!(o.status, Status::Disproved { .. }))
    {
        out.push_str(&format!("  {}\n", crate::verify::describe(o)));
    }
    out
}

/// A function name as the reader wrote it: `account::withdraw` for the
/// mangled `account__withdraw` the report keys on (#44). A call-site
/// obligation's `caller::call0->callee` is rewritten on both sides.
/// Leading underscores (`__lambda_0`) are kept.
pub fn display_name(mangled: &str) -> String {
    if let Some((caller, callee)) = mangled.split_once("->") {
        return format!("{}->{}", display_name(caller), display_name(callee));
    }
    if let Some(method) = mangled.strip_prefix("vec__")
        && let Some((name, ty)) = method.rsplit_once('_')
        && matches!(
            ty,
            "i8" | "i16"
                | "i32"
                | "i64"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "usize"
                | "bool"
                | "f32"
                | "f64"
        )
    {
        return format!("vec::{name}[{ty}]");
    }
    let mut out = String::with_capacity(mangled.len());
    let chars: Vec<char> = mangled.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let sep = chars[i] == '_'
            && chars.get(i + 1) == Some(&'_')
            && i > 0
            && chars[i - 1] != '_'
            && chars[i - 1] != ':'
            && chars[i - 1] != '>'
            && chars.get(i + 2).is_some_and(|c| *c != '_');
        if sep {
            out.push_str("::");
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod display_tests {
    use super::display_name;

    #[test]
    fn unmangles_module_paths() {
        assert_eq!(display_name("account__withdraw"), "account::withdraw");
        assert_eq!(display_name("a__b__c"), "a::b::c");
        assert_eq!(display_name("main"), "main");
        assert_eq!(
            display_name("inventory__apply::call0->vec__get_i32"),
            "inventory::apply::call0->vec::get[i32]"
        );
        assert_eq!(display_name("__lambda_0"), "__lambda_0");
        assert_eq!(
            display_name("main::call0->account__withdraw"),
            "main::call0->account::withdraw"
        );
        assert_eq!(display_name("snake_case_fn"), "snake_case_fn");
    }
}
