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
    /// `match e { pattern => { ... } ... }` (since 1.6, RFC 0011), and
    /// `if let E_V(x, y) = e { ... } [else { ... }]`. Arms are tried in
    /// order; a match is exhaustive unless `if_let` (checked by the type
    /// checker). Patterns over `opt` / `res` (`some(x)`, `none`, `ok(v)`,
    /// `err(e)`) are rewritten to [`Stmt::IfLet`] by desugar, so the
    /// passes after it only see enum variants and `_`.
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
        /// Written as `if let PATTERN = e { } [else { }]`: the else block,
        /// if any, is a final `_` arm, and there is no exhaustiveness rule.
        if_let: bool,
        span: Span,
    },
    /// `@invariant(e)* while (cond) { ... }`. `invariants` are the loop's
    /// `@invariant` clauses, in source order (#23); the span starts at the
    /// first of them, or at the loop's `@decreases` (#294) when that comes
    /// first.
    While {
        cond: Expr,
        body: Block,
        invariants: Vec<Expr>,
        /// `@decreases(e, ...)`: the loop's termination measure (#294,
        /// RFC 0018). Proof-only: it never reaches the C.
        decreases: Option<Decreases>,
        span: Span,
    },
    /// `@invariant(e)* for (init; cond; step) { ... }`
    For {
        init: Option<ForInit>,
        cond: Option<Expr>,
        step: Option<ForStep>,
        body: Block,
        invariants: Vec<Expr>,
        /// `@decreases(e, ...)` (#294, RFC 0018).
        decreases: Option<Decreases>,
        span: Span,
    },
    /// switch (expr) { case ...: ... }
    Switch {
        expr: Expr,
        cases: Vec<Case>,
        default: Option<Vec<Stmt>>,
        span: Span,
    },
    /// `return expr;`, or with `tail` set, `become f(args);` (RFC 0024): a
    /// guaranteed tail call. `become` is a `return` of the call for every
    /// analysis (moves, escapes, the verifier's call-site obligations and
    /// assumed `@ensures`); only lowering differs: the caller's frame is
    /// reused, so the call can't grow the stack.
    Return {
        value: Option<Expr>,
        span: Span,
        tail: bool,
    },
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

/// `@decreases(e1, e2, ...)` (#294, RFC 0018): a termination measure, on a
/// loop or on a recursive function. The integer expressions are compared
/// lexicographically: each iteration (each recursive call) must make the
/// tuple strictly smaller, and a signed component must be non-negative
/// where it is compared. It is verification-only: lowering to C ignores
/// it, and an unproven measure is never a runtime check.
#[derive(Debug, Clone)]
pub struct Decreases {
    /// The components, most significant first (at least one).
    pub exprs: Vec<Expr>,
    /// The whole `@decreases(...)` clause.
    pub span: Span,
}

impl Decreases {
    /// The same clause with each component rewritten by `f`.
    pub fn map_exprs(&self, mut f: impl FnMut(&Expr) -> Expr) -> Decreases {
        Decreases {
            exprs: self.exprs.iter().map(&mut f).collect(),
            span: self.span.clone(),
        }
    }

    /// [`Decreases::map_exprs`], consuming the clause.
    pub fn into_map(self, f: impl FnMut(Expr) -> Expr) -> Decreases {
        Decreases {
            exprs: self.exprs.into_iter().map(f).collect(),
            span: self.span,
        }
    }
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

/// One arm of a [`Stmt::Match`]: `pattern => { body }`.
#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Block,
    pub span: Span,
}

/// A `match` / `if let` pattern (RFC 0011). One level only: binders are
/// names or `_`, never nested patterns.
#[derive(Debug, Clone)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

/// What a [`Pattern`] matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternKind {
    /// `_`: anything.
    Wildcard,
    /// `E_V(x, _)` (`binders: Some`), or a unit variant `E_W` (`None`).
    /// `name` is the variant's name as written (a path such as
    /// `m::E_V` until resolution qualifies it). A binder `_` binds
    /// nothing.
    Variant {
        name: String,
        binders: Option<Vec<String>>,
    },
    /// `some(x)` / `none` / `ok(v)` / `err(e)` on an `opt` / `res`. The
    /// binder is `None` only for `none`.
    Tag {
        tag: super::Tag,
        binder: Option<String>,
    },
}

impl PatternKind {
    /// The names this pattern binds (binders other than `_`).
    pub fn bound_names(&self) -> Vec<&str> {
        match self {
            PatternKind::Variant {
                binders: Some(b), ..
            } => b.iter().map(|s| s.as_str()).filter(|n| *n != "_").collect(),
            PatternKind::Tag {
                binder: Some(b), ..
            } if b != "_" => vec![b.as_str()],
            _ => Vec::new(),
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
