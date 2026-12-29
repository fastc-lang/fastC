//! Compile-time and performance budget runner.
//!
//! Reads `compile-time-budget.toml` at the project root, executes each
//! benchmark `runs_per_benchmark` times (plus `warmup_runs` warmups),
//! aggregates the measurements, compares against the declared target, and
//! emits both a JSON artifact and a human-readable markdown table.
//!
//! Most budgets are wall-clock times in milliseconds (`target_ms`); peak
//! memory budgets are in megabytes (`target_mb`). Budgets with a
//! `fixture` run against a generated project (see [`fixture`]) instead of
//! files in the repository.
//!
//! Consumed by the CI budget gate (see `.github/workflows/budget.yml`) and
//! reproducible locally with `fastc bench`.

pub mod fixture;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::diag::CompileError;

/// Top-level shape of `compile-time-budget.toml`.
#[derive(Debug, Deserialize)]
pub struct BudgetConfig {
    #[serde(default)]
    pub budgets: BTreeMap<String, BudgetEntry>,
    #[serde(default)]
    pub measurement: MeasurementConfig,
    #[serde(default)]
    pub reporting: ReportingConfig,
}

#[derive(Debug, Deserialize)]
pub struct BudgetEntry {
    pub description: String,
    /// Wall-clock target in milliseconds. Exactly one of `target_ms` and
    /// `target_mb` must be set, matching the mode's unit.
    #[serde(default)]
    pub target_ms: Option<u64>,
    /// Peak resident memory target in megabytes (`peak_rss` mode).
    #[serde(default)]
    pub target_mb: Option<u64>,
    #[serde(default = "default_threshold")]
    pub regression_threshold: f64,
    #[serde(default)]
    pub inputs: Option<String>,
    /// Generated fixture to run against instead of `inputs`; see
    /// [`fixture::FIXTURES`].
    #[serde(default)]
    pub fixture: Option<String>,
    /// `false` makes the budget warn-only: over target is reported as a
    /// warning and never fails the gate.
    #[serde(default = "default_enforce")]
    pub enforce: bool,
    /// Free-form note carried into the report (e.g. the last measured
    /// value of a warn-only budget).
    #[serde(default)]
    pub note: Option<String>,
    pub mode: BudgetMode,
}

impl BudgetEntry {
    /// The target and its unit, or an error if the entry sets the wrong
    /// (or no) target for its mode.
    pub fn target(&self) -> Result<(u64, &'static str), String> {
        match (self.mode.unit(), self.target_ms, self.target_mb) {
            ("MB", None, Some(mb)) => Ok((mb, "MB")),
            ("ms", Some(ms), None) => Ok((ms, "ms")),
            (unit, _, _) => Err(format!(
                "mode {:?} needs exactly one target: {}",
                self.mode,
                if unit == "MB" {
                    "target_mb"
                } else {
                    "target_ms"
                }
            )),
        }
    }
}

fn default_threshold() -> f64 {
    0.20
}

fn default_enforce() -> bool {
    true
}

/// What the benchmark actually does. Each variant is implemented by
/// `run_one_mode` below.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum BudgetMode {
    /// Compile every input file to C. Closest to `fastc compile` on a project.
    Compile,
    /// Compile in `--dev` mode (tcc backend when available).
    CompileDev,
    /// Cold-cache `fastc check` on every input file.
    CheckCold,
    /// Run `fastc check` once (warmup) then again, measuring the second run.
    /// Currently a placeholder; produces the same number as CheckCold until
    /// Salsa caching lands.
    CheckWarm,
    /// Edit one function's contract in the fixture, then `fastc check` the
    /// whole fixture in a warm process. There is no incremental cache yet,
    /// so this re-checks every function. In a `scale_*` fixture the edit
    /// is to a module file, written to disk before the clock starts.
    CheckIncremental,
    /// Edit one function's contract in the fixture, then `fastc prove` the
    /// whole fixture with a warm SMT cache: only the edited obligations
    /// reach Z3. Requires Z3.
    ProveIncremental,
    /// Peak resident memory (MB) of `fastc obligations --no-smt` on the
    /// input: the full pipeline, syntactic discharge included, with no Z3
    /// process, so Z3's memory is excluded by construction. Unix only.
    PeakRss,
    /// `cargo build --release -p fastc`.
    CargoBuildRelease,
    /// Edit one function's body in a scale fixture (a `_nospec` one: the
    /// spec gate refuses unapproved specs), then `fastc build --level V3
    /// --cc` it in a child process: front end, proofs, the C of the edited
    /// module's unit and the link (RFC 0015 phase 3). Requires Z3 and
    /// a C compiler.
    BuildIncremental,
    /// `fastc build --level V3 --cc` with nothing changed since the last
    /// build: the project cache and the link skip (RFC 0015 phase 3).
    BuildNoop,
}

impl BudgetMode {
    /// Unit of the measured value.
    pub fn unit(self) -> &'static str {
        match self {
            BudgetMode::PeakRss => "MB",
            _ => "ms",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct MeasurementConfig {
    #[serde(default = "default_runs")]
    pub runs_per_benchmark: u32,
    #[serde(default = "default_warmup")]
    pub warmup_runs: u32,
    #[serde(default = "default_metric")]
    pub report_metric: String,
}

impl Default for MeasurementConfig {
    fn default() -> Self {
        Self {
            runs_per_benchmark: default_runs(),
            warmup_runs: default_warmup(),
            report_metric: default_metric(),
        }
    }
}

fn default_runs() -> u32 {
    5
}
fn default_warmup() -> u32 {
    2
}
fn default_metric() -> String {
    "min".to_string()
}

#[derive(Debug, Deserialize, Default)]
pub struct ReportingConfig {
    #[serde(default)]
    pub emit_json: Option<PathBuf>,
    #[serde(default)]
    pub emit_markdown: Option<PathBuf>,
}

/// Outcome of one measured benchmark.
#[derive(Debug, Serialize)]
pub struct BenchResult {
    pub name: String,
    pub description: String,
    pub mode: String,
    /// `ms` or `MB`; applies to `target`, `measured` and `all_runs`.
    pub unit: String,
    pub target: u64,
    pub measured: u64,
    pub regression_threshold: f64,
    pub enforce: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub status: BudgetStatus,
    pub all_runs: Vec<u64>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BudgetStatus {
    /// Measured at or under target.
    Pass,
    /// Within the regression threshold, or a warn-only failure.
    Warn,
    /// Exceeded the regression threshold or failed to measure. Fails CI.
    Fail,
    /// Unsupported on this platform (peak RSS outside Unix).
    Skip,
}

/// Top-level bench report — what `fastc bench` writes to disk.
#[derive(Debug, Serialize)]
pub struct BenchReport {
    pub fastc_version: String,
    pub host: String,
    pub results: Vec<BenchResult>,
    pub overall_status: BudgetStatus,
}

impl BenchReport {
    /// Render the report as a markdown table identical in shape to the CI
    /// comment the budget gate posts.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# fastC compile-time budget\n\n");
        out.push_str(&format!(
            "fastc {} | host: {}\n\n",
            self.fastc_version, self.host
        ));
        out.push_str("| Benchmark | Target | Measured | Δ | Status |\n");
        out.push_str("|-----------|-------:|---------:|--:|:------:|\n");
        for r in &self.results {
            if r.all_runs.is_empty() {
                let label = match r.status {
                    BudgetStatus::Skip => "Skipped",
                    BudgetStatus::Warn => "Error (warn-only)",
                    _ => "Error",
                };
                out.push_str(&format!(
                    "| {} | {}{} | — | — | {} |\n",
                    r.name, r.target, r.unit, label
                ));
                continue;
            }
            let delta_pct = if r.target == 0 {
                0.0
            } else {
                ((r.measured as f64 - r.target as f64) / r.target as f64) * 100.0
            };
            let status_icon = match r.status {
                BudgetStatus::Pass => "✓",
                BudgetStatus::Warn => "⚠",
                BudgetStatus::Fail => "✗",
                BudgetStatus::Skip => "—",
            };
            let warn_only = if r.enforce { "" } else { " (warn-only)" };
            out.push_str(&format!(
                "| {} | {}{} | {}{} | {:+.1}% | {}{} |\n",
                r.name, r.target, r.unit, r.measured, r.unit, delta_pct, status_icon, warn_only
            ));
        }
        let notes: Vec<&BenchResult> = self.results.iter().filter(|r| r.note.is_some()).collect();
        if !notes.is_empty() {
            out.push('\n');
            for r in notes {
                out.push_str(&format!(
                    "- {}: {}\n",
                    r.name,
                    r.note.as_deref().unwrap_or("")
                ));
            }
        }
        out.push_str(&format!("\nOverall: {:?}\n", self.overall_status));
        out
    }

    /// Render as pretty-printed JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// Locate `compile-time-budget.toml` starting from `start_dir`, walking up.
pub fn find_budget_toml(start_dir: &Path) -> Option<PathBuf> {
    let mut dir = start_dir;
    loop {
        let candidate = dir.join("compile-time-budget.toml");
        if candidate.exists() {
            return Some(candidate);
        }
        {
            let parent = dir.parent()?;
            dir = parent
        }
    }
}

/// Parse the budget TOML at `path`.
pub fn load_budget(path: &Path) -> Result<BudgetConfig, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path.display(), e))?;
    toml::from_str::<BudgetConfig>(&text).map_err(|e| format!("parse {}: {}", path.display(), e))
}

/// Directory (under the project root) where fixtures are generated.
pub fn fixture_dir(project_root: &Path) -> PathBuf {
    project_root.join("target").join("bench-fixture")
}

/// Run every benchmark declared in `config`, in deterministic order, and
/// return an aggregated `BenchReport`.
pub fn run_all(config: &BudgetConfig, project_root: &Path) -> BenchReport {
    let mut results = Vec::with_capacity(config.budgets.len());
    let mut any_fail = false;
    let mut any_warn = false;

    // Generate each fixture once per run, fresh, so SMT caches start empty
    // and the numbers do not depend on a previous `fastc bench`.
    let mut fixtures: BTreeMap<String, Result<PathBuf, String>> = BTreeMap::new();
    for entry in config.budgets.values() {
        if let Some(name) = &entry.fixture {
            fixtures
                .entry(name.clone())
                .or_insert_with(|| fixture::write_project(name, &fixture_dir(project_root)));
        }
    }

    // Peak-memory budgets run first. On Linux a child's `ru_maxrss`
    // includes the memory of the process it was forked from, so after an
    // in-process measurement of a large fixture (`incremental_prove_100k`)
    // every later child would report this process's size instead of its
    // own. The report keeps the configured order.
    let mut order: Vec<(&String, &BudgetEntry)> = config.budgets.iter().collect();
    order.sort_by_key(|(_, e)| e.mode != BudgetMode::PeakRss);
    let mut by_name: BTreeMap<&str, BenchResult> = BTreeMap::new();
    for (name, entry) in order {
        let inputs = match &entry.fixture {
            Some(f) => fixtures[f].clone().map(|p| vec![p]),
            None => resolve_inputs(entry.inputs.as_deref(), project_root),
        };
        let result = run_one(name, entry, inputs, &config.measurement, project_root);
        match result.status {
            BudgetStatus::Fail => any_fail = true,
            BudgetStatus::Warn => any_warn = true,
            _ => {}
        }
        by_name.insert(name.as_str(), result);
    }
    for name in config.budgets.keys() {
        if let Some(r) = by_name.remove(name.as_str()) {
            results.push(r);
        }
    }

    let overall = if any_fail {
        BudgetStatus::Fail
    } else if any_warn {
        BudgetStatus::Warn
    } else {
        BudgetStatus::Pass
    };

    BenchReport {
        fastc_version: crate::VERSION.to_string(),
        host: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        results,
        overall_status: overall,
    }
}

fn run_one(
    name: &str,
    entry: &BudgetEntry,
    inputs: Result<Vec<PathBuf>, String>,
    measurement: &MeasurementConfig,
    project_root: &Path,
) -> BenchResult {
    let mut result = BenchResult {
        name: name.to_string(),
        description: entry.description.clone(),
        mode: format!("{:?}", entry.mode),
        unit: entry.mode.unit().to_string(),
        target: entry.target_ms.or(entry.target_mb).unwrap_or(0),
        measured: 0,
        regression_threshold: entry.regression_threshold,
        enforce: entry.enforce,
        note: entry.note.clone(),
        status: BudgetStatus::Skip,
        all_runs: vec![],
    };
    let error = |mut result: BenchResult, why: String| {
        result.status = if entry.enforce {
            BudgetStatus::Fail
        } else {
            BudgetStatus::Warn
        };
        eprintln!("  {}: measurement error ({})", name, why);
        let mut note = format!("Measurement error: {why}");
        if let Some(original) = result.note {
            note.push_str(&format!("; {original}"));
        }
        result.note = Some(note);
        result
    };
    let (target, unit) = match entry.target() {
        Ok(t) => t,
        Err(e) => return error(result, e),
    };
    result.target = target;
    let inputs = match inputs {
        Ok(i) => i,
        Err(e) => return error(result, e),
    };
    if cfg!(not(unix)) && entry.mode == BudgetMode::PeakRss {
        result.note = Some("Skipped: peak_rss is only measured on Unix".into());
        return result;
    }

    let runs = match collect_runs(measurement, || {
        run_one_mode(entry.mode, &inputs, entry.fixture.as_deref(), project_root)
    }) {
        Ok(runs) => runs,
        Err(e) => return error(result, e),
    };

    let measured = aggregate(&runs, &measurement.report_metric);
    let mut status = classify(measured, target, entry.regression_threshold);
    if !entry.enforce && status == BudgetStatus::Fail {
        status = BudgetStatus::Warn;
    }

    eprintln!(
        "  {}: {}{} (target {}{}, {:?}{})",
        name,
        measured,
        unit,
        target,
        unit,
        status,
        if entry.enforce { "" } else { ", warn-only" }
    );

    result.measured = measured;
    result.status = status;
    result.all_runs = runs;
    result
}

/// Warmups prime the caches. Only a complete set of samples can be aggregated.
fn collect_runs(
    measurement: &MeasurementConfig,
    mut run: impl FnMut() -> Result<u64, String>,
) -> Result<Vec<u64>, String> {
    if measurement.runs_per_benchmark == 0 {
        return Err("runs_per_benchmark must be positive".into());
    }
    for _ in 0..measurement.warmup_runs {
        run().map_err(|e| format!("warmup: {e}"))?;
    }
    (0..measurement.runs_per_benchmark).map(|_| run()).collect()
}

fn resolve_inputs(pattern: Option<&str>, project_root: &Path) -> Result<Vec<PathBuf>, String> {
    let Some(pat) = pattern else {
        return Ok(vec![]);
    };

    // Tiny glob: only support `<dir>/**/*.fc`, `<dir>/*.fc`, or an exact file
    // path. Anything more elaborate is a CI surface we don't need yet and a
    // full glob crate is an unnecessary dependency.
    let (prefix, recursive) = if let Some((prefix, _)) = pat.split_once("/**") {
        (prefix, true)
    } else if let Some(prefix) = pat.strip_suffix("/*.fc") {
        (prefix, false)
    } else {
        let path = project_root.join(pat);
        if !path.is_file() {
            return Err(format!("input is not a file: {}", path.display()));
        }
        return Ok(vec![path]);
    };
    let mut out = Vec::new();
    visit_fc_files(&project_root.join(prefix), recursive, &mut out)
        .map_err(|e| format!("resolve {pat}: {e}"))?;
    out.sort();
    Ok(out)
}

fn visit_fc_files(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if recursive {
                visit_fc_files(&path, true, out)?;
            }
        } else if path.extension().is_some_and(|e| e == "fc") {
            out.push(path);
        }
    }
    Ok(())
}

/// Distinct edit number for every incremental run in this process, so
/// each run's edited contract is new to the SMT cache.
static EDIT_COUNTER: AtomicU64 = AtomicU64::new(1);

/// The single input of a fixture-based mode, read from disk.
fn single_input(inputs: &[PathBuf]) -> Result<(String, &Path), String> {
    let [path] = inputs else {
        return Err("this mode needs exactly one input (use `fixture = ...`)".to_string());
    };
    let source =
        std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path.display(), e))?;
    Ok((source, path.as_path()))
}

/// Run one measurement; the value is in the mode's unit.
/// The source to check after a one-contract edit to `fixture`, and its
/// path: `contracts_10k` is edited in memory; a scale fixture's edit is
/// to a module file, so it is written to disk and the entry file read.
fn edited_input(inputs: &[PathBuf], fixture: Option<&str>) -> Result<(String, PathBuf), String> {
    let n = EDIT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let [path] = inputs else {
        return Err("this mode needs exactly one input (use `fixture = ...`)".to_string());
    };
    match fixture.filter(|f| fixture::scale_modules(f).is_some()) {
        Some(name) => {
            fixture::write_edit(name, path, fixture::EditKind::Contract, n)?;
            let (source, path) = single_input(inputs)?;
            Ok((source, path.to_path_buf()))
        }
        None => {
            let (source, path) = single_input(inputs)?;
            Ok((fixture::edited(&source, n), path.to_path_buf()))
        }
    }
}

fn run_one_mode(
    mode: BudgetMode,
    inputs: &[PathBuf],
    fixture: Option<&str>,
    project_root: &Path,
) -> Result<u64, String> {
    // Fixture modes do their setup (read, edit) before the clock starts.
    match mode {
        BudgetMode::CheckIncremental => {
            let (edited, path) = edited_input(inputs, fixture)?;
            let filename = path.display().to_string();
            let start = Instant::now();
            check_in_process(&edited, &filename)?;
            return Ok(start.elapsed().as_millis() as u64);
        }
        BudgetMode::ProveIncremental => {
            if !crate::discharge::SmtBackend::detect().is_available() {
                return Err("z3 not on PATH".to_string());
            }
            let (edited, path) = edited_input(inputs, fixture)?;
            let filename = path.display().to_string();
            let req = crate::prove::ProveRequest {
                cache_root: crate::prove::cache_root_for(&path),
                ..Default::default()
            };
            let start = Instant::now();
            let report = crate::prove::prove_source(&edited, &filename, &req)
                .map_err(stringify_compile_err)?;
            let elapsed = start.elapsed().as_millis() as u64;
            if report.disproved_count() > 0 {
                return Err(format!(
                    "{} obligation(s) disproved in the fixture",
                    report.disproved_count()
                ));
            }
            return Ok(elapsed);
        }
        BudgetMode::BuildIncremental | BudgetMode::BuildNoop => {
            if !crate::discharge::SmtBackend::detect().is_available() {
                return Err("z3 not on PATH".to_string());
            }
            let [path] = inputs else {
                return Err("this mode needs exactly one input (use `fixture = ...`)".to_string());
            };
            if mode == BudgetMode::BuildIncremental {
                let name = fixture.ok_or("this mode needs a scale fixture")?;
                let n = EDIT_COUNTER.fetch_add(1, Ordering::Relaxed);
                fixture::write_edit(name, path, fixture::EditKind::Body, n)?;
            }
            let root = path
                .parent()
                .and_then(Path::parent)
                .ok_or("the fixture's entry file is not in src/")?;
            let exe = std::env::current_exe().map_err(|e| format!("current_exe: {}", e))?;
            let start = Instant::now();
            let out = Command::new(exe)
                .args(["build", "--level", "V3", "--cc"])
                .current_dir(root)
                .output()
                .map_err(|e| format!("spawn fastc build: {}", e))?;
            let elapsed = start.elapsed().as_millis() as u64;
            if !out.status.success() {
                // A rendered diagnostic may end in blank lines and a box border.
                let stderr = String::from_utf8_lossy(&out.stderr);
                let diagnostic = stderr
                    .lines()
                    .rev()
                    .map(str::trim)
                    .find(|line| line.chars().any(char::is_alphanumeric))
                    .unwrap_or("no diagnostic on stderr");
                return Err(format!("fastc build failed ({}): {diagnostic}", out.status));
            }
            return Ok(elapsed);
        }
        BudgetMode::PeakRss => {
            let (_, path) = single_input(inputs)?;
            let exe = std::env::current_exe().map_err(|e| format!("current_exe: {}", e))?;
            let mut cmd = Command::new(exe);
            cmd.arg("obligations").arg(path).arg("--no-smt");
            return child_peak_rss_mb(cmd);
        }
        _ => {}
    }

    let start = Instant::now();
    match mode {
        BudgetMode::Compile
        | BudgetMode::CompileDev
        | BudgetMode::CheckCold
        | BudgetMode::CheckWarm => {
            if inputs.is_empty() {
                return Err("no inputs matched the configured pattern".to_string());
            }
            for input in inputs {
                let filename = input.display().to_string();
                let source =
                    std::fs::read_to_string(input).map_err(|e| format!("read {filename}: {e}"))?;
                if matches!(mode, BudgetMode::Compile | BudgetMode::CompileDev) {
                    compile_in_process(&source, &filename)
                } else {
                    check_in_process(&source, &filename)
                }
                .map_err(|e| format!("{filename}: {e}"))?;
            }
        }
        BudgetMode::CargoBuildRelease => {
            let status = Command::new("cargo")
                .args(["build", "--release", "-p", "fastc"])
                .current_dir(project_root)
                .status()
                .map_err(|e| format!("spawn cargo: {}", e))?;
            if !status.success() {
                return Err(format!("cargo build failed ({status})"));
            }
        }
        BudgetMode::CheckIncremental
        | BudgetMode::ProveIncremental
        | BudgetMode::PeakRss
        | BudgetMode::BuildIncremental
        | BudgetMode::BuildNoop => {
            unreachable!("handled above")
        }
    }
    Ok(start.elapsed().as_millis() as u64)
}

/// Peak RSS in MB (rounded up) of the process `cmd` starts, read from
/// `wait4` for that one child, so memory used by earlier children of
/// this process (such as a `cargo build`) cannot leak in. The child must
/// exit 0.
#[cfg(unix)]
fn child_peak_rss_mb(mut cmd: Command) -> Result<u64, String> {
    use std::process::Stdio;

    let child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn: {}", e))?;
    let pid = child.id() as libc::pid_t;
    let mut status: libc::c_int = 0;
    // SAFETY: `rusage` is plain old data, so all-zero is a valid value.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `pid` is our own unreaped child and `status` / `usage` are
    // valid for writes. `child` is never waited on elsewhere, and
    // dropping a `std::process::Child` neither waits nor kills.
    let rc = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
    if rc != pid {
        return Err(format!("wait4: {}", std::io::Error::last_os_error()));
    }
    if !libc::WIFEXITED(status) || libc::WEXITSTATUS(status) != 0 {
        return Err("the measured command failed".to_string());
    }
    // ru_maxrss is in kilobytes on Linux and in bytes on macOS.
    let max_rss = usage.ru_maxrss.max(0) as u64;
    let bytes = if cfg!(target_os = "macos") {
        max_rss
    } else {
        max_rss * 1024
    };
    Ok(bytes.div_ceil(1024 * 1024))
}

#[cfg(not(unix))]
fn child_peak_rss_mb(_cmd: Command) -> Result<u64, String> {
    Err("peak_rss is only measured on Unix".to_string())
}

fn compile_in_process(source: &str, filename: &str) -> Result<(), String> {
    crate::compile_with_options(source, filename, false)
        .map(|_| ())
        .map_err(stringify_compile_err)
}

fn check_in_process(source: &str, filename: &str) -> Result<(), String> {
    crate::check(source, filename).map_err(stringify_compile_err)
}

fn stringify_compile_err(e: CompileError) -> String {
    // Debug output includes the entire source file, which can exceed the
    // size limit for the PR comment.
    e.to_string()
}

fn aggregate(samples: &[u64], metric: &str) -> u64 {
    match metric {
        "min" => *samples.iter().min().unwrap_or(&0),
        "max" => *samples.iter().max().unwrap_or(&0),
        "median" => {
            let mut sorted: Vec<u64> = samples.to_vec();
            sorted.sort_unstable();
            sorted[sorted.len() / 2]
        }
        _ => {
            // mean by default
            let sum: u64 = samples.iter().sum();
            sum / samples.len() as u64
        }
    }
}

fn classify(measured: u64, target: u64, threshold: f64) -> BudgetStatus {
    if measured <= target {
        BudgetStatus::Pass
    } else {
        let over = (measured as f64 - target as f64) / target.max(1) as f64;
        if over > threshold {
            BudgetStatus::Fail
        } else {
            BudgetStatus::Warn
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_at_target_is_pass() {
        assert_eq!(classify(100, 100, 0.20), BudgetStatus::Pass);
    }

    #[test]
    fn classify_within_threshold_is_warn() {
        // 110 vs target 100 = +10%, threshold 0.20 = +20%.
        assert_eq!(classify(110, 100, 0.20), BudgetStatus::Warn);
    }

    #[test]
    fn classify_over_threshold_is_fail() {
        // 150 vs target 100 = +50%, exceeds 0.20.
        assert_eq!(classify(150, 100, 0.20), BudgetStatus::Fail);
    }

    #[test]
    fn aggregate_min_picks_smallest() {
        assert_eq!(aggregate(&[10, 5, 20, 15], "min"), 5);
    }

    #[test]
    fn aggregate_median_middle() {
        assert_eq!(aggregate(&[1, 2, 3, 4, 5], "median"), 3);
    }

    #[test]
    fn one_failed_sample_invalidates_the_whole_measurement() {
        let config = MeasurementConfig {
            warmup_runs: 1,
            runs_per_benchmark: 3,
            ..Default::default()
        };
        let mut outcomes = [Ok(50), Ok(10), Err("failed".into()), Ok(5)].into_iter();
        let result = collect_runs(&config, || outcomes.next().unwrap());
        assert_eq!(result, Err("failed".into()));
        assert_eq!(outcomes.next(), Some(Ok(5)));
    }

    #[test]
    fn setup_and_input_errors_are_reported_alongside_other_results() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bad.fc"), "// source marker\nfn broken(").unwrap();
        let cfg: BudgetConfig = toml::from_str(
            r#"
[budgets.build]
description = "missing fixture"
mode = "build_incremental"
fixture = "unknown"
target_ms = 100

[budgets.check]
description = "invalid input"
mode = "check_cold"
inputs = "bad.fc"
target_ms = 100
enforce = false

[budgets.compile]
description = "missing input"
mode = "compile"
inputs = "missing.fc"
target_ms = 100
"#,
        )
        .unwrap();
        let report = run_all(&cfg, dir.path());
        assert_eq!(report.overall_status, BudgetStatus::Fail);
        assert!(!report.to_markdown().contains("source marker"));
        assert_eq!(report.results.len(), 3);
        for (row, reason) in report
            .results
            .iter()
            .zip(["unknown fixture", "bad.fc", "missing.fc"])
        {
            assert_eq!(
                row.status,
                if row.enforce {
                    BudgetStatus::Fail
                } else {
                    BudgetStatus::Warn
                }
            );
            assert!(row.all_runs.is_empty());
            assert!(row.note.as_ref().unwrap().contains(reason), "{row:?}");
        }
    }

    #[test]
    fn budget_toml_parses() {
        let s = r#"
[budgets.test]
description = "demo"
target_ms = 100
mode = "check_cold"
inputs = "examples/foo.fc"
"#;
        let cfg: BudgetConfig = toml::from_str(s).unwrap();
        assert_eq!(cfg.budgets.len(), 1);
        let entry = cfg.budgets.get("test").unwrap();
        assert_eq!(entry.target(), Ok((100, "ms")));
        assert_eq!(entry.mode, BudgetMode::CheckCold);
        assert!(entry.enforce);
    }

    #[test]
    fn rss_budget_needs_target_mb() {
        let s = r#"
[budgets.rss]
description = "rss"
target_mb = 128
fixture = "contracts_10k"
mode = "peak_rss"

[budgets.bad]
description = "wrong unit"
target_ms = 128
mode = "peak_rss"
"#;
        let cfg: BudgetConfig = toml::from_str(s).unwrap();
        assert_eq!(cfg.budgets["rss"].target(), Ok((128, "MB")));
        assert!(cfg.budgets["bad"].target().is_err());
    }

    #[test]
    fn repo_budget_toml_is_valid() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compile-time-budget.toml");
        let cfg = load_budget(&path).unwrap();
        for (name, entry) in &cfg.budgets {
            assert!(entry.target().is_ok(), "{}: {:?}", name, entry.target());
            if let Some(f) = &entry.fixture {
                let base = f.strip_suffix("_nospec").unwrap_or(f);
                assert!(fixture::FIXTURES.contains(&base), "{}: {}", name, f);
            }
        }
    }

    #[test]
    fn warn_only_budget_never_fails() {
        let s = r#"
[budgets.slow]
description = "slow"
target_ms = 1
regression_threshold = 0.0
enforce = false
note = "measured 300 ms locally"
fixture = "contracts_10k"
mode = "check_incremental"
"#;
        let cfg: BudgetConfig = toml::from_str(s).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = BudgetConfig {
            budgets: cfg.budgets,
            measurement: MeasurementConfig {
                runs_per_benchmark: 1,
                warmup_runs: 0,
                report_metric: "min".into(),
            },
            reporting: ReportingConfig::default(),
        };
        let report = run_all(&config, dir.path());
        let r = &report.results[0];
        // A 10K-line check takes more than 1 ms, so this is over target
        // by far more than the threshold: Fail if it were enforced.
        assert!(r.measured > 1, "{:?}", r);
        assert_eq!(r.status, BudgetStatus::Warn, "{:?}", r);
        let md = report.to_markdown();
        assert!(md.contains("(warn-only)"), "{}", md);
        assert!(md.contains("measured 300 ms locally"), "{}", md);
    }

    #[cfg(unix)]
    #[test]
    fn child_peak_rss_reports_a_positive_size() {
        let mut ok = Command::new("sh");
        ok.args(["-c", "exit 0"]);
        let mb = child_peak_rss_mb(ok).unwrap();
        assert!((1..1024).contains(&mb), "{} MB", mb);

        let mut failing = Command::new("sh");
        failing.args(["-c", "exit 3"]);
        assert!(child_peak_rss_mb(failing).is_err());
    }
}
