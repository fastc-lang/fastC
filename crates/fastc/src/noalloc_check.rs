//! `@noalloc` enforcement lint.
//!
//! For every function decorated with `@noalloc`, walk its
//! transitive call set and fail compilation if any reached function
//! is on the allocator banned-list (the prelude's `mem::alloc` /
//! `mem::resize` / `mem::free_bytes` plus the libc externs they
//! wrap).
//!
//! Algorithm:
//!
//! 1. Build a per-function "outgoing calls" map by walking every
//!    `Expr::Call { callee: Ident { name } }` in the body.
//! 2. For each fn with `@noalloc` in its annotations, compute the
//!    transitive closure of outgoing calls (BFS).
//! 3. If the closure intersects the banned-list, emit one
//!    diagnostic per banned reach, listing the entry point and the
//!    reached callee.
//!
//! Limitations of v1:
//!
//! - Indirect calls via fn pointers (`map(v, dyn_fn)`) aren't
//!   resolved — the analysis treats fn-pointer arguments as opaque.
//!   A future sub-slice can refine via a points-to analysis.
//! - Calls are tracked by the canonical name the resolver bound them
//!   to (`mem::alloc`, or the bare name of a root fn), so a user's own
//!   `alloc` is not mistaken for the allocator and a `use`d or
//!   module-internal call is followed to its real target.

use crate::ast::{Block, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, Stmt};
use crate::diag::CompileError;

/// Names that are considered allocation entry points. Calls reach this
/// pass qualified by the resolver, so the prelude allocator only ever
/// appears as `mem::*`; the bare names are the libc functions.
const BANNED: &[&str] = &[
    "mem::alloc",
    "mem::resize",
    "mem::free_bytes",
    "mem::alloc_array",
    "mem::resize_array",
    "mem::release_bytes",
    // libc externs declared inside `mod mem`. These appear as
    // qualified `mem::malloc` etc. inside the prelude body.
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

pub fn check_noalloc(file: &File, source: &str) -> Result<(), CompileError> {
    let mut all_fns: Vec<(Vec<String>, &FnDecl)> = Vec::new();
    collect_fns(&file.items, &[], &mut all_fns);
    // Functions whose bodies a per-module check elided (RFC 0015) bring
    // their call edges from its record.
    let elision = crate::db::units::elision();

    // Build an outgoing-calls map: fn_name -> Vec<callee_name>.
    let mut outgoing: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for (path, f) in &all_fns {
        let calls = match elision.as_deref().and_then(|e| e.get(f.span.start)) {
            Some(e) => e.noalloc_calls.clone(),
            None => {
                let mut calls = Vec::new();
                walk_block_for_calls(&f.body, &mut calls);
                if let Some(e) = &elision {
                    e.note_noalloc(f.span.start, &calls);
                }
                calls
            }
        };
        outgoing.insert(canonical_name(path, &f.name), calls);
    }

    let mut errors: Vec<CompileError> = Vec::new();
    for (path, f) in &all_fns {
        if !f.annotations.iter().any(|a| a == "noalloc") {
            continue;
        }
        let banned_reach = transitive_banned_reach(&canonical_name(path, &f.name), &outgoing);
        for reached in banned_reach {
            errors.push(CompileError::resolve(
                format!(
                    "@noalloc function '{}' reaches '{}' (transitive call). Either drop the @noalloc annotation or refactor to avoid the heap allocator.",
                    f.name, reached
                ),
                f.span.clone(),
                source,
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

/// The name calls use for a fn after the resolver's qualification pass:
/// its `::` path in a module, its bare name at the root. The call graph
/// is keyed by it, so a user's root `alloc` is not `mem::alloc`.
pub(crate) fn canonical_name(path: &[String], name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{}::{}", path.join("::"), name)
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

fn transitive_banned_reach(
    start: &str,
    outgoing: &std::collections::HashMap<String, Vec<String>>,
) -> Vec<String> {
    use std::collections::HashSet;
    let mut visited: HashSet<String> = HashSet::new();
    let mut hits: HashSet<String> = HashSet::new();
    let mut queue: Vec<String> = vec![start.to_string()];
    while let Some(cur) = queue.pop() {
        if !visited.insert(cur.clone()) {
            continue;
        }
        if BANNED.iter().any(|b| *b == cur) {
            hits.insert(cur.clone());
            // Don't recurse into the allocator itself — we've
            // already proven the violation.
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

#[cfg(test)]
mod tests {
    use crate::driver::compile;

    #[test]
    fn rejects_noalloc_function_that_calls_alloc() {
        // Direct: @noalloc fn that calls mem::alloc.
        let source = r#"
            use mem::alloc;
            @noalloc
            fn evil() -> rawm(u8) {
                return alloc(cast(usize, 16));
            }
            fn main() -> i32 {
                discard(evil());
                return 0;
            }
        "#;
        let result = compile(source, "evil.fc");
        assert!(
            result.is_err(),
            "expected @noalloc -> alloc to be rejected, got {:?}",
            result
        );
        let err = format!("{:?}", result.unwrap_err());
        assert!(
            err.contains("@noalloc"),
            "expected @noalloc diagnostic: {}",
            err
        );
    }

    #[test]
    fn accepts_noalloc_function_with_no_alloc_calls() {
        let source = r#"
            @noalloc
            fn pure_math(x: i32, y: i32) -> i32 {
                return (x * y) + x;
            }
            fn main() -> i32 {
                return pure_math(3, 4);
            }
        "#;
        let result = compile(source, "ok.fc");
        assert!(
            result.is_ok(),
            "clean @noalloc fn was rejected: {:?}",
            result
        );
    }
}
