//! Silence C's unused-local diagnostics for bindings fastC accepts.
//!
//! fastC does not reject a `let` that is never read (`let _t = f();`
//! is the idiomatic way to keep a call's result alive), but C's
//! `-Wunused-variable` / `-Wunused-but-set-variable` (both in `-Wall`)
//! turn that into a build failure under `-Werror`. After a function is
//! lowered, every local whose value is never *read* in the rest of its
//! block gets a `(void)name;` right after its declaration, which is the
//! standard C idiom for "intentionally unused".

use super::{CExpr, CStmt, CType};

/// Insert `(void)name;` after each declaration in `stmts` (recursively)
/// whose variable is never read later in the same block.
pub fn mark_unused_locals(stmts: &mut Vec<CStmt>) {
    let mut i = 0;
    while i < stmts.len() {
        match &mut stmts[i] {
            CStmt::If { then, else_, .. } => {
                mark_unused_locals(then);
                if let Some(e) = else_ {
                    mark_unused_locals(e);
                }
            }
            CStmt::While { body, .. } | CStmt::For { body, .. } | CStmt::Block(body) => {
                mark_unused_locals(body)
            }
            CStmt::Switch { cases, default, .. } => {
                for (_, body) in cases.iter_mut() {
                    mark_unused_locals(body);
                }
                if let Some(d) = default {
                    mark_unused_locals(d);
                }
            }
            _ => {}
        }
        if let CStmt::VarDecl { name, .. } = &stmts[i] {
            let name = name.clone();
            if !stmts[i + 1..].iter().any(|s| stmt_reads(s, &name)) {
                stmts.insert(
                    i + 1,
                    CStmt::Expr(CExpr::Cast {
                        ty: CType::Void,
                        expr: Box::new(CExpr::Ident(name)),
                    }),
                );
                i += 1;
            }
        }
        i += 1;
    }
}

/// Insert `(void)name;` at the start of `body` for each parameter named
/// with a leading `_` (intentionally unused, like the prelude's
/// capability tokens `_c`) that the body never reads, so `-Wextra`'s
/// `-Wunused-parameter` stays quiet (#43). The C name is the renamed one
/// (`fc_user__c`, #227), so the fastC name is what is tested.
pub fn mark_unused_params(params: &[super::CParam], body: &mut Vec<CStmt>) {
    let casts: Vec<CStmt> = params
        .iter()
        .filter(|p| {
            p.name
                .strip_prefix(crate::c_names::RENAME_PREFIX)
                .unwrap_or(&p.name)
                .starts_with('_')
                && !body.iter().any(|s| stmt_reads(s, &p.name))
        })
        .map(|p| {
            CStmt::Expr(CExpr::Cast {
                ty: CType::Void,
                expr: Box::new(CExpr::Ident(p.name.clone())),
            })
        })
        .collect();
    body.splice(0..0, casts);
}

/// Does `stmt` read variable `name`? Assigning to the bare variable is
/// not a read (that's exactly the "set but not used" case).
fn stmt_reads(stmt: &CStmt, name: &str) -> bool {
    match stmt {
        CStmt::VarDecl { init, .. } => init.as_ref().is_some_and(|e| expr_reads(e, name)),
        CStmt::Assign { lhs, rhs } => {
            let lhs_reads = !matches!(lhs, CExpr::Ident(_)) && expr_reads(lhs, name);
            lhs_reads || expr_reads(rhs, name)
        }
        CStmt::If { cond, then, else_ } => {
            expr_reads(cond, name)
                || then
                    .iter()
                    .chain(else_.iter().flatten())
                    .any(|s| stmt_reads(s, name))
        }
        CStmt::While { cond, body } => {
            expr_reads(cond, name) || body.iter().any(|s| stmt_reads(s, name))
        }
        CStmt::For {
            init,
            cond,
            step,
            body,
        } => {
            init.as_ref().is_some_and(|s| stmt_reads(s, name))
                || cond.as_ref().is_some_and(|e| expr_reads(e, name))
                || step.as_ref().is_some_and(|e| expr_reads(e, name))
                || body.iter().any(|s| stmt_reads(s, name))
        }
        CStmt::Return(Some(e)) | CStmt::Expr(e) | CStmt::TailCall { call: e, .. } => {
            expr_reads(e, name)
        }
        CStmt::Block(body) => body.iter().any(|s| stmt_reads(s, name)),
        CStmt::Switch {
            expr,
            cases,
            default,
        } => {
            expr_reads(expr, name)
                || cases.iter().any(|(v, body)| {
                    expr_reads(v, name) || body.iter().any(|s| stmt_reads(s, name))
                })
                || default.iter().flatten().any(|s| stmt_reads(s, name))
        }
        CStmt::Return(None)
        | CStmt::Goto(_)
        | CStmt::Label(_)
        | CStmt::Verbatim(_)
        | CStmt::Break
        | CStmt::Continue
        | CStmt::SourceMark { .. } => false,
    }
}

fn expr_reads(expr: &CExpr, name: &str) -> bool {
    match expr {
        CExpr::Ident(n) => n == name,
        CExpr::Binary { lhs, rhs, .. } => expr_reads(lhs, name) || expr_reads(rhs, name),
        CExpr::Unary { operand, .. } => expr_reads(operand, name),
        CExpr::Call { func, args } => {
            expr_reads(func, name) || args.iter().any(|a| expr_reads(a, name))
        }
        CExpr::Field { base, .. } => expr_reads(base, name),
        CExpr::Deref(x) | CExpr::AddrOf(x) | CExpr::Paren(x) => expr_reads(x, name),
        CExpr::Index { base, index } => expr_reads(base, name) || expr_reads(index, name),
        CExpr::Cast { expr, .. } => expr_reads(expr, name),
        CExpr::Compound { fields, .. } => fields.iter().any(|(_, v)| expr_reads(v, name)),
        CExpr::InitList(items) => items.iter().any(|v| expr_reads(v, name)),
        CExpr::IntLit(_)
        | CExpr::FloatLit(_)
        | CExpr::BoolLit(_)
        | CExpr::StringLit(_)
        | CExpr::SizeOf(_) => false,
    }
}
