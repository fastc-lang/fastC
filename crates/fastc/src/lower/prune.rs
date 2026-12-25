//! Drop prelude functions the program never reaches (#43).
//!
//! The whole prelude (`io`, `fs`, `json`, `regex`, ...) is part of every
//! compilation unit, so without this pass a hello-world emits thousands
//! of lines of C the program never calls. Prelude functions are those
//! whose `#line` names [`PRELUDE_FILE`]. Every other function (the
//! user's own, from any file, and synthesized ones) is a root; a prelude
//! function is kept when a root reaches it through calls or by taking
//! its address. Removing a function nothing refers to cannot change
//! what the program does.

use std::collections::{HashMap, HashSet};

use super::c_ast::{CExpr, CFile, CStmt};
use crate::diag::files::PRELUDE_FILE;

/// Remove every prelude function definition no root function or
/// constant refers to, directly or through other kept functions.
pub(crate) fn prune_unreachable_prelude(file: &mut CFile) {
    let is_prelude = |def: &super::c_ast::CFnDef| def.source_file.as_deref() == Some(PRELUDE_FILE);
    let index: HashMap<&str, usize> = file
        .fn_defs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();

    let mut keep = vec![false; file.fn_defs.len()];
    let mut work: Vec<usize> = Vec::new();
    let mut names = HashSet::new();
    for c in &file.consts {
        expr_idents(&c.value, &mut names);
    }
    for (i, def) in file.fn_defs.iter().enumerate() {
        if !is_prelude(def) {
            keep[i] = true;
            work.push(i);
        }
    }
    let mark = |names: &mut HashSet<String>, keep: &mut Vec<bool>, work: &mut Vec<usize>| {
        for n in names.drain() {
            if let Some(&j) = index.get(n.as_str())
                && !keep[j]
            {
                keep[j] = true;
                work.push(j);
            }
        }
    };
    mark(&mut names, &mut keep, &mut work);
    while let Some(i) = work.pop() {
        for s in &file.fn_defs[i].body {
            stmt_idents(s, &mut names);
        }
        mark(&mut names, &mut keep, &mut work);
    }

    let mut i = 0;
    file.fn_defs.retain(|_| {
        let k = keep[i];
        i += 1;
        k
    });
}

fn expr_idents(e: &CExpr, out: &mut HashSet<String>) {
    match e {
        CExpr::Ident(n) => {
            out.insert(n.clone());
        }
        CExpr::Call { func, args } => {
            expr_idents(func, out);
            for a in args {
                expr_idents(a, out);
            }
        }
        CExpr::Binary { lhs, rhs, .. } => {
            expr_idents(lhs, out);
            expr_idents(rhs, out);
        }
        CExpr::Unary { operand, .. } => expr_idents(operand, out),
        CExpr::Field { base, .. } => expr_idents(base, out),
        CExpr::Deref(e) | CExpr::AddrOf(e) | CExpr::Paren(e) => expr_idents(e, out),
        CExpr::Index { base, index } => {
            expr_idents(base, out);
            expr_idents(index, out);
        }
        CExpr::Cast { expr, .. } => expr_idents(expr, out),
        CExpr::Compound { fields, .. } => {
            for (_, e) in fields {
                expr_idents(e, out);
            }
        }
        CExpr::InitList(items) => {
            for e in items {
                expr_idents(e, out);
            }
        }
        CExpr::IntLit(_)
        | CExpr::FloatLit(_)
        | CExpr::BoolLit(_)
        | CExpr::StringLit(_)
        | CExpr::SizeOf(_) => {}
    }
}

fn stmt_idents(s: &CStmt, out: &mut HashSet<String>) {
    let block = |b: &[CStmt], out: &mut HashSet<String>| {
        for s in b {
            stmt_idents(s, out);
        }
    };
    match s {
        CStmt::VarDecl { init, .. } => {
            if let Some(e) = init {
                expr_idents(e, out);
            }
        }
        CStmt::Assign { lhs, rhs } => {
            expr_idents(lhs, out);
            expr_idents(rhs, out);
        }
        CStmt::If { cond, then, else_ } => {
            expr_idents(cond, out);
            block(then, out);
            if let Some(b) = else_ {
                block(b, out);
            }
        }
        CStmt::While { cond, body } => {
            expr_idents(cond, out);
            block(body, out);
        }
        CStmt::For {
            init,
            cond,
            step,
            body,
        } => {
            if let Some(s) = init {
                stmt_idents(s, out);
            }
            if let Some(e) = cond {
                expr_idents(e, out);
            }
            if let Some(e) = step {
                expr_idents(e, out);
            }
            block(body, out);
        }
        CStmt::Return(e) => {
            if let Some(e) = e {
                expr_idents(e, out);
            }
        }
        CStmt::Expr(e) | CStmt::TailCall { call: e, .. } => expr_idents(e, out),
        CStmt::Block(b) => block(b, out),
        CStmt::Switch {
            expr,
            cases,
            default,
        } => {
            expr_idents(expr, out);
            for (_, b) in cases {
                block(b, out);
            }
            if let Some(b) = default {
                block(b, out);
            }
        }
        CStmt::Verbatim(v) => out.extend(v.refs.iter().cloned()),
        CStmt::Goto(_)
        | CStmt::Label(_)
        | CStmt::Break
        | CStmt::Continue
        | CStmt::SourceMark { .. } => {}
    }
}

/// The names [`prune_unreachable_prelude`] follows from a body, sorted:
/// what a [`super::Verbatim`] body records for it.
pub(crate) fn body_refs(body: &[CStmt]) -> Vec<String> {
    let mut out = HashSet::new();
    for s in body {
        stmt_idents(s, &mut out);
    }
    let mut v: Vec<String> = out.into_iter().collect();
    v.sort();
    v
}
