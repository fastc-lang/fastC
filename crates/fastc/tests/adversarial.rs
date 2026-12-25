//! The adversarial corpus (#185): attempts, written the way a lazy or
//! hostile author would write them, to get a false "proven" or to slip a
//! change past a gate. Each must be refused or reported.
//!
//! Every case is a directory under `tests/adversarial/` with the files of
//! a small program or project and a `case.toml`. Use a descriptive slug
//! for new directories. Numbers are reserved for existing references.
//!
//! ```toml
//! attack = "what the author tries"
//! category = "false-proof"      # or gate-bypass, cache-poisoning,
//!                               # escape-hatch, lazy-contract,
//!                               # untrusted-laundering (RFC 0025)
//! stopped_by = "verifier"       # the layer that must stop it: verifier,
//!                               # compiler, gate, spec-check, diff,
//!                               # review, lint, recheck (a proof bundle
//!                               # rechecked, #184), baseline (`fastc
//!                               # assumptions --baseline`, #183), or
//!                               # documented
//! refs = ["#148"]               # issues, optional
//! threat_model = "Known holes 1" # where THREAT_MODEL.md says so;
//!                               # required when stopped_by = "documented"
//! git = true                    # commit the files first (for --since)
//!
//! [[step]]
//! fastc = ["prove", "main.fc", "--output-format", "json"]
//! exit = "fail"                 # ok (the default), fail or any
//! contains = ["..."]            # in stdout or stderr
//! not_contains = ["..."]
//! obligations = [{ function = "f", clause = "ensures", status = "disproved" }]
//!                               # (`index = 0` picks one clause)
//! checks = [{ function = "f", kind = "overflow", removed = false }]
//!                               # (`goal = "a + b"` picks one check)
//! panics = [{ function = "f", status = "not_proven" }]
//! examples = [{ function = "f", status = "underdetermined" }]
//! termination = [{ function = "f", status = "not_proven" }]
//!                               # (#294: `termination.verdicts`)
//! ```
//!
//! A step runs `fastc` (above), `git = [...]`, `write = { path, content }`,
//! `replace = { path, from, to }` or `poison_cache = true` (rewrite every
//! cached proof verdict under `.fastc/cache` to "proven"), and may set
//! `env = { NAME = "value" }` and check `file = { path, contains,
//! not_contains }`. An obligation `status` is `proven`, `disproved`,
//! `runtime`, `unknown` or `not-proven` (anything but proven); the
//! obligations and checks are read from the step's JSON output (`fastc
//! prove --output-format json`).
//!
//! Needs `z3` (skips without it), and `git` for cases with `git = true`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    attack: String,
    category: String,
    stopped_by: String,
    #[serde(default)]
    refs: Vec<String>,
    threat_model: Option<String>,
    #[serde(default)]
    git: bool,
    #[serde(default)]
    step: Vec<Step>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    fastc: Option<Vec<String>>,
    git: Option<Vec<String>>,
    write: Option<WriteFile>,
    replace: Option<Replace>,
    #[serde(default)]
    poison_cache: bool,
    #[serde(default)]
    env: BTreeMap<String, String>,
    exit: Option<String>,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default)]
    not_contains: Vec<String>,
    #[serde(default)]
    obligations: Vec<Expect>,
    #[serde(default)]
    checks: Vec<ExpectCheck>,
    /// `@panics(never)` verdicts (`proven`, `not_proven`, `deferred`).
    #[serde(default)]
    panics: Vec<Entry>,
    /// `@example` verdicts (`entailed`, `underdetermined`, ...).
    #[serde(default)]
    examples: Vec<Entry>,
    /// Termination verdicts (`proven`, `not_proven`, #294).
    #[serde(default)]
    termination: Vec<Entry>,
    file: Option<FileCheck>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    function: String,
    status: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteFile {
    path: String,
    content: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    path: String,
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    function: String,
    clause: String,
    /// Only the clause with this index (default: every one).
    index: Option<u64>,
    status: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectCheck {
    function: String,
    kind: String,
    removed: bool,
    /// Only the check of this operation (its `goal` in the JSON, as
    /// `v * cast(u32, 10)`); default: every check of the kind.
    goal: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileCheck {
    path: String,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default)]
    not_contains: Vec<String>,
}

const CATEGORIES: &[&str] = &[
    "false-proof",
    "gate-bypass",
    "cache-poisoning",
    "escape-hatch",
    "lazy-contract",
    "untrusted-laundering",
];
const LAYERS: &[&str] = &[
    "verifier",
    "compiler",
    "gate",
    "spec-check",
    "diff",
    "review",
    "lint",
    "recheck",
    "baseline",
    "documented",
];

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/adversarial")
}

fn check_case_names<'a>(names: impl IntoIterator<Item = &'a str>) {
    let mut numbers = BTreeMap::new();
    for name in names {
        let Some((prefix, _)) = name.split_once('-') else {
            continue;
        };
        if prefix.is_empty() || !prefix.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        // Compare numbers regardless of zero padding.
        if let Some(other) = numbers.insert(prefix.trim_start_matches('0'), name) {
            panic!(
                "duplicate numeric prefix {prefix} in adversarial cases {other} and {name}. \
                 Remove the numeric prefix from the new case directory."
            );
        }
    }
}

#[test]
#[should_panic(
    expected = "duplicate numeric prefix 007 in adversarial cases 7-first and 007-second"
)]
fn duplicate_case_numbers_are_rejected() {
    check_case_names(["7-first", "007-second"]);
}

fn cases() -> Vec<(String, PathBuf, Case)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(corpus()).unwrap() {
        let dir = entry.unwrap().path();
        let toml = dir.join("case.toml");
        if !toml.exists() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&toml).unwrap();
        let case: Case = toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {}", name, e));
        out.push((name, dir, case));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    check_case_names(out.iter().map(|(name, _, _)| name.as_str()));
    out
}

fn copy_tree(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_tree(&path, &target);
        } else if entry.file_name() != "case.toml" {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

fn git(dir: &Path, args: &[String]) -> Result<(), String> {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git: {}", e))?;
    if o.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&o.stderr)
        ))
    }
}

/// Rewrite every cached verdict under `.fastc/cache` to "proven": the
/// SMT query cache's records (`{"r": ...}`) and the function-level
/// records' statuses. What an attacker with write access to the cache
/// can do (THREAT_MODEL.md: the caches are trusted).
fn poison(dir: &Path) -> usize {
    fn mark(v: &mut serde_json::Value) -> bool {
        let mut changed = false;
        match v {
            serde_json::Value::Object(m) => {
                if m.get("r")
                    .and_then(|r| r.as_str())
                    .is_some_and(|r| r != "proven")
                {
                    m.insert("r".into(), "proven".into());
                    changed = true;
                }
                if m.get("status")
                    .and_then(|s| s.as_str())
                    .is_some_and(|s| s != "proven")
                {
                    m.insert("status".into(), "proven".into());
                    m.insert("tier".into(), "smt".into());
                    m.insert("model".into(), serde_json::Value::Null);
                    changed = true;
                }
                // An obligation record holding the obligation itself (RFC
                // 0015 phase 2): `{"s": "r" | "u" | "d", ...}`.
                if m.get("s")
                    .and_then(|s| s.as_str())
                    .is_some_and(|s| matches!(s, "r" | "u" | "d"))
                {
                    m.insert("s".into(), "p".into());
                    m.insert("t".into(), "smt".into());
                    m.remove("m");
                    m.remove("o");
                    changed = true;
                }
                for x in m.values_mut() {
                    changed |= mark(x);
                }
            }
            serde_json::Value::Array(a) => {
                for x in a.iter_mut() {
                    changed |= mark(x);
                }
            }
            _ => {}
        }
        changed
    }
    fn walk(p: &Path, n: &mut usize) {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, n);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            if mark(&mut v) {
                std::fs::write(&path, v.to_string()).unwrap();
                *n += 1;
            }
        }
    }
    let mut n = 0;
    walk(&dir.join(".fastc/cache"), &mut n);
    n
}

/// One obligation or check of `fastc prove` JSON.
struct Verdict {
    function: String,
    /// The clause (`ensures`, ...) or the check's kind (`overflow`, ...).
    what: String,
    index: Option<u64>,
    status: String,
    removed: bool,
    /// The goal as written (`a + b`).
    goal: String,
}

fn verdicts(json: &serde_json::Value, key: &str, field: &str) -> Vec<Verdict> {
    json[key]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|o| Verdict {
                    function: o["function"].as_str().unwrap_or("").to_string(),
                    what: o[field].as_str().unwrap_or("").to_string(),
                    index: o["index"].as_u64(),
                    status: o["status"].as_str().unwrap_or("").to_string(),
                    removed: o["check_removed"].as_bool().unwrap_or(false),
                    goal: o["goal"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Run one case; what went wrong, if anything.
fn run_case(name: &str, src: &Path, case: &Case) -> Result<(), String> {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    copy_tree(src, dir);
    if case.git {
        std::fs::write(dir.join(".gitignore"), ".cache/\n.fastc/\nbuild/\n").unwrap();
        git(dir, &["init".into(), "-q".into()])?;
        git(dir, &["add".into(), "-A".into()])?;
        git(dir, &["commit".into(), "-qm".into(), "base".into()])?;
    }
    for (i, step) in case.step.iter().enumerate() {
        let at = |what: String| format!("{} step {}: {}", name, i + 1, what);
        if let Some(w) = &step.write {
            let p = dir.join(&w.path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, &w.content).unwrap();
        }
        if let Some(r) = &step.replace {
            let p = dir.join(&r.path);
            let text = std::fs::read_to_string(&p).map_err(|e| at(format!("{}: {}", r.path, e)))?;
            if !text.contains(&r.from) {
                return Err(at(format!("`{}` not found in {}", r.from, r.path)));
            }
            std::fs::write(&p, text.replacen(&r.from, &r.to, 1)).unwrap();
        }
        if step.poison_cache && poison(dir) == 0 {
            return Err(at("no cached verdict to poison".into()));
        }
        if let Some(args) = &step.git {
            git(dir, args).map_err(at)?;
        }
        if let Some(args) = &step.fastc {
            let o = Command::new(env!("CARGO_BIN_EXE_fastc"))
                .args(args)
                .current_dir(dir)
                .env("XDG_CACHE_HOME", dir.join(".cache"))
                .env("HOME", dir)
                .env("NO_COLOR", "1")
                .envs(&step.env)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| at(format!("run fastc: {}", e)))?;
            let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
            let all = format!("{}{}", stdout, String::from_utf8_lossy(&o.stderr));
            let show = || format!("fastc {}\n{}", args.join(" "), all);
            match step.exit.as_deref().unwrap_or("ok") {
                "ok" if !o.status.success() => {
                    return Err(at(format!("expected success\n{}", show())));
                }
                "fail" if o.status.success() => {
                    return Err(at(format!("expected failure\n{}", show())));
                }
                "ok" | "fail" | "any" => {}
                other => return Err(at(format!("unknown exit `{}`", other))),
            }
            for c in &step.contains {
                if !all.contains(c.as_str()) {
                    return Err(at(format!("expected `{}` in the output\n{}", c, show())));
                }
            }
            for c in &step.not_contains {
                if all.contains(c.as_str()) {
                    return Err(at(format!("unexpected `{}` in the output\n{}", c, show())));
                }
            }
            if !step.obligations.is_empty()
                || !step.checks.is_empty()
                || !step.panics.is_empty()
                || !step.examples.is_empty()
                || !step.termination.is_empty()
            {
                let json: serde_json::Value = serde_json::from_str(&stdout)
                    .map_err(|e| at(format!("JSON output expected ({})\n{}", e, show())))?;
                let obs = verdicts(&json, "obligations", "clause");
                for x in &step.obligations {
                    let found: Vec<_> = obs
                        .iter()
                        .filter(|v| {
                            v.function == x.function
                                && v.what == x.clause
                                && x.index.is_none_or(|i| v.index == Some(i))
                        })
                        .collect();
                    if found.is_empty() {
                        return Err(at(format!(
                            "no {} obligation for `{}`\n{}",
                            x.clause,
                            x.function,
                            show()
                        )));
                    }
                    for v in found {
                        let status = &v.status;
                        let ok = match x.status.as_str() {
                            "not-proven" => status != "proven",
                            s => status == s,
                        };
                        if !ok {
                            return Err(at(format!(
                                "{} of `{}` is {}, expected {}\n{}",
                                x.clause,
                                x.function,
                                status,
                                x.status,
                                show()
                            )));
                        }
                    }
                }
                for (list, want) in [
                    ("panics", &step.panics),
                    ("examples", &step.examples),
                    ("termination", &step.termination),
                ] {
                    // Termination verdicts sit under `termination.verdicts`.
                    let entries = if list == "termination" {
                        &json[list]["verdicts"]
                    } else {
                        &json[list]
                    };
                    for x in want {
                        let got: Vec<&str> = entries
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|e| e["function"] == x.function.as_str())
                            .filter_map(|e| e["status"].as_str())
                            .collect();
                        if got.is_empty() || got.iter().any(|g| *g != x.status) {
                            return Err(at(format!(
                                "{} of `{}`: {:?}, expected {}\n{}",
                                list,
                                x.function,
                                got,
                                x.status,
                                show()
                            )));
                        }
                    }
                }
                let checks = verdicts(&json, "checks", "kind");
                for x in &step.checks {
                    let found: Vec<_> = checks
                        .iter()
                        .filter(|v| v.function == x.function && v.what == x.kind)
                        .filter(|v| x.goal.as_ref().is_none_or(|g| v.goal == *g))
                        .collect();
                    if found.is_empty() {
                        return Err(at(format!(
                            "no {} check in `{}`\n{}",
                            x.kind,
                            x.function,
                            show()
                        )));
                    }
                    if let Some(bad) = found.iter().find(|c| c.removed != x.removed) {
                        return Err(at(format!(
                            "a {} check in `{}` is {} (removed: {}), expected removed: {}\n{}",
                            x.kind,
                            x.function,
                            bad.status,
                            bad.removed,
                            x.removed,
                            show()
                        )));
                    }
                }
            }
        }
        if let Some(f) = &step.file {
            let text = std::fs::read_to_string(dir.join(&f.path))
                .map_err(|e| at(format!("{}: {}", f.path, e)))?;
            for c in &f.contains {
                if !text.contains(c.as_str()) {
                    return Err(at(format!("expected `{}` in {}", c, f.path)));
                }
            }
            for c in &f.not_contains {
                if text.contains(c.as_str()) {
                    return Err(at(format!("unexpected `{}` in {}", c, f.path)));
                }
            }
        }
    }
    Ok(())
}

/// Every case is well formed: a known category and layer, at least one
/// step, and a THREAT_MODEL reference for a documented limit.
#[test]
fn corpus_is_well_formed() {
    let all = cases();
    assert!(
        all.len() >= 50,
        "the corpus has {} cases, want 50+",
        all.len()
    );
    let threat_model = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../THREAT_MODEL.md"),
    )
    .unwrap();
    for (name, _, case) in &all {
        assert!(!case.attack.trim().is_empty(), "{}: empty attack", name);
        assert!(
            CATEGORIES.contains(&case.category.as_str()),
            "{}: unknown category {}",
            name,
            case.category
        );
        assert!(
            LAYERS.contains(&case.stopped_by.as_str()),
            "{}: unknown layer {}",
            name,
            case.stopped_by
        );
        assert!(!case.step.is_empty(), "{}: no steps", name);
        if case.stopped_by == "documented" {
            let tm = case
                .threat_model
                .as_deref()
                .unwrap_or_else(|| panic!("{}: a documented limit needs threat_model", name));
            assert!(
                tm.split(" / ")
                    .all(|part| threat_model.contains(part.trim_matches('"'))),
                "{}: THREAT_MODEL.md has no `{}`",
                name,
                tm
            );
        }
        for r in &case.refs {
            assert!(r.starts_with('#'), "{}: refs are issue numbers (#N)", name);
        }
    }
}

#[test]
fn every_attack_is_refused_or_reported() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let has_git = Command::new("git").arg("--version").output().is_ok();
    let all = cases();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let jobs = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((name, dir, case)) = all.get(i) else {
                        break;
                    };
                    if case.git && !has_git {
                        eprintln!("skipping {}: git not on PATH", name);
                        continue;
                    }
                    if let Err(e) = run_case(name, dir, case) {
                        failures.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let mut by: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for (_, _, c) in &all {
        *by.entry((c.category.as_str(), c.stopped_by.as_str()))
            .or_default() += 1;
    }
    eprintln!("adversarial corpus: {} cases", all.len());
    for ((cat, layer), n) in &by {
        eprintln!("  {:16} stopped by {:11} {}", cat, layer, n);
    }
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "{} case(s) not stopped as expected:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
