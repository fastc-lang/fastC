//! `fastc prove` / `fastc obligations`: proof obligations as an API.
//!
//! Both commands run the normal compile pipeline with contract discharge
//! switched on and return the `DischargeReport`; they differ only in
//! defaults and filtering. The CLI and the MCP server share this module
//! so agents get identical answers from either.

use std::path::{Path, PathBuf};

use crate::P10Config;
use crate::diag::CompileError;
use crate::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use crate::verify::{VerifyLevel, VerifyPolicy};

/// What to prove and how.
#[derive(Debug, Clone)]
pub struct ProveRequest {
    /// Run the Z3 tier (needs `z3` on PATH). The syntactic tier always runs.
    pub smt: bool,
    /// Per-obligation Z3 budget.
    pub budget_ms: u64,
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
            budget_ms: 500,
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
    Some(dirs::cache_dir()?.join("fastc").join("proofs"))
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
    let dir = Path::new(filename)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let config = crate::deps::Manifest::find(dir)
        .and_then(|m| crate::deps::Manifest::load(&m).ok())
        .map(|m| m.verification)
        .unwrap_or_default();
    config.policy(false, level)
}

/// Run discharge over `source` and apply the request's filters.
pub fn prove_source(
    source: &str,
    filename: &str,
    req: &ProveRequest,
) -> Result<DischargeReport, CompileError> {
    let cache_root = req.cache_root.clone();
    let cfg = DischargeConfig {
        enable: req.smt,
        syntactic: true,
        smt_budget_ms: req.budget_ms,
        cache_root,
    };
    let policy = policy_for(filename, req.level);
    let (_c, _h, mut report) =
        crate::compile_with_policy(source, filename, P10Config::standard(), &cfg, &policy)?;
    report.obligations.retain(|o| {
        // Call-site obligations (`caller::callN->callee`) belong to the caller.
        let owner = crate::verify::owner(o);
        // Accept `account::withdraw` as well as the mangled
        // `account__withdraw` the report uses.
        req.function
            .as_deref()
            .is_none_or(|f| owner == f || owner == f.replace("::", "__"))
            && (!req.unresolved_only || !matches!(o.status, Status::Proven { .. }))
            && !(req.hide_entry_checks
                && o.kind == ObligationKind::Requires
                && matches!(o.status, Status::Runtime { .. }))
    });
    report.checks.retain(|o| {
        req.function
            .as_deref()
            .is_none_or(|f| o.function == f || o.function == f.replace("::", "__"))
            && (!req.unresolved_only || !matches!(o.status, Status::Proven { .. }))
    });
    Ok(report)
}

/// One line per obligation plus a summary, for humans.
pub fn render_text(report: &DischargeReport) -> String {
    let mut out = String::new();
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
            Status::Runtime { .. } => "runtime check".to_string(),
            Status::Unknown { .. } => "unknown (runtime check)".to_string(),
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
        // V2 is the default and needs no marker. At V0 nothing is checked;
        // at V1 even proven clauses keep their check.
        match (o.level, report.keeps_check(o)) {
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
    out.push_str(&format!(
        "{} obligations: {} proven ({} syntactic, {} interval, {} smt), {} runtime, {} unknown, \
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
            "{} safety checks (overflow, division, bounds): {} removed as proven, {} kept\n",
            report.checks.len(),
            removed,
            kept
        ));
    }
    out
}

/// A function name as the reader wrote it: `account::withdraw` for the
/// mangled `account__withdraw` the report keys on (#44). A call-site
/// obligation's `caller::call0->callee` is rewritten on both sides.
/// Leading underscores (`__lambda_0`) are kept.
pub fn display_name(mangled: &str) -> String {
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
        assert_eq!(display_name("__lambda_0"), "__lambda_0");
        assert_eq!(
            display_name("main::call0->account__withdraw"),
            "main::call0->account::withdraw"
        );
        assert_eq!(display_name("snake_case_fn"), "snake_case_fn");
    }
}
