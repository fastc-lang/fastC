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

/// Z3 backend, lazily detected at discharge-pass startup.
#[derive(Debug, Clone)]
pub struct SmtBackend {
    /// Absolute path to the `z3` binary. `None` means Z3 isn't on
    /// PATH; the SMT tier skips every obligation in that case.
    z3_path: Option<std::path::PathBuf>,
    /// Z3 resource limit per query (`(set-option :rlimit N)`): the
    /// deterministic budget. See the module docs.
    rlimit: u64,
}

impl SmtBackend {
    /// Probe PATH for `z3` once. Cached for the lifetime of the
    /// discharge pass. Queries get [`super::DEFAULT_SMT_RLIMIT`] unless
    /// [`SmtBackend::with_rlimit`] says otherwise.
    pub fn detect() -> Self {
        let z3_path = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("z3"))
                .find(|p| p.is_file())
        });
        Self {
            z3_path,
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

    /// The Z3 binary in use, for cache keys: its path, size and mtime, or
    /// `none`. A different (or upgraded) solver must not reuse verdicts.
    pub(crate) fn identity(&self) -> String {
        let Some(z3) = &self.z3_path else {
            return "none".to_string();
        };
        let meta = std::fs::metadata(z3).ok();
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!(
            "{}:{}:{}",
            z3.display(),
            meta.map(|m| m.len()).unwrap_or(0),
            mtime
        )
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
            Ok(q) => self.run_query(q, timeout_ms, cache_root, minimise),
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
        let Some(z3) = &self.z3_path else {
            return SmtResult::Unsupported("z3 not on PATH (tier-2 disabled)".to_string());
        };
        let smt_lib = q.script(self.rlimit);
        let result_free = q.result_free.as_deref();

        // Sanitized SMT names back to source names, for the model.
        let names: SourceNames = q
            .decls
            .iter()
            .filter_map(|d| Some((d.symbol.clone(), (d.source.clone()?, d.ty))))
            .collect();
        let result = self.solve(z3, &smt_lib, &names, timeout_ms, cache_root);

        // Only a counterexample that is reported is worth minimising.
        if minimise
            && result_free.is_none()
            && matches!(result, SmtResult::Failed { .. })
            && let Some(script) = minimise_script(q, &smt_lib)
            && let small @ SmtResult::Failed { .. } =
                self.solve(z3, &script, &names, timeout_ms, cache_root)
        {
            return qualify(small, result_free);
        }
        qualify(result, result_free)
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
        // H2 cache lookup — exit immediately on hit.
        if let Some(root) = cache_root
            && let Some(cached) = super::cache::lookup(root, smt_lib)
        {
            return cached;
        }
        let result = run_z3(z3, smt_lib, names, timeout_ms);
        // H2: persist the raw solver result; `qualify` is applied on
        // every read, so cached and fresh answers are interpreted alike.
        // A failure to run z3 at all is not a verdict and is not stored,
        // and neither is a wall-clock timeout: it says how busy the
        // machine was, not anything about the query.
        if let Some(root) = cache_root
            && !matches!(result, SmtResult::Unsupported(_) | SmtResult::TimedOut)
        {
            super::cache::store(root, smt_lib, &result);
        }
        result
    }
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
            crate::vir::Ty::Bool => None,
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
