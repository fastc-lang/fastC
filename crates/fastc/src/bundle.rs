//! Proof bundles and `fastc recheck` (#184).
//!
//! `fastc prove --bundle DIR` and `fastc build --bundle DIR` write every
//! SMT query the verdict used, exactly as sent to Z3 (or as looked up in
//! the proof cache), with the answer used, the solver's identity and
//! resource limit, the full report (verdict and assumptions included)
//! and a manifest of SHA-256 hashes. `fastc recheck DIR` re-runs every
//! query with no cache at all, optionally with another solver, and fails
//! on any answer that differs. The bundle is self-contained: recheck
//! needs neither the sources nor a fastC project.
//!
//! ## Layout
//!
//! ```text
//! DIR/
//!   manifest.json          schema, compiler, level and V3 rule, solver, inputs, files, queries
//!   manifest.json.sha256   `<sha256>  manifest.json` (sha256sum format)
//!   report.json            the `fastc prove --output-format json` report
//!   assumptions.json       the assumptions ledger (#183)
//!   queries/<sha256>.smt2  one SMT-LIB script per query
//! ```
//!
//! The bundle is deterministic: the same sources, compiler, solver binary
//! and resource limit give the same bytes. Paths are relative to the
//! project root, and the only timestamp, `created`, is
//! `SOURCE_DATE_EPOCH` when it is set (else absent).
//!
//! ## What it does and does not establish
//!
//! The hashes detect a bundle edited by accident or by someone who did
//! not recompute them; they are not a signature (sign the directory, or
//! publish it as a release asset next to the signed binaries). Recheck
//! re-runs the solver on the recorded queries, which catches a poisoned
//! proof cache and a forged answer. It does not show that the queries
//! encode the sources: for that, rebuild the bundle from the sources
//! with an empty cache and compare `manifest.json.sha256`. Proofs by the
//! syntactic and interval tiers send no query; they are part of the
//! compiler, which recheck trusts like any build does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::discharge::RecordedQuery;

/// Schema tag of `manifest.json`.
pub const SCHEMA: &str = "fastc.bundle.v1";
/// The manifest's file name.
pub const MANIFEST: &str = "manifest.json";
/// The file holding the manifest's hash.
pub const MANIFEST_DIGEST: &str = "manifest.json.sha256";
/// Environment variable naming a cvc5 binary for `fastc recheck --solver
/// cvc5` (and every other use of cvc5, #90).
pub use crate::discharge::CVC5_ENV;

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    crate::db::sha256(bytes)
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect()
}

/// Which solver produced the answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolverInfo {
    /// The solver mode that decided (#90): `z3`, `cvc5`, `portfolio` or
    /// `cross-check`.
    pub name: String,
    /// The first line of `z3 --version` (of `cvc5 --version` for `cvc5`),
    /// if it could be run.
    pub version: Option<String>,
    /// The first line of `cvc5 --version`, when a mode other than `cvc5`
    /// also runs cvc5 (`portfolio`, `cross-check`).
    pub cvc5_version: Option<String>,
    /// SHA-256 of the solver binary.
    pub sha256: Option<String>,
    /// The per-query resource limit (also in every script).
    pub rlimit: u64,
}

impl SolverInfo {
    /// The solvers [`crate::discharge::SmtBackend::detect_for`] finds for
    /// `mode`, at `rlimit`. The version and hash are Z3's, or cvc5's for
    /// the `cvc5` mode.
    pub fn detect(rlimit: u64, mode: crate::discharge::Solver) -> Self {
        use crate::discharge::Solver;
        let b = crate::discharge::SmtBackend::detect_for(mode);
        let (version, bin) = match mode {
            Solver::Cvc5 => (b.cvc5_version(), b.cvc5_path()),
            _ => (b.version(), b.path()),
        };
        SolverInfo {
            name: mode.as_str().to_string(),
            version,
            cvc5_version: matches!(mode, Solver::Portfolio | Solver::CrossCheck)
                .then(|| b.cvc5_version())
                .flatten(),
            sha256: bin
                .and_then(|p| std::fs::read(p).ok())
                .map(|b| sha256_hex(&b)),
            rlimit,
        }
    }
}

/// Everything a bundle holds.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The entry file, relative to the project root.
    pub entry: String,
    /// The level the verdict is for.
    pub level: crate::verify::VerifyLevel,
    /// `[verification] allow_unknown` of the verdict.
    pub allow_unknown: bool,
    /// `[verification] allow_runtime_checks` of the verdict: whether V3
    /// required every safety check proven (RFC 0014) or accepted kept
    /// runtime checks (the 1.5 rule).
    pub allow_runtime_checks: bool,
    pub solver: SolverInfo,
    /// `(relative path, SHA-256)` of every input: the project's sources,
    /// specs, `fastc.toml`, `fastc.lock` and `specs.lock`.
    pub inputs: Vec<(String, String)>,
    /// The JSON report, verdict included.
    pub report: String,
    /// The assumptions document ([`crate::assumptions::Document`]).
    pub assumptions: String,
    pub queries: Vec<RecordedQuery>,
}

/// `(relative path, SHA-256)` of the inputs of a compile of `entry`: in a
/// project, every `.fc` under `src/`, every `.fcs` under `specs/`, and
/// `fastc.toml`, `fastc.lock` and `specs.lock`; outside one, the file
/// alone. Line endings are normalised to LF before hashing. Returns the
/// root the paths are relative to as well.
pub fn inputs_of(entry: &Path) -> (PathBuf, Vec<(String, String)>) {
    fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, ext, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
                out.push(p);
            }
        }
    }
    let abs = std::path::absolute(entry).unwrap_or_else(|_| entry.to_path_buf());
    let dir = abs.parent().unwrap_or(Path::new(".")).to_path_buf();
    let root = crate::deps::Manifest::find(&dir).and_then(|m| m.parent().map(Path::to_path_buf));
    let (root, files) = match root {
        Some(root) => {
            let mut files = Vec::new();
            walk(&root.join("src"), "fc", &mut files);
            walk(&root.join("specs"), "fcs", &mut files);
            for f in ["fastc.toml", "fastc.lock", "specs.lock"] {
                if root.join(f).is_file() {
                    files.push(root.join(f));
                }
            }
            if !files.contains(&abs) {
                files.push(abs.clone());
            }
            (root, files)
        }
        None => (dir, vec![abs.clone()]),
    };
    let mut out: Vec<(String, String)> = files
        .iter()
        .filter_map(|f| {
            let text = std::fs::read(f).ok()?;
            let text = String::from_utf8_lossy(&text).replace("\r\n", "\n");
            Some((rel(&root, f), sha256_hex(text.as_bytes())))
        })
        .collect();
    out.sort();
    out.dedup();
    (root, out)
}

/// `path` relative to `root`, with `/` separators.
pub fn rel(root: &Path, path: &Path) -> String {
    let r = path.strip_prefix(root).unwrap_or(path);
    r.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn query_file(q: &RecordedQuery) -> String {
    format!("queries/{}.smt2", q.sha256)
}

/// The V3 rule a verdict was reached under (RFC 0014): `no_runtime_traps`
/// (every obligation and every safety check proven), or
/// `runtime_checks_allowed` (`allow_runtime_checks = true`, the 1.5
/// rule).
pub fn v3_rule(allow_runtime_checks: bool) -> &'static str {
    if allow_runtime_checks {
        "runtime_checks_allowed"
    } else {
        "no_runtime_traps"
    }
}

impl Bundle {
    /// The manifest's `verification` object: the level and the rule the
    /// verdict was reached under, so a recheck (and a reader) knows what
    /// the answers were taken to establish.
    pub fn verification(&self) -> serde_json::Value {
        serde_json::json!({
            "level": self.level.as_str(),
            "v3_rule": v3_rule(self.allow_runtime_checks),
            "allow_unknown": self.allow_unknown,
            "allow_runtime_checks": self.allow_runtime_checks,
        })
    }

    /// The manifest, without its own hash.
    pub fn manifest(&self) -> serde_json::Value {
        let mut files: Vec<(String, String)> = vec![
            (
                "assumptions.json".to_string(),
                sha256_hex(self.assumptions.as_bytes()),
            ),
            (
                "report.json".to_string(),
                sha256_hex(self.report.as_bytes()),
            ),
        ];
        files.extend(
            self.queries
                .iter()
                .map(|q| (query_file(q), q.sha256.clone())),
        );
        files.sort();
        let mut answers: BTreeMap<&str, usize> = BTreeMap::new();
        for q in &self.queries {
            *answers.entry(q.answer).or_insert(0) += 1;
        }
        let mut m = serde_json::json!({
            "schema": SCHEMA,
            "compiler": format!("fastc {}", crate::VERSION),
            "entry": self.entry,
            "level": self.level.as_str(),
            "verification": self.verification(),
            "solver": {
                "name": self.solver.name,
                "version": self.solver.version,
                "sha256": self.solver.sha256,
                "rlimit": self.solver.rlimit,
            },
            "inputs": self.inputs.iter().map(|(p, h)| serde_json::json!({"path": p, "sha256": h})).collect::<Vec<_>>(),
            "files": files.iter().map(|(p, h)| serde_json::json!({"path": p, "sha256": h})).collect::<Vec<_>>(),
            "queries": self.queries.iter().map(|q| serde_json::json!({
                "file": query_file(q),
                "answer": q.answer,
                "obligations": q.obligations,
            })).collect::<Vec<_>>(),
            "answers": answers,
        });
        if let Some(v) = &self.solver.cvc5_version {
            m["solver"]["cvc5_version"] = v.clone().into();
        }
        if let Some(epoch) = std::env::var("SOURCE_DATE_EPOCH")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
        {
            m["created"] = epoch.into();
        }
        m
    }

    /// Write the bundle to `dir`, creating it. A bundle already there is
    /// replaced; a directory holding anything else is refused.
    pub fn write(&self, dir: &Path) -> Result<(), String> {
        self.write_with_digest(dir).map(|_| ())
    }

    pub(crate) fn write_with_digest(&self, dir: &Path) -> Result<String, String> {
        if dir.exists() {
            let foreign = std::fs::read_dir(dir)
                .map_err(|e| format!("{}: {}", dir.display(), e))?
                .flatten()
                .any(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    !matches!(
                        n.as_str(),
                        MANIFEST | MANIFEST_DIGEST | "report.json" | "assumptions.json" | "queries"
                    )
                });
            if foreign {
                return Err(format!(
                    "{} exists and is not a proof bundle; choose an empty or new directory",
                    dir.display()
                ));
            }
            let _ = std::fs::remove_dir_all(dir.join("queries"));
        }
        let io = |e: std::io::Error| format!("writing {}: {}", dir.display(), e);
        std::fs::create_dir_all(dir.join("queries")).map_err(io)?;
        for q in &self.queries {
            std::fs::write(dir.join(query_file(q)), &q.script).map_err(io)?;
        }
        std::fs::write(dir.join("report.json"), &self.report).map_err(io)?;
        std::fs::write(dir.join("assumptions.json"), &self.assumptions).map_err(io)?;
        let mut manifest = serde_json::to_string_pretty(&self.manifest()).unwrap_or_default();
        manifest.push('\n');
        std::fs::write(dir.join(MANIFEST), &manifest).map_err(io)?;
        let digest = sha256_hex(manifest.as_bytes());
        std::fs::write(
            dir.join(MANIFEST_DIGEST),
            format!("{}  {}\n", digest, MANIFEST),
        )
        .map_err(io)?;
        Ok(digest)
    }
}

/// Which solver `fastc recheck` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecheckSolver {
    /// Z3 (`FASTC_Z3`, else `z3` on PATH): every answer must be the same.
    #[default]
    Z3,
    /// cvc5 ([`CVC5_ENV`]): a cross-check. `sat` against `unsat` either
    /// way is a disagreement; an answer cvc5 does not give (`unknown`, a
    /// timeout) leaves the query unconfirmed.
    Cvc5,
}

impl RecheckSolver {
    pub fn as_str(self) -> &'static str {
        match self {
            RecheckSolver::Z3 => "z3",
            RecheckSolver::Cvc5 => "cvc5",
        }
    }
}

/// How one query fared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The solver gave the recorded answer.
    Agrees,
    /// It gave another answer: the recorded verdict is not reproduced.
    Differs,
    /// cvc5 gave no verdict (`unknown`, a timeout, an error).
    Unconfirmed(String),
    /// Not rechecked: the recorded answer was a wall-clock timeout, or
    /// the query uses a Z3 extension cvc5 lacks.
    Skipped(String),
}

/// One query's recheck.
#[derive(Debug, Clone)]
pub struct QueryCheck {
    pub file: String,
    pub expected: String,
    pub got: String,
    pub obligations: Vec<String>,
    pub outcome: Outcome,
}

/// The result of [`recheck`].
#[derive(Debug, Clone, Default)]
pub struct Recheck {
    /// Files whose hash does not match, missing files, unlisted files, a
    /// manifest whose own hash does not match: any of these fails.
    pub integrity: Vec<String>,
    pub solver: String,
    pub solver_version: Option<String>,
    /// The solver the bundle was made with, from the manifest.
    pub bundle_solver: Option<String>,
    /// The manifest's `verification` object (level and V3 rule), when it
    /// has one.
    pub verification: Option<serde_json::Value>,
    pub queries: Vec<QueryCheck>,
    /// Notes that do not fail the recheck.
    pub notes: Vec<String>,
}

impl Recheck {
    /// Queries whose answer differs.
    pub fn differing(&self) -> Vec<&QueryCheck> {
        self.queries
            .iter()
            .filter(|q| q.outcome == Outcome::Differs)
            .collect()
    }

    /// Did the bundle check out: intact, and no answer differs?
    pub fn passed(&self) -> bool {
        self.integrity.is_empty() && self.differing().is_empty()
    }

    fn count(&self, f: impl Fn(&Outcome) -> bool) -> usize {
        self.queries.iter().filter(|q| f(&q.outcome)).count()
    }

    /// The result for people.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        for p in &self.integrity {
            out.push_str(&format!("TAMPERED: {}\n", p));
        }
        for q in &self.queries {
            let obs = if q.obligations.is_empty() {
                String::new()
            } else {
                format!(" ({})", q.obligations.join(", "))
            };
            match &q.outcome {
                Outcome::Differs => out.push_str(&format!(
                    "DIFFERS: {}{}: bundle says {}, {} says {}\n",
                    q.file, obs, q.expected, self.solver, q.got
                )),
                Outcome::Unconfirmed(why) => out.push_str(&format!(
                    "unconfirmed: {}{}: bundle says {}, {}\n",
                    q.file, obs, q.expected, why
                )),
                _ => {}
            }
        }
        if let Some(v) = &self.verification {
            out.push_str(&format!(
                "verdict recorded at {} under the V3 rule `{}`{}\n",
                v["level"].as_str().unwrap_or("?"),
                v["v3_rule"].as_str().unwrap_or("?"),
                if v["allow_unknown"].as_bool() == Some(true) {
                    ", allow_unknown"
                } else {
                    ""
                }
            ));
        }
        for n in &self.notes {
            out.push_str(&format!("note: {}\n", n));
        }
        out.push_str(&format!(
            "{} queries rechecked with {}{}: {} agree, {} differ, {} unconfirmed, {} skipped{}\n",
            self.queries.len(),
            self.solver,
            self.solver_version
                .as_deref()
                .map(|v| format!(" ({})", v))
                .unwrap_or_default(),
            self.count(|o| *o == Outcome::Agrees),
            self.count(|o| *o == Outcome::Differs),
            self.count(|o| matches!(o, Outcome::Unconfirmed(_))),
            self.count(|o| matches!(o, Outcome::Skipped(_))),
            if self.integrity.is_empty() {
                String::new()
            } else {
                format!("; {} integrity problem(s)", self.integrity.len())
            }
        ));
        out.push_str(if self.passed() {
            "Recheck passed.\n"
        } else {
            "Recheck FAILED.\n"
        });
        out
    }

    /// The result as JSON (`fastc.recheck.v1`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "schema": "fastc.recheck.v1",
            "passed": self.passed(),
            "solver": self.solver,
            "solver_version": self.solver_version,
            "bundle_solver": self.bundle_solver,
            "verification": self.verification,
            "integrity": self.integrity,
            "notes": self.notes,
            "queries": self.queries.iter().map(|q| {
                let (outcome, why) = match &q.outcome {
                    Outcome::Agrees => ("agrees", None),
                    Outcome::Differs => ("differs", None),
                    Outcome::Unconfirmed(w) => ("unconfirmed", Some(w.clone())),
                    Outcome::Skipped(w) => ("skipped", Some(w.clone())),
                };
                let mut v = serde_json::json!({
                    "file": q.file,
                    "expected": q.expected,
                    "got": q.got,
                    "obligations": q.obligations,
                    "outcome": outcome,
                });
                if let Some(w) = why {
                    v["reason"] = w.into();
                }
                v
            }).collect::<Vec<_>>(),
        })
    }
}

/// The solver binary for `which`: `FASTC_Z3` or `z3` on PATH for Z3,
/// [`CVC5_ENV`] or `cvc5` on PATH for cvc5, found as the solver portfolio
/// finds them (#90).
pub fn solver_path(which: RecheckSolver) -> Result<PathBuf, String> {
    match which {
        RecheckSolver::Z3 => {
            let z3 = crate::discharge::SmtBackend::detect();
            if let Some(e) = z3.config_error() {
                return Err(e.to_string());
            }
            z3.path().map(Path::to_path_buf).ok_or_else(|| {
                "z3 not found: put it on PATH or set FASTC_Z3 to its path".to_string()
            })
        }
        RecheckSolver::Cvc5 => {
            let b = crate::discharge::SmtBackend::detect_for(crate::discharge::Solver::Cvc5);
            if let Some(e) = b.config_error() {
                return Err(e.to_string());
            }
            b.cvc5_path().map(Path::to_path_buf).ok_or_else(|| {
                format!(
                    "cvc5 not found: put it on PATH or set {} to its path",
                    CVC5_ENV
                )
            })
        }
    }
}

/// A Z3 script as cvc5 takes it ([`crate::discharge::cvc5::script`],
/// #90): Z3's `:rlimit` becomes cvc5's deterministic `:rlimit-per` (the
/// script's own limit, else the default), with model generation on.
/// `None` for a script that uses Z3's optimisation extension
/// (`minimize`).
pub fn for_cvc5(script: &str) -> Option<String> {
    let rlimit = script
        .lines()
        .find_map(|l| l.trim().strip_prefix("(set-option :rlimit "))
        .and_then(|r| r.trim_end_matches(')').trim().parse().ok())
        .unwrap_or(crate::discharge::DEFAULT_SMT_RLIMIT);
    crate::discharge::cvc5::script(script, rlimit)
}

fn first_line_version(solver: &Path) -> Option<String> {
    let out = std::process::Command::new(solver)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// Check the bundle in `dir`: its hashes, then every query with
/// `solver` (at `solver_bin`), with no cache. `timeout_ms` bounds each
/// query's wall-clock time.
pub fn recheck(
    dir: &Path,
    which: RecheckSolver,
    solver_bin: &Path,
    timeout_ms: u64,
) -> Result<Recheck, String> {
    let mut r = Recheck {
        solver: which.as_str().to_string(),
        solver_version: first_line_version(solver_bin),
        ..Default::default()
    };
    let manifest_bytes = std::fs::read(dir.join(MANIFEST)).map_err(|e| {
        format!(
            "{}: {} (is this a proof bundle?)",
            dir.join(MANIFEST).display(),
            e
        )
    })?;
    match std::fs::read_to_string(dir.join(MANIFEST_DIGEST)) {
        Ok(d) => {
            let want = d.split_whitespace().next().unwrap_or("");
            if want != sha256_hex(&manifest_bytes) {
                r.integrity.push(format!(
                    "{} does not match {}: the manifest was edited",
                    MANIFEST, MANIFEST_DIGEST
                ));
            }
        }
        Err(_) => r.integrity.push(format!("{} is missing", MANIFEST_DIGEST)),
    }
    let m: serde_json::Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("{}: not JSON: {}", MANIFEST, e))?;
    if m["schema"].as_str() != Some(SCHEMA) {
        return Err(format!(
            "{}: not a proof bundle manifest (expected \"schema\": \"{}\")",
            MANIFEST, SCHEMA
        ));
    }
    r.bundle_solver = m["solver"]["version"].as_str().map(str::to_string);
    // Under `portfolio` or `cvc5` (#90), an answer may be cvc5's: Z3
    // giving none there is not a contradiction.
    let cvc5_may_have_answered = matches!(
        m["solver"]["name"].as_str(),
        Some("portfolio") | Some("cvc5")
    );
    r.verification = m.get("verification").cloned();
    match r.verification.as_ref().and_then(|v| v["v3_rule"].as_str()) {
        Some("runtime_checks_allowed") => r.notes.push(
            "the verdict was reached with `allow_runtime_checks = true`: at V3 it accepted \
             safety checks left at runtime (the 1.5 rule), listed in assumptions.json"
                .to_string(),
        ),
        Some(_) => {}
        None => r.notes.push(
            "the manifest does not record the V3 rule its verdict was reached under (a \
             bundle from before RFC 0014)"
                .to_string(),
        ),
    }
    let mut listed: BTreeMap<String, String> = BTreeMap::new();
    for f in m["files"].as_array().into_iter().flatten() {
        let path = f["path"].as_str().unwrap_or("").to_string();
        let want = f["sha256"].as_str().unwrap_or("").to_string();
        // Only plain relative paths inside the bundle.
        if path.is_empty()
            || path.starts_with('/')
            || path.contains('\\')
            || path.split('/').any(|c| c == ".." || c.is_empty())
        {
            r.integrity
                .push(format!("unsafe path in the manifest: `{}`", path));
            continue;
        }
        match std::fs::read(dir.join(&path)) {
            Ok(bytes) if sha256_hex(&bytes) == want => {}
            Ok(_) => r
                .integrity
                .push(format!("{}: hash does not match the manifest", path)),
            Err(_) => r.integrity.push(format!("{}: missing", path)),
        }
        listed.insert(path, want);
    }
    if let Ok(rd) = std::fs::read_dir(dir.join("queries")) {
        let mut extra: Vec<String> = rd
            .flatten()
            .map(|e| format!("queries/{}", e.file_name().to_string_lossy()))
            .filter(|p| !listed.contains_key(p))
            .collect();
        extra.sort();
        for p in extra {
            r.integrity
                .push(format!("{}: not listed in the manifest", p));
        }
    }
    if which == RecheckSolver::Z3
        && let (Some(b), Some(v)) = (&r.bundle_solver, &r.solver_version)
        && b != v
    {
        r.notes.push(format!(
            "the bundle was made with {}, this is {}: Z3's resource-limit counts can change \
             between releases, so an `unknown` may differ without a soundness problem",
            b, v
        ));
    }
    for q in m["queries"].as_array().into_iter().flatten() {
        let file = q["file"].as_str().unwrap_or("").to_string();
        let expected = q["answer"].as_str().unwrap_or("").to_string();
        let obligations: Vec<String> = q["obligations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| o.as_str().map(str::to_string))
            .collect();
        let mut check = QueryCheck {
            file: file.clone(),
            expected: expected.clone(),
            got: String::new(),
            obligations,
            outcome: Outcome::Skipped(String::new()),
        };
        if !listed.contains_key(&file) {
            r.integrity
                .push(format!("query {} is not among the manifest's files", file));
            continue;
        }
        let Ok(script) = std::fs::read_to_string(dir.join(&file)) else {
            continue;
        };
        if expected == "timed_out" {
            check.outcome =
                Outcome::Skipped("recorded as a wall-clock timeout: no verdict".to_string());
            r.queries.push(check);
            continue;
        }
        let (args, script): (&[&str], String) = match which {
            RecheckSolver::Z3 => (&["-smt2", "-in"], script),
            RecheckSolver::Cvc5 => match for_cvc5(&script) {
                Some(s) => (&["--lang=smt2"], s),
                None => {
                    check.outcome = Outcome::Skipped(
                        "uses Z3's `minimize`, which cvc5 does not support".to_string(),
                    );
                    r.queries.push(check);
                    continue;
                }
            },
        };
        let got = crate::discharge::first_answer(solver_bin, args, &script, timeout_ms)?;
        check.got = got.clone();
        check.outcome = match which {
            RecheckSolver::Z3 if got == expected => Outcome::Agrees,
            RecheckSolver::Z3 if got == "timed_out" => {
                Outcome::Unconfirmed("the wall-clock limit fired (machine load?)".to_string())
            }
            RecheckSolver::Z3 if cvc5_may_have_answered && got == "unknown" => {
                Outcome::Unconfirmed(format!(
                    "Z3 gives no verdict; under `{}` this `{}` came from cvc5: recheck with \
                     --solver cvc5",
                    m["solver"]["name"].as_str().unwrap_or(""),
                    expected
                ))
            }
            RecheckSolver::Z3 => Outcome::Differs,
            RecheckSolver::Cvc5 => match (expected.as_str(), got.as_str()) {
                (e, g) if e == g => Outcome::Agrees,
                ("unsat", "sat") | ("sat", "unsat") => Outcome::Differs,
                ("unknown", _) => {
                    Outcome::Skipped(format!("Z3 spent its resource limit; cvc5 says {}", got))
                }
                (_, g) => Outcome::Unconfirmed(format!("cvc5 says `{}`", g)),
            },
        };
        r.queries.push(check);
    }
    Ok(r)
}

/// The bundle of one verdict: `report` of a compile of `entry` at
/// `policy` (whose level came from `level_source`), with the queries
/// recorded while it ran ([`crate::discharge::start_recording`]) and the
/// assumptions document `assumptions`.
pub fn assemble(
    entry: &Path,
    report: &crate::discharge::DischargeReport,
    policy: &crate::verify::VerifyPolicy,
    level_source: &str,
    budget: crate::verify::ProveBudget,
    assumptions: &crate::assumptions::Document,
    queries: Vec<RecordedQuery>,
) -> Bundle {
    let (root, inputs) = inputs_of(entry);
    let abs = std::path::absolute(entry).unwrap_or_else(|_| entry.to_path_buf());
    Bundle {
        entry: rel(&root, &abs),
        level: policy.level,
        allow_unknown: policy.allow_unknown,
        allow_runtime_checks: policy.allow_runtime_checks,
        solver: SolverInfo::detect(budget.rlimit(), budget.solver()),
        inputs,
        report: crate::prove::report_json_at(report, policy, level_source),
        assumptions: assumptions.to_json(),
        queries,
    }
}

/// Stops a recording ([`crate::discharge::start_recording`]) when
/// dropped, so an error path never leaves one running.
pub struct Recording(());

impl Recording {
    /// Start recording SMT queries on this thread.
    pub fn start() -> Self {
        crate::discharge::start_recording();
        Recording(())
    }

    /// Stop, and return what was recorded.
    pub fn finish(self) -> Vec<RecordedQuery> {
        crate::discharge::stop_recording()
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if crate::discharge::recording() {
            crate::discharge::stop_recording();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(script: &str, answer: &'static str, ob: &str) -> RecordedQuery {
        RecordedQuery {
            sha256: sha256_hex(script.as_bytes()),
            script: script.to_string(),
            answer,
            obligations: [ob.to_string()].into_iter().collect(),
        }
    }

    fn bundle() -> Bundle {
        Bundle {
            entry: "main.fc".to_string(),
            level: crate::verify::VerifyLevel::V3,
            allow_unknown: false,
            allow_runtime_checks: false,
            solver: SolverInfo {
                name: "z3".to_string(),
                version: Some("Z3 version 4.13.0 - 64 bit".to_string()),
                cvc5_version: None,
                sha256: None,
                rlimit: 10,
            },
            inputs: vec![("main.fc".to_string(), sha256_hex(b"fn main() {}"))],
            report: "{}\n".to_string(),
            assumptions: "{}\n".to_string(),
            queries: vec![
                query(
                    "(set-option :rlimit 10)\n(set-logic QF_BV)\n(assert false)\n(check-sat)\n",
                    "unsat",
                    "PO-0000000001",
                ),
                query(
                    "(set-option :rlimit 10)\n(set-logic QF_BV)\n(assert true)\n(check-sat)\n",
                    "sat",
                    "PO-0000000002",
                ),
            ],
        }
    }

    /// RFC 0014: the manifest records the V3 rule, and recheck reports it.
    #[cfg(unix)]
    #[test]
    fn the_v3_rule_is_recorded_and_reported() {
        let d = tempfile::tempdir().unwrap();
        let unsat = fake_solver(d.path(), "unsat");
        let strict = d.path().join("strict");
        bundle().write(&strict).unwrap();
        let m: serde_json::Value =
            serde_json::from_slice(&std::fs::read(strict.join(MANIFEST)).unwrap()).unwrap();
        assert_eq!(m["verification"]["v3_rule"], "no_runtime_traps");
        let r = recheck(&strict, RecheckSolver::Z3, &unsat, 10_000).unwrap();
        assert_eq!(r.to_json()["verification"]["v3_rule"], "no_runtime_traps");
        assert!(r.render_text().contains("V3 rule `no_runtime_traps`"));

        let lenient = d.path().join("lenient");
        Bundle {
            allow_runtime_checks: true,
            ..bundle()
        }
        .write(&lenient)
        .unwrap();
        let r = recheck(&lenient, RecheckSolver::Z3, &unsat, 10_000).unwrap();
        assert_eq!(r.to_json()["verification"]["allow_runtime_checks"], true);
        assert!(r.notes.iter().any(|n| n.contains("allow_runtime_checks")));
    }

    #[test]
    fn cvc5_scripts_get_cvc5s_budget_and_minimize_is_skipped() {
        let s = for_cvc5("(set-option :rlimit 5)\n(check-sat)\n").unwrap();
        assert_eq!(
            s,
            "(set-option :produce-models true)\n(set-option :rlimit-per 5)\n(check-sat)\n"
        );
        assert!(for_cvc5("(minimize x)\n(check-sat)\n").is_none());
    }

    #[test]
    fn writing_is_deterministic_and_refuses_foreign_directories() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        bundle().write(&a).unwrap();
        bundle().write(&b).unwrap();
        // Writing over a bundle replaces it.
        bundle().write(&a).unwrap();
        for f in [MANIFEST, MANIFEST_DIGEST, "report.json"] {
            assert_eq!(
                std::fs::read(a.join(f)).unwrap(),
                std::fs::read(b.join(f)).unwrap(),
                "{}",
                f
            );
        }
        std::fs::write(d.path().join("junk.txt"), "x").unwrap();
        assert!(bundle().write(d.path()).is_err());
    }

    #[cfg(unix)]
    fn fake_solver(dir: &Path, answer: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(format!("fake-{}", answer));
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo fake 1.0; exit 0; fi\ncat >/dev/null\necho {}\n",
                answer
            ),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    #[test]
    fn a_solver_that_disagrees_is_reported_with_the_obligation() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("b");
        bundle().write(&b).unwrap();
        // Says `sat` to everything: the `unsat` query differs.
        let sat = fake_solver(d.path(), "sat");
        let r = recheck(&b, RecheckSolver::Z3, &sat, 10_000).unwrap();
        assert!(!r.passed());
        let diff = r.differing();
        assert_eq!(diff.len(), 1);
        assert_eq!(diff[0].obligations, ["PO-0000000001"]);
        assert!(r.render_text().contains("DIFFERS"));
        // cvc5 saying `unknown` confirms nothing and refutes nothing.
        let unknown = fake_solver(d.path(), "unknown");
        let r = recheck(&b, RecheckSolver::Cvc5, &unknown, 10_000).unwrap();
        assert!(r.passed(), "{}", r.render_text());
        assert_eq!(r.count(|o| matches!(o, Outcome::Unconfirmed(_))), 2);
        // cvc5 saying `sat` to an `unsat` query is a disagreement.
        let r = recheck(&b, RecheckSolver::Cvc5, &sat, 10_000).unwrap();
        assert_eq!(r.differing().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn tampering_is_detected() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("b");
        bundle().write(&b).unwrap();
        let unsat = fake_solver(d.path(), "unsat");
        // An edited query script.
        let q = std::fs::read_dir(b.join("queries"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        std::fs::write(&q, "(check-sat)\n").unwrap();
        let r = recheck(&b, RecheckSolver::Z3, &unsat, 10_000).unwrap();
        assert!(!r.passed());
        assert!(
            r.integrity
                .iter()
                .any(|p| p.contains("hash does not match"))
        );
        // An edited manifest.
        bundle().write(&b).unwrap();
        let m = std::fs::read_to_string(b.join(MANIFEST)).unwrap();
        std::fs::write(b.join(MANIFEST), m.replace("\"sat\"", "\"unsat\"")).unwrap();
        let r = recheck(&b, RecheckSolver::Z3, &unsat, 10_000).unwrap();
        assert!(
            r.integrity
                .iter()
                .any(|p| p.contains("manifest was edited"))
        );
        // An extra query nobody listed.
        bundle().write(&b).unwrap();
        std::fs::write(b.join("queries/extra.smt2"), "(check-sat)\n").unwrap();
        let r = recheck(&b, RecheckSolver::Z3, &unsat, 10_000).unwrap();
        assert!(r.integrity.iter().any(|p| p.contains("not listed")));
    }
}
