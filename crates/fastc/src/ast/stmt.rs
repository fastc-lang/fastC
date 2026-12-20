//! Statement AST nodes

use super::{Expr, Span, TypeExpr};

/// A statement
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Stmt {
    /// let name: Type = expr;
    Let {
        name: String,
        ty: TypeExpr,
        init: Expr,
        span: Span,
    },
    /// lhs = expr;
    Assign { lhs: Expr, rhs: Expr, span: Span },
    /// if (cond) { ... } else { ... }
    If {
        cond: Expr,
        then_block: Block,
        else_block: Option<ElseBranch>,
        span: Span,
    },
    /// `if let name = unwrap_checked(expr) { ... } else { ... }`, or, since
    /// 1.3 (#137), `if let some(name) = expr`, `if let ok(name) = expr`
    /// and `if let err(name) = expr`. With `ok` / `err` the else branch may
    /// bind the other side: `else err(e) { ... }` / `else ok(v) { ... }`.
    IfLet {
        pattern: LetPattern,
        name: String,
        expr: Expr,
        then_block: Block,
        /// The name `else err(e)` / `else ok(v)` binds.
        else_name: Option<String>,
        else_block: Option<Block>,
        span: Span,
    },
    /// `@invariant(e)* while (cond) { ... }`. `invariants` are the loop's
    /// `@invariant` clauses, in source order (#23); the span starts at the
    /// first of them.
    While {
        cond: Expr,
        body: Block,
        invariants: Vec<Expr>,
        span: Span,
    },
    /// `@invariant(e)* for (init; cond; step) { ... }`
    For {
        init: Option<ForInit>,
        cond: Option<Expr>,
        step: Option<ForStep>,
        body: Block,
        invariants: Vec<Expr>,
        span: Span,
    },
    /// switch (expr) { case ...: ... }
    Switch {
        expr: Expr,
        cases: Vec<Case>,
        default: Option<Vec<Stmt>>,
        span: Span,
    },
    /// return expr;
    Return { value: Option<Expr>, span: Span },
    /// break;
    Break { span: Span },
    /// continue;
    Continue { span: Span },
    /// defer { ... }
    Defer { body: Block, span: Span },
    /// Expression statement (call only, or discard)
    Expr { expr: Expr, span: Span },
    /// discard(expr);
    Discard { expr: Expr, span: Span },
    /// unsafe { ... }
    Unsafe { body: Block, span: Span },
    /// A block as a statement
    Block(Block),
    /// `@assert(cond);` (#23): an obligation at this point. It keeps a
    /// runtime check unless it is proven.
    Assert { cond: Expr, span: Span },
    /// `ghost let name: Type = init;` (#23): a verification-only local.
    /// Only `@assert`, `@invariant` and other ghost initializers may read
    /// it, and lowering erases it unless a runtime check still needs it.
    GhostLet {
        name: String,
        ty: TypeExpr,
        init: Expr,
        span: Span,
    },
}

/// The pattern of an `if let` (#137).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LetPattern {
    /// `if let x = unwrap_checked(e)`: the `some` of an `opt`, or the
    /// `ok` of a `res`.
    UnwrapChecked,
    /// `if let some(x) = e`.
    Some,
    /// `if let ok(x) = e`.
    Ok,
    /// `if let err(x) = e`.
    Err,
}

impl LetPattern {
    /// The variant the then branch runs for, given whether the scrutinee
    /// is an `opt`.
    pub fn tag(self, is_opt: bool) -> super::Tag {
        match self {
            LetPattern::UnwrapChecked if is_opt => super::Tag::Some,
            LetPattern::UnwrapChecked => super::Tag::Ok,
            LetPattern::Some => super::Tag::Some,
            LetPattern::Ok => super::Tag::Ok,
            LetPattern::Err => super::Tag::Err,
        }
    }
}

/// A block of statements
#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

/// Else branch: either another if or a block
#[derive(Debug, Clone)]
pub enum ElseBranch {
    ElseIf(Box<Stmt>),
    Else(Block),
}

/// For loop initializer
#[derive(Debug, Clone)]
pub enum ForInit {
    Let {
        name: String,
        ty: TypeExpr,
        init: Expr,
    },
    Assign {
        lhs: Expr,
        rhs: Expr,
    },
    Call(Expr),
}

/// For loop step
#[derive(Debug, Clone)]
pub enum ForStep {
    Assign { lhs: Expr, rhs: Expr },
    Call(Expr),
}

/// A switch case
#[derive(Debug, Clone)]
pub struct Case {
    pub value: super::ConstExpr,
    pub stmts: Vec<Stmt>,
    pub span: Span,
}
