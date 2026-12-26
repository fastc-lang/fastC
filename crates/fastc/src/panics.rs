//! `@panics(never)` backed by proofs (#179, since 1.5).
//!
//! `@panics(never)` on a function claims that no execution that starts
//! in a state satisfying its `@requires` can trap. The claim is checked,
//! at every verification level, by listing every trap site the function
//! can reach and asking for each one to be proven unreachable:
//!
//! 1. **Its own code.** Every safety check (signed overflow, division by
//!    zero and `MIN / -1`, shift range, bounds) is a discharge
//!    obligation; so is every contract check its body runs (`@ensures`
//!    at each `return`, `@assert`, `@invariant`, refinement flows) and
//!    every call-site precondition. Each must be `proven`. Its own
//!    `@requires` are not trap sites: they are the claim's assumption,
//!    and callers are held to them by their call-site obligations.
//!    A body VIR does not model can't have its trap sites listed, so it
//!    fails the claim outright.
//! 2. **Its callees.** A user function it calls must itself be
//!    `@panics(never)`, and is then proven the same way (modular:
//!    the call-site obligations show the callee is entered within its
//!    `@requires`, under which its own claim holds). Prelude functions
//!    and functions the compiler generates are never discharged, so they
//!    are judged by their generated C: one is trap-free when its body has
//!    no trap call and everything it calls is trap-free (a callee's entry
//!    check counts, since nothing proves it from there).
//! 3. **The generated C.** After lowering, a `@panics(never)` function
//!    whose level removes proven checks (V2, V3) must have no trap call
//!    left in its body. This catches a trap no obligation describes (a
//!    defensive trap lowering adds, or a proven check lowering could not
//!    match to its proof); it should never fire when 1 passes.
//!
//! Outside the claim, and listed in the report as assumptions rather
//! than proven: `extern` (C) functions and the runtime's helpers, which
//! are trusted not to trap; `unsafe` code in library functions, where
//! checks are left out (what would trap elsewhere is undefined
//! behaviour there, as in C); allocation, which can fail (the allocator
//! returns null; what fastC code does about it is checked like any other
//! code); stack overflow; and termination (a function that loops
//! forever never traps either). See THREAT_MODEL.md.
//!
//! The pre-1.5 meaning, "reaches no explicit trap call", is
//! `@panics(no_explicit)` (checked in `crate::annotation_check`).
//!
//! **Stubs (#268, since 1.6).** A function marked `@stub` is an
//! unfinished implementation (in parallel development, a module another
//! agent has not delivered yet). Its claim is *deferred*, not checked:
//! the verdict lists one `stub` site and no error is raised. A claim
//! whose only blocking sites are calls to deferred claims is deferred
//! too, so a caller is never reported as proven on the strength of a
//! stub. Deferring removes nothing: a stub keeps every runtime check
//! (its contract obligations are reported as usual and are not proven),
//! and a build at V3, or a release build, fails while any `@stub` is left
//! (`crate::verify::stub_gate`), so a deferred claim can't ship.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::Span;
use crate::diag::CompileError;
use crate::discharge::{ContractObligation, DischargeReport, ObligationKind, SmtBackend, Status};
use crate::lower::{CExpr, CStmt};

/// C functions (runtime helpers, macros and libc) a call to which is a
/// trap. Every runtime helper that can trap is listed; a test checks the
/// list against `runtime/fastc_runtime.h`.
pub const TRAP_CALLS: &[&str] = &[
    "fc_trap",
    "fc_contract_fail",
    "fc_abort",
    "fc_shl",
    "fc_shr",
    "fc_os_entropy_fill",
    "fc_secure_u64",
    "fc_prelude_trap",
    "abort",
    "exit",
    "_Exit",
    "quick_exit",
];

/// The trap lowering puts at the end of a non-void body that can reach
/// its end without a `return`, as recorded in [`CFacts::traps`].
pub const FALLS_OFF_END: &str = "fc_trap (the body can reach its end without a return)";

/// C allocation functions: they return null on failure rather than trap,
/// or (the prelude's `fc_alloc_array` / `fc_resize_array`, since 1.5)
/// trap when the allocation fails or its size overflows. Either way a
/// call is listed as the assumption "allocation", not as a trap. So is
/// `fc_capacity_overflow` (since 1.6): a container asked for more
/// elements than any allocation could hold.
pub const ALLOC_CALLS: &[&str] = &[
    "fc_alloc",
    "fc_malloc",
    "fc_realloc",
    "fc_alloc_array",
    "fc_resize_array",
    "fc_capacity_overflow",
    "fc_try_alloc_array",
    "fc_try_resize_array",
    "malloc",
    "calloc",
    "realloc",
    "aligned_alloc",
];

/// Runtime helpers that trap only on a null C string (since 1.5): the
/// prelude's C-string readers check what they are given. A call is
/// listed as a runtime assumption, as the C-string functions themselves
/// were before (they crashed instead).
pub const CSTR_CHECKS: &[&str] = &["fc_cstr_check", "fc_cstr_check_len"];

/// What lowering saw of one function's C, for the trap analysis.
#[derive(Debug, Clone, Default)]
pub struct CFacts {
    pub stack_limit: Option<u64>,
    /// Name of the function in the C output.
    pub c_name: String,
    /// The declaration's span (empty for a generated function).
    pub span: Span,
    /// Declared `@panics(never)`.
    pub never: bool,
    /// User code (not the prelude, not generated by the compiler): its
    /// obligations are in the discharge report.
    pub user: bool,
    /// Its level removes proven checks (V2, V3), so a proven trap site
    /// leaves no trap in the C.
    pub elides_proven: bool,
    /// It checks something on entry (`@requires`, refined parameters).
    pub entry_checks: bool,
    /// A prelude function proven when fastC is built (RFC 0021,
    /// [`crate::prelude::is_proven_by_build`]): no check but its
    /// `@requires` is left in its C (unless `--keep-checks`), and every
    /// call it makes is proven to meet its callee's `@requires`.
    pub proven_by_build: bool,
    /// Trap calls in the body proper, after the entry checks: `fc_trap`,
    /// `fc_contract_fail: <message>`, ...
    pub traps: Vec<String>,
    /// C names of the functions it calls (trap calls excluded).
    pub calls: BTreeSet<String>,
    /// It calls through a function pointer.
    pub indirect: bool,
    /// It is an `unsafe fn` or has an `unsafe` block, where checks are
    /// left out: trusted, like C code.
    pub unsafe_code: bool,
    /// The level of program code (not the prelude), with a test held at
    /// V2 unless it declares a level (#190); `None` for the prelude. At
    /// V3 no runtime trap may remain in its C (RFC 0014).
    pub program_level: Option<crate::verify::VerifyLevel>,
}

impl CFacts {
    /// Record the calls and trap calls in `body` (the function body
    /// without its entry checks).
    pub fn scan(&mut self, body: &[CStmt]) {
        for s in body {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &CStmt) {
        match s {
            CStmt::VarDecl { init, .. } => {
                if let Some(e) = init {
                    self.expr(e);
                }
            }
            CStmt::Assign { lhs, rhs } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            CStmt::If { cond, then, else_ } => {
                self.expr(cond);
                self.scan(then);
                if let Some(b) = else_ {
                    self.scan(b);
                }
            }
            CStmt::While { cond, body } => {
                self.expr(cond);
                self.scan(body);
            }
            CStmt::For {
                init,
                cond,
                step,
                body,
            } => {
                if let Some(s) = init {
                    self.stmt(s);
                }
                if let Some(e) = cond {
                    self.expr(e);
                }
                if let Some(e) = step {
                    self.expr(e);
                }
                self.scan(body);
            }
            CStmt::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            CStmt::Expr(e) | CStmt::TailCall { call: e, .. } => self.expr(e),
            CStmt::Block(b) => self.scan(b),
            CStmt::Switch {
                expr,
                cases,
                default,
            } => {
                self.expr(expr);
                for (c, b) in cases {
                    self.expr(c);
                    self.scan(b);
                }
                if let Some(b) = default {
                    self.scan(b);
                }
            }
            CStmt::Goto(_)
            | CStmt::Label(_)
            | CStmt::Verbatim(_)
            | CStmt::Break
            | CStmt::Continue
            | CStmt::SourceMark { .. } => {}
        }
    }

    fn expr(&mut self, e: &CExpr) {
        match e {
            CExpr::Call { func, args } => {
                match func.as_ref() {
                    CExpr::Ident(name) if TRAP_CALLS.contains(&name.as_str()) => {
                        let what = match args.first() {
                            Some(CExpr::StringLit(msg)) => format!("{}: {}", name, msg),
                            _ => name.clone(),
                        };
                        self.traps.push(what);
                    }
                    // The overflow tests (`__builtin_add_overflow`) compute;
                    // the trap they guard is a separate `fc_trap` call.
                    CExpr::Ident(name) if name.starts_with("__builtin_") => {}
                    CExpr::Ident(name) => {
                        self.calls.insert(name.clone());
                    }
                    other => {
                        self.indirect = true;
                        self.expr(other);
                    }
                }
                for a in args {
                    self.expr(a);
                }
            }
            CExpr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            CExpr::Unary { operand, .. } => self.expr(operand),
            CExpr::Field { base, .. } => self.expr(base),
            CExpr::Deref(e) | CExpr::AddrOf(e) | CExpr::Paren(e) => self.expr(e),
            CExpr::Index { base, index } => {
                self.expr(base);
                self.expr(index);
            }
            CExpr::Cast { expr, .. } => self.expr(expr),
            CExpr::Compound { fields, .. } => {
                for (_, e) in fields {
                    self.expr(e);
                }
            }
            CExpr::InitList(items) => {
                for e in items {
                    self.expr(e);
                }
            }
            CExpr::IntLit(_)
            | CExpr::FloatLit(_)
            | CExpr::BoolLit(_)
            | CExpr::StringLit(_)
            | CExpr::Ident(_)
            | CExpr::SizeOf(_) => {}
        }
    }
}

/// A trap site that blocks a `@panics(never)` claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrapSite {
    /// `overflow`, `div_by_zero`, `bounds`, `shift`, `ensures`, `assert`,
    /// `invariant_entry`, `invariant_preserved`, `refinement`,
    /// `call_site`, `callee`, `indirect_call`, `unmodelled_body` or
    /// `generated_c`.
    pub kind: &'static str,
    /// The obligation ID, for an obligation.
    pub id: Option<String>,
    /// The operation, clause or callee.
    pub goal: String,
    /// `runtime`, `unknown`, `disproved` (an obligation's status),
    /// `not_never` (a user callee without the annotation), `not_proven`
    /// (a `@panics(never)` callee whose own claim is not proven),
    /// `may_trap` (a library callee, an indirect call, a trap in the C),
    /// `not_modelled`, or [`STUB_STATUS`] (the function is a `@stub`, or
    /// calls one, so the claim is deferred, #268).
    pub status: &'static str,
    /// Why, in a sentence.
    pub detail: String,
    /// Inputs that reach the trap, when Z3 found some.
    pub counterexample: BTreeMap<String, String>,
    pub span: Span,
}

impl TrapSite {
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "kind": self.kind,
            "goal": self.goal,
            "status": self.status,
            "detail": self.detail,
        });
        if let Some(id) = &self.id {
            v["id"] = id.clone().into();
        }
        if !self.counterexample.is_empty() {
            v["counterexample"] = serde_json::Value::Object(
                self.counterexample
                    .iter()
                    .map(|(k, val)| {
                        (
                            k.clone(),
                            serde_json::from_str(val).unwrap_or_else(|_| val.clone().into()),
                        )
                    })
                    .collect(),
            );
        }
        v
    }

    /// One line: `PO-.. overflow `a + b`: runtime (counterexample a=1 b=2)`.
    pub fn describe(&self) -> String {
        let mut s = String::new();
        if let Some(id) = &self.id {
            s.push_str(id);
            s.push(' ');
        }
        s.push_str(&format!("{} `{}`: {}", self.kind, self.goal, self.detail));
        if !self.counterexample.is_empty() {
            let cx: Vec<String> = self
                .counterexample
                .iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect();
            s.push_str(&format!(" (counterexample {})", cx.join(" ")));
        }
        s
    }
}

/// The status of a trap site that defers a claim rather than fails it: the
/// function is a `@stub`, or a callee's claim is deferred (#268).
pub const STUB_STATUS: &str = "stub";

/// The verdict on one `@panics(never)` function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnPanics {
    /// Mangled name (`mod__fn`).
    pub function: String,
    pub span: Span,
    /// Every trap site it can reach is proven unreachable.
    pub proven: bool,
    /// The trap sites that are not.
    pub blocking: Vec<TrapSite>,
    /// What the claim relies on without proof: `allocation` when an
    /// allocator is reached, `runtime: fc_...` for each runtime helper,
    /// `ffi: name` for each other C function reached, and `unsafe: name`
    /// for each library function with `unsafe` code (whose checks are
    /// left out) it reaches.
    pub assumes: Vec<String>,
    /// The function implements a spec (`@implements`): its
    /// `@panics(never)` is the spec's, so the help on a blocking site never
    /// suggests dropping it or adding a `@requires` ([`TrapSite::hint`]).
    pub spec_bound: bool,
}

impl FnPanics {
    /// Deferred, not failed (#268): every site that blocks the claim is a
    /// `@stub` (the function itself, or a callee whose claim is deferred).
    /// A deferred claim fails no build below V3; V3 and release builds
    /// fail on the stub itself.
    pub fn deferred(&self) -> bool {
        !self.proven
            && !self.blocking.is_empty()
            && self.blocking.iter().all(|b| b.status == STUB_STATUS)
    }

    /// `{"function", "status": "proven" | "not_proven" | "deferred",
    /// "blocking", "assumes"}`; each blocking site has a `help` (since
    /// 1.6), and `spec_bound` is true for a function implementing a spec.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "function": self.function,
            "status": if self.proven {
                "proven"
            } else if self.deferred() {
                "deferred"
            } else {
                "not_proven"
            },
            "blocking": self
                .blocking
                .iter()
                .map(|b| {
                    let mut j = b.to_json();
                    j["help"] = b.hint(self.spec_bound).into();
                    j
                })
                .collect::<Vec<_>>(),
            "assumes": self.assumes,
        });
        if self.spec_bound {
            v["spec_bound"] = true.into();
        }
        v
    }
}

fn display(mangled: &str) -> String {
    crate::prove::display_name(mangled)
}

/// Which functions may trap, by mangled name, with the reason: judged by
/// their generated C, which is how library functions (prelude and
/// compiler-generated) are judged. Least fixpoint: a function traps when
/// its body has a trap call or an indirect call, or it calls a function
/// that traps or checks something on entry. A `@panics(never)` user
/// function is taken at its word (it is proven separately).
pub fn library_traps(all: &BTreeMap<String, CFacts>) -> BTreeMap<String, String> {
    let by_c: BTreeMap<&str, (&String, &CFacts)> = all
        .iter()
        .map(|(m, f)| (f.c_name.as_str(), (m, f)))
        .collect();
    let mut traps: BTreeMap<String, String> = BTreeMap::new();
    for (m, f) in all {
        if let Some(t) = f.traps.first() {
            traps.insert(m.clone(), format!("its body calls `{}`", t));
        } else if f.indirect {
            traps.insert(m.clone(), "it calls through a function pointer".to_string());
        }
    }
    loop {
        let mut changed = false;
        for (m, f) in all {
            if traps.contains_key(m) {
                continue;
            }
            // A verified user function reached from library code traps
            // only through its entry checks.
            if f.user && f.never {
                continue;
            }
            for c in &f.calls {
                let Some((cm, cf)) = by_c.get(c.as_str()) else {
                    continue;
                };
                // A prelude function proven when fastC is built meets the
                // entry checks of the prelude functions it calls (proven);
                // not those of a user function a specialisation of it
                // reaches (a user `Ord` impl `vec::binary_search` calls),
                // and a callee that traps elsewhere still traps.
                let met = f.proven_by_build && !cf.user;
                let why = if cf.entry_checks && !met {
                    Some(format!(
                        "it calls `{}`, which checks its arguments on entry",
                        display(cm)
                    ))
                } else if traps.contains_key(*cm) && !(cf.user && cf.never) {
                    Some(format!("it calls `{}`, which may trap", display(cm)))
                } else {
                    None
                };
                if let Some(why) = why {
                    traps.insert(m.clone(), why);
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            return traps;
        }
    }
}

/// The C functions outside the program that `start` reaches through
/// library functions (not through other `@panics(never)` functions,
/// whose own report lists theirs).
/// Also returns the library functions with `unsafe` code it reaches
/// (C names): their checks are left out, so they are trusted too.
fn externals(
    start: &CFacts,
    by_c: &BTreeMap<&str, &CFacts>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut out = BTreeSet::new();
    let mut unsafe_fns = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut work: Vec<&CFacts> = vec![start];
    while let Some(f) = work.pop() {
        if !seen.insert(f.c_name.clone()) {
            continue;
        }
        for c in &f.calls {
            match by_c.get(c.as_str()) {
                Some(cf) if cf.user && cf.never => {}
                Some(cf) => {
                    if cf.unsafe_code {
                        unsafe_fns.insert(c.clone());
                    }
                    work.push(cf);
                }
                None => {
                    out.insert(c.clone());
                }
            }
        }
    }
    (out, unsafe_fns)
}

fn site(ob: &ContractObligation, counterexample: BTreeMap<String, String>) -> TrapSite {
    let (status, detail) = match &ob.status {
        Status::Runtime { reason } => ("runtime", format!("not proven: {}", reason)),
        Status::Unknown { reason, .. } => ("unknown", format!("not decided: {}", reason)),
        Status::Disproved { .. } => (
            "disproved",
            "Z3 found inputs within @requires that reach it".to_string(),
        ),
        Status::Proven { .. } => ("proven", String::new()),
    };
    let detail = if ob.kind.is_safety_check() && !counterexample.is_empty() {
        "Z3 found inputs within @requires that make it fire".to_string()
    } else {
        detail
    };
    TrapSite {
        kind: ob.kind.as_str(),
        id: Some(ob.id.clone()),
        goal: crate::fmt::expr_to_source(&ob.expr),
        status,
        detail,
        counterexample,
        span: ob.span.clone(),
    }
}

/// The counterexample for an unproven obligation: its model when it is
/// disproved; for a safety check (never "disproved"), its query re-run.
fn counterexample(
    ob: &ContractObligation,
    smt: Option<&SmtBackend>,
    timeout_ms: u64,
    cache_root: Option<&std::path::Path>,
) -> BTreeMap<String, String> {
    if let Status::Disproved { model, .. } = &ob.status {
        return model.clone();
    }
    if !ob.kind.is_safety_check() || !matches!(ob.status, Status::Runtime { .. }) {
        return BTreeMap::new();
    }
    let Some(smt) = smt.filter(|s| s.is_available()) else {
        return BTreeMap::new();
    };
    match &ob.vc {
        Ok(_) => match smt.try_discharge(ob, timeout_ms, cache_root) {
            crate::discharge::SmtResult::Failed { model, .. } => model,
            _ => BTreeMap::new(),
        },
        Err(_) => BTreeMap::new(),
    }
}

/// Where each function first calls each callee, by (caller, callee)
/// mangled names: diagnostics about a callee point at the call.
pub fn call_spans(file: &crate::ast::File) -> BTreeMap<(String, String), Span> {
    fn walk(
        items: &[crate::ast::Item],
        path: &mut Vec<String>,
        out: &mut BTreeMap<(String, String), Span>,
    ) {
        for item in items {
            match item {
                crate::ast::Item::Fn(f) => {
                    let caller = if path.is_empty() {
                        f.name.clone()
                    } else {
                        format!("{}__{}", path.join("__"), f.name)
                    };
                    let mut exprs = Vec::new();
                    crate::vir::lower::exprs_of_body(f, &mut exprs);
                    for e in exprs {
                        crate::vir::lower::visit(e, &mut |x| {
                            if let crate::ast::Expr::Call { callee, span, .. } = x
                                && let crate::ast::Expr::Ident { name, .. } = callee.as_ref()
                            {
                                out.entry((caller.clone(), name.replace("::", "__")))
                                    .or_insert_with(|| span.clone());
                            }
                        });
                    }
                }
                crate::ast::Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// Solver settings for re-running a check's query for its counterexample.
pub struct Solver<'a> {
    pub smt: Option<&'a SmtBackend>,
    /// Call spans ([`call_spans`]), to point a callee diagnostic at the call.
    pub calls: Option<&'a BTreeMap<(String, String), Span>>,
    pub timeout_ms: u64,
    pub cache_root: Option<&'a std::path::Path>,
}

/// The verdict on every `@panics(never)` user function, from the
/// discharge report and the facts lowering recorded (by mangled name).
pub fn analyze(
    report: &DischargeReport,
    facts: &BTreeMap<String, CFacts>,
    solver: &Solver<'_>,
) -> Vec<FnPanics> {
    let lib = library_traps(facts);
    let by_c: BTreeMap<&str, (&String, &CFacts)> = facts
        .iter()
        .map(|(m, f)| (f.c_name.as_str(), (m, f)))
        .collect();
    let by_c_facts: BTreeMap<&str, &CFacts> = by_c.iter().map(|(k, (_, f))| (*k, *f)).collect();
    let mut out = Vec::new();
    // A run that proved the prelude's `@verify(V3)` functions
    // (`DischargeConfig::prove_prelude`) checks their claims too.
    let claimed = |f: &CFacts| f.user || (report.prelude_proved && f.proven_by_build);
    for (name, f) in facts.iter().filter(|(_, f)| claimed(f) && f.never) {
        // A `@stub` (#268): the claim waits for the implementation.
        if report.stubs.contains_key(name) {
            out.push(FnPanics {
                function: name.clone(),
                span: f.span.clone(),
                proven: false,
                blocking: vec![TrapSite {
                    kind: "stub",
                    id: None,
                    goal: display(name),
                    status: STUB_STATUS,
                    detail: "the function is a @stub: its @panics(never) is checked once it is \
                             implemented and the @stub mark removed; until then its runtime \
                             checks stay in, and V3 and release builds fail on it"
                        .to_string(),
                    counterexample: BTreeMap::new(),
                    span: f.span.clone(),
                }],
                assumes: Vec::new(),
                spec_bound: report.spec_bound.contains(name),
            });
            continue;
        }
        let mut blocking = Vec::new();
        if let Some(why) = report
            .unmodelled
            .get(name)
            .filter(|_| !crate::fault::active("panics-unmodelled-ok"))
        {
            blocking.push(TrapSite {
                kind: "unmodelled_body",
                id: None,
                goal: display(name),
                status: "not_modelled",
                detail: format!(
                    "the verifier does not model this body ({}), so its trap sites can't be \
                     listed",
                    why
                ),
                counterexample: BTreeMap::new(),
                span: f.span.clone(),
            });
        }
        let unproven = |o: &&ContractObligation| {
            !matches!(o.status, Status::Proven { .. }) && o.kind != ObligationKind::Requires
        };
        for ob in report
            .checks
            .iter()
            .filter(|o| &o.function == name && !crate::fault::active("panics-checks-ignored"))
            .chain(
                report
                    .obligations
                    .iter()
                    .filter(|o| &crate::verify::owner(o) == name),
            )
            .filter(unproven)
        {
            let cx = counterexample(ob, solver.smt, solver.timeout_ms, solver.cache_root);
            blocking.push(site(ob, cx));
        }
        if f.indirect {
            blocking.push(TrapSite {
                kind: "indirect_call",
                id: None,
                goal: display(name),
                status: "may_trap",
                detail: "it calls through a function pointer, whose target can't be checked"
                    .to_string(),
                counterexample: BTreeMap::new(),
                span: f.span.clone(),
            });
        }
        for c in &f.calls {
            let Some((cm, cf)) = by_c.get(c.as_str()) else {
                continue;
            };
            let at = solver
                .calls
                .and_then(|m| m.get(&(name.clone(), (*cm).clone())))
                .cloned()
                .unwrap_or_else(|| f.span.clone());
            if claimed(cf) {
                if !cf.never && !crate::fault::active("panics-callee-not-never-ok") {
                    blocking.push(TrapSite {
                        kind: "callee",
                        id: None,
                        goal: display(cm),
                        status: "not_never",
                        detail: format!(
                            "it calls `{}`, which is not @panics(never): add the annotation \
                             there too, so its trap sites are proven as well",
                            display(cm)
                        ),
                        counterexample: BTreeMap::new(),
                        span: at.clone(),
                    });
                }
            } else if let Some(why) = lib
                .get(*cm)
                .filter(|_| !crate::fault::active("panics-library-callee-ok"))
            {
                blocking.push(TrapSite {
                    kind: "callee",
                    id: None,
                    goal: display(cm),
                    status: "may_trap",
                    detail: format!(
                        "it calls `{}`, which may trap: {} (library functions are not \
                         verified; they keep their checks)",
                        display(cm),
                        why
                    ),
                    counterexample: BTreeMap::new(),
                    span: at.clone(),
                });
            }
        }
        // A non-void body that can reach its end traps there, at every
        // level; VIR does not model that path.
        if f.traps.iter().any(|t| t == FALLS_OFF_END)
            && !crate::fault::active("panics-missing-return-ok")
        {
            blocking.push(TrapSite {
                kind: "missing_return",
                id: None,
                goal: display(name),
                status: "may_trap",
                detail: "the body can reach its end without a `return`, and a non-void \
                         function traps there"
                    .to_string(),
                counterexample: BTreeMap::new(),
                span: f.span.clone(),
            });
        }
        // The generated C must agree: no trap left once proven checks go.
        if blocking.is_empty() && f.elides_proven {
            for t in &f.traps {
                blocking.push(TrapSite {
                    kind: "generated_c",
                    id: None,
                    goal: t.clone(),
                    status: "may_trap",
                    detail: "the generated C still traps here, though no unproven obligation \
                             explains it (a check lowering adds on its own, or a proven check \
                             lowering could not match to its proof)"
                        .to_string(),
                    counterexample: BTreeMap::new(),
                    span: f.span.clone(),
                });
            }
        }
        let mut assumes: Vec<String> = Vec::new();
        let (ext, unsafe_fns) = externals(f, &by_c_facts);
        if ext.iter().any(|e| ALLOC_CALLS.contains(&e.as_str())) {
            assumes.push("allocation".to_string());
        }
        assumes.extend(
            ext.into_iter()
                .filter(|e| !ALLOC_CALLS.contains(&e.as_str()))
                .map(|e| {
                    if e.starts_with("fc_") {
                        format!("runtime: {}", e)
                    } else {
                        format!("ffi: {}", e)
                    }
                }),
        );
        assumes.extend(unsafe_fns.iter().map(|c| {
            let name = by_c.get(c.as_str()).map_or(c.clone(), |(m, _)| display(m));
            format!("unsafe: {}", name)
        }));
        out.push(FnPanics {
            function: name.clone(),
            span: f.span.clone(),
            proven: blocking.is_empty(),
            blocking,
            assumes,
            spec_bound: report.spec_bound.contains(name),
        });
    }
    // A claim rests on its `@panics(never)` callees' claims: one whose
    // callee's claim is not proven is not proven either (to a fixpoint).
    if crate::fault::active("panics-no-propagation") {
        return out;
    }
    loop {
        // Failing claims, and whether each is only deferred (#268).
        let failing: BTreeMap<String, bool> = out
            .iter()
            .filter(|v| !v.proven)
            .map(|v| (v.function.clone(), v.deferred()))
            .collect();
        let mut changed = false;
        // A deferred claim is revisited too: a callee that turns out to
        // fail for real must fail it, not leave it deferred.
        for v in out.iter_mut().filter(|v| {
            (v.proven || (v.deferred() && !crate::fault::active("panics-stub-hides-failures")))
                && !report.stubs.contains_key(&v.function)
        }) {
            let Some(f) = facts.get(&v.function) else {
                continue;
            };
            let listed = |v: &FnPanics, callee: &str| {
                v.blocking
                    .iter()
                    .any(|b| b.kind == "callee" && b.goal == display(callee))
            };
            let bad: Vec<(String, bool)> = f
                .calls
                .iter()
                .filter_map(|c| {
                    by_c.get(c.as_str())
                        .filter(|(m, _)| *m != &v.function)
                        .and_then(|(m, _)| failing.get(*m).map(|d| ((*m).clone(), *d)))
                })
                .collect();
            // A callee that really fails is reported before one that is
            // only deferred, so a stub never hides a failure.
            let pick = match bad.iter().find(|(c, deferred)| !deferred && !listed(v, c)) {
                Some(b) => Some(b.clone()),
                None if v.proven => bad.first().cloned(),
                None => None,
            };
            if let Some((callee, deferred)) = pick {
                let at = solver
                    .calls
                    .and_then(|m| m.get(&(v.function.clone(), callee.clone())))
                    .cloned()
                    .unwrap_or_else(|| v.span.clone());
                v.blocking.push(if deferred {
                    TrapSite {
                        kind: "callee",
                        id: None,
                        goal: display(&callee),
                        status: STUB_STATUS,
                        detail: format!(
                            "it calls `{}`, whose @panics(never) waits for a @stub to be \
                             implemented, so this claim is deferred too",
                            display(&callee)
                        ),
                        counterexample: BTreeMap::new(),
                        span: at,
                    }
                } else {
                    TrapSite {
                        kind: "callee",
                        id: None,
                        goal: display(&callee),
                        status: "not_proven",
                        detail: format!(
                            "it calls `{}`, whose @panics(never) is not proven",
                            display(&callee)
                        ),
                        counterexample: BTreeMap::new(),
                        span: at,
                    }
                });
                v.proven = false;
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

/// One diagnostic per trap site blocking a `@panics(never)` claim. `Ok`
/// when every claim is proven.
pub fn gate(verdicts: &[FnPanics], source: &str) -> Result<(), CompileError> {
    let mut errors = Vec::new();
    // A deferred claim (#268) is not an error: V3 and release builds fail
    // on the `@stub` itself (`crate::verify::stub_gate`).
    for v in verdicts.iter().filter(|v| !v.proven && !v.deferred()) {
        // Its sites that only wait for a stub are not why it fails.
        for b in v.blocking.iter().filter(|b| b.status != STUB_STATUS) {
            let span = crate::diag::files::clamp_span(&b.span, source);
            errors.push(CompileError::verification(
                format!(
                    "`{}` is @panics(never), but a trap may be reachable: {}",
                    display(&v.function),
                    b.describe()
                ),
                span,
                source,
                b.hint(v.spec_bound),
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

impl TrapSite {
    /// What to do about this site. With `spec_bound` (the function
    /// implements a spec, whose `@panics(never)` and `@requires` it can't
    /// change) only body changes are suggested, and otherwise reporting to
    /// the spec's owner; elsewhere, dropping `@panics(never)` is named only
    /// as a contract change to ask about.
    pub fn hint(&self, spec_bound: bool) -> String {
        let last = if spec_bound {
            "@panics(never) comes from the spec: if no body avoids the trap, stop and report \
             it to the spec's owner"
        } else {
            "dropping @panics(never) is a contract change: ask before you do"
        };
        let what = match self.kind {
            "callee" if self.status == "not_proven" => {
                return "make the callee's @panics(never) hold first (its own errors say how)"
                    .to_string();
            }
            "callee" if self.status == "not_never" => {
                "mark the callee @panics(never) (it is then proven too)"
            }
            "callee" => {
                "avoid the call: library functions keep their runtime checks, so they can \
                 trap. Read the data another way (a `slice(u8)` and `at(s, i)` under a bound \
                 the verifier proves, for example)"
            }
            "unmodelled_body" => {
                "simplify the body to what the verifier models (see docs/vir.md: loops need \
                 @invariant)"
            }
            "indirect_call" => "call the function directly",
            "missing_return" => {
                "end every path through the body with a `return` (give the last `if` an \
                 `else`)"
            }
            "generated_c" => {
                return "report this as a bug: every trap in a @panics(never) function should \
                        have an obligation"
                    .to_string();
            }
            "call_site" if spec_bound => "guard the call so the callee's precondition holds",
            "call_site" => {
                "strengthen this function's @requires so the callee's precondition holds, or \
                 guard the call"
            }
            _ if spec_bound && !self.counterexample.is_empty() => {
                "guard the operation so the counterexample's inputs can't reach it"
            }
            _ if !self.counterexample.is_empty() => {
                "guard the operation, or add a @requires that excludes the counterexample"
            }
            _ if spec_bound => {
                "guard the operation, or add loop @invariant clauses, so the verifier can prove \
                 the trap unreachable (install z3 if it is missing)"
            }
            _ => {
                "guard the operation or strengthen @requires so the verifier can prove the trap \
                 unreachable (install z3 if it is missing)"
            }
        };
        format!("{}; {}", what, last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A site's help never suggests dropping the claim as the fix, and for
    /// a spec implementation never a `@requires` either.
    #[test]
    fn site_help_is_spec_aware() {
        let site = |kind: &'static str, status: &'static str, cx: bool| TrapSite {
            kind,
            id: None,
            goal: "g".into(),
            status,
            detail: String::new(),
            counterexample: if cx {
                BTreeMap::from([("a".to_string(), "1".to_string())])
            } else {
                BTreeMap::new()
            },
            span: 0..0,
        };
        for s in [
            site("callee", "may_trap", false),
            site("call_site", "runtime", false),
            site("overflow", "runtime", true),
            site("overflow", "runtime", false),
            site("unmodelled_body", "not_modelled", false),
            site("indirect_call", "may_trap", false),
        ] {
            let own = s.hint(false);
            assert!(!own.contains("or drop @panics(never)"), "{own}");
            assert!(own.contains("ask before"), "{own}");
            let spec = s.hint(true);
            assert!(!spec.contains("@requires"), "{spec}");
            assert!(spec.contains("spec's owner"), "{spec}");
        }
        let v = FnPanics {
            function: "f".into(),
            span: 0..0,
            proven: false,
            blocking: vec![site("callee", "may_trap", false)],
            assumes: Vec::new(),
            spec_bound: true,
        };
        let j = v.to_json();
        assert_eq!(j["spec_bound"], true);
        assert!(
            j["blocking"][0]["help"]
                .as_str()
                .unwrap()
                .contains("avoid the call")
        );
    }

    /// Every runtime helper that can trap is in [`TRAP_CALLS`]: a helper
    /// missing from it would be taken for a trap-free C function.
    #[test]
    fn trap_calls_cover_the_runtime_header() {
        let header = crate::runtime::HEADER;
        let traps = [
            "fc_trap()",
            "fc_abort()",
            "abort()",
            "exit(",
            "fc_contract_fail(",
        ];
        let mut missing = Vec::new();
        let mut rest = header;
        while let Some(i) = rest.find("static inline ") {
            rest = &rest[i + "static inline ".len()..];
            let Some(open) = rest.find('(') else { break };
            // `fc_shl_##N` in a macro is called as `fc_shl`.
            let ident = rest[..open].rsplit([' ', '*']).next().unwrap_or("");
            let name = ident.split("_##").next().unwrap_or(ident);
            // The body: up to the first `}` at the start of a line, or the
            // end of a macro.
            let end = rest.find("\n}").unwrap_or(rest.len());
            let body = &rest[..end];
            let body = body.split_once('{').map_or("", |(_, b)| b);
            if traps.iter().any(|t| body.contains(t))
                && !TRAP_CALLS.contains(&name)
                && !ALLOC_CALLS.contains(&name)
                && !CSTR_CHECKS.contains(&name)
            {
                missing.push(name.to_string());
            }
        }
        assert!(
            missing.is_empty(),
            "runtime helpers that trap: {:?}",
            missing
        );
    }

    fn facts(c_name: &str, traps: &[&str], calls: &[&str]) -> CFacts {
        CFacts {
            c_name: c_name.to_string(),
            traps: traps.iter().map(|t| t.to_string()).collect(),
            calls: calls.iter().map(|c| c.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn library_traps_propagate_through_calls_and_entry_checks() {
        let mut all = BTreeMap::new();
        all.insert("a".to_string(), facts("a", &["fc_trap"], &[]));
        all.insert("b".to_string(), facts("b", &[], &["a"]));
        all.insert("c".to_string(), facts("c", &[], &["b", "puts"]));
        all.insert("d".to_string(), facts("d", &[], &["puts"]));
        let mut e = facts("e", &[], &[]);
        e.entry_checks = true;
        all.insert("e".to_string(), e);
        all.insert("f".to_string(), facts("f", &[], &["e"]));
        // A cycle with no trap stays trap-free.
        all.insert("g".to_string(), facts("g", &[], &["h"]));
        all.insert("h".to_string(), facts("h", &[], &["g"]));
        let t = library_traps(&all);
        let trapping: Vec<&str> = t.keys().map(String::as_str).collect();
        assert_eq!(trapping, vec!["a", "b", "c", "f"]);
        assert!(
            t["f"].contains("checks its arguments on entry"),
            "{}",
            t["f"]
        );
    }

    #[test]
    fn scanning_finds_trap_calls_calls_and_indirect_calls() {
        let call = |f: CExpr, args: Vec<CExpr>| CExpr::Call {
            func: Box::new(f),
            args,
        };
        let body = vec![
            CStmt::If {
                cond: CExpr::BoolLit(true),
                then: vec![CStmt::Expr(call(
                    CExpr::Ident("fc_contract_fail".into()),
                    vec![CExpr::StringLit("PO-1: @ensures(x) in f".into())],
                ))],
                else_: None,
            },
            CStmt::Expr(call(CExpr::Ident("g".into()), vec![])),
            CStmt::Expr(call(CExpr::Ident("__builtin_add_overflow".into()), vec![])),
            CStmt::Expr(call(
                CExpr::Deref(Box::new(CExpr::Ident("fp".into()))),
                vec![],
            )),
        ];
        let mut f = CFacts::default();
        f.scan(&body);
        assert_eq!(f.traps, vec!["fc_contract_fail: PO-1: @ensures(x) in f"]);
        assert_eq!(f.calls.iter().collect::<Vec<_>>(), vec!["g"]);
        assert!(f.indirect);
    }
}
