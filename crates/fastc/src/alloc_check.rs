//! Allocation claims: `@alloc(none)` and `@alloc(bounded)` (#295, RFC
//! 0019), and which functions can trap when memory runs out.
//!
//! The analysis reads the monomorphised program (prelude included) as a
//! call graph. Allocation starts at the C allocators the prelude declares
//! (`fc_alloc_array`, `fc_resize_array`, which trap on failure; the
//! fallible `fc_try_alloc_array`, `fc_try_resize_array`; libc `malloc`,
//! `realloc`, `calloc`, ...) and reaches every function that calls one,
//! directly or through others.
//!
//! - **`@alloc(none)`**: no allocation is reachable, and the function
//!   calls nothing through a function pointer (whose target could
//!   allocate). Other C functions are assumed not to allocate, and each
//!   one reached is listed (`ffi: name`).
//! - **`@alloc(bounded)`**: every allocation it reaches is the creation of
//!   a pre-sized container (`vec::with_capacity`, `vec::try_with_capacity`,
//!   `vec::new`, `str::with_cap`, `str::try_with_cap`, `str::make`,
//!   `hashmap::with_cap_map`, `hashmap::new_map`) at a call that is not
//!   inside a loop, directly or in a callee that is itself bounded (also
//!   outside loops, and not recursive). Nothing grows: a push into a
//!   container goes through `vec::push_within` / `str::push_byte_within`,
//!   which never allocate and whose `@requires(len < cap)` is a call-site
//!   obligation, proven or checked on entry (a trap, never a
//!   reallocation). So one call allocates a fixed number of times, each of
//!   a size its arguments fix.
//!
//! A claim that does not hold fails the build at every level. Every user
//! function that calls a prelude function that can trap when memory runs
//! out (an infallible allocation) is listed in the assumptions ledger
//! (`allocation`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::ast::{Block, ElseBranch, Expr, File, FnDecl, ForInit, Item, PatternKind, Span, Stmt};
use crate::diag::CompileError;

/// What a function claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    None,
    Bounded,
}

impl Claim {
    pub fn as_str(self) -> &'static str {
        match self {
            Claim::None => "none",
            Claim::Bounded => "bounded",
        }
    }
}

/// The [`FnDecl::annotations`] entries of the claims.
pub const ALLOC_NONE: &str = "alloc(none)";
pub const ALLOC_BOUNDED: &str = "alloc(bounded)";

/// The claim a declaration makes, if any.
pub fn claim_of(f: &FnDecl) -> Option<Claim> {
    if f.annotations.iter().any(|a| a == ALLOC_NONE) {
        Some(Claim::None)
    } else if f.annotations.iter().any(|a| a == ALLOC_BOUNDED) {
        Some(Claim::Bounded)
    } else {
        None
    }
}

/// C allocators that trap when they fail.
const TRAPPING: &[&str] = &["fc_alloc_array", "fc_resize_array"];

/// Every C allocator.
const ALLOCATORS: &[&str] = &[
    "fc_alloc_array",
    "fc_resize_array",
    "fc_try_alloc_array",
    "fc_try_resize_array",
    "fc_alloc",
    "malloc",
    "calloc",
    "realloc",
    "aligned_alloc",
    "posix_memalign",
    "strdup",
    "strndup",
];

/// The prelude functions that create a pre-sized container (mangled; a
/// specialisation of a generic one is `<name>_<types>`).
const SIZING: &[&str] = &[
    "vec__with_capacity",
    "vec__try_with_capacity",
    "vec__new",
    "str__with_cap",
    "str__try_with_cap",
    "str__make",
    "hashmap__with_cap_map",
    "hashmap__new_map",
];

fn is_sizing(key: &str) -> bool {
    SIZING
        .iter()
        .any(|s| key == *s || key.strip_prefix(s).is_some_and(|r| r.starts_with('_')))
}

/// Why a claim does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    /// `allocates`, `grows`, `in_loop`, `indirect_call`, `recursion` or
    /// `callee`.
    pub kind: &'static str,
    /// The call or callee.
    pub goal: String,
    pub detail: String,
    pub span: Span,
}

impl Blocker {
    pub fn describe(&self) -> String {
        format!("{} `{}`: {}", self.kind, self.goal, self.detail)
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"kind": self.kind, "goal": self.goal, "detail": self.detail})
    }
}

/// The allocation verdict on one function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnAlloc {
    /// Mangled name.
    pub function: String,
    pub span: Span,
    /// User code (not the prelude).
    pub user: bool,
    pub is_test: bool,
    pub claim: Option<Claim>,
    /// No allocation reachable, and no call through a function pointer.
    pub none: bool,
    /// Only bounded allocation (see the module docs); true when `none`.
    pub bounded: bool,
    /// The claim holds (true without a claim).
    pub proven: bool,
    /// Why the claim does not hold.
    pub blocking: Vec<Blocker>,
    /// What the verdict takes on trust: `ffi: name` for each other C
    /// function reached, assumed not to allocate.
    pub assumes: Vec<String>,
    /// The prelude functions it calls that can trap when memory runs out,
    /// by display name.
    pub oom_traps: Vec<String>,
}

impl FnAlloc {
    /// `none`, `bounded` or `allocates`.
    pub fn class(&self) -> &'static str {
        if self.none {
            "none"
        } else if self.bounded {
            "bounded"
        } else {
            "allocates"
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "function": self.function,
            "claim": self.claim.map(Claim::as_str),
            "status": if self.proven { "proven" } else { "not_proven" },
            "class": self.class(),
            "blocking": self.blocking.iter().map(Blocker::to_json).collect::<Vec<_>>(),
            "assumes": self.assumes,
            "oom_traps": self.oom_traps,
        })
    }

    /// One line for people.
    pub fn summary(&self) -> String {
        let claim = self
            .claim
            .map(|c| format!("@alloc({}) ", c.as_str()))
            .unwrap_or_default();
        if self.proven {
            let what = match self.class() {
                "none" => "allocates nothing",
                "bounded" => "allocates only pre-sized containers, outside loops",
                _ => "allocates",
            };
            if self.assumes.is_empty() {
                format!("{}{} (proven)", claim, what)
            } else {
                format!(
                    "{}{} (proven; assumes {})",
                    claim,
                    what,
                    self.assumes.join(", ")
                )
            }
        } else {
            match self.blocking.first() {
                Some(b) => format!("{}NOT proven: {}", claim, b.describe()),
                None => format!("{}NOT proven", claim),
            }
        }
    }
}

/// A call in a body.
struct Call {
    target: Target,
    span: Span,
    in_loop: bool,
}

enum Target {
    Fn(String),
    Extern(String),
    Indirect,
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

struct FnInfo<'a> {
    name: String,
    decl: &'a FnDecl,
    calls: Vec<Call>,
}

fn collect<'a>(items: &'a [Item], path: &mut Vec<String>, out: &mut Vec<(String, &'a FnDecl)>) {
    for item in items {
        match item {
            Item::Fn(f) => {
                let name = if path.is_empty() {
                    f.name.clone()
                } else {
                    format!("{}__{}", path.join("__"), f.name)
                };
                out.push((name, f));
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

fn externs(items: &[Item], out: &mut HashSet<String>) {
    for item in items {
        match item {
            Item::Extern(b) => {
                for it in &b.items {
                    if let crate::ast::ExternItem::Fn(p) = it {
                        out.insert(p.name.clone());
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    externs(body, out);
                }
            }
            _ => {}
        }
    }
}

/// The names `f` binds: parameters and locals (a call through one is
/// indirect).
fn locals(f: &FnDecl) -> HashSet<&str> {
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
        // A `match` arm's binders (RFC 0011).
        Stmt::Match { arms, .. } => {
            for arm in arms {
                match &arm.pattern.kind {
                    PatternKind::Variant {
                        binders: Some(bs), ..
                    } => out.extend(bs.iter().map(String::as_str)),
                    PatternKind::Tag {
                        binder: Some(b), ..
                    } => {
                        out.insert(b);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    });
    out
}

/// Every expression of `b`, with whether it sits inside a loop.
fn exprs<'a>(b: &'a Block, in_loop: bool, out: &mut Vec<(&'a Expr, bool)>) {
    for s in &b.stmts {
        stmt(s, in_loop, out);
    }
}

fn stmt<'a>(s: &'a Stmt, in_loop: bool, out: &mut Vec<(&'a Expr, bool)>) {
    match s {
        Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => out.push((init, in_loop)),
        Stmt::Assign { lhs, rhs, .. } => {
            out.push((lhs, in_loop));
            out.push((rhs, in_loop));
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            out.push((cond, in_loop));
            exprs(then_block, in_loop, out);
            match else_block {
                Some(ElseBranch::Else(b)) => exprs(b, in_loop, out),
                Some(ElseBranch::ElseIf(s)) => stmt(s, in_loop, out),
                None => {}
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            ..
        } => {
            out.push((expr, in_loop));
            exprs(then_block, in_loop, out);
            if let Some(b) = else_block {
                exprs(b, in_loop, out);
            }
        }
        Stmt::While { cond, body, .. } => {
            out.push((cond, true));
            exprs(body, true, out);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
            match init {
                Some(ForInit::Let { init, .. }) => out.push((init, in_loop)),
                Some(ForInit::Assign { lhs, rhs }) => {
                    out.push((lhs, in_loop));
                    out.push((rhs, in_loop));
                }
                Some(ForInit::Call(e)) => out.push((e, in_loop)),
                None => {}
            }
            if let Some(c) = cond {
                out.push((c, true));
            }
            match step {
                Some(crate::ast::ForStep::Assign { lhs, rhs }) => {
                    out.push((lhs, true));
                    out.push((rhs, true));
                }
                Some(crate::ast::ForStep::Call(e)) => out.push((e, true)),
                None => {}
            }
            exprs(body, true, out);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            out.push((expr, in_loop));
            for c in cases {
                for s in &c.stmts {
                    stmt(s, in_loop, out);
                }
            }
            for s in default.iter().flatten() {
                stmt(s, in_loop, out);
            }
        }
        Stmt::Return { value: Some(e), .. }
        | Stmt::Expr { expr: e, .. }
        | Stmt::Discard { expr: e, .. }
        | Stmt::Assert { cond: e, .. } => out.push((e, in_loop)),
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
            exprs(body, in_loop, out)
        }
        // `match` (RFC 0011): the scrutinee, then every arm.
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            out.push((scrutinee, in_loop));
            for arm in arms {
                exprs(&arm.body, in_loop, out);
            }
        }
        _ => {}
    }
}

fn display(m: &str) -> String {
    crate::prove::display_name(m)
}

/// The allocation verdict on every function of `file` (the monomorphised
/// program, prelude included), in source order.
pub fn analyze(file: &File) -> Vec<FnAlloc> {
    let mut fns = Vec::new();
    collect(&file.items, &mut Vec::new(), &mut fns);
    let mut ext = HashSet::new();
    externs(&file.items, &mut ext);
    let names: HashSet<String> = fns.iter().map(|(n, _)| n.clone()).collect();
    let classify = |name: Option<&str>| -> Target {
        let Some(name) = name else {
            return Target::Indirect;
        };
        let key = name.replace("::", "__");
        let last = name.rsplit("::").next().unwrap_or(name);
        if names.contains(&key) {
            Target::Fn(key)
        } else if ext.contains(last) {
            Target::Extern(last.to_string())
        } else {
            Target::Builtin
        }
    };
    // A proof that elides unchanged modules (RFC 0015 phase 2): an elided
    // body's calls come from its record, classified again here; the
    // record does not hold when a callee is no longer what it was.
    let elision = crate::db::units::elision().filter(|e| e.proving());
    let mut infos: Vec<FnInfo<'_>> = Vec::new();
    let mut seen = HashSet::new();
    for (name, f) in &fns {
        if !seen.insert(name.clone()) {
            continue;
        }
        let recorded = elision
            .as_ref()
            .and_then(|e| e.get(f.span.start))
            .and_then(|e| e.prove.as_ref());
        let body_calls = match recorded {
            Some(p) => p.alloc.clone(),
            None => {
                let local = locals(f);
                let mut es = Vec::new();
                exprs(&f.body, false, &mut es);
                let mut out = Vec::new();
                for (e, in_loop) in es {
                    crate::vir::lower::visit(e, &mut |x| {
                        let Expr::Call { callee, span, .. } = x else {
                            return;
                        };
                        let name = match callee.as_ref() {
                            Expr::Ident { name, .. } if !local.contains(name.as_str()) => {
                                Some(name.clone())
                            }
                            _ => None,
                        };
                        let kind = classify(name.as_deref()).code();
                        out.push(crate::db::units::BodyCall {
                            name,
                            kind,
                            span: span.clone(),
                            in_loop,
                        });
                    });
                }
                if let Some(e) = &elision {
                    e.note_alloc(f.span.start, &out);
                }
                out
            }
        };
        let mut calls = Vec::with_capacity(body_calls.len());
        for c in body_calls {
            let target = classify(c.name.as_deref());
            if target.code() != c.kind
                && let Some(e) = &elision
            {
                e.mark_stale();
            }
            calls.push(Call {
                target,
                span: c.span,
                in_loop: c.in_loop,
            });
        }
        infos.push(FnInfo {
            name: name.clone(),
            decl: f,
            calls,
        });
    }
    let index: BTreeMap<&str, usize> = infos
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let n = infos.len();
    // Allocation, trapping allocation, indirect calls: least fixpoints,
    // each with the callee it goes through (for messages).
    let mut allocs: Vec<Option<String>> = vec![None; n];
    let mut traps: Vec<bool> = vec![false; n];
    let mut indirect: Vec<Option<Span>> = vec![None; n];
    let mut ffi: Vec<BTreeSet<String>> = vec![BTreeSet::new(); n];
    for (i, f) in infos.iter().enumerate() {
        for c in &f.calls {
            match &c.target {
                Target::Extern(e) if ALLOCATORS.contains(&e.as_str()) => {
                    allocs[i].get_or_insert_with(|| e.clone());
                    traps[i] |= TRAPPING.contains(&e.as_str());
                }
                // The runtime's helpers are trusted (the `runtime`
                // component), and `free` never allocates.
                Target::Extern(e) if e.starts_with("fc_") || e == "free" => {}
                Target::Extern(e) => {
                    ffi[i].insert(format!("ffi: {}", e));
                }
                Target::Indirect if !crate::fault::active("alloc-indirect-ok") => {
                    indirect[i].get_or_insert_with(|| c.span.clone());
                }
                _ => {}
            }
        }
    }
    loop {
        let mut changed = false;
        for i in 0..n {
            for c in &infos[i].calls {
                let Target::Fn(g) = &c.target else { continue };
                let Some(&j) = index.get(g.as_str()) else {
                    continue;
                };
                if allocs[i].is_none() && allocs[j].is_some() {
                    allocs[i] = Some(display(g));
                    changed = true;
                }
                if !traps[i] && traps[j] {
                    traps[i] = true;
                    changed = true;
                }
                if indirect[i].is_none() && indirect[j].is_some() {
                    indirect[i] = Some(c.span.clone());
                    changed = true;
                }
                if !ffi[j].is_subset(&ffi[i]) {
                    let add: Vec<String> = ffi[j].iter().cloned().collect();
                    ffi[i].extend(add);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let none: Vec<bool> = (0..n)
        .map(|i| allocs[i].is_none() && indirect[i].is_none())
        .collect();
    // Bounded: a least fixpoint, so recursion through allocation never
    // qualifies.
    let mut bounded: Vec<bool> = none.clone();
    for (i, f) in infos.iter().enumerate() {
        if is_sizing(&f.name) {
            bounded[i] = true;
        }
    }
    loop {
        let mut changed = false;
        for i in 0..n {
            if bounded[i] || indirect[i].is_some() {
                continue;
            }
            let ok = infos[i].calls.iter().all(|c| match &c.target {
                Target::Fn(g) => match index.get(g.as_str()) {
                    Some(&j) => {
                        none[j]
                            || (bounded[j] && (!c.in_loop || crate::fault::active("alloc-loop-ok")))
                    }
                    None => true,
                },
                Target::Extern(e) => !ALLOCATORS.contains(&e.as_str()),
                Target::Indirect => false,
                Target::Builtin => true,
            });
            if ok {
                bounded[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut out = Vec::with_capacity(n);
    for (i, f) in infos.iter().enumerate() {
        let decl = f.decl;
        let claim = claim_of(decl);
        let user = decl.span.start < crate::diag::files::PRELUDE_BASE;
        let mut blocking = Vec::new();
        match claim {
            Some(Claim::None) if !none[i] => {
                if let Some(span) = &indirect[i] {
                    blocking.push(Blocker {
                        kind: "indirect_call",
                        goal: display(&f.name),
                        detail: "it calls through a function pointer (directly or in a callee), \
                                 whose target can't be checked"
                            .to_string(),
                        span: span.clone(),
                    });
                }
                if let Some(via) = &allocs[i] {
                    let (span, goal) = first_allocating_call(&f.calls, &index, &allocs)
                        .unwrap_or((decl.span.clone(), via.clone()));
                    blocking.push(Blocker {
                        kind: "allocates",
                        goal,
                        detail: format!("it can allocate (through `{}`)", via),
                        span,
                    });
                }
            }
            Some(Claim::Bounded) if !bounded[i] => {
                blocking.extend(bounded_blockers(f, &index, &none, &bounded, &infos));
                if blocking.is_empty() {
                    blocking.push(Blocker {
                        kind: "recursion",
                        goal: display(&f.name),
                        detail: "its allocation goes through a recursive call, which can \
                                 repeat it without bound"
                            .to_string(),
                        span: decl.span.clone(),
                    });
                }
            }
            _ => {}
        }
        // The prelude functions it calls that can trap on out-of-memory.
        let mut oom: BTreeSet<String> = BTreeSet::new();
        for c in &f.calls {
            if let Target::Fn(g) = &c.target
                && let Some(&j) = index.get(g.as_str())
                && traps[j]
                && infos[j].decl.span.start >= crate::diag::files::PRELUDE_BASE
            {
                oom.insert(display(g));
            }
        }
        out.push(FnAlloc {
            function: f.name.clone(),
            span: decl.span.clone(),
            user,
            is_test: decl.is_test,
            claim,
            none: none[i],
            bounded: bounded[i],
            proven: blocking.is_empty(),
            blocking,
            assumes: ffi[i].iter().cloned().collect(),
            oom_traps: oom.into_iter().collect(),
        });
    }
    out
}

/// The first call in `calls` that can allocate: its span and callee.
fn first_allocating_call(
    calls: &[Call],
    index: &BTreeMap<&str, usize>,
    allocs: &[Option<String>],
) -> Option<(Span, String)> {
    calls.iter().find_map(|c| match &c.target {
        Target::Fn(g) => index
            .get(g.as_str())
            .filter(|&&j| allocs[j].is_some())
            .map(|_| (c.span.clone(), display(g))),
        Target::Extern(e) if ALLOCATORS.contains(&e.as_str()) => Some((c.span.clone(), e.clone())),
        _ => None,
    })
}

/// Why `f` is not bounded: its offending calls.
fn bounded_blockers(
    f: &FnInfo<'_>,
    index: &BTreeMap<&str, usize>,
    none: &[bool],
    bounded: &[bool],
    infos: &[FnInfo<'_>],
) -> Vec<Blocker> {
    let mut out = Vec::new();
    for c in &f.calls {
        match &c.target {
            Target::Fn(g) => {
                let Some(&j) = index.get(g.as_str()) else {
                    continue;
                };
                if none[j] {
                    continue;
                }
                if bounded[j] && c.in_loop {
                    out.push(Blocker {
                        kind: "in_loop",
                        goal: display(g),
                        detail: format!(
                            "it calls `{}`, which allocates, inside a loop: the number of \
                             allocations is not bounded",
                            display(g)
                        ),
                        span: c.span.clone(),
                    });
                } else if !bounded[j] {
                    let prelude = infos[j].decl.span.start >= crate::diag::files::PRELUDE_BASE;
                    let detail = if prelude {
                        format!(
                            "it calls `{}`, which may grow a container (or allocate without \
                             bound): push into a pre-sized one with `vec::push_within` / \
                             `str::push_byte_within`",
                            display(g)
                        )
                    } else {
                        format!("it calls `{}`, whose allocation is not bounded", display(g))
                    };
                    out.push(Blocker {
                        kind: if prelude { "grows" } else { "callee" },
                        goal: display(g),
                        detail,
                        span: c.span.clone(),
                    });
                }
            }
            Target::Extern(e) if ALLOCATORS.contains(&e.as_str()) => out.push(Blocker {
                kind: "allocates",
                goal: e.clone(),
                detail: format!("it calls the C allocator `{}` directly", e),
                span: c.span.clone(),
            }),
            Target::Indirect => out.push(Blocker {
                kind: "indirect_call",
                goal: display(&f.name),
                detail: "it calls through a function pointer, whose target can't be checked"
                    .to_string(),
                span: c.span.clone(),
            }),
            _ => {}
        }
    }
    out
}

fn clamp(span: &Span, source: &str) -> Span {
    if span.end <= source.len() && span.start <= span.end {
        span.clone()
    } else {
        0..0
    }
}

/// One diagnostic per blocker of each user function whose `@alloc`
/// claim does not hold, at every level.
pub fn gate(verdicts: &[FnAlloc], source: &str) -> Result<(), CompileError> {
    let mut errors = Vec::new();
    for v in verdicts.iter().filter(|v| v.user && !v.proven) {
        let claim = v.claim.map(Claim::as_str).unwrap_or("none");
        for b in &v.blocking {
            errors.push(CompileError::verification(
                format!(
                    "`{}` is @alloc({}), but the claim does not hold: {}",
                    display(&v.function),
                    claim,
                    b.describe()
                ),
                clamp(&b.span, source),
                source,
                match b.kind {
                    "grows" => {
                        "size the container up front (`vec::with_capacity`) and push with \
                         `vec::push_within`, or use @alloc(bounded) only where nothing grows"
                    }
                    "in_loop" => "allocate before the loop, or drop the claim",
                    "indirect_call" => "call the function directly",
                    "allocates" if claim == "none" => {
                        "remove the allocation, or claim @alloc(bounded) if it only creates \
                         pre-sized containers"
                    }
                    _ => "see `fastc prove` for the allocation verdicts",
                },
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

/// Does a user function of `file` claim `@alloc(..)`?
pub fn claimed(verdicts: &[FnAlloc]) -> bool {
    verdicts.iter().any(|v| v.user && v.claim.is_some())
}

/// `(none, bounded, total)` over the user (or the library) functions.
pub fn counts(verdicts: &[FnAlloc], user: bool) -> (usize, usize, usize) {
    let sel: Vec<&FnAlloc> = verdicts
        .iter()
        .filter(|v| v.user == user && !v.is_test)
        .collect();
    (
        sel.iter().filter(|v| v.none).count(),
        sel.iter().filter(|v| v.bounded && !v.none).count(),
        sel.len(),
    )
}

/// The `alloc` object of `discharge.json`.
pub fn to_json(verdicts: &[FnAlloc]) -> serde_json::Value {
    let (un, ub, ut) = counts(verdicts, true);
    let (ln, lb, lt) = counts(verdicts, false);
    serde_json::json!({
        "functions": {"none": un, "bounded": ub, "total": ut},
        "library_functions": {"none": ln, "bounded": lb, "total": lt},
        "claims": verdicts
            .iter()
            .filter(|v| v.user && v.claim.is_some())
            .map(FnAlloc::to_json)
            .collect::<Vec<_>>(),
    })
}

/// Text for `fastc prove`: each claim's verdict.
pub fn render_text(verdicts: &[FnAlloc]) -> String {
    let mut out = String::new();
    for v in verdicts.iter().filter(|v| v.user && v.claim.is_some()) {
        out.push_str(&format!("{}: {}\n", display(&v.function), v.summary()));
        for b in v.blocking.iter().skip(1) {
            out.push_str(&format!("  {}\n", b.describe()));
        }
    }
    out
}
