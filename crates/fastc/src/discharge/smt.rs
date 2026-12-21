//! Tier-2 SMT backend.
//!
//! Shells out to `z3 -smt2 -in` with generated SMT-LIB. Each query gets
//! two bounds (#141):
//!
//! - **A resource limit** (`(set-option :rlimit N)`), the budget that
//!   decides the verdict. Z3 counts deterministic units of work against
//!   it, so the same query gives the same answer (`unsat`, `sat` or
//!   `unknown`) on every run with the same Z3 binary, whatever the
//!   machine's load. The limit is part of the script, and so of every
//!   cache key.
//! - **A wall-clock timeout**, enforced by killing the process. It is a
//!   safety net against a wedged or starved solver, set far above what
//!   the resource limit takes on an idle machine. When it fires, the
//!   result is [`SmtResult::TimedOut`], reported apart from a spent
//!   resource limit, never cached, and at V3 an error that names machine
//!   load as the likely cause.
//!
//! The encoding is built from VIR (`crate::vir::vc`): every modelled
//! parameter (and `result`) is a bitvector or Bool constant, and the
//! script asserts the negation of the verification condition. `unsat`
//! means no counterexample exists, so the obligation holds; `sat` comes
//! with a model, mapped back to source names.
//!
//! ## Why shell out instead of using the `z3` crate
//!
//! - Z3 stays optional. Users without Z3 installed still get the
//!   tier-1 discharger and the runtime fallback — the workflow
//!   degrades cleanly instead of "you can't build fastC code".
//! - No build-time linking against libz3. fastC's release binary
//!   stays small (53 KB hello stays 53 KB).
//! - We can cache by SMT-LIB text, which is exactly what the user
//!   would see if they ran z3 manually for debugging.

use std::io::Write;
use std::process::{Command, Stdio};

use super::ContractObligation;
use super::bv;
use crate::vir::vc::Query;
use std::path::Path;

/// Environment variable naming the Z3 binary to use (#92). When set (and
/// not empty) it is used instead of searching `PATH`, on every platform;
/// a value that is not a file is an error, never a silent fallback to
/// the runtime tier.
pub const Z3_ENV: &str = "FASTC_Z3";

/// Z3 backend, lazily detected at discharge-pass startup.
#[derive(Debug, Clone)]
pub struct SmtBackend {
    /// Absolute path to the `z3` binary. `None` means Z3 isn't on
    /// PATH; the SMT tier skips every obligation in that case.
    z3_path: Option<std::path::PathBuf>,
    /// Why `FASTC_Z3` could not be used, when it is set but wrong.
    config_error: Option<String>,
    /// Z3 resource limit per query (`(set-option :rlimit N)`): the
    /// deterministic budget. See the module docs.
    rlimit: u64,
}

impl SmtBackend {
    /// Find Z3 once ([`locate_z3`]: `FASTC_Z3`, else `z3` on PATH, as
    /// `z3.exe` and the other `PATHEXT` names on Windows). Cached for the
    /// lifetime of the discharge pass. Queries get
    /// [`super::DEFAULT_SMT_RLIMIT`] unless [`SmtBackend::with_rlimit`]
    /// says otherwise.
    pub fn detect() -> Self {
        let (z3_path, config_error) = match locate_z3(
            std::env::var_os(Z3_ENV),
            std::env::var_os("PATH"),
            cfg!(windows).then(|| std::env::var_os("PATHEXT")),
        ) {
            Ok(p) => (p, None),
            Err(e) => (None, Some(e)),
        };
        Self {
            z3_path,
            config_error,
            rlimit: super::DEFAULT_SMT_RLIMIT,
        }
    }

    /// The same backend with a different per-query resource limit. `0`
    /// is treated as `1`: Z3 reads `rlimit 0` as "no limit", which would
    /// leave only the wall clock to bound a query.
    pub fn with_rlimit(mut self, rlimit: u64) -> Self {
        self.rlimit = rlimit.max(1);
        self
    }

    /// The per-query resource limit.
    pub fn rlimit(&self) -> u64 {
        self.rlimit
    }

    pub fn is_available(&self) -> bool {
        self.z3_path.is_some()
    }

    /// The Z3 binary in use, if any.
    pub fn path(&self) -> Option<&Path> {
        self.z3_path.as_deref()
    }

    /// Set when `FASTC_Z3` names something that isn't a file: the message
    /// to report. The CLI refuses to run rather than silently skipping
    /// the SMT tier.
    pub fn config_error(&self) -> Option<&str> {
        self.config_error.as_deref()
    }

    /// The first line of `z3 --version` (`Z3 version 4.13.0 - 64 bit`),
    /// or `None` without Z3 or when it can't be run.
    pub fn version(&self) -> Option<String> {
        let out = Command::new(self.z3_path.as_ref()?)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().next()?.trim();
        (out.status.success() && !line.is_empty()).then(|| line.to_string())
    }

    /// The solver in use, for cache keys (#226): `none` without Z3, else
    /// the first line of `z3 --version` and the binary's size. It does not
    /// depend on where Z3 is installed, so the same solver reached through
    /// `PATH` or `FASTC_Z3`, or a project checked out elsewhere, shares
    /// cache entries, while a different (or upgraded) solver, or none at
    /// all, never reuses another's verdicts. Computed once per binary and
    /// recomputed when the binary's size or mtime changes (a long-running
    /// language server outlives a Z3 upgrade).
    pub fn identity(&self) -> String {
        let Some(z3) = &self.z3_path else {
            return "none".to_string();
        };
        type Memo = std::collections::HashMap<std::path::PathBuf, ((u64, u128), String)>;
        static MEMO: std::sync::OnceLock<std::sync::Mutex<Memo>> = std::sync::OnceLock::new();
        let meta = std::fs::metadata(z3).ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let memo = MEMO.get_or_init(Default::default);
        if let Some((stamp, id)) = memo.lock().ok().and_then(|m| m.get(z3).cloned())
            && stamp == (len, mtime)
        {
            return id;
        }
        let id = format!(
            "{} size={}",
            self.version()
                .unwrap_or_else(|| "z3 (version unknown)".to_string()),
            len
        );
        if let Ok(mut m) = memo.lock() {
            m.insert(z3.clone(), ((len, mtime), id.clone()));
        }
        id
    }

    /// Try to discharge one obligation. Returns `Proven` on `unsat`,
    /// `Failed` on `sat` (Z3 found a counterexample), `Timeout` when Z3
    /// answers `unknown` (the resource limit was spent), `TimedOut` when
    /// the wall-clock safety net (`timeout_ms`) fires first, and
    /// `Unsupported` when the obligation uses constructs the encoder
    /// doesn't support yet.
    ///
    /// H2: when `cache_root` is set, the SMT-LIB text we'd hand z3
    /// is hashed and a previous result reused if present. Cache
    /// hits skip the z3 spawn entirely.
    pub fn try_discharge(
        &self,
        ob: &ContractObligation,
        timeout_ms: u64,
        cache_root: Option<&Path>,
    ) -> SmtResult {
        // A `@requires` that is not valid is normal, and its model is
        // never shown, so only the other obligations get a minimised one.
        let minimise = ob.kind != super::ObligationKind::Requires;
        match &ob.vc {
            Ok(q) => {
                // A proof bundle (#184) names the obligation each query
                // was sent for.
                let _label = Label::set(&ob.id);
                self.run_query(q, timeout_ms, cache_root, minimise)
            }
            Err(why) => SmtResult::Unsupported(format!("not encodable: {}", why)),
        }
    }

    /// Run one query. See [`SmtBackend::try_discharge`]. The verdict
    /// depends only on the script, which carries the resource limit;
    /// `timeout_ms` only bounds how long we wait for it.
    pub fn try_query(&self, q: &Query, timeout_ms: u64, cache_root: Option<&Path>) -> SmtResult {
        self.run_query(q, timeout_ms, cache_root, false)
    }

    /// Run one query; with `minimise`, a counterexample is replaced by
    /// one whose inputs are as small as Z3 finds ([`minimise_script`]).
    /// The minimising script is the query's own plus objectives, so it
    /// carries the same resource limit: if that runs out (or the safety
    /// net fires), the first counterexample is kept, so the reported
    /// model is deterministic too.
    fn run_query(
        &self,
        q: &Query,
        timeout_ms: u64,
        cache_root: Option<&Path>,
        minimise: bool,
    ) -> SmtResult {
        // One exit at a time (RFC 0012): proven when every part is, else
        // the first part's failure, or its unknown.
        if !q.split.is_empty() {
            let mut verdict = SmtResult::Proven;
            for part in &q.split {
                match self.run_query(part, timeout_ms, cache_root, minimise) {
                    SmtResult::Proven => {}
                    failed @ SmtResult::Failed { .. } => return failed,
                    other => {
                        if matches!(verdict, SmtResult::Proven) {
                            verdict = other;
                        }
                    }
                }
            }
            return verdict;
        }
        let first = self.run_one(q, timeout_ms, cache_root, minimise);
        // The query instantiated a quantifier (RFC 0012), which only asks
        // more: unless that proved it, the verdict is the exact query's.
        match (&q.exact, &first) {
            (
                Some(exact),
                SmtResult::Failed { .. } | SmtResult::Timeout | SmtResult::Inconclusive(_),
            ) if !crate::fault::active("smt-instantiated-sat-is-final") => {
                self.run_one(exact, timeout_ms, cache_root, minimise)
            }
            _ => first,
        }
    }

    /// [`SmtBackend::run_query`] for one script.
    fn run_one(
        &self,
        q: &Query,
        timeout_ms: u64,
        cache_root: Option<&Path>,
        minimise: bool,
    ) -> SmtResult {
        let Some(z3) = &self.z3_path else {
            return SmtResult::Unsupported("z3 not on PATH (tier-2 disabled)".to_string());
        };
        let smt_lib = q.script(self.rlimit);
        let result_free = q.result_free.as_deref();

        // Sanitized SMT names back to source names, for the model, and
        // the probed elements of slices (RFC 0012).
        let mut names: SourceNames = q
            .decls
            .iter()
            .filter_map(|d| Some((d.symbol.clone(), (d.source.clone()?, d.ty))))
            .collect();
        for (symbol, source, d) in q.probes() {
            if let crate::vir::Ty::Elems(t) = d.ty {
                names.insert(symbol, (source, crate::vir::Ty::Int(t)));
            }
        }
        let result = self.solve(z3, &smt_lib, &names, timeout_ms, cache_root);

        // Only a counterexample that is reported is worth minimising.
        if minimise
            && result_free.is_none()
            && matches!(result, SmtResult::Failed { .. })
            && let Some(script) = minimise_script(q, &smt_lib)
            && let small @ SmtResult::Failed { .. } =
                self.solve(z3, &script, &names, timeout_ms, cache_root)
        {
            return elements(qualify(small, result_free), q);
        }
        elements(qualify(result, result_free), q)
    }

    /// Run `smt_lib`, through the H2 cache when `cache_root` is set.
    fn solve(
        &self,
        z3: &Path,
        smt_lib: &str,
        names: &SourceNames,
        timeout_ms: u64,
        cache_root: Option<&Path>,
    ) -> SmtResult {
        // H2 cache lookup — exit immediately on hit. A proof bundle
        // (#184) records the answer used, cached or not, so `fastc
        // recheck` can catch a cached verdict the solver would not give.
        if let Some(root) = cache_root
            && let Some(cached) = super::cache::lookup(root, &self.identity(), smt_lib)
        {
            record(smt_lib, &cached);
            return cached;
        }
        let result = run_z3(z3, smt_lib, names, timeout_ms);
        record(smt_lib, &result);
        // H2: persist the raw solver result; `qualify` is applied on
        // every read, so cached and fresh answers are interpreted alike.
        // A failure to run z3 at all is not a verdict and is not stored,
        // and neither is a wall-clock timeout: it says how busy the
        // machine was, not anything about the query.
        if let Some(root) = cache_root
            && !matches!(result, SmtResult::Unsupported(_) | SmtResult::TimedOut)
        {
            super::cache::store(root, &self.identity(), smt_lib, &result);
        }
        result
    }
}

/// Where Z3 is, given the values of `FASTC_Z3`, `PATH` and (on Windows
/// only, else `None`) `PATHEXT`.
///
/// - `FASTC_Z3`, when set and not empty, wins: `Ok(Some(path))` if it is
///   a file, an `Err` naming the variable otherwise.
/// - Otherwise each `PATH` directory is searched for `z3`. On Windows
///   (`pathext` is `Some`) the names tried are `z3` plus each `PATHEXT`
///   extension (`.COM;.EXE;.BAT;.CMD` when unset), so `z3.exe` is found;
///   an extensionless `z3` is not, as Windows can't run it.
/// - `Ok(None)` when there is no Z3.
pub fn locate_z3(
    fastc_z3: Option<std::ffi::OsString>,
    path: Option<std::ffi::OsString>,
    pathext: Option<Option<std::ffi::OsString>>,
) -> Result<Option<std::path::PathBuf>, String> {
    if let Some(v) = fastc_z3.filter(|v| !v.is_empty()) {
        let p = std::path::PathBuf::from(v);
        return if p.is_file() {
            Ok(Some(p))
        } else {
            Err(format!(
                "{Z3_ENV} is set to `{}`, which is not a file. Point it at the z3 \
                 executable, or unset it to search PATH.",
                p.display()
            ))
        };
    }
    let names: Vec<String> = match pathext {
        None => vec!["z3".to_string()],
        Some(exts) => {
            let exts = exts
                .and_then(|e| e.into_string().ok())
                .filter(|e| !e.trim().is_empty())
                .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
            exts.split(';')
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(|e| format!("z3{}", e.to_ascii_lowercase()))
                .collect()
        }
    };
    let Some(path) = path else {
        return Ok(None);
    };
    Ok(std::env::split_paths(&path)
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file()))
}

/// The script of `q` (`smt_lib`) asking Z3, after `sat`, for a
/// counterexample whose inputs are as close to zero as it can find
/// (#44): `(minimize |x|)` for each named integer input, in declaration
/// order. Z3's first model often has values like
/// `5764607523034234881`, where `amount = 1, balance = 0` shows the same
/// bug. The objectives only choose among models of the same query, so
/// any model is still a counterexample. `None` when there is nothing to
/// minimise.
fn minimise_script(q: &Query, smt_lib: &str) -> Option<String> {
    let objectives: String = q
        .decls
        .iter()
        .filter(|d| d.source.as_deref().is_some_and(|n| n != "result"))
        .filter_map(|d| match d.ty {
            crate::vir::Ty::Int(t) if t.signed => {
                let zero = bv::bv_literal(0, t).ok()?;
                Some(format!(
                    "(minimize (ite (bvslt {s} {zero}) (bvneg {s}) {s}))\n",
                    s = d.symbol
                ))
            }
            crate::vir::Ty::Int(_) => Some(format!("(minimize {})\n", d.symbol)),
            crate::vir::Ty::Bool | crate::vir::Ty::Elems(_) => None,
        })
        .collect();
    if objectives.is_empty() {
        return None;
    }
    let at = smt_lib.find("(check-sat)")?;
    Some(format!(
        "{}{}{}",
        &smt_lib[..at],
        objectives,
        &smt_lib[at..]
    ))
}

/// One SMT query of a proof bundle (#184): the script exactly as sent
/// to Z3 (or looked up in the cache), the answer the verdict used, and
/// the obligations it was sent for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedQuery {
    /// SHA-256 of `script`, lowercase hex.
    pub sha256: String,
    pub script: String,
    /// `unsat`, `sat`, `unknown` (the resource limit was spent) or
    /// `timed_out` (the wall-clock safety net fired; no verdict).
    pub answer: &'static str,
    /// Obligation IDs (`PO-...`) the query decided; empty for the
    /// auxiliary queries (lints, suggestions, spec checks).
    pub obligations: std::collections::BTreeSet<String>,
}

thread_local! {
    /// The queries recorded on this thread since [`start_recording`], by
    /// hash. Discharge runs on one thread, so a recording sees exactly
    /// the queries of the compilation it wraps.
    static RECORDER: std::cell::RefCell<
        Option<std::collections::BTreeMap<String, RecordedQuery>>,
    > = const { std::cell::RefCell::new(None) };
    /// The obligation the current query is for.
    static LABEL: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Start recording every SMT query this thread sends (#184). While
/// recording, the function-level proof cache is bypassed, so every
/// obligation's query is really issued; the per-query cache still
/// answers, and its answer is what is recorded.
pub fn start_recording() {
    RECORDER.with(|r| *r.borrow_mut() = Some(Default::default()));
}

/// Stop recording and return the queries, sorted by hash.
pub fn stop_recording() -> Vec<RecordedQuery> {
    RECORDER
        .with(|r| r.borrow_mut().take())
        .map(|m| m.into_values().collect())
        .unwrap_or_default()
}

/// Is this thread recording queries?
pub fn recording() -> bool {
    RECORDER.with(|r| r.borrow().is_some())
}

/// Sets [`LABEL`] for the lifetime of the guard.
struct Label(Option<String>);

impl Label {
    fn set(id: &str) -> Self {
        Label(LABEL.with(|l| l.borrow_mut().replace(id.to_string())))
    }
}

impl Drop for Label {
    fn drop(&mut self) {
        let prev = self.0.take();
        LABEL.with(|l| *l.borrow_mut() = prev);
    }
}

/// The answer word of a raw solver result, `None` when it is no answer
/// at all (Z3 could not be run).
pub fn answer_word(result: &SmtResult) -> Option<&'static str> {
    match result {
        SmtResult::Proven => Some("unsat"),
        SmtResult::Failed { .. } => Some("sat"),
        SmtResult::Timeout => Some("unknown"),
        SmtResult::TimedOut => Some("timed_out"),
        SmtResult::Unsupported(_) | SmtResult::Inconclusive(_) => None,
    }
}

fn record(smt_lib: &str, result: &SmtResult) {
    if !recording() {
        return;
    }
    let Some(answer) = answer_word(result) else {
        return;
    };
    let sha = crate::db::sha256(smt_lib.as_bytes())
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();
    let label = LABEL.with(|l| l.borrow().clone());
    RECORDER.with(|r| {
        if let Some(m) = r.borrow_mut().as_mut() {
            let q = m.entry(sha.clone()).or_insert_with(|| RecordedQuery {
                sha256: sha,
                script: smt_lib.to_string(),
                answer,
                obligations: Default::default(),
            });
            // The first answer stands: the script is the same, and a
            // later cache hit replays it.
            q.obligations.extend(label);
        }
    });
}

/// Run `solver` with `args` on `script` (on stdin) and return the first
/// line of its output, trimmed: `unsat`, `sat`, `unknown`, or whatever
/// else it printed. `Err` when it could not be run, and `Ok("timed_out")`
/// when the wall-clock limit fired. For `fastc recheck` (#184), which
/// reads no cache and decodes no model.
pub fn first_answer(
    solver: &Path,
    args: &[&str],
    script: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    let mut child = Command::new(solver)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run {}: {}", solver.display(), e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes());
    }
    let start = std::time::Instant::now();
    let limit = std::time::Duration::from_millis(timeout_ms.max(1));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok("timed_out".to_string());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
            Err(e) => return Err(format!("waiting for {}: {}", solver.display(), e)),
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("reading {}: {}", solver.display(), e))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().next().unwrap_or("").trim().to_string())
}

thread_local! {
    /// Z3 processes spawned on this thread. Read by tests (and the cache
    /// tests in particular) to check that a cache hit really skipped the
    /// solver. Thread-local so parallel tests don't see each other's runs.
    static Z3_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Number of Z3 processes this thread has spawned so far.
pub fn z3_invocations() -> usize {
    Z3_RUNS.with(|c| c.get())
}

/// Add Z3 processes spawned by proof threads working for this one.
pub(super) fn add_z3_invocations(n: usize) {
    Z3_RUNS.with(|c| c.set(c.get() + n));
}

/// Hand `smt_lib` to Z3 and interpret the answer. `env` maps the
/// declared constants back to source names for the counterexample.
/// SMT symbol -> (source name, type), for decoding a `sat` model.
pub(super) type SourceNames = std::collections::BTreeMap<String, (String, crate::vir::Ty)>;

/// Run Z3 on one script and decode its answer. `names` maps the script's
/// symbols back to source names; symbols not in it are left out of a
/// counterexample. Every call counts as one Z3 process
/// ([`z3_invocations`]).
pub(super) fn run_z3(z3: &Path, smt_lib: &str, names: &SourceNames, timeout_ms: u64) -> SmtResult {
    Z3_RUNS.with(|c| c.set(c.get() + 1));
    if let Ok(d) = std::env::var("TMP_DEBUG_SMT_DIR") {
        let h = format!("{:016x}", {
            use std::hash::{Hash, Hasher};
            let mut x = std::collections::hash_map::DefaultHasher::new();
            smt_lib.hash(&mut x);
            x.finish()
        });
        let _ = std::fs::write(format!("{}/{}.smt2", d, h), smt_lib);
    }
    // The wall-clock safety net: the script's resource limit decides the
    // verdict, this only stops a wedged or starved solver from holding
    // up the build.
    let hard_timeout = std::time::Duration::from_millis(timeout_ms.max(1));
    let mut child = match Command::new(z3)
        .args(["-smt2", "-in"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return SmtResult::Unsupported(format!("failed to invoke z3: {}", e)),
    };

    // Write the SMT-LIB script and drop stdin so Z3 sees EOF and
    // actually runs `(check-sat)` rather than waiting indefinitely
    // for more input. The `take` here releases the borrow before
    // we later wait for the child.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(smt_lib.as_bytes());
        drop(stdin);
    }

    let start = std::time::Instant::now();
    let output = loop {
        match child.try_wait() {
            Ok(Some(_)) => break child.wait_with_output(),
            Ok(None) => {
                if start.elapsed() >= hard_timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return SmtResult::TimedOut;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return SmtResult::Unsupported(format!("z3 wait error: {}", e)),
        }
    };

    let output = match output {
        Ok(o) => o,
        Err(e) => return SmtResult::Unsupported(format!("z3 output error: {}", e)),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = stdout.lines().next().unwrap_or("").trim();
    match first {
        "unsat" => SmtResult::Proven,
        "unknown" if crate::fault::active("smt-unknown-is-unsat") => SmtResult::Proven,
        "sat" => {
            // `(get-model)` output follows the `sat` line. Map Z3's
            // sanitized names back to source names.
            let rest: String = stdout.lines().skip(1).collect::<Vec<_>>().join(" ");
            let pairs = parse_model(&rest);
            let mut model: std::collections::BTreeMap<String, String> = pairs
                .iter()
                .filter_map(|(k, raw)| {
                    let (name, ty) = names.get(k)?;
                    Some((name.clone(), bv::model_value(raw, *ty)?))
                })
                .collect();
            // A counterexample that needs a 32-bit `usize` (wasm32) says so.
            if pairs.iter().any(|(k, raw)| k == bv::W32 && raw == "true") {
                model.insert(USIZE_BITS.to_string(), "32".to_string());
            }
            SmtResult::Failed {
                reason: "Z3 found a counterexample — runtime check retained".to_string(),
                model,
            }
        }
        "unknown" => SmtResult::Timeout,
        other => SmtResult::Unsupported(format!("unexpected z3 output: {}", other)),
    }
}

/// The counterexample key that marks a model of the 32-bit `usize` world
/// (#94): it is an execution on a target where `usize` is 32 bits wide.
pub const USIZE_BITS: &str = "usize_bits";

#[derive(Debug)]
pub enum SmtResult {
    Proven,
    /// `sat`: `model` maps source names to the violating values, as
    /// JSON literals (`5`, `-3`, `true`).
    Failed {
        reason: String,
        model: std::collections::BTreeMap<String, String>,
    },
    /// Z3 answered `unknown`: the resource limit was spent (or the query
    /// is beyond its decision procedure). Deterministic for a given Z3
    /// binary and script.
    Timeout,
    /// The wall-clock safety net fired before Z3 answered. Depends on
    /// machine load, so it is never cached.
    TimedOut,
    Unsupported(String),
    /// `sat`, but only because something the goal depends on (`result`)
    /// was left unconstrained. Treated like `Unsupported` downstream.
    Inconclusive(String),
}

/// A counterexample shows the elements of each slice its query reads, up
/// to the slice's length (RFC 0012): the probes past it are dropped, and
/// one of a function's body with a slice longer than
/// [`crate::vir::vc::ELEMENT_PROBES`] is inconclusive, since its other
/// elements are not known.
fn elements(result: SmtResult, q: &Query) -> SmtResult {
    let SmtResult::Failed { reason, mut model } = result else {
        return result;
    };
    for d in &q.decls {
        let (crate::vir::Ty::Elems(_), Some(source)) = (d.ty, &d.source) else {
            continue;
        };
        let base = source.trim_end_matches("[]");
        let len = model
            .get(&format!("{}.len", base))
            .and_then(|v| v.parse::<u128>().ok());
        let read = q.vc.contains(&d.symbol);
        match len {
            // (A model of a query about contracts alone, not a run, can
            // just leave the other elements out.)
            Some(n) if n > crate::vir::vc::ELEMENT_PROBES as u128 && read && q.body_modelled => {
                return SmtResult::Inconclusive(format!(
                    "Z3's counterexample has a slice `{}` of {} elements, more than the {} \
                     a counterexample shows, so it is inconclusive, and the runtime check stays",
                    base,
                    n,
                    crate::vir::vc::ELEMENT_PROBES
                ));
            }
            _ => {}
        }
        let n = len.unwrap_or(0);
        model.retain(|k, _| {
            let Some(i) = k
                .strip_prefix(base)
                .and_then(|r| r.strip_prefix('['))
                .and_then(|r| r.strip_suffix(']'))
            else {
                return true;
            };
            read && i.parse::<u128>().is_ok_and(|i| i < n)
        });
    }
    SmtResult::Failed { reason, model }
}

/// When `result` was left unconstrained (the body isn't modelled yet), a
/// model only shows that *some* value breaks the clause, not that the
/// function can return it, so `sat` is inconclusive rather than a
/// counterexample. The same holds when the path conditions were weakened
/// (an abstracted guard, #127): the model may take a path the real guard
/// rules out.
fn qualify(result: SmtResult, result_free: Option<&str>) -> SmtResult {
    match (result, result_free) {
        (SmtResult::Failed { .. }, Some(why)) => SmtResult::Inconclusive(format!(
            "{}: Z3's model is inconclusive, and the runtime check stays",
            why
        )),
        (other, _) => other,
    }
}

/// Parse the `(get-model)` response into `name -> value` pairs. Only
/// nullary `define-fun`s with Int or Bool values are kept. Values come
/// back as JSON literals: `(- 5)` becomes `-5`.
pub(crate) fn parse_model(text: &str) -> std::collections::BTreeMap<String, String> {
    #[derive(Debug)]
    enum Sx {
        Atom(String),
        List(Vec<Sx>),
    }
    fn parse(tokens: &[String], pos: &mut usize) -> Option<Sx> {
        let t = tokens.get(*pos)?;
        *pos += 1;
        if t == "(" {
            let mut items = Vec::new();
            while tokens.get(*pos).map(|t| t != ")").unwrap_or(false) {
                items.push(parse(tokens, pos)?);
            }
            *pos += 1; // consume ')'
            Some(Sx::List(items))
        } else {
            Some(Sx::Atom(t.clone()))
        }
    }
    fn value(sx: &Sx) -> Option<String> {
        match sx {
            Sx::Atom(a) if a == "true" || a == "false" => Some(a.clone()),
            // Bitvectors stay raw; the caller knows width and signedness.
            Sx::Atom(a) if a.starts_with("#x") || a.starts_with("#b") => Some(a.clone()),
            Sx::Atom(a) if a.chars().all(|c| c.is_ascii_digit()) => Some(a.clone()),
            Sx::List(items) => match items.as_slice() {
                [Sx::Atom(minus), Sx::Atom(n)]
                    if minus == "-" && n.chars().all(|c| c.is_ascii_digit()) =>
                {
                    Some(format!("-{}", n))
                }
                _ => None,
            },
            _ => None,
        }
    }

    let tokens: Vec<String> = text
        .replace('(', " ( ")
        .replace(')', " ) ")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut out = std::collections::BTreeMap::new();
    let mut pos = 0;
    let Some(Sx::List(defs)) = parse(&tokens, &mut pos) else {
        return out;
    };
    for d in defs {
        if let Sx::List(parts) = d
            && let [Sx::Atom(kw), Sx::Atom(name), Sx::List(args), _sort, val] = parts.as_slice()
            && kw == "define-fun"
            && args.is_empty()
            && let Some(v) = value(val)
        {
            out.insert(name.clone(), v);
        }
    }
    out
}

#[cfg(test)]
mod locate_tests {
    use super::locate_z3;
    use std::ffi::OsString;

    fn dir_with(names: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for n in names {
            std::fs::write(d.path().join(n), b"").unwrap();
        }
        d
    }

    fn path_of(d: &tempfile::TempDir) -> Option<OsString> {
        Some(std::env::join_paths([d.path()]).unwrap())
    }

    #[test]
    fn unix_finds_plain_z3() {
        let d = dir_with(&["z3"]);
        let found = locate_z3(None, path_of(&d), None).unwrap();
        assert_eq!(found, Some(d.path().join("z3")));
    }

    #[test]
    fn windows_finds_z3_exe_and_not_extensionless_z3() {
        let d = dir_with(&["z3.exe"]);
        let found = locate_z3(None, path_of(&d), Some(None)).unwrap();
        assert_eq!(found, Some(d.path().join("z3.exe")));
        // An extensionless `z3` can't run on Windows.
        let d = dir_with(&["z3"]);
        assert_eq!(locate_z3(None, path_of(&d), Some(None)).unwrap(), None);
        // PATHEXT decides the extensions.
        let d = dir_with(&["z3.com", "z3.exe"]);
        let found = locate_z3(None, path_of(&d), Some(Some(".EXE;.COM".into()))).unwrap();
        assert_eq!(found, Some(d.path().join("z3.exe")));
    }

    #[test]
    fn nothing_on_path_is_none() {
        let d = dir_with(&[]);
        assert_eq!(locate_z3(None, path_of(&d), None).unwrap(), None);
        assert_eq!(locate_z3(None, None, Some(None)).unwrap(), None);
    }

    #[test]
    fn fastc_z3_overrides_path() {
        let on_path = dir_with(&["z3"]);
        let elsewhere = dir_with(&["my-z3"]);
        let chosen = elsewhere.path().join("my-z3");
        let found = locate_z3(Some(chosen.clone().into()), path_of(&on_path), None).unwrap();
        assert_eq!(found, Some(chosen));
        // An empty value is the same as unset.
        let found = locate_z3(Some(OsString::new()), path_of(&on_path), None).unwrap();
        assert_eq!(found, Some(on_path.path().join("z3")));
    }

    #[test]
    fn fastc_z3_that_does_not_exist_is_an_error() {
        let on_path = dir_with(&["z3"]);
        let missing = on_path.path().join("no-such-z3");
        let err = locate_z3(Some(missing.into()), path_of(&on_path), None).unwrap_err();
        assert!(err.contains("FASTC_Z3"), "{err}");
        assert!(err.contains("no-such-z3"), "{err}");
        // A directory is not a solver either.
        let err = locate_z3(Some(on_path.path().into()), None, None).unwrap_err();
        assert!(err.contains("not a file"), "{err}");
    }
}
