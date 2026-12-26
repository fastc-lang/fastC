//! Stage 2.1 — SMT contract discharge.
//!
//! Walks every fastC function, collects its `@requires` / `@ensures`
//! clauses as `ContractObligation`s, and runs each one through a
//! three-tier pipeline:
//!
//! 1. **Syntactic** (always on, cheap). A pattern-matching pass over
//!    the AST that proves obvious cases — `@requires(x > 0)` where
//!    the call site passes a literal positive, `@ensures(result >= 0)`
//!    where the body returns a constant, that kind of thing. No SMT
//!    solver involved, no cost.
//!
//! 2. **SMT** (`--prove`; on whenever Z3 is installed for project
//!    builds at V2 and above, and always at V3, see `crate::verify`).
//!    Encodes the obligation into
//!    SMT-LIB and shells out to `z3 -smt2 -in` with a per-obligation
//!    deterministic resource limit (`rlimit`, default
//!    [`DEFAULT_SMT_RLIMIT`]) and a wall-clock safety net (default
//!    [`DEFAULT_SMT_TIMEOUT_MS`]); see `smt`. Z3-not-on-PATH degrades to a
//!    warning + tier-3 fallback, mirroring the cosign-in-supply-chain
//!    integration so a fastC install is never blocked by a missing
//!    external tool.
//!
//! 3. **Runtime** (the existing stage-1.5 behavior). Anything tier-1
//!    and tier-2 couldn't prove keeps its `if (!cond) fc_contract_fail(...)`
//!    guard in the lowered C. The proof gap stays observable.
//!
//! ## Why a separate module
//!
//! The lower pass is where the runtime traps are emitted today. Doing
//! discharge inside lower would entangle pre-compile-time analysis
//! with code generation. Keeping discharge as its own pass — running
//! between typecheck and lower — means:
//!
//! - The lower pass receives a `DischargeReport` and elides traps for
//!   `Status::Proven` obligations. The check stays in source; the
//!   trap leaves the binary.
//! - The `discharge.json` artifact reflects exactly one snapshot per
//!   build, comparable across CI runs.
//! - SMT-related code stays out of the hot compile path when
//!   `--no-prove` is set (the default for `fastc check`).
//!
//! ## What the SMT tier covers
//!
//! Every function is lowered to the verification IR (`crate::vir`,
//! specified in `docs/vir.md`) using the typechecker's expression types.
//! Each obligation becomes a weakest-precondition query over it:
//!
//! - Fixed-width integer arithmetic (`+ - * / %`) with C's trap, wrap and
//!   undefined-behaviour rules; comparisons; `&&`, `||`, `!`; integer
//!   casts.
//! - Loop-free bodies: `if`/`else`, `let`, assignments to locals, calls
//!   (result unconstrained), multiple returns. Branch conditions are
//!   assumptions, for `@ensures` and for call sites alike.
//! - `result` in `@ensures` for the value each `return` produces.
//!
//! ## Out of scope
//!
//! - Loops (invariants are #23); `switch`, `if let`, `defer`, `unsafe`.
//! - Floating point, pointers, aggregates, target-sized integers.
//! - User-defined predicates / pure functions in obligations.
//! - Heap reasoning (separation logic).

use crate::ast::{BinOp, Expr, File, FnDecl, Item, UnaryOp};

pub(crate) mod bv;
mod cache;
mod callsite;
mod checks;
pub mod cvc5;
mod entry;
mod fncache;

use std::collections::HashMap;
mod implication;
mod lint;
pub(crate) mod record;
mod smt;
mod spec;
pub(crate) mod suggest;
mod syntactic;
pub(crate) mod termination;
mod witness;
pub use termination::EXPLICIT as EXPLICIT_MEASURE;

#[cfg(test)]
mod tests;

pub use entry::plan_entry_checks;
pub(crate) use entry::{direct_callees, review_callers_proven};
pub use implication::{Implication, check_implication, run_implication};
pub use lint::{LINTS, Lint};

pub use cvc5::{CVC5_ENV, locate_cvc5};
pub use smt::{
    Answers, RecordedQuery, SOLVER_ENV, SmtBackend, SmtResult, Solver, Z3_ENV, answer_word,
    first_answer, locate_z3, recording, start_recording, stop_recording,
};

/// Configuration controlling how the discharge pass behaves.
#[derive(Debug, Clone)]
pub struct DischargeConfig {
    /// When false, every obligation is forced to `Runtime` — the
    /// pass still collects and reports, but it doesn't try to prove
    /// anything. This is the default for `fastc check` so the
    /// inner-loop feedback stays fast.
    pub enable: bool,
    /// When false, tier 1 (syntactic) is skipped too, so every
    /// obligation keeps its runtime trap. This is `--no-prove`: the
    /// way to measure the full unproven cost.
    pub syntactic: bool,
    /// Per-query wall-clock safety net for the SMT tier, in
    /// milliseconds. It does not decide verdicts ([`Self::smt_rlimit`]
    /// does): when it fires, the obligation is `unknown` with
    /// `timed_out` set, which is reported as a likely machine-load
    /// problem. Default [`DEFAULT_SMT_TIMEOUT_MS`].
    pub smt_budget_ms: u64,
    /// Per-query Z3 resource limit (`(set-option :rlimit N)`): the
    /// deterministic budget that decides whether an obligation is
    /// proven, disproved or `unknown` (#141). Part of every cache key.
    /// Default [`DEFAULT_SMT_RLIMIT`].
    pub smt_rlimit: u64,
    /// The ceiling of adaptive effort (`[verification] prove_rlimit_max`,
    /// `--prove-rlimit-max`): an obligation Z3 answers `unknown` at
    /// [`Self::smt_rlimit`] is retried at [`EFFORT_STEP`] times the limit,
    /// then again, up to this ceiling. `None` is
    /// [`DEFAULT_EFFORT_FACTOR`] times `smt_rlimit`; a value at or below
    /// `smt_rlimit` turns escalation off. Part of every cache key.
    pub smt_rlimit_max: Option<u64>,
    /// Project root for the on-disk caches: per SMT query at
    /// `<root>/.fastc/cache/discharge/` and per function at
    /// `<root>/.fastc/cache/queries/discharge/`. `None` skips caching —
    /// useful for tests that don't want side-effects on disk and
    /// for one-shot `fastc compile <file.fc>` invocations that
    /// don't live inside a project.
    pub cache_root: Option<std::path::PathBuf>,
    /// Run the misleading-contract lints that need Z3 (#182) when the SMT
    /// tier is on. Off by default, so only the commands that report lints
    /// (`fastc prove`, `fastc review`, project builds) pay for them, and
    /// `fastc mutate`'s re-proofs don't. The syntactic lints always run.
    pub lint_smt: bool,
    /// Which SMT solver(s) decide (#90): `[verification] solver`,
    /// `--solver`. Part of every cache key. Default [`Solver::Z3`], or
    /// the mode `FASTC_SOLVER` names ([`Solver::fallback`]).
    pub solver: Solver,
    /// Also prove the prelude's `@verify(V3)` functions and their
    /// specialisations, in place, instead of skipping them as every build
    /// does (since 1.6). Lowering compiles those functions without their
    /// checks ([`crate::prelude::is_proven_by_build`]); fastC's own test
    /// suite sets this to show that is sound. Never set by a user build.
    pub prove_prelude: bool,
}

impl Default for DischargeConfig {
    fn default() -> Self {
        Self {
            enable: false,
            syntactic: true,
            smt_budget_ms: DEFAULT_SMT_TIMEOUT_MS,
            smt_rlimit: DEFAULT_SMT_RLIMIT,
            smt_rlimit_max: None,
            cache_root: None,
            lint_smt: false,
            solver: Solver::fallback(),
            prove_prelude: false,
        }
    }
}

impl DischargeConfig {
    /// The effective ceiling of adaptive effort.
    pub fn rlimit_max(&self) -> u64 {
        effective_rlimit_max(self.smt_rlimit, self.smt_rlimit_max)
    }
}

/// How much more each step of adaptive effort gives Z3: an obligation
/// answered `unknown` at a limit is retried at this many times it.
pub const EFFORT_STEP: u64 = 4;

/// The default ceiling of adaptive effort, as a multiple of the resource
/// limit (`prove_rlimit_max` unset): with the default limit, an
/// obligation is tried at 10, 40 and 160 million units. Natural loop
/// invariants over counters (`count <= pos - start` across a recursive
/// call, #281's h2) need about 10 times the default limit; the steps
/// above it cost an `unknown` that stays unknown about 21 times one
/// query, once: every step is cached.
pub const DEFAULT_EFFORT_FACTOR: u64 = 16;

/// The ceiling of adaptive effort for limit `rlimit` and configured
/// ceiling `max` (`None`: [`DEFAULT_EFFORT_FACTOR`] times `rlimit`).
/// Never below `rlimit`.
pub fn effective_rlimit_max(rlimit: u64, max: Option<u64>) -> u64 {
    let rlimit = rlimit.max(1);
    max.unwrap_or_else(|| rlimit.saturating_mul(DEFAULT_EFFORT_FACTOR))
        .max(rlimit)
}

/// The limits an obligation is tried at: `rlimit`, then [`EFFORT_STEP`]
/// times the previous one, the last capped at `max` (`max >= rlimit`).
pub fn effort_steps(rlimit: u64, max: u64) -> Vec<u64> {
    let mut last = rlimit.max(1);
    let mut steps = vec![last];
    while last < max {
        last = last.saturating_mul(EFFORT_STEP).min(max);
        steps.push(last);
    }
    steps
}

/// Default Z3 resource limit per query (`[verification] prove_rlimit`,
/// `--prove-rlimit`). Calibrated with Z3 5.5.0 on the test corpus, the
/// examples, the showcase and the agent-harness tasks: the costliest
/// query any of them must prove needs about 1.5 million units
/// (`examples/refinements_demo.fc`), the costliest counterexample about
/// 2.4 million, the showcase about 150 thousand, and half of all queries
/// under a few thousand. Spending the whole limit takes Z3
/// roughly 2 to 9 seconds on an idle machine. See "Proof budget" in
/// `documentation/docs/language/contracts.md`.
pub const DEFAULT_SMT_RLIMIT: u64 = 10_000_000;

/// Default wall-clock safety net per query, in milliseconds
/// (`[verification] prove_timeout_ms`, `--prove-timeout-ms`). Far above
/// what [`DEFAULT_SMT_RLIMIT`] takes on an idle machine, so it only fires
/// when the machine is starved or Z3 is wedged.
pub const DEFAULT_SMT_TIMEOUT_MS: u64 = 60_000;

/// Status of a single contract obligation after running the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Statically proven (tier-1 syntactic or tier-2 SMT). The lower
    /// pass should elide the runtime trap for this obligation.
    Proven { tier: Tier },
    /// Couldn't prove — the runtime trap stays in the lowered code.
    /// This is the safe default; a "miss" never weakens the program.
    Runtime { reason: String },
    /// Z3 returned `unknown` (its resource limit was spent), or the
    /// wall-clock safety net fired (`timed_out`). Distinguishable from
    /// `Runtime` for reporting but behaves the same way at lower time
    /// (trap stays in).
    Unknown {
        reason: String,
        /// The wall-clock safety net fired before Z3 answered: a
        /// machine-load symptom rather than a property of the query, so
        /// the verdict is not cached and V3 reports it as such.
        timed_out: bool,
    },
    /// Z3 found inputs that violate the obligation. The runtime trap
    /// stays in; `model` maps each parameter (and `result`) to the
    /// violating value, so an agent can see exactly what breaks.
    Disproved {
        reason: String,
        model: std::collections::BTreeMap<String, String>,
    },
}

/// The start of the reason of an obligation the two solvers disagreed on
/// under `cross-check` (#90). Such an obligation is `unknown`, keeps its
/// runtime check, and fails the build at every level
/// ([`Status::is_disagreement`]).
pub const DISAGREEMENT: &str = "solver disagreement";

/// The start of the reason of an obligation Z3 found a model for while
/// one of its function's `@requires` was left out of the query, because
/// the verifier can't encode it (#386). The model may be an input that
/// precondition excludes, so the obligation is `unknown`, never
/// `disproved`; it keeps its runtime check and, like the disproved
/// obligation it would otherwise be, blocks V3 whatever `allow_unknown`
/// and `allow_runtime_checks` say ([`Status::is_unencoded_assumption`]).
pub const UNENCODED_ASSUMPTION: &str = "not disproved";

pub(crate) const CAST_RANGE: &str = "cast range: ";

impl Status {
    /// Did the solvers disagree on this obligation (#90)?
    pub fn is_disagreement(&self) -> bool {
        matches!(self, Status::Unknown { reason, .. } if reason.starts_with(DISAGREEMENT))
    }

    /// Is this obligation `unknown` because Z3's model ignored a
    /// `@requires` the verifier can't encode (#386)?
    pub fn is_unencoded_assumption(&self) -> bool {
        matches!(self, Status::Unknown { reason, .. } if reason.starts_with(UNENCODED_ASSUMPTION))
    }
}

/// A `@requires` clause the verifier can't encode (#386), so no query
/// assumes it: the function's other goals are checked without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnencodedRequires {
    /// Zero-based index in the function's `@requires` list.
    pub index: usize,
    /// The clause, as fastC source.
    pub clause: String,
    /// Why it can't be encoded.
    pub reason: String,
}

impl UnencodedRequires {
    /// `@requires(p.x > 0) is not modelled (a struct field (`.x`) in a
    /// clause)`: the clause and the first part of the reason.
    pub fn label(&self) -> String {
        let why = self.reason.split(": ").next().unwrap_or(&self.reason);
        format!("@requires({}) is not modelled ({})", self.clause, why)
    }

    fn json(&self) -> String {
        format!(
            "{{\"clause\": \"requires\", \"index\": {}, \"goal\": \"{}\", \"reason\": \"{}\"}}",
            self.index,
            json_escape(&self.clause),
            json_escape(&self.reason)
        )
    }
}

/// The `@requires` of `lw` the verifier can't encode (#386).
fn unencoded_requires(lw: &Lowered<'_>) -> Vec<UnencodedRequires> {
    lw.vir
        .requires
        .iter()
        .zip(&lw.decl.requires)
        .enumerate()
        .filter_map(|(index, (r, clause))| {
            r.as_ref().err().map(|why| UnencodedRequires {
                index,
                clause: crate::fmt::expr_to_source(clause),
                reason: why.clone(),
            })
        })
        .collect()
}

/// The status of an obligation Z3 disproved without the `@requires` in
/// `missing` (#386): `unknown`, naming them.
fn unencoded_status(missing: &[UnencodedRequires]) -> Status {
    let labels: Vec<String> = missing.iter().map(UnencodedRequires::label).collect();
    Status::Unknown {
        reason: format!(
            "{}: Z3 found a model, but {}, so the query left it out and the model may be an \
             input the precondition excludes. The runtime check stays. Restate the clause \
             over what the verifier models (integer and bool parameters, `.len`, fields \
             behind a `ref`) to have it assumed",
            UNENCODED_ASSUMPTION,
            labels.join(", ")
        ),
        timed_out: false,
    }
}

/// Never report an obligation disproved when its query left out one of
/// its function's `@requires` (#386): every goal of a function assumes
/// its `@requires`, except the `@requires` obligations themselves.
/// Applied to the finished lists, so a status restored from a cache is
/// treated the same as a fresh one.
fn qualify_unencoded<'a>(
    obs: impl Iterator<Item = &'a mut ContractObligation>,
    unencoded: &std::collections::BTreeMap<String, Vec<UnencodedRequires>>,
) {
    for ob in obs {
        if ob.kind == ObligationKind::Requires || !matches!(ob.status, Status::Disproved { .. }) {
            continue;
        }
        if let Some(missing) = unencoded.get(&crate::verify::owner(ob)) {
            ob.status = unencoded_status(missing);
            // A precondition derived from the model may be one the
            // function already has, in the clause left out.
            ob.suggestion = None;
        }
    }
}

/// Which tier discharged this obligation. Used in the report so
/// users can see how much work came from cheap syntactic patterns
/// vs the SMT solver vs left for runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Syntactic,
    /// Interval analysis over VIR (#21): no solver involved.
    Interval,
    Smt,
}

impl Tier {
    /// `"syntactic"`, `"interval"` or `"smt"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Syntactic => "syntactic",
            Tier::Interval => "interval",
            Tier::Smt => "smt",
        }
    }
}

/// Which contract clause an obligation came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObligationKind {
    Requires,
    Ensures,
    /// I1 (stage 2.0): a call site re-checking a callee's `@requires`
    /// with the caller's argument substitutions + assumptions.
    /// Distinct from `Requires` so the report can split "did the
    /// caller satisfy the precondition?" from "is this precondition
    /// universally true?".
    CallSite,
    /// `@assert(e);` holds whenever it is reached (#23).
    Assert,
    /// A loop `@invariant` holds when the loop is entered (#23).
    InvariantEntry,
    /// A loop `@invariant` is preserved by every iteration (#23).
    InvariantPreserved,
    /// A value flowing into a refined type satisfies its predicate (#22).
    Refinement,
    /// A signed `+ - *` or negation never overflows (#63). A safety
    /// check, reported apart from the contract obligations.
    Overflow,
    /// A `/` or `%` never divides by zero (#63). A safety check.
    DivByZero,
    /// An index is in bounds (#88). A safety check.
    Bounds,
    /// A shift's count is in range and, for a signed `<<`, its result
    /// fits (#163). A safety check.
    Shift,
    /// A `@decreases` measure is defined and non-negative where it is
    /// compared: at the start of each iteration of its loop, or on entry
    /// to its recursive function (#294). A termination obligation.
    DecreasesBound,
    /// A loop's measure (its `@decreases`, or the gap its condition
    /// gives) gets smaller at every back edge (#294).
    DecreasesStep,
    /// A call around a recursive cycle makes the measure smaller (#294).
    DecreasesCall,
}

impl ObligationKind {
    /// The `clause` string of `discharge.json`: `requires`, `ensures`,
    /// `call_site`, `assert`, `invariant_entry`, `invariant_preserved` or
    /// `refinement`.
    pub fn as_str(self) -> &'static str {
        match self {
            ObligationKind::Requires => "requires",
            ObligationKind::Ensures => "ensures",
            ObligationKind::CallSite => "call_site",
            ObligationKind::Assert => "assert",
            ObligationKind::InvariantEntry => "invariant_entry",
            ObligationKind::InvariantPreserved => "invariant_preserved",
            ObligationKind::Refinement => "refinement",
            ObligationKind::Overflow => "overflow",
            ObligationKind::DivByZero => "div_by_zero",
            ObligationKind::Bounds => "bounds",
            ObligationKind::Shift => "shift",
            ObligationKind::DecreasesBound => "decreases_bound",
            ObligationKind::DecreasesStep => "decreases_step",
            ObligationKind::DecreasesCall => "decreases_call",
        }
    }

    /// Is this a termination obligation (#294)? Those are listed under
    /// `termination` in `discharge.json`; they own no runtime check.
    pub fn is_termination(self) -> bool {
        matches!(
            self,
            ObligationKind::DecreasesBound
                | ObligationKind::DecreasesStep
                | ObligationKind::DecreasesCall
        )
    }

    /// Is this a safety check (overflow, division by zero, bounds, shift) rather
    /// than a contract obligation? Safety checks are listed under
    /// `checks` in `discharge.json` and are never reported as disproved:
    /// an unproven one keeps its runtime check, and at V3 (since 1.6, RFC
    /// 0014) fails the build unless `allow_runtime_checks` is set.
    pub fn is_safety_check(self) -> bool {
        matches!(
            self,
            ObligationKind::Overflow
                | ObligationKind::DivByZero
                | ObligationKind::Bounds
                | ObligationKind::Shift
        )
    }

    /// Is this a loop-invariant obligation? An invariant has one runtime
    /// check, at the loop head, which both of its obligations must prove
    /// before it can go.
    pub fn is_invariant(self) -> bool {
        matches!(
            self,
            ObligationKind::InvariantEntry | ObligationKind::InvariantPreserved
        )
    }
}

/// A single thing the SMT pipeline tries to prove.
#[derive(Debug, Clone)]
pub struct ContractObligation {
    /// Stable identity, `PO-<10 hex>`: a hash of the owning function,
    /// clause kind and canonical clause text. Unaffected by edits
    /// elsewhere in the file or by reordering clauses; see `obligation_id`.
    pub id: String,
    /// Owning function name (mangled module-qualified form).
    pub function: String,
    /// `requires` or `ensures`.
    pub kind: ObligationKind,
    /// Zero-based index inside the owner function's clause list.
    /// `@requires[0]`, `@requires[1]`, … so the lower pass can match
    /// up obligations to specific lowered checks.
    pub index: usize,
    /// The boolean expression that must hold.
    pub expr: Expr,
    /// The function's typed parameter list, captured at discharge
    /// time so the SMT encoder doesn't have to re-derive types.
    pub params: Vec<ObligationParam>,
    /// For `ensures`, the return type so `result` can be encoded.
    /// `None` for `requires` and for `ensures` on `void` returns.
    pub result_type: Option<String>,
    /// Stage-2.1 follow-up (H1): for `@ensures` obligations, the
    /// function's `@requires` clauses are fed to Z3 as assumptions
    /// — the precondition strengthens what we can prove about the
    /// postcondition. Empty for `@requires` obligations.
    pub assumptions: Vec<Expr>,
    /// The verification query built from VIR (`crate::vir`), or why the
    /// clause or its function could not be encoded. For `@ensures` the
    /// query covers every path through the body when VIR models it; when
    /// it doesn't, `result` is left free and a model is inconclusive.
    pub vc: Result<std::sync::Arc<crate::vir::vc::Query>, String>,
    /// I2 (stage 2.0): names of params whose AST type is unsigned
    /// (`u8` / `u16` / `u32` / `u64` / `usize`). The syntactic
    /// discharger uses this to short-circuit `@requires(n >= 0)`
    /// patterns without consulting the SMT tier — unsigned
    /// integers are nonnegative by construction.
    pub unsigned_param_names: Vec<String>,
    /// Result populated by the pipeline.
    pub status: Status,
    /// Values behind a retained check. A loop or abstract model is
    /// evidence about the VC only, not necessarily a reachable input.
    pub runtime_model: std::collections::BTreeMap<String, String>,
    /// For a disproved `@ensures` on a modelled body: a candidate
    /// `@requires` that Z3 confirmed makes the obligation hold, and that
    /// is satisfiable together with the existing `@requires`. It is built
    /// from the weakest precondition: for each return path, "path
    /// condition implies the goal with `result` replaced by the returned
    /// expression", keeping only the paths that need it.
    pub suggestion: Option<Expr>,
    /// Effective verification level of the owning function (the build's
    /// level, raised by `@verify(..)`). Set by `verify::assign_levels`
    /// after discharge; `V2` until then.
    pub level: crate::verify::VerifyLevel,
    /// Where to point a diagnostic: the clause for `requires` / `ensures`,
    /// the call for call-site obligations.
    pub span: crate::ast::Span,
    /// For a safety check (#63, #88): what lowering must find at the
    /// span before it removes the check, `type i32` for an arithmetic
    /// check (the type the operation was verified at) or `len 10` for a
    /// bounds check (the length it was verified against). Any mismatch
    /// keeps the check.
    pub detail: Option<String>,
    /// Callee `@ensures` clauses (callee, clause index) the function's
    /// model assumes after calls (#87). Each holds whenever execution
    /// continues past its call: it is proven, or checked at the callee's
    /// `return`.
    pub assumes: Vec<(String, usize)>,
    /// For a call-site obligation: the callee is a prelude function. The
    /// prelude is never discharged, so its `@requires` are always checked
    /// on entry; an unproven call into it is reported (never dropped,
    /// #169). Since 1.6 (RFC 0014) it blocks V3 like any call site, unless
    /// `allow_runtime_checks` accepts it (a disproved one always blocks).
    /// Set by the compiler driver, which knows the prelude.
    pub prelude_callee: bool,
    /// What each solver answered for this obligation's query (#90), in
    /// the order they ran; empty when no solver ran (another tier proved
    /// it, or the SMT tier is off).
    pub solvers: Answers,
    /// The Z3 resource limit that decided the obligation, when adaptive
    /// effort went above the configured one: proven (or disproved) only at
    /// a higher limit, or still `unknown` at the ceiling. `None` when the
    /// first limit answered, or no solver ran. An expensive obligation is
    /// the one to simplify; see [`ContractObligation::effort_hint`].
    pub effort: Option<Effort>,
}

/// The resource limit that decided an obligation under adaptive effort,
/// and the configured one it started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effort {
    /// The limit of the answer used (the ceiling, when still `unknown`).
    pub rlimit: u64,
    /// The configured limit (`prove_rlimit`).
    pub base: u64,
}

impl Effort {
    /// `Some` when `rlimit` (from [`SmtBackend::try_discharge_full`])
    /// is above `backend`'s configured limit.
    pub(crate) fn above(backend: &SmtBackend, rlimit: u64) -> Option<Effort> {
        (rlimit > backend.rlimit()).then_some(Effort {
            rlimit,
            base: backend.rlimit(),
        })
    }
}

impl ContractObligation {
    pub(crate) fn model_json(&self) -> serde_json::Value {
        serde_json::Value::Object(
            self.runtime_model
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        serde_json::from_str(value).unwrap_or_else(|_| value.clone().into()),
                    )
                })
                .collect(),
        )
    }

    /// For an obligation that needed more than the configured resource
    /// limit (`base`): what makes it cheaper, naming the obligation. An
    /// agent that sees it can restate the clause instead of retrying.
    pub fn effort_hint(&self) -> Option<String> {
        let Effort {
            rlimit: effort,
            base,
        } = self.effort?;
        let factor = effort / base.max(1);
        let what = format!("{}[{}] in {}", kind_label(self), self.index, self.function);
        let how = match self.kind {
            ObligationKind::InvariantPreserved | ObligationKind::InvariantEntry => {
                "state each @invariant against values the loop body changes in the same \
                 step (e.g. `count <= pos`, carrying a running count into recursive calls \
                 instead of `count <= pos - start`), add the bounds it relies on \
                 (`start <= pos`, `pos <= end`) as @invariants of their own, and split \
                 conjunctions into separate @invariant clauses"
            }
            ObligationKind::Ensures => {
                "split the @ensures into separate clauses, give each loop an @invariant \
                 that states the clause for the values computed so far, or move part of \
                 the computation into a helper with its own @ensures"
            }
            _ => {
                "add the fact it needs as an @invariant of the enclosing loop or an \
                 @requires of the function, or compute the value in smaller steps"
            }
        };
        Some(if matches!(self.status, Status::Proven { .. }) {
            format!(
                "expensive: {} was proven only at {}x the resource limit (rlimit {}). It \
                 passes; to make it cheaper to re-prove after an edit, {}.",
                what, factor, effort, how
            )
        } else {
            format!(
                "expensive: Z3 gave no answer on {} even at {}x the resource limit (rlimit \
                 {}, the ceiling `prove_rlimit_max`). Raising the limit further rarely \
                 helps; instead {}.",
                what, factor, effort, how
            )
        })
    }

    /// Does the clause's runtime check stay in the emitted C? `None` for
    /// call-site obligations, which own no check of their own (the
    /// callee's `@requires` check guards them).
    ///
    /// A refinement flow is checked at every level, V0 included (other
    /// functions' proofs rely on it). For a loop invariant this considers
    /// only this obligation; [`DischargeReport::keeps_check`] also asks
    /// its partner.
    pub fn keeps_runtime_check(&self) -> Option<bool> {
        let proven = matches!(self.status, Status::Proven { .. });
        match self.kind {
            ObligationKind::CallSite
            | ObligationKind::DecreasesBound
            | ObligationKind::DecreasesStep
            | ObligationKind::DecreasesCall => None,
            ObligationKind::Refinement
            | ObligationKind::Overflow
            | ObligationKind::DivByZero
            | ObligationKind::Bounds
            | ObligationKind::Shift => Some(!(self.level.elides_proven() && proven)),
            _ => Some(self.level.checks_contracts() && !(self.level.elides_proven() && proven)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ObligationParam {
    pub name: String,
    /// Coarse type label — "i32" / "i64" / "bool" / "ptr" / "unknown".
    /// SMT encoding maps these to Z3 sorts. Unknown types disqualify
    /// the obligation from the SMT tier (it falls to runtime).
    pub type_label: String,
}

/// Top-level discharge result for a whole compilation unit.
#[derive(Debug, Clone, Default)]
pub struct DischargeReport {
    pub stack: crate::stack::Report,
    pub obligations: Vec<ContractObligation>,
    /// Safety-check obligations (#63, #88): signed overflow, division by
    /// zero and bounds checks the verifier tried to prove, so lowering
    /// can emit plain arithmetic or indexing. Kept apart from
    /// `obligations` so they never change contract counts; since 1.6 the
    /// V3 gate reads both (RFC 0014).
    pub checks: Vec<ContractObligation>,
    /// `@requires` clauses `(function, index)` whose entry check is
    /// removed because every call site in the program proves them and the
    /// function can't be entered any other way (#87); see
    /// [`plan_entry_checks`].
    pub entry_checks_removed: std::collections::BTreeSet<(String, usize)>,
    /// Contracts that verify but say less than they appear to (#182):
    /// warnings, which never change a verdict.
    pub lints: Vec<Lint>,
    /// Every `@example` of the functions discharged, checked against
    /// their contracts (#180).
    pub examples: Vec<crate::examples::ExampleResult>,
    /// Every function's allocation verdict (#295): whether it allocates,
    /// and whether its `@alloc(..)` claim holds. Set by the compiler
    /// driver from the monomorphised program; empty from the bare
    /// discharge entry points.
    pub alloc: Vec<crate::alloc_check::FnAlloc>,
    /// Termination obligations (#294): every loop's measure, and every
    /// call around a recursive cycle. Kept apart from `obligations`, like
    /// `checks`, so they never change contract counts; the V3 gate
    /// requires the ones a `@decreases` states.
    pub termination: Vec<ContractObligation>,
    /// Every function's termination verdict (#294), user functions and
    /// library ones, in program order.
    pub terminates: Vec<crate::termination::FnTermination>,
    /// The verdict on every `@panics(never)` function (#179). Filled in by
    /// the compiler driver after lowering ([`crate::panics::analyze`]),
    /// which needs the generated C; empty until then.
    pub panics: Vec<crate::panics::FnPanics>,
    /// Functions whose body VIR does not model, with why (those marked
    /// `@panics(never)`, #179, and those at V2 and V3, RFC 0014): their
    /// trap sites can't be enumerated, so none of their safety checks is
    /// reported.
    pub unmodelled: std::collections::BTreeMap<String, String>,
    /// Where the program leaves the guarantees (#178): its `extern`
    /// functions, `unsafe` code and call graph, for the assumptions
    /// ledger ([`crate::assumptions`], #183). Set by the compiler driver
    /// from the parsed program, modules included; empty from the bare
    /// discharge entry points.
    pub trust: crate::trust_surface::TrustSurface,
    /// The solver setup (#90), when a mode other than plain `z3` decided
    /// the SMT tier: reported as the JSON's `"solver"` object, with
    /// every obligation's `"solvers"` answers. `None` for the default, so
    /// a default report is unchanged.
    pub solver: Option<SolverReport>,
    /// V3 functions whose generated C still traps although no unproven
    /// obligation explains it (RFC 0014, since 1.6). Filled in by the
    /// compiler driver after lowering ([`crate::verify::residual_traps`]).
    pub residual: Vec<crate::verify::ResidualTrap>,
    /// Functions marked `@stub` (#268), by mangled name: unfinished
    /// implementations. Their `@panics(never)` claims are deferred (see
    /// [`crate::panics`]), and a build at V3 or a release build fails
    /// while any is left ([`crate::verify::stub_gate`]).
    pub stubs: std::collections::BTreeMap<String, StubFn>,
    /// Prelude functions proven when fastC is built (RFC 0021,
    /// [`crate::prelude::is_proven_by_build`]), by mangled name: their
    /// `@ensures` hold by proof, though their obligations are not in this
    /// report. Set by the compiler driver.
    pub proven_by_build: std::collections::BTreeSet<String>,
    /// The `@requires` clauses the verifier can't encode (#386), by
    /// mangled function name: the function's goals were checked without
    /// them. Listed on each of its unproven obligations as
    /// `unencoded_assumptions`.
    pub unencoded_requires: std::collections::BTreeMap<String, Vec<UnencodedRequires>>,
    /// Functions that implement a spec (`@implements`), by mangled name:
    /// their `@requires` / `@ensures` / `@panics(never)` are the spec's,
    /// which an implementation can't weaken or extend with a `@requires`,
    /// so the help on their failures suggests fixing the body or reporting
    /// to the spec's owner ([`crate::verify::suggestion`]).
    pub spec_bound: std::collections::BTreeSet<String>,
    /// The run proved prelude functions too ([`DischargeConfig::prove_prelude`]):
    /// their obligations are in this report, and their `@panics(never)`
    /// claims are checked like a user function's.
    pub prelude_proved: bool,
}

/// Which solvers decided a report's SMT verdicts (#90).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolverReport {
    /// The mode.
    pub mode: Solver,
    /// The first line of `z3 --version`, when the mode runs Z3.
    pub z3: Option<String>,
    /// The first line of `cvc5 --version`, when the mode runs cvc5.
    pub cvc5: Option<String>,
    /// Z3's resource limit per query.
    pub rlimit: u64,
    /// cvc5's resource limit per query ([`cvc5::rlimit_for`]), when the
    /// mode runs cvc5.
    pub cvc5_rlimit: Option<u64>,
}

impl SolverReport {
    /// The setup of `backend`.
    pub fn of(backend: &SmtBackend) -> Self {
        let mode = backend.solver();
        SolverReport {
            mode,
            z3: mode.uses_z3().then(|| backend.version()).flatten(),
            cvc5: mode.uses_cvc5().then(|| backend.cvc5_version()).flatten(),
            rlimit: backend.rlimit(),
            cvc5_rlimit: mode.uses_cvc5().then(|| cvc5::rlimit_for(backend.rlimit())),
        }
    }

    /// The JSON object.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode.as_str(),
            "z3": self.z3,
            "cvc5": self.cvc5,
            "rlimit": self.rlimit,
            "cvc5_rlimit": self.cvc5_rlimit,
        })
    }
}

/// A function marked `@stub` (#268).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StubFn {
    /// The declaration's span.
    pub span: crate::ast::Span,
    /// The level it is verified at (the build's, raised by `@verify`).
    pub level: crate::verify::VerifyLevel,
}

impl DischargeReport {
    /// Obligations and safety checks the solvers disagreed on (#90).
    /// Each fails the build at every level.
    pub fn disagreements(&self) -> Vec<&ContractObligation> {
        self.obligations
            .iter()
            .chain(self.checks.iter())
            .filter(|o| o.status.is_disagreement())
            .collect()
    }

    pub fn proven_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| matches!(o.status, Status::Proven { .. }))
            .count()
    }

    pub fn removed_entry_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| {
                o.kind == ObligationKind::Requires && self.entry_check_removed(&o.function, o.index)
            })
            .count()
    }

    pub fn runtime_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| {
                matches!(o.status, Status::Runtime { .. })
                    && !(o.kind == ObligationKind::Requires
                        && self.entry_check_removed(&o.function, o.index))
            })
            .count()
    }

    pub fn disproved_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| matches!(o.status, Status::Disproved { .. }))
            .count()
    }

    pub fn unknown_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| matches!(o.status, Status::Unknown { .. }))
            .count()
    }

    /// Obligations left `unknown` because the wall-clock safety net fired
    /// (a machine-load symptom, see `smt`), as opposed to a spent
    /// resource limit.
    pub fn timed_out_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| {
                matches!(
                    o.status,
                    Status::Unknown {
                        timed_out: true,
                        ..
                    }
                )
            })
            .count()
    }

    /// Proven obligations by tier: `[syntactic, interval, smt]`.
    pub fn tier_counts(&self) -> [usize; 3] {
        let mut out = [0; 3];
        for o in &self.obligations {
            if let Status::Proven { tier } = o.status {
                out[tier as usize] += 1;
            }
        }
        out
    }

    /// Is the obligation of `kind` at `span` in `function` proven? Only
    /// when exactly one obligation has that key, so a span shared by two
    /// points (synthetic code) never lets one proof remove both checks.
    pub fn is_proven_at(
        &self,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> bool {
        if span.start >= span.end {
            return false;
        }
        let mut found = self
            .obligations
            .iter()
            .filter(|o| o.function == function && o.kind == kind && &o.span == span);
        match (found.next(), found.next()) {
            (Some(o), None) => matches!(o.status, Status::Proven { .. }),
            (Some(o), Some(_)) if crate::fault::active("elim-duplicate-span") => {
                matches!(o.status, Status::Proven { .. })
            }
            _ => false,
        }
    }

    /// Does `ob`'s runtime check stay in? Like
    /// [`ContractObligation::keeps_runtime_check`], but a loop invariant's
    /// one check stays unless both its entry and its preservation are
    /// proven.
    pub fn keeps_check(&self, ob: &ContractObligation) -> Option<bool> {
        if ob.kind == ObligationKind::Requires && self.entry_check_removed(&ob.function, ob.index) {
            return Some(false);
        }
        let own = ob.keeps_runtime_check()?;
        if !ob.kind.is_invariant() || own {
            return Some(own);
        }
        let partner = match ob.kind {
            ObligationKind::InvariantEntry => ObligationKind::InvariantPreserved,
            _ => ObligationKind::InvariantEntry,
        };
        Some(!self.is_proven_at(&ob.function, partner, &ob.span))
    }

    /// Is the entry check of `function`'s `@requires[index]` removed
    /// because every call site proves it (#87)?
    /// The `@requires` of `ob`'s function its query left out because the
    /// verifier can't encode them (#386). Empty for a `@requires`
    /// obligation, which assumes none.
    pub fn unencoded_for(&self, ob: &ContractObligation) -> &[UnencodedRequires] {
        if ob.kind == ObligationKind::Requires {
            return &[];
        }
        self.unencoded_requires
            .get(&crate::verify::owner(ob))
            .map_or(&[], Vec::as_slice)
    }

    /// `, "unencoded_assumptions": [..]` for an unproven obligation whose
    /// query left out a `@requires` (#386), else nothing.
    fn unencoded_json(&self, ob: &ContractObligation) -> String {
        let missing = self.unencoded_for(ob);
        if missing.is_empty() || matches!(ob.status, Status::Proven { .. }) {
            return String::new();
        }
        let items: Vec<String> = missing.iter().map(UnencodedRequires::json).collect();
        format!(", \"unencoded_assumptions\": [{}]", items.join(", "))
    }

    pub fn entry_check_removed(&self, function: &str, index: usize) -> bool {
        self.entry_checks_removed
            .contains(&(function.to_string(), index))
    }

    /// Is the call-site obligation of `callee`'s (mangled) `@requires[index]`
    /// at `span` in `caller` proven, soundly enough to remove the callee's
    /// entry check (#87)?
    pub fn call_site_proven(
        &self,
        caller: &str,
        span: &crate::ast::Span,
        callee: &str,
        index: usize,
    ) -> bool {
        self.obligations.iter().any(|o| {
            o.kind == ObligationKind::CallSite
                && &o.span == span
                && o.index == index
                && crate::verify::owner(o) == caller
                && o.function
                    .rsplit_once("->")
                    .is_some_and(|(_, c)| c.replace("::", "__") == callee)
                && o.level.elides_proven()
                && entry::removal_grade(o)
        })
    }

    /// The proven safety check of `kind` at `span` in `function`, when
    /// exactly one check has that key (#63, #88). Lowering removes the
    /// runtime check only if its own view of the operation matches the
    /// check's [`ContractObligation::detail`].
    pub fn proven_check(
        &self,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> Option<&ContractObligation> {
        if span.start >= span.end {
            return None;
        }
        let mut found = self
            .checks
            .iter()
            .filter(|o| o.function == function && o.kind == kind && &o.span == span);
        match (found.next(), found.next()) {
            (Some(o), None) if matches!(o.status, Status::Proven { .. }) => Some(o),
            _ => None,
        }
    }

    /// Safety checks removed (proven at a level that removes proven
    /// checks) and kept.
    pub fn check_counts(&self) -> (usize, usize) {
        let removed = self
            .checks
            .iter()
            .filter(|o| o.keeps_runtime_check() == Some(false))
            .count();
        (removed, self.checks.len() - removed)
    }

    /// Was a given obligation discharged statically? The lower pass
    /// consults this to decide whether to emit the runtime trap.
    pub fn is_proven(&self, function: &str, kind: ObligationKind, index: usize) -> bool {
        self.obligations.iter().any(|o| {
            o.function == function
                && o.kind == kind
                && o.index == index
                && matches!(o.status, Status::Proven { .. })
        })
    }

    /// Serialize to the canonical JSON shape consumed by CI / agent
    /// tooling. Mirrors the format documented in docs/contracts.md:
    /// per-obligation entries plus aggregate counts.
    pub fn to_json(&self) -> String {
        let mut s = String::new();
        s.push_str("{\n");
        s.push_str(&format!("  \"proven\": {},\n", self.proven_count()));
        s.push_str(&format!("  \"runtime\": {},\n", self.runtime_count()));
        s.push_str(&format!("  \"unknown\": {},\n", self.unknown_count()));
        s.push_str(&format!("  \"disproved\": {},\n", self.disproved_count()));
        // The solver setup (#90), only outside the default, so a default
        // report is unchanged.
        if let Some(solver) = &self.solver {
            s.push_str(&format!("  \"solver\": {},\n", solver.to_json()));
        }
        let [syn, int, smt] = self.tier_counts();
        s.push_str(&format!(
            "  \"tiers\": {{\"syntactic\": {}, \"interval\": {}, \"smt\": {}}},\n",
            syn, int, smt
        ));
        let (removed, kept) = self.check_counts();
        s.push_str(&format!(
            "  \"safety_checks\": {{\"removed\": {}, \"kept\": {}}},\n",
            removed, kept
        ));
        s.push_str("  \"obligations\": [\n");
        // Per-obligation lookups through an index: a linear scan each
        // made this quadratic in the size of the report (#231).
        let index = ReportIndex::new(self);
        for (i, o) in self.obligations.iter().enumerate() {
            let (status, tier, reason) = match &o.status {
                Status::Proven { tier } => ("proven", tier.as_str(), String::new()),
                Status::Runtime { reason } => ("runtime", "", json_escape(reason)),
                Status::Unknown { reason, .. } => ("unknown", "", json_escape(reason)),
                Status::Disproved { reason, .. } => ("disproved", "", json_escape(reason)),
            };
            s.push_str("    {");
            s.push_str(&format!("\"id\": \"{}\", ", o.id));
            s.push_str(&format!("\"function\": \"{}\"", json_escape(&o.function)));
            s.push_str(&format!(", \"clause\": \"{}\"", o.kind.as_str()));
            s.push_str(&format!(", \"index\": {}", o.index));
            s.push_str(&format!(", \"status\": \"{}\"", status));
            s.push_str(&format!(", \"level\": \"{}\"", o.level));
            s.push_str(&format!(
                ", \"display_function\": \"{}\"",
                json_escape(&crate::prove::display_name(&o.function))
            ));
            if let Some(kept) = index.keeps_check(self, o) {
                s.push_str(&format!(", \"runtime_check\": {}", kept));
            }
            if o.kind == ObligationKind::Requires && self.entry_check_removed(&o.function, o.index)
            {
                s.push_str(", \"proven_at_call_sites\": true");
            }
            if o.prelude_callee {
                s.push_str(", \"prelude_callee\": true");
            }
            if !o.assumes.is_empty() {
                let items: Vec<String> = o
                    .assumes
                    .iter()
                    .map(|(callee, idx)| {
                        format!(
                            "{{\"callee\": \"{}\", \"ensures\": {}, \"holds_by\": \"{}\"}}",
                            json_escape(callee),
                            idx,
                            index.ensures_holds_by(self, callee, *idx)
                        )
                    })
                    .collect();
                s.push_str(&format!(", \"assumes\": [{}]", items.join(", ")));
            }
            if !tier.is_empty() {
                s.push_str(&format!(", \"tier\": \"{}\"", tier));
            }
            if let Status::Unknown {
                timed_out: true, ..
            } = o.status
            {
                s.push_str(", \"timed_out\": true");
            }
            s.push_str(&format!(
                ", \"goal\": \"{}\"",
                json_escape(&crate::fmt::expr_to_source(&o.expr))
            ));
            if !reason.is_empty() {
                s.push_str(&format!(", \"reason\": \"{}\"", reason));
            }
            s.push_str(&self.unencoded_json(o));
            if let Some(effort) = o.effort {
                s.push_str(&format!(
                    ", \"effort\": {{\"rlimit\": {}, \"base\": {}}}",
                    effort.rlimit, effort.base
                ));
                if let Some(hint) = o.effort_hint() {
                    s.push_str(&format!(", \"expensive\": \"{}\"", json_escape(&hint)));
                }
            }
            if let Some(sugg) = &o.suggestion {
                s.push_str(&format!(
                    ", \"suggestion\": {{\"requires\": \"{}\"}}",
                    json_escape(&crate::fmt::expr_to_source(sugg))
                ));
            }
            if let Status::Disproved { model, .. } = &o.status {
                let fields: Vec<String> = model
                    .iter()
                    .map(|(k, v)| format!("\"{}\": {}", json_escape(k), v))
                    .collect();
                s.push_str(&format!(", \"counterexample\": {{{}}}", fields.join(", ")));
            }
            if !o.runtime_model.is_empty() {
                s.push_str(&format!(", \"solver_model\": {}", o.model_json()));
            }
            if self.solver.is_some() && !o.solvers.is_empty() {
                s.push_str(&format!(", \"solvers\": {}", answers_json(&o.solvers)));
            }
            s.push('}');
            if i + 1 < self.obligations.len() {
                s.push(',');
            }
            s.push('\n');
        }
        s.push_str("  ],\n");
        s.push_str("  \"checks\": [\n");
        for (i, o) in self.checks.iter().enumerate() {
            let (status, tier) = match &o.status {
                Status::Proven { tier } => ("proven", tier.as_str()),
                Status::Runtime { .. } => ("runtime", ""),
                Status::Unknown { .. } => ("unknown", ""),
                Status::Disproved { .. } => ("runtime", ""),
            };
            s.push_str(&format!(
                "    {{\"id\": \"{}\", \"function\": \"{}\", \"kind\": \"{}\", \"status\": \"{}\"",
                o.id,
                json_escape(&o.function),
                o.kind.as_str(),
                status
            ));
            if !tier.is_empty() {
                s.push_str(&format!(", \"tier\": \"{}\"", tier));
            }
            s.push_str(&format!(
                ", \"check_removed\": {}, \"level\": \"{}\", \"goal\": \"{}\"",
                o.keeps_runtime_check() == Some(false),
                o.level,
                json_escape(&crate::fmt::expr_to_source(&o.expr))
            ));
            if !o.runtime_model.is_empty() {
                s.push_str(&format!(", \"solver_model\": {}", o.model_json()));
            }
            if self.solver.is_some() && !o.solvers.is_empty() {
                s.push_str(&format!(", \"solvers\": {}", answers_json(&o.solvers)));
            }
            s.push_str(&format!(
                ", \"display_function\": \"{}\"",
                json_escape(&crate::prove::display_name(&o.function))
            ));
            if let Status::Unknown { reason, .. } | Status::Runtime { reason } = &o.status {
                s.push_str(&format!(
                    ", \"help\": \"{}\"",
                    json_escape(&crate::verify::suggestion(
                        o,
                        true,
                        crate::verify::is_spec_bound(self, o)
                    ))
                ));
                s.push_str(&format!(", \"reason\": \"{}\"", json_escape(reason)));
            }
            s.push_str(&self.unencoded_json(o));
            s.push('}');
            if i + 1 < self.checks.len() {
                s.push(',');
            }
            s.push('\n');
        }
        s.push_str("  ]");
        // Misleading-contract lints (#182), only when there are any, so
        // the report of a file without them is unchanged.
        if !self.lints.is_empty() {
            s.push_str(",\n  \"lints\": [\n");
            let items: Vec<String> = self
                .lints
                .iter()
                .map(|l| format!("    {}", l.json()))
                .collect();
            s.push_str(&items.join(",\n"));
            s.push_str("\n  ]");
        }
        if !self.stack.is_empty() {
            s.push_str(",\n  \"stack\": ");
            s.push_str(&serde_json::to_string(&self.stack).unwrap());
        }
        // `@panics(never)` verdicts (#179) and `@example` results (#180),
        // likewise only when there are any.
        // Allocation claims (#295), only when a user function makes one.
        if crate::alloc_check::claimed(&self.alloc) {
            let text = serde_json::to_string_pretty(&crate::alloc_check::to_json(&self.alloc))
                .unwrap_or_default()
                .replace('\n', "\n  ");
            s.push_str(&format!(",\n  \"alloc\": {}", text));
        }
        // Termination (#294), only when a user function has a loop, is
        // recursive or claims `@terminates`, so other reports are
        // unchanged.
        if !self.termination.is_empty()
            || crate::termination::reported(&self.terminates)
                .next()
                .is_some()
        {
            let t = crate::termination::to_json(&self.termination, &self.terminates);
            let text = serde_json::to_string_pretty(&t)
                .unwrap_or_default()
                .replace('\n', "\n  ");
            s.push_str(&format!(",\n  \"termination\": {}", text));
        }
        for (key, items) in [
            (
                "panics",
                self.panics
                    .iter()
                    .map(|p| p.to_json())
                    .collect::<Vec<serde_json::Value>>(),
            ),
            (
                "examples",
                self.examples.iter().map(|e| e.to_json()).collect(),
            ),
        ] {
            if items.is_empty() {
                continue;
            }
            let lines: Vec<String> = items
                .iter()
                .map(|v| format!("    {}", serde_json::to_string(v).unwrap_or_default()))
                .collect();
            s.push_str(&format!(",\n  \"{}\": [\n", key));
            s.push_str(&lines.join(",\n"));
            s.push_str("\n  ]");
        }
        s.push_str("\n}\n");
        s
    }

    /// Why the callee's `@ensures[index]` holds after a call: `"proof"`
    /// when it is proven and its check removed, else `"runtime_check"`
    /// (the check at the callee's `return` stays in).
    pub fn ensures_holds_by(&self, callee: &str, index: usize) -> &'static str {
        if self.proven_by_build.contains(callee) {
            return "proof";
        }
        let proven = self.obligations.iter().any(|o| {
            o.kind == ObligationKind::Ensures
                && o.function == callee
                && o.index == index
                && self.keeps_check(o) == Some(false)
        });
        if proven { "proof" } else { "runtime_check" }
    }
}

/// The lookups lowering and the JSON report make per obligation or
/// check site, indexed by function, so they cost the size of one
/// function's obligations rather than the whole report's: without it,
/// both are quadratic in program size (#231). Built from a report and
/// used with that same report; each method answers exactly as the
/// [`DischargeReport`] method of the same name.
#[derive(Debug, Clone, Default)]
pub struct ReportIndex {
    /// Positions in `obligations`, ascending, by (function, kind).
    obligations: HashMap<(String, ObligationKind), Vec<usize>>,
    /// Positions in `checks`, ascending, by (function, kind).
    checks: HashMap<(String, ObligationKind), Vec<usize>>,
    /// Positions of call-site obligations, ascending, by owner (caller).
    call_sites: HashMap<String, Vec<usize>>,
    /// `entry_checks_removed`, ascending, by function.
    entries_removed: HashMap<String, Vec<usize>>,
    /// Positions of every obligation (`false`) and check (`true`) a
    /// function's lowering reads, by that function: its own obligations
    /// and checks, and the call sites in its body.
    owned: HashMap<String, Vec<(bool, usize)>>,
}

impl ReportIndex {
    /// Index `report`.
    pub fn new(report: &DischargeReport) -> Self {
        let by_fn = |obs: &[ContractObligation]| {
            let mut out: HashMap<(String, ObligationKind), Vec<usize>> = HashMap::new();
            for (i, o) in obs.iter().enumerate() {
                out.entry((o.function.clone(), o.kind)).or_default().push(i);
            }
            out
        };
        let mut call_sites: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, o) in report.obligations.iter().enumerate() {
            if o.kind == ObligationKind::CallSite {
                call_sites
                    .entry(crate::verify::owner(o))
                    .or_default()
                    .push(i);
            }
        }
        let mut entries_removed: HashMap<String, Vec<usize>> = HashMap::new();
        for (f, idx) in &report.entry_checks_removed {
            entries_removed.entry(f.clone()).or_default().push(*idx);
        }
        let mut owned: HashMap<String, Vec<(bool, usize)>> = HashMap::new();
        for (i, o) in report.obligations.iter().enumerate() {
            owned
                .entry(crate::verify::owner(o))
                .or_default()
                .push((false, i));
        }
        for (i, o) in report.checks.iter().enumerate() {
            owned.entry(o.function.clone()).or_default().push((true, i));
        }
        ReportIndex {
            obligations: by_fn(&report.obligations),
            checks: by_fn(&report.checks),
            call_sites,
            entries_removed,
            owned,
        }
    }

    /// The obligations of `function` and `kind` in `list`, in order.
    fn of<'i, 'a>(
        index: &'i HashMap<(String, ObligationKind), Vec<usize>>,
        list: &'a [ContractObligation],
        function: &str,
        kind: ObligationKind,
    ) -> impl Iterator<Item = &'a ContractObligation> + use<'i, 'a> {
        index
            .get(&(function.to_string(), kind))
            .into_iter()
            .flatten()
            .map(move |&i| &list[i])
    }

    /// See [`DischargeReport::is_proven_at`].
    pub fn is_proven_at(
        &self,
        report: &DischargeReport,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> bool {
        if span.start >= span.end {
            return false;
        }
        let mut found = Self::of(&self.obligations, &report.obligations, function, kind)
            .filter(|o| &o.span == span);
        match (found.next(), found.next()) {
            (Some(o), None) => matches!(o.status, Status::Proven { .. }),
            (Some(o), Some(_)) if crate::fault::active("elim-duplicate-span") => {
                matches!(o.status, Status::Proven { .. })
            }
            _ => false,
        }
    }

    /// See [`DischargeReport::keeps_check`].
    pub fn keeps_check(&self, report: &DischargeReport, ob: &ContractObligation) -> Option<bool> {
        if ob.kind == ObligationKind::Requires && report.entry_check_removed(&ob.function, ob.index)
        {
            return Some(false);
        }
        let own = ob.keeps_runtime_check()?;
        if !ob.kind.is_invariant() || own {
            return Some(own);
        }
        let partner = match ob.kind {
            ObligationKind::InvariantEntry => ObligationKind::InvariantPreserved,
            _ => ObligationKind::InvariantEntry,
        };
        Some(!self.is_proven_at(report, &ob.function, partner, &ob.span))
    }

    /// See [`DischargeReport::ensures_holds_by`].
    pub fn ensures_holds_by(
        &self,
        report: &DischargeReport,
        callee: &str,
        index: usize,
    ) -> &'static str {
        if report.proven_by_build.contains(callee) {
            return "proof";
        }
        let proven = Self::of(
            &self.obligations,
            &report.obligations,
            callee,
            ObligationKind::Ensures,
        )
        .any(|o| o.index == index && self.keeps_check(report, o) == Some(false));
        if proven { "proof" } else { "runtime_check" }
    }

    /// The ID of the first obligation of `kind` at `span` in `function`.
    pub fn obligation_id_at(
        &self,
        report: &DischargeReport,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> Option<String> {
        Self::of(&self.obligations, &report.obligations, function, kind)
            .find(|o| &o.span == span)
            .map(|o| o.id.clone())
    }

    /// See [`DischargeReport::proven_check`].
    pub fn proven_check<'a>(
        &self,
        report: &'a DischargeReport,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> Option<&'a ContractObligation> {
        if span.start >= span.end {
            return None;
        }
        let mut found =
            Self::of(&self.checks, &report.checks, function, kind).filter(|o| &o.span == span);
        match (found.next(), found.next()) {
            (Some(o), None) if matches!(o.status, Status::Proven { .. }) => Some(o),
            _ => None,
        }
    }

    /// See [`DischargeReport::call_site_proven`].
    pub fn call_site_proven(
        &self,
        report: &DischargeReport,
        caller: &str,
        span: &crate::ast::Span,
        callee: &str,
        index: usize,
    ) -> bool {
        self.call_sites
            .get(caller)
            .into_iter()
            .flatten()
            .map(|&i| &report.obligations[i])
            .any(|o| {
                &o.span == span
                    && o.index == index
                    && o.function
                        .rsplit_once("->")
                        .is_some_and(|(_, c)| c.replace("::", "__") == callee)
                    && o.level.elides_proven()
                    && entry::removal_grade(o)
            })
    }

    /// See [`DischargeReport::is_proven`].
    pub fn is_proven(
        &self,
        report: &DischargeReport,
        function: &str,
        kind: ObligationKind,
        index: usize,
    ) -> bool {
        Self::of(&self.obligations, &report.obligations, function, kind)
            .any(|o| o.index == index && matches!(o.status, Status::Proven { .. }))
    }

    /// The `@requires` indices of `function` whose entry check is removed
    /// (#87), ascending: the `entry_checks_removed` entries for it.
    pub fn entry_checks_removed_of(&self, function: &str) -> &[usize] {
        self.entries_removed
            .get(function)
            .map_or(&[], |v| v.as_slice())
    }
}

/// A [`DischargeReport`] that owns its [`ReportIndex`], for lowering.
/// Everything else is the report's, through `Deref`.
#[derive(Debug, Clone, Default)]
pub struct IndexedReport {
    report: DischargeReport,
    index: ReportIndex,
}

impl std::ops::Deref for IndexedReport {
    type Target = DischargeReport;
    fn deref(&self) -> &DischargeReport {
        &self.report
    }
}

impl IndexedReport {
    /// Index `report`.
    pub fn new(report: DischargeReport) -> Self {
        let index = ReportIndex::new(&report);
        IndexedReport { report, index }
    }

    /// See [`DischargeReport::is_proven_at`].
    pub fn is_proven_at(
        &self,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> bool {
        self.index.is_proven_at(&self.report, function, kind, span)
    }

    /// The report, without its index.
    pub fn into_report(self) -> DischargeReport {
        self.report
    }

    /// Every obligation and check whose verdict lowering `function` reads,
    /// in report order: its own, and the call sites in its body.
    pub fn owned_by(&self, function: &str) -> impl Iterator<Item = &ContractObligation> {
        self.index
            .owned
            .get(function)
            .into_iter()
            .flatten()
            .map(|&(check, i)| {
                if check {
                    &self.report.checks[i]
                } else {
                    &self.report.obligations[i]
                }
            })
    }

    /// The ID of the first obligation of `kind` at `span` in `function`.
    pub fn obligation_id_at(
        &self,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> Option<String> {
        self.index
            .obligation_id_at(&self.report, function, kind, span)
    }

    /// See [`DischargeReport::proven_check`].
    pub fn proven_check(
        &self,
        function: &str,
        kind: ObligationKind,
        span: &crate::ast::Span,
    ) -> Option<&ContractObligation> {
        self.index.proven_check(&self.report, function, kind, span)
    }

    /// See [`DischargeReport::call_site_proven`].
    pub fn call_site_proven(
        &self,
        caller: &str,
        span: &crate::ast::Span,
        callee: &str,
        index: usize,
    ) -> bool {
        self.index
            .call_site_proven(&self.report, caller, span, callee, index)
    }

    /// See [`DischargeReport::is_proven`].
    pub fn is_proven(&self, function: &str, kind: ObligationKind, index: usize) -> bool {
        self.index.is_proven(&self.report, function, kind, index)
    }

    /// See [`ReportIndex::entry_checks_removed_of`].
    pub fn entry_checks_removed_of(&self, function: &str) -> &[usize] {
        self.index.entry_checks_removed_of(function)
    }
}

/// Stable obligation ID: `PO-` + the first 10 hex digits of
/// sha256(function, clause kind, canonical clause text). Positional
/// `index` is deliberately excluded, so reordering clauses or editing
/// unrelated code keeps every ID.
pub fn obligation_id(function: &str, kind: ObligationKind, expr: &Expr) -> String {
    let kind = kind.as_str();
    let key = format!(
        "{}\u{0}{}\u{0}{}",
        function,
        kind,
        crate::fmt::expr_to_source(expr)
    );
    let digest = crate::db::sha256(key.as_bytes());
    let hex: String = digest
        .iter()
        .take(5)
        .map(|b| format!("{:02x}", b))
        .collect();
    format!("PO-{}", hex)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Run the discharge pass against an entire compilation unit and
/// return a fully-populated `DischargeReport`. `cfg.enable` controls
/// whether the SMT tier runs at all; tier-1 syntactic discharge runs
/// unconditionally because it's cheap and there's no failure mode
/// to surface. Obligations are reported at the default level, V2; see
/// [`discharge_file_at`].
pub fn discharge_file(file: &File, cfg: &DischargeConfig) -> DischargeReport {
    discharge_file_typed_at(file, None, cfg, crate::verify::VerifyLevel::default())
}

/// [`discharge_file`] with the typechecker's expression types, which the
/// SMT tier needs: without them only the syntactic tier can prove
/// anything.
pub fn discharge_file_typed(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    cfg: &DischargeConfig,
) -> DischargeReport {
    discharge_file_typed_at(file, types, cfg, crate::verify::VerifyLevel::default())
}

/// [`discharge_file`] for a build at verification level `base`: each
/// obligation records its owner's effective level (`base`, raised by
/// `@verify(..)`).
pub fn discharge_file_at(
    file: &File,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
) -> DischargeReport {
    discharge_file_typed_at(file, None, cfg, base)
}

/// The discharge pass: [`discharge_file_typed`] at verification level
/// `base` (see [`discharge_file_at`]).
///
/// With `cfg.cache_root` set, each function's records are cached as a
/// whole (see `fncache`): an unchanged function whose callees' contracts
/// and whose expression types are unchanged is neither re-encoded nor
/// re-solved.
pub fn discharge_file_typed_at(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
) -> DischargeReport {
    discharge_file_except(file, types, cfg, base, &|_| false)
}

/// [`discharge_file_typed_at`] for every function except those `skip`
/// selects by mangled name (`mod__fn`). A skipped function's own
/// obligations and the call sites in its body are neither proven nor
/// reported, so the lower pass keeps all of its runtime checks; it is
/// still available as a callee, so calls into it from other functions
/// get their call-site obligations. The compiler skips the prelude this
/// way: its checks always stay in the C, and its contracts never show
/// up in, or fail, a user's report.
pub fn discharge_file_except(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
    skip: &dyn Fn(&str) -> bool,
) -> DischargeReport {
    discharge_program(file, types, None, cfg, base, skip)
}

/// What proving one function gives [`discharge_program`].
#[derive(Default)]
struct FnOutcome {
    own: Vec<ContractObligation>,
    sites: Vec<ContractObligation>,
    safety: Vec<ContractObligation>,
    examples: Vec<crate::examples::ExampleResult>,
    /// Why a `@panics(never)` function's body is not modelled.
    unmodelled: Option<String>,
}

/// Stack of a proof worker thread, as the compiler's main thread
/// (`main.rs`): the verifier recurses over the program.
const WORKER_STACK_BYTES: usize = 64 << 20;

/// How many threads prove functions: `FASTC_PROVE_JOBS` when set to a
/// positive number, else the available parallelism, at most 16.
fn prove_jobs() -> usize {
    std::env::var("FASTC_PROVE_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(16)
        })
}

/// `items.iter().map(f).collect()`, on up to [`prove_jobs`] threads,
/// in order. The per-thread counters of the function cache and of Z3
/// runs ([`cache_stats`]) are added to the calling thread's, so they
/// read as if everything ran here. While this thread records a proof
/// bundle (#184, [`smt::recording`]) everything runs here, in order: the
/// recording, and the bypass of the function cache it implies, are
/// per thread, and the first answer to a query is the one recorded.
fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let jobs = prove_jobs().min(items.len());
    if jobs <= 1 || smt::recording() {
        return items.iter().map(&f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut slots: Vec<Option<R>> = Vec::with_capacity(items.len());
    slots.resize_with(items.len(), || None);
    let (mut hits, mut misses, mut z3) = (0, 0, 0);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs)
            .map(|_| {
                std::thread::Builder::new()
                    .name("fastc-prove".to_string())
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, || {
                        let mut done = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(item) = items.get(i) else { break };
                            done.push((i, f(item)));
                        }
                        let (h, m) = fncache::counters();
                        (done, h, m, smt::z3_invocations())
                    })
                    .expect("spawn a proof thread")
            })
            .collect();
        for w in workers {
            // A panic in a worker is a compiler bug: pass it on.
            let (done, h, m, runs) = w.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
            for (i, r) in done {
                slots[i] = Some(r);
            }
            hits += h;
            misses += m;
            z3 += runs;
        }
    });
    fncache::add_counts(hits, misses);
    smt::add_z3_invocations(z3);
    slots
        .into_iter()
        .map(|r| r.expect("every item is mapped"))
        .collect()
}

/// [`discharge_file_except`] with the program's refinements (#22): the
/// flows into refined types become obligations, and refined parameters
/// and call results become assumptions. `@assert` and `@invariant`
/// obligations (#23) are generated either way.
pub fn discharge_program(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    refinements: Option<&crate::refine::Refinements>,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
    skip: &dyn Fn(&str) -> bool,
) -> DischargeReport {
    discharge_program_for(file, types, refinements, cfg, base, skip, false)
}

/// The misleading-contract lints (#182) [`discharge_program`] reports,
/// and nothing else: no obligation is generated, encoded or proven. The
/// lints read the program, not the obligations, so they are the same as
/// in a full discharge with the same `cfg`. `fastc check` uses this.
pub fn lint_program(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    refinements: Option<&crate::refine::Refinements>,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
    skip: &dyn Fn(&str) -> bool,
) -> DischargeReport {
    discharge_program_for(file, types, refinements, cfg, base, skip, true)
}

fn discharge_program_for(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    refinements: Option<&crate::refine::Refinements>,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
    skip: &dyn Fn(&str) -> bool,
    lints_only: bool,
) -> DischargeReport {
    let smt = if cfg.enable {
        Some(
            smt::SmtBackend::detect()
                .with_rlimit(cfg.smt_rlimit)
                .with_solver(cfg.solver)
                .with_rlimit_max(cfg.smt_rlimit_max),
        )
    } else {
        None
    };

    // Every function in VIR, once, by mangled name. Impl methods need no
    // separate walk: desugar has already lifted them to free
    // `Type_method` functions by the time we run.
    let t_collect = crate::timing::scope("d_collect");
    let mut ctx = crate::vir::Ctx::new(file, types, refinements);
    let mut program = Program {
        prelude: ctx.prelude.clone(),
        ..Program::default()
    };
    program.collect(&file.items, types, &ctx, &mut Vec::new());
    drop(t_collect);
    let t_table = crate::timing::scope("d_ensures_table");
    // A proof that elides unchanged modules (RFC 0015 phase 2): whether
    // an elided function keeps its parameters comes from its record (its
    // body is blank here), and every other function's is noted.
    let elision = crate::db::units::elision().filter(|e| e.proving());
    let stable_from_records = |program: &mut Program<'_>, note: bool| {
        if let Some(e) = &elision {
            for lw in program.fns.values_mut() {
                let start = lw.decl.span.start;
                match e.get(start).and_then(|f| f.prove.as_ref()) {
                    Some(p) => lw.vir.params_stable = p.params_stable,
                    None if note => e.note_params_stable(start, lw.vir.params_stable),
                    None => {}
                }
            }
        }
    };
    stable_from_records(&mut program, true);

    // Modular verification (#87): a call may assume the callee's
    // `@ensures` once it returns, when every clause it assumes is checked
    // at the callee's `return` or proven. A function below V1 checks
    // nothing, so its clauses are never assumed. Bodies are lowered again
    // with the table, so their calls carry the assumptions.
    let level_of = |f: &FnDecl| f.verify.map_or(base, |v| base.max(v));
    // Calls in specifications (RFC 0023) are inlined: the clauses are
    // lowered again with the inlined callees before the callee `@ensures`
    // table is built from them.
    let inlined = inline_table(file, &program, &mut ctx, &level_of, true);
    if inlined {
        for name in &program.order {
            let lw = program.fns.get_mut(name).expect("collected");
            // A cached module can have blank bodies but live contracts.
            // Only calls in those clauses can use the new inline definitions.
            if lw.decl.body.stmts.is_empty()
                && lw.decl.decreases.is_none()
                && !lw
                    .decl
                    .requires
                    .iter()
                    .chain(&lw.decl.ensures)
                    .any(|clause| {
                        let mut calls = false;
                        crate::vir::lower::visit(clause, &mut |e| {
                            calls |= matches!(e, Expr::Call { .. });
                        });
                        calls
                    })
            {
                continue;
            }
            lw.vir = crate::vir::lower::lower_function_in(lw.decl, name, lw.types, Some(&ctx));
        }
    }
    let table: std::collections::HashMap<String, crate::vir::CalleeEnsures> = program
        .order
        .iter()
        .filter_map(|name| {
            let lw = &program.fns[name];
            if !level_of(lw.decl).checks_contracts() {
                return None;
            }
            crate::vir::lower::callee_ensures(lw.decl, &lw.vir).map(|c| (name.clone(), c))
        })
        .collect();
    if !table.is_empty() || inlined {
        ctx.callee_ensures = table;
        for name in &program.order {
            let lw = program.fns.get_mut(name).expect("collected");
            // The callee table only changes lifted calls in executable
            // statements. Specification calls already use the inline table.
            if lw.decl.body.stmts.is_empty() {
                continue;
            }
            lw.vir = crate::vir::lower::lower_function_in(lw.decl, name, lw.types, Some(&ctx));
        }
        stable_from_records(&mut program, false);
    }

    drop(t_table);
    let t_index = crate::timing::scope("d_index");
    let callees = callsite::callee_table(file);
    let by_name = cfg.cache_root.as_ref().map(|_| {
        let named: Vec<(String, &FnDecl)> = program
            .order
            .iter()
            .map(|name| (name.clone(), program.fns[name].decl))
            .collect();
        fncache::index(&named)
    });
    let solver = fncache::solver_identity(cfg, smt.as_ref());
    let consts_text = by_name
        .as_ref()
        .map(|_| fncache::consts_text(&ctx.consts, &ctx.slice_consts, &ctx.enums))
        .unwrap_or_default();

    // Obligations are reported per function, `@requires` / `@ensures`
    // of every function first, then (I1) every call-site obligation:
    // a call `f(args)` re-checks `f`'s `@requires` in the caller's
    // context. The lower pass doesn't act on call-site obligations (the
    // callee's @requires trap stays in for defense in depth) but the
    // report shows which call sites are statically safe.
    // Functions marked `@stub` (#268): unfinished implementations.
    let stubs: std::collections::BTreeMap<String, StubFn> = program
        .order
        .iter()
        .filter(|n| !skip(n))
        .filter_map(|name| {
            let f = program.fns[name].decl;
            f.is_stub().then(|| {
                (
                    name.clone(),
                    StubFn {
                        span: f.span.clone(),
                        level: level_of(f),
                    },
                )
            })
        })
        .collect();
    // Functions implementing a spec: help on their failures never
    // suggests weakening what the spec fixes.
    let spec_bound: std::collections::BTreeSet<String> = program
        .order
        .iter()
        .filter(|n| !skip(n) && program.fns[*n].decl.implements.is_some())
        .cloned()
        .collect();
    // Each function is proven on its own (its callees are read, never
    // written), so they are proven in parallel (#231) and the results
    // put back in program order: the report is the same whatever the
    // number of threads.
    // The file each function is in, for its obligation records' spans
    // (read here: the files are this thread's).
    let file_ranges: HashMap<&String, crate::ast::Span> = if cfg.cache_root.is_some() {
        names_for_ranges(&program)
            .into_iter()
            .filter_map(|(n, start)| Some((n, crate::diag::files::file_range(start)?)))
            .collect()
    } else {
        HashMap::new()
    };
    let one = |name: &String| -> FnOutcome {
        let lw = &program.fns[name];
        let f = lw.decl;
        let level = level_of(f);
        let mut out = FnOutcome::default();
        // Safety checks (#63, #88) only matter where proven checks go,
        // and in a `@panics(never)` function at any level (#179): each is
        // a trap site that must be proven unreachable.
        let never = matches!(f.panics, Some(crate::ast::PanicsAnnot::Never));
        let with_checks = cfg.enable && (level.elides_proven() || never);
        // Unmodelled bodies are recorded for `@panics(never)` and for the
        // V3 residual-trap rule (RFC 0014), which names why.
        if (never || level.elides_proven())
            && let Err(why) = &lw.vir.body
        {
            out.unmodelled = Some(why.clone());
        }
        if !f.examples.is_empty() {
            out.examples = crate::examples::check_function(
                f,
                &lw.vir,
                name,
                None,
                smt.as_ref().filter(|_| cfg.enable),
                crate::examples::Budget {
                    timeout_ms: cfg.smt_budget_ms,
                    cache_root: cfg.cache_root.as_deref(),
                },
            );
            for e in &mut out.examples {
                e.level = level;
            }
        }
        // A proof bundle (#184) needs every query really issued, so the
        // function-level cache is bypassed while recording.
        let cached = cfg
            .cache_root
            .as_deref()
            .filter(|_| !smt::recording())
            .zip(by_name.as_ref())
            .map(|(root, idx)| {
                let types = lw.types.map(|t| t.fingerprint());
                let key = fncache::key(
                    f,
                    name,
                    level,
                    &solver,
                    types.as_deref(),
                    idx,
                    &fncache::Extra {
                        refinements,
                        consts_text: &consts_text,
                        assumed: &lw.vir.assumed,
                        pure_callees: &lw.vir.pure_callees,
                        inlined: &lw.vir.inlined,
                        checks: with_checks,
                    },
                );
                let (positions, spans) = fncache::positions(f);
                let full_key = fncache::full_key(&key, &positions);
                (root, key, full_key, spans)
            });

        // The record of the obligations themselves (RFC 0015 phase 2):
        // nothing is rebuilt. Not for a `@panics(never)` function, whose
        // trap sites' queries are asked again for counterexamples (#179).
        if let Some((root, _, full_key, _)) = &cached
            && !never
            && let Some((o, c, k)) = fncache::lookup_full(root, full_key)
                .and_then(|full| fncache::load_full(&full, f.span.start))
        {
            fncache::count_hit();
            out.own = o;
            out.sites = c;
            out.safety = k;
            return out;
        }
        if let Some((root, key, _, _)) = &cached
            && let Some(records) = fncache::lookup(root, key)
        {
            // Rebuild the obligations without proving anything (cheap),
            // then restore their statuses from the records.
            let skeleton = DischargeConfig {
                enable: false,
                syntactic: false,
                ..cfg.clone()
            };
            let mut o = collect_for_fn(lw, &skeleton, None);
            o.extend(spec::run_fn(lw, refinements, &ctx, &skeleton, None));
            let mut c = callsite::run_fn(lw, &program, &callees, &skeleton, None);
            let mut k = if with_checks {
                checks::run_fn(lw, &skeleton, None)
            } else {
                Vec::new()
            };
            note_assumptions(lw, &mut o, &mut c, &mut k);
            let mut all: Vec<&mut ContractObligation> = o
                .iter_mut()
                .chain(c.iter_mut())
                .chain(k.iter_mut())
                .collect();
            disambiguate(&mut all);
            if fncache::apply(&records, &mut all) {
                fncache::count_hit();
                out.own = o;
                out.sites = c;
                out.safety = k;
                return out;
            }
        }

        let mut o = collect_for_fn(lw, cfg, smt.as_ref());
        o.extend(spec::run_fn(lw, refinements, &ctx, cfg, smt.as_ref()));
        let mut c = callsite::run_fn(lw, &program, &callees, cfg, smt.as_ref());
        let mut k = if with_checks {
            checks::run_fn(lw, cfg, smt.as_ref())
        } else {
            Vec::new()
        };
        note_assumptions(lw, &mut o, &mut c, &mut k);
        for ob in o.iter_mut().chain(c.iter_mut()).chain(k.iter_mut()) {
            ob.level = level;
        }
        disambiguate(
            &mut o
                .iter_mut()
                .chain(c.iter_mut())
                .chain(k.iter_mut())
                .collect::<Vec<_>>(),
        );
        // A function with no obligations (most of the prelude) costs
        // nothing to redo, so it is neither stored nor counted.
        if let Some((root, key, full_key, spans)) = &cached
            && !(o.is_empty() && c.is_empty() && k.is_empty())
        {
            fncache::count_miss();
            let all: Vec<&ContractObligation> = o.iter().chain(c.iter()).chain(k.iter()).collect();
            if fncache::storable(&all) {
                let full = file_ranges
                    .get(name)
                    .and_then(|file| fncache::full_record(&o, &c, &k, f.span.start, file, spans))
                    .map(|full| (full_key.clone(), full));
                fncache::store(root, key, name, f.span.start, &all, full);
            }
        }
        out.own = o;
        out.sites = c;
        out.safety = k;
        out
    };
    let names: Vec<&String> = if lints_only {
        Vec::new()
    } else {
        program.order.iter().filter(|n| !skip(n)).collect()
    };
    // An elided function's outcome is its record's; the others are proven.
    let mut recorded: HashMap<&String, FnOutcome> = HashMap::new();
    if let Some(e) = &elision {
        for name in &names {
            if let Some(p) = e
                .get(program.fns[*name].decl.span.start)
                .and_then(|f| f.prove.as_ref())
            {
                recorded.insert(
                    *name,
                    FnOutcome {
                        own: p.own.clone(),
                        sites: p.sites.clone(),
                        safety: p.safety.clone(),
                        unmodelled: p.unmodelled.clone(),
                        ..FnOutcome::default()
                    },
                );
            }
        }
    }
    let to_prove: Vec<&String> = names
        .iter()
        .copied()
        .filter(|n| !recorded.contains_key(n))
        .collect();
    drop(t_index);
    let t_fns = crate::timing::scope("d_fns");
    let mut proven = par_map(&to_prove, |name| one(name)).into_iter();
    let outcomes: Vec<FnOutcome> = names
        .iter()
        .map(|name| match recorded.remove(name) {
            Some(out) => out,
            None => {
                let out = proven.next().expect("one outcome per function proven");
                if let Some(e) = &elision {
                    e.note_outcome(
                        program.fns[*name].decl.span.start,
                        &out.own,
                        &out.sites,
                        &out.safety,
                        out.unmodelled.as_deref(),
                    );
                }
                out
            }
        })
        .collect();

    let mut own = Vec::new();
    let mut sites = Vec::new();
    let mut safety = Vec::new();
    let mut examples = Vec::new();
    let mut unmodelled = std::collections::BTreeMap::new();
    for (name, out) in names.into_iter().zip(outcomes) {
        if let Some(why) = out.unmodelled {
            unmodelled.insert(name.clone(), why);
        }
        examples.extend(out.examples);
        own.extend(out.own);
        sites.extend(out.sites);
        safety.extend(out.safety);
    }

    own.extend(sites);
    // Two functions with one name (a program resolve rejects, but the
    // discharge pass can be run on any parsed file) give the same IDs;
    // number the repeats as for repeats within one function.
    let mut seen = std::collections::HashSet::new();
    for ob in own.iter_mut() {
        if !seen.insert(ob.id.clone()) {
            let base = ob.id.clone();
            let mut k = 1;
            while seen.contains(&occurrence_id(&base, k)) {
                k += 1;
            }
            ob.id = occurrence_id(&base, k);
            seen.insert(ob.id.clone());
        }
    }
    debug_assert!(
        ids_unique(&own),
        "duplicate obligation IDs in a discharge report: {:?}",
        own.iter().map(|o| o.id.as_str()).collect::<Vec<_>>()
    );
    drop(t_fns);
    // Termination (#294): a whole-program pass, over the call graph.
    let t_term = crate::timing::scope("d_termination");
    let (termination, terminates) = if lints_only {
        (Vec::new(), Vec::new())
    } else {
        termination::run(file, &program, cfg, smt.as_ref(), base, skip)
    };
    drop(t_term);
    let _t_lints = crate::timing::scope("d_lints");
    let lints = {
        let fns: Vec<&Lowered<'_>> = program
            .order
            .iter()
            .filter(|n| !skip(n))
            .map(|n| &program.fns[n])
            .collect();
        lint::run(
            &lint::Input {
                file,
                fns: &fns,
                refinements,
                types,
                ctx: &ctx,
                skip,
            },
            cfg,
            smt.as_ref().filter(|_| cfg.lint_smt),
        )
    };
    // #386: a goal checked without a `@requires` the verifier can't
    // encode is never reported disproved.
    let unencoded_requires: std::collections::BTreeMap<String, Vec<UnencodedRequires>> = program
        .order
        .iter()
        .filter(|n| !skip(n))
        .filter_map(|name| {
            let missing = unencoded_requires(&program.fns[name]);
            (!missing.is_empty()).then(|| (name.clone(), missing))
        })
        .collect();
    let mut termination = termination;
    qualify_unencoded(
        own.iter_mut()
            .chain(safety.iter_mut())
            .chain(termination.iter_mut()),
        &unencoded_requires,
    );
    DischargeReport {
        stack: Default::default(),
        obligations: own,
        checks: safety,
        entry_checks_removed: Default::default(),
        lints,
        examples,
        alloc: Vec::new(),
        termination,
        terminates,
        panics: Vec::new(),
        residual: Vec::new(),
        unmodelled,
        trust: Default::default(),
        proven_by_build: Default::default(),
        prelude_proved: false,
        solver: smt
            .as_ref()
            .filter(|b| b.solver() != Solver::Z3)
            .map(SolverReport::of),
        stubs,
        unencoded_requires,
        spec_bound,
    }
}

/// `{"z3": "unsat", "cvc5": "sat"}`.
fn answers_json(answers: &Answers) -> String {
    let fields: Vec<String> = answers
        .iter()
        .map(|(s, a)| format!("\"{}\": \"{}\"", json_escape(s), json_escape(a)))
        .collect();
    format!("{{{}}}", fields.join(", "))
}

/// Every function of `program` with the start of its span.
fn names_for_ranges<'p>(program: &'p Program<'_>) -> Vec<(&'p String, usize)> {
    program
        .order
        .iter()
        .map(|n| (n, program.fns[n].decl.span.start))
        .collect()
}

/// Build `ctx.inline` (RFC 0023): every function a specification may call,
/// as the verifier inlines it, callees first. A function at V1 or above
/// checks its `@requires` on entry, so the inlined call traps unless they
/// hold. Then `ctx.transparent` (#285): the transparent functions, whose
/// bodies model their calls in function bodies. Whether any function was
/// inlined.
fn inline_table(
    file: &File,
    program: &Program<'_>,
    ctx: &mut crate::vir::Ctx<'_>,
    level_of: &dyn Fn(&FnDecl) -> crate::verify::VerifyLevel,
    exact_calls: bool,
) -> bool {
    let order = crate::spec_calls::SpecFns::new(&file.items).inline_order();
    for name in order {
        let Some(lw) = program.fns.get(&name) else {
            continue;
        };
        let guarded =
            level_of(lw.decl).checks_contracts() || crate::fault::active("inline-v0-guarded");
        match crate::vir::lower::inline_def(lw.decl, &name, lw.types, ctx, guarded) {
            Ok(def) => {
                ctx.inline.insert(name, def);
            }
            Err(why) => {
                ctx.inline_why.insert(name, why);
            }
        }
    }
    // Transparent functions (#285): short helpers a call in a body is
    // modelled by, each after the transparent functions it calls. For
    // proofs only (see `Ctx::exact_calls`).
    ctx.exact_calls = exact_calls;
    if !exact_calls {
        return !ctx.inline.is_empty();
    }
    for name in crate::spec_calls::SpecFns::transparent(&file.items).inline_order() {
        if ctx.inline.contains_key(&name) {
            continue;
        }
        let Some(lw) = program.fns.get(&name) else {
            continue;
        };
        let guarded = level_of(lw.decl).checks_contracts();
        let r = crate::vir::lower::inline_def_within(
            lw.decl,
            &name,
            lw.types,
            ctx,
            guarded,
            crate::vir::lower::MAX_TRANSPARENT_SIZE,
        );
        if let Ok(def) = r {
            ctx.transparent.insert(name, (def, lw.decl.span.start));
        }
    }
    !ctx.inline.is_empty() || !ctx.transparent.is_empty()
}

/// Every function of `file` in VIR as [`discharge_program`] proves it:
/// lowered with the callee `@ensures` a call may assume (#87) for a
/// build at `base`. In declaration order, prelude and other `skip`ped
/// functions included only when `skip` says no. For the VIR reference
/// evaluator ([`crate::vir::eval`], #187).
///
/// With `contract_stubs`, each `skip`ped function the others call that
/// has a `@requires` the C checks on entry follows them as a
/// [`crate::vir::eval::contract_stub`]: its `@requires` and an unknown
/// result, so the evaluator checks the precondition of a prelude call
/// such as `vec::get` rather than passing over it.
pub fn vir_functions(
    file: &File,
    types: Option<&crate::typecheck::TypeTable>,
    refinements: Option<&crate::refine::Refinements>,
    base: crate::verify::VerifyLevel,
    skip: &dyn Fn(&str) -> bool,
    contract_stubs: bool,
) -> Vec<crate::vir::Function> {
    let mut ctx = crate::vir::Ctx::new(file, types, refinements);
    let mut program = Program {
        prelude: ctx.prelude.clone(),
        ..Program::default()
    };
    program.collect(&file.items, types, &ctx, &mut Vec::new());
    let level_of = |f: &FnDecl| f.verify.map_or(base, |v| base.max(v));
    if inline_table(file, &program, &mut ctx, &level_of, false) {
        for name in &program.order {
            let lw = program.fns.get_mut(name).expect("collected");
            lw.vir = crate::vir::lower::lower_function_in(lw.decl, name, lw.types, Some(&ctx));
        }
    }
    ctx.callee_ensures = program
        .order
        .iter()
        .filter_map(|name| {
            let lw = &program.fns[name];
            if !level_of(lw.decl).checks_contracts() {
                return None;
            }
            crate::vir::lower::callee_ensures(lw.decl, &lw.vir).map(|c| (name.clone(), c))
        })
        .collect();
    let mut fns: Vec<crate::vir::Function> = program
        .order
        .iter()
        .filter(|n| !skip(n))
        .map(|name| {
            let lw = &program.fns[name];
            crate::vir::lower::lower_function_in(lw.decl, name, lw.types, Some(&ctx))
        })
        .collect();
    if contract_stubs {
        let mut called = std::collections::BTreeSet::new();
        for f in &fns {
            if let Ok(body) = &f.body {
                crate::vir::eval::callees(body, &mut called);
            }
        }
        for name in program
            .order
            .iter()
            .filter(|n| skip(n) && called.contains(*n))
        {
            let lw = &program.fns[name];
            if lw.decl.requires.is_empty() || !level_of(lw.decl).checks_contracts() {
                continue;
            }
            let f = crate::vir::lower::lower_function_in(lw.decl, name, lw.types, Some(&ctx));
            fns.push(crate::vir::eval::contract_stub(f));
        }
    }
    fns
}

/// Record, on every obligation whose query runs through `lw`'s modelled
/// body, the callee `@ensures` clauses that body assumes (#87).
fn note_assumptions(
    lw: &Lowered<'_>,
    o: &mut [ContractObligation],
    c: &mut [ContractObligation],
    k: &mut [ContractObligation],
) {
    if lw.vir.assumed.is_empty() {
        return;
    }
    let mut assumed: Vec<(String, usize)> = Vec::new();
    for (callee, idx, _) in &lw.vir.assumed {
        if !assumed.iter().any(|(c, i)| c == callee && i == idx) {
            assumed.push((callee.clone(), *idx));
        }
    }
    for ob in o.iter_mut().chain(c.iter_mut()).chain(k.iter_mut()) {
        if ob.kind != ObligationKind::Requires && ob.vc.as_ref().is_ok_and(|q| q.body_modelled) {
            ob.assumes = assumed.clone();
        }
    }
}

/// Give every obligation of one function a distinct ID (#107). IDs hash
/// the owner, clause kind and canonical goal, so two identical clauses,
/// or two calls with the same substituted goal (`f(x); f(x);`), would
/// collide. The first of each group of identical IDs keeps it; the
/// `k`-th repeat (in source order) gets the ID of `"<id>#k"`. An ID
/// therefore depends only on how many identical obligations precede it,
/// and edits elsewhere in the function leave it alone.
fn disambiguate(obs: &mut [&mut ContractObligation]) {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for ob in obs.iter_mut() {
        let n = seen.entry(ob.id.clone()).or_insert(0);
        if *n > 0 {
            ob.id = occurrence_id(&ob.id, *n);
        }
        *n += 1;
    }
}

/// The ID of the `k`-th repeat (`k >= 1`) of the obligation `id`.
fn occurrence_id(id: &str, k: usize) -> String {
    let digest = crate::db::sha256(format!("{}#{}", id, k).as_bytes());
    let hex: String = digest
        .iter()
        .take(5)
        .map(|b| format!("{:02x}", b))
        .collect();
    format!("PO-{}", hex)
}

/// Are the IDs in `obs` pairwise distinct? Checked (in debug builds, so
/// in every test) on every report the discharge pass returns.
pub fn ids_unique(obs: &[ContractObligation]) -> bool {
    let mut seen = std::collections::HashSet::new();
    obs.iter().all(|o| seen.insert(o.id.as_str()))
}

/// Counters for the proof caches on the current thread, for tests and
/// benchmarks. Compare two snapshots to see what a discharge run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    /// Functions whose records came from the function-level cache.
    pub function_hits: usize,
    /// Functions that were (re-)proven and stored.
    pub function_misses: usize,
    /// Z3 processes spawned.
    pub z3_runs: usize,
}

/// Snapshot of this thread's [`CacheStats`].
pub fn cache_stats() -> CacheStats {
    let (function_hits, function_misses) = fncache::counters();
    CacheStats {
        function_hits,
        function_misses,
        z3_runs: smt::z3_invocations(),
    }
}

/// One function: its AST, its VIR, its expression types, and the
/// modules it is declared in.
pub(crate) struct Lowered<'a> {
    pub decl: &'a FnDecl,
    pub vir: crate::vir::Function,
    pub types: Option<&'a crate::typecheck::FnTypes>,
    pub module_path: Vec<String>,
}

/// Every function of a compilation unit in VIR, by mangled name
/// (`mod__fn`), in source order.
#[derive(Default)]
pub(crate) struct Program<'a> {
    pub fns: std::collections::HashMap<String, Lowered<'a>>,
    order: Vec<String>,
    /// The prelude's types, from the VIR context (#245).
    pub prelude: crate::vir::PreludeTypes,
}

impl<'a> Program<'a> {
    /// Recurse into inline `mod` bodies so module functions are lowered
    /// under their mangled `mod__fn` name (the name lowering looks them
    /// up by).
    fn collect(
        &mut self,
        items: &'a [Item],
        types: Option<&'a crate::typecheck::TypeTable>,
        ctx: &crate::vir::Ctx<'_>,
        module_path: &mut Vec<String>,
    ) {
        for item in items {
            match item {
                Item::Fn(f) => {
                    let name = mangled_name(module_path, &f.name);
                    let fn_types = types.and_then(|t| t.function(&name));
                    let vir = crate::vir::lower::lower_function_in(f, &name, fn_types, Some(ctx));
                    self.order.push(name.clone());
                    self.fns.insert(
                        name,
                        Lowered {
                            decl: f,
                            vir,
                            types: fn_types,
                            module_path: module_path.clone(),
                        },
                    );
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        module_path.push(m.name.clone());
                        self.collect(body, types, ctx, module_path);
                        module_path.pop();
                    }
                }
                _ => {}
            }
        }
    }
}

fn collect_for_fn(
    lw: &Lowered<'_>,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
) -> Vec<ContractObligation> {
    let mut out = Vec::new();
    let f = lw.decl;
    let fn_name = lw.vir.name.clone();
    let params = build_params(f);
    let unsigned_param_names = unsigned_param_names_for(f);

    let result_type = type_label_from(&f.return_type);

    for (i, expr) in f.requires.iter().enumerate() {
        let mut ob = ContractObligation {
            id: obligation_id(&fn_name, ObligationKind::Requires, expr),
            function: fn_name.clone(),
            kind: ObligationKind::Requires,
            index: i,
            expr: expr.clone(),
            params: params.clone(),
            result_type: None,
            assumptions: Vec::new(),
            vc: crate::vir::vc::requires_query(&lw.vir, i).map(std::sync::Arc::new),
            unsigned_param_names: unsigned_param_names.clone(),
            status: Status::Runtime {
                reason: "no tier matched".to_string(),
            },
            runtime_model: Default::default(),
            suggestion: None,
            level: crate::verify::VerifyLevel::default(),
            span: expr.span(),
            detail: None,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Vec::new(),
            effort: None,
        };
        run_pipeline(&mut ob, cfg, smt);
        out.push(ob);
    }

    // @ensures: the function's @requires are assumed on entry, and every
    // path through the body (when VIR models it) must establish the
    // clause at each `return`.
    let assumptions = f.requires.clone();
    // In ensures clauses `result` has the return type, so an unsigned
    // return makes `result` unsigned for both tiers.
    let mut ensures_unsigned = unsigned_param_names.clone();
    if is_unsigned_type(&f.return_type) {
        ensures_unsigned.push("result".to_string());
    }

    for (i, expr) in f.ensures.iter().enumerate() {
        let mut ob = ContractObligation {
            id: obligation_id(&fn_name, ObligationKind::Ensures, expr),
            function: fn_name.clone(),
            kind: ObligationKind::Ensures,
            index: i,
            expr: expr.clone(),
            params: params.clone(),
            result_type: Some(result_type.clone()),
            assumptions: assumptions.clone(),
            vc: crate::vir::vc::ensures_query(&lw.vir, i, &[]).map(std::sync::Arc::new),
            unsigned_param_names: ensures_unsigned.clone(),
            status: Status::Runtime {
                reason: "no tier matched".to_string(),
            },
            runtime_model: Default::default(),
            suggestion: None,
            level: crate::verify::VerifyLevel::default(),
            span: expr.span(),
            detail: None,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Vec::new(),
            effort: None,
        };
        run_pipeline(&mut ob, cfg, smt);
        witness::explain_loop(lw, &mut ob);
        // Not when a `@requires` is left out (#386): the obligation is
        // not reported disproved, and the suggestion may be in that clause.
        if matches!(ob.status, Status::Disproved { .. })
            && lw.vir.requires.iter().all(Result::is_ok)
            && let Some(backend) = smt
        {
            ob.suggestion = suggest::precondition(lw, i, cfg, backend);
        }
        out.push(ob);
    }
    out
}

/// Names of the function's parameters whose AST type is unsigned
/// (`u8` / `u16` / `u32` / `u64` / `usize`). Used by the tier-1
/// syntactic discharger to recognize `@requires(n >= 0)` for an
/// unsigned `n` as always-true.
fn unsigned_param_names_for(f: &FnDecl) -> Vec<String> {
    f.params
        .iter()
        .filter(|p| is_unsigned_type(&p.ty))
        .map(|p| p.name.clone())
        .collect()
}

fn is_unsigned_type(ty: &crate::ast::TypeExpr) -> bool {
    use crate::ast::{PrimitiveType, TypeExpr};
    matches!(
        ty,
        TypeExpr::Primitive(
            PrimitiveType::U8
                | PrimitiveType::U16
                | PrimitiveType::U32
                | PrimitiveType::U64
                | PrimitiveType::Usize
        )
    )
}

fn run_pipeline(ob: &mut ContractObligation, cfg: &DischargeConfig, smt: Option<&SmtBackend>) {
    // Tier 1: on unless --no-prove.
    if cfg.syntactic && syntactic::try_discharge(ob) {
        ob.status = Status::Proven {
            tier: Tier::Syntactic,
        };
        return;
    }
    // Tier 2a: interval analysis, when static discharge is on. Needs no
    // solver.
    if cfg.enable && ob.vc.as_ref().is_ok_and(|q| q.interval) {
        ob.status = Status::Proven {
            tier: Tier::Interval,
        };
        return;
    }
    // Tier 2b: only when --prove and Z3 is available.
    if cfg.enable {
        match smt {
            Some(backend) => {
                let (result, answers, effort) =
                    backend.try_discharge_full(ob, cfg.smt_budget_ms, cfg.cache_root.as_deref());
                ob.solvers = answers;
                ob.effort = Effort::above(backend, effort);
                match result {
                    smt::SmtResult::Proven => {
                        ob.status = Status::Proven { tier: Tier::Smt };
                    }
                    smt::SmtResult::Disagreement(why) => {
                        ob.status = disagreement(ob, &why);
                    }
                    // A @requires that isn't universally true is normal
                    // (that is what a precondition is), so it stays a plain
                    // runtime check. Only ensures/call-site models are findings.
                    smt::SmtResult::Failed { .. } if ob.kind == ObligationKind::Requires => {
                        ob.status = Status::Runtime {
                            reason: "precondition: checked at runtime on entry (callers are \
                                     checked separately as call-site obligations)"
                                .to_string(),
                        };
                    }
                    smt::SmtResult::Failed { reason, model } => {
                        ob.status = Status::Disproved {
                            reason: hint_for_counterexample(ob, &reason),
                            model,
                        };
                    }
                    smt::SmtResult::Timeout => {
                        ob.status = Status::Unknown {
                            reason: hint_for_unknown(ob, effort),
                            timed_out: false,
                        };
                    }
                    smt::SmtResult::TimedOut => {
                        ob.status = Status::Unknown {
                            reason: hint_for_timed_out(ob, cfg.smt_budget_ms),
                            timed_out: true,
                        };
                    }
                    smt::SmtResult::Inconclusive(reason, model) => {
                        ob.runtime_model = model;
                        ob.status = Status::Runtime { reason };
                    }
                    smt::SmtResult::Unsupported(reason) => {
                        ob.status = Status::Runtime { reason };
                    }
                }
            }
            None => {
                ob.status = Status::Runtime {
                    reason: "z3 not on PATH — install z3 to enable SMT tier".to_string(),
                };
            }
        }
    }
    // Tier 3 (runtime) is the default already set on the obligation.
}

/// The status of an obligation the solvers disagreed on (#90): `unknown`,
/// with a reason that starts with [`DISAGREEMENT`] and names the
/// obligation.
pub(crate) fn disagreement(ob: &ContractObligation, why: &str) -> Status {
    Status::Unknown {
        reason: format!(
            "{} on {} ({}[{}] in {}): {}",
            DISAGREEMENT,
            ob.id,
            kind_label(ob),
            ob.index,
            ob.function,
            why
        ),
        timed_out: false,
    }
}

/// H3: turn a generic "Z3 found a counterexample" message into a
/// kind-aware structured hint. The shape depends on what kind of
/// obligation we just tried to discharge:
///
///   - For `@requires`: the precondition isn't universally true,
///     and we don't yet have call-site context. Suggest the call-
///     site path, plus an alternative if the user can weaken the
///     precondition. (Body-aware path-sensitive precondition
///     discharge is a v2 item.)
///
///   - For `@ensures`: the postcondition doesn't follow from
///     `(requires ∧ body)`. Either the precondition is too weak
///     for what the body actually computes, or the postcondition
///     overpromises. Suggest both.
fn hint_for_counterexample(ob: &ContractObligation, base: &str) -> String {
    match ob.kind {
        ObligationKind::Requires => format!(
            "{} (in {}). v1 SMT proves obligations that are universally \
            true over their parameters; preconditions are typically only \
            discharged via call-site analysis (a v2 feature). The runtime \
            check stays in. Alternative: weaken the @requires clause to \
            something universally true, or split it into smaller clauses \
            that the tier-1 syntactic discharger can catch.",
            base, ob.function
        ),
        ObligationKind::Ensures => {
            let body_note = match &ob.vc {
                Ok(q) if q.body_modelled => "every path through the function body",
                _ => "an unmodelled function body",
            };
            format!(
                "{} (in {}). Given the declared @requires and {}, Z3 found \
                inputs for which @ensures does not hold. Fix the body for \
                those inputs, or exclude them with a @requires if the \
                function should not accept them (an implementation of a \
                spec can't add one). If the @ensures itself is wrong, \
                changing it is a contract change: ask first. The runtime \
                check stays in until then.",
                base, ob.function, body_note
            )
        }
        ObligationKind::CallSite => format!(
            "{} (at {}). The caller's @requires and the substituted \
            arguments don't statically guarantee the callee's @requires. \
            Either strengthen the caller's @requires, or guard the call \
            with an explicit precondition check.",
            base, ob.function
        ),
        ObligationKind::Assert => format!(
            "{} (in {}). Z3 found inputs that reach this @assert with the \
            condition false. Strengthen @requires, or fix the code before \
            it. The runtime check stays in.",
            base, ob.function
        ),
        ObligationKind::InvariantEntry => format!(
            "{} (in {}). The @invariant does not hold when the loop is \
            entered for these inputs. The runtime check at the loop head \
            stays in.",
            base, ob.function
        ),
        ObligationKind::InvariantPreserved => format!(
            "{} (in {}). The @invariant is not preserved by an iteration. \
            The runtime check at the loop head stays in.",
            base, ob.function
        ),
        ObligationKind::Refinement => format!(
            "{} (in {}). Z3 found inputs for which the value does not \
            satisfy the refinement. Guard the value (`if (...)`), \
            strengthen @requires, or give the source a refined type. The \
            runtime check at this point stays in.",
            base, ob.function
        ),
        ObligationKind::DecreasesBound
        | ObligationKind::DecreasesStep
        | ObligationKind::DecreasesCall => format!(
            "{} (in {}). The termination measure does not hold for these inputs.",
            base, ob.function
        ),
        ObligationKind::Overflow
        | ObligationKind::DivByZero
        | ObligationKind::Bounds
        | ObligationKind::Shift => format!(
            "{} (in {}). The check may fire for these inputs, so it stays in.",
            base, ob.function
        ),
    }
}

/// `@ensures`, `call-site precondition`, ...: the clause kind in prose.
fn kind_label(ob: &ContractObligation) -> &'static str {
    match ob.kind {
        ObligationKind::Requires => "@requires",
        ObligationKind::Ensures => "@ensures",
        ObligationKind::CallSite => "call-site precondition",
        ObligationKind::Assert => "@assert",
        ObligationKind::InvariantEntry | ObligationKind::InvariantPreserved => "@invariant",
        ObligationKind::Refinement => "refinement",
        ObligationKind::Overflow => "overflow check",
        ObligationKind::DivByZero => "division check",
        ObligationKind::Bounds => "bounds check",
        ObligationKind::Shift => "shift check",
        ObligationKind::DecreasesBound => "@decreases bound",
        ObligationKind::DecreasesStep => "@decreases step",
        ObligationKind::DecreasesCall => "recursive call measure",
    }
}

/// Reason for an obligation whose query spent Z3's resource limit.
fn hint_for_unknown(ob: &ContractObligation, rlimit: u64) -> String {
    format!(
        "Z3 spent its resource limit (rlimit {}, adaptive effort included) on \
        {}[{}] in {} without an answer. Try splitting the clause into smaller \
        conjuncts (each is discharged independently) or adding the facts it \
        needs as @invariant / @requires clauses; raising --prove-rlimit-max / \
        `prove_rlimit_max` under [verification] in fastc.toml rarely helps. The \
        runtime check is still emitted.",
        rlimit,
        kind_label(ob),
        ob.index,
        ob.function
    )
}

/// Reason for an obligation whose query hit the wall-clock safety net.
pub(crate) fn hint_for_timed_out(ob: &ContractObligation, timeout_ms: u64) -> String {
    format!(
        "solver timed out (machine load?): Z3 did not answer {}[{}] in {} within \
        the {} ms wall-clock safety net. Proofs are decided by Z3's resource \
        limit, not by time, so this usually means the machine is overloaded. \
        Re-run, or raise --prove-timeout-ms / `prove_timeout_ms` under \
        [verification] in fastc.toml. The runtime check is still emitted.",
        kind_label(ob),
        ob.index,
        ob.function,
        timeout_ms
    )
}

fn build_params(f: &FnDecl) -> Vec<ObligationParam> {
    let mut out = Vec::with_capacity(f.params.len());
    for p in &f.params {
        out.push(ObligationParam {
            name: p.name.clone(),
            type_label: type_label_from(&p.ty),
        });
    }
    out
}

/// Cheap structural label for a `TypeExpr`. The SMT encoder uses this
/// to map fastC types to Z3 sorts — anything not in the supported set
/// disqualifies an obligation from the SMT tier.
pub(crate) fn type_label_from(ty: &crate::ast::TypeExpr) -> String {
    use crate::ast::{PrimitiveType, TypeExpr};
    match ty {
        TypeExpr::Primitive(p) => match p {
            PrimitiveType::I8 => "i8",
            PrimitiveType::I16 => "i16",
            PrimitiveType::I32 => "i32",
            PrimitiveType::I64 => "i64",
            PrimitiveType::U8 => "u8",
            PrimitiveType::U16 => "u16",
            PrimitiveType::U32 => "u32",
            PrimitiveType::U64 => "u64",
            PrimitiveType::Usize => "usize",
            PrimitiveType::Isize => "isize",
            PrimitiveType::Bool => "bool",
            PrimitiveType::F32
            | PrimitiveType::F64
            | PrimitiveType::F32Ieee
            | PrimitiveType::F64Ieee => "float",
        }
        .to_string(),
        TypeExpr::Void => "void".to_string(),
        _ => "unknown".to_string(),
    }
}

fn mangled_name(module_path: &[String], name: &str) -> String {
    if module_path.is_empty() {
        name.to_string()
    } else {
        format!("{}__{}", module_path.join("__"), name)
    }
}

/// Helper used by both syntactic and SMT tiers — walks an `Expr`
/// recursively and returns true if every operator / leaf is in the
/// supported subset (linear integer arithmetic + boolean
/// combinators + comparisons). Anything else (function calls,
/// indexing, pointer ops, etc) disqualifies the obligation.
pub(crate) fn expr_in_supported_subset(e: &Expr) -> bool {
    match e {
        Expr::IntLit { .. } | Expr::BoolLit { .. } | Expr::Ident { .. } => true,
        Expr::Binary { op, lhs, rhs, .. } => {
            matches!(
                op,
                BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or
                    | BinOp::BitAnd
                    | BinOp::BitOr
                    | BinOp::BitXor
                    | BinOp::Shl
                    | BinOp::Shr
            ) && expr_in_supported_subset(lhs)
                && expr_in_supported_subset(rhs)
        }
        Expr::Unary { op, operand, .. } => {
            matches!(op, UnaryOp::Neg | UnaryOp::Not | UnaryOp::BitNot)
                && expr_in_supported_subset(operand)
        }
        Expr::Paren { inner, .. } => expr_in_supported_subset(inner),
        // Conversions, and a slice's length (#155), are modelled by VIR.
        Expr::Cast { expr, .. } => expr_in_supported_subset(expr),
        Expr::Field { base, field, .. } if field == "len" => expr_in_supported_subset(base),
        // A slice argument substituted for the callee's parameter.
        Expr::Bytes { .. } => true,
        // `is_some(e)` / `is_ok(e)` (#137): VIR models the variant of
        // whatever `e` is, or reports it unmodelled.
        Expr::Is { .. } | Expr::IsVariant { .. } => true,
        _ => false,
    }
}
