//! Tier-2 SMT backend.
//!
//! Shells out to `z3 -smt2 -in` (and, since 1.6, to cvc5, #90) with
//! generated SMT-LIB. Each query gets two bounds (#141):
//!
//! - **A resource limit** (`(set-option :rlimit N)`), the budget that
//!   decides the verdict. Z3 counts deterministic units of work against
//!   it, so the same query gives the same answer (`unsat`, `sat` or
//!   `unknown`) on every run with the same Z3 binary, whatever the
//!   machine's load. The limit is part of the script, and so of every
//!   cache key. cvc5 gets its own deterministic budget, mapped from this
//!   one ([`super::cvc5::rlimit_for`]).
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
//! ## Solvers (#90)
//!
//! [`Solver`] picks who decides (`[verification] solver`, `--solver`):
//!
//! - `z3` (the default): Z3 alone.
//! - `cvc5`: cvc5 alone.
//! - `portfolio`: Z3 first; only when Z3 gives no verdict (`unknown`, the
//!   wall-clock net, an error) is the query sent to cvc5, and its `unsat`
//!   or `sat` is used. Both solvers run under deterministic budgets, so
//!   the rule gives the same verdict on every run with the same binaries:
//!   it never depends on which solver happens to finish first.
//! - `cross-check`: both solvers run every query. Proven only when both
//!   answer `unsat`; `sat` from either is a counterexample (Z3's model
//!   when it has one); `unsat` from one and `sat` from the other is a
//!   [`SmtResult::Disagreement`]: one of the solvers is wrong, the query
//!   is saved, and the build fails at every level.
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
use super::cvc5;
use crate::vir::vc::Query;
use std::path::{Path, PathBuf};

/// Environment variable naming the Z3 binary to use (#92). When set (and
/// not empty) it is used instead of searching `PATH`, on every platform;
/// a value that is not a file is an error, never a silent fallback to
/// the runtime tier.
pub const Z3_ENV: &str = "FASTC_Z3";

/// Environment variable setting the solver mode when neither `--solver`
/// nor `[verification] solver` does (#90): how CI runs a whole test suite
/// under `cross-check`. A value that is not a mode is an error.
pub const SOLVER_ENV: &str = "FASTC_SOLVER";

/// Which SMT solver decides the SMT tier's verdicts (#90):
/// `[verification] solver` in `fastc.toml`, `--solver` on the command
/// line. See the module docs for each rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Solver {
    /// Z3 alone.
    #[default]
    Z3,
    /// cvc5 alone.
    Cvc5,
    /// Z3, then cvc5 when Z3 gives no verdict.
    Portfolio,
    /// Both; proven only when both answer `unsat`.
    CrossCheck,
}

impl Solver {
    /// Every mode, in documentation order.
    pub const ALL: [Solver; 4] = [
        Solver::Z3,
        Solver::Cvc5,
        Solver::Portfolio,
        Solver::CrossCheck,
    ];

    /// The name used in `fastc.toml`, on the command line and in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Solver::Z3 => "z3",
            Solver::Cvc5 => "cvc5",
            Solver::Portfolio => "portfolio",
            Solver::CrossCheck => "cross-check",
        }
    }

    /// The mode [`SOLVER_ENV`] sets: `Ok(None)` when unset or empty, an
    /// `Err` naming the variable when it is not a mode.
    pub fn from_env() -> Result<Option<Solver>, String> {
        match std::env::var(SOLVER_ENV) {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse()
                .map(Some)
                .map_err(|e| format!("{}: {}", SOLVER_ENV, e)),
            _ => Ok(None),
        }
    }

    /// The mode used when nothing else sets one: [`SOLVER_ENV`] when it
    /// names a mode, else [`Solver::Z3`].
    pub fn fallback() -> Solver {
        Solver::from_env().ok().flatten().unwrap_or_default()
    }

    /// Does this mode run Z3?
    pub fn uses_z3(self) -> bool {
        self != Solver::Cvc5
    }

    /// Does this mode run cvc5?
    pub fn uses_cvc5(self) -> bool {
        self != Solver::Z3
    }
}

impl std::fmt::Display for Solver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Solver {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Solver::ALL
            .into_iter()
            .find(|m| m.as_str() == s)
            .ok_or_else(|| {
                format!(
                    "unknown solver `{}`: expected one of z3, cvc5, portfolio, cross-check",
                    s
                )
            })
    }
}

impl<'de> serde::Deserialize<'de> for Solver {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// What each solver answered for one query, Z3 first: `("z3", "unsat")`,
/// `("cvc5", "sat")`. The words are `unsat`, `sat`, `unknown` (the
/// resource limit was spent), `timed_out` (the wall-clock safety net
/// fired) and `error` (the solver could not run or answered something
/// else). Empty when no solver ran.
pub type Answers = Vec<(String, String)>;

/// SMT backend, detected at discharge-pass startup: Z3 and cvc5, and
/// which of them decide ([`Solver`]).
#[derive(Debug, Clone)]
pub struct SmtBackend {
    /// Absolute path to the `z3` binary. `None` means Z3 isn't on
    /// PATH; the SMT tier skips every obligation in that case.
    z3_path: Option<PathBuf>,
    /// Why `FASTC_Z3` could not be used, when it is set but wrong.
    config_error: Option<String>,
    /// The `cvc5` binary, if found (`FASTC_CVC5`, else `PATH`).
    cvc5_path: Option<PathBuf>,
    /// Why `FASTC_CVC5` could not be used, when it is set but wrong.
    cvc5_error: Option<String>,
    /// Z3 resource limit per query (`(set-option :rlimit N)`): the
    /// deterministic budget. See the module docs.
    rlimit: u64,
    /// The ceiling of adaptive effort, when set: an obligation answered
    /// `unknown` at `rlimit` is retried at higher limits up to it. `None`
    /// means [`super::DEFAULT_EFFORT_FACTOR`] times `rlimit`.
    rlimit_max: Option<u64>,
    /// Which solver(s) decide.
    solver: Solver,
    seed: Option<u32>,
}

impl SmtBackend {
    /// Replay the full query, including splits and adaptive effort. Never
    /// reuse a cache entry or spend extra queries minimising a model.
    pub(crate) fn replay(mut self, q: &Query, timeout_ms: u64, seed: u32) -> &'static str {
        self.seed = Some(seed);
        let mut effort = self.rlimit;
        let (result, _) = self.run_query(q, timeout_ms, None, false, true, &mut effort);
        solver_word(&result)
    }

    /// Find Z3 once ([`locate_z3`]: `FASTC_Z3`, else `z3` on PATH, as
    /// `z3.exe` and the other `PATHEXT` names on Windows), and cvc5 the
    /// same way ([`cvc5::locate_cvc5`]). Cached for the lifetime of the
    /// discharge pass. Queries get [`super::DEFAULT_SMT_RLIMIT`] and
    /// [`Solver::Z3`] unless [`SmtBackend::with_rlimit`] and
    /// [`SmtBackend::with_solver`] say otherwise.
    pub fn detect() -> Self {
        let pathext = || cfg!(windows).then(|| std::env::var_os("PATHEXT"));
        let (z3_path, config_error) = match locate_z3(
            std::env::var_os(Z3_ENV),
            std::env::var_os("PATH"),
            pathext(),
        ) {
            Ok(p) => (p, None),
            Err(e) => (None, Some(e)),
        };
        let (cvc5_path, cvc5_error) = match cvc5::locate_cvc5(
            std::env::var_os(cvc5::CVC5_ENV),
            std::env::var_os("PATH"),
            pathext(),
        ) {
            Ok(p) => (p, None),
            Err(e) => (None, Some(e)),
        };
        Self {
            z3_path,
            config_error,
            cvc5_path,
            cvc5_error,
            rlimit: super::DEFAULT_SMT_RLIMIT,
            rlimit_max: None,
            solver: Solver::Z3,
            seed: None,
        }
    }

    /// [`SmtBackend::detect`] with `solver` deciding.
    pub fn detect_for(solver: Solver) -> Self {
        Self::detect().with_solver(solver)
    }

    /// The same backend with a different per-query resource limit. `0`
    /// is treated as `1`: Z3 reads `rlimit 0` as "no limit", which would
    /// leave only the wall clock to bound a query.
    pub fn with_rlimit(mut self, rlimit: u64) -> Self {
        self.rlimit = rlimit.max(1);
        self
    }

    /// The same backend with `solver` deciding.
    pub fn with_solver(mut self, solver: Solver) -> Self {
        self.solver = solver;
        self
    }

    /// The per-query resource limit.
    pub fn rlimit(&self) -> u64 {
        self.rlimit
    }

    /// The same backend with a ceiling for adaptive effort
    /// ([`SmtBackend::efforts`]); `None` is the default ceiling.
    pub fn with_rlimit_max(mut self, rlimit_max: Option<u64>) -> Self {
        self.rlimit_max = rlimit_max;
        self
    }

    /// The effective ceiling of adaptive effort: never below the resource
    /// limit itself (which turns escalation off).
    pub fn rlimit_max(&self) -> u64 {
        super::effective_rlimit_max(self.rlimit, self.rlimit_max)
    }

    /// The resource limits an obligation is tried at, in order: the
    /// configured limit, then [`super::EFFORT_STEP`] times more at each
    /// step, the last one capped at [`SmtBackend::rlimit_max`]. A query
    /// moves to the next only when the answer at the previous one was
    /// `unknown`. Every step is a deterministic script, so the same inputs
    /// give the same verdict at the same effort, and each step is cached
    /// on its own.
    pub fn efforts(&self) -> Vec<u64> {
        super::effort_steps(self.rlimit, self.rlimit_max())
    }

    /// Which solver(s) decide.
    pub fn solver(&self) -> Solver {
        self.solver
    }

    /// Can the SMT tier run: is every solver the mode needs installed?
    pub fn is_available(&self) -> bool {
        (!self.solver.uses_z3() || self.z3_path.is_some())
            && (!self.solver.uses_cvc5() || self.cvc5_path.is_some())
    }

    /// The Z3 binary in use, if any.
    pub fn path(&self) -> Option<&Path> {
        self.z3_path.as_deref()
    }

    /// The cvc5 binary, if found.
    pub fn cvc5_path(&self) -> Option<&Path> {
        self.cvc5_path.as_deref()
    }

    /// Set when `FASTC_Z3` (or, for a mode that runs cvc5,
    /// `FASTC_CVC5`) names something that isn't a file: the message to
    /// report. The CLI refuses to run rather than silently skipping the
    /// SMT tier.
    pub fn config_error(&self) -> Option<&str> {
        self.config_error
            .as_deref()
            .filter(|_| self.solver.uses_z3())
            .or(self
                .cvc5_error
                .as_deref()
                .filter(|_| self.solver.uses_cvc5()))
    }

    /// Why a mode other than plain `z3` cannot run: the solvers it needs
    /// and does not have. `None` when it can, and always for
    /// [`Solver::Z3`], which keeps Z3 optional (without it the SMT tier
    /// is skipped, as it always was). A build that asks for cvc5 by name
    /// fails instead of quietly proving less.
    pub fn missing(&self) -> Option<String> {
        if let Some(e) = self.config_error() {
            return Some(e.to_string());
        }
        if self.solver == Solver::Z3 || self.is_available() {
            return None;
        }
        let mut gone = Vec::new();
        if self.solver.uses_z3() && self.z3_path.is_none() {
            gone.push("z3 (put it on PATH or set FASTC_Z3)");
        }
        if self.solver.uses_cvc5() && self.cvc5_path.is_none() {
            gone.push("cvc5 (put it on PATH or set FASTC_CVC5)");
        }
        Some(format!(
            "solver `{}` needs {}, which was not found",
            self.solver,
            gone.join(" and ")
        ))
    }

    /// The first line of `z3 --version` (`Z3 version 4.13.0 - 64 bit`),
    /// or `None` without Z3 or when it can't be run.
    pub fn version(&self) -> Option<String> {
        first_line_of_version(self.z3_path.as_ref()?)
    }

    /// The first line of `cvc5 --version` (`cvc5 1.5.0 [git ...]`), or
    /// `None` without cvc5 or when it can't be run.
    pub fn cvc5_version(&self) -> Option<String> {
        first_line_of_version(self.cvc5_path.as_ref()?)
    }

    /// The solver setup in use, for cache keys (#226): with
    /// [`Solver::Z3`], `none` without Z3, else the first line of `z3
    /// --version` and the binary's size. Other modes name the mode and
    /// each solver they run (#90). It does not depend on where a solver
    /// is installed, so the same solver reached through `PATH` or
    /// `FASTC_Z3`, or a project checked out elsewhere, shares cache
    /// entries, while a different (or upgraded) solver, another mode, or
    /// none at all, never reuses another's verdicts. Computed once per
    /// binary and recomputed when the binary's size or mtime changes (a
    /// long-running language server outlives a Z3 upgrade).
    pub fn identity(&self) -> String {
        match self.solver {
            Solver::Z3 => self.z3_identity(),
            s => {
                let mut id = format!("mode={}", s);
                if s.uses_z3() {
                    id.push_str(&format!(" z3=[{}]", self.z3_identity()));
                }
                if s.uses_cvc5() {
                    id.push_str(&format!(" cvc5=[{}]", self.cvc5_identity()));
                }
                id
            }
        }
    }

    /// The Z3 binary's identity: `none`, or its version and size.
    fn z3_identity(&self) -> String {
        match &self.z3_path {
            Some(p) => binary_identity(p, "z3"),
            None => "none".to_string(),
        }
    }

    /// The cvc5 binary's identity: `none`, or its version and size.
    fn cvc5_identity(&self) -> String {
        match &self.cvc5_path {
            Some(p) => binary_identity(p, "cvc5"),
            None => "none".to_string(),
        }
    }

    /// Try to discharge one obligation. Returns `Proven` on `unsat`,
    /// `Failed` on `sat` (Z3 found a counterexample), `Timeout` when Z3
    /// answers `unknown` (the resource limit was spent), `TimedOut` when
    /// the wall-clock safety net (`timeout_ms`) fires first, and
    /// `Unsupported` when the obligation uses constructs the encoder
    /// doesn't support yet. With more than one solver, the mode's rule
    /// combines their answers (module docs).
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
        self.try_discharge_answered(ob, timeout_ms, cache_root).0
    }

    /// [`SmtBackend::try_discharge`], with what each solver answered.
    pub fn try_discharge_answered(
        &self,
        ob: &ContractObligation,
        timeout_ms: u64,
        cache_root: Option<&Path>,
    ) -> (SmtResult, Answers) {
        let (result, answers, _) = self.try_discharge_full(ob, timeout_ms, cache_root);
        (result, answers)
    }

    /// [`SmtBackend::try_discharge_answered`] with adaptive effort: a
    /// query answered `unknown` is retried at each of
    /// [`SmtBackend::efforts`] in turn. Also returns the resource limit
    /// that decided it (the last one tried when it is still `unknown`).
    /// The wall-clock safety net grows with the limit.
    pub fn try_discharge_full(
        &self,
        ob: &ContractObligation,
        timeout_ms: u64,
        cache_root: Option<&Path>,
    ) -> (SmtResult, Answers, u64) {
        // A `@requires` that is not valid is normal, and its model is
        // never shown, so only the other obligations get a minimised one.
        let minimise = ob.kind != super::ObligationKind::Requires;
        match &ob.vc {
            Ok(q) => {
                // A proof bundle (#184) names the obligation each query
                // was sent for.
                let _label = Label::set(&ob.id);
                let mut effort = self.rlimit;
                let (r, a) = self.run_query(q, timeout_ms, cache_root, minimise, true, &mut effort);
                (r, a, effort)
            }
            Err(why) => (
                SmtResult::Unsupported(format!("not encodable: {}", why)),
                Vec::new(),
                self.rlimit,
            ),
        }
    }

    /// Run one query. See [`SmtBackend::try_discharge`]. The verdict
    /// depends only on the script, which carries the resource limit;
    /// `timeout_ms` only bounds how long we wait for it.
    /// Auxiliary queries (lints, suggestions, spec checks) get no
    /// adaptive effort: they are tried once, at the configured limit.
    pub fn try_query(&self, q: &Query, timeout_ms: u64, cache_root: Option<&Path>) -> SmtResult {
        let mut effort = self.rlimit;
        self.run_query(q, timeout_ms, cache_root, false, false, &mut effort)
            .0
    }

    /// Run one query with the mode's solvers and combine their answers.
    /// A query split by exit (RFC 0012) is proven when every part is, else
    /// it takes the first part's failure (or disagreement), or its
    /// unknown; a query that instantiated a quantifier falls back to the
    /// exact one unless that proved it. With `escalate`, each script
    /// answered `unknown` is retried at the next of
    /// [`SmtBackend::efforts`]; `effort` is raised to the highest limit any
    /// part needed.
    fn run_query(
        &self,
        q: &Query,
        timeout_ms: u64,
        cache_root: Option<&Path>,
        minimise: bool,
        escalate: bool,
        effort: &mut u64,
    ) -> (SmtResult, Answers) {
        if !q.split.is_empty() {
            let mut verdict = (SmtResult::Proven, Vec::new());
            for part in &q.split {
                match self.run_query(part, timeout_ms, cache_root, minimise, escalate, effort) {
                    (SmtResult::Proven, answers) => {
                        if matches!(verdict.0, SmtResult::Proven) {
                            verdict.1 = answers;
                        }
                    }
                    failed @ (SmtResult::Failed { .. } | SmtResult::Disagreement(_), _) => {
                        return failed;
                    }
                    other => {
                        if matches!(verdict.0, SmtResult::Proven) {
                            verdict = other;
                        }
                    }
                }
            }
            return verdict;
        }
        let first = self.run_escalating(q, timeout_ms, cache_root, minimise, escalate, effort);
        match (&q.exact, &first.0) {
            (
                Some(exact),
                SmtResult::Failed { .. } | SmtResult::Timeout | SmtResult::Inconclusive(..),
            ) if !crate::fault::active("smt-instantiated-sat-is-final") => {
                self.run_escalating(exact, timeout_ms, cache_root, minimise, escalate, effort)
            }
            _ => first,
        }
    }

    /// [`SmtBackend::run_one`] at the configured limit and, with
    /// `escalate`, at each higher step of [`SmtBackend::efforts`] while the
    /// answer is `unknown`. Only `unknown` (a spent resource limit) moves to
    /// the next step: a model, a proof, a wall-clock timeout, a
    /// disagreement or an unsupported query is final. Raises `effort` to
    /// the limit of the answer used.
    fn run_escalating(
        &self,
        q: &Query,
        timeout_ms: u64,
        cache_root: Option<&Path>,
        minimise: bool,
        escalate: bool,
        effort: &mut u64,
    ) -> (SmtResult, Answers) {
        let steps = if escalate {
            self.efforts()
        } else {
            vec![self.rlimit]
        };
        let mut result = (SmtResult::Timeout, Vec::new());
        for (i, &rlimit) in steps.iter().enumerate() {
            // The safety net grows with the budget: a larger limit takes
            // proportionally longer, and the net must stay far above it.
            let scale = (rlimit / self.rlimit.max(1)).max(1);
            result = self.run_one(
                q,
                rlimit,
                timeout_ms.saturating_mul(scale),
                cache_root,
                minimise,
            );
            *effort = (*effort).max(rlimit);
            if i + 1 == steps.len() || !matches!(result.0, SmtResult::Timeout) {
                break;
            }
        }
        result
    }

    /// [`SmtBackend::run_query`] for one script, at resource limit
    /// `rlimit` (cvc5 gets its own budget mapped from it).
    fn run_one(
        &self,
        q: &Query,
        rlimit: u64,
        timeout_ms: u64,
        cache_root: Option<&Path>,
        minimise: bool,
    ) -> (SmtResult, Answers) {
        if !self.is_available() {
            let why = match self.solver {
                Solver::Z3 => "z3 not on PATH (tier-2 disabled)".to_string(),
                _ => self.missing().unwrap_or_default(),
            };
            return (SmtResult::Unsupported(why), Vec::new());
        }
        let mut smt_lib = q.script(rlimit);
        if let Some(seed) = self.seed {
            smt_lib.insert_str(0, &format!("(set-option :random-seed {seed})\n"));
        }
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
        // Only a counterexample that is reported is worth minimising.
        let minimise = minimise && result_free.is_none();
        let z3 = || self.z3_query(q, &smt_lib, &names, timeout_ms, cache_root, minimise);
        let cvc5 = || self.cvc5_query(&smt_lib, rlimit, &names, timeout_ms, cache_root);
        let (result, answers) = match self.solver {
            Solver::Z3 => {
                let a = z3();
                let w = solver_word(&a);
                (a, vec![("z3", w)])
            }
            Solver::Cvc5 => {
                let b = cvc5();
                let w = solver_word(&b);
                (b, vec![("cvc5", w)])
            }
            Solver::Portfolio => {
                let a = z3();
                let wa = solver_word(&a);
                if a.is_definitive() {
                    (a, vec![("z3", wa)])
                } else {
                    let b = cvc5();
                    let wb = solver_word(&b);
                    let r = if b.is_definitive() { b } else { a };
                    (r, vec![("z3", wa), ("cvc5", wb)])
                }
            }
            Solver::CrossCheck => {
                // Both always run, so they run side by side.
                let (a, b) = std::thread::scope(|s| {
                    let other = s.spawn(cvc5);
                    let a = z3();
                    let b = other.join().unwrap_or_else(|_| {
                        SmtResult::Unsupported("the cvc5 runner panicked".to_string())
                    });
                    (a, b)
                });
                let (wa, wb) = (solver_word(&a), solver_word(&b));
                let r = cross_check(a, b, || {
                    self.save_disagreement(&smt_lib, rlimit, wa, wb, cache_root)
                });
                (r, vec![("z3", wa), ("cvc5", wb)])
            }
        };
        // Outside plain `z3`, a proof bundle (#184) records the answer the
        // verdict used against the query as Z3 takes it (`fastc recheck`
        // turns it into cvc5's form itself). A disagreement records
        // nothing: it fails the build.
        if self.solver != Solver::Z3 {
            record(&smt_lib, &result);
        }
        let answers = answers
            .into_iter()
            .map(|(s, w)| (s.to_string(), w.to_string()))
            .collect();
        (elements(qualify(result, result_free), q), answers)
    }

    /// Z3's answer to `smt_lib`; with `minimise`, a counterexample is
    /// replaced by one whose inputs are as small as Z3 finds
    /// ([`minimise_script`]). The minimising script is the query's own
    /// plus objectives, so it carries the same resource limit: if that
    /// runs out (or the safety net fires), the first counterexample is
    /// kept, so the reported model is deterministic too.
    fn z3_query(
        &self,
        q: &Query,
        smt_lib: &str,
        names: &SourceNames,
        timeout_ms: u64,
        cache_root: Option<&Path>,
        minimise: bool,
    ) -> SmtResult {
        let Some(z3) = &self.z3_path else {
            return SmtResult::Unsupported("z3 not on PATH (tier-2 disabled)".to_string());
        };
        let id = self.z3_identity();
        let run = |script: &str| {
            cached_solve(cache_root, &id, script, self.solver == Solver::Z3, || {
                run_z3(z3, script, names, timeout_ms)
            })
        };
        let result = run(smt_lib);
        if minimise
            && matches!(result, SmtResult::Failed { .. })
            && let Some(script) = minimise_script(q, smt_lib)
            && let small @ SmtResult::Failed { .. } = run(&script)
        {
            return small;
        }
        result
    }

    /// cvc5's answer to the Z3 script `smt_lib` ([`cvc5::script`]).
    fn cvc5_query(
        &self,
        smt_lib: &str,
        rlimit: u64,
        names: &SourceNames,
        timeout_ms: u64,
        cache_root: Option<&Path>,
    ) -> SmtResult {
        let Some(bin) = &self.cvc5_path else {
            return SmtResult::Unsupported("cvc5 not found (FASTC_CVC5 or PATH)".to_string());
        };
        let Some(script) = cvc5::script(smt_lib, rlimit) else {
            return SmtResult::Unsupported("the query uses a Z3 extension".to_string());
        };
        cached_solve(cache_root, &self.cvc5_identity(), &script, false, || {
            run_solver(SolverKind::Cvc5, bin, &script, names, timeout_ms)
        })
    }

    /// Save a query the two solvers disagree on, and say where: under
    /// `<project>/.fastc/disagreements/` when there is a project, else
    /// the system temp directory. Both scripts are written, each headed
    /// by the two answers and solver versions.
    fn save_disagreement(
        &self,
        smt_lib: &str,
        rlimit: u64,
        z3: &str,
        cvc5: &str,
        cache_root: Option<&Path>,
    ) -> String {
        let dir = match cache_root {
            Some(root) => root.join(".fastc").join("disagreements"),
            None => std::env::temp_dir().join("fastc-disagreements"),
        };
        let digest: String = crate::db::sha256(smt_lib.as_bytes())
            .iter()
            .take(8)
            .map(|b| format!("{:02x}", b))
            .collect();
        let header = format!(
            "; fastC solver disagreement (#90): please report it at \
             https://github.com/fastc-lang/fastC/issues\n\
             ; z3 ({}) answered {}\n; cvc5 ({}) answered {}\n",
            self.version().unwrap_or_else(|| "version unknown".into()),
            z3,
            self.cvc5_version()
                .unwrap_or_else(|| "version unknown".into()),
            cvc5
        );
        let z3_file = dir.join(format!("{}.z3.smt2", digest));
        let cvc5_file = dir.join(format!("{}.cvc5.smt2", digest));
        let saved = std::fs::create_dir_all(&dir).is_ok()
            && std::fs::write(&z3_file, format!("{}{}", header, smt_lib)).is_ok()
            && cvc5::script(smt_lib, rlimit)
                .is_some_and(|s| std::fs::write(&cvc5_file, format!("{}{}", header, s)).is_ok());
        let place = if saved {
            format!(
                "the query is saved as {} (cvc5's form: {})",
                z3_file.display(),
                cvc5_file.display()
            )
        } else {
            format!("the query could not be saved under {}", dir.display())
        };
        format!(
            "Z3 answered `{}` and cvc5 answered `{}` on the same query, so one of them is \
             wrong; {}. Nothing is proven from it, and the runtime check stays",
            z3, cvc5, place
        )
    }
}

/// The first line of `<solver> --version`, if it runs and prints one.
fn first_line_of_version(bin: &Path) -> Option<String> {
    let out = Command::new(bin)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    (out.status.success() && !line.is_empty()).then(|| line.to_string())
}

/// `<version> size=<bytes>` of a solver binary, memoised per path and
/// recomputed when its size or mtime changes. `name` stands in for the
/// version when it cannot be read.
fn binary_identity(bin: &Path, name: &str) -> String {
    type Memo = std::collections::HashMap<PathBuf, ((u64, u128), String)>;
    static MEMO: std::sync::OnceLock<std::sync::Mutex<Memo>> = std::sync::OnceLock::new();
    let meta = std::fs::metadata(bin).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let memo = MEMO.get_or_init(Default::default);
    if let Some((stamp, id)) = memo.lock().ok().and_then(|m| m.get(bin).cloned())
        && stamp == (len, mtime)
    {
        return id;
    }
    let id = format!(
        "{} size={}",
        first_line_of_version(bin).unwrap_or_else(|| format!("{} (version unknown)", name)),
        len
    );
    if let Ok(mut m) = memo.lock() {
        m.insert(bin.to_path_buf(), ((len, mtime), id.clone()));
    }
    id
}

/// Run `solve` for `script`, through the H2 cache (keyed on the solver's
/// identity `solver` and the script) when `cache_root` is set.
fn cached_solve(
    cache_root: Option<&Path>,
    solver: &str,
    script: &str,
    rec: bool,
    solve: impl FnOnce() -> SmtResult,
) -> SmtResult {
    // H2 cache lookup — exit immediately on hit. A proof bundle (#184)
    // records the answer used, cached or not (`rec`), so `fastc recheck`
    // can catch a cached verdict the solver would not give.
    if let Some(root) = cache_root
        && let Some(cached) = super::cache::lookup(root, solver, script)
    {
        if rec {
            record(script, &cached);
        }
        return cached;
    }
    let result = solve();
    if rec {
        record(script, &result);
    }
    // H2: persist the raw solver result; `qualify` is applied on
    // every read, so cached and fresh answers are interpreted alike.
    // A failure to run the solver at all is not a verdict and is not
    // stored, and neither is a wall-clock timeout: it says how busy the
    // machine was, not anything about the query.
    if let Some(root) = cache_root
        && !matches!(
            result,
            SmtResult::Unsupported(_) | SmtResult::TimedOut | SmtResult::Disagreement(_)
        )
    {
        super::cache::store(root, solver, script, &result);
    }
    result
}

/// The cross-check rule (#90): `a` is Z3's answer, `b` cvc5's.
/// `unsat` from one and `sat` from the other is a disagreement
/// (`describe` saves the query and says where); otherwise proven only
/// when both answer `unsat`, a counterexample when either answers `sat`
/// (Z3's model when it has one), and else the less conclusive answer.
fn cross_check(a: SmtResult, b: SmtResult, describe: impl FnOnce() -> String) -> SmtResult {
    use SmtResult::*;
    match (a, b) {
        (Proven, Failed { .. }) | (Failed { .. }, Proven) => Disagreement(describe()),
        (Proven, Proven) => Proven,
        (f @ Failed { .. }, _) | (_, f @ Failed { .. }) => f,
        (u @ Unsupported(_), _) | (_, u @ Unsupported(_)) => u,
        (TimedOut, _) | (_, TimedOut) => TimedOut,
        // What is left is `unknown` from at least one solver (raw answers
        // are never `Inconclusive` or `Disagreement`): not proven.
        _ => Timeout,
    }
}

/// The word [`Answers`] records for a raw solver result.
fn solver_word(r: &SmtResult) -> &'static str {
    match r {
        SmtResult::Proven => "unsat",
        SmtResult::Failed { .. } | SmtResult::Inconclusive(..) => "sat",
        SmtResult::Timeout => "unknown",
        SmtResult::TimedOut => "timed_out",
        SmtResult::Unsupported(_) | SmtResult::Disagreement(_) => "error",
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
) -> Result<Option<PathBuf>, String> {
    locate_solver("z3", Z3_ENV, fastc_z3, path, pathext)
}

/// [`locate_z3`] for any solver: the executable `bin`, overridden by the
/// environment variable `env` (whose value is `env_value`).
pub(super) fn locate_solver(
    bin: &str,
    env: &str,
    env_value: Option<std::ffi::OsString>,
    path: Option<std::ffi::OsString>,
    pathext: Option<Option<std::ffi::OsString>>,
) -> Result<Option<PathBuf>, String> {
    if let Some(v) = env_value.filter(|v| !v.is_empty()) {
        let p = PathBuf::from(v);
        return if p.is_file() {
            Ok(Some(p))
        } else {
            Err(format!(
                "{env} is set to `{}`, which is not a file. Point it at the {bin} \
                 executable, or unset it to search PATH.",
                p.display()
            ))
        };
    }
    let names: Vec<String> = match pathext {
        None => vec![bin.to_string()],
        Some(exts) => {
            let exts = exts
                .and_then(|e| e.into_string().ok())
                .filter(|e| !e.trim().is_empty())
                .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
            exts.split(';')
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(|e| format!("{}{}", bin, e.to_ascii_lowercase()))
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
            crate::vir::Ty::Bool | crate::vir::Ty::Elems(_) | crate::vir::Ty::Float(_) => None,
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
        SmtResult::Unsupported(_) | SmtResult::Inconclusive(..) | SmtResult::Disagreement(_) => {
            None
        }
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

/// SMT symbol -> (source name, type), for decoding a `sat` model.
pub(super) type SourceNames = std::collections::BTreeMap<String, (String, crate::vir::Ty)>;

/// Which solver [`run_solver`] runs: how it is invoked and named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SolverKind {
    Z3,
    Cvc5,
}

impl SolverKind {
    fn name(self) -> &'static str {
        match self {
            SolverKind::Z3 => "z3",
            SolverKind::Cvc5 => "cvc5",
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            SolverKind::Z3 => &["-smt2", "-in"],
            SolverKind::Cvc5 => &["--lang=smt2"],
        }
    }
}

/// Run Z3 on one script and decode its answer. `names` maps the script's
/// symbols back to source names; symbols not in it are left out of a
/// counterexample. Every call counts as one Z3 process
/// ([`z3_invocations`]).
pub(super) fn run_z3(z3: &Path, smt_lib: &str, names: &SourceNames, timeout_ms: u64) -> SmtResult {
    Z3_RUNS.with(|c| c.set(c.get() + 1));
    run_solver(SolverKind::Z3, z3, smt_lib, names, timeout_ms)
}

/// Run one solver process on one script and decode its answer: the first
/// line of output is `unsat`, `sat` (then the model) or `unknown`.
pub(super) fn run_solver(
    kind: SolverKind,
    bin: &Path,
    smt_lib: &str,
    names: &SourceNames,
    timeout_ms: u64,
) -> SmtResult {
    let name = kind.name();
    // The wall-clock safety net: the script's resource limit decides the
    // verdict, this only stops a wedged or starved solver from holding
    // up the build.
    let hard_timeout = std::time::Duration::from_millis(timeout_ms.max(1));
    let mut child = match Command::new(bin)
        .args(kind.args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return SmtResult::Unsupported(format!("failed to invoke {}: {}", name, e)),
    };

    // Write the SMT-LIB script and drop stdin so the solver sees EOF and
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
            Err(e) => return SmtResult::Unsupported(format!("{} wait error: {}", name, e)),
        }
    };

    let output = match output {
        Ok(o) => o,
        Err(e) => return SmtResult::Unsupported(format!("{} output error: {}", name, e)),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = stdout.lines().next().unwrap_or("").trim();
    match first {
        "unsat" => SmtResult::Proven,
        "unknown" if crate::fault::active("smt-unknown-is-unsat") => SmtResult::Proven,
        "sat" => {
            // `(get-model)` output follows the `sat` line. Map the
            // solver's sanitized names back to source names.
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
            let who = match kind {
                SolverKind::Z3 => "Z3",
                SolverKind::Cvc5 => "cvc5",
            };
            SmtResult::Failed {
                reason: format!("{} found a counterexample — runtime check retained", who),
                model,
            }
        }
        "unknown" => SmtResult::Timeout,
        other => SmtResult::Unsupported(format!("unexpected {} output: {}", name, other)),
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
    Inconclusive(String, std::collections::BTreeMap<String, String>),
    /// Cross-check (#90): one solver answered `unsat` and the other `sat`,
    /// so one of them is wrong. The message says which answered what and
    /// where the query was saved. Never cached, never proven, and a build
    /// error at every level.
    Disagreement(String),
}

impl SmtResult {
    /// Is this a verdict (`unsat` or `sat`), rather than no answer?
    pub fn is_definitive(&self) -> bool {
        matches!(self, SmtResult::Proven | SmtResult::Failed { .. })
    }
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
                return SmtResult::Inconclusive(
                    format!(
                        "Z3's counterexample has a slice `{}` of {} elements, more than the {} \
                     a counterexample shows, so it is inconclusive, and the runtime check stays",
                        base,
                        n,
                        crate::vir::vc::ELEMENT_PROBES
                    ),
                    model,
                );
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
        (SmtResult::Failed { model, .. }, Some(why)) => {
            let values = model
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ");
            let example = if values.is_empty() {
                String::new()
            } else {
                format!(" (solver model: {values})")
            };
            SmtResult::Inconclusive(format!("{why}{example}; the runtime check stays"), model)
        }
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
mod rule_tests {
    use super::{SmtResult, cross_check, solver_word};

    fn all() -> Vec<SmtResult> {
        vec![
            SmtResult::Proven,
            SmtResult::Failed {
                reason: String::new(),
                model: Default::default(),
            },
            SmtResult::Timeout,
            SmtResult::TimedOut,
            SmtResult::Unsupported("e".into()),
        ]
    }

    /// Proven only when both are, a disagreement exactly when one says
    /// `unsat` and the other `sat`, whatever the order.
    #[test]
    fn cross_check_is_proven_only_when_both_are() {
        for i in 0..all().len() {
            for (j, b) in all().into_iter().enumerate() {
                let a = all().swap_remove(i);
                let (wa, wb) = (solver_word(&a), solver_word(&b));
                let r = cross_check(a, b, || "d".to_string());
                let w = solver_word(&r);
                match (wa, wb) {
                    ("unsat", "unsat") => assert!(matches!(r, SmtResult::Proven)),
                    ("unsat", "sat") | ("sat", "unsat") => {
                        assert!(matches!(r, SmtResult::Disagreement(_)), "{i} {j}")
                    }
                    ("sat", _) | (_, "sat") => assert_eq!(w, "sat", "{i} {j}"),
                    _ => assert!(!matches!(r, SmtResult::Proven), "{wa} {wb} -> {w}"),
                }
            }
        }
    }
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
