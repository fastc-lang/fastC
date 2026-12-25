//! Termination obligations and verdicts (#294, RFC 0018).
//!
//! Every loop and every call around a recursive cycle of the call graph
//! gets obligations, which together say the function terminates:
//!
//! - **A loop with `@decreases(m)`**: `decreases_bound` (each component of
//!   `m` is defined and non-negative whenever the body starts) and
//!   `decreases_step` (from the start of the body to every back edge, `m`
//!   gets lexicographically smaller). Proven by Z3 over VIR, which needs
//!   the body modelled.
//! - **A loop without one** whose condition is a comparison `lo < hi`
//!   (or `<=`, `>`, `>=`, or the first conjunct of an `&&` that is one):
//!   `decreases_step` for the gap `hi - lo` (`crate::vir::MeasureKind::Gap`).
//!   A counted loop the syntactic rule ([`counted_loop`]) recognises is
//!   proven without VIR or Z3; any other goes to Z3.
//! - **A recursive function** (in a cycle of direct calls) with
//!   `@decreases(m)`: `decreases_bound` on entry (under its `@requires`)
//!   and `decreases_call` at each call to a function of its cycle (the
//!   callee's measure over the arguments is below the caller's on entry).
//!
//! Then each function's verdict ([`crate::termination::FnTermination`]):
//! proven when all of its own termination obligations are, it calls
//! nothing through a function pointer, and every function it calls is
//! proven too. `extern` functions are assumed to return (listed). The
//! prelude and the functions the discharge pass skips get no Z3 queries:
//! their loops count only when the syntactic rule proves them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::{
    ContractObligation, DischargeConfig, Lowered, ObligationKind, Program, Status, Tier,
    smt::SmtBackend,
};
use crate::ast::{
    self, BinOp, Block, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, Stmt,
};
use crate::termination::{Blocker, FnTermination};
use crate::verify::VerifyLevel;

/// What a call in a function body goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// A fastC function of the program, by mangled name.
    Fn(String),
    /// A C function declared in an `extern` block.
    Extern(String),
    /// Through a function pointer (a local or parameter).
    Indirect,
    /// Anything else the compiler lowers itself.
    Builtin,
}

impl Target {
    /// [`crate::db::units::BodyCall::kind`].
    fn code(&self) -> char {
        match self {
            Target::Fn(_) => 'f',
            Target::Extern(_) => 'e',
            Target::Indirect => 'i',
            Target::Builtin => 'b',
        }
    }
}

/// One call, where it is.
struct Call {
    target: Target,
    span: ast::Span,
    /// The call as written, for reports; `None` for a call of a body
    /// proven from its record (whose recursion obligations are recorded
    /// too).
    expr: Option<Expr>,
    /// The callee as written, `None` through a function pointer.
    name: Option<String>,
}

impl Call {
    fn record(&self) -> crate::db::units::BodyCall {
        crate::db::units::BodyCall {
            name: self.name.clone(),
            kind: self.target.code(),
            span: self.span.clone(),
            in_loop: false,
        }
    }
}

/// What a call to `name` (`None`: through a function pointer) goes to.
fn classify(name: Option<&str>, program: &Program<'_>, externs: &HashSet<String>) -> Target {
    let Some(name) = name else {
        return Target::Indirect;
    };
    let key = name.replace("::", "__");
    let last = name.rsplit("::").next().unwrap_or(name);
    if program.fns.contains_key(&key) {
        Target::Fn(key)
    } else if externs.contains(name) || externs.contains(last) {
        Target::Extern(last.to_string())
    } else {
        Target::Builtin
    }
}

/// Every loop statement in `b`, nested ones included, in source order.
fn loops_in<'a>(b: &'a Block, out: &mut Vec<&'a Stmt>) {
    crate::vir::lower::for_each_stmt_in_block(b, &mut |s| {
        if matches!(s, Stmt::While { .. } | Stmt::For { .. }) {
            out.push(s);
        }
    });
}

/// The names `f` declares: parameters and every local binding.
fn local_names(f: &FnDecl) -> HashSet<&str> {
    let mut out: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| match s {
        Stmt::Let { name, .. } | Stmt::GhostLet { name, .. } => {
            out.insert(name);
        }
        Stmt::For {
            init: Some(ForInit::Let { name, .. }),
            ..
        } => {
            out.insert(name);
        }
        Stmt::IfLet {
            name, else_name, ..
        } => {
            out.insert(name);
            if let Some(n) = else_name {
                out.insert(n);
            }
        }
        // A `match` arm's binders (RFC 0011): a call through one is
        // indirect.
        Stmt::Match { arms, .. } => {
            for arm in arms {
                out.extend(binders(&arm.pattern));
            }
        }
        _ => {}
    });
    out
}

/// The names a `match` pattern binds.
fn binders(p: &ast::Pattern) -> Vec<&str> {
    match &p.kind {
        ast::PatternKind::Variant {
            binders: Some(bs), ..
        } => bs.iter().map(String::as_str).collect(),
        ast::PatternKind::Tag {
            binder: Some(b), ..
        } => vec![b.as_str()],
        _ => Vec::new(),
    }
}

/// The names of every `extern` function of the file: as declared inside
/// their module (`m::f`) and bare.
fn extern_names(file: &File) -> HashSet<String> {
    fn walk(items: &[Item], path: &mut Vec<String>, out: &mut HashSet<String>) {
        for item in items {
            match item {
                Item::Extern(b) => {
                    for it in &b.items {
                        if let ast::ExternItem::Fn(p) = it {
                            out.insert(p.name.clone());
                            if !path.is_empty() {
                                out.insert(format!("{}::{}", path.join("::"), p.name));
                            }
                        }
                    }
                }
                Item::Mod(m) => {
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
    let mut out = HashSet::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// Every call in `f`'s body, classified.
fn calls_of(f: &FnDecl, program: &Program<'_>, externs: &HashSet<String>) -> Vec<Call> {
    let locals = local_names(f);
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    let mut out = Vec::new();
    for e in exprs {
        crate::vir::lower::visit(e, &mut |x| {
            let Expr::Call { callee, span, .. } = x else {
                return;
            };
            let name = match callee.as_ref() {
                Expr::Ident { name, .. } if !locals.contains(name.as_str()) => Some(name.clone()),
                _ => None,
            };
            out.push(Call {
                target: classify(name.as_deref(), program, externs),
                span: span.clone(),
                expr: Some(x.clone()),
                name,
            });
        });
    }
    out
}

/// The strongly connected components of the direct-call graph that are
/// cycles (more than one function, or one that calls itself): function
/// name to component index.
fn recursive_sccs(edges: &BTreeMap<String, BTreeSet<String>>) -> HashMap<String, usize> {
    // Tarjan's algorithm, iterative.
    let names: Vec<&String> = edges.keys().collect();
    let index_of: HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let n = names.len();
    let succ: Vec<Vec<usize>> = names
        .iter()
        .map(|name| {
            edges[*name]
                .iter()
                .filter_map(|c| index_of.get(c.as_str()).copied())
                .collect()
        })
        .collect();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut next = 0usize;
    let mut comp = vec![usize::MAX; n];
    let mut comps = 0usize;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        // (node, next successor position)
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&mut (v, ref mut pos)) = work.last_mut() {
            if *pos < succ[v].len() {
                let w = succ[v][*pos];
                *pos += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                work.pop();
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == index[v] {
                    while let Some(w) = stack.pop() {
                        on_stack[w] = false;
                        comp[w] = comps;
                        if w == v {
                            break;
                        }
                    }
                    comps += 1;
                }
            }
        }
    }
    let mut size = vec![0usize; comps];
    for &c in &comp {
        size[c] += 1;
    }
    let mut out = HashMap::new();
    for (i, name) in names.iter().enumerate() {
        let c = comp[i];
        let self_loop = succ[i].contains(&i);
        if size[c] > 1 || self_loop {
            out.insert((*name).clone(), c);
        }
    }
    out
}

/// The termination obligations and verdicts of a program. `skip` names
/// the functions the discharge pass does not prove (the prelude): they
/// get verdicts from the syntactic rule only, and no obligations.
pub(super) fn run(
    file: &File,
    program: &Program<'_>,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
    base: VerifyLevel,
    skip: &dyn Fn(&str) -> bool,
) -> (Vec<ContractObligation>, Vec<FnTermination>) {
    let externs = extern_names(file);
    // Each name once (a program resolve rejects can declare one twice).
    let mut seen = HashSet::new();
    let order: Vec<&String> = program.order.iter().filter(|n| seen.insert(*n)).collect();
    // A proof that elides unchanged modules (RFC 0015 phase 2): what an
    // elided body holds (its calls, loops, recursion and their
    // obligations) comes from its record. The record does not hold when
    // a recorded callee is no longer what it was, or the function's
    // recursive cycle changed.
    let elision = crate::db::units::elision().filter(|e| e.proving());
    let recorded = |lw: &Lowered<'_>| {
        elision
            .as_ref()
            .and_then(|e| e.get(lw.decl.span.start))
            .and_then(|e| e.prove.as_ref())
            .map(|p| &p.term)
    };
    let mut calls: BTreeMap<String, Vec<Call>> = BTreeMap::new();
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in order.iter().copied() {
        let lw = &program.fns[name];
        let cs = match recorded(lw) {
            Some(t) => t
                .calls
                .iter()
                .map(|c| {
                    let target = classify(c.name.as_deref(), program, &externs);
                    if target.code() != c.kind
                        && let Some(e) = &elision
                    {
                        e.mark_stale();
                    }
                    Call {
                        target,
                        span: c.span.clone(),
                        expr: None,
                        name: c.name.clone(),
                    }
                })
                .collect(),
            None => calls_of(lw.decl, program, &externs),
        };
        edges.insert(
            name.clone(),
            cs.iter()
                .filter_map(|c| match &c.target {
                    Target::Fn(g) => Some(g.clone()),
                    _ => None,
                })
                .collect(),
        );
        calls.insert(name.clone(), cs);
    }
    let sccs = recursive_sccs(&edges);
    // Each recursive cycle's functions, sorted.
    let mut cycles: HashMap<usize, Vec<String>> = HashMap::new();
    for (n, c) in &sccs {
        cycles.entry(*c).or_default().push(n.clone());
    }
    for members in cycles.values_mut() {
        members.sort();
    }
    let cycle_of = |name: &str| sccs.get(name).map(|c| cycles[c].clone());

    let confirm = Confirm {
        program,
        fns: std::cell::OnceCell::new(),
    };
    let mut obligations = Vec::new();
    let mut own: BTreeMap<String, FnTermination> = BTreeMap::new();
    for name in order.iter().copied() {
        let lw = &program.fns[name];
        let f = lw.decl;
        // The prelude's impl methods are lifted to free functions the
        // skip list does not name; their spans say where they come from.
        let user = !skip(name) && f.span.start < crate::diag::files::PRELUDE_BASE;
        let level = f.verify.map_or(base, |v| base.max(v));
        let mut v = FnTermination {
            function: name.clone(),
            span: f.span.clone(),
            user,
            claimed: f.claims_termination(),
            proven: true,
            blocking: Vec::new(),
            assumes: Vec::new(),
            loops: 0,
            loops_proven: 0,
            recursive: sccs.contains_key(name),
            level,
            is_test: f.is_test,
            trusted: false,
        };
        let mut mine: Vec<ContractObligation> = Vec::new();
        if let Some(t) = recorded(lw) {
            if (t.user != user || t.scc != cycle_of(name))
                && let Some(e) = &elision
            {
                e.mark_stale();
            }
            v.loops = t.loops;
            v.loops_proven = t.loops_proven;
            v.blocking = t.blocking.clone();
            mine = t.obligations.clone();
        } else {
            own_obligations(
                OwnInput {
                    name,
                    lw,
                    program,
                    calls: &calls[name],
                    sccs: &sccs,
                    user,
                    cfg,
                    smt,
                    confirm: &confirm,
                },
                &mut v,
                &mut mine,
            );
            if let Some(e) = &elision {
                e.note_termination(
                    f.span.start,
                    crate::db::units::ElidedTermination {
                        calls: calls[name].iter().map(Call::record).collect(),
                        user,
                        loops: v.loops,
                        loops_proven: v.loops_proven,
                        blocking: v.blocking.clone(),
                        scc: cycle_of(name),
                        obligations: mine.clone(),
                    },
                );
            }
        }
        // Calls through function pointers, and C functions.
        let mut ext = BTreeSet::new();
        for c in &calls[name] {
            match &c.target {
                Target::Indirect if !crate::fault::active("term-indirect-ok") => {
                    v.blocking.push(Blocker {
                        kind: "indirect_call",
                        id: None,
                        goal: crate::prove::display_name(name),
                        detail: "it calls through a function pointer, whose target can't be \
                                 checked"
                            .to_string(),
                        span: c.span.clone(),
                    });
                }
                Target::Extern(e) => {
                    ext.insert(format!("ffi: {}", e));
                }
                _ => {}
            }
        }
        v.assumes = ext.into_iter().collect();
        // A proof assumes the `@requires` on entry, which V0 does not
        // check.
        if user
            && level == VerifyLevel::V0
            && !f.requires.is_empty()
            && (v.loops > 0 || v.recursive)
        {
            v.blocking.push(Blocker {
                kind: "level",
                id: None,
                goal: crate::prove::display_name(name),
                detail: "it runs at V0, which does not check the @requires its termination \
                         proof assumes"
                    .to_string(),
                span: f.span.clone(),
            });
        }
        // A prelude function may state `@terminates` where the rules
        // can't prove it (a loop over a C string's bytes, say): the
        // prelude is trusted, and the claim is listed as an assumption.
        if !user && v.claimed {
            let before = v.blocking.len();
            v.blocking
                .retain(|b| !matches!(b.kind, "loop" | "recursion"));
            if v.blocking.len() != before {
                v.trusted = true;
                v.assumes.push(format!(
                    "prelude: {} (trusted @terminates)",
                    crate::prove::display_name(name)
                ));
            }
        }
        v.proven = v.blocking.is_empty();
        obligations.extend(mine);
        own.insert(name.clone(), v);
    }

    // A function terminates when its own obligations hold and every
    // function it calls terminates (to a fixpoint: a callee's failure
    // reaches its callers; a cycle is covered by its measures).
    if !crate::fault::active("term-callee-unchecked") {
        loop {
            let failing: BTreeSet<String> = own
                .values()
                .filter(|v| !v.proven)
                .map(|v| v.function.clone())
                .collect();
            let mut changed = false;
            for name in order.iter().copied() {
                let callee = calls[name].iter().find_map(|c| match &c.target {
                    Target::Fn(g) if failing.contains(g) && g != name => {
                        Some((g.clone(), c.span.clone()))
                    }
                    _ => None,
                });
                let v = own.get_mut(name).expect("verdict");
                if !v.proven {
                    continue;
                }
                if let Some((g, span)) = callee {
                    v.blocking.push(Blocker {
                        kind: "callee",
                        id: None,
                        goal: crate::prove::display_name(&g),
                        detail: format!(
                            "it calls `{}`, which is not proven to terminate",
                            crate::prove::display_name(&g)
                        ),
                        span,
                    });
                    v.proven = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    // What each verdict assumes, through its callees.
    let mut assumes: BTreeMap<String, BTreeSet<String>> = own
        .iter()
        .map(|(n, v)| (n.clone(), v.assumes.iter().cloned().collect()))
        .collect();
    loop {
        let mut changed = false;
        for name in order.iter().copied() {
            let mut add = BTreeSet::new();
            for g in &edges[name] {
                if let Some(a) = assumes.get(g) {
                    add.extend(a.iter().cloned());
                }
            }
            let mine = assumes.get_mut(name).expect("assumes");
            let before = mine.len();
            mine.extend(add);
            changed |= mine.len() != before;
        }
        if !changed {
            break;
        }
    }
    let verdicts = order
        .iter()
        .map(|n| {
            let mut v = own.remove(*n).expect("verdict");
            v.assumes = assumes.remove(*n).unwrap_or_default().into_iter().collect();
            v
        })
        .collect();
    (obligations, verdicts)
}

/// What [`own_obligations`] reads.
struct OwnInput<'a, 'p> {
    name: &'a str,
    lw: &'a Lowered<'p>,
    program: &'a Program<'p>,
    calls: &'a [Call],
    sccs: &'a HashMap<String, usize>,
    user: bool,
    cfg: &'a DischargeConfig,
    smt: Option<&'a SmtBackend>,
    confirm: &'a Confirm<'p>,
}

/// A function's own loops and recursion: their obligations (into `mine`,
/// for a user function), how many loops end, and their blockers (into
/// `v`).
fn own_obligations(
    input: OwnInput<'_, '_>,
    v: &mut FnTermination,
    mine: &mut Vec<ContractObligation>,
) {
    let OwnInput {
        name,
        lw,
        program,
        calls,
        sccs,
        user,
        cfg,
        smt,
        confirm,
    } = input;
    let f = lw.decl;
    // Loops.
    let mut loops = Vec::new();
    loops_in(&f.body, &mut loops);
    v.loops = loops.len();
    for (k, l) in loops.iter().enumerate() {
        let obs = loop_obligations(lw, l, k, user, cfg, smt, confirm);
        let terminates = loop_terminates(&obs, l);
        if terminates {
            v.loops_proven += 1;
        } else {
            let span = stmt_span(l);
            let why = obs
                .iter()
                .find_map(|o| match &o.status {
                    Status::Proven { .. } => None,
                    Status::Runtime { reason } | Status::Unknown { reason, .. } => {
                        Some(reason.clone())
                    }
                    Status::Disproved { reason, .. } => Some(reason.clone()),
                })
                .unwrap_or_else(|| "no measure the verifier proves".to_string());
            let why = why.strip_prefix("not proven: ").unwrap_or(&why).to_string();
            v.blocking.push(Blocker {
                kind: "loop",
                id: obs
                    .iter()
                    .find(|o| !matches!(o.status, Status::Proven { .. }))
                    .map(|o| o.id.clone()),
                goal: loop_label(l),
                detail: why,
                span,
            });
        }
        if user {
            mine.extend(obs);
        }
    }
    // Recursion.
    if let Some(&comp) = sccs.get(name) {
        let obs = recursion_obligations(lw, program, calls, sccs, comp, user, cfg, smt);
        for o in &obs {
            if !matches!(o.status, Status::Proven { .. }) {
                let detail = match &o.status {
                    Status::Runtime { reason } | Status::Unknown { reason, .. } => reason.clone(),
                    Status::Disproved { reason, .. } => reason.clone(),
                    Status::Proven { .. } => String::new(),
                };
                v.blocking.push(Blocker {
                    kind: "recursion",
                    id: Some(o.id.clone()),
                    goal: crate::fmt::expr_to_source(&o.expr),
                    detail,
                    span: o.span.clone(),
                });
            }
        }
        if user {
            mine.extend(obs);
        }
    }
}

/// The span of a loop statement.
fn stmt_span(s: &Stmt) -> ast::Span {
    match s {
        Stmt::While { span, .. } | Stmt::For { span, .. } => span.clone(),
        _ => 0..0,
    }
}

/// `while (i < n)` / `for (...; i < n; ...)`, for messages.
fn loop_label(s: &Stmt) -> String {
    match s {
        Stmt::While { cond, .. } => format!("while ({})", crate::fmt::expr_to_source(cond)),
        Stmt::For { cond, .. } => format!(
            "for (...; {}; ...)",
            cond.as_ref()
                .map(crate::fmt::expr_to_source)
                .unwrap_or_default()
        ),
        _ => String::new(),
    }
}

/// Does the loop terminate, by its obligations? An explicit measure
/// needs both of its obligations; an inferred one, its step. A loop the
/// syntactic rule proves has one proven step obligation.
fn loop_terminates(obs: &[ContractObligation], l: &Stmt) -> bool {
    let _ = l;
    let step = obs.iter().any(|o| {
        o.kind == ObligationKind::DecreasesStep && matches!(o.status, Status::Proven { .. })
    });
    let bound_ok = obs
        .iter()
        .filter(|o| o.kind == ObligationKind::DecreasesBound)
        .all(|o| matches!(o.status, Status::Proven { .. }));
    // The counted-loop rule proves the loop by its condition, whatever an
    // explicit measure says.
    let syntactic = obs.iter().any(|o| {
        o.kind == ObligationKind::DecreasesStep
            && o.detail.as_deref() == Some(COUNTED)
            && matches!(o.status, Status::Proven { .. })
    });
    syntactic || (step && bound_ok)
}

/// The `detail` of a loop proven by the counted-loop rule.
pub(crate) const COUNTED: &str = "counted loop";

/// A termination obligation, not yet run.
#[allow(clippy::too_many_arguments)]
fn obligation(
    lw: &Lowered<'_>,
    kind: ObligationKind,
    index: usize,
    expr: Expr,
    span: ast::Span,
    vc: Result<crate::vir::vc::Query, String>,
    detail: Option<String>,
) -> ContractObligation {
    let name = &lw.vir.name;
    ContractObligation {
        id: super::obligation_id(&format!("{}#term{}", name, index), kind, &expr),
        function: name.clone(),
        kind,
        index,
        expr,
        params: super::build_params(lw.decl),
        result_type: None,
        assumptions: Vec::new(),
        vc: vc.map(Arc::new),
        unsigned_param_names: Vec::new(),
        status: Status::Runtime {
            reason: "not proven".to_string(),
        },
        runtime_model: Default::default(),
        suggestion: None,
        level: VerifyLevel::default(),
        span,
        detail,
        assumes: Vec::new(),
        prelude_callee: false,
        solvers: Vec::new(),
        effort: None,
    }
}

/// `decreases(a, b)`, the goal text of a measure.
fn measure_expr(d: &ast::Decreases) -> Expr {
    Expr::Call {
        callee: Box::new(Expr::Ident {
            name: "decreases".to_string(),
            span: d.span.clone(),
        }),
        args: d.exprs.clone(),
        span: d.span.clone(),
    }
}

/// The obligations of the `k`-th loop of a function.
#[allow(clippy::too_many_arguments)]
fn loop_obligations(
    lw: &Lowered<'_>,
    l: &Stmt,
    k: usize,
    user: bool,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
    confirm: &Confirm<'_>,
) -> Vec<ContractObligation> {
    let (cond, decreases, span) = match l {
        Stmt::While {
            cond,
            decreases,
            span,
            ..
        } => (Some(cond), decreases, span),
        Stmt::For {
            cond,
            decreases,
            span,
            ..
        } => (cond.as_ref(), decreases, span),
        _ => return Vec::new(),
    };
    let vir_loop = lw
        .vir
        .body
        .as_ref()
        .ok()
        .and_then(|b| crate::vir::vc::find_loop(b, span));
    let mut out = Vec::new();
    // The counted-loop rule, first: no VIR, no solver.
    let counted = cfg.syntactic && counted_loop(lw, l).is_ok();
    match decreases {
        Some(d) => {
            let goal = measure_expr(d);
            let mut bound = obligation(
                lw,
                ObligationKind::DecreasesBound,
                k,
                goal.clone(),
                d.span.clone(),
                match vir_loop {
                    Some(_) if user => crate::vir::vc::loop_measure_query(&lw.vir, span, false),
                    Some(_) => Err("not proven: library code".into()),
                    None => Err(unmodelled(lw)),
                },
                Some(EXPLICIT.to_string()),
            );
            let mut step = obligation(
                lw,
                ObligationKind::DecreasesStep,
                k,
                goal,
                d.span.clone(),
                match vir_loop {
                    Some(_) if user => crate::vir::vc::loop_measure_query(&lw.vir, span, true),
                    Some(_) => Err("not proven: library code".into()),
                    None => Err(unmodelled(lw)),
                },
                Some(EXPLICIT.to_string()),
            );
            if user {
                prove_confirmed(&mut bound, cfg, smt, Some((confirm, span, true)));
                prove_confirmed(&mut step, cfg, smt, Some((confirm, span, false)));
            } else {
                not_run(&mut bound);
                not_run(&mut step);
            }
            out.push(bound);
            out.push(step);
            if counted && !matches!(step_status(&out), Some(true)) {
                // The loop still terminates, by its condition.
                let mut c = obligation(
                    lw,
                    ObligationKind::DecreasesStep,
                    k,
                    cond.cloned().unwrap_or(Expr::BoolLit {
                        value: true,
                        span: span.clone(),
                    }),
                    span.clone(),
                    Err("counted loop".into()),
                    Some(COUNTED.to_string()),
                );
                c.id = super::obligation_id(
                    &format!("{}#term{}c", lw.vir.name, k),
                    ObligationKind::DecreasesStep,
                    &c.expr,
                );
                c.status = Status::Proven {
                    tier: Tier::Syntactic,
                };
                out.push(c);
            }
        }
        None => {
            let goal = cond.cloned().unwrap_or(Expr::BoolLit {
                value: true,
                span: span.clone(),
            });
            let has_measure = vir_loop.is_some_and(|l| l.decreases.is_some());
            let mut step = obligation(
                lw,
                ObligationKind::DecreasesStep,
                k,
                goal,
                span.clone(),
                match vir_loop {
                    _ if counted => Err(COUNTED.into()),
                    Some(_) if !has_measure => Err(NO_MEASURE.into()),
                    Some(_) if user => crate::vir::vc::loop_measure_query(&lw.vir, span, true),
                    Some(_) => Err("not proven: library code".into()),
                    None if inferable(cond) => Err(unmodelled(lw)),
                    None => Err(NO_MEASURE.into()),
                },
                Some(if counted { COUNTED } else { INFERRED }.to_string()),
            );
            if counted {
                step.status = Status::Proven {
                    tier: Tier::Syntactic,
                };
            } else if user {
                prove_confirmed(&mut step, cfg, smt, Some((confirm, span, false)));
            } else {
                not_run(&mut step);
            }
            if matches!(&step.vc, Err(why) if why == NO_MEASURE) {
                step.detail = None;
                step.status = Status::Runtime {
                    reason: NO_MEASURE.to_string(),
                };
            }
            out.push(step);
        }
    }
    out
}

/// Could the condition give a measure (a comparison, or an `&&` chain
/// starting with one)?
fn inferable(cond: Option<&Expr>) -> bool {
    cond.is_some_and(|c| {
        matches!(
            first_conjunct(c),
            Expr::Binary {
                op: BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
                ..
            }
        )
    })
}

/// The `detail` of an obligation from a written `@decreases`: the V3
/// gate requires those.
pub const EXPLICIT: &str = "explicit measure";

/// The `detail` of a loop's obligation for the measure its condition
/// gives.
const INFERRED: &str = "inferred measure";

const NO_MEASURE: &str = "the loop has no @decreases, and its condition is not a comparison \
                          that gives one";

fn unmodelled(lw: &Lowered<'_>) -> String {
    match &lw.vir.body {
        Err(why) => format!("the verifier does not model this body ({})", why),
        Ok(_) => "the loop is not modelled".to_string(),
    }
}

/// Is the step obligation of `obs` proven?
fn step_status(obs: &[ContractObligation]) -> Option<bool> {
    obs.iter()
        .find(|o| o.kind == ObligationKind::DecreasesStep)
        .map(|o| matches!(o.status, Status::Proven { .. }))
}

/// Library code is not proven: its status says why.
fn not_run(ob: &mut ContractObligation) {
    ob.status = Status::Runtime {
        reason: match &ob.vc {
            Err(why) => why.clone(),
            Ok(_) => "not proven: library code".to_string(),
        },
    };
}

/// The obligations of a function in a recursive cycle: its measure on
/// entry, and at each call to its cycle.
#[allow(clippy::too_many_arguments)]
fn recursion_obligations(
    lw: &Lowered<'_>,
    program: &Program<'_>,
    calls: &[Call],
    sccs: &HashMap<String, usize>,
    comp: usize,
    user: bool,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
) -> Vec<ContractObligation> {
    let f = lw.decl;
    let name = &lw.vir.name;
    let mut out = Vec::new();
    let recursive_calls: Vec<(&String, &ast::Span, &Expr)> = calls
        .iter()
        .filter_map(|c| match &c.target {
            Target::Fn(g) if sccs.get(g) == Some(&comp) => c.expr.as_ref().map(|e| (g, &c.span, e)),
            _ => None,
        })
        .collect();
    if f.decreases.is_none() {
        // One obligation per recursive call, none provable.
        for (k, (g, span, call)) in recursive_calls.iter().enumerate() {
            let mut o = obligation(
                lw,
                ObligationKind::DecreasesCall,
                k,
                (*call).clone(),
                (*span).clone(),
                Err(format!(
                    "`{}` is recursive (it can call itself through `{}`) and has no \
                     @decreases",
                    crate::prove::display_name(name),
                    crate::prove::display_name(g)
                )),
                None,
            );
            not_run(&mut o);
            out.push(o);
        }
        return out;
    }
    if crate::fault::active("term-recursion-unchecked") {
        return out;
    }
    for (k, (g, span, call)) in recursive_calls.iter().enumerate() {
        let vc = (|| {
            if !user {
                return Err("not proven: library code".to_string());
            }
            let callee = program.fns.get(*g).ok_or("callee not found")?;
            let m = callee.vir.decreases.as_ref().ok_or_else(|| {
                format!(
                    "`{}` is in the same recursive cycle and has no @decreases",
                    crate::prove::display_name(g)
                )
            })?;
            let comps = crate::vir::vc::measure_components(m)?;
            let params: Vec<(usize, crate::vir::Var)> = callee
                .vir
                .params
                .iter()
                .filter(|p| {
                    comps
                        .iter()
                        .any(|c| crate::vir::vc::mentions(c, &p.var.name))
                })
                .map(|p| (p.index, p.var.clone()))
                .collect();
            let body = lw
                .vir
                .body
                .as_ref()
                .map_err(|why| format!("the verifier does not model this body ({})", why))?;
            if !has_call(body, span) {
                return Err(
                    "the call is not modelled (it sits in an expression the verifier \
                            leaves out)"
                        .to_string(),
                );
            }
            crate::vir::vc::call_measure_query(&lw.vir, span, &params, &comps)
        })();
        let mut o = obligation(
            lw,
            ObligationKind::DecreasesCall,
            k,
            (*call).clone(),
            (*span).clone(),
            vc,
            Some(EXPLICIT.to_string()),
        );
        if user {
            prove(&mut o, cfg, smt);
        } else {
            not_run(&mut o);
        }
        out.push(o);
    }
    out
}

/// Is there a VIR call at `site`?
fn has_call(stmts: &[crate::vir::Stmt], site: &ast::Span) -> bool {
    use crate::vir::Stmt as V;
    stmts.iter().any(|s| match s {
        V::Call { site: s, .. } => s == site,
        V::If { then_, else_, .. } => has_call(then_, site) || has_call(else_, site),
        V::Loop(l) => has_call(&l.body, site) || has_call(&l.step, site),
        _ => false,
    })
}

/// How to confirm a loop obligation's model by running the function
/// (#294): the program's VIR, and the loop.
struct Confirm<'p> {
    program: &'p Program<'p>,
    fns: std::cell::OnceCell<Vec<crate::vir::Function>>,
}

impl Confirm<'_> {
    /// Inputs on which running `function` breaks the measure of the loop
    /// at `span` (its bound, or its decrease): the parameter values of
    /// `model`, or else a few small and extreme ones. `None` when no run
    /// does.
    fn breaks(
        &self,
        function: &str,
        span: &ast::Span,
        bound: bool,
        model: &BTreeMap<String, String>,
    ) -> Option<BTreeMap<String, String>> {
        if crate::fault::active("term-model-confirmed") {
            return Some(model.clone());
        }
        let lw = self.program.fns.get(function)?;
        let f = &lw.vir;
        // Slices and floats (RFC 0020) have no small candidate values here:
        // no confirming run.
        if f.params.iter().any(|p| {
            matches!(
                p.var.ty,
                crate::vir::Ty::Elems(_) | crate::vir::Ty::Float(_)
            )
        }) {
            return None;
        }
        let fns = self.fns.get_or_init(|| {
            // A body proven from its record (RFC 0015 phase 2) is
            // blank here: running it would not be running the
            // function, so a run that reaches it is unsure.
            let elision = crate::db::units::elision().filter(|e| e.proving());
            self.program
                .fns
                .values()
                .map(|l| {
                    let mut f = l.vir.clone();
                    if elision
                        .as_ref()
                        .is_some_and(|e| e.get(l.decl.span.start).is_some())
                    {
                        f.body = Err("proven from its record".to_string());
                    }
                    f
                })
                .collect()
        });
        let arity = f.params.iter().map(|p| p.index + 1).max().unwrap_or(0);
        // The model's inputs first, then a few small and extreme ones: a
        // run that breaks the measure is a counterexample whichever
        // inputs found it.
        let from_model = |p: &crate::vir::Param| -> Option<i128> {
            let label = crate::vir::source_label(&p.var.name, &p.source);
            match model.get(&label)?.as_str() {
                "true" => Some(1),
                "false" => Some(0),
                t => t.parse::<i128>().ok(),
            }
        };
        let candidates = |p: &crate::vir::Param| -> Vec<i128> {
            let mut out: Vec<i128> = from_model(p).into_iter().collect();
            match p.var.ty {
                crate::vir::Ty::Bool => out.extend([0, 1]),
                crate::vir::Ty::Int(t) => {
                    for v in [0, 1, 2, 3, 10, 100, -1, -2, -10, t.max(), t.min()] {
                        if v >= t.min() && v <= t.max() && !out.contains(&v) {
                            out.push(v);
                        }
                    }
                }
                crate::vir::Ty::Elems(_) | crate::vir::Ty::Float(_) => {}
            }
            out
        };
        let per: Vec<(usize, crate::vir::Ty, Vec<i128>)> = f
            .params
            .iter()
            .map(|p| (p.index, p.var.ty, candidates(p)))
            .collect();
        let mut ev = crate::vir::eval::Evaluator::new(fns).with_fuel(100_000);
        ev.watch(crate::vir::eval::Watch {
            span: span.clone(),
            bound,
        });
        // Up to 64 input vectors, the model's first.
        let mut tried = 0usize;
        let mut choice = vec![0usize; per.len()];
        loop {
            let mut args = vec![crate::vir::eval::Value::Int(0); arity];
            for (k, (index, ty, vals)) in per.iter().enumerate() {
                if let Some(v) = vals.get(choice[k]) {
                    args[*index] = crate::vir::eval::input(*v, *ty);
                }
            }
            let out = ev.run(function, &args);
            if !ev.unsure()
                && matches!(&out, crate::vir::eval::Outcome::Contract(w)
                    if w.starts_with(crate::vir::eval::MEASURE_FAILED))
            {
                return Some(
                    f.params
                        .iter()
                        .zip(&per)
                        .zip(&choice)
                        .map(|((p, (_, ty, vals)), c)| {
                            let v = vals[*c];
                            let text = match ty {
                                crate::vir::Ty::Bool => (v != 0).to_string(),
                                _ => v.to_string(),
                            };
                            (crate::vir::source_label(&p.var.name, &p.source), text)
                        })
                        .collect(),
                );
            }
            tried += 1;
            if tried >= 64 {
                return None;
            }
            // The next vector, varying the last parameter fastest.
            let mut k = per.len();
            loop {
                if k == 0 {
                    return None;
                }
                k -= 1;
                choice[k] += 1;
                if choice[k] < per[k].2.len() {
                    break;
                }
                choice[k] = 0;
            }
        }
    }
}

/// Run one obligation's query: Z3 only (the interval tier does not prove
/// these). A model of a query through a loop is only a state the
/// invariants allow: it counts as a counterexample once running the
/// function on its inputs breaks the measure (`confirm`, for a loop at
/// `span`, its bound when `bound`).
fn prove(ob: &mut ContractObligation, cfg: &DischargeConfig, smt: Option<&SmtBackend>) {
    prove_confirmed(ob, cfg, smt, None);
}

fn prove_confirmed(
    ob: &mut ContractObligation,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
    confirm: Option<(&Confirm<'_>, &ast::Span, bool)>,
) {
    use super::smt::SmtResult;
    if let Err(why) = &ob.vc {
        ob.status = Status::Runtime {
            reason: format!("not proven: {}", why),
        };
        return;
    }
    if !cfg.enable {
        ob.status = Status::Runtime {
            reason: "not proven: static discharge is off (run `fastc prove`)".to_string(),
        };
        return;
    }
    let Some(backend) = smt else {
        ob.status = Status::Runtime {
            reason: "not proven: z3 not on PATH".to_string(),
        };
        return;
    };
    let (result, answers, effort) =
        backend.try_discharge_full(ob, cfg.smt_budget_ms, cfg.cache_root.as_deref());
    ob.solvers = answers;
    ob.effort = super::Effort::above(backend, effort);
    let free = ob.vc.as_ref().ok().and_then(|q| q.result_free.clone());
    // Solver evidence behind a status that stays runtime (not a run).
    let mut evidence = BTreeMap::new();
    ob.status = match result {
        SmtResult::Proven => Status::Proven { tier: Tier::Smt },
        SmtResult::Disagreement(why) => super::disagreement(ob, &why),
        SmtResult::Failed { model, .. } => match free {
            None => Status::Disproved {
                reason: format!(
                    "Z3 found inputs within @requires for which the {} fails",
                    what(ob.kind)
                ),
                model,
            },
            Some(why) => match confirm
                .and_then(|(c, span, bound)| c.breaks(&ob.function, span, bound, &model))
            {
                // A run on these inputs breaks the measure: a real
                // counterexample (Z3's loop state alone need not be one).
                Some(inputs) => Status::Disproved {
                    reason: format!(
                        "running the function on these inputs breaks the {} (found from \
                         Z3's model and confirmed by the reference evaluator)",
                        what(ob.kind)
                    ),
                    model: inputs,
                },
                None => {
                    evidence = model;
                    Status::Runtime {
                        reason: format!(
                            "not proven: Z3 found a model, but {} (it may not be a real run)",
                            why
                        ),
                    }
                }
            },
        },
        SmtResult::Timeout => Status::Unknown {
            reason: format!(
                "Z3 spent its resource limit (rlimit {}) on the {}",
                cfg.smt_rlimit,
                what(ob.kind)
            ),
            timed_out: false,
        },
        SmtResult::TimedOut => Status::Unknown {
            reason: super::hint_for_timed_out(ob, cfg.smt_budget_ms),
            timed_out: true,
        },
        // A model through a loop's havoc: the backend reports it as
        // inconclusive. Running the function may still confirm it.
        SmtResult::Inconclusive(reason, model) => {
            match confirm.and_then(|(c, span, bound)| c.breaks(&ob.function, span, bound, &model)) {
                Some(inputs) => Status::Disproved {
                    reason: format!(
                        "running the function on these inputs breaks the {} (Z3 found a loop \
                     state that does; the reference evaluator confirmed it on these inputs)",
                        what(ob.kind)
                    ),
                    model: inputs,
                },
                None => {
                    evidence = model;
                    Status::Runtime {
                        reason: format!("not proven: {}", reason),
                    }
                }
            }
        }
        SmtResult::Unsupported(reason) => Status::Runtime { reason },
    };
    ob.runtime_model = evidence;
}

/// What an obligation of `kind` says, for messages.
fn what(kind: ObligationKind) -> &'static str {
    match kind {
        ObligationKind::DecreasesBound => "measure's lower bound",
        ObligationKind::DecreasesStep => "measure's decrease",
        _ => "recursive call's decrease",
    }
}

/// Why the counted-loop rule does not apply to `l`, or `Ok` when it
/// proves the loop terminates without a solver.
///
/// The rule: the condition (or the first conjunct of an `&&` chain) is a
/// strict comparison `x < e` / `e > x` with `x` a local integer counter
/// that goes up by 1, or `e < x` / `x > e` with `x` going down by 1. `e`
/// reads only literals, constants, and locals the loop never assigns nor
/// redeclares, with arithmetic, casts and a slice's `.len`. In a `while`
/// loop (or a `for` loop without a step) the step is the body's last
/// statement and no `continue` skips it; in a `for` loop it is the step.
/// Nothing else in the loop assigns or redeclares `x`, and the function
/// takes no address anywhere.
///
/// Why it terminates: while the body runs, `x < e` holds, so `x + 1` is at
/// most `e` and can neither wrap nor overflow, whatever `x`'s type (and
/// `x - 1` likewise for a counter going down); `e` keeps its value; so the
/// gap `e - x` is positive at every iteration's start and drops by one per
/// iteration.
pub(super) fn counted_loop(lw: &Lowered<'_>, l: &Stmt) -> Result<(), &'static str> {
    counted_loop_in(lw.decl, lw.types, l).map(|_| ())
}

/// [`counted_loop`] for loop `l` in `f`, with `f`'s type table when there
/// is one: the counter's name when the rule applies.
fn counted_loop_in<'s>(
    f: &'s FnDecl,
    types: Option<&crate::typecheck::FnTypes>,
    l: &'s Stmt,
) -> Result<&'s str, &'static str> {
    let (cond, body, step) = match l {
        Stmt::While { cond, body, .. } => (cond, body, None),
        Stmt::For {
            cond: Some(cond),
            body,
            step,
            ..
        } => (cond, body, step.as_ref()),
        _ => return Err("no condition"),
    };
    let Expr::Binary { op, lhs, rhs, .. } = first_conjunct(cond) else {
        return Err("the condition is not a comparison");
    };
    let strict = matches!(op, BinOp::Lt | BinOp::Gt);
    let nonstrict = matches!(op, BinOp::Le | BinOp::Ge);
    if !(strict || (nonstrict && crate::fault::active("term-counted-nonstrict"))) {
        return Err("only a strict comparison makes a counted loop");
    }
    // (counter, bound, does the counter go up?)
    let candidates: [(&Expr, &Expr, bool); 2] = match op {
        BinOp::Lt | BinOp::Le => [(lhs, rhs, true), (rhs, lhs, false)],
        _ => [(lhs, rhs, false), (rhs, lhs, true)],
    };
    // Names whose address the function takes anywhere: only those can
    // change behind the loop's back.
    let addressed = addressed_names(f);
    let declared = declared_in(body);
    let mut last_err = "no counter";
    for (counter, bound, up) in candidates {
        let Expr::Ident { name: x, .. } = strip(counter) else {
            continue;
        };
        if x.contains("::") {
            continue;
        }
        let ty = types
            .and_then(|t| t.get(counter))
            .or_else(|| declared_type(f, x));
        let Some(ty) = ty else {
            last_err = "the counter's type is unknown";
            continue;
        };
        if !is_int(ty) {
            last_err = "the counter is not an integer";
            continue;
        }
        if addressed.contains(x) {
            last_err = "the function takes the counter's address";
            continue;
        }
        if declared.contains(x.as_str()) {
            last_err = "the loop redeclares the counter";
            continue;
        }
        // The step: `x = x + 1` (up) or `x = x - 1` (down).
        let step_ok = |lhs: &Expr, rhs: &Expr| -> bool {
            if !matches!(strip(lhs), Expr::Ident { name, .. } if name == x) {
                return false;
            }
            let Expr::Binary {
                op: sop,
                lhs: a,
                rhs: b,
                ..
            } = strip(rhs)
            else {
                return false;
            };
            *sop == (if up { BinOp::Add } else { BinOp::Sub })
                && matches!(strip(a), Expr::Ident { name, .. } if name == x)
                && literal(b) == Some(1)
        };
        let mut steps = Steps {
            x,
            step_ok: &step_ok,
            back: 0,
            ok: true,
        };
        let back = match step {
            // A `for` loop's step runs at every back edge, `continue`
            // included; the body must leave the counter alone.
            Some(ForStep::Assign { lhs, rhs }) if step_ok(lhs, rhs) => {
                let end = steps.seq(&body.stmts, ZERO);
                steps.back | end
            }
            Some(_) => {
                last_err = "the step does not move the counter by one";
                continue;
            }
            None => {
                let end = steps.seq(&body.stmts, ZERO);
                steps.back | end
            }
        };
        let wanted = if step.is_some() { ZERO } else { ONE };
        if !steps.ok || (back & !wanted) != 0 {
            last_err = "not every iteration moves the counter by exactly one";
            continue;
        }
        let mut assigned: Vec<&str> = Vec::new();
        for s in &body.stmts {
            assigned_roots(s, &mut assigned);
        }
        if !invariant_bound(bound, &assigned, &declared, f, types) {
            last_err = "the bound may change in the loop";
            continue;
        }
        let mut bound_names: Vec<String> = Vec::new();
        crate::vir::lower::visit(bound, &mut |e| {
            if let Expr::Ident { name, .. } = e {
                bound_names.push(name.clone());
            }
        });
        if bound_names.iter().any(|n| addressed.contains(n)) {
            last_err = "the function takes the address of something the bound reads";
            continue;
        }
        return Ok(x);
    }
    Err(last_err)
}

/// The spans of the steps (`x + 1` in `x = x + 1`, `x - 1` in `x = x -
/// 1`) of every loop in `f` the counted-loop rule ([`counted_loop`])
/// applies to. By the rule's argument such a step can't overflow (`x < e`
/// held since the iteration began, and nothing else changed `x`), so
/// lowering to C leaves out its overflow check, at every level (RFC
/// 0033; it only does so for unsigned counters, whose steps were
/// unchecked before 1.6).
pub(crate) fn counted_step_spans(f: &FnDecl) -> HashSet<ast::Span> {
    let mut out = HashSet::new();
    let mut loops = Vec::new();
    collect_loops(&f.body.stmts, &mut loops);
    for l in loops {
        let Ok(x) = counted_loop_in(f, None, l) else {
            continue;
        };
        let is_step_op = |op: &BinOp| matches!(op, BinOp::Add | BinOp::Sub);
        let mut note = |lhs: &Expr, rhs: &Expr| {
            if let (
                Expr::Ident { name, .. },
                Expr::Binary {
                    op,
                    lhs: a,
                    rhs: b,
                    span,
                },
            ) = (strip(lhs), strip(rhs))
                && name == x
                && is_step_op(op)
                && matches!(strip(a), Expr::Ident { name, .. } if name == x)
                && literal(b) == Some(1)
            {
                out.insert(span.clone());
            }
        };
        match l {
            Stmt::For {
                step: Some(ForStep::Assign { lhs, rhs }),
                ..
            } => note(lhs, rhs),
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                let mut steps = Vec::new();
                assignments_outside_loops(&body.stmts, &mut steps);
                for (lhs, rhs) in steps {
                    note(lhs, rhs);
                }
            }
            _ => {}
        }
    }
    out
}

/// Every `while` / `for` in `ss`, nested ones included.
fn collect_loops<'s>(ss: &'s [Stmt], out: &mut Vec<&'s Stmt>) {
    for s in ss {
        match s {
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                out.push(s);
                collect_loops(&body.stmts, out);
            }
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                collect_loops(&then_block.stmts, out);
                match else_block {
                    Some(ElseBranch::Else(e)) => collect_loops(&e.stmts, out),
                    Some(ElseBranch::ElseIf(e)) => collect_loops(std::slice::from_ref(&**e), out),
                    None => {}
                }
            }
            Stmt::IfLet {
                then_block,
                else_block,
                ..
            } => {
                collect_loops(&then_block.stmts, out);
                if let Some(e) = else_block {
                    collect_loops(&e.stmts, out);
                }
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    collect_loops(&arm.body.stmts, out);
                }
            }
            Stmt::Block(b) | Stmt::Unsafe { body: b, .. } => collect_loops(&b.stmts, out),
            _ => {}
        }
    }
}

/// The assignments `lhs = rhs` in `ss`, through `if`s, `match` arms and
/// blocks but not into nested loops (whose steps are their own).
fn assignments_outside_loops<'s>(ss: &'s [Stmt], out: &mut Vec<(&'s Expr, &'s Expr)>) {
    for s in ss {
        match s {
            Stmt::Assign { lhs, rhs, .. } => out.push((lhs, rhs)),
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                assignments_outside_loops(&then_block.stmts, out);
                match else_block {
                    Some(ElseBranch::Else(e)) => assignments_outside_loops(&e.stmts, out),
                    Some(ElseBranch::ElseIf(e)) => {
                        assignments_outside_loops(std::slice::from_ref(&**e), out)
                    }
                    None => {}
                }
            }
            Stmt::IfLet {
                then_block,
                else_block,
                ..
            } => {
                assignments_outside_loops(&then_block.stmts, out);
                if let Some(e) = else_block {
                    assignments_outside_loops(&e.stmts, out);
                }
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    assignments_outside_loops(&arm.body.stmts, out);
                }
            }
            Stmt::Block(b) | Stmt::Unsafe { body: b, .. } => {
                assignments_outside_loops(&b.stmts, out)
            }
            _ => {}
        }
    }
}

/// How many times a path has stepped the counter: a set of `{0, 1, 2 or
/// more}`, one bit each.
type Counts = u8;
const ZERO: Counts = 0b001;
const ONE: Counts = 0b010;
const MANY: Counts = 0b100;

/// One more step on every path.
fn stepped(c: Counts) -> Counts {
    let mut out = 0;
    if c & ZERO != 0 {
        out |= ONE;
    }
    if c & (ONE | MANY) != 0 {
        out |= MANY;
    }
    if crate::fault::active("term-counted-steps-collapsed") && out != 0 {
        return ONE;
    }
    out
}

/// The paths through a loop body, by how often they step the counter `x`
/// (the counted-loop rule): `back` collects the counts at each
/// `continue`; `ok` turns false at anything the rule can't follow (an
/// assignment to `x` that is not a step, a step inside a nested loop or a
/// `switch`, a `defer` that touches `x`).
struct Steps<'a> {
    x: &'a str,
    step_ok: &'a dyn Fn(&Expr, &Expr) -> bool,
    back: Counts,
    ok: bool,
}

impl Steps<'_> {
    /// The counts of the paths that fall out of the end of `ss`, entered
    /// with `inc`.
    fn seq(&mut self, ss: &[Stmt], inc: Counts) -> Counts {
        let mut c = inc;
        for s in ss {
            c = self.stmt(s, c);
        }
        c
    }

    /// Does `s` (and what it nests) assign `x`, or `continue`?
    fn touches(&self, s: &Stmt) -> bool {
        let mut assigned = Vec::new();
        assigned_roots(s, &mut assigned);
        assigned.contains(&self.x) || has_continue(std::slice::from_ref(s))
    }

    fn stmt(&mut self, s: &Stmt, inc: Counts) -> Counts {
        match s {
            Stmt::Assign { lhs, rhs, .. } if (self.step_ok)(lhs, rhs) => stepped(inc),
            Stmt::Assign { .. } => {
                if self.touches(s) {
                    self.ok = false;
                }
                inc
            }
            Stmt::Continue { .. } => {
                if !crate::fault::active("term-counted-continue-ok") {
                    self.back |= inc;
                }
                0
            }
            Stmt::Break { .. } | Stmt::Return { .. } => 0,
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                let a = self.seq(&then_block.stmts, inc);
                let b = match else_block {
                    Some(ElseBranch::Else(e)) => self.seq(&e.stmts, inc),
                    Some(ElseBranch::ElseIf(e)) => self.stmt(e, inc),
                    None => inc,
                };
                a | b
            }
            Stmt::IfLet {
                then_block,
                else_block,
                ..
            } => {
                let a = self.seq(&then_block.stmts, inc);
                let b = match else_block {
                    Some(e) => self.seq(&e.stmts, inc),
                    None => inc,
                };
                a | b
            }
            // `match` (RFC 0011): the paths of every arm, and the one past
            // an `if let` that matched nothing.
            Stmt::Match { arms, if_let, .. } => {
                let mut c = if *if_let { inc } else { 0 };
                for arm in arms {
                    c |= self.seq(&arm.body.stmts, inc);
                }
                c
            }
            Stmt::Block(b) | Stmt::Unsafe { body: b, .. } => self.seq(&b.stmts, inc),
            // A nested loop runs any number of times: its body must not
            // touch the counter (its own `continue`s are its own).
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                let mut assigned = Vec::new();
                assigned_roots(s, &mut assigned);
                if assigned.contains(&self.x) {
                    self.ok = false;
                }
                let _ = body;
                inc
            }
            // A `switch`, or a `defer` (which runs later), must not step
            // the counter or `continue`.
            Stmt::Switch { .. } | Stmt::Defer { .. } => {
                if self.touches(s) {
                    self.ok = false;
                }
                inc
            }
            _ => inc,
        }
    }
}

/// The declared type of `x` in `f`, when exactly one parameter or `let`
/// declares it with a type: for library functions verified without type
/// information (generic specialisations).
fn declared_type<'f>(f: &'f FnDecl, x: &str) -> Option<&'f ast::TypeExpr> {
    let mut found: Vec<&ast::TypeExpr> = f
        .params
        .iter()
        .filter(|p| p.name == x)
        .map(|p| &p.ty)
        .collect();
    crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| match s {
        Stmt::Let { name, ty, .. } if name == x => found.push(ty),
        Stmt::For {
            init: Some(ForInit::Let { name, ty, .. }),
            ..
        } if name == x => found.push(ty),
        Stmt::IfLet { name, .. } if name == x => found.push(&ast::TypeExpr::Infer),
        Stmt::Match { arms, .. } => {
            for arm in arms {
                if binders(&arm.pattern).contains(&x) {
                    found.push(&ast::TypeExpr::Infer);
                }
            }
        }
        _ => {}
    });
    match found.as_slice() {
        [t] if !matches!(t, ast::TypeExpr::Infer) => Some(t),
        _ => None,
    }
}

/// The variable at the root of every `addr(..)` / `addrm(..)` operand in
/// `f`'s body (`addr(x)`, `addrm(x.f)`, `addr(at(x, i))`).
fn addressed_names(f: &FnDecl) -> HashSet<String> {
    fn root(e: &Expr) -> Option<&str> {
        match e {
            Expr::Ident { name, .. } => Some(name),
            Expr::Paren { inner, .. } => root(inner),
            Expr::Field { base, .. } | Expr::At { base, .. } => root(base),
            _ => None,
        }
    }
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    let mut out = HashSet::new();
    for e in exprs {
        crate::vir::lower::visit(e, &mut |x| {
            if let Expr::Addr { operand, .. } | Expr::AddrM { operand, .. } = x {
                // An address of something without a plain root
                // (`addr(deref(p))`) names nothing local.
                if let Some(n) = root(operand) {
                    out.insert(n.to_string());
                }
            }
        });
    }
    out
}

/// `(a)` -> `a`.
fn strip(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip(inner),
        _ => e,
    }
}

/// The first conjunct of an `&&` chain.
fn first_conjunct(e: &Expr) -> &Expr {
    match strip(e) {
        Expr::Binary {
            op: BinOp::And,
            lhs,
            ..
        } => first_conjunct(lhs),
        other => other,
    }
}

/// An integer literal, through parentheses and casts.
fn literal(e: &Expr) -> Option<i128> {
    match strip(e) {
        Expr::IntLit { value, .. } => Some(*value),
        Expr::Cast { expr, .. } => literal(expr),
        _ => None,
    }
}

/// Is `t` an integer type?
fn is_int(t: &ast::TypeExpr) -> bool {
    use ast::PrimitiveType as P;
    matches!(
        t,
        ast::TypeExpr::Primitive(
            P::I8
                | P::I16
                | P::I32
                | P::I64
                | P::Isize
                | P::U8
                | P::U16
                | P::U32
                | P::U64
                | P::Usize
        )
    )
}

/// Push the statements nested directly in `s` (its blocks' statements).
fn children<'s>(s: &'s Stmt, out: &mut Vec<&'s Stmt>) {
    match s {
        Stmt::If {
            then_block,
            else_block,
            ..
        } => {
            out.extend(then_block.stmts.iter());
            match else_block {
                Some(ElseBranch::Else(e)) => out.extend(e.stmts.iter()),
                Some(ElseBranch::ElseIf(s)) => out.push(s),
                None => {}
            }
        }
        Stmt::IfLet {
            then_block,
            else_block,
            ..
        } => {
            out.extend(then_block.stmts.iter());
            if let Some(e) = else_block {
                out.extend(e.stmts.iter());
            }
        }
        Stmt::While { body, .. }
        | Stmt::For { body, .. }
        | Stmt::Defer { body, .. }
        | Stmt::Unsafe { body, .. }
        | Stmt::Block(body) => out.extend(body.stmts.iter()),
        Stmt::Switch { cases, default, .. } => {
            for c in cases {
                out.extend(c.stmts.iter());
            }
            if let Some(d) = default {
                out.extend(d.iter());
            }
        }
        Stmt::Match { arms, .. } => {
            for arm in arms {
                out.extend(arm.body.stmts.iter());
            }
        }
        _ => {}
    }
}

/// The variable at the root of every assignment target in `s`, nested
/// statements included (`x = ..`, `x.f = ..`, `at(x, i) = ..`, a `for`
/// loop's init and step).
fn assigned_roots<'s>(s: &'s Stmt, out: &mut Vec<&'s str>) {
    fn root(e: &Expr) -> Option<&str> {
        match e {
            Expr::Ident { name, .. } => Some(name),
            Expr::Paren { inner, .. } => root(inner),
            Expr::Field { base, .. } => root(base),
            Expr::At { base, .. } => root(base),
            _ => None,
        }
    }
    let mut stack = vec![s];
    while let Some(x) = stack.pop() {
        match x {
            Stmt::Assign { lhs, .. } => out.extend(root(lhs)),
            Stmt::For { init, step, .. } => {
                if let Some(ForInit::Assign { lhs, .. }) = init {
                    out.extend(root(lhs));
                }
                if let Some(ForStep::Assign { lhs, .. }) = step {
                    out.extend(root(lhs));
                }
            }
            _ => {}
        }
        children(x, &mut stack);
    }
}

/// Every name a statement of `b` declares, nested ones included.
fn declared_in(b: &Block) -> HashSet<&str> {
    let mut out = HashSet::new();
    crate::vir::lower::for_each_stmt_in_block(b, &mut |s| match s {
        Stmt::Let { name, .. } | Stmt::GhostLet { name, .. } => {
            out.insert(name.as_str());
        }
        Stmt::For {
            init: Some(ForInit::Let { name, .. }),
            ..
        } => {
            out.insert(name.as_str());
        }
        Stmt::IfLet {
            name, else_name, ..
        } => {
            out.insert(name.as_str());
            if let Some(n) = else_name {
                out.insert(n.as_str());
            }
        }
        Stmt::Match { arms, .. } => {
            for arm in arms {
                out.extend(binders(&arm.pattern));
            }
        }
        _ => {}
    });
    out
}

/// Is there a `continue` in `ss` that targets the loop they are the body
/// of (not one inside a nested loop)?
fn has_continue(ss: &[Stmt]) -> bool {
    ss.iter().any(|s| match s {
        Stmt::Continue { .. } => true,
        // A nested loop's `continue` is its own.
        Stmt::While { .. } | Stmt::For { .. } => false,
        _ => {
            let mut inner = Vec::new();
            children(s, &mut inner);
            inner
                .into_iter()
                .any(|x| has_continue(std::slice::from_ref(x)))
        }
    })
}

/// Does the bound keep its value through the loop? It may read literals,
/// constants (names that are not locals) and locals the loop never
/// assigns nor redeclares, combined with arithmetic, casts and a slice's
/// `.len` (a slice's length changes only when the slice is assigned);
/// nothing that reads memory or calls.
fn invariant_bound(
    e: &Expr,
    assigned: &[&str],
    declared: &HashSet<&str>,
    f: &FnDecl,
    types: Option<&crate::typecheck::FnTypes>,
) -> bool {
    let rec = |x: &Expr| invariant_bound(x, assigned, declared, f, types);
    match e {
        Expr::IntLit { .. } | Expr::BoolLit { .. } => true,
        Expr::Ident { name, .. } => {
            !assigned.contains(&name.as_str()) && !declared.contains(name.as_str())
        }
        Expr::Paren { inner, .. } => rec(inner),
        Expr::Cast { expr, .. } => rec(expr),
        Expr::Unary { operand, .. } => rec(operand),
        Expr::Binary { lhs, rhs, op, .. } => {
            !matches!(op, BinOp::And | BinOp::Or) && rec(lhs) && rec(rhs)
        }
        Expr::Field { base, field, .. } if field == "len" => {
            let Expr::Ident { name, .. } = strip(base) else {
                return false;
            };
            types
                .and_then(|t| t.get(base))
                .or_else(|| declared_type(f, name))
                .is_some_and(|t| matches!(t, ast::TypeExpr::Slice(_)))
                && rec(base)
        }
        _ => false,
    }
}
