//! `fastc verify`: check, prove, build, test and run a project in one
//! step, with one short summary (since 1.6).
//!
//! Coding agents ran these as five or more separate commands, chained with
//! `&&`, `;` and `| tail` (which Claude Code's permission rules deny), and
//! compiled the generated C by hand to run it under sanitizers
//! (`benchmarks/agent-guidance/ANALYSIS.md`). `fastc verify` runs each
//! step as the corresponding `fastc` command would (it invokes this same
//! binary), stops at the first step that cannot go on, and reports only
//! what needs action: errors with their hints, disproved and blocking
//! obligations, failed tests, a failing or crashing `main`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::verify::VerifyLevel;

/// The C flags of `--sanitize`.
pub const SANITIZE_CFLAGS: &str = "-fsanitize=address,undefined -fno-sanitize-recover=all -g";

/// What to run.
#[derive(Debug, Clone)]
pub struct Options {
    /// The `fastc` binary to run for each step.
    pub exe: PathBuf,
    /// The project directory (holds `fastc.toml`).
    pub dir: PathBuf,
    /// The level to build at; `None` uses the project's `[verification]`.
    /// The prove step always reports whether V3 passes.
    pub level: Option<VerifyLevel>,
    /// Compile tests and `main` with AddressSanitizer and UBSan.
    pub sanitize: bool,
    /// Run the program's `main` after the build (binary projects).
    pub run_main: bool,
    /// Arguments passed only to main.
    pub run_args: Vec<String>,
    /// Wall-clock limit for `main`.
    pub run_timeout: Duration,
}

/// Closed vocabulary shared with factory telemetry. No diagnostic text.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    TypeError,
    Disproved,
    SpecGate,
    Lint,
    Check,
    Prove,
    Build,
    Test,
    Run,
    Other,
}

/// One step's outcome.
#[derive(Debug, Clone)]
pub struct Step {
    pub name: &'static str,
    pub outcome: Outcome,
    pub ok: bool,
    /// One line, e.g. `5 proven, 2 runtime, 0 disproved; V3 passes`.
    pub summary: String,
    /// What needs action, most important first.
    pub items: Vec<Value>,
}

/// The whole run.
#[derive(Debug, Clone)]
pub struct Report {
    pub ok: bool,
    pub level: Option<VerifyLevel>,
    pub steps: Vec<Step>,
    /// The prove step's `guarantees` object ([`crate::guarantees`]), when
    /// it got that far.
    pub guarantees: Option<Value>,
}

/// Lines of a child's output that are progress, not information.
fn is_noise(line: &str) -> bool {
    let l = line.trim();
    l.is_empty()
        || l == "---"
        || l == "No dependencies to fetch."
        || l == "C compilation complete."
        || l.starts_with("Cache hit:")
        || l.starts_with("Compiling")
        || l.starts_with("Wrote:")
        || l.starts_with("Running:")
        || l.starts_with("cc ")
        || l.starts_with("running ")
}

struct Output {
    code: Option<i32>,
    signal: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

const MAX_OUTPUT: usize = 256 * 1024;

/// `ASAN_OPTIONS` for `--sanitize` when the caller set none: AddressSanitizer
/// without its leak checker. LeakSanitizer aborts every run under a
/// ptrace-based sandbox (Codex CLI's, `strace`), which agents then worked
/// around by hand in every run (benchmarks/agent-tasks-hard), and a `Vec`
/// a test `main` never releases is not a memory-safety bug.
pub const SANITIZE_ASAN_OPTIONS: &str = "detect_leaks=0";

fn spawn(cmd: &mut Command, timeout: Option<Duration>) -> std::io::Result<Output> {
    let started = Instant::now();
    if std::env::var_os("ASAN_OPTIONS").is_none() {
        cmd.env("ASAN_OPTIONS", SANITIZE_ASAN_OPTIONS);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1")
        .spawn()?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None if timeout.is_some_and(|t| started.elapsed() >= t) => {
                let _ = child.kill();
                timed_out = true;
                break child.wait()?;
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let text = |h: std::thread::JoinHandle<Vec<u8>>| {
        let mut b = h.join().unwrap_or_default();
        b.truncate(MAX_OUTPUT);
        String::from_utf8_lossy(&b).into_owned()
    };
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None;
    Ok(Output {
        code: status.code(),
        signal,
        stdout: text(out),
        stderr: text(err),
        timed_out,
    })
}

fn fastc(opts: &Options, args: &[&str]) -> std::io::Result<Output> {
    let mut cmd = Command::new(&opts.exe);
    cmd.args(args).current_dir(&opts.dir);
    spawn(&mut cmd, None)
}

/// The informative lines of a failed command's output, at most `max`.
fn useful_lines(text: &str, max: usize) -> Vec<String> {
    text.lines()
        .filter(|l| !is_noise(l))
        .take(max)
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// `{"status": "error", "diagnostics": [...]}` from `--output-format json`
/// as items; `None` when `text` is not that envelope.
fn diagnostic_items(text: &str, dir: &Path) -> Option<Vec<Value>> {
    let v: Value = serde_json::from_str(text.trim()).ok()?;
    if v.get("status").and_then(Value::as_str) != Some("error") {
        return None;
    }
    let diags = v.get("diagnostics").and_then(Value::as_array)?;
    let mut items: Vec<Value> = diags
        .iter()
        .map(|d| {
            let span = d.get("span").cloned().unwrap_or(Value::Null);
            let mut item = json!({
                "message": d.get("message").cloned().unwrap_or(Value::Null),
            });
            let m = item.as_object_mut().expect("object");
            for (k, key) in [("file", "file"), ("line", "line"), ("column", "column")] {
                if let Some(x) = span.get(key).filter(|x| !x.is_null()) {
                    m.insert(k.into(), x.clone());
                }
            }
            // Paths relative to the project, as an agent would type them.
            if let Some(f) = m.get("file").and_then(Value::as_str)
                && let Ok(rel) = Path::new(f).strip_prefix(dir)
            {
                m.insert(
                    "file".into(),
                    rel.display().to_string().replace('\\', "/").into(),
                );
            }
            if let Some(h) = d.get("hint").filter(|h| !h.is_null()) {
                m.insert("hint".into(), h.clone());
            }
            item
        })
        .collect();
    if items.is_empty()
        && let Some(msg) = v.get("message")
    {
        items.push(json!({ "message": msg }));
    }
    Some(items)
}

fn step(name: &'static str, ok: bool, summary: impl Into<String>, items: Vec<Value>) -> Step {
    Step {
        name,
        outcome: if ok {
            Outcome::Pass
        } else {
            match name {
                "check" => Outcome::Check,
                "prove" => Outcome::Prove,
                "build" => Outcome::Build,
                "test" => Outcome::Test,
                "run" => Outcome::Run,
                _ => Outcome::Other,
            }
        },
        ok,
        summary: summary.into(),
        items,
    }
}

fn io_failure(name: &'static str, e: std::io::Error) -> Step {
    step(name, false, format!("could not run: {e}"), Vec::new())
}

/// Is `dir` a binary project (does it have `src/main.fc`)?
fn is_binary(dir: &Path) -> bool {
    dir.join("src/main.fc").exists()
}

fn check_step(opts: &Options) -> Step {
    let out = match fastc(opts, &["check", "--output-format", "json"]) {
        Ok(o) => o,
        Err(e) => return io_failure("check", e),
    };
    if out.code == Some(0) {
        let lints = serde_json::from_str::<Value>(out.stdout.trim())
            .ok()
            .and_then(|v| v.get("lints").and_then(Value::as_array).cloned())
            .unwrap_or_default();
        let summary = if lints.is_empty() {
            "ok".to_string()
        } else {
            format!("ok, {} contract warning(s)", lints.len())
        };
        let items = lints
            .iter()
            .map(|l| json!({"warning": l}))
            .collect::<Vec<_>>();
        return step("check", true, summary, items);
    }
    let mut result = match diagnostic_items(&out.stdout, &opts.dir) {
        Some(items) => {
            let n = items.len();
            let mut summary = format!("{n} error(s)");
            // Errors with a mechanical fix (parentheses, a call in @assert,
            // a misplaced contract): say so, since agents rarely look.
            let fixes = fixit_count(opts);
            if fixes > 0 {
                summary.push_str(&format!(
                    "; {fixes} have a fix-it: `fastc fix src/main.fc` applies them"
                ));
            }
            step("check", false, summary, items)
        }
        None => {
            let lines = useful_lines(&format!("{}{}", out.stdout, out.stderr), 20);
            step(
                "check",
                false,
                "failed",
                lines.into_iter().map(|l| json!({ "message": l })).collect(),
            )
        }
    };
    if let Ok(v) = serde_json::from_str::<Value>(&out.stdout) {
        if v["status"] == "ok" && v["lints"].as_array().is_some_and(|l| !l.is_empty()) {
            result.outcome = Outcome::Lint;
        } else if v["diagnostics"]
            .as_array()
            .is_some_and(|ds| ds.iter().any(|d| d["rule_id"] == "E_TYPE"))
        {
            result.outcome = Outcome::TypeError;
        }
    }
    result
}

/// How many structured fix-its `fastc fix` would apply to the project's
/// `src/main.fc` (0 when there is none or it can't tell).
fn fixit_count(opts: &Options) -> usize {
    let main = opts.dir.join("src/main.fc");
    if !main.exists() {
        return 0;
    }
    let Ok(out) = fastc(opts, &["fix", "--dry-run", "src/main.fc"]) else {
        return 0;
    };
    out.stdout
        .lines()
        .find_map(|l| l.strip_prefix("# structured fixits applied ("))
        .and_then(|rest| rest.split(')').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn prove_step(opts: &Options) -> (Step, Option<Value>) {
    let (mut st, v) = prove_step_json(opts);
    if !st.ok
        && let Some(data) = &v
    {
        if data["disproved"].as_u64().unwrap_or(0) > 0 {
            st.outcome = Outcome::Disproved;
        } else if data["lints"].as_array().is_some_and(|l| !l.is_empty())
            && crate::prove::lints_deny_for(&opts.dir.join("src/main.fc").to_string_lossy())
        {
            st.outcome = Outcome::Lint;
        }
    }
    (st, v.and_then(|v| v.get("guarantees").cloned()))
}

fn prove_step_json(opts: &Options) -> (Step, Option<Value>) {
    let mut args = vec!["prove", "--output-format", "json"];
    if let Some(l) = opts.level {
        args.extend(["--level", l.as_str()]);
    }
    let out = match fastc(opts, &args) {
        Ok(o) => o,
        Err(e) => return (io_failure("prove", e), None),
    };
    if let Some(items) = diagnostic_items(&out.stdout, &opts.dir) {
        let n = items.len();
        return (step("prove", false, format!("{n} error(s)"), items), None);
    }
    let Ok(v) = serde_json::from_str::<Value>(out.stdout.trim()) else {
        let lines = useful_lines(&format!("{}{}", out.stdout, out.stderr), 20);
        let st = step(
            "prove",
            false,
            "failed",
            lines.into_iter().map(|l| json!({ "message": l })).collect(),
        );
        return (st, None);
    };
    let count = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let (proven, runtime, unknown, disproved) = (
        count("proven"),
        count("runtime"),
        count("unknown"),
        count("disproved"),
    );
    let mut items = Vec::new();
    if v.pointer("/solver/z3").is_some_and(Value::is_null) && v.pointer("/solver/mode").is_none() {
        items.push(json!({"message": crate::prove::NO_Z3_WARNING}));
    }
    let obligations = v
        .get("obligations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let by_id = |id: &str| {
        obligations
            .iter()
            .find(|o| o.get("id").and_then(Value::as_str) == Some(id))
    };
    for o in &obligations {
        if o.get("status").and_then(Value::as_str) == Some("disproved") {
            items.push(obligation_item(o));
        }
    }
    let verdict = v.get("verdict").cloned().unwrap_or(Value::Null);
    let passes = verdict
        .get("passes")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let list = |k: &str| {
        verdict
            .get(k)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let blocking = list("blocking");
    for b in &blocking {
        if b.get("status").and_then(Value::as_str) == Some("disproved") {
            continue; // listed above
        }
        let id = b.get("id").and_then(Value::as_str).unwrap_or("");
        let mut item = by_id(id).map(obligation_item).unwrap_or_else(|| b.clone());
        // A contract obligation's entry has no help; the verdict's does.
        if item.get("help").is_none()
            && let Some(help) = b.get("help")
        {
            item["help"] = help.clone();
        }
        items.push(item);
    }
    // The obligation IDs listed above: a `@panics(never)` site that is
    // one of them points back instead of repeating it.
    let listed: Vec<String> = items
        .iter()
        .filter_map(|i| i.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut panics = list("panics_blocking");
    for p in &mut panics {
        if let Some(sites) = p.get_mut("blocking").and_then(Value::as_array_mut) {
            for site in sites {
                if site
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| listed.iter().any(|l| l == id))
                {
                    site["listed_above"] = true.into();
                }
            }
        }
        items.push(json!({ "panics_never": p.clone() }));
    }
    let examples = list("examples_blocking");
    for e in &examples {
        items.push(json!({ "example": e }));
    }
    // #285: clauses Z3 confirmed unblock V3.
    let suggestions = v
        .get("suggestions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for s in &suggestions {
        items.push(json!({ "proven_suggestion": s }));
    }
    let level = verdict
        .get("level")
        .and_then(Value::as_str)
        .unwrap_or("level")
        .to_string();
    let gate = if passes {
        format!("{level} passes")
    } else {
        blocked_summary(&level, &blocking, &panics, &examples, &list)
    };
    let mut summary = format!(
        "{proven} proven, {runtime} runtime, {unknown} unknown, {disproved} disproved; {gate}"
    );
    if !suggestions.is_empty() {
        summary.push_str(&format!(
            "; {} proven suggestion(s) below: `fastc fix --v3 --write` adds them",
            suggestions.len()
        ));
    }
    (step("prove", out.code == Some(0), summary, items), Some(v))
}

/// `V3 blocked by N`, counting everything that blocks the level: the
/// obligations, and the `@panics(never)` claims, `@example`s, `@stub`s,
/// `@alloc` and termination claims the verdict lists apart, which are
/// named (a summary of "blocked by 0" next to a failure hid them).
fn blocked_summary(
    level: &str,
    blocking: &[Value],
    panics: &[Value],
    examples: &[Value],
    list: &dyn Fn(&str) -> Vec<Value>,
) -> String {
    let names = |v: &[Value]| -> String {
        v.iter()
            .map(|x| {
                let f = x
                    .get("function")
                    .and_then(Value::as_str)
                    .or_else(|| x.as_str())
                    .unwrap_or("?");
                format!("`{}`", crate::prove::display_name(f))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let stubs = list("stubs_blocking");
    let alloc = list("alloc_blocking");
    let termination = list("termination_blocking");
    // A claim whose every site is an obligation listed above fails with
    // it: named, not counted again.
    let (covered, own): (Vec<Value>, Vec<Value>) = panics.iter().cloned().partition(|p| {
        p.get("blocking")
            .and_then(Value::as_array)
            .is_some_and(|sites| {
                !sites.is_empty()
                    && sites
                        .iter()
                        .all(|s| s.get("listed_above").and_then(Value::as_bool) == Some(true))
            })
    });
    let mut parts: Vec<String> = Vec::new();
    if !own.is_empty() {
        parts.push(format!("@panics(never) of {}", names(&own)));
    }
    if !examples.is_empty() {
        parts.push(format!(
            "{} @example(s) of {}",
            examples.len(),
            names(examples)
        ));
    }
    if !stubs.is_empty() {
        parts.push(format!("@stub {}", names(&stubs)));
    }
    if !alloc.is_empty() {
        parts.push(format!("@alloc of {}", names(&alloc)));
    }
    if !termination.is_empty() {
        parts.push(format!("termination of {}", names(&termination)));
    }
    let total =
        blocking.len() + own.len() + examples.len() + stubs.len() + alloc.len() + termination.len();
    let mut out = format!("{level} blocked by {total}");
    if !parts.is_empty() {
        if !blocking.is_empty() {
            parts.insert(0, format!("{} obligation(s)", blocking.len()));
        }
        out.push_str(&format!(": {}", parts.join("; ")));
    }
    if !covered.is_empty() {
        out.push_str(&format!(
            "; @panics(never) of {} fails on the obligation(s) listed",
            names(&covered)
        ));
    }
    out
}

/// An obligation, reduced to what a fix needs.
fn obligation_item(o: &Value) -> Value {
    let mut item = serde_json::Map::new();
    for k in [
        "id",
        "function",
        "display_function",
        "clause",
        "status",
        "goal",
        "counterexample",
        "solver_model",
        "suggestion",
        "reason",
        "help",
        "effort",
        "expensive",
    ] {
        if let Some(x) = o.get(k).filter(|x| !x.is_null()) {
            item.insert(k.into(), x.clone());
        }
    }
    // A disproved obligation's reason is boilerplate; its counterexample
    // and suggestion are what a fix needs.
    if o.get("status").and_then(Value::as_str) == Some("disproved") {
        item.remove("reason");
    }
    Value::Object(item)
}

fn build_step(opts: &Options) -> (Step, Option<PathBuf>) {
    let mut args: Vec<String> = vec!["build".into()];
    let binary = is_binary(&opts.dir);
    if binary {
        args.push("--cc".into());
        args.push("--print-executable".into());
        if opts.sanitize {
            args.push(format!("--cflags={SANITIZE_CFLAGS}"));
        }
    }
    if let Some(l) = opts.level {
        args.push("--level".into());
        args.push(l.as_str().into());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = match fastc(opts, &refs) {
        Ok(o) => o,
        Err(e) => return (io_failure("build", e), None),
    };
    let label = opts
        .level
        .map(|l| format!(" ({})", l.as_str()))
        .unwrap_or_default();
    if out.code == Some(0) {
        let exe = if binary {
            // The path is the last stdout line; anything before it is not ours.
            let last = out.stdout.lines().rev().find(|l| !l.trim().is_empty());
            let Some(Ok(path)) = last.map(serde_json::from_str::<PathBuf>) else {
                return (
                    step("build", false, "missing executable path", Vec::new()),
                    None,
                );
            };
            Some(opts.dir.join(path))
        } else {
            None
        };
        return (step("build", true, format!("ok{label}"), Vec::new()), exe);
    }
    let lines = useful_lines(&out.stderr, 30);
    let mut failed = step(
        "build",
        false,
        format!("failed{label}"),
        lines.into_iter().map(|l| json!({ "message": l })).collect(),
    );
    // Build emits text only. Match the gate's fixed diagnostic, never store it.
    if out.stderr.contains("spec changes need approval:") {
        failed.outcome = Outcome::SpecGate;
    } else if out
        .stderr
        .contains("misleading-contract lint(s), and fastc.toml sets")
    {
        failed.outcome = Outcome::Lint;
    }
    (failed, None)
}

fn test_step(opts: &Options) -> Step {
    let mut args: Vec<String> = vec!["test".into(), "--output-format".into(), "json".into()];
    if opts.sanitize {
        args.push(format!("--cflags={SANITIZE_CFLAGS}"));
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = match fastc(opts, &refs) {
        Ok(o) => o,
        Err(e) => return io_failure("test", e),
    };
    if let Some(items) = diagnostic_items(&out.stdout, &opts.dir) {
        return step("test", false, "the tests did not build", items);
    }
    let Ok(v) = serde_json::from_str::<Value>(out.stdout.trim()) else {
        let lines = useful_lines(&format!("{}{}", out.stdout, out.stderr), 20);
        return step(
            "test",
            false,
            "failed",
            lines.into_iter().map(|l| json!({ "message": l })).collect(),
        );
    };
    let s = v.get("summary").cloned().unwrap_or(Value::Null);
    let n = |k: &str| s.get(k).and_then(Value::as_u64).unwrap_or(0);
    let items: Vec<Value> = v
        .get("tests")
        .and_then(Value::as_array)
        .map(|ts| {
            ts.iter()
                .filter(|t| t.get("outcome").and_then(Value::as_str) != Some("passed"))
                .map(|t| {
                    let stderr = t.get("stderr").and_then(Value::as_str).unwrap_or("");
                    json!({
                        "test": t.get("name"),
                        "line": t.get("line"),
                        "outcome": t.get("outcome"),
                        "message": t.get("message"),
                        "stderr": tail(&diagnostic_lines(stderr), 8),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let summary = if n("total") == 0 {
        "no tests".to_string()
    } else {
        format!(
            "{} passed, {} failed{}",
            n("passed"),
            n("failed") + n("timed_out"),
            if n("timed_out") > 0 {
                format!(" ({} timed out)", n("timed_out"))
            } else {
                String::new()
            }
        )
    };
    step("test", out.code == Some(0), summary, items)
}

/// Sanitizer and runtime-check lines of a program's stderr.
fn diagnostic_lines(stderr: &str) -> Vec<String> {
    let keep: Vec<String> = stderr
        .lines()
        .filter(|l| {
            l.starts_with("fastc: ")
                || l.contains("ERROR: ")
                || l.starts_with("SUMMARY: ")
                || l.contains("runtime error:")
                || l.contains("LeakSanitizer")
        })
        .map(str::to_string)
        .collect();
    if keep.is_empty() {
        stderr.lines().map(str::to_string).collect()
    } else {
        keep
    }
}

fn tail(lines: &[String], n: usize) -> Vec<String> {
    lines[lines.len().saturating_sub(n)..].to_vec()
}

fn run_step(opts: &Options, exe: &Path) -> Step {
    let mut cmd = Command::new(exe);
    cmd.args(&opts.run_args).current_dir(&opts.dir);
    let out = match spawn(&mut cmd, Some(opts.run_timeout)) {
        Ok(o) => o,
        Err(e) => return io_failure("run", e),
    };
    let stdout: Vec<String> = out.stdout.lines().map(str::to_string).collect();
    let stdout_tail = tail(&stdout, 5);
    if out.timed_out {
        return step(
            "run",
            false,
            format!("timed out after {} s", opts.run_timeout.as_secs()),
            vec![json!({ "stdout": stdout_tail })],
        );
    }
    let ok = out.code == Some(0);
    let how = match (out.code, out.signal) {
        (Some(c), _) => format!("exit {c}"),
        (None, Some(s)) => format!("killed by signal {s}"),
        (None, None) => "ended without an exit code".to_string(),
    };
    let mut items = Vec::new();
    if !ok || !out.stderr.trim().is_empty() {
        let mut item = json!({ "stdout": stdout_tail });
        let err = diagnostic_lines(&out.stderr);
        if !err.is_empty() {
            item.as_object_mut()
                .expect("object")
                .insert("stderr".into(), json!(tail(&err, 10)));
        }
        items.push(item);
    } else if !stdout_tail.is_empty() {
        items.push(json!({ "stdout": stdout_tail }));
    }
    step("run", ok, how, items)
}

/// Run every step; stop after check or prove fails.
pub fn run(opts: &Options) -> Report {
    let mut steps = Vec::new();
    let mut guarantees = None;
    let check = check_step(opts);
    let go_on = check.ok;
    steps.push(check);
    if go_on {
        let (prove, g) = prove_step(opts);
        guarantees = g;
        let go_on = prove.ok;
        steps.push(prove);
        if go_on {
            let (build, exe) = build_step(opts);
            let built = build.ok;
            steps.push(build);
            if built {
                steps.push(test_step(opts));
                if opts.run_main
                    && let Some(exe) = exe
                {
                    steps.push(run_step(opts, &exe));
                }
            }
        }
    }
    Report {
        ok: steps.iter().all(|s| s.ok),
        level: opts.level,
        steps,
        guarantees,
    }
}

/// Compact text: one line per step, the items that need action under it.
pub fn render_text(r: &Report) -> String {
    let mut s = String::new();
    for st in &r.steps {
        s.push_str(&format!("{}: {}\n", st.name, st.summary));
        for it in &st.items {
            for line in item_text(it) {
                s.push_str("  ");
                s.push_str(&line);
                s.push('\n');
            }
        }
    }
    if let [step] = r.steps.as_slice()
        && step.name == "spec"
    {
        s.push_str(if r.ok {
            "verify: ok (selected spec and its dependencies only)\n"
        } else {
            "verify: failed for the selected spec\n"
        });
        if r.ok {
            s.push_str(&format!("{}\n", crate::plan::MERGE_REMINDER));
        }
        return s;
    }
    if r.ok {
        s.push_str("verify: ok\n");
    } else {
        let failed = r.steps.iter().find(|st| !st.ok).map_or("?", |st| st.name);
        s.push_str(&format!(
            "verify: failed at {failed}; fix the first item above, then run `fastc verify` again\n"
        ));
    }
    // What the proofs give a reader, and what they do not.
    match &r.guarantees {
        Some(g) => {
            if let Some(st) = r.steps.iter().find(|st| !st.ok && st.name != "prove") {
                s.push_str(&format!(
                    "(the {} step failed; the guarantees below are the proofs' alone)\n",
                    st.name
                ));
            }
            s.push_str(&crate::guarantees::render_text(g, false));
        }
        None => s.push_str(&format!(
            "What this run guarantees: nothing yet; it stopped before the proofs ran. See {}\n",
            crate::guarantees::DOC_URL
        )),
    }
    s
}

fn item_text(it: &Value) -> Vec<String> {
    let str_of = |k: &str| it.get(k).and_then(Value::as_str).map(str::to_string);
    let mut out = Vec::new();
    if let Some(msg) = str_of("message") {
        let loc = match (str_of("file"), it.get("line").and_then(Value::as_u64)) {
            (Some(f), Some(l)) => format!(
                "{f}:{l}:{}: ",
                it.get("column").and_then(Value::as_u64).unwrap_or(1)
            ),
            (None, Some(l)) => format!("line {l}: "),
            _ => String::new(),
        };
        let what = str_of("test").map_or(String::new(), |t| format!("test `{t}`: "));
        // A message of several lines (one per diagnostic) keeps each
        // under the step, indented like the first.
        let mut lines = msg.lines();
        out.push(format!("{what}{loc}{}", lines.next().unwrap_or("")));
        out.extend(lines.map(str::to_string));
        if let Some(h) = str_of("hint") {
            out.push(format!("  help: {h}"));
        }
    } else if let Some(id) = str_of("id") {
        let mut line = format!(
            "{id} fn `{}` {} `{}`: {}",
            crate::prove::display_name(&str_of("function").unwrap_or_default()),
            str_of("clause").unwrap_or_default(),
            str_of("goal").unwrap_or_default(),
            str_of("status").unwrap_or_default()
        );
        if let Some(cx) = it.get("counterexample").and_then(Value::as_object) {
            let parts: Vec<String> = cx.iter().map(|(k, v)| format!("{k}={v}")).collect();
            line.push_str(&format!(" (counterexample {})", parts.join(" ")));
        }
        out.push(line);
        if let Some(req) = it
            .get("suggestion")
            .and_then(|s| s.get("requires"))
            .and_then(Value::as_str)
        {
            out.push(format!("  suggestion: @requires({req})"));
        } else if let Some(hint) = str_of("expensive") {
            // Names the obligation that ran out of budget and what makes
            // it cheaper; it says more than the generic reason.
            out.push(format!("  {hint}"));
        } else if let Some(reason) = str_of("reason") {
            out.push(format!("  reason: {reason}"));
        }
        if let Some(help) = str_of("help") {
            out.push(format!("  help: {help}"));
        }
    } else if let Some(s) = it.get("proven_suggestion") {
        let clauses: Vec<String> = s
            .get("clauses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|c| {
                format!(
                    "`@{}({c})`",
                    s.get("kind").and_then(Value::as_str).unwrap_or("requires")
                )
            })
            .collect();
        let unblocks: Vec<&str> = s
            .get("unblocks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        out.push(format!(
            "suggestion (proven by Z3): add {} above line {} in fn `{}` (unblocks {})",
            clauses.join(" "),
            s.get("line").and_then(Value::as_u64).unwrap_or(0),
            s.get("function").and_then(Value::as_str).unwrap_or(""),
            unblocks.join(", ")
        ));
    } else if let Some(p) = it.get("panics_never") {
        out.extend(panics_text(p));
    } else if let Some(e) = it.get("example") {
        let mut line = format!(
            "@example of `{}` `{}`: {}",
            crate::prove::display_name(e.get("function").and_then(Value::as_str).unwrap_or("")),
            e.get("example").and_then(Value::as_str).unwrap_or(""),
            e.get("status").and_then(Value::as_str).unwrap_or("")
        );
        if let Some(r) = e.get("reason").and_then(Value::as_str) {
            line.push_str(&format!(" ({r})"));
        }
        out.push(line);
    } else if let Some(w) = it.get("warning") {
        out.push(format!(
            "warning: {}",
            w.get("message").and_then(Value::as_str).unwrap_or("")
        ));
    } else {
        for (k, v) in it.as_object().into_iter().flatten() {
            match v {
                Value::Array(a) if !a.is_empty() => {
                    out.push(format!("{k}:"));
                    for l in a {
                        out.push(format!("  {}", l.as_str().unwrap_or(&l.to_string())));
                    }
                }
                Value::Array(_) | Value::Null => {}
                _ => out.push(format!("{k}: {v}")),
            }
        }
    }
    out
}

/// A `@panics(never)` verdict as text: the claim, then one line per site
/// that may trap (an obligation listed above only by its ID), then the
/// help for the first site not listed above.
fn panics_text(p: &Value) -> Vec<String> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = vec![format!(
        "@panics(never) of `{}` is not proven; what may trap:",
        crate::prove::display_name(&s(p, "function"))
    )];
    let sites = p
        .get("blocking")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut help = None;
    for site in &sites {
        let id = s(site, "id");
        let head = if id.is_empty() {
            format!("{} `{}`", s(site, "kind"), s(site, "goal"))
        } else {
            format!("{id} {} `{}`", s(site, "kind"), s(site, "goal"))
        };
        if site.get("listed_above").and_then(Value::as_bool) == Some(true) {
            out.push(format!("  {head}: {} (listed above)", s(site, "status")));
            continue;
        }
        let mut line = format!("  {head}: {}", s(site, "detail"));
        if let Some(cx) = site.get("counterexample").and_then(Value::as_object) {
            let parts: Vec<String> = cx.iter().map(|(k, v)| format!("{k}={v}")).collect();
            line.push_str(&format!(" (counterexample {})", parts.join(" ")));
        }
        out.push(line);
        if help.is_none() {
            help = site.get("help").and_then(Value::as_str).map(str::to_string);
        }
    }
    if let Some(h) = help {
        out.push(format!("  help: {h}"));
    }
    out
}

/// Compact JSON: `ok`, the level, and per step `ok`, `summary` and the
/// `items` that need action (omitted when empty).
pub fn render_json(r: &Report) -> Value {
    let steps: Vec<Value> = r
        .steps
        .iter()
        .map(|st| {
            let mut v = json!({"step": st.name, "ok": st.ok, "summary": st.summary});
            if !st.items.is_empty() {
                v.as_object_mut()
                    .expect("object")
                    .insert("items".into(), Value::Array(st.items.clone()));
            }
            v
        })
        .collect();
    let mut v = json!({
        "ok": r.ok,
        "level": r.level.map(|l| l.as_str()),
        "steps": steps,
        "guarantees": r.guarantees,
    });
    if !r.ok {
        v.as_object_mut().expect("object").insert(
            "next".into(),
            json!(
                if matches!(r.steps.as_slice(), [step] if step.name=="spec") {
                    "fix the selected order and rerun its gate"
                } else {
                    "fix the first item, then run `fastc verify` again"
                }
            ),
        );
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_dropped() {
        let t = "No dependencies to fetch.\nCompiling: src/main.fc (verification V2)\nerror: boom\n---\n";
        assert_eq!(useful_lines(t, 10), vec!["error: boom".to_string()]);
    }

    #[test]
    fn diagnostics_become_items() {
        let t = r#"{"status": "error", "file": "src/main.fc", "diagnostics": [
            {"kind": "compile_error", "rule_id": "E_PARSE", "severity": "error",
             "span": {"file": "src/main.fc", "start": 1, "end": 2, "line": 3, "column": 9},
             "message": "expected identifier", "hint": "rename it"}]}"#;
        let items = diagnostic_items(t, Path::new("/nowhere")).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["line"], 3);
        assert_eq!(items[0]["hint"], "rename it");
        let text = item_text(&items[0]);
        assert_eq!(text[0], "src/main.fc:3:9: expected identifier");
        assert!(diagnostic_items(r#"{"status": "ok"}"#, Path::new("/")).is_none());
    }

    #[test]
    fn obligations_keep_only_what_a_fix_needs() {
        let o = json!({"id": "PO-1", "function": "f", "clause": "ensures", "index": 0,
            "status": "disproved", "level": "V3", "runtime_check": true, "goal": "result > 0",
            "reason": "long", "counterexample": {"x": 0}, "suggestion": {"requires": "x > 0"}});
        let it = obligation_item(&o);
        assert!(it.get("runtime_check").is_none() && it.get("index").is_none());
        let text = item_text(&it);
        assert_eq!(
            text[0],
            "PO-1 fn `f` ensures `result > 0`: disproved (counterexample x=0)"
        );
        assert_eq!(text[1], "  suggestion: @requires(x > 0)");
    }

    /// A `@panics(never)` claim blocks V3 too: counted and named (the 1.6
    /// transcript's "V3 blocked by 0" then "failed at prove").
    #[test]
    fn the_blocked_count_includes_panics_never() {
        let none = |_: &str| Vec::new();
        let callee = json!({"function": "port__parse_port", "status": "not_proven",
            "blocking": [{"kind": "callee", "goal": "str::byte_at", "status": "may_trap",
                          "detail": "it calls `str::byte_at`, which may trap",
                          "help": "avoid the call"}]});
        assert_eq!(
            blocked_summary("V3", &[], std::slice::from_ref(&callee), &[], &none),
            "V3 blocked by 1: @panics(never) of `port::parse_port`"
        );
        let ob = json!({"id": "PO-1"});
        assert_eq!(
            blocked_summary(
                "V3",
                std::slice::from_ref(&ob),
                std::slice::from_ref(&callee),
                &[],
                &none
            ),
            "V3 blocked by 2: 1 obligation(s); @panics(never) of `port::parse_port`"
        );
        // A claim that fails only on a listed obligation is not counted twice.
        let covered = json!({"function": "port__worker_port", "blocking": [
            {"kind": "overflow", "id": "PO-1", "goal": "a + b", "status": "runtime",
             "listed_above": true}]});
        assert_eq!(
            blocked_summary("V3", std::slice::from_ref(&ob), &[covered], &[], &none),
            "V3 blocked by 1; @panics(never) of `port::worker_port` fails on the obligation(s) listed"
        );
        assert_eq!(
            blocked_summary("V3", &[ob], &[], &[], &none),
            "V3 blocked by 1"
        );
        let stubs = |k: &str| {
            if k == "stubs_blocking" {
                vec![json!("m::f")]
            } else {
                Vec::new()
            }
        };
        assert_eq!(
            blocked_summary("V3", &[], &[], &[], &stubs),
            "V3 blocked by 1: @stub `m::f`"
        );
    }

    #[test]
    fn panics_never_items_are_text() {
        let item = json!({"panics_never": {"function": "port__parse_port",
            "status": "not_proven", "assumes": ["unsafe: vec::get[u8]"],
            "blocking": [
                {"kind": "ensures", "id": "PO-41", "goal": "s.len <= 5", "status": "runtime",
                 "detail": "not proven", "listed_above": true, "help": "x"},
                {"kind": "callee", "goal": "str::byte_at", "status": "may_trap",
                 "detail": "it calls `str::byte_at`, which may trap", "help": "avoid the call"}]}});
        let text = item_text(&item);
        assert_eq!(
            text,
            vec![
                "@panics(never) of `port::parse_port` is not proven; what may trap:",
                "  PO-41 ensures `s.len <= 5`: runtime (listed above)",
                "  callee `str::byte_at`: it calls `str::byte_at`, which may trap",
                "  help: avoid the call",
            ]
        );
        assert!(!text.iter().any(|l| l.contains('{')));
        // A message of several diagnostics keeps one per line.
        let lines = item_text(&json!({"message": "a.fc:1: one\nb.fc:2: two"}));
        assert_eq!(lines, vec!["a.fc:1: one", "b.fc:2: two"]);
    }

    #[test]
    fn sanitizer_lines_are_kept() {
        let e = "noise\n==1==ERROR: AddressSanitizer: heap-buffer-overflow\nmore\nSUMMARY: AddressSanitizer: x\n";
        assert_eq!(diagnostic_lines(e).len(), 2);
        assert_eq!(diagnostic_lines("plain\n"), vec!["plain".to_string()]);
    }
}
