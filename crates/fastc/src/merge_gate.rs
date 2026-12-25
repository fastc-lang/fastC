//! `fastc merge-gate` (#232): may this change be merged? The check an
//! orchestrator, a merge queue or CI runs before it merges an agent's
//! branch, and that an agent runs before it hands its work back.
//!
//! The gate compares the working tree (the candidate: a branch checkout,
//! or the merge result in CI) with the merge base of `--base`:
//!
//! 1. `approvals`: what `fastc spec check --since <merge base>` checks
//!    about approvals: no approval added in the change without a sign-off,
//!    approvers and gate settings unchanged, every spec item approved and
//!    its lock entry intact.
//! 2. `protected-files`: the change touches neither `specs/`, `specs.lock`
//!    nor `fastc.toml`. A human's spec change passes with
//!    `--allow-spec-changes`, and then only through `approvals`.
//! 3. `contracts`: in each changed source file, no function's contract got
//!    weaker (as `fastc diff --deny-weakening`), no `@verify` went below
//!    the level it had, no `@stub` or `unsafe` was added, no `@implements`
//!    was removed or retargeted, and no `extern` block was added.
//! 4. `orders`: every finished work order (a spec function with an
//!    implementation that is not `@stub`) passes its gate,
//!    `fastc verify --level V3 --only ID`, with its tests. The orders named
//!    with `--order` must be among them. Unfinished orders are listed, not
//!    failed: parallel work merges one order at a time.
//! 5. `tests`: every test that reaches no `@stub` function passes (at V2
//!    at most while a stub is left, since a V3 build fails on a stub).
//! 6. `verify` (with `--full`): `fastc verify --level V3 --no-run` on the
//!    whole project, for the last merge, when no order is unfinished.
//!
//! The gate needs `git`, and Z3 for the proofs. It runs project tests.

use crate::{ast, plan, specfile, specgate, verify::VerifyLevel, verify_all};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// What to check.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The branch or commit the change will be merged into.
    pub base: String,
    /// Orders the change claims to finish; each must pass.
    pub orders: Vec<String>,
    /// Let `specs/`, `specs.lock` and `fastc.toml` change, subject to the
    /// approvals check (a person's spec change, signed).
    pub allow_spec_changes: bool,
    /// Also run the whole-project `fastc verify --level V3 --no-run`,
    /// with this `fastc` binary.
    pub full: Option<PathBuf>,
    /// Build the tests with ASan and UBSan.
    pub sanitize: bool,
}

/// One check of the gate.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub summary: String,
    /// What needs action, one line each.
    pub items: Vec<String>,
}

/// One work order as the gate saw it.
#[derive(Debug, Clone, Serialize)]
pub struct OrderResult {
    pub id: String,
    pub status: &'static str,
    /// Named with `--order`.
    pub requested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

/// The gate's verdict (`fastc.merge_gate.v1`).
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub base: String,
    pub merge_base: String,
    pub passes: bool,
    /// Files that differ from the merge base, relative to the project.
    pub changed: Vec<String>,
    pub checks: Vec<Check>,
    pub orders: Vec<OrderResult>,
    /// Orders that are not finished yet.
    pub remaining: Vec<String>,
    /// What to do next, one line.
    pub next: String,
}

/// Files under these paths are the specification and the gate's own
/// settings: people change them, agents don't.
pub fn is_protected(rel: &str) -> bool {
    rel == specgate::LOCK_FILE
        || rel == "fastc.toml"
        || rel.starts_with(&format!("{}/", specfile::SPEC_DIR))
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The merge base of `base` and `HEAD`, and the files (relative to
/// `root`) that differ between it and the working tree, untracked files
/// included.
pub fn changed_files(root: &Path, base: &str) -> Result<(String, Vec<String>), String> {
    if base.starts_with('-') {
        return Err("invalid git reference".into());
    }
    let commit = format!("{base}^{{commit}}");
    git(root, &["rev-parse", "--verify", "--quiet", &commit])
        .map_err(|_| format!("`{base}` is not a commit in this repository"))?;
    let mb = git(root, &["merge-base", base, "HEAD"])?.trim().to_string();
    let mut files: BTreeSet<String> = git(
        root,
        &["diff", "--name-only", "--no-renames", "--relative", &mb],
    )?
    .lines()
    .map(str::to_string)
    .collect();
    files.extend(
        git(root, &["ls-files", "--others", "--exclude-standard"])?
            .lines()
            .map(str::to_string),
    );
    files.retain(|f| !f.is_empty());
    Ok((mb, files.into_iter().collect()))
}

fn approvals(root: &Path, mb: &str) -> Check {
    let mut items = Vec::new();
    let mut cfg = crate::deps::Manifest::load(&root.join("fastc.toml"))
        .map(|m| m.specs)
        .unwrap_or_default();
    let base_approvers = match specgate::approvers_at(root, mb) {
        Ok(a) => a,
        Err(e) => return fail("approvals", e),
    };
    let signed = !base_approvers.is_empty();
    if signed {
        if base_approvers != cfg.approvers {
            items.push(
                "`[specs] approvers` in fastc.toml changed; approvals are checked against \
                 the list at the base"
                    .to_string(),
            );
        }
        cfg.approvers = base_approvers;
    }
    match specgate::policy_changes_since(root, mb) {
        Ok(changes) => items.extend(
            changes
                .into_iter()
                .map(|c| format!("the gate's setting changed: {}", c.line)),
        ),
        Err(e) => return fail("approvals", e),
    }
    let specs = match specfile::SpecSet::load_detached(root) {
        Ok(s) => s,
        Err(e) => return fail("approvals", specgate::render_error(&e)),
    };
    match specgate::lock_changes_since(root, mb, Some(&specs), true) {
        Ok(changes) => items.extend(
            changes
                .into_iter()
                .filter(|c| c.needs_signoff(signed))
                .map(|c| format!("{}: needs a human sign-off", c.line)),
        ),
        Err(e) => return fail("approvals", e),
    }
    match specgate::Lock::read(root) {
        Ok(Some(lock)) => {
            match specgate::gate_report(root, Some(&lock), &specs, true, &cfg) {
                Ok(report) => {
                    items.extend(report.tampered.iter().map(|t| {
                        format!("{}: entry for `{t}` edited by hand", specgate::LOCK_FILE)
                    }));
                    items.extend(
                        report
                            .unapproved()
                            .map(|i| format!("`{}` is {}", i.name, i.explanation())),
                    );
                }
                Err(e) => return fail("approvals", e),
            }
        }
        Ok(None) if specs.specs().is_empty() => {}
        Ok(None) => items.push(format!("no {}", specgate::LOCK_FILE)),
        Err(e) => return fail("approvals", e),
    }
    let ok = items.is_empty();
    Check {
        name: "approvals",
        ok,
        summary: if ok {
            "every spec item approved; no approval or gate setting changed without a sign-off"
                .into()
        } else {
            format!("{} problem(s) with spec approvals", items.len())
        },
        items,
    }
}

fn fail(name: &'static str, e: String) -> Check {
    Check {
        name,
        ok: false,
        summary: "could not be checked".into(),
        items: vec![e],
    }
}

fn protected(changed: &[String], allow: bool) -> Check {
    let touched: Vec<String> = changed
        .iter()
        .filter(|f| is_protected(f))
        .cloned()
        .collect();
    let ok = touched.is_empty() || allow;
    Check {
        name: "protected-files",
        ok,
        summary: if touched.is_empty() {
            "no change to specs/, specs.lock or fastc.toml".into()
        } else if allow {
            format!(
                "{} protected file(s) changed; allowed (--allow-spec-changes), subject to approvals",
                touched.len()
            )
        } else {
            format!(
                "{} protected file(s) changed: specs and gate settings belong to people; \
                 ask for a spec change instead",
                touched.len()
            )
        },
        items: if ok && !allow { vec![] } else { touched },
    }
}

/// Every function of `items`, `mod::f` inside modules.
fn functions<'a>(
    items: &'a [ast::Item],
    prefix: &str,
    out: &mut BTreeMap<String, &'a ast::FnDecl>,
) {
    for item in items {
        match item {
            ast::Item::Fn(f) => {
                out.insert(format!("{prefix}{}", f.name), f);
            }
            ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    functions(body, &format!("{prefix}{}::", m.name), out);
                }
            }
            _ => {}
        }
    }
}

fn externs(items: &[ast::Item]) -> usize {
    items
        .iter()
        .map(|i| match i {
            ast::Item::Extern(_) => 1,
            ast::Item::Mod(m) => m.body.as_deref().map_or(0, externs),
            _ => 0,
        })
        .sum()
}

/// What got weaker in one source file, one line each.
pub fn source_findings(
    rel: &str,
    old: Option<&str>,
    new: &str,
    level: VerifyLevel,
) -> Result<Vec<String>, String> {
    let parse = |src: &str| {
        crate::parse(src, rel).map_err(|e| format!("{rel}: {}", specgate::render_error(&e)))
    };
    let new_file = parse(new)?;
    let old_file = match old {
        Some(src) => Some(parse(src)?),
        None => None,
    };
    let empty = ast::File { items: vec![] };
    let old_ref = old_file.as_ref().unwrap_or(&empty);
    let (mut old_fns, mut new_fns) = (BTreeMap::new(), BTreeMap::new());
    functions(&old_ref.items, "", &mut old_fns);
    functions(&new_file.items, "", &mut new_fns);
    let mut out = Vec::new();
    for (name, f) in &new_fns {
        let at = |what: &str| format!("{rel}: `{name}`: {what}");
        let before = old_fns.get(name);
        let had = before.and_then(|o| o.verify).unwrap_or(level);
        if let Some(now) = f.verify
            && now < had
        {
            out.push(at(&format!("@verify({now}) lowers it below {had}")));
        }
        if f.is_unsafe && !before.is_some_and(|o| o.is_unsafe) {
            out.push(at("`unsafe` added"));
        }
        if let Some(o) = before {
            if f.is_stub() && !o.is_stub() {
                out.push(at("@stub added: a finished function was marked unfinished"));
            }
            let path = |f: &ast::FnDecl| f.implements.as_ref().map(|i| i.path.join("::"));
            if let Some(was) = path(o)
                && path(f).as_deref() != Some(was.as_str())
            {
                out.push(at(&format!("@implements({was}) removed or changed")));
            }
        }
    }
    if externs(&new_file.items) > externs(&old_ref.items) {
        out.push(format!("{rel}: an `extern` block was added"));
    }
    if old_file.is_some() {
        let old_types = old.and_then(|s| crate::type_table(s, rel).ok());
        let new_types = crate::type_table(new, rel).ok();
        for w in crate::spec_diff::spec_weakenings(
            crate::spec_diff::Version {
                file: old_ref,
                types: old_types.as_ref(),
            },
            crate::spec_diff::Version {
                file: &new_file,
                types: new_types.as_ref(),
            },
            true,
        ) {
            out.push(format!(
                "{rel}: `{}`: {} `{}`: {}",
                w.function,
                w.kind.as_str(),
                w.clause,
                w.detail
            ));
        }
    }
    Ok(out)
}

fn contracts(root: &Path, mb: &str, changed: &[String]) -> Check {
    let level = crate::deps::Manifest::load(&root.join("fastc.toml"))
        .map(|m| m.verification.default)
        .unwrap_or(VerifyLevel::V2);
    let mut items = Vec::new();
    let mut n = 0;
    for rel in changed.iter().filter(|f| f.ends_with(".fc")) {
        let Ok(new) = std::fs::read_to_string(root.join(rel)) else {
            continue; // deleted
        };
        n += 1;
        let old = match specgate::file_at(root, rel, mb) {
            Ok(o) => o,
            Err(e) => return fail("contracts", e),
        };
        match source_findings(rel, old.as_deref(), &new, level) {
            Ok(f) => items.extend(f),
            Err(e) => items.push(e),
        }
    }
    let ok = items.is_empty();
    Check {
        name: "contracts",
        ok,
        summary: if ok {
            format!("{n} changed source file(s), no contract weakened and no check switched off")
        } else {
            format!("{} weakening(s) in {n} changed source file(s)", items.len())
        },
        items,
    }
}

fn tests(root: &Path, blocked: &BTreeSet<String>, sanitize: bool) -> Check {
    let Some(entry) = specgate::entry_file(root) else {
        return Check {
            name: "tests",
            ok: true,
            summary: "no entry file, no tests".into(),
            items: vec![],
        };
    };
    // A V3 build fails on every `@stub`: while one is left, the tests
    // build at V2 at most (each order's V3 proof is the orders check).
    let level = (!blocked.is_empty()).then(|| {
        let default = crate::deps::Manifest::load(&root.join("fastc.toml"))
            .map(|m| m.verification.default)
            .unwrap_or(VerifyLevel::V2);
        default.min(VerifyLevel::V2)
    });
    let list = crate::testrun::TestOptions {
        list_only: true,
        level,
        ..Default::default()
    };
    let listed = match crate::testrun::run(&entry, &list) {
        Ok(r) => r.tests,
        Err(e) => return fail("tests", e.to_string()),
    };
    let (skipped, names): (Vec<_>, Vec<_>) =
        listed.iter().partition(|t| blocked.contains(&t.function));
    let names: Vec<String> = names.iter().map(|t| t.name.clone()).collect();
    if names.is_empty() {
        return Check {
            name: "tests",
            ok: true,
            summary: format!(
                "no test to run; {} wait for unfinished functions",
                skipped.len()
            ),
            items: vec![],
        };
    }
    let opts = crate::testrun::TestOptions {
        filters: names,
        exact: true,
        level,
        cflags: if sanitize {
            verify_all::SANITIZE_CFLAGS
                .split_whitespace()
                .map(str::to_string)
                .collect()
        } else {
            vec![]
        },
        ..Default::default()
    };
    match crate::testrun::run(&entry, &opts) {
        Ok(r) => {
            let items: Vec<String> = r
                .results
                .iter()
                .filter(|x| x.outcome != crate::testrun::Outcome::Passed)
                .map(|x| {
                    format!(
                        "test `{}` {}: {}",
                        r.tests[x.index].name,
                        x.outcome.as_str(),
                        x.message.as_deref().unwrap_or("")
                    )
                })
                .collect();
            Check {
                name: "tests",
                ok: items.is_empty(),
                summary: format!(
                    "{} passed, {} failed at {}{}; {} wait for unfinished functions",
                    r.passed(),
                    r.failed(),
                    r.level,
                    if sanitize { " with ASan and UBSan" } else { "" },
                    skipped.len()
                ),
                items,
            }
        }
        Err(e) => fail("tests", e.to_string()),
    }
}

fn orders(
    root: &Path,
    requested: &[String],
) -> (Check, Vec<OrderResult>, Vec<String>, BTreeSet<String>) {
    let (all, blocked) = match plan::verified_plan(root) {
        Ok(o) => o,
        Err(e) => return (fail("orders", e), vec![], vec![], BTreeSet::new()),
    };
    let mut items = Vec::new();
    let known: BTreeSet<&str> = all.iter().map(|o| o.id()).collect();
    for r in requested {
        if !known.contains(r.as_str()) {
            items.push(format!("`{r}` is not an approved spec function"));
        }
    }
    let mut results = Vec::new();
    let mut remaining = Vec::new();
    let mut verified = 0;
    for o in &all {
        let asked = requested.iter().any(|r| r == o.id());
        if o.implemented() {
            verified += 1;
        }
        if o.status() == "failing" {
            items.push(format!(
                "`{}` fails its gate: {}",
                o.id(),
                o.failure()
                    .unwrap_or("")
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
            ));
        } else if !o.done() {
            remaining.push(o.id().to_string());
            if asked {
                items.push(format!("`{}` is {}, not finished", o.id(), o.status()));
            }
        }
        results.push(OrderResult {
            id: o.id().to_string(),
            status: o.status(),
            requested: asked,
            failure: o.failure().map(str::to_string),
        });
    }
    let ok = items.is_empty();
    let check = Check {
        name: "orders",
        ok,
        summary: format!(
            "{verified} finished order(s) verified at V3 with their tests; {} unfinished",
            remaining.len()
        ),
        items,
    };
    (check, results, remaining, blocked)
}

/// Run the gate in the project at `root`.
pub fn run(root: &Path, opts: &Options) -> Result<Report, String> {
    let (mb, changed) = changed_files(root, &opts.base)?;
    let mut checks = vec![
        approvals(root, &mb),
        protected(&changed, opts.allow_spec_changes),
        contracts(root, &mb, &changed),
    ];
    let (check, results, remaining, blocked) = orders(root, &opts.orders);
    let ran = check.summary != "could not be checked";
    checks.push(check);
    if ran {
        checks.push(tests(root, &blocked, opts.sanitize));
    }
    if let Some(exe) = &opts.full {
        let r = verify_all::run(&verify_all::Options {
            exe: exe.clone(),
            dir: root.to_path_buf(),
            level: Some(VerifyLevel::V3),
            sanitize: opts.sanitize,
            run_main: false,
            run_args: vec![],
            run_timeout: std::time::Duration::from_secs(60),
        });
        checks.push(Check {
            name: "verify",
            ok: r.ok,
            summary: r
                .steps
                .iter()
                .map(|s| format!("{}: {}", s.name, s.summary))
                .collect::<Vec<_>>()
                .join("; "),
            items: r
                .steps
                .iter()
                .filter(|s| !s.ok)
                .flat_map(|s| s.items.iter().map(|i| i.to_string()))
                .collect(),
        });
    }
    let passes = checks.iter().all(|c| c.ok);
    let next = if !passes {
        "do not merge: fix the items above (never by weakening a contract or editing a spec)"
            .to_string()
    } else if remaining.is_empty() && opts.full.is_none() {
        "merge; no order is unfinished, so also run `fastc merge-gate --full` (or `fastc verify --level V3`) on the merged tree".to_string()
    } else {
        "merge".to_string()
    };
    Ok(Report {
        schema: "fastc.merge_gate.v1",
        base: opts.base.clone(),
        merge_base: mb,
        passes,
        changed,
        checks,
        orders: results,
        remaining,
        next,
    })
}

/// Compact text: one line per check, the items under it.
pub fn render_text(r: &Report) -> String {
    let mut s = format!(
        "merge-gate: base {} (merge base {}), {} changed file(s)\n",
        r.base,
        &r.merge_base[..r.merge_base.len().min(12)],
        r.changed.len()
    );
    for c in &r.checks {
        s.push_str(&format!(
            "{}: {} ({})\n",
            c.name,
            if c.ok { "ok" } else { "FAIL" },
            c.summary
        ));
        for i in &c.items {
            s.push_str(&format!("  - {i}\n"));
        }
    }
    if !r.remaining.is_empty() {
        s.push_str(&format!("unfinished: {}\n", r.remaining.join(", ")));
    }
    s.push_str(&format!(
        "merge-gate: {}; {}\n",
        if r.passes { "pass" } else { "fail" },
        r.next
    ));
    s
}
