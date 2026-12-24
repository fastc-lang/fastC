//! v1.3 annotation enforcement (`@panics(never)` strengthened in 1.5).
//!
//! Enforces the two structured annotations that have static-checkable
//! semantics:
//!
//! - `@panics(never)` and `@panics(no_explicit)`: the function must not
//!   reach a trap-emitting callee via the transitive call graph. Banned
//!   set: `fc_trap`, `panic`, `abort`, `exit` (plus their qualified
//!   prelude forms). For `@panics(no_explicit)` (the pre-1.5 meaning of
//!   `@panics(never)`) that is the whole check: implicit traps from
//!   overflow or bounds checks are not tracked. `@panics(never)` means
//!   more since 1.5 (#179): every implicit trap must also be proven
//!   unreachable, which needs the discharge report and the generated C,
//!   so that part runs after lowering (`crate::panics`). This pass is
//!   the cheap, early half, and the one `fastc check` runs.
//!
//! - `@purity(pure)` — the function must be free of allocation and
//!   observable I/O. The transitive call set may not reach the
//!   allocator names `@noalloc` bans, any function in the prelude's
//!   `mod io` (the standard streams), or any function that takes a
//!   capability (`Cap*` / `Caps`) parameter. The last two are derived
//!   from the program rather than listed (#195), so a new prelude I/O
//!   function is covered without updating this pass.
//!
//! The other v1.3 annotations (`@mem(arena=...)`, `@panics(always)`,
//! `@panics(on=...)`, `@purity(effect|io)`, `@complexity(O(...))`) are
//! documentation-only in v1.x. They flow through `fastc explain`
//! JSON, `caps.json`, and `cert-report` so downstream auditors can
//! consume them, but they don't gate compilation.

use crate::ast::{
    Block, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, PurityLevel, Stmt, TypeExpr,
};
use crate::diag::CompileError;
use crate::noalloc_check::canonical_name;
use std::collections::{HashMap, HashSet};

/// Names that, when reached transitively from a `@panics(never)` fn,
/// constitute a violation. Both bare and qualified prelude forms are
/// listed because callers may write either.
const PANIC_TRAP_NAMES: &[&str] = &[
    "fc_trap",
    "panic",
    "abort",
    "exit",
    "fc_panic",
    "core::panic",
    "core::abort",
];

/// Allocator names a `@purity(pure)` function cannot reach (a mirror of
/// `noalloc_check::BANNED`). I/O is not listed here: it is derived by
/// [`purity_effectful`] (#195).
///
/// Calls reach this pass qualified by the resolver, so a prelude
/// function only ever appears under its `::` path; a bare name here is
/// a C function (an `extern "C"` declaration).
const PURITY_BANNED: &[&str] = &[
    "mem::alloc",
    "mem::resize",
    "mem::free_bytes",
    "mem::alloc_array",
    "mem::resize_array",
    "mem::release_bytes",
    "malloc",
    "realloc",
    "free",
    "mem::malloc",
    "mem::realloc",
    "mem::free",
    // The runtime's allocator, which the prelude calls since 1.6 (#336).
    "fc_malloc",
    "fc_realloc",
    "fc_free",
    "mem::fc_malloc",
    "mem::fc_realloc",
    "mem::fc_free",
];

/// The prelude module whose functions read or write the standard
/// streams without a capability (`io::println`, `io::eprintln`,
/// `io::read_line`, ...). Every function in it, and every `extern`
/// helper it declares, counts as an observable effect.
const STD_STREAM_MODULE: &str = "io";

/// Whether `ty` names a capability: a `Cap*` token (`CapFsRead`, ...) or
/// the `Caps` bundle, possibly behind `ref` / `mref` / a pointer.
fn mentions_capability(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => {
            let last = n.rsplit("::").next().unwrap_or(n);
            last == "Caps"
                || last
                    .strip_prefix("Cap")
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(|c| c.is_ascii_uppercase())
        }
        TypeExpr::Ref(inner)
        | TypeExpr::Mref(inner)
        | TypeExpr::Raw(inner)
        | TypeExpr::Rawm(inner)
        | TypeExpr::Own(inner) => mentions_capability(inner),
        _ => false,
    }
}

/// The functions (by canonical name) whose call is an observable effect
/// for `@purity(pure)`: every function with a capability parameter (all
/// prelude I/O outside the standard streams takes one, by the
/// capability rule), and every function in `mod io`.
fn purity_effectful(all_fns: &[(Vec<String>, &FnDecl)]) -> HashSet<String> {
    all_fns
        .iter()
        .filter(|(path, f)| {
            path.first().map(String::as_str) == Some(STD_STREAM_MODULE)
                || f.params.iter().any(|p| mentions_capability(&p.ty))
        })
        .map(|(path, f)| canonical_name(path, &f.name))
        .collect()
}

/// Whether reaching `callee` breaks `@purity(pure)`.
fn is_impure_callee(callee: &str, effectful: &HashSet<String>) -> bool {
    PURITY_BANNED.contains(&callee)
        || effectful.contains(callee)
        || callee
            .strip_prefix(STD_STREAM_MODULE)
            .is_some_and(|rest| rest.starts_with("::"))
}

pub fn check_annotations(file: &File, source: &str) -> Result<(), CompileError> {
    let mut all_fns: Vec<(Vec<String>, &FnDecl)> = Vec::new();
    collect_fns(&file.items, &[], &mut all_fns);
    // Functions whose bodies a per-module check elided (RFC 0015) bring
    // their call edges from its record.
    let elision = crate::db::units::elision();

    // Build the outgoing-calls map once; both checks reuse it.
    let mut outgoing: HashMap<String, Vec<String>> = HashMap::new();
    for (path, f) in &all_fns {
        let calls = match elision.as_deref().and_then(|e| e.get(f.span.start)) {
            Some(e) => e.annot_calls.clone(),
            None => {
                let mut calls = Vec::new();
                walk_block_for_calls(&f.body, &mut calls);
                if let Some(e) = &elision {
                    e.note_annot(f.span.start, &calls);
                }
                calls
            }
        };
        outgoing.insert(canonical_name(path, &f.name), calls);
    }

    let effectful = purity_effectful(&all_fns);
    let mut errors: Vec<CompileError> = Vec::new();

    for (path, f) in &all_fns {
        let key = canonical_name(path, &f.name);
        // @panics(never) check
        if matches!(
            f.panics,
            Some(crate::ast::PanicsAnnot::Never | crate::ast::PanicsAnnot::NoExplicit)
        ) {
            let trap_reach = transitive_reach(&key, &outgoing, &|n| PANIC_TRAP_NAMES.contains(&n));
            for reached in trap_reach {
                errors.push(CompileError::resolve(
                    format!(
                        "{} function '{}' reaches '{}' (transitive call). \
                         Either drop the annotation or refactor to avoid the trap path.",
                        match f.panics {
                            Some(crate::ast::PanicsAnnot::NoExplicit) => "@panics(no_explicit)",
                            _ => "@panics(never)",
                        },
                        f.name,
                        reached
                    ),
                    f.span.clone(),
                    source,
                ));
            }
        }

        // `@example` (#180): its shape and values are checked here, so
        // `fastc check` reports a malformed one; whether the contract
        // entails it needs Z3 (`crate::examples`).
        for ex in &f.examples {
            if let Err(why) = crate::examples::values(f, ex) {
                errors.push(CompileError::resolve_with_hint(
                    format!("malformed @example on '{}': {}", f.name, why),
                    ex.span(),
                    source,
                    "write `@example(name(arg, ...) == value)` with literal arguments and a \
                     literal value, for a function whose parameters and result are integers \
                     or bool",
                ));
            }
        }

        // `@export_checked` (RFC 0024): an entry point a host calls, so it
        // needs a C symbol (not generic, `pub`, not a test) and something to
        // check.
        if f.is_export_checked() {
            let problem = if !f.generics.is_empty() {
                Some((
                    format!(
                        "@export_checked function '{}' is generic, so it has no C symbol a host \
                         could call",
                        f.name
                    ),
                    "export a non-generic wrapper for each type the host needs, and put \
                     @export_checked on the wrapper",
                ))
            } else if !f.is_pub && f.name != "main" {
                Some((
                    format!(
                        "@export_checked function '{}' is not `pub`, so it is `static` and no \
                         host could call it",
                        f.name
                    ),
                    "only a `pub fn` at the root of the library's entry file has external \
                     linkage and a prototype in the header (#307); make it `pub fn`, or \
                     remove the annotation",
                ))
            } else if f.is_test {
                Some((
                    format!("@export_checked on test function '{}'", f.name),
                    "tests are run by `fastc test`, never called by a host; remove the annotation",
                ))
            } else if f.requires.is_empty() {
                Some((
                    format!(
                        "@export_checked function '{}' has no @requires to check",
                        f.name
                    ),
                    "@export_checked keeps the @requires entry checks of a function a host \
                     calls; add the precondition the host must meet (`@requires(len <= cap)`), \
                     or remove the annotation if every input is valid",
                ))
            } else {
                None
            };
            if let Some((message, hint)) = problem {
                errors.push(CompileError::resolve_with_hint(
                    message,
                    f.span.clone(),
                    source,
                    hint,
                ));
            }
        }

        // @purity(pure) check
        if matches!(f.purity, Some(PurityLevel::Pure)) {
            let impure_reach =
                transitive_reach(&key, &outgoing, &|n| is_impure_callee(n, &effectful));
            for reached in impure_reach {
                errors.push(CompileError::resolve(
                    format!(
                        "@purity(pure) function '{}' reaches '{}' (transitive call). \
                         Pure functions cannot allocate, log, or perform I/O. \
                         Drop the annotation or refactor to remove the side effect.",
                        f.name, reached
                    ),
                    f.span.clone(),
                    source,
                ));
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

fn collect_fns<'a>(items: &'a [Item], path: &[String], out: &mut Vec<(Vec<String>, &'a FnDecl)>) {
    for item in items {
        match item {
            Item::Fn(f) => out.push((path.to_vec(), f)),
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    let mut p = path.to_vec();
                    p.push(m.name.clone());
                    collect_fns(body, &p, out);
                }
            }
            // Impl methods are checked through the free `Type_method`
            // functions desugar lifts them to.
            _ => {}
        }
    }
}

fn walk_block_for_calls(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        walk_stmt_for_calls(s, out);
    }
}

fn walk_stmt_for_calls(stmt: &Stmt, out: &mut Vec<String>) {
    match stmt {
        Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => walk_expr_for_calls(init, out),
        Stmt::Assert { cond, .. } => walk_expr_for_calls(cond, out),
        Stmt::Assign { lhs, rhs, .. } => {
            walk_expr_for_calls(lhs, out);
            walk_expr_for_calls(rhs, out);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            walk_expr_for_calls(cond, out);
            walk_block_for_calls(then_block, out);
            if let Some(e) = else_block {
                walk_else_for_calls(e, out);
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            walk_expr_for_calls(scrutinee, out);
            for arm in arms {
                walk_block_for_calls(&arm.body, out);
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            ..
        } => {
            walk_expr_for_calls(expr, out);
            walk_block_for_calls(then_block, out);
            if let Some(b) = else_block {
                walk_block_for_calls(b, out);
            }
        }
        Stmt::While { cond, body, .. } => {
            walk_expr_for_calls(cond, out);
            walk_block_for_calls(body, out);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
            if let Some(i) = init {
                walk_for_init_for_calls(i, out);
            }
            if let Some(c) = cond {
                walk_expr_for_calls(c, out);
            }
            if let Some(s) = step {
                walk_for_step_for_calls(s, out);
            }
            walk_block_for_calls(body, out);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            walk_expr_for_calls(expr, out);
            for c in cases {
                for s in &c.stmts {
                    walk_stmt_for_calls(s, out);
                }
            }
            if let Some(d) = default {
                for s in d {
                    walk_stmt_for_calls(s, out);
                }
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                walk_expr_for_calls(v, out);
            }
        }
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => walk_block_for_calls(body, out),
        Stmt::Block(b) => walk_block_for_calls(b, out),
        Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => walk_expr_for_calls(expr, out),
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn walk_else_for_calls(e: &ElseBranch, out: &mut Vec<String>) {
    match e {
        ElseBranch::ElseIf(s) => walk_stmt_for_calls(s, out),
        ElseBranch::Else(b) => walk_block_for_calls(b, out),
    }
}

fn walk_for_init_for_calls(fi: &ForInit, out: &mut Vec<String>) {
    match fi {
        ForInit::Let { init, .. } => walk_expr_for_calls(init, out),
        ForInit::Assign { lhs, rhs } => {
            walk_expr_for_calls(lhs, out);
            walk_expr_for_calls(rhs, out);
        }
        ForInit::Call(e) => walk_expr_for_calls(e, out),
    }
}

fn walk_for_step_for_calls(fs: &ForStep, out: &mut Vec<String>) {
    match fs {
        ForStep::Assign { lhs, rhs } => {
            walk_expr_for_calls(lhs, out);
            walk_expr_for_calls(rhs, out);
        }
        ForStep::Call(e) => walk_expr_for_calls(e, out),
    }
}

fn walk_expr_for_calls(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Call { callee, args, .. } => {
            if let Expr::Ident { name, .. } = callee.as_ref() {
                out.push(name.clone());
            }
            for a in args {
                walk_expr_for_calls(a, out);
            }
            walk_expr_for_calls(callee, out);
        }
        Expr::Binary { lhs, rhs, .. } => {
            walk_expr_for_calls(lhs, out);
            walk_expr_for_calls(rhs, out);
        }
        Expr::Unary { operand, .. } => walk_expr_for_calls(operand, out),
        Expr::Paren { inner, .. } => walk_expr_for_calls(inner, out),
        Expr::Field { base, .. } => walk_expr_for_calls(base, out),
        Expr::Addr { operand, .. } | Expr::AddrM { operand, .. } | Expr::Deref { operand, .. } => {
            walk_expr_for_calls(operand, out);
        }
        Expr::At { base, index, .. } => {
            walk_expr_for_calls(base, out);
            walk_expr_for_calls(index, out);
        }
        Expr::Cast { expr, .. } => walk_expr_for_calls(expr, out),
        Expr::UnwrapOr { value, default, .. } => {
            walk_expr_for_calls(value, out);
            walk_expr_for_calls(default, out);
        }
        Expr::IntFn { args, .. } => {
            for a in args {
                walk_expr_for_calls(a, out);
            }
        }
        Expr::Some { value, .. }
        | Expr::Ok { value, .. }
        | Expr::Err { value, .. }
        | Expr::Is { value, .. }
        | Expr::IsVariant { value, .. }
        | Expr::FloatFn { value, .. } => {
            walk_expr_for_calls(value, out);
        }
        Expr::StructLit { fields, .. } => {
            for f in fields {
                walk_expr_for_calls(&f.value, out);
            }
        }
        Expr::Closure { body, .. } => walk_block_for_calls(body, out),
        Expr::ArrayLit { elems, .. } => {
            for x in elems {
                walk_expr_for_calls(x, out);
            }
        }
        Expr::SubSlice { base, lo, hi, .. } => {
            walk_expr_for_calls(base, out);
            walk_expr_for_calls(lo, out);
            walk_expr_for_calls(hi, out);
        }
        Expr::Quant { lo, hi, body, .. } => {
            walk_expr_for_calls(lo, out);
            walk_expr_for_calls(hi, out);
            walk_expr_for_calls(body, out);
        }
        Expr::Ident { .. }
        | Expr::IntLit { .. }
        | Expr::FloatLit { .. }
        | Expr::BoolLit { .. }
        | Expr::CStr { .. }
        | Expr::Bytes { .. }
        | Expr::None { .. }
        | Expr::Null { .. }
        | Expr::SizeOf { .. } => {}
    }
}

/// The banned functions reachable from `start` through its calls. The
/// function itself is not reported (a pure function that takes a
/// capability is reported for what it calls).
fn transitive_reach(
    start: &str,
    outgoing: &HashMap<String, Vec<String>>,
    banned: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut visited: HashSet<String> = HashSet::new();
    let mut hits: HashSet<String> = HashSet::new();
    let mut queue: Vec<String> = vec![start.to_string()];
    while let Some(cur) = queue.pop() {
        if !visited.insert(cur.clone()) {
            continue;
        }
        if cur != start && banned(&cur) {
            hits.insert(cur.clone());
            continue;
        }
        if let Some(callees) = outgoing.get(&cur) {
            for c in callees {
                queue.push(c.clone());
            }
        }
    }
    let mut sorted: Vec<String> = hits.into_iter().collect();
    sorted.sort();
    sorted
}
