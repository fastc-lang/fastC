//! Elaboration of the body shorthand of RFC 0010 into the long form.
//!
//! Two shorthands need types to be resolved: `let x = e;` (C1, the type is
//! the initializer's) and a literal typed by its context (C2,
//! `let n: u64 = 0;`, `i + 1` for a `usize` `i`). The type checker records
//! what each one means ([`Elaborations`]); [`apply`] then rewrites the tree
//! into the form a 1.5 program spells out: `let x: T = e;` and
//! `cast(T, 0)`. The checker runs again on the result, and every later
//! pass (verification, lowering, the C output) sees only the long form.
//! A program written in the long form records nothing and is never
//! rewritten.
//!
//! The other shorthands (operator chains, compound assignment,
//! parenthesis-free conditions, `-> void` left out) are purely syntactic:
//! the parser builds the long form's tree for them directly.
//!
//! Contract clauses (`@requires`, `@ensures`, `@assert`, `@invariant`,
//! refinement predicates) are spec layer and are never rewritten.

use std::collections::HashMap;

use crate::ast::{Block, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, Stmt, TypeExpr};
use crate::lexer::Span;

/// What the type checker resolved for the shorthand in a program.
#[derive(Debug, Clone, Default)]
pub struct Elaborations {
    /// The type of each `let x = e;` binding, by the span of `e`.
    pub lets: HashMap<Span, TypeExpr>,
    /// The type each context-typed literal takes, by the literal's span
    /// (for `-1`, the span of the whole negation).
    pub lits: HashMap<Span, TypeExpr>,
}

impl Elaborations {
    /// True when the program used no shorthand that needs rewriting.
    pub fn is_empty(&self) -> bool {
        self.lets.is_empty() && self.lits.is_empty()
    }

    /// Number of recorded rewrites.
    pub fn len(&self) -> usize {
        self.lets.len() + self.lits.len()
    }
}

/// Is `e` a literal that [`Elaborations::lits`] can name: an integer or
/// float literal, or one negated.
pub fn is_literal(e: &Expr) -> bool {
    match e {
        Expr::IntLit { .. } | Expr::FloatLit { .. } => true,
        Expr::Unary {
            op: crate::ast::UnaryOp::Neg,
            operand,
            ..
        } => matches!(
            operand.as_ref(),
            Expr::IntLit { .. } | Expr::FloatLit { .. }
        ),
        _ => false,
    }
}

/// Every `let x = e;` binding of `file` written without a type, as
/// `(name, span of e)`, in source order (closures and modules included).
pub fn inferred_lets(file: &File, out: &mut Vec<(String, Span)>) {
    fn walk_items(list: &[Item], out: &mut Vec<(String, Span)>) {
        for item in list {
            match item {
                Item::Fn(f) => block(&f.body, out),
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        walk_items(body, out);
                    }
                }
                Item::Impl(b) => {
                    for f in &b.methods {
                        block(&f.body, out);
                    }
                }
                _ => {}
            }
        }
    }
    fn block(b: &Block, out: &mut Vec<(String, Span)>) {
        for s in &b.stmts {
            stmt(s, out);
        }
    }
    fn expr(e: &Expr, out: &mut Vec<(String, Span)>) {
        if let Expr::Closure { body, .. } = e {
            block(body, out);
        }
        for c in e.children() {
            expr(c, out);
        }
    }
    fn stmt(s: &Stmt, out: &mut Vec<(String, Span)>) {
        match s {
            Stmt::Let { name, ty, init, .. } => {
                if *ty == TypeExpr::Infer {
                    out.push((name.clone(), init.span()));
                }
                expr(init, out);
            }
            Stmt::For { init, body, .. } => {
                if let Some(ForInit::Let { name, ty, init }) = init {
                    if *ty == TypeExpr::Infer {
                        out.push((name.clone(), init.span()));
                    }
                    expr(init, out);
                }
                block(body, out);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                expr(cond, out);
                block(then_block, out);
                match else_block {
                    Some(ElseBranch::ElseIf(s)) => stmt(s, out),
                    Some(ElseBranch::Else(b)) => block(b, out),
                    None => {}
                }
            }
            Stmt::IfLet {
                then_block,
                else_block,
                ..
            } => {
                block(then_block, out);
                if let Some(b) = else_block {
                    block(b, out);
                }
            }
            Stmt::While { body, .. }
            | Stmt::Defer { body, .. }
            | Stmt::Unsafe { body, .. }
            | Stmt::Block(body) => block(body, out),
            Stmt::Switch { cases, default, .. } => {
                for c in cases {
                    for s in &c.stmts {
                        stmt(s, out);
                    }
                }
                for s in default.iter().flatten() {
                    stmt(s, out);
                }
            }
            Stmt::Assign { rhs: e, .. }
            | Stmt::Expr { expr: e, .. }
            | Stmt::Discard { expr: e, .. }
            | Stmt::Return { value: Some(e), .. } => expr(e, out),
            _ => {}
        }
    }
    walk_items(&file.items, out);
}

/// Rewrite `file` into the long form `elab` describes.
pub fn apply(file: &mut File, elab: &Elaborations) {
    items(&mut file.items, elab);
}

fn items(items: &mut [Item], elab: &Elaborations) {
    for item in items {
        match item {
            Item::Fn(f) => fn_decl(f, elab),
            Item::Mod(m) => {
                if let Some(body) = &mut m.body {
                    self::items(body, elab);
                }
            }
            Item::Impl(b) => {
                for f in &mut b.methods {
                    fn_decl(f, elab);
                }
            }
            _ => {}
        }
    }
}

fn fn_decl(f: &mut FnDecl, elab: &Elaborations) {
    block(&mut f.body, elab);
}

fn block(b: &mut Block, elab: &Elaborations) {
    for s in &mut b.stmts {
        stmt(s, elab);
    }
}

fn let_type(ty: &mut TypeExpr, init: &Expr, elab: &Elaborations) {
    if *ty == TypeExpr::Infer
        && let Some(t) = elab.lets.get(&init.span())
    {
        *ty = t.clone();
    }
}

fn stmt(s: &mut Stmt, elab: &Elaborations) {
    match s {
        Stmt::Let { ty, init, .. } => {
            let_type(ty, init, elab);
            expr(init, elab);
        }
        Stmt::GhostLet { init, .. } => expr(init, elab),
        Stmt::Assign { lhs, rhs, .. } => {
            expr(lhs, elab);
            expr(rhs, elab);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            expr(cond, elab);
            block(then_block, elab);
            match else_block {
                Some(ElseBranch::ElseIf(s)) => stmt(s, elab),
                Some(ElseBranch::Else(b)) => block(b, elab),
                None => {}
            }
        }
        Stmt::IfLet {
            expr: e,
            then_block,
            else_block,
            ..
        } => {
            expr(e, elab);
            block(then_block, elab);
            if let Some(b) = else_block {
                block(b, elab);
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr(scrutinee, elab);
            for arm in arms {
                block(&mut arm.body, elab);
            }
        }
        Stmt::While { cond, body, .. } => {
            expr(cond, elab);
            block(body, elab);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
            match init {
                Some(ForInit::Let { ty, init, .. }) => {
                    let_type(ty, init, elab);
                    expr(init, elab);
                }
                Some(ForInit::Assign { lhs, rhs }) => {
                    expr(lhs, elab);
                    expr(rhs, elab);
                }
                Some(ForInit::Call(e)) => expr(e, elab),
                None => {}
            }
            if let Some(c) = cond {
                expr(c, elab);
            }
            match step {
                Some(ForStep::Assign { lhs, rhs }) => {
                    expr(lhs, elab);
                    expr(rhs, elab);
                }
                Some(ForStep::Call(e)) => expr(e, elab),
                None => {}
            }
            block(body, elab);
        }
        Stmt::Switch {
            expr: e,
            cases,
            default,
            ..
        } => {
            expr(e, elab);
            for case in cases {
                for s in &mut case.stmts {
                    stmt(s, elab);
                }
            }
            if let Some(stmts) = default {
                for s in stmts {
                    stmt(s, elab);
                }
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                expr(v, elab);
            }
        }
        Stmt::Expr { expr: e, .. } | Stmt::Discard { expr: e, .. } => expr(e, elab),
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => block(body, elab),
        Stmt::Block(b) => block(b, elab),
        // Spec layer: never rewritten.
        Stmt::Assert { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn expr(e: &mut Expr, elab: &Elaborations) {
    if is_literal(e) {
        let span = e.span();
        if let Some(ty) = elab.lits.get(&span) {
            let lit = std::mem::replace(
                e,
                Expr::BoolLit {
                    value: false,
                    span: span.clone(),
                },
            );
            *e = Expr::Cast {
                ty: ty.clone(),
                expr: Box::new(lit),
                span,
            };
        }
        return;
    }
    if let Expr::Closure { body, .. } = e {
        block(body, elab);
        return;
    }
    for c in e.children_mut() {
        expr(c, elab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PrimitiveType;

    fn parse(src: &str) -> File {
        let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
        crate::parser::Parser::new(&tokens, src, "t.fc")
            .parse_file()
            .unwrap()
    }

    #[test]
    fn rewrites_recorded_lets_and_literals_only() {
        let src = "fn f() -> u64 { let a = 1; let b: u64 = 2; return 3; }";
        let mut file = parse(src);
        let u64_ = TypeExpr::Primitive(PrimitiveType::U64);
        let mut elab = Elaborations::default();
        let one = src.find('1').unwrap();
        let two = src.find('2').unwrap();
        elab.lets
            .insert(one..one + 1, TypeExpr::Primitive(PrimitiveType::I32));
        elab.lits.insert(two..two + 1, u64_.clone());
        apply(&mut file, &elab);
        let printed = crate::fmt::fn_to_source(match &file.items[0] {
            Item::Fn(f) => f,
            _ => unreachable!(),
        });
        assert!(printed.contains("let a: i32 = 1;"), "{printed}");
        assert!(printed.contains("let b: u64 = cast(u64, 2);"), "{printed}");
        assert!(printed.contains("return 3;"), "{printed}");
    }
}
