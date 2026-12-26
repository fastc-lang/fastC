//! The assumptions ledger (#183): what a verdict rests on.
//!
//! A V3 build can pass while a function calls an `extern` function (whose
//! behaviour is an axiom), runs `unsafe` code, relies on a callee clause
//! that is only checked at runtime, or calls a function built at V0. Each
//! of these is a documented escape hatch (THREAT_MODEL.md), and since 1.6
//! each is also listed in the verdict itself: `fastc prove
//! --output-format json` (`verdict.assumptions`), `fastc build`
//! (`build/assumptions.json`), `fastc review` (an "Assumptions" section,
//! first), the MCP `prove` and `review` tools and the LSP hover.
//! `fastc assumptions --baseline FILE` fails CI when a package gains one.
//!
//! ## Kinds
//!
//! | Kind | Subject | Meaning |
//! |---|---|---|
//! | `extern_call` | the extern function | the function calls it, directly or through other functions (`via`) |
//! | `unsafe_block` | `block N` | the function's own N-th `unsafe` block |
//! | `unsafe_fn` | the function | it is declared `unsafe fn` |
//! | `reaches_unsafe` | the callee | it calls a function with `unsafe` code |
//! | `assumed_valid` | `call N` | its N-th call to `peer::assume_valid`: untrusted data used as trusted without a validator (RFC 0025, since 1.6) |
//! | `callee_runtime_check` | `callee@ensures[i]` | its proofs assume a callee clause that is checked at runtime, not proven |
//! | `runtime_check` | the obligation ID | an obligation that is not proven: its runtime check stays |
//! | `unchecked` | the obligation ID | an obligation neither proven nor checked (V0) |
//! | `callee_level_v0` / `callee_level_v1` | the callee | it calls a function built at V0 (nothing checked) or V1 (checked, never proven) |
//! | `panics_assumes` | what is assumed | a `@panics(never)` claim's assumptions: `allocation`, `ffi: f`, `runtime: fc_..`, `unsafe: f`, `stack`, `termination` unless the function is proven to terminate, and (since 1.6, #268) `stub: f` for a claim deferred by a `@stub` |
//! | `allocation` | a prelude function, or `ffi: f` | the function calls a prelude function that traps when memory runs out (an infallible allocation; the `try_` variants return an error instead, #295); `ffi: f`: an `@alloc(..)` claim assumes the C function `f` does not allocate |
//! | `termination` | `assumed`, or `ffi: f` | `assumed`: a function with a loop or recursion (or a callee) not proven to terminate, so its proofs are partial correctness only (#294); `ffi: f`: a `@terminates` claim assumes the C function `f` returns |
//! | `allow_unknown` | `allow_unknown = true` | package level: V3 accepts `unknown` obligations |
//! | `allow_runtime_checks` | `allow_runtime_checks = true` | package level: V3 accepts runtime traps (the 1.5 rule; RFC 0014, since 1.6) |
//! | `allowed_runtime_check` | the check's ID, or `residual_trap` | a safety check (overflow, division, shift, bounds) or a trap in the generated C that V3 accepts only because of `allow_runtime_checks` |
//! | `dependency_level` | the dependency | package level: a dependency whose own level is below the project's |
//!
//! Below V3, safety checks that stay in (overflow, bounds, ...) are not
//! assumptions: a failing one aborts. At V3 they must be proven (RFC
//! 0014), so one that `allow_runtime_checks` lets through is listed as
//! `allowed_runtime_check`: the verdict's postconditions then hold only
//! on runs that don't trap there. A `@requires` entry check is never an
//! assumption: it is the function's interface, checked on every entry.
//!
//! The components every verdict trusts (the compiler, the prelude, the C
//! runtime, the C compiler, and Z3 when it proved something) are listed
//! apart, under `trusted`.
//!
//! ## Format
//!
//! Entries are sorted (package-level first, then by function, kind,
//! subject) and hold no paths, timestamps or machine details, so the
//! same program, compiler, solver and resource limit give the same
//! bytes. A baseline compares `(package, kind, function, subject)`; the
//! `detail` and `via` texts are for people.

use std::collections::{BTreeMap, BTreeSet};

use crate::discharge::{DischargeReport, ObligationKind, Status, Tier};
use crate::verify::VerifyLevel;

/// Schema tag of the `fastc assumptions` document and of
/// `build/assumptions.json`.
pub const SCHEMA: &str = "fastc.assumptions.v1";

/// What an assumption is about. See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    AllowUnknown,
    AllowRuntimeChecks,
    DependencyLevel,
    ExternCall,
    UnsafeFn,
    UnsafeBlock,
    ReachesUnsafe,
    AssumedValid,
    CalleeLevelV0,
    CalleeLevelV1,
    CalleeRuntimeCheck,
    RuntimeCheck,
    Unchecked,
    AllowedRuntimeCheck,
    PanicsAssumes,
    Allocation,
    Termination,
}

impl Kind {
    /// Every kind, in report order.
    pub const ALL: [Kind; 17] = [
        Kind::AllowUnknown,
        Kind::AllowRuntimeChecks,
        Kind::DependencyLevel,
        Kind::ExternCall,
        Kind::UnsafeFn,
        Kind::UnsafeBlock,
        Kind::ReachesUnsafe,
        Kind::AssumedValid,
        Kind::CalleeLevelV0,
        Kind::CalleeLevelV1,
        Kind::CalleeRuntimeCheck,
        Kind::RuntimeCheck,
        Kind::Unchecked,
        Kind::AllowedRuntimeCheck,
        Kind::PanicsAssumes,
        Kind::Allocation,
        Kind::Termination,
    ];

    /// The stable name used in JSON and baselines.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::AllowUnknown => "allow_unknown",
            Kind::AllowRuntimeChecks => "allow_runtime_checks",
            Kind::AllowedRuntimeCheck => "allowed_runtime_check",
            Kind::DependencyLevel => "dependency_level",
            Kind::ExternCall => "extern_call",
            Kind::UnsafeFn => "unsafe_fn",
            Kind::UnsafeBlock => "unsafe_block",
            Kind::ReachesUnsafe => "reaches_unsafe",
            Kind::AssumedValid => "assumed_valid",
            Kind::CalleeLevelV0 => "callee_level_v0",
            Kind::CalleeLevelV1 => "callee_level_v1",
            Kind::CalleeRuntimeCheck => "callee_runtime_check",
            Kind::RuntimeCheck => "runtime_check",
            Kind::Unchecked => "unchecked",
            Kind::PanicsAssumes => "panics_assumes",
            Kind::Allocation => "allocation",
            Kind::Termination => "termination",
        }
    }

    /// The kind named `s`, if any.
    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// One assumption a verdict rests on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Assumption {
    /// The function that relies on it (`m::f`), or `None` for the whole
    /// package.
    pub function: Option<String>,
    pub kind: Kind,
    /// What is assumed: an extern function, `block 2`, an obligation ID,
    /// ... (see the module docs).
    pub subject: String,
    /// For people: a signature, a clause, a level.
    pub detail: String,
    /// For an `extern_call` reached through other functions: `indirect`.
    pub via: Option<String>,
}

impl Assumption {
    /// The identity a baseline compares.
    pub fn key(&self) -> (String, &'static str, String) {
        (
            self.function.clone().unwrap_or_default(),
            self.kind.as_str(),
            self.subject.clone(),
        )
    }

    /// The JSON object of one entry.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "kind": self.kind.as_str(),
            "function": self.function,
            "subject": self.subject,
            "detail": self.detail,
        });
        if let Some(via) = &self.via {
            v["via"] = via.clone().into();
        }
        v
    }

    /// One line for people: `fn cfile::probe: extern_call cfile::fopen
    /// (unsafe fn fopen(...))`.
    pub fn describe(&self) -> String {
        let mut s = match &self.function {
            Some(f) => format!("fn {}: {} {}", f, self.kind.as_str(), self.subject),
            None => format!("package: {} {}", self.kind.as_str(), self.subject),
        };
        if let Some(via) = &self.via {
            s.push_str(&format!(" ({})", via));
        }
        if !self.detail.is_empty() {
            s.push_str(&format!(": {}", self.detail));
        }
        s
    }
}

/// A component every verdict trusts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trusted {
    pub component: &'static str,
    pub detail: &'static str,
}

const TRUSTED: [Trusted; 4] = [
    Trusted {
        component: "compiler",
        detail: "the fastC compiler: parsing, checking, verification-condition generation, \
                 lowering and C emission are not verified",
    },
    Trusted {
        component: "prelude",
        detail: "the built-in prelude: selected bodies rely on build-time V3 proofs; entry checks, raw memory and allocator assumptions remain",
    },
    Trusted {
        component: "runtime",
        detail: "runtime/fastc_runtime.h: hand-written C (I/O, traps, allocation)",
    },
    Trusted {
        component: "c_compiler",
        detail: "the C compiler and libc that build the generated C",
    },
];

const SOLVER: Trusted = Trusted {
    component: "solver",
    detail: "Z3's `unsat` answers, without a proof certificate (`fastc recheck` re-runs them)",
};

/// The components a verdict on `report` trusts: always the compiler,
/// prelude, runtime and C compiler; Z3 too when it proved something.
pub fn trusted(report: &DischargeReport) -> Vec<Trusted> {
    let mut out = TRUSTED.to_vec();
    let smt = report
        .obligations
        .iter()
        .chain(report.checks.iter())
        .any(|o| matches!(o.status, Status::Proven { tier: Tier::Smt }));
    if smt {
        out.push(SOLVER);
    }
    out
}

/// The `trusted` array of the JSON outputs.
pub fn trusted_json(report: &DischargeReport) -> serde_json::Value {
    serde_json::Value::Array(
        trusted(report)
            .into_iter()
            .map(|t| serde_json::json!({"component": t.component, "detail": t.detail}))
            .collect(),
    )
}

/// Every assumption of `report`, a verdict at base level `level`. Sorted
/// and free of duplicates. See the module docs for the kinds.
pub fn ledger(
    report: &DischargeReport,
    level: VerifyLevel,
    policy: &crate::verify::VerifyPolicy,
) -> Vec<Assumption> {
    let allow_unknown = policy.allow_unknown;
    let mut out: BTreeSet<Assumption> = BTreeSet::new();
    let mut add = |function: Option<String>,
                   kind: Kind,
                   subject: String,
                   detail: String,
                   via: Option<String>| {
        out.insert(Assumption {
            function,
            kind,
            subject,
            detail,
            via,
        });
    };

    if allow_unknown {
        let accepted = report
            .obligations
            .iter()
            .filter(|o| {
                matches!(o.status, Status::Unknown { .. }) && !o.status.is_unencoded_assumption()
            })
            .count();
        add(
            None,
            Kind::AllowUnknown,
            "allow_unknown = true".to_string(),
            format!(
                "[verification] allow_unknown: V3 accepts an obligation Z3 could not decide, \
                 with its runtime check ({} such obligation(s) here)",
                accepted
            ),
            None,
        );
    }

    // RFC 0014: what V3 accepts only because of `allow_runtime_checks`.
    if policy.allow_runtime_checks {
        let checks: Vec<_> = crate::verify::allowed_runtime_checks(report, level, policy)
            .into_iter()
            .filter(|o| o.kind.is_safety_check())
            .collect();
        let residual: Vec<_> = report
            .residual
            .iter()
            .filter(|r| level == VerifyLevel::V3 || r.level == VerifyLevel::V3)
            .collect();
        add(
            None,
            Kind::AllowRuntimeChecks,
            "allow_runtime_checks = true".to_string(),
            format!(
                "[verification] allow_runtime_checks: V3 accepts unproven safety checks, \
                 standard-library calls and traps left in the generated C, with their runtime \
                 checks (the 1.5 rule; {} safety check(s) and {} function(s) with a residual \
                 trap here)",
                checks.len(),
                residual.len()
            ),
            None,
        );
        for o in checks {
            add(
                Some(crate::prove::display_name(&o.function)),
                Kind::AllowedRuntimeCheck,
                o.id.clone(),
                format!(
                    "{} `{}`: not proven, checked at runtime; the function's postconditions \
                     hold only on runs that don't trap here",
                    o.kind.as_str(),
                    crate::fmt::expr_to_source(&o.expr)
                ),
                None,
            );
        }
        for r in residual {
            add(
                Some(crate::prove::display_name(&r.function)),
                Kind::AllowedRuntimeCheck,
                "residual_trap".to_string(),
                format!(
                    "{} trap(s) left in the generated C: {}",
                    r.traps.len(),
                    r.reason
                ),
                None,
            );
        }
    }

    // The program's own escape hatches and call graph (#178).
    let surface = &report.trust;
    let signature = |name: &str| {
        surface
            .externs
            .iter()
            .find(|e| e.name == name)
            .map(|e| format!("extern \"{}\" {}", e.abi, e.signature))
            .unwrap_or_default()
    };
    let effective = |declared: Option<VerifyLevel>| declared.map_or(level, |d| d.max(level));
    for (name, t) in &surface.functions {
        if t.is_test {
            continue;
        }
        let f = Some(name.clone());
        for e in &t.reaches_extern {
            let direct = t.calls_extern.contains(e);
            add(
                f.clone(),
                Kind::ExternCall,
                e.clone(),
                signature(e),
                (!direct).then(|| "indirect".to_string()),
            );
        }
        if t.is_unsafe {
            add(
                f.clone(),
                Kind::UnsafeFn,
                name.clone(),
                "declared `unsafe fn`".to_string(),
                None,
            );
        }
        for i in 1..=t.unsafe_blocks {
            add(
                f.clone(),
                Kind::UnsafeBlock,
                format!("block {}", i),
                "reasoning about `unsafe` code is the author's job".to_string(),
                None,
            );
        }
        for i in 1..=t.assumed_valid {
            add(
                f.clone(),
                Kind::AssumedValid,
                format!("call {}", i),
                "`peer::assume_valid` uses untrusted data as trusted without a validator"
                    .to_string(),
                None,
            );
        }
        for g in &t.reaches_unsafe {
            add(
                f.clone(),
                Kind::ReachesUnsafe,
                g.clone(),
                format!("calls `{}`, which has `unsafe` code, directly or not", g),
                None,
            );
        }
        let mine = effective(t.verify);
        for g in &t.calls {
            let Some(callee) = surface.functions.get(g) else {
                continue;
            };
            let theirs = effective(callee.verify);
            if theirs >= mine || theirs >= VerifyLevel::V2 {
                continue;
            }
            let (kind, what) = if theirs == VerifyLevel::V0 {
                (
                    Kind::CalleeLevelV0,
                    "built at V0: its contracts are neither proven nor checked",
                )
            } else {
                (
                    Kind::CalleeLevelV1,
                    "built at V1: its contracts are checked at runtime, never proven",
                )
            };
            add(f.clone(), kind, g.clone(), what.to_string(), None);
        }
    }

    // What the proofs assume, and what was left to runtime. Looked up
    // through an index: a scan of the report per obligation made this
    // quadratic, 6 s of a 7.8 s `fastc prove` at 100K lines (#231).
    let shown = |m: &str| crate::prove::display_name(m);
    let index = crate::discharge::ReportIndex::new(report);
    for o in &report.obligations {
        let owner = Some(shown(&crate::verify::owner(o)));
        for (callee, idx) in &o.assumes {
            if index.ensures_holds_by(report, callee, *idx) == "runtime_check" {
                add(
                    owner.clone(),
                    Kind::CalleeRuntimeCheck,
                    format!("{}@ensures[{}]", shown(callee), idx),
                    "the proof assumes a callee `@ensures` that is checked at its `return`, \
                     not proven"
                        .to_string(),
                    None,
                );
            }
        }
        if matches!(o.status, Status::Proven { .. }) {
            continue;
        }
        let kept = index.keeps_check(report, o);
        let status = match o.status {
            Status::Disproved { .. } => "disproved",
            Status::Unknown { .. } => "undecided (unknown)",
            _ => "not proven",
        };
        let goal = crate::fmt::expr_to_source(&o.expr);
        match kept {
            // Not proven and not checked: only at V0.
            Some(false) => {
                if o.kind == ObligationKind::Requires
                    && report.entry_check_removed(&o.function, o.index)
                {
                    continue;
                }
                add(
                    owner,
                    Kind::Unchecked,
                    o.id.clone(),
                    format!(
                        "{} `{}`: {}, and not checked (level {})",
                        o.kind.as_str(),
                        goal,
                        status,
                        o.level
                    ),
                    None,
                );
            }
            // A `@requires` keeps its entry check: the function's
            // interface, not an assumption.
            Some(true) if o.kind == ObligationKind::Requires => {}
            _ => {
                let mut detail = format!("{} `{}`: {}", o.kind.as_str(), goal, status);
                if o.prelude_callee {
                    detail.push_str(", the prelude callee's entry check stays");
                } else if o.kind == ObligationKind::CallSite {
                    detail.push_str(", the callee's entry check stays");
                } else {
                    detail.push_str(", checked at runtime");
                }
                add(owner, Kind::RuntimeCheck, o.id.clone(), detail, None);
            }
        }
    }

    // `@panics(never)` (#179): what the claim assumes, plus what no
    // proof about traps covers.
    for p in &report.panics {
        let f = Some(shown(&p.function));
        // A claim deferred by a `@stub` (#268) rests on code not written yet.
        if p.deferred() {
            for b in &p.blocking {
                add(
                    f.clone(),
                    Kind::PanicsAssumes,
                    format!("stub: {}", b.goal),
                    "deferred: a @stub is not implemented yet, so this @panics(never) is not \
                     checked; V3 and release builds fail until it is"
                        .to_string(),
                    None,
                );
            }
        }
        for a in &p.assumes {
            add(
                f.clone(),
                Kind::PanicsAssumes,
                a.clone(),
                "assumed not to trap".to_string(),
                None,
            );
        }
        if report
            .stack
            .get(&p.function)
            .is_none_or(|row| row.bytes.is_none())
        {
            add(
                f.clone(),
                Kind::PanicsAssumes,
                "stack".to_string(),
                "the stack does not overflow".to_string(),
                None,
            );
        }
        let terminates =
            crate::termination::verdict(&report.terminates, &p.function).is_some_and(|t| t.proven);
        if !terminates {
            add(
                f,
                Kind::PanicsAssumes,
                "termination".to_string(),
                "nothing about termination: a function that never returns never traps".to_string(),
                None,
            );
        }
    }

    // Termination (#294): every proof is about partial correctness unless
    // the function is proven to terminate.
    for t in report.terminates.iter().filter(|t| t.user && !t.is_test) {
        let f = Some(shown(&t.function));
        if !t.proven {
            add(
                f,
                Kind::Termination,
                "assumed".to_string(),
                match t.blocking.first() {
                    Some(b) => format!(
                        "not proven to terminate, so its proofs hold only if it returns: {}",
                        b.describe()
                    ),
                    None => "not proven to terminate".to_string(),
                },
                None,
            );
        } else if t.claimed {
            for a in &t.assumes {
                add(
                    f.clone(),
                    Kind::Termination,
                    a.clone(),
                    "@terminates assumes this C function returns".to_string(),
                    None,
                );
            }
        }
    }
    // Allocation (#295): infallible allocations trap when memory runs
    // out, and an `@alloc(..)` claim assumes C functions don't allocate.
    for a in report.alloc.iter().filter(|a| a.user && !a.is_test) {
        let f = Some(shown(&a.function));
        for callee in &a.oom_traps {
            add(
                f.clone(),
                Kind::Allocation,
                callee.clone(),
                "traps when memory runs out (an infallible allocation); the `try_` variants \
                 return an error instead"
                    .to_string(),
                None,
            );
        }
        if a.claim.is_some() {
            for x in &a.assumes {
                add(
                    f.clone(),
                    Kind::Allocation,
                    x.clone(),
                    "@alloc(..) assumes this C function does not allocate".to_string(),
                    None,
                );
            }
        }
    }
    out.into_iter().collect()
}

/// The ledger of `report`, as a JSON array.
pub fn ledger_json(list: &[Assumption]) -> serde_json::Value {
    serde_json::Value::Array(list.iter().map(Assumption::to_json).collect())
}

/// Kind name to count, every kind present.
pub fn counts(list: &[Assumption]) -> BTreeMap<&'static str, usize> {
    let mut m = BTreeMap::new();
    for a in list {
        *m.entry(a.kind.as_str()).or_insert(0) += 1;
    }
    m
}

/// `2 extern_call, 1 unsafe_block`, or `none`.
pub fn summary(list: &[Assumption]) -> String {
    let c = counts(list);
    if c.is_empty() {
        return "none".to_string();
    }
    Kind::ALL
        .iter()
        .filter_map(|k| c.get(k.as_str()).map(|n| format!("{} {}", n, k.as_str())))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The ledger for people, one line per entry, under a heading.
pub fn render_text(list: &[Assumption]) -> String {
    let mut out = format!("Assumptions ({}): {}\n", list.len(), summary(list));
    for a in list {
        out.push_str(&format!("  {}\n", a.describe()));
    }
    out
}

/// One package's ledger in the `fastc assumptions` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageLedger {
    pub name: String,
    pub root: bool,
    pub assumptions: Vec<Assumption>,
}

/// The `fastc assumptions` document (schema [`SCHEMA`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub level: VerifyLevel,
    pub allow_unknown: bool,
    /// `[verification] allow_runtime_checks` (RFC 0014, since 1.6).
    pub allow_runtime_checks: bool,
    /// `component` names of [`trusted`].
    pub trusted: Vec<Trusted>,
    pub packages: Vec<PackageLedger>,
}

impl Document {
    /// One package `name` holding all of `report`'s assumptions.
    pub fn single(
        name: &str,
        report: &DischargeReport,
        level: VerifyLevel,
        policy: &crate::verify::VerifyPolicy,
    ) -> Self {
        Document {
            level,
            allow_unknown: policy.allow_unknown,
            allow_runtime_checks: policy.allow_runtime_checks,
            trusted: trusted(report),
            packages: vec![PackageLedger {
                name: name.to_string(),
                root: true,
                assumptions: ledger(report, level, policy),
            }],
        }
    }

    /// The project `root` with `deps` (dependency names, which are the
    /// module names their code is loaded under): each function-level
    /// assumption goes to the package whose module it is in, the rest to
    /// the root. Package-level entries stay with the root.
    pub fn split(
        root: &str,
        deps: &[String],
        report: &DischargeReport,
        level: VerifyLevel,
        policy: &crate::verify::VerifyPolicy,
    ) -> Self {
        let mut packages: Vec<PackageLedger> = std::iter::once((root.to_string(), true))
            .chain(deps.iter().map(|d| (d.clone(), false)))
            .map(|(name, root)| PackageLedger {
                name,
                root,
                assumptions: Vec::new(),
            })
            .collect();
        for a in ledger(report, level, policy) {
            let first = a
                .function
                .as_deref()
                .and_then(|f| f.split("::").next())
                .unwrap_or("");
            let at = deps
                .iter()
                .position(|d| d == first && a.function.as_deref() != Some(d.as_str()))
                .map_or(0, |i| i + 1);
            packages[at].assumptions.push(a);
        }
        packages[1..].sort_by(|a, b| a.name.cmp(&b.name));
        Document {
            level,
            allow_unknown: policy.allow_unknown,
            allow_runtime_checks: policy.allow_runtime_checks,
            trusted: trusted(report),
            packages,
        }
    }

    /// The document as JSON, sorted and stable.
    pub fn to_json(&self) -> String {
        let packages: Vec<serde_json::Value> = self
            .packages
            .iter()
            .map(|p| {
                serde_json::json!({
                    "name": p.name,
                    "root": p.root,
                    "counts": counts(&p.assumptions),
                    "assumptions": ledger_json(&p.assumptions),
                })
            })
            .collect();
        let mut doc = serde_json::json!({
            "schema": SCHEMA,
            "level": self.level.as_str(),
            "allow_unknown": self.allow_unknown,
            "trusted": self.trusted.iter().map(|t| serde_json::json!({
                "component": t.component,
                "detail": t.detail,
            })).collect::<Vec<_>>(),
            "packages": packages,
        });
        // Written only when set (RFC 0014), so documents and baselines
        // from before 1.6 keep their bytes.
        if self.allow_runtime_checks {
            doc["allow_runtime_checks"] = true.into();
        }
        let mut s = serde_json::to_string_pretty(&doc).unwrap_or_default();
        s.push('\n');
        s
    }

    /// Parse a document written by [`Document::to_json`]. Unknown kinds
    /// are an error, so a baseline from a newer fastC is not silently
    /// half-read.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("not JSON: {}", e))?;
        if v["schema"].as_str() != Some(SCHEMA) {
            return Err(format!(
                "not a `fastc assumptions` document (expected \"schema\": \"{}\"); \
                 write one with `fastc assumptions -o assumptions.baseline.json`",
                SCHEMA
            ));
        }
        let level = v["level"]
            .as_str()
            .unwrap_or("V2")
            .parse()
            .map_err(|e: crate::verify::ParseLevelError| e.to_string())?;
        let mut packages = Vec::new();
        for p in v["packages"].as_array().ok_or("missing \"packages\"")? {
            let mut assumptions = Vec::new();
            for a in p["assumptions"].as_array().into_iter().flatten() {
                let kind = a["kind"].as_str().unwrap_or("");
                let kind = Kind::parse(kind)
                    .ok_or_else(|| format!("unknown assumption kind \"{}\"", kind))?;
                assumptions.push(Assumption {
                    function: a["function"].as_str().map(str::to_string),
                    kind,
                    subject: a["subject"].as_str().unwrap_or("").to_string(),
                    detail: a["detail"].as_str().unwrap_or("").to_string(),
                    via: a["via"].as_str().map(str::to_string),
                });
            }
            packages.push(PackageLedger {
                name: p["name"]
                    .as_str()
                    .ok_or("package without a name")?
                    .to_string(),
                root: p["root"].as_bool().unwrap_or(false),
                assumptions,
            });
        }
        Ok(Document {
            level,
            allow_unknown: v["allow_unknown"].as_bool().unwrap_or(false),
            allow_runtime_checks: v["allow_runtime_checks"].as_bool().unwrap_or(false),
            trusted: Vec::new(),
            packages,
        })
    }

    /// For people: one heading per package.
    pub fn render_text(&self) -> String {
        let mut out = format!(
            "Verification level {}{}{}\nTrusted: {}\n",
            self.level,
            if self.allow_unknown {
                " (allow_unknown)"
            } else {
                ""
            },
            if self.allow_runtime_checks {
                " (allow_runtime_checks)"
            } else {
                ""
            },
            self.trusted
                .iter()
                .map(|t| t.component)
                .collect::<Vec<_>>()
                .join(", ")
        );
        for p in &self.packages {
            out.push_str(&format!(
                "\npackage {}{}: {}\n",
                p.name,
                if p.root { " (root)" } else { "" },
                summary(&p.assumptions)
            ));
            for a in &p.assumptions {
                out.push_str(&format!("  {}\n", a.describe()));
            }
        }
        out
    }
}

/// `fastc assumptions FILE` (#183): prove `source` (the file `filename`,
/// with the proof caches) at `level` (`None`: the project's) and return
/// its document, one package named after the file.
pub fn for_file(
    source: &str,
    filename: &str,
    level: Option<VerifyLevel>,
    budget: crate::verify::ProveBudget,
) -> Result<Document, crate::diag::CompileError> {
    let path = std::path::Path::new(filename);
    let req = crate::prove::ProveRequest {
        level,
        budget,
        cache_root: crate::prove::cache_root_for(path),
        ..Default::default()
    };
    let report = crate::prove::prove_source(source, filename, &req)?;
    let policy = crate::prove::policy_for(filename, level);
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "main".to_string());
    Ok(Document::single(&name, &report, policy.level, &policy))
}

/// A difference between a baseline and a new document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub package: String,
    pub assumption: Assumption,
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "package {}: {}",
            self.package,
            self.assumption.describe()
        )
    }
}

/// Result of [`compare`].
#[derive(Debug, Clone, Default)]
pub struct Comparison {
    /// Assumptions the baseline does not record: these fail the check.
    pub added: Vec<Change>,
    /// Assumptions that went away (informational).
    pub removed: Vec<Change>,
}

/// The assumptions in `new` that `baseline` lacks, and the other way
/// round, by `(package, kind, function, subject)`.
pub fn compare(baseline: &Document, new: &Document) -> Comparison {
    type Keys = BTreeSet<(String, (String, &'static str, String))>;
    let keys = |d: &Document| -> Keys {
        d.packages
            .iter()
            .flat_map(|p| p.assumptions.iter().map(|a| (p.name.clone(), a.key())))
            .collect()
    };
    let (old_keys, new_keys) = (keys(baseline), keys(new));
    let diff = |d: &Document, other: &Keys| -> Vec<Change> {
        d.packages
            .iter()
            .flat_map(|p| {
                p.assumptions
                    .iter()
                    .filter(|a| !other.contains(&(p.name.clone(), a.key())))
                    .map(|a| Change {
                        package: p.name.clone(),
                        assumption: a.clone(),
                    })
            })
            .collect()
    };
    Comparison {
        added: diff(new, &old_keys),
        removed: diff(baseline, &new_keys),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(src: &str) -> DischargeReport {
        let file = crate::parse(src, "t.fc").unwrap();
        DischargeReport {
            trust: crate::trust_surface::TrustSurface::from_file(&file),
            ..Default::default()
        }
    }

    fn policy(allow_unknown: bool) -> crate::verify::VerifyPolicy {
        crate::verify::VerifyPolicy {
            allow_unknown,
            ..crate::verify::VerifyPolicy::at(VerifyLevel::V2)
        }
    }

    /// RFC 0014: with `allow_runtime_checks`, the setting and each
    /// safety check and residual trap it lets through are assumptions;
    /// without it, they block V3 and are not listed.
    #[test]
    fn allowed_runtime_checks_are_listed() {
        use crate::ast::Expr;
        use crate::discharge::ContractObligation;
        let check = ContractObligation {
            id: "PO-00000000aa".to_string(),
            function: "m__f".to_string(),
            kind: ObligationKind::DivByZero,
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
            status: Status::Runtime {
                reason: "may fire".to_string(),
            },
            runtime_model: Default::default(),
            suggestion: None,
            level: VerifyLevel::V3,
            span: 0..0,
            detail: None,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Default::default(),
            effort: None,
        };
        let r = DischargeReport {
            checks: vec![check],
            residual: vec![crate::verify::ResidualTrap {
                function: "g".to_string(),
                level: VerifyLevel::V3,
                span: 0..0,
                traps: vec!["fc_trap".to_string()],
                reason: "unmodelled".to_string(),
            }],
            ..Default::default()
        };
        let strict = crate::verify::VerifyPolicy::at(VerifyLevel::V3);
        assert!(ledger(&r, VerifyLevel::V3, &strict).is_empty());
        let allow = crate::verify::VerifyPolicy {
            allow_runtime_checks: true,
            ..strict
        };
        let l = ledger(&r, VerifyLevel::V3, &allow);
        let keys: Vec<(String, &str, String)> = l.iter().map(Assumption::key).collect();
        assert_eq!(
            keys,
            vec![
                (
                    String::new(),
                    "allow_runtime_checks",
                    "allow_runtime_checks = true".into()
                ),
                ("g".into(), "allowed_runtime_check", "residual_trap".into()),
                (
                    "m::f".into(),
                    "allowed_runtime_check",
                    "PO-00000000aa".into()
                ),
            ]
        );
        let doc = Document::single("p", &r, VerifyLevel::V3, &allow);
        let back = Document::from_json(&doc.to_json()).unwrap();
        assert!(back.allow_runtime_checks);
        assert_eq!(back.packages, doc.packages);
    }

    #[test]
    fn extern_unsafe_and_levels_are_listed() {
        let r = surface(
            "extern \"C\" { fn getpid() -> i32; }\n\
             fn sys() -> i32 { unsafe { return getpid(); } }\n\
             fn wrap() -> i32 { return sys(); }\n\
             @verify(V3)\nfn strict(x: i32) -> i32 { return loose(x); }\n\
             fn loose(x: i32) -> i32 { return x; }\n",
        );
        let l = ledger(&r, VerifyLevel::V0, &policy(false));
        let lines: Vec<String> = l.iter().map(Assumption::describe).collect();
        assert!(
            lines.contains(&"fn sys: extern_call getpid: extern \"C\" fn getpid() -> i32".into()),
            "{:#?}",
            lines
        );
        assert!(
            lines
                .iter()
                .any(|s| s.starts_with("fn sys: unsafe_block block 1"))
        );
        assert!(
            lines
                .iter()
                .any(|s| s.starts_with("fn wrap: extern_call getpid (indirect)"))
        );
        assert!(
            lines
                .iter()
                .any(|s| s.starts_with("fn wrap: reaches_unsafe sys"))
        );
        assert!(
            lines
                .iter()
                .any(|s| s.starts_with("fn strict: callee_level_v0 loose")),
            "{:#?}",
            lines
        );
        // At V2 nothing is below V2.
        let l = ledger(&r, VerifyLevel::V2, &policy(true));
        assert!(!l.iter().any(|a| a.kind == Kind::CalleeLevelV0));
        assert_eq!(l[0].kind, Kind::AllowUnknown, "package-level first");
    }

    #[test]
    fn document_round_trips_and_baseline_catches_new_entries() {
        let r = surface(
            "extern \"C\" { fn getpid() -> i32; }\n\
             fn a() -> i32 { unsafe { return getpid(); } }\n",
        );
        let doc = Document::single("p", &r, VerifyLevel::V3, &policy(false));
        let back = Document::from_json(&doc.to_json()).unwrap();
        assert_eq!(back.packages, doc.packages);
        assert!(compare(&back, &doc).added.is_empty());
        let r2 = surface(
            "extern \"C\" { fn getpid() -> i32; fn getuid() -> i32; }\n\
             fn a() -> i32 { unsafe { return getpid(); } }\n\
             fn b() -> i32 { unsafe { return getuid(); } unsafe { return 0; } }\n",
        );
        let new = Document::single("p", &r2, VerifyLevel::V3, &policy(false));
        let c = compare(&doc, &new);
        let added: Vec<String> = c.added.iter().map(|c| c.to_string()).collect();
        assert_eq!(added.len(), 3, "{:#?}", added);
        assert!(added.iter().any(|s| s.contains("extern_call getuid")));
        assert!(compare(&new, &doc).added.is_empty());
        assert_eq!(compare(&new, &doc).removed.len(), 3);
        assert!(Document::from_json("{\"schema\": \"x\"}").is_err());
    }

    #[test]
    fn split_assigns_dependency_modules() {
        let r = surface(
            "mod net { extern \"C\" { fn socket() -> i32; }\n\
             pub fn open() -> i32 { unsafe { return socket(); } } }\n\
             fn main() -> i32 { return net::open(); }\n",
        );
        let doc = Document::split(
            "app",
            &["net".to_string()],
            &r,
            VerifyLevel::V2,
            &policy(false),
        );
        assert_eq!(doc.packages[1].name, "net");
        assert!(
            doc.packages[1]
                .assumptions
                .iter()
                .all(|a| a.function.as_deref() == Some("net::open"))
        );
        assert!(
            doc.packages[0]
                .assumptions
                .iter()
                .any(|a| a.function.as_deref() == Some("main") && a.kind == Kind::ExternCall)
        );
    }
}
