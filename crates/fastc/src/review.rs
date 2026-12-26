//! `fastc review`: a reviewer manifest of every contract (#61).
//!
//! When an agent writes the code, a human reviewer should read the
//! specifications, not the bodies: what each function may do (its
//! capabilities), what it assumes (`@requires`), what it promises
//! (`@ensures`), and how much of that the verifier has proved. This module
//! puts all of that in one deterministic manifest, as markdown or JSON.
//!
//! For every function in the file the manifest lists the following. A
//! function's `pub` is accepted but not recorded (as in `fastc diff`), so
//! every free function, including those in modules, counts as public.
//!
//! - its signature, as canonical source;
//! - the capabilities it takes (`ref(Cap*)` parameters) or initializes in `main`;
//! - its `@requires` and `@ensures`, as canonical source, each with its
//!   obligation ID, status and tier;
//! - the call-site obligations in its body (its side of other functions'
//!   `@requires`);
//! - its `@verify` level and the level it is checked at, and whether it
//!   would pass at V3.
//!
//! At the top, the manifest says which level the file was checked at and
//! where that came from (`--level`, or `[verification]` in fastc.toml),
//! and whether a build would pass at that level and at V3, naming the
//! obligations that block it (#142).
//!
//! With a base revision (`--since <git-ref>`), only the functions whose
//! signature, contracts, capabilities or `@verify` level changed are
//! listed, each flagged with how its contract moved (`spec_diff`, checked
//! with Z3 when it is available): `ensures-weakened` /
//! `requires-strengthened` break callers, `ensures-strengthened` /
//! `requires-weakened` don't. Removed functions and new capability grants
//! (a function that gained a capability, or a new function that has one)
//! are listed on their own.
//!
//! The manifest is sorted by function name and contains no timestamps or
//! absolute paths, so the same source always gives the same bytes.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::ast::{File, FnDecl, Item, TypeExpr};
use crate::diag::CompileError;
use crate::discharge::{ContractObligation, DischargeReport, ObligationKind, Status};
use crate::spec_diff::{SpecFinding, Version, WeakeningKind};

/// One contract clause or call-site obligation in the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obligation {
    /// `requires`, `ensures`, `call_site`, `assert`, `invariant_entry`,
    /// `invariant_preserved` or `refinement`.
    pub kind: &'static str,
    /// `PO-...`, or `None` if discharge produced no obligation for it.
    pub id: Option<String>,
    /// Canonical goal source.
    pub goal: String,
    /// `proven`, `runtime`, `unknown` or `disproved`.
    pub status: String,
    /// `syntactic`, `interval` or `smt` for a proven obligation.
    pub tier: Option<String>,
    /// For a call site: the callee.
    pub callee: Option<String>,
    /// For a disproved obligation: the counterexample.
    pub counterexample: BTreeMap<String, String>,
}

/// One function's entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `f`, or `m::f` inside a module.
    pub name: String,
    /// `fn f(x: i32) -> i32`.
    pub signature: String,
    pub capabilities: Vec<String>,
    /// The function's own `@verify(..)`, if any.
    pub verify: Option<String>,
    /// The spec it implements (`@implements(m::name)`, #24): its
    /// `@requires` / `@ensures` include the spec's.
    pub implements: Option<String>,
    /// The level its obligations are checked at.
    pub level: String,
    /// IDs of this function's obligations that would fail a V3 build;
    /// `None` when the SMT tier did not run, so V3 can't be judged.
    pub v3_blocking: Option<Vec<String>>,
    pub requires: Vec<Obligation>,
    pub ensures: Vec<Obligation>,
    pub call_sites: Vec<Obligation>,
    /// The function's own proof obligations from its body: `@assert`s,
    /// loop `@invariant`s (on entry and preserved) and values flowing into
    /// refined types.
    pub body: Vec<Obligation>,
    /// Set in `--since` mode.
    pub change: Option<Change>,
    /// `unsafe` blocks and the `extern` functions it uses, directly and
    /// through other functions of the file (#178).
    pub trust: crate::trust_surface::FnTrust,
    /// How much its contract says (#182).
    pub strength: Strength,
    /// Its `@example`s, each checked against the contract (#180).
    pub examples: Vec<crate::examples::ExampleResult>,
    /// For a `@panics(never)` function: whether the claim is proven, and
    /// what blocks it (#179).
    pub panics: Option<crate::panics::FnPanics>,
    /// Marked `@stub` (#268): an unfinished implementation.
    pub stub: bool,
    /// For a function with an `@alloc(..)` claim: whether it holds (#295).
    pub alloc: Option<crate::alloc_check::FnAlloc>,
    /// For a function with a loop, recursion or a `@terminates` claim:
    /// whether it is proven to terminate, and what blocks it (#294).
    pub termination: Option<crate::termination::FnTermination>,
}

/// A function's spec-strength block (#182): how its obligations ended,
/// the misleading-contract lints on it, the outputs no `@ensures`
/// mentions, and the last `fastc mutate` result on this exact source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strength {
    /// Its own obligations and its call sites, by status.
    pub proven: usize,
    pub runtime: usize,
    /// Subsets of `runtime` for preconditions, which retain their discharge status.
    pub entry_checks_proven: usize,
    pub entry_checks_removed: usize,
    pub unknown: usize,
    pub disproved: usize,
    pub lints: Vec<crate::discharge::Lint>,
    /// Outputs no `@ensures` mentions (`result`, `result.f`, an `mref`
    /// parameter), from the `MC005` lints.
    pub unconstrained: Vec<String>,
    /// `fastc mutate`'s last result for this function, if it ran on this
    /// exact source.
    pub mutation: Option<crate::mutate::Recorded>,
    /// In `--since` mode: obligations (`kind goal`) proven now that were
    /// not proven at the base revision, or did not exist there.
    pub gained: Vec<String>,
    /// In `--since` mode: obligations proven at the base revision that
    /// are no longer proven, or no longer exist.
    pub lost: Vec<String>,
}

/// How a function changed since the base revision.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Change {
    /// The function did not exist at the base revision.
    pub added: bool,
    pub signature: bool,
    pub contracts: bool,
    pub verify: bool,
    /// Its `@implements` changed (gained, lost or moved to another spec).
    pub implements: bool,
    pub capabilities_added: Vec<String>,
    pub capabilities_removed: Vec<String>,
    /// Extern functions it reaches now and did not reach at the base
    /// revision (#178): like a new capability, a new way out of the
    /// guarantees.
    pub externs_added: Vec<String>,
    /// The old contract clauses, for context.
    pub old_requires: Vec<String>,
    pub old_ensures: Vec<String>,
    /// How the contract moved, per clause.
    pub spec: Vec<Flag>,
}

/// One clause-level contract movement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    /// `ensures-weakened`, `requires-strengthened` (breaking), or
    /// `ensures-strengthened`, `requires-weakened`.
    pub kind: &'static str,
    pub breaking: bool,
    /// `smt` or `syntactic`.
    pub method: &'static str,
    pub clause: String,
    pub detail: String,
    pub counterexample: Option<BTreeMap<String, String>>,
}

/// The manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The file as given on the command line.
    pub file: String,
    /// The base revision in `--since` mode.
    pub since: Option<String>,
    pub entries: Vec<Entry>,
    /// Functions at the base revision that no longer exist.
    pub removed: Vec<String>,
    /// `(function, capability)` granted since the base revision.
    pub grants: Vec<(String, String)>,
    /// Every `extern` (FFI) function the file declares (#178); in
    /// `--since` mode only the new ones.
    pub externs: Vec<crate::trust_surface::ExternFn>,
    /// Every misleading-contract lint (#182), refined types included.
    pub lints: Vec<crate::discharge::Lint>,
    /// Refined type aliases (`type T = base where ...`); in `--since`
    /// mode only the new and changed ones.
    pub refined_types: Vec<RefinedType>,
    /// Counts over the whole file (not only the listed functions).
    pub totals: Totals,
    /// Which level the file was checked at, and the verdicts.
    pub verification: Verification,
    /// The project's spec items (#24), with their implementations and
    /// approval state; in `--since` mode only the new and changed ones.
    pub specs: Vec<ReviewSpec>,
    /// In `--since` mode: spec items at the base revision that no longer
    /// exist.
    pub specs_removed: Vec<String>,
    /// Since 1.5 (#213, #214): the spec gate's settings, for a project
    /// with spec files or a `specs.lock`.
    pub spec_gate: Option<ReviewGate>,
    /// Since 1.6 (#183): what the verdict rests on, for the whole file
    /// (also in `--since` mode), and the components it trusts.
    pub assumptions: Vec<crate::assumptions::Assumption>,
    pub trusted: Vec<crate::assumptions::Trusted>,
}

/// The spec gate's settings in `fastc.toml` (#214), as review shows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewGate {
    /// Against the policy approved in `specs.lock`: `approved`,
    /// `changed`, `weakened` or `unattested`.
    pub approval: String,
    /// How it differs from the approved policy.
    pub changes: Vec<String>,
    /// The settings looser than the defaults (`[specs] unimplemented:
    /// "deny" -> "warn"`, ...), approved or not.
    pub relaxed: Vec<String>,
}

/// A spec item (`spec fn`, `pred` or spec `type`) in the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSpec {
    /// `module::name`.
    pub name: String,
    /// `fn`, `pred` or `type`.
    pub kind: &'static str,
    /// `specs/module.fcs`.
    pub file: String,
    /// Canonical source.
    pub source: String,
    /// The functions implementing it (`fn` only).
    pub implementations: Vec<String>,
    /// Against `specs.lock`: `approved`, `new`, `changed`, `weakened` or
    /// `unlocked`.
    pub approval: String,
    /// In `--since` mode: how it changed since the base revision.
    pub change: Option<SpecChange>,
}

/// How a spec item changed since the base revision.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpecChange {
    /// It did not exist at the base revision.
    pub added: bool,
    /// The old canonical source, when it changed.
    pub was: Option<String>,
    /// How its contract moved, per clause.
    pub flags: Vec<Flag>,
}

/// The level a manifest was checked at, and whether a build would pass
/// (#142).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Verification {
    /// `V0` .. `V3`.
    pub level: String,
    /// Where `level` came from: `argument` (`--level`),
    /// `fastc.toml [verification] default`, or `built-in default, no fastc.toml`.
    pub source: String,
    /// The project's `[verification] release` level, when it differs from
    /// `level`: `fastc build --release` checks at that one.
    pub release: Option<String>,
    /// `[verification] allow_unknown`.
    pub allow_unknown: bool,
    /// `[verification] allow_runtime_checks` (since 1.6, RFC 0014).
    pub allow_runtime_checks: bool,
    /// Verdicts at `level`, and at V3 when `level` is lower and the SMT
    /// tier ran.
    pub checks: Vec<LevelCheck>,
}

/// Would a build at `level` pass verification?
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelCheck {
    pub level: String,
    /// The obligations that block it, as `(id, function, clause, status)`;
    /// empty when it passes.
    pub blocking: Vec<(String, String, String, String)>,
}

/// A refined type alias: a specification every value of the type obeys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedType {
    /// `T`, or `m::T` inside a module.
    pub name: String,
    /// `type T = base where predicate`, as canonical source.
    pub definition: String,
    /// In `--since` mode: new since the base revision.
    pub added: bool,
    /// In `--since` mode: the old definition, when it changed.
    pub was: Option<String>,
    /// In `--since` mode: `refinement-weakened` / `-strengthened`.
    pub spec: Vec<Flag>,
}

/// Refined aliases of `file`: (display name, bare name, definition).
fn refined_types(file: &File) -> Vec<(String, String, String)> {
    fn walk(items: &[Item], path: &mut Vec<String>, out: &mut Vec<(String, String, String)>) {
        for item in items {
            match item {
                Item::TypeAlias(a) => {
                    if let Some(pred) = &a.refinement {
                        let mut name = path.clone();
                        name.push(a.name.clone());
                        out.push((
                            name.join("::"),
                            a.name.clone(),
                            format!(
                                "type {} = {} where {}",
                                a.name,
                                crate::fmt::type_to_source(&a.ty),
                                crate::fmt::expr_to_source(pred)
                            ),
                        ));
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
    let mut out = Vec::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// Obligation counts over the whole file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Totals {
    pub functions: usize,
    pub obligations: usize,
    pub proven: usize,
    pub runtime: usize,
    pub unknown: usize,
    pub disproved: usize,
}

/// The base revision to compare with: the old source of the same file.
pub struct Base<'a> {
    /// The git ref, for the report.
    pub reference: &'a str,
    /// The file's source at that ref, or `None` if it did not exist.
    pub source: Option<&'a str>,
}

/// The source of `path` at git revision `reference`: `Ok(None)` when the
/// file did not exist there, `Err` when the ref is unknown or git fails.
pub fn source_at(path: &std::path::Path, reference: &str) -> Result<Option<String>, String> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("not a file path")?;
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .map_err(|e| format!("failed to run git: {}", e))
    };
    let commit = format!("{}^{{commit}}", reference);
    let verify = git(&["rev-parse", "--verify", "--quiet", &commit])?;
    if !verify.status.success() {
        return Err(format!(
            "`{}` is not a commit in the repository containing {}",
            reference,
            path.display()
        ));
    }
    let out = git(&["show", &format!("{}:./{}", reference, name)])?;
    if out.status.success() {
        Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
    } else {
        Ok(None)
    }
}

/// Every function of `file` as (display name, declaration), in source
/// order.
fn functions(file: &File) -> Vec<(String, &FnDecl)> {
    fn walk<'a>(items: &'a [Item], path: &mut Vec<String>, out: &mut Vec<(String, &'a FnDecl)>) {
        for item in items {
            match item {
                Item::Fn(f) if !f.is_test => {
                    let mut name = path.clone();
                    name.push(f.name.clone());
                    out.push((name.join("::"), f));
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
    let mut out = Vec::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// `fn f(x: i32) -> i32`, as canonical source.
pub fn signature(f: &FnDecl) -> String {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, crate::fmt::type_to_source(&p.ty)))
        .collect();
    let generics = if f.generics.is_empty() {
        String::new()
    } else {
        let g: Vec<String> = f
            .generics
            .iter()
            .map(|t| {
                if t.bounds.is_empty() {
                    t.name.clone()
                } else {
                    format!("{}: {}", t.name, t.bounds.join(" + "))
                }
            })
            .collect();
        format!("[{}]", g.join(", "))
    };
    let ret = match &f.return_type {
        TypeExpr::Void => String::new(),
        t => format!(" -> {}", crate::fmt::type_to_source(t)),
    };
    format!(
        "{}fn {}{}({}){}",
        if f.is_unsafe { "unsafe " } else { "" },
        f.name,
        generics,
        params.join(", "),
        ret
    )
}

fn obligation(o: &ContractObligation) -> Obligation {
    let (status, tier) = match &o.status {
        Status::Proven { tier } => ("proven", Some(tier.as_str().to_string())),
        other => (crate::verify::status_word(other), None),
    };
    Obligation {
        kind: o.kind.as_str(),
        id: Some(o.id.clone()),
        goal: crate::fmt::expr_to_source(&o.expr),
        status: status.to_string(),
        tier,
        callee: (o.kind == ObligationKind::CallSite)
            .then(|| o.function.rsplit("->").next().unwrap_or("").to_string()),
        counterexample: match &o.status {
            Status::Disproved { model, .. } => model.clone(),
            _ => BTreeMap::new(),
        },
    }
}

fn capabilities(file: &File) -> BTreeMap<String, Vec<String>> {
    let mut caps: BTreeMap<_, _> = crate::caps_summary::CapsSummary::from_file(file)
        .functions
        .into_iter()
        .map(|f| (f.name, f.caps))
        .collect();
    if crate::cap_check::main_initializes_caps(file) {
        caps.entry("main".into())
            .or_default()
            .push("caps::init".into());
    }
    caps
}

/// Build the manifest. `report` is the discharge report of `file`
/// (`fastc prove`'s, unfiltered), `base_level` the level it ran at, and
/// `types` the file's type table, for the Z3 spec comparison in `--since`
/// mode.
pub fn manifest(
    filename: &str,
    file: &File,
    report: &DischargeReport,
    base_level: crate::verify::VerifyLevel,
    base: Option<Base<'_>>,
    types: Option<&crate::typecheck::TypeTable>,
) -> Result<Manifest, CompileError> {
    let caps = capabilities(file);
    let callers_proven = crate::discharge::review_callers_proven(report, file);
    let trust = crate::trust_surface::TrustSurface::from_file(file);
    let mut entries = Vec::new();
    for (name, f) in functions(file) {
        let mangled = name.replace("::", "__");
        let mine: Vec<&ContractObligation> = report
            .obligations
            .iter()
            .filter(|o| crate::verify::owner(o) == mangled)
            .collect();
        // Each clause, matched to its obligation by kind and index.
        let clause = |kind: ObligationKind, i: usize, e: &crate::ast::Expr| {
            mine.iter()
                .find(|o| o.kind == kind && o.index == i)
                .map(|o| obligation(o))
                .unwrap_or_else(|| Obligation {
                    kind: kind.as_str(),
                    id: None,
                    goal: crate::fmt::expr_to_source(e),
                    status: "runtime".to_string(),
                    tier: None,
                    callee: None,
                    counterexample: BTreeMap::new(),
                })
        };
        let level = f.verify.map_or(base_level, |v| base_level.max(v));
        entries.push(Entry {
            name: name.clone(),
            signature: signature(f),
            capabilities: caps.get(&name).cloned().unwrap_or_default(),
            verify: f.verify.map(|v| v.to_string()),
            implements: f.implements.as_ref().map(|i| i.display()),
            level: level.to_string(),
            v3_blocking: None,
            requires: f
                .requires
                .iter()
                .enumerate()
                .map(|(i, e)| clause(ObligationKind::Requires, i, e))
                .collect(),
            ensures: f
                .ensures
                .iter()
                .enumerate()
                .map(|(i, e)| clause(ObligationKind::Ensures, i, e))
                .collect(),
            call_sites: mine
                .iter()
                .filter(|o| o.kind == ObligationKind::CallSite)
                .map(|o| obligation(o))
                .collect(),
            body: mine
                .iter()
                .filter(|o| {
                    !matches!(
                        o.kind,
                        ObligationKind::Requires
                            | ObligationKind::Ensures
                            | ObligationKind::CallSite
                    )
                })
                .map(|o| obligation(o))
                .collect(),
            change: None,
            trust: trust.get(&name),
            strength: {
                let count = |w: &str| {
                    mine.iter()
                        .filter(|o| {
                            crate::verify::status_word(&o.status) == w
                                || (w == "proven" && matches!(o.status, Status::Proven { .. }))
                        })
                        .count()
                };
                let lints: Vec<crate::discharge::Lint> = report
                    .lints
                    .iter()
                    .filter(|l| l.function == name && l.clause != Some("type"))
                    .cloned()
                    .collect();
                let mut entry_checks_removed = 0;
                let mut entry_checks_proven = 0;
                for o in &mine {
                    if o.kind == ObligationKind::Requires
                        && matches!(o.status, Status::Runtime { .. })
                    {
                        if report.entry_check_removed(&mangled, o.index) {
                            entry_checks_removed += 1;
                        } else if callers_proven.contains(&(mangled.clone(), o.index)) {
                            entry_checks_proven += 1;
                        }
                    }
                }
                Strength {
                    proven: count("proven"),
                    runtime: count("runtime"),
                    entry_checks_removed,
                    entry_checks_proven,
                    unknown: count("unknown"),
                    disproved: count("disproved"),
                    unconstrained: lints
                        .iter()
                        .filter(|l| l.code == "MC005")
                        .map(|l| l.goal.clone())
                        .collect(),
                    lints,
                    mutation: None,
                    gained: Vec::new(),
                    lost: Vec::new(),
                }
            },
            examples: report
                .examples
                .iter()
                .filter(|x| x.function == mangled)
                .cloned()
                .collect(),
            panics: report
                .panics
                .iter()
                .find(|p| p.function == mangled)
                .cloned(),
            stub: report.stubs.contains_key(&mangled),
            alloc: report
                .alloc
                .iter()
                .find(|a| a.function == mangled && a.claim.is_some())
                .cloned(),
            termination: report
                .terminates
                .iter()
                .find(|t| t.function == mangled && (t.has_own_obligations() || t.claimed))
                .cloned(),
        });
    }
    let totals = Totals {
        functions: entries.len(),
        obligations: report.obligations.len(),
        proven: report.proven_count(),
        runtime: report.runtime_count(),
        unknown: report.unknown_count(),
        disproved: report.disproved_count(),
    };

    let mut removed = Vec::new();
    let mut grants = Vec::new();
    let mut externs = trust.externs.clone();
    let mut aliases: Vec<RefinedType> = refined_types(file)
        .into_iter()
        .map(|(name, _, definition)| RefinedType {
            name,
            definition,
            added: false,
            was: None,
            spec: Vec::new(),
        })
        .collect();
    let since = base.as_ref().map(|b| b.reference.to_string());
    if let Some(base) = base {
        let old_file = match base.source {
            Some(src) => Some(crate::parse_with_modules(src, filename)?),
            None => None,
        };
        let old_types = base
            .source
            .and_then(|src| crate::type_table(src, filename).ok());
        let old_fns: BTreeMap<String, &FnDecl> = old_file
            .as_ref()
            .map(|f| functions(f).into_iter().collect())
            .unwrap_or_default();
        let old_trust = old_file
            .as_ref()
            .map(crate::trust_surface::TrustSurface::from_file)
            .unwrap_or_default();
        externs.retain(|e| !old_trust.externs.iter().any(|o| o.name == e.name));
        let old_caps: BTreeMap<String, Vec<String>> =
            old_file.as_ref().map(capabilities).unwrap_or_default();
        let old_types_defs: BTreeMap<String, String> = old_file
            .as_ref()
            .map(|f| {
                refined_types(f)
                    .into_iter()
                    .map(|(n, _, d)| (n, d))
                    .collect()
            })
            .unwrap_or_default();
        let (flags, type_flags) = match &old_file {
            Some(old) => spec_flags(
                Version {
                    file: old,
                    types: old_types.as_ref(),
                },
                Version { file, types },
            ),
            None => (BTreeMap::new(), BTreeMap::new()),
        };
        let bare: BTreeMap<String, String> = refined_types(file)
            .into_iter()
            .map(|(n, b, _)| (n, b))
            .collect();
        for t in &mut aliases {
            match old_types_defs.get(&t.name) {
                None => t.added = true,
                Some(old) if *old != t.definition => t.was = Some(old.clone()),
                Some(_) => {}
            }
            t.spec = type_flags.get(&bare[&t.name]).cloned().unwrap_or_default();
        }
        aliases.retain(|t| t.added || t.was.is_some() || !t.spec.is_empty());
        removed.extend(
            old_types_defs
                .keys()
                .filter(|k| !bare.contains_key(*k))
                .map(|k| format!("type {}", k)),
        );
        let new_fns: BTreeMap<String, &FnDecl> = functions(file).into_iter().collect();
        removed = old_fns
            .keys()
            .filter(|k| !new_fns.contains_key(*k))
            .cloned()
            .collect();
        let src =
            |v: &[crate::ast::Expr]| v.iter().map(crate::fmt::expr_to_source).collect::<Vec<_>>();
        for e in &mut entries {
            let f = new_fns[&e.name];
            let change = match old_fns.get(&e.name) {
                None => Change {
                    added: true,
                    capabilities_added: e.capabilities.clone(),
                    externs_added: e.trust.reaches_extern.clone(),
                    ..Change::default()
                },
                Some(old) => {
                    let had = old_caps.get(&e.name).cloned().unwrap_or_default();
                    Change {
                        added: false,
                        signature: signature(old) != e.signature,
                        contracts: src(&old.requires) != src(&f.requires)
                            || src(&old.ensures) != src(&f.ensures),
                        verify: old.verify != f.verify,
                        implements: old.implements.as_ref().map(|i| i.display())
                            != f.implements.as_ref().map(|i| i.display()),
                        capabilities_added: e
                            .capabilities
                            .iter()
                            .filter(|c| !had.contains(c))
                            .cloned()
                            .collect(),
                        capabilities_removed: had
                            .iter()
                            .filter(|c| !e.capabilities.contains(c))
                            .cloned()
                            .collect(),
                        externs_added: {
                            let had = old_trust.get(&e.name).reaches_extern;
                            e.trust
                                .reaches_extern
                                .iter()
                                .filter(|x| !had.contains(x))
                                .cloned()
                                .collect()
                        },
                        old_requires: src(&old.requires),
                        old_ensures: src(&old.ensures),
                        spec: flags.get(&e.name).cloned().unwrap_or_default(),
                    }
                }
            };
            for c in &change.capabilities_added {
                grants.push((e.name.clone(), c.clone()));
            }
            e.change = Some(change);
        }
        entries.retain(|e| {
            e.change.as_ref().is_some_and(|c| {
                c.added
                    || c.signature
                    || c.contracts
                    || c.verify
                    || c.implements
                    || !c.capabilities_added.is_empty()
                    || !c.capabilities_removed.is_empty()
                    || !c.externs_added.is_empty()
                    || !c.spec.is_empty()
            })
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    grants.sort();
    Ok(Manifest {
        file: filename.to_string(),
        since,
        entries,
        removed,
        grants,
        externs,
        lints: report.lints.clone(),
        refined_types: aliases,
        totals,
        specs: Vec::new(),
        specs_removed: Vec::new(),
        spec_gate: None,
        assumptions: Vec::new(),
        trusted: Vec::new(),
        verification: Verification {
            level: base_level.to_string(),
            ..Verification::default()
        },
    })
}

/// Prove `source` (as `fastc prove` does, every obligation) and build its
/// manifest, compared with `base` when given.
pub fn review_source(
    source: &str,
    filename: &str,
    req: &crate::prove::ProveRequest,
    base: Option<Base<'_>>,
) -> Result<Manifest, CompileError> {
    let req = crate::prove::ProveRequest {
        function: None,
        unresolved_only: false,
        ..req.clone()
    };
    let report = crate::prove::prove_source(source, filename, &req)?;
    let file = crate::parse_with_modules(source, filename)?;
    // #182: with --since, which guarantees the change gained and lost. The
    // old version is proved the same way; if it no longer compiles, nothing
    // is compared.
    let old_proven: Option<BTreeMap<String, Vec<String>>> = base.as_ref().map(|b| match b.source {
        Some(old) => crate::prove::prove_source(old, filename, &req)
            .map(|r| proven_by_function(&r))
            .unwrap_or_default(),
        None => BTreeMap::new(),
    });
    let types = crate::type_table(source, filename).ok();
    let policy = crate::prove::policy_for(filename, req.level);
    let mut m = manifest(filename, &file, &report, policy.level, base, types.as_ref())?;
    // #182: the last `fastc mutate` result on exactly this source.
    if let Some(root) = req
        .cache_root
        .clone()
        .or_else(|| crate::prove::cache_root_for(std::path::Path::new(filename)))
    {
        let ctx = crate::mutate::record_context(filename, req.budget, req.level);
        let recorded =
            crate::mutate::recorded(&root, &crate::mutate::record_text(source, filename), &ctx);
        for e in &mut m.entries {
            e.strength.mutation = recorded.get(&e.name).cloned();
        }
    }
    let release = crate::prove::verification_for(filename)
        .map(|v| v.policy(true, None).level)
        .filter(|l| req.level.is_none() && *l != policy.level);
    // V3 can only be judged from a run with the SMT tier: V3 builds
    // always run it.
    let judge_v3 = req.smt && crate::discharge::SmtBackend::detect().is_available();
    let check = |level: crate::verify::VerifyLevel| {
        let mut blocking: Vec<(String, String, String, String)> =
            crate::verify::blocking_at(&report, level, &policy)
                .into_iter()
                .map(|o| {
                    (
                        o.id.clone(),
                        o.function.clone(),
                        o.kind.as_str().to_string(),
                        crate::verify::status_word(&o.status).to_string(),
                    )
                })
                .collect();
        // A V3 function whose C still traps (RFC 0014).
        for r in crate::verify::blocking_residual(&report, level, &policy) {
            blocking.push((
                "residual_trap".to_string(),
                r.function.clone(),
                "residual_trap".to_string(),
                "runtime".to_string(),
            ));
        }
        // An unproven `@panics(never)` (#179) or a failing `@example`
        // (#180) fails a build at every level.
        for p in crate::verify::failing_panics(&report) {
            for b in &p.blocking {
                blocking.push((
                    b.id.clone().unwrap_or_else(|| b.kind.to_string()),
                    p.function.clone(),
                    "panics".to_string(),
                    b.status.to_string(),
                ));
            }
        }
        for x in &report.examples {
            let fails = x.status.is_error()
                || (matches!(x.status, crate::examples::ExampleStatus::Unknown(_))
                    && (level == crate::verify::VerifyLevel::V3
                        || x.level == crate::verify::VerifyLevel::V3)
                    && !policy.allow_unknown);
            if fails {
                blocking.push((
                    x.text.clone(),
                    x.function.clone(),
                    "example".to_string(),
                    x.status.as_str().to_string(),
                ));
            }
        }
        // An `@alloc(..)` claim that does not hold fails at every level
        // (#295).
        for a in report.alloc.iter().filter(|a| a.user && !a.proven) {
            for b in &a.blocking {
                blocking.push((
                    b.kind.to_string(),
                    a.function.clone(),
                    "alloc".to_string(),
                    "not_proven".to_string(),
                ));
            }
        }
        // An unproven `@terminates` fails a build at every level; with
        // `require_termination`, so does any function at V3 not proven to
        // terminate (#294).
        for t in report.terminates.iter().filter(|t| {
            !t.proven
                && (t.claimed
                    || (policy.require_termination
                        && t.user
                        && (level == crate::verify::VerifyLevel::V3
                            || t.level == crate::verify::VerifyLevel::V3)))
        }) {
            for b in &t.blocking {
                blocking.push((
                    b.id.clone().unwrap_or_else(|| b.kind.to_string()),
                    t.function.clone(),
                    "termination".to_string(),
                    "not_proven".to_string(),
                ));
            }
        }
        LevelCheck {
            level: level.to_string(),
            blocking,
        }
    };
    m.assumptions = crate::assumptions::ledger(&report, policy.level, &policy);
    m.trusted = crate::assumptions::trusted(&report);
    let mut checks = vec![check(policy.level)];
    if policy.level < crate::verify::VerifyLevel::V3 && judge_v3 {
        checks.push(check(crate::verify::VerifyLevel::V3));
    }
    if judge_v3 {
        let v3 = crate::verify::blocking_at(&report, crate::verify::VerifyLevel::V3, &policy);
        for e in &mut m.entries {
            let mangled = e.name.replace("::", "__");
            e.v3_blocking = Some(
                v3.iter()
                    .filter(|o| crate::verify::owner(o) == mangled)
                    .map(|o| o.id.clone())
                    .collect(),
            );
        }
    }
    if let Some(old) = &old_proven {
        let now = proven_by_function(&report);
        for e in &mut m.entries {
            let before = old.get(&e.name).cloned().unwrap_or_default();
            let after = now.get(&e.name).cloned().unwrap_or_default();
            e.strength.gained = after
                .iter()
                .filter(|g| !before.contains(g))
                .cloned()
                .collect();
            e.strength.lost = before
                .iter()
                .filter(|g| !after.contains(g))
                .cloned()
                .collect();
        }
    }
    m.verification = Verification {
        level: policy.level.to_string(),
        source: crate::prove::level_source(filename, req.level).to_string(),
        release: release.map(|l| l.to_string()),
        allow_unknown: policy.allow_unknown,
        allow_runtime_checks: policy.allow_runtime_checks,
        checks,
    };
    let root = std::path::Path::new(filename)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .and_then(crate::deps::Manifest::find)
        .and_then(|m| m.parent().map(std::path::Path::to_path_buf));
    if let Some(root) = root {
        let since = m.since.clone();
        let (specs, removed) = review_specs(&root, &file, since.as_deref())?;
        m.specs = specs;
        m.specs_removed = removed;
        m.spec_gate = review_gate(&root);
    }
    Ok(m)
}

/// The spec gate's settings of the project at `root` (#214), when it
/// has spec files or a `specs.lock`.
fn review_gate(root: &std::path::Path) -> Option<ReviewGate> {
    if crate::specfile::spec_paths(root).is_empty()
        && !root.join(crate::specgate::LOCK_FILE).exists()
    {
        return None;
    }
    let policy = crate::specgate::GatePolicy::load(root).ok()?;
    let lock = crate::specgate::Lock::read(root).ok()?;
    let mut report = crate::specgate::GateReport::default();
    crate::specgate::compare_policy(&mut report, lock.as_ref(), &policy);
    let cfg = crate::specgate::SpecsConfig {
        approvers: policy.approvers.clone(),
        ..Default::default()
    };
    if let Ok(approvers) = cfg.approvers()
        && !approvers.is_empty()
    {
        crate::specgate::attest(&mut report, lock.as_ref(), &approvers);
    }
    let item = report
        .items
        .iter()
        .find(|i| i.kind == crate::specgate::ItemKind::Policy);
    Some(ReviewGate {
        approval: item.map_or("approved", |i| i.state.as_str()).to_string(),
        changes: item.map(|i| i.notes.clone()).unwrap_or_default(),
        relaxed: policy.relaxed_settings(),
    })
}

/// The spec section of the manifest for the project at `root`: every
/// spec item with the functions of `file` implementing it and its
/// approval state, or with `since`, the items that changed since that
/// git ref (flagged as `spec_diff` sees the change) and those removed.
fn review_specs(
    root: &std::path::Path,
    file: &File,
    since: Option<&str>,
) -> Result<(Vec<ReviewSpec>, Vec<String>), CompileError> {
    use crate::specfile::{SpecFile, SpecSet};
    let has_specs = !crate::specfile::spec_paths(root).is_empty();
    let old_paths = match since {
        Some(r) => {
            crate::specgate::spec_files_at(root, r).map_err(|e| CompileError::parse(e, 0..0, ""))?
        }
        None => Vec::new(),
    };
    if !has_specs && old_paths.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let specs = SpecSet::load_detached(root)?;
    let gate =
        crate::specgate::check(root, &specs, true).map_err(|e| CompileError::parse(e, 0..0, ""))?;
    let mut impls: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, f) in functions(file) {
        if let Some(i) = &f.implements {
            impls.entry(i.display()).or_default().push(name);
        }
    }
    for v in impls.values_mut() {
        v.sort();
    }
    let mut out = Vec::new();
    for sf in &specs.files {
        for item in &sf.file.items {
            let (name, kind) = match item {
                Item::Fn(f) if f.is_pred() => (sf.qualify(&f.name), "pred"),
                Item::Fn(f) => (sf.qualify(&f.name), "fn"),
                Item::TypeAlias(a) => (sf.qualify(&a.name), "type"),
                _ => continue,
            };
            let approval = gate
                .items
                .iter()
                .find(|g| g.name == name)
                .map_or("approved", |g| g.state.as_str())
                .to_string();
            out.push(ReviewSpec {
                implementations: impls.get(&name).cloned().unwrap_or_default(),
                name,
                kind,
                file: sf.path.clone(),
                source: crate::specfile::canonical(item),
                approval,
                change: None,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    let Some(reference) = since else {
        return Ok((out, Vec::new()));
    };

    // The spec files at the base revision.
    let mut old_files = Vec::new();
    for rel in &old_paths {
        let Some(text) = crate::specgate::file_at(root, rel, reference)
            .map_err(|e| CompileError::parse(e, 0..0, ""))?
        else {
            continue;
        };
        let parsed = crate::specfile::parse(&text, rel)?;
        let module: Vec<String> = rel
            .trim_start_matches("specs/")
            .trim_end_matches(".fcs")
            .split('/')
            .map(str::to_string)
            .collect();
        old_files.push(SpecFile {
            path: rel.clone(),
            module,
            file: parsed,
            text,
        });
    }
    let mut old_sources: BTreeMap<String, String> = BTreeMap::new();
    for sf in &old_files {
        for item in &sf.file.items {
            let name = match item {
                Item::Fn(f) => sf.qualify(&f.name),
                Item::TypeAlias(a) => sf.qualify(&a.name),
                _ => continue,
            };
            old_sources.insert(name, crate::specfile::canonical(item));
        }
    }
    // Clause movements, per spec file present in both versions.
    let mut flags: BTreeMap<String, Vec<Flag>> = BTreeMap::new();
    for new_sf in &specs.files {
        let Some(old_sf) = old_files.iter().find(|o| o.path == new_sf.path) else {
            continue;
        };
        let (old, old_types) = crate::specgate::typed_comparable(old_sf);
        let (new, new_types) = crate::specgate::typed_comparable(new_sf);
        let (fns, types) = spec_flags(
            Version {
                file: &old,
                types: old_types.as_ref(),
            },
            Version {
                file: &new,
                types: new_types.as_ref(),
            },
        );
        for (bare, fl) in fns.into_iter().chain(types) {
            flags.entry(new_sf.qualify(&bare)).or_default().extend(fl);
        }
    }
    for spec in &mut out {
        let was = old_sources.get(&spec.name);
        spec.change = Some(SpecChange {
            added: was.is_none(),
            was: was.filter(|w| **w != spec.source).cloned(),
            flags: flags.remove(&spec.name).unwrap_or_default(),
        });
    }
    out.retain(|s| {
        s.change
            .as_ref()
            .is_some_and(|c| c.added || c.was.is_some() || !c.flags.is_empty())
    });
    let now: std::collections::BTreeSet<String> = specs
        .files
        .iter()
        .flat_map(|sf| {
            sf.file
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Fn(f) => Some(sf.qualify(&f.name)),
                    Item::TypeAlias(a) => Some(sf.qualify(&a.name)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let removed = old_sources
        .keys()
        .filter(|k| !now.contains(*k))
        .cloned()
        .collect();
    Ok((out, removed))
}

/// Clause movements per function: `spec_diff` in both directions. The
/// reverse comparison turns "the old contract does not imply the new
/// one" into the non-breaking flags.
fn spec_flags(old: Version<'_>, new: Version<'_>) -> (FlagMap, FlagMap) {
    let mut out: FlagMap = BTreeMap::new();
    let mut types: FlagMap = BTreeMap::new();
    let mut add = |f: SpecFinding, forward: bool| {
        let kind = match (f.kind, forward) {
            (WeakeningKind::EnsuresWeakened, true) => "ensures-weakened",
            (WeakeningKind::RequiresStrengthened, true) => "requires-strengthened",
            (WeakeningKind::RefinementWeakened, true) => "refinement-weakened",
            (WeakeningKind::EnsuresWeakened, false) => "ensures-strengthened",
            (WeakeningKind::RequiresStrengthened, false) => "requires-weakened",
            (WeakeningKind::RefinementWeakened, false) => "refinement-strengthened",
            (WeakeningKind::ExampleRemoved, true) => "example-removed",
            (WeakeningKind::ExampleRemoved, false) => "example-added",
            (WeakeningKind::PanicsRemoved, true) => "panics-removed",
            (WeakeningKind::PanicsRemoved, false) => "panics-added",
        };
        // A refined type is both a promise (to readers of its values) and
        // a requirement (on everything flowing in): a change either way
        // can break code.
        let breaking = forward || f.kind == WeakeningKind::RefinementWeakened;
        let detail = if forward {
            f.detail.clone()
        } else {
            match f.kind {
                WeakeningKind::EnsuresWeakened => {
                    "the old contract did not promise this; callers get more".to_string()
                }
                WeakeningKind::RequiresStrengthened => {
                    "the new @requires accept inputs this old clause rejected".to_string()
                }
                WeakeningKind::RefinementWeakened => {
                    "the new predicate rules out a value the old one admitted; every value \
                     flowing into the type must now satisfy it"
                        .to_string()
                }
                WeakeningKind::ExampleRemoved => {
                    "new example: the contract must pin this input down".to_string()
                }
                WeakeningKind::PanicsRemoved => {
                    "new @panics(never): every trap site must be proven unreachable".to_string()
                }
            }
        };
        let target = if f.kind == WeakeningKind::RefinementWeakened {
            &mut types
        } else {
            &mut out
        };
        target.entry(f.function.clone()).or_default().push(Flag {
            kind,
            breaking,
            method: f.method.as_str(),
            clause: f.clause.clone(),
            detail,
            // For a breaking change the model shows what callers lose; for
            // a strengthening it would only show a value that is now ruled
            // out, which is noise in a review.
            counterexample: if forward {
                f.counterexample.clone()
            } else {
                None
            },
        });
    };
    for f in crate::spec_diff::spec_weakenings(old, new, true) {
        add(f, true);
    }
    for f in crate::spec_diff::spec_weakenings(new, old, true) {
        add(f, false);
    }
    (out, types)
}

/// Flags by function (or refined type) name.
type FlagMap = BTreeMap<String, Vec<Flag>>;

fn status_text(o: &Obligation) -> String {
    let mut s = match &o.tier {
        Some(t) => format!("{} ({})", o.status, t),
        None => o.status.clone(),
    };
    if !o.counterexample.is_empty() {
        let cx: Vec<String> = o
            .counterexample
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        s.push_str(&format!(", counterexample {}", cx.join(" ")));
    }
    s
}

fn ob_json(o: &Obligation) -> serde_json::Value {
    let mut v = serde_json::json!({
        "kind": o.kind,
        "id": o.id,
        "goal": o.goal,
        "status": o.status,
    });
    if let Some(t) = &o.tier {
        v["tier"] = t.clone().into();
    }
    if let Some(c) = &o.callee {
        v["callee"] = c.clone().into();
    }
    if !o.counterexample.is_empty() {
        v["counterexample"] = model_json(&o.counterexample);
    }
    v
}

fn model_json(model: &BTreeMap<String, String>) -> serde_json::Value {
    serde_json::Value::Object(
        model
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    serde_json::from_str(v).unwrap_or_else(|_| v.clone().into()),
                )
            })
            .collect(),
    )
}

impl Manifest {
    /// Functions whose contract moved in a way that breaks callers.
    pub fn breaking(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| {
                e.change
                    .as_ref()
                    .is_some_and(|c| c.spec.iter().any(|f| f.breaking))
            })
            .count()
    }

    /// The JSON manifest (`fastc.review.v1`).
    pub fn to_json(&self) -> serde_json::Value {
        let entries: Vec<serde_json::Value> = self
            .entries
            .iter()
            .map(|e| {
                let mut v = serde_json::json!({
                    "name": e.name,
                    "signature": e.signature,
                    "capabilities": e.capabilities,
                    "verify": e.verify,
                    "implements": e.implements,
                    "level": e.level,
                    "v3_blocking": e.v3_blocking,
                    "requires": e.requires.iter().map(ob_json).collect::<Vec<_>>(),
                    "ensures": e.ensures.iter().map(ob_json).collect::<Vec<_>>(),
                    "call_sites": e.call_sites.iter().map(ob_json).collect::<Vec<_>>(),
                    "body_obligations": e.body.iter().map(ob_json).collect::<Vec<_>>(),
                    "trust": e.trust.json(),
                    "strength": strength_json(&e.strength),
                });
                if !e.examples.is_empty() {
                    v["examples"] = e.examples.iter().map(|x| x.to_json()).collect();
                }
                if let Some(p) = &e.panics {
                    v["panics"] = p.to_json();
                }
                if e.stub {
                    v["stub"] = true.into();
                }
                if let Some(a) = &e.alloc {
                    v["alloc"] = a.to_json();
                }
                if let Some(t) = &e.termination {
                    v["termination"] = t.to_json();
                }
                if let Some(c) = &e.change {
                    let spec: Vec<serde_json::Value> = c
                        .spec
                        .iter()
                        .map(|f| {
                            let mut j = serde_json::json!({
                                "kind": f.kind,
                                "breaking": f.breaking,
                                "method": f.method,
                                "clause": f.clause,
                                "detail": f.detail,
                            });
                            if let Some(m) = &f.counterexample {
                                j["counterexample"] = model_json(m);
                            }
                            j
                        })
                        .collect();
                    v["change"] = serde_json::json!({
                        "added": c.added,
                        "signature": c.signature,
                        "contracts": c.contracts,
                        "verify": c.verify,
                        "implements": c.implements,
                        "capabilities_added": c.capabilities_added,
                        "capabilities_removed": c.capabilities_removed,
                        "externs_added": c.externs_added,
                        "old_requires": c.old_requires,
                        "old_ensures": c.old_ensures,
                        "spec": spec,
                    });
                }
                v
            })
            .collect();
        let t = &self.totals;
        let mut v = serde_json::json!({
            "schema": "fastc.review.v1",
            "file": self.file,
            "summary": {
                "functions": t.functions,
                "obligations": t.obligations,
                "proven": t.proven,
                "runtime": t.runtime,
                "unknown": t.unknown,
                "disproved": t.disproved,
            },
            "functions": entries,
        });
        v["assumptions"] = crate::assumptions::ledger_json(&self.assumptions);
        v["trusted"] = self
            .trusted
            .iter()
            .map(|t| serde_json::json!({"component": t.component, "detail": t.detail}))
            .collect();
        v["lints"] = self.lints.iter().map(|l| l.json()).collect();
        v["externs"] = self
            .externs
            .iter()
            .map(|e| serde_json::json!({"name": e.name, "abi": e.abi, "signature": e.signature}))
            .collect();
        let vf = &self.verification;
        v["verification"] = serde_json::json!({
            "level": vf.level,
            "level_source": vf.source,
            "release_level": vf.release,
            "allow_unknown": vf.allow_unknown,
            "allow_runtime_checks": vf.allow_runtime_checks,
            "checks": vf.checks.iter().map(|c| serde_json::json!({
                "level": c.level,
                "passes": c.blocking.is_empty(),
                "blocking": c.blocking.iter().map(|(id, f, clause, status)| serde_json::json!({
                    "id": id, "function": f, "clause": clause, "status": status,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        v["refined_types"] = self
            .refined_types
            .iter()
            .map(|t| {
                let mut j = serde_json::json!({"name": t.name, "definition": t.definition});
                if self.since.is_some() {
                    j["added"] = t.added.into();
                    j["was"] = t.was.clone().into();
                    j["spec"] = t
                        .spec
                        .iter()
                        .map(|f| {
                            serde_json::json!({
                                "kind": f.kind,
                                "breaking": f.breaking,
                                "method": f.method,
                                "clause": f.clause,
                                "detail": f.detail,
                            })
                        })
                        .collect();
                }
                j
            })
            .collect();
        let flag_json = |f: &Flag| {
            let mut j = serde_json::json!({
                "kind": f.kind,
                "breaking": f.breaking,
                "method": f.method,
                "clause": f.clause,
                "detail": f.detail,
            });
            if let Some(m) = &f.counterexample {
                j["counterexample"] = model_json(m);
            }
            j
        };
        v["specs"] = self
            .specs
            .iter()
            .map(|sp| {
                let mut j = serde_json::json!({
                    "name": sp.name,
                    "kind": sp.kind,
                    "file": sp.file,
                    "source": sp.source,
                    "implementations": sp.implementations,
                    "approval": sp.approval,
                });
                if let Some(c) = &sp.change {
                    j["change"] = serde_json::json!({
                        "added": c.added,
                        "was": c.was,
                        "spec": c.flags.iter().map(flag_json).collect::<Vec<_>>(),
                    });
                }
                j
            })
            .collect();
        if let Some(g) = &self.spec_gate {
            v["spec_gate"] = serde_json::json!({
                "approval": g.approval,
                "changes": g.changes,
                "relaxed": g.relaxed,
            });
        }
        if let Some(since) = &self.since {
            v["since"] = since.clone().into();
            v["specs_removed"] = self.specs_removed.clone().into();
            v["removed"] = self.removed.clone().into();
            v["capability_grants"] = self
                .grants
                .iter()
                .map(|(f, c)| serde_json::json!({"function": f, "capability": c}))
                .collect();
        }
        v
    }

    /// The markdown manifest.
    pub fn to_markdown(&self) -> String {
        let mut s = String::new();
        let t = &self.totals;
        let _ = writeln!(s, "# Review manifest: `{}`\n", self.file);
        let _ = writeln!(
            s,
            "{} functions, {} obligations: {} proven, {} runtime, {} unknown, {} disproved.\n",
            t.functions, t.obligations, t.proven, t.runtime, t.unknown, t.disproved
        );
        write_verification(&mut s, &self.verification);
        write_assumptions(&mut s, self);
        if let Some(since) = &self.since {
            let _ = writeln!(
                s,
                "Changes since `{}`: {} function(s) with a new or changed signature, contract, \
                 capabilities or `@verify` level; {} removed.\n",
                since,
                self.entries.len(),
                self.removed.len()
            );
            if !self.grants.is_empty() {
                let _ = writeln!(s, "## New capability grants\n");
                for (f, c) in &self.grants {
                    let verb = if c == "caps::init" { "calls" } else { "takes" };
                    let _ = writeln!(s, "- `{}` {} `{}`", f, verb, c);
                }
                s.push('\n');
            }
            if !self.removed.is_empty() {
                let _ = writeln!(s, "## Removed\n");
                for f in &self.removed {
                    let _ = writeln!(s, "- `{}`", f);
                }
                s.push('\n');
            }
        }
        write_trust(&mut s, self);
        write_lints(&mut s, self);
        if !self.specs.is_empty() || !self.specs_removed.is_empty() || self.spec_gate.is_some() {
            write_specs(&mut s, self);
        }
        if !self.refined_types.is_empty() {
            let _ = writeln!(s, "## Refined types\n");
            for t in &self.refined_types {
                let mut line = format!("- `{}`", t.definition);
                if t.added {
                    line.push_str(" (new)");
                }
                if let Some(was) = &t.was {
                    line.push_str(&format!(" (was `{}`)", was));
                }
                let _ = writeln!(s, "{}", line);
                for f in &t.spec {
                    let _ = writeln!(
                        s,
                        "  - **{}**{} ({}): {}",
                        f.kind,
                        if f.breaking { ", breaking" } else { "" },
                        f.method,
                        f.detail
                    );
                }
            }
            s.push('\n');
        }
        for e in &self.entries {
            let _ = writeln!(s, "## `{}`\n", e.name);
            let _ = writeln!(s, "```fastc\n{}\n```\n", e.signature);
            if let Some(c) = &e.change {
                write_change(&mut s, c);
            }
            let caps = if e.capabilities.is_empty() {
                "none".to_string()
            } else {
                e.capabilities
                    .iter()
                    .map(|c| format!("`{}`", c))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if let Some(spec) = &e.implements {
                let _ = writeln!(
                    s,
                    "- Implements spec `{}`: its @requires and @ensures below include the spec's",
                    spec
                );
            }
            let _ = writeln!(s, "- Capabilities: {}", caps);
            if let Some(line) = trust_line(&e.trust) {
                let _ = writeln!(s, "- {}", line);
            }
            let _ = writeln!(
                s,
                "- Verification level: {}{}{}",
                e.level,
                match &e.verify {
                    Some(v) => format!(" (`@verify({})`)", v),
                    None => String::new(),
                },
                match &e.v3_blocking {
                    Some(b) if b.is_empty() => "; at V3: passes".to_string(),
                    Some(b) => format!(
                        "; at V3: not proven: {}",
                        b.iter()
                            .map(|id| format!("`{}`", id))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    None => String::new(),
                }
            );
            let _ = writeln!(s, "- {}", strength_line(&e.strength));
            if e.stub {
                let _ = writeln!(
                    s,
                    "- **@stub**: an unfinished implementation (its runtime checks stay in; V3 \
                     and release builds fail until it is implemented)"
                );
            }
            if let Some(p) = &e.panics {
                if p.deferred() {
                    let _ = writeln!(
                        s,
                        "- Panics: `@panics(never)` deferred until a @stub is implemented:"
                    );
                    for b in &p.blocking {
                        let _ = writeln!(s, "  - {}", b.describe());
                    }
                } else if p.proven {
                    let _ = writeln!(
                        s,
                        "- Panics: never (proven: no reachable trap){}",
                        if p.assumes.is_empty() {
                            String::new()
                        } else {
                            format!("; assumes {}", p.assumes.join(", "))
                        }
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "- Panics: `@panics(never)` NOT proven, {} trap site(s) may be reachable:",
                        p.blocking.len()
                    );
                    for b in &p.blocking {
                        let _ = writeln!(s, "  - {}", b.describe());
                    }
                }
            }
            if let Some(a) = &e.alloc {
                let _ = writeln!(s, "- Allocation: {}", a.summary());
            }
            if let Some(t) = &e.termination {
                let claim = if t.claimed { "`@terminates` " } else { "" };
                let _ = writeln!(s, "- Termination: {}{}", claim, t.summary());
                for b in t.blocking.iter().skip(1) {
                    let _ = writeln!(s, "  - {}", b.describe());
                }
            }
            if !e.examples.is_empty() {
                let _ = writeln!(s, "- Examples:");
                for x in &e.examples {
                    let _ = writeln!(s, "  - {}", x.describe());
                }
            }
            write_obligations(&mut s, "Requires", Some("requires"), &e.requires);
            write_obligations(&mut s, "Ensures", Some("ensures"), &e.ensures);
            if !e.call_sites.is_empty() {
                write_obligations(&mut s, "Call sites", None, &e.call_sites);
            }
            if !e.body.is_empty() {
                write_obligations(&mut s, "In the body", None, &e.body);
            }
            s.push('\n');
        }
        s.trim_end().to_string() + "\n"
    }
}

/// Proven obligations per function (display name), as `kind goal`, for
/// the gained / lost comparison of `--since`.
fn proven_by_function(r: &DischargeReport) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for o in r
        .obligations
        .iter()
        .filter(|o| matches!(o.status, Status::Proven { .. }))
    {
        let name = crate::prove::display_name(&crate::verify::owner(o));
        let what = match o.kind {
            ObligationKind::CallSite => format!(
                "call_site {} for {}",
                crate::fmt::expr_to_source(&o.expr),
                o.function.rsplit("->").next().unwrap_or("")
            ),
            k => format!("{} {}", k.as_str(), crate::fmt::expr_to_source(&o.expr)),
        };
        out.entry(name).or_default().push(what);
    }
    out
}

/// The JSON of a spec-strength block.
fn strength_json(st: &Strength) -> serde_json::Value {
    serde_json::json!({
        "proven": st.proven,
        "runtime": st.runtime,
        "entry_checks_proven": st.entry_checks_proven,
        "entry_checks_removed": st.entry_checks_removed,
        "unknown": st.unknown,
        "disproved": st.disproved,
        "lints": st.lints.iter().map(|l| l.json()).collect::<Vec<_>>(),
        "unconstrained_outputs": st.unconstrained,
        "mutation": st.mutation.as_ref().map(|m| serde_json::json!({
            "killed": m.killed,
            "survived": m.survived,
        })),
        "gained": st.gained,
        "lost": st.lost,
    })
}

/// `Spec strength: ...`, one line.
fn strength_line(st: &Strength) -> String {
    let runtime = st.runtime - st.entry_checks_proven - st.entry_checks_removed;
    let mut counts = vec![format!("{} proven", st.proven)];
    for (n, label) in [
        (st.entry_checks_proven, "(callers proven)"),
        (st.entry_checks_removed, "removed"),
    ] {
        if n > 0 {
            let plural = if n == 1 { "" } else { "s" };
            counts.push(format!("{n} entry check{plural} {label}"));
        }
    }
    if runtime > 0 || st.runtime == 0 {
        counts.push(format!("{runtime} runtime"));
    }
    counts.push(format!(
        "{} unknown, {} disproved",
        st.unknown, st.disproved
    ));
    let mut parts = vec![counts.join(", ")];
    match &st.mutation {
        Some(m) => parts.push(format!(
            "mutation: {} killed, {} survived",
            m.killed, m.survived
        )),
        None => parts.push("mutation: not run on this source".to_string()),
    }
    if !st.lints.is_empty() {
        parts.push(format!(
            "lints: {}",
            st.lints
                .iter()
                .map(|l| format!("{} {}", l.code, l.name))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !st.unconstrained.is_empty() {
        parts.push(format!(
            "unconstrained: {}",
            st.unconstrained
                .iter()
                .map(|u| format!("`{}`", u))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut line = format!("Spec strength: {}", parts.join("; "));
    let code = |v: &[String]| {
        v.iter()
            .map(|g| format!("`{}`", g))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !st.gained.is_empty() {
        line.push_str(&format!("\n- Newly proven: {}", code(&st.gained)));
    }
    if !st.lost.is_empty() {
        line.push_str(&format!("\n- **No longer proven**: {}", code(&st.lost)));
    }
    line
}

/// The "Contracts that mislead" section (#182).
fn write_lints(s: &mut String, m: &Manifest) {
    if m.lints.is_empty() {
        return;
    }
    let _ = writeln!(s, "## Contracts that mislead\n");
    let _ = writeln!(
        s,
        "These contracts verify, or would, but say less than they appear to. They are \
         warnings for the contract's owner, not failures; strengthening a contract is a \
         specification change.\n"
    );
    for l in &m.lints {
        let _ = writeln!(s, "- {}", l.render().trim_start_matches("warning"));
    }
    s.push('\n');
}

/// One line on what a function does outside the guarantees, or `None`
/// when it stays in safe fastC (#178).
fn trust_line(t: &crate::trust_surface::FnTrust) -> Option<String> {
    let code = |v: &[String]| {
        v.iter()
            .map(|n| format!("`{}`", n))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = Vec::new();
    if t.is_unsafe {
        parts.push("declared `unsafe fn`".to_string());
    }
    if t.unsafe_blocks > 0 {
        parts.push(format!("{} `unsafe` block(s)", t.unsafe_blocks));
    }
    if !t.calls_extern.is_empty() {
        parts.push(format!("calls extern {}", code(&t.calls_extern)));
    }
    let indirect: Vec<String> = t
        .reaches_extern
        .iter()
        .filter(|n| !t.calls_extern.contains(n))
        .cloned()
        .collect();
    if !indirect.is_empty() {
        parts.push(format!(
            "reaches extern {} through its callees",
            code(&indirect)
        ));
    }
    if !t.reaches_unsafe.is_empty() {
        parts.push(format!(
            "calls functions with `unsafe` code: {}",
            code(&t.reaches_unsafe)
        ));
    }
    (!parts.is_empty()).then(|| format!("**Outside the guarantees**: {}", parts.join("; ")))
}

/// The FFI section (#178): extern functions and the functions using them.
/// The "Assumptions" section (#183), before any contract: what every
/// verdict below is conditional on.
fn write_assumptions(s: &mut String, m: &Manifest) {
    let _ = writeln!(
        s,
        "## Assumptions
"
    );
    if !m.trusted.is_empty() {
        let _ = writeln!(
            s,
            "Trusted: {}.
",
            m.trusted
                .iter()
                .map(|t| t.component)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if m.assumptions.is_empty() {
        let _ = writeln!(
            s,
            "None: no extern function, no `unsafe` code, nothing left to a runtime check \
             and no callee below V2.\n"
        );
        return;
    }
    let _ = writeln!(
        s,
        "The verdicts below hold only if these hold ({}):\n",
        crate::assumptions::summary(&m.assumptions)
    );
    for a in &m.assumptions {
        let who = a
            .function
            .as_deref()
            .map_or("package".to_string(), |f| format!("`{}`", f));
        let mut line = format!("- {}: **{}** `{}`", who, a.kind.as_str(), a.subject);
        if let Some(via) = &a.via {
            line.push_str(&format!(" ({})", via));
        }
        if !a.detail.is_empty() {
            line.push_str(&format!(": {}", a.detail));
        }
        let _ = writeln!(s, "{}", line);
    }
    s.push('\n');
}

fn write_trust(s: &mut String, m: &Manifest) {
    let users: Vec<&Entry> = m
        .entries
        .iter()
        .filter(|e| e.trust.is_trusted_code())
        .collect();
    if m.externs.is_empty() && users.is_empty() {
        return;
    }
    let _ = writeln!(
        s,
        "## FFI and unsafe code
"
    );
    let _ = writeln!(
        s,
        "Extern functions have no contracts and no capability checks, and `unsafe` code is \
         outside what the verifier checks: what they do is trusted, not proven.\n"
    );
    if !m.externs.is_empty() {
        let _ = writeln!(
            s,
            "{}:\n",
            if m.since.is_some() {
                "New extern functions"
            } else {
                "Extern functions"
            }
        );
        for e in &m.externs {
            let _ = writeln!(s, "- `{}`: `extern \"{}\" {}`", e.name, e.abi, e.signature);
        }
        s.push('\n');
    }
    if !users.is_empty() {
        let _ = writeln!(s, "Functions that use them:\n");
        for e in users {
            if let Some(line) = trust_line(&e.trust) {
                let line = line.trim_start_matches("**Outside the guarantees**: ");
                let _ = writeln!(s, "- `{}`: {}", e.name, line);
            }
        }
        s.push('\n');
    }
}

/// The spec section (#24): spec items, who implements them, approval.
fn write_specs(s: &mut String, m: &Manifest) {
    let _ = writeln!(s, "## Specs\n");
    if m.since.is_none() {
        let _ = writeln!(
            s,
            "Spec items from specs/, with the functions implementing them and their approval \
             in specs.lock. Review these first: the implementations are checked against them.\n"
        );
    }
    for sp in &m.specs {
        let mut title = format!("### `{}` ({}, {})", sp.name, sp.kind, sp.file);
        if let Some(c) = &sp.change
            && c.added
        {
            title.push_str(" (new)");
        }
        let _ = writeln!(s, "{}\n", title);
        let _ = writeln!(s, "```fastc\n{}```\n", sp.source);
        if let Some(c) = &sp.change {
            if let Some(was) = &c.was {
                let _ = writeln!(s, "Was:\n\n```fastc\n{}```\n", was);
            }
            for f in &c.flags {
                let _ = writeln!(
                    s,
                    "- **{}**{} ({}) `{}`: {}",
                    f.kind,
                    if f.breaking { ", breaking" } else { "" },
                    f.method,
                    f.clause,
                    f.detail
                );
                if let Some(model) = &f.counterexample {
                    let cx: Vec<String> = model
                        .iter()
                        .map(|(k, v)| format!("{} = {}", k, v))
                        .collect();
                    let _ = writeln!(s, "  - counterexample: `{}`", cx.join(", "));
                }
            }
        }
        if sp.kind == "fn" {
            let impls = if sp.implementations.is_empty() {
                "nothing".to_string()
            } else {
                sp.implementations
                    .iter()
                    .map(|f| format!("`{}`", f))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let _ = writeln!(s, "- Implemented by: {}", impls);
        }
        let _ = writeln!(s, "- Approval (specs.lock): {}\n", sp.approval);
    }
    if !m.specs_removed.is_empty() {
        let _ = writeln!(s, "Removed spec items:\n");
        for r in &m.specs_removed {
            let _ = writeln!(s, "- `{}`", r);
        }
        s.push('\n');
    }
    if let Some(g) = &m.spec_gate {
        // #214: the gate's own settings, and (a reviewer must see them,
        // #185) every one looser than the default.
        let mut line = format!(
            "Gate settings (fastc.toml, approval in specs.lock): {}",
            g.approval
        );
        if !g.changes.is_empty() {
            line.push_str(&format!(" ({})", g.changes.join("; ")));
        }
        let _ = writeln!(s, "{}.", line);
        if !g.relaxed.is_empty() {
            let _ = writeln!(
                s,
                "**Relaxed gate settings**: {}.",
                g.relaxed
                    .iter()
                    .map(|r| format!("`{}`", r))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        s.push('\n');
    }
}

fn write_change(s: &mut String, c: &Change) {
    let mut what = Vec::new();
    if c.added {
        what.push("new function".to_string());
    }
    if c.signature {
        what.push("signature changed".to_string());
    }
    if c.contracts {
        what.push("contract changed".to_string());
    }
    if c.implements {
        what.push("`@implements` changed".to_string());
    }
    if c.verify {
        what.push("`@verify` changed".to_string());
    }
    if !c.capabilities_added.is_empty() {
        what.push(format!("gained {}", c.capabilities_added.join(", ")));
    }
    if !c.capabilities_removed.is_empty() {
        what.push(format!("dropped {}", c.capabilities_removed.join(", ")));
    }
    if !c.externs_added.is_empty() {
        what.push(format!("now reaches extern {}", c.externs_added.join(", ")));
    }
    if !what.is_empty() {
        let _ = writeln!(s, "- **Change:** {}", what.join("; "));
    }
    for f in &c.spec {
        let _ = write!(
            s,
            "- **{}**{} ({}): `{}`: {}",
            f.kind,
            if f.breaking { ", breaking" } else { "" },
            f.method,
            f.clause,
            f.detail
        );
        if let Some(m) = &f.counterexample {
            let cx: Vec<String> = m.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            let _ = write!(s, " (counterexample {})", cx.join(" "));
        }
        s.push('\n');
    }
    if c.contracts && !c.added {
        let was: Vec<String> = c
            .old_requires
            .iter()
            .map(|r| format!("`@requires({})`", r))
            .chain(c.old_ensures.iter().map(|r| format!("`@ensures({})`", r)))
            .collect();
        let _ = writeln!(
            s,
            "- Was: {}",
            if was.is_empty() {
                "no contract".to_string()
            } else {
                was.join(", ")
            }
        );
    }
}

/// The "checked at" paragraph: the level, where it came from, and the
/// verdicts.
fn write_verification(s: &mut String, v: &Verification) {
    if v.level.is_empty() {
        return;
    }
    let mut line = format!("Checked at {}", v.level);
    match v.source.as_str() {
        "" => {}
        "argument" => line.push_str(" (set by `--level`)"),
        src => line.push_str(&format!(" ({})", src)),
    }
    if let Some(r) = &v.release {
        line.push_str(&format!("; `fastc build --release` checks at {}", r));
    }
    // A relaxed setting a reviewer must see (#185): with it, V3 passes
    // with `unknown` obligations left to their runtime checks.
    if v.allow_unknown {
        line.push_str(
            ". **`allow_unknown = true`** (fastc.toml [verification]): an `unknown` obligation \
             passes V3 with its runtime check",
        );
    }
    // RFC 0014: with it, V3 passes with safety checks left at runtime.
    if v.allow_runtime_checks {
        line.push_str(
            ". **`allow_runtime_checks = true`** (fastc.toml [verification]): an unproven \
             safety check or library precondition passes V3 with its runtime check",
        );
    }
    let _ = writeln!(s, "{}.\n", line);
    for c in &v.checks {
        if c.blocking.is_empty() {
            let _ = writeln!(s, "- `--level {}`: passes", c.level);
        } else {
            let list: Vec<String> = c
                .blocking
                .iter()
                .map(|(id, f, clause, status)| {
                    format!("`{}` ({} in `{}`, {})", id, clause, f, status)
                })
                .collect();
            let _ = writeln!(
                s,
                "- `--level {}`: fails, {} obligation(s) not proven: {}",
                c.level,
                c.blocking.len(),
                list.join(", ")
            );
        }
    }
    if !v.checks.is_empty() {
        s.push('\n');
    }
}

fn write_obligations(s: &mut String, title: &str, attr: Option<&str>, obs: &[Obligation]) {
    if obs.is_empty() {
        let _ = writeln!(s, "- {}: none", title);
        return;
    }
    let _ = writeln!(s, "- {}:", title);
    for o in obs {
        let goal = match (&o.callee, attr) {
            (Some(c), _) => format!("`{}` for `{}`", o.goal, c),
            (None, Some(a)) => format!("`@{}({})`", a, o.goal),
            (None, None) => match o.kind {
                "assert" => format!("`@assert({})`", o.goal),
                "invariant_entry" => format!("`@invariant({})` on entry", o.goal),
                "invariant_preserved" => format!("`@invariant({})` preserved", o.goal),
                "refinement" => format!("refinement `{}`", o.goal),
                _ => format!("`{}`", o.goal),
            },
        };
        let _ = writeln!(
            s,
            "  - {}: {}, {}",
            goal,
            o.id.as_deref().unwrap_or("no obligation"),
            status_text(o)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_is_canonical() {
        let src = "fn f(a: i32,   b: ref(CapFsRead)) -> u32 { return cast(u32, a); }";
        let file = crate::parse(src, "t.fc").unwrap();
        let Item::Fn(f) = &file.items[0] else {
            panic!("not a function")
        };
        assert_eq!(signature(f), "fn f(a: i32, b: ref(CapFsRead)) -> u32");
    }
}
