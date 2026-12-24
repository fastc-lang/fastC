//! What a verdict guarantees, in the terms a reader acts on (since 1.6).
//!
//! `fastc prove` and `fastc verify` end their text output with a short
//! "What this run guarantees" summary, and their JSON carries the same
//! facts as a stable `guarantees` object (`fastc.guarantees.v1`): the
//! level, whether the code meets V3, which runtime checks proofs removed
//! (and so can't fire), which are kept (and can still abort the program),
//! `@panics(never)` and `@example` results, how many assumptions the
//! verdict rests on, and what no proof covers. Everything is derived from
//! the discharge report; the page at [`DOC_URL`] says what each line
//! means and does not mean.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::discharge::{DischargeReport, ObligationKind};
use crate::examples::ExampleStatus;
use crate::verify::{VerifyLevel, VerifyPolicy};

/// The schema tag of the `guarantees` object.
pub const SCHEMA: &str = "fastc.guarantees.v1";

/// The page that explains every line of the summary.
pub const DOC_URL: &str = "https://docs.fastc-lang.com/language/what-proofs-guarantee/";

/// What no fastC proof covers, whatever the verdict.
pub const NOT_COVERED: [&str; 6] = [
    "termination",
    "allocation failure",
    "stack depth",
    "FFI and unsafe code",
    "the trusted base (compiler, prelude, runtime, C compiler, solver)",
    "whether the contract says what you meant",
];

/// Runtime checks of one build, by what they guard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Checks {
    /// `@ensures`, `@assert`, `@invariant` and refinement checks.
    pub contract: usize,
    /// `@requires` checks on function entry.
    pub entry: usize,
    /// Signed overflow, division, shift and bounds checks.
    pub safety: usize,
}

impl Checks {
    pub fn total(self) -> usize {
        self.contract + self.entry + self.safety
    }

    fn to_json(self) -> Value {
        json!({
            "contract": self.contract,
            "entry": self.entry,
            "safety": self.safety,
            "total": self.total(),
        })
    }
}

/// The facts behind the summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guarantees {
    /// The level the verdict is for.
    pub level: VerifyLevel,
    /// Would a build at `level` pass verification?
    pub passes: bool,
    /// Would a build at V3 pass?
    pub meets_v3: bool,
    /// Goals proven, and in all: every obligation but a `@requires`
    /// (`@ensures`, `@assert`, `@invariant`, refinement flows, call sites).
    pub proven: usize,
    pub goals: usize,
    /// `@requires` clauses, and those whose entry check is removed because
    /// every call site proves them (or they always hold).
    pub requires: usize,
    pub requires_discharged: usize,
    /// Contract clauses with no check at all (functions at V0).
    pub unchecked: usize,
    /// Checks left out of the C because their obligation is proven.
    pub removed: Checks,
    /// Checks still in the C: each aborts the program when it fails.
    pub kept: Checks,
    /// `@panics(never)` functions proven trap-free, and not.
    pub panics_proven: usize,
    pub panics_not_proven: usize,
    /// `@example`s the contract entails, and the others.
    pub examples_entailed: usize,
    pub examples_other: usize,
    /// Unproven checks V3 accepts only because of `[verification]
    /// allow_runtime_checks` (RFC 0014).
    pub runtime_checks_allowed: usize,
    /// Entries of the assumptions ledger (#183).
    pub assumptions: usize,
    pub has_stack_bounds: bool,
}

/// Derive the summary from `report`, for a build under `policy`.
pub fn of(report: &DischargeReport, policy: &VerifyPolicy) -> Guarantees {
    let level = policy.level;
    let index = crate::discharge::ReportIndex::new(report);
    let mut removed = Checks::default();
    let mut kept = Checks::default();
    let mut unchecked = 0;
    // A loop invariant's entry and preservation obligations share one check.
    let mut invariants: HashSet<(&str, usize, usize)> = HashSet::new();
    let (mut proven, mut goals, mut requires) = (0, 0, 0);
    for o in &report.obligations {
        if o.kind == ObligationKind::Requires {
            requires += 1;
        } else {
            goals += 1;
            proven += usize::from(matches!(o.status, crate::discharge::Status::Proven { .. }));
        }
        let Some(keeps) = index.keeps_check(report, o) else {
            continue; // a call site owns no check
        };
        if o.kind.is_invariant() && !invariants.insert((&o.function, o.span.start, o.span.end)) {
            continue;
        }
        let contracts_checked = o.level.checks_contracts() || o.kind == ObligationKind::Refinement;
        let slot = |c: &mut Checks| {
            if o.kind == ObligationKind::Requires {
                c.entry += 1;
            } else {
                c.contract += 1;
            }
        };
        if keeps {
            slot(&mut kept);
        } else if !contracts_checked {
            unchecked += 1;
        } else {
            slot(&mut removed);
        }
    }
    for c in &report.checks {
        if c.keeps_runtime_check() == Some(false) {
            removed.safety += 1;
        } else {
            kept.safety += 1;
        }
    }
    // Exactly the verdict's rule (RFC 0014 included).
    let gate = |at: VerifyLevel| {
        crate::verify::verdict_json(report, at, "", policy)["passes"]
            .as_bool()
            .unwrap_or(false)
    };
    let allowed = crate::verify::allowed_runtime_checks(report, VerifyLevel::V3, policy).len();
    let panics_proven = report.panics.iter().filter(|p| p.proven).count();
    let examples_entailed = report
        .examples
        .iter()
        .filter(|e| e.status == ExampleStatus::Entailed)
        .count();
    Guarantees {
        has_stack_bounds: report.stack.values().any(|row| row.bytes.is_some()),
        level,
        passes: gate(level),
        meets_v3: gate(VerifyLevel::V3),
        proven,
        goals,
        requires,
        requires_discharged: removed.entry,
        unchecked,
        removed,
        kept,
        panics_proven,
        panics_not_proven: report.panics.len() - panics_proven,
        examples_entailed,
        examples_other: report.examples.len() - examples_entailed,
        runtime_checks_allowed: if policy.allow_runtime_checks {
            allowed
        } else {
            0
        },
        assumptions: crate::assumptions::ledger(report, level, policy).len(),
    }
}

impl Guarantees {
    /// The highest level the code meets: `V3`, else the build's level when
    /// it passes, else none.
    pub fn level_reached(&self) -> Option<VerifyLevel> {
        if self.meets_v3 {
            Some(VerifyLevel::V3)
        } else if self.passes {
            Some(self.level)
        } else {
            None
        }
    }

    /// The `guarantees` object of the JSON reports.
    pub fn to_json(&self) -> Value {
        json!({
            "schema": SCHEMA,
            "level": self.level.as_str(),
            "passes": self.passes,
            "meets_v3": self.meets_v3,
            "level_reached": self.level_reached().map(|l| l.as_str()),
            "contracts": {
                "proven": self.proven,
                "total": self.goals,
                "unchecked": self.unchecked,
            },
            "requires": {
                "total": self.requires,
                "proven_at_call_sites": self.requires_discharged,
            },
            "checks_removed": self.removed.to_json(),
            "runtime_checks_kept": self.kept.to_json(),
            "panics_never": {
                "proven": self.panics_proven,
                "not_proven": self.panics_not_proven,
            },
            "examples": {
                "entailed": self.examples_entailed,
                "not_entailed": self.examples_other,
            },
            "runtime_checks_allowed": self.runtime_checks_allowed,
            "assumptions": self.assumptions,
            "not_covered": NOT_COVERED.map(|item| {
                if self.has_stack_bounds && item == "stack depth" {
                    "available stack space and stack depth outside the reported bounds"
                } else { item }
            }),
            "doc": DOC_URL,
        })
    }
}

/// `json` (a JSON report object ending in `}`) with a top-level
/// `guarantees` member for `report` at `level`.
pub fn with_guarantees_json(json: &str, report: &DischargeReport, policy: &VerifyPolicy) -> String {
    let body = json.trim_end();
    let body = body.strip_suffix('}').unwrap_or(body).trim_end();
    let g = serde_json::to_string_pretty(&of(report, policy).to_json())
        .unwrap_or_default()
        .replace('\n', "\n  ");
    format!("{},\n  \"guarantees\": {}\n}}\n", body, g)
}

/// "3 contract, 1 entry, 10 safety", leaving out zeros.
fn parts(c: &Value) -> String {
    let n = |k: &str| c.get(k).and_then(Value::as_u64).unwrap_or(0);
    let out: Vec<String> = ["contract", "entry", "safety"]
        .into_iter()
        .filter(|k| n(k) > 0)
        .map(|k| format!("{} {}", n(k), k))
        .collect();
    out.join(", ")
}

/// The text summary, from a `guarantees` object ([`Guarantees::to_json`]).
/// `ledger_above`: the assumptions were printed just before it.
pub fn render_text(g: &Value, ledger_above: bool) -> String {
    let num = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);
    let at = |path: &[&str]| {
        let mut v = Some(g);
        for k in path {
            v = v.and_then(|x| x.get(*k));
        }
        v
    };
    let level = at(&["level"]).and_then(Value::as_str).unwrap_or("?");
    let passes = at(&["passes"]).and_then(Value::as_bool).unwrap_or(false);
    let meets_v3 = at(&["meets_v3"]).and_then(Value::as_bool).unwrap_or(false);
    let mut s = String::new();
    let verdict = match (passes, meets_v3, level) {
        (true, _, "V3") | (true, true, _) => format!("{level}, meets V3"),
        (true, false, _) => format!("{level}, does not meet V3"),
        (false, _, _) => format!("{level}, verification fails"),
    };
    s.push_str(&format!("What this run guarantees ({verdict}):\n"));
    let proven = num(at(&["contracts", "proven"]));
    let total = num(at(&["contracts", "total"]));
    let unchecked = num(at(&["contracts", "unchecked"]));
    if level == "V0" {
        s.push_str(&format!(
            "  - Contracts: not checked at V0 ({unchecked} clause(s) unchecked); only types, \
             capabilities and safety checks hold.\n"
        ));
    } else if total == 0 {
        s.push_str("  - Contracts: no goal to prove.\n");
    } else {
        s.push_str(&format!(
            "  - Contracts: {proven} of {total} goals proven; a proven @ensures holds on every \
             return, so callers may rely on it.\n"
        ));
    }
    let rq = num(at(&["requires", "proven_at_call_sites"]));
    if rq > 0 && level != "V0" {
        s.push_str(&format!(
            "  - @requires proven at every call site: {rq} (no caller passes bad input; \
             `fastc build` keeps the entry check, as it emits a C header).\n"
        ));
    }
    let mut removed = at(&["checks_removed"]).cloned().unwrap_or(Value::Null);
    if let Some(m) = removed.as_object_mut() {
        m.remove("entry");
    }
    if !parts(&removed).is_empty() {
        s.push_str(&format!(
            "  - Removed from the C as proven (can't fire): {}.\n",
            parts(&removed)
        ));
    }
    let mut kept = at(&["runtime_checks_kept"]).cloned().unwrap_or(Value::Null);
    if matches!(level, "V0" | "V1")
        && let Some(m) = kept.as_object_mut()
    {
        // Every safety check stays below V2; the next line says so.
        m.remove("safety");
    }
    if !parts(&kept).is_empty() {
        s.push_str(&format!(
            "  - Runtime checks left: {}; each aborts the program if it fails.\n",
            parts(&kept)
        ));
    } else if matches!(level, "V2" | "V3") {
        s.push_str("  - Runtime checks left: none in the bodies the verifier models.\n");
    }
    if matches!(level, "V0" | "V1") {
        s.push_str(&format!(
            "  - Safety checks (overflow, division, shift, bounds): all kept at {level}; nothing \
             is removed below V2.\n"
        ));
    }
    let allowed = num(at(&["runtime_checks_allowed"]));
    if allowed > 0 {
        s.push_str(&format!(
            "  - allow_runtime_checks: V3 accepts {allowed} unproven check(s) that may abort.\n"
        ));
    }
    let pp = num(at(&["panics_never", "proven"]));
    let pn = num(at(&["panics_never", "not_proven"]));
    if pp + pn > 0 {
        s.push_str(&format!(
            "  - @panics(never): {pp} proven trap-free for inputs meeting @requires, {pn} not.\n"
        ));
    }
    let ee = num(at(&["examples", "entailed"]));
    let en = num(at(&["examples", "not_entailed"]));
    if ee + en > 0 {
        s.push_str(&format!(
            "  - @example: {ee} entailed by the contract (it pins that result down), {en} not.\n"
        ));
    }
    let a = num(at(&["assumptions"]));
    let where_ = if ledger_above {
        "listed above"
    } else {
        "`fastc assumptions` lists them"
    };
    if a == 0 {
        s.push_str("  - Assumptions: none listed; the trusted base still applies.\n");
    } else {
        s.push_str(&format!(
            "  - Rests on {a} assumption(s) ({where_}) and the trusted base.\n"
        ));
    }
    s.push_str(&format!(
        "  - Never covered: {}.\n",
        g["not_covered"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|x| x.split(" (").next().unwrap_or(x))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    s.push_str(&format!("  See {DOC_URL}\n"));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_names_level_checks_and_limits() {
        let g = json!({
            "level": "V2", "passes": true, "meets_v3": false,
            "contracts": {"proven": 2, "total": 3, "unchecked": 0},
            "requires": {"total": 2, "proven_at_call_sites": 1},
            "checks_removed": {"contract": 1, "entry": 1, "safety": 4, "total": 6},
            "runtime_checks_kept": {"contract": 0, "entry": 1, "safety": 0, "total": 1},
            "panics_never": {"proven": 0, "not_proven": 0},
            "examples": {"entailed": 1, "not_entailed": 0},
            "assumptions": 0,
            "not_covered": NOT_COVERED,
        });
        let t = render_text(&g, false);
        assert!(t.starts_with("What this run guarantees (V2, does not meet V3):\n"));
        assert!(t.contains("2 of 3 goals proven"));
        assert!(t.contains("proven at every call site: 1 (no caller"));
        assert!(t.contains("as proven (can't fire): 1 contract, 4 safety."));
        assert!(t.contains("Runtime checks left: 1 entry;"));
        assert!(t.contains("@example: 1 entailed"));
        assert!(!t.contains("@panics(never)"));
        assert!(t.contains("Never covered: termination, allocation failure"));
        assert!(t.ends_with(&format!("See {DOC_URL}\n")));
    }
}
