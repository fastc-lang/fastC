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
//!    time budget (default 500 ms). Z3-not-on-PATH degrades to a
//!    warning + tier-3 fallback, mirroring the cosign-in-supply-chain
//!    integration so a fastC install is never blocked by a missing
//!    external tool.
//!
//! 3. **Runtime** (the existing stage-1.5 behavior). Anything tier-1
//!    and tier-2 couldn't prove keeps its `if (!cond) fc_trap()`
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
//! ## What this v1 covers
//!
//! - Linear integer arithmetic (`+`, `-`, `*` against literal,
//!   `<`, `<=`, `>`, `>=`, `==`, `!=`).
//! - Boolean combinators (`&&`, `||`, `!`).
//! - Function-parameter quantification (every requires/ensures is
//!   universal over the function's parameters).
//! - `result` identifier in `@ensures` for the return value.
//!
//! ## Out of scope (deferred to the 2.0 verification work)
//!
//! - Nonlinear arithmetic (multiplication of two variables).
//! - Floating-point arithmetic (Z3 supports it but the encoding
//!   adds surface area we don't need for v1).
//! - User-defined predicates / pure functions in obligations.
//! - Heap reasoning (separation logic).
//! - Quantifier alternation beyond the implicit-universal envelope.

use crate::ast::{BinOp, Expr, File, FnDecl, Item, UnaryOp};

mod bv;
mod cache;
mod callsite;
mod fncache;
mod implication;
mod smt;
mod syntactic;

#[cfg(test)]
mod tests;

pub use implication::{Implication, check_implication};
pub use smt::SmtBackend;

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
    /// Per-obligation budget for the SMT tier, in milliseconds.
    /// Z3 is called with `set-option :timeout <ms>` plus a process
    /// `timeout()` ceiling at 2× this value as a hard safety bound.
    pub smt_budget_ms: u64,
    /// Project root for the on-disk caches: per SMT query at
    /// `<root>/.fastc/cache/discharge/` and per function at
    /// `<root>/.fastc/cache/queries/discharge/`. `None` skips caching —
    /// useful for tests that don't want side-effects on disk and
    /// for one-shot `fastc compile <file.fc>` invocations that
    /// don't live inside a project.
    pub cache_root: Option<std::path::PathBuf>,
}

impl Default for DischargeConfig {
    fn default() -> Self {
        Self {
            enable: false,
            syntactic: true,
            smt_budget_ms: 500,
            cache_root: None,
        }
    }
}

/// Status of a single contract obligation after running the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Statically proven (tier-1 syntactic or tier-2 SMT). The lower
    /// pass should elide the runtime trap for this obligation.
    Proven { tier: Tier },
    /// Couldn't prove — the runtime trap stays in the lowered code.
    /// This is the safe default; a "miss" never weakens the program.
    Runtime { reason: String },
    /// SMT timed out / returned `unknown`. Distinguishable from
    /// `Runtime` for reporting but behaves the same way at lower
    /// time (trap stays in).
    Unknown { reason: String },
    /// Z3 found inputs that violate the obligation. The runtime trap
    /// stays in; `model` maps each parameter (and `result`) to the
    /// violating value, so an agent can see exactly what breaks.
    Disproved {
        reason: String,
        model: std::collections::BTreeMap<String, String>,
    },
}

/// Which tier discharged this obligation. Used in the report so
/// users can see how much work came from cheap syntactic patterns
/// vs the SMT solver vs left for runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Syntactic,
    Smt,
}

/// Which contract clause an obligation came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObligationKind {
    Requires,
    Ensures,
    /// I1 (stage 2.0): a call site re-checking a callee's `@requires`
    /// with the caller's argument substitutions + assumptions.
    /// Distinct from `Requires` so the report can split "did the
    /// caller satisfy the precondition?" from "is this precondition
    /// universally true?".
    CallSite,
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
    /// Stage-2.1 follow-up (H1): for `@ensures` obligations on a
    /// straight-line function body (single `return <expr>` over
    /// supported operators), the expression for `result`. Z3 gets
    /// `(assert (= result <body_expr>))` so the obligation can
    /// reference body-computed values. `None` for functions whose
    /// body is too complex to model (loops, branches, calls to
    /// user fns, pointer ops, etc).
    pub body_result_expr: Option<Expr>,
    /// I2 (stage 2.0): names of params whose AST type is unsigned
    /// (`u8` / `u16` / `u32` / `u64` / `usize`). The syntactic
    /// discharger uses this to short-circuit `@requires(n >= 0)`
    /// patterns without consulting the SMT tier — unsigned
    /// integers are nonnegative by construction.
    pub unsigned_param_names: Vec<String>,
    /// Result populated by the pipeline.
    pub status: Status,
    /// For a disproved `@ensures` on a straight-line body: a candidate
    /// `@requires` that Z3 confirmed makes the obligation hold. It is the
    /// weakest precondition, the goal with `result` replaced by the
    /// returned expression.
    pub suggestion: Option<Expr>,
    /// Effective verification level of the owning function (the build's
    /// level, raised by `@verify(..)`). Set by `verify::assign_levels`
    /// after discharge; `V2` until then.
    pub level: crate::verify::VerifyLevel,
    /// Where to point a diagnostic: the clause for `requires` / `ensures`,
    /// the call for call-site obligations.
    pub span: crate::ast::Span,
}

impl ContractObligation {
    /// Does the clause's runtime check stay in the emitted C? `None` for
    /// call-site obligations, which own no check of their own (the
    /// callee's `@requires` check guards them).
    pub fn keeps_runtime_check(&self) -> Option<bool> {
        if self.kind == ObligationKind::CallSite {
            return None;
        }
        Some(
            self.level.checks_contracts()
                && !(self.level.elides_proven() && matches!(self.status, Status::Proven { .. })),
        )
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
    pub obligations: Vec<ContractObligation>,
}

impl DischargeReport {
    pub fn proven_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| matches!(o.status, Status::Proven { .. }))
            .count()
    }

    pub fn runtime_count(&self) -> usize {
        self.obligations
            .iter()
            .filter(|o| matches!(o.status, Status::Runtime { .. }))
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
        s.push_str("  \"obligations\": [\n");
        for (i, o) in self.obligations.iter().enumerate() {
            let (status, tier, reason) = match &o.status {
                Status::Proven { tier } => (
                    "proven",
                    match tier {
                        Tier::Syntactic => "syntactic",
                        Tier::Smt => "smt",
                    },
                    String::new(),
                ),
                Status::Runtime { reason } => ("runtime", "", json_escape(reason)),
                Status::Unknown { reason } => ("unknown", "", json_escape(reason)),
                Status::Disproved { reason, .. } => ("disproved", "", json_escape(reason)),
            };
            s.push_str("    {");
            s.push_str(&format!("\"id\": \"{}\", ", o.id));
            s.push_str(&format!("\"function\": \"{}\"", json_escape(&o.function)));
            s.push_str(&format!(
                ", \"clause\": \"{}\"",
                match o.kind {
                    ObligationKind::Requires => "requires",
                    ObligationKind::Ensures => "ensures",
                    ObligationKind::CallSite => "call_site",
                }
            ));
            s.push_str(&format!(", \"index\": {}", o.index));
            s.push_str(&format!(", \"status\": \"{}\"", status));
            s.push_str(&format!(", \"level\": \"{}\"", o.level));
            if let Some(kept) = o.keeps_runtime_check() {
                s.push_str(&format!(", \"runtime_check\": {}", kept));
            }
            if !tier.is_empty() {
                s.push_str(&format!(", \"tier\": \"{}\"", tier));
            }
            s.push_str(&format!(
                ", \"goal\": \"{}\"",
                json_escape(&crate::fmt::expr_to_source(&o.expr))
            ));
            if !reason.is_empty() {
                s.push_str(&format!(", \"reason\": \"{}\"", reason));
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
            s.push('}');
            if i + 1 < self.obligations.len() {
                s.push(',');
            }
            s.push('\n');
        }
        s.push_str("  ]\n");
        s.push_str("}\n");
        s
    }
}

/// Stable obligation ID: `PO-` + the first 10 hex digits of
/// sha256(function, clause kind, canonical clause text). Positional
/// `index` is deliberately excluded, so reordering clauses or editing
/// unrelated code keeps every ID.
pub fn obligation_id(function: &str, kind: ObligationKind, expr: &Expr) -> String {
    let kind = match kind {
        ObligationKind::Requires => "requires",
        ObligationKind::Ensures => "ensures",
        ObligationKind::CallSite => "call_site",
    };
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
    discharge_file_at(file, cfg, crate::verify::VerifyLevel::default())
}

/// [`discharge_file`] for a build at verification level `base`: each
/// obligation records its owner's effective level (`base`, raised by
/// `@verify(..)`).
///
/// With `cfg.cache_root` set, each function's records are cached as a
/// whole (see `fncache`): an unchanged function whose callees' contracts
/// are unchanged is neither re-encoded nor re-solved.
pub fn discharge_file_at(
    file: &File,
    cfg: &DischargeConfig,
    base: crate::verify::VerifyLevel,
) -> DischargeReport {
    let smt = if cfg.enable {
        Some(smt::SmtBackend::detect())
    } else {
        None
    };

    // Impl methods need no separate walk: desugar has already lifted
    // them to free `Type_method` functions by the time we run.
    let mut fns = Vec::new();
    collect_fns(&file.items, &mut Vec::new(), &mut fns);
    let callees = callsite::callee_table(file);
    let by_name = cfg.cache_root.as_ref().map(|_| {
        let named: Vec<(String, &FnDecl)> = fns
            .iter()
            .map(|(path, f)| (mangled_name(path, &f.name), *f))
            .collect();
        fncache::index(&named)
    });
    let solver = fncache::solver_identity(cfg, smt.as_ref());

    // Obligations are reported per function, `@requires` / `@ensures`
    // of every function first, then (I1) every call-site obligation:
    // a call `f(args)` re-checks `f`'s `@requires` in the caller's
    // context. The lower pass doesn't act on call-site obligations (the
    // callee's @requires trap stays in for defense in depth) but the
    // report shows which call sites are statically safe.
    let mut own = Vec::new();
    let mut sites = Vec::new();
    for (path, f) in &fns {
        let level = f.verify.map_or(base, |v| base.max(v));
        let name = mangled_name(path, &f.name);
        let cached = cfg
            .cache_root
            .as_deref()
            .zip(by_name.as_ref())
            .map(|(root, idx)| (root, fncache::key(f, &name, level, &solver, idx)));

        if let Some((root, key)) = &cached
            && let Some(records) = fncache::lookup(root, key)
        {
            // Rebuild the obligations without proving anything (cheap),
            // then restore their statuses from the records.
            let skeleton = DischargeConfig {
                enable: false,
                syntactic: false,
                ..cfg.clone()
            };
            let mut o = collect_for_fn(f, &skeleton, None, path);
            let mut c = callsite::run_fn(f, path, &callees, &skeleton, None);
            let mut all: Vec<&mut ContractObligation> = o.iter_mut().chain(c.iter_mut()).collect();
            if fncache::apply(&records, &mut all) {
                fncache::count_hit();
                own.extend(o);
                sites.extend(c);
                continue;
            }
        }

        let mut o = collect_for_fn(f, cfg, smt.as_ref(), path);
        let mut c = callsite::run_fn(f, path, &callees, cfg, smt.as_ref());
        for ob in o.iter_mut().chain(c.iter_mut()) {
            ob.level = level;
        }
        if let Some((root, key)) = &cached {
            fncache::count_miss();
            let all: Vec<&ContractObligation> = o.iter().chain(c.iter()).collect();
            fncache::store(root, key, &name, f.span.start, &all);
        }
        own.extend(o);
        sites.extend(c);
    }

    own.extend(sites);
    DischargeReport { obligations: own }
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

/// Every fn in `items` with its enclosing module path, recursing into
/// inline `mod` bodies so module functions are discharged under their
/// mangled `mod__fn` name (the same name lowering looks them up by).
fn collect_fns<'a>(
    items: &'a [Item],
    module_path: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, &'a FnDecl)>,
) {
    for item in items {
        match item {
            Item::Fn(f) => out.push((module_path.clone(), f)),
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    module_path.push(m.name.clone());
                    collect_fns(body, module_path, out);
                    module_path.pop();
                }
            }
            _ => {}
        }
    }
}

fn collect_for_fn(
    f: &FnDecl,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
    module_path: &[String],
) -> Vec<ContractObligation> {
    let mut out = Vec::new();
    let fn_name = mangled_name(module_path, &f.name);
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
            body_result_expr: None,
            unsigned_param_names: unsigned_param_names.clone(),
            status: Status::Runtime {
                reason: "no tier matched".to_string(),
            },
            suggestion: None,
            level: crate::verify::VerifyLevel::default(),
            span: expr.span(),
        };
        run_pipeline(&mut ob, cfg, smt);
        out.push(ob);
    }

    // H1 — body-aware ensures discharge. The @ensures obligation
    // gets assumed @requires clauses and a model for `result`
    // derived from the function body when it's a single straight-
    // line `return EXPR;`. Anything more complex falls back to the
    // universal-tautology encoding (still discharges trichotomy /
    // De Morgan / etc).
    let assumptions = f.requires.clone();
    let body_result_expr = extract_straight_line_return(&f.body);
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
            body_result_expr: body_result_expr.clone(),
            unsigned_param_names: ensures_unsigned.clone(),
            status: Status::Runtime {
                reason: "no tier matched".to_string(),
            },
            suggestion: None,
            level: crate::verify::VerifyLevel::default(),
            span: expr.span(),
        };
        run_pipeline(&mut ob, cfg, smt);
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

/// If the function body is a single `return EXPR;` statement (or a
/// block whose only statement is that return), return the expression.
/// Anything else — multiple statements, branches, loops, calls to
/// user functions, anything outside the supported subset — yields
/// `None`. The SMT tier still runs the universal-tautology encoding
/// when this is `None`.
fn extract_straight_line_return(body: &crate::ast::Block) -> Option<Expr> {
    if body.stmts.len() != 1 {
        return None;
    }
    let stmt = &body.stmts[0];
    let crate::ast::Stmt::Return { value: Some(e), .. } = stmt else {
        return None;
    };
    if !expr_in_supported_subset(e) {
        return None;
    }
    Some(e.clone())
}

fn run_pipeline(ob: &mut ContractObligation, cfg: &DischargeConfig, smt: Option<&SmtBackend>) {
    // Tier 1: on unless --no-prove.
    if cfg.syntactic && syntactic::try_discharge(ob) {
        ob.status = Status::Proven {
            tier: Tier::Syntactic,
        };
        return;
    }
    // Tier 2: only when --prove and Z3 is available.
    if cfg.enable {
        match smt {
            Some(backend) => {
                match backend.try_discharge(ob, cfg.smt_budget_ms, cfg.cache_root.as_deref()) {
                    smt::SmtResult::Proven => {
                        ob.status = Status::Proven { tier: Tier::Smt };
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
                        ob.suggestion = suggest_precondition(ob, cfg, backend);
                    }
                    smt::SmtResult::Timeout => {
                        ob.status = Status::Unknown {
                            reason: hint_for_timeout(ob, cfg.smt_budget_ms),
                        };
                    }
                    smt::SmtResult::Unsupported(reason) | smt::SmtResult::Inconclusive(reason) => {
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

/// For a disproved `@ensures` over a straight-line body, propose the
/// weakest precondition `goal[result := body]`, tidied for readability,
/// and return it only if Z3 confirms that assuming it proves the goal.
fn suggest_precondition(
    ob: &ContractObligation,
    cfg: &DischargeConfig,
    backend: &SmtBackend,
) -> Option<Expr> {
    if ob.kind != ObligationKind::Ensures {
        return None;
    }
    let body = ob.body_result_expr.as_ref()?;
    let paren_body = Expr::Paren {
        inner: Box::new(body.clone()),
        span: body.span(),
    };
    let candidate = tidy(callsite::substitute(
        &ob.expr,
        &["result".to_string()],
        &[paren_body],
    ));
    let mut check = ob.clone();
    check.assumptions.push(candidate.clone());
    match backend.try_discharge(&check, cfg.smt_budget_ms, cfg.cache_root.as_deref()) {
        smt::SmtResult::Proven => Some(candidate),
        _ => None,
    }
}

/// Readability rewrites that keep meaning (fastC integer semantics):
/// `(a - b) >= 0` becomes `b <= a` (and likewise for >, <=, <), and
/// parentheses around a lone identifier or literal are dropped.
fn tidy(e: Expr) -> Expr {
    fn strip(e: Expr) -> Expr {
        match e {
            Expr::Paren { inner, span } => match *inner {
                i @ (Expr::Ident { .. } | Expr::IntLit { .. }) => i,
                other => Expr::Paren {
                    inner: Box::new(strip(other)),
                    span,
                },
            },
            Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
                op,
                lhs: Box::new(strip(*lhs)),
                rhs: Box::new(strip(*rhs)),
                span,
            },
            other => other,
        }
    }
    let e = strip(e);
    let Expr::Binary { op, lhs, rhs, span } = &e else {
        return e;
    };
    if !matches!(**rhs, Expr::IntLit { value: 0, .. }) {
        return e;
    }
    let diff = match &**lhs {
        Expr::Paren { inner, .. } => inner.as_ref(),
        other => other,
    };
    let Expr::Binary {
        op: BinOp::Sub,
        lhs: a,
        rhs: b,
        ..
    } = diff
    else {
        return e;
    };
    let (op, l, r) = match op {
        BinOp::Ge => (BinOp::Le, b, a),
        BinOp::Gt => (BinOp::Lt, b, a),
        BinOp::Le => (BinOp::Le, a, b),
        BinOp::Lt => (BinOp::Lt, a, b),
        _ => return e.clone(),
    };
    Expr::Binary {
        op,
        lhs: l.clone(),
        rhs: r.clone(),
        span: span.clone(),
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
            let body_note = match &ob.body_result_expr {
                Some(_) => "the function body's return expression",
                None => "an unmodeled function body (loops / branches / calls)",
            };
            format!(
                "{} (in {}). Given the declared @requires and {}, Z3 found \
                inputs for which @ensures does not hold. Two ways to fix: \
                (a) strengthen @requires to exclude the counterexample, \
                or (b) weaken @ensures to match what the body actually \
                computes. The runtime check stays in until then.",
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
    }
}

fn hint_for_timeout(ob: &ContractObligation, budget_ms: u64) -> String {
    let kind_label = match ob.kind {
        ObligationKind::Requires => "@requires",
        ObligationKind::Ensures => "@ensures",
        ObligationKind::CallSite => "call-site precondition",
    };
    format!(
        "SMT timed out after {} ms on {}[{}] in {}. Try splitting the \
        clause into smaller conjuncts (each is discharged independently), \
        or raise --prove-budget=<ms>. The runtime check is still emitted.",
        budget_ms, kind_label, ob.index, ob.function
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
            PrimitiveType::F32 | PrimitiveType::F64 => "float",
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
            ) && expr_in_supported_subset(lhs)
                && expr_in_supported_subset(rhs)
        }
        Expr::Unary { op, operand, .. } => {
            matches!(op, UnaryOp::Neg | UnaryOp::Not) && expr_in_supported_subset(operand)
        }
        Expr::Paren { inner, .. } => expr_in_supported_subset(inner),
        _ => false,
    }
}

/// Typed environment for the bit-precise encoder: every parameter, plus
/// `result` for `@ensures`. `None` if any type can't be encoded, which
/// sends the obligation to the runtime tier.
pub(crate) fn build_env(ob: &ContractObligation) -> Option<bv::Env> {
    let mut env = bv::Env::new();
    for p in &ob.params {
        env.insert(p.name.clone(), bv::ty_for_label(&p.type_label)?);
    }
    if matches!(ob.kind, ObligationKind::Ensures)
        && let Some(rt) = ob.result_type.as_ref()
        && rt != "void"
    {
        env.insert("result".to_string(), bv::ty_for_label(rt)?);
    }
    Some(env)
}
