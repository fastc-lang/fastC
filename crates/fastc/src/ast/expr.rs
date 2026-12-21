//! Expression AST nodes

use super::{Span, TypeExpr};

/// Binary operators
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    // Arithmetic
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    // Comparison
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    // Logical
    And,
    Or,
    // Bitwise
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

/// Unary operators
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
}

/// An expression
#[derive(Debug, Clone)]
pub enum Expr {
    /// Integer literal
    IntLit { value: i128, span: Span },
    /// Float literal
    FloatLit { value: f64, raw: String, span: Span },
    /// Boolean literal
    BoolLit { value: bool, span: Span },
    /// Identifier
    Ident { name: String, span: Span },
    /// Binary operation (exactly one operator per level)
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    /// Unary operation
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
        span: Span,
    },
    /// Parenthesized expression
    Paren { inner: Box<Expr>, span: Span },
    /// Function call
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        span: Span,
    },
    /// Field access: expr.field
    Field {
        base: Box<Expr>,
        field: String,
        span: Span,
    },
    /// addr(x) - take address (immutable, returns ref)
    Addr { operand: Box<Expr>, span: Span },
    /// addrm(x) - take mutable address (returns mref)
    AddrM { operand: Box<Expr>, span: Span },
    /// deref(p) - dereference pointer
    Deref { operand: Box<Expr>, span: Span },
    /// at(arr, i) - array/slice indexing
    At {
        base: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    /// cast(T, expr) - explicit type cast
    Cast {
        ty: TypeExpr,
        expr: Box<Expr>,
        span: Span,
    },
    /// sizeof(T) - size in bytes of a type, returns usize
    SizeOf { ty: TypeExpr, span: Span },
    /// cstr("...") - C string literal
    CStr { value: String, span: Span },
    /// bytes("...") - byte slice literal
    Bytes { value: String, span: Span },
    /// none(T) - empty optional
    None { ty: TypeExpr, span: Span },
    /// `null(raw(T))` / `null(rawm(T))` - a null raw pointer of the
    /// written type (#176, RFC 0004). Safe to write and to compare;
    /// dereferencing any raw pointer already needs `unsafe`.
    Null { ty: TypeExpr, span: Span },
    /// some(v) - wrap value in optional
    Some { value: Box<Expr>, span: Span },
    /// ok(v) - success result
    Ok { value: Box<Expr>, span: Span },
    /// err(e) - error result
    Err { value: Box<Expr>, span: Span },
    /// `is_some(e)` / `is_none(e)` / `is_ok(e)` / `is_err(e)`: test which
    /// variant an `opt` / `res` value holds (#137). A `bool`, usable in
    /// contracts.
    Is {
        tag: Tag,
        value: Box<Expr>,
        span: Span,
    },
    /// `unwrap_or(e, d)`: the payload of `some(v)` / `ok(v)`, or `d`
    /// (#137). Both operands are evaluated, left to right.
    UnwrapOr {
        value: Box<Expr>,
        default: Box<Expr>,
        span: Span,
    },
    /// Struct literal: Name { field: value, ... }
    StructLit {
        name: String,
        fields: Vec<FieldInit>,
        span: Span,
    },
    /// Closure: `|x: T, y: U| -> R { body }`. v1 has no captured state —
    /// the desugar pass lifts every closure to a synthetic top-level
    /// `Item::Fn` with a fresh name (`__lambda_N`) and rewrites the
    /// occurrence into `Expr::Ident(name)`. After desugar, nothing
    /// else in the pipeline ever sees `Expr::Closure`.
    Closure {
        params: Vec<super::Param>,
        ret: TypeExpr,
        body: super::Block,
        span: Span,
    },
}

/// The variants of `opt` and `res`, as named by `is_*` and `if let`
/// patterns (#137).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tag {
    Some,
    None,
    Ok,
    Err,
}

impl Tag {
    /// The variant's constructor keyword (`some`, `none`, `ok`, `err`).
    pub fn keyword(self) -> &'static str {
        match self {
            Tag::Some => "some",
            Tag::None => "none",
            Tag::Ok => "ok",
            Tag::Err => "err",
        }
    }

    /// Is this a variant of `opt` (rather than `res`)?
    pub fn is_opt(self) -> bool {
        matches!(self, Tag::Some | Tag::None)
    }

    /// Does the variant hold the "present" / success side (`some`, `ok`)?
    pub fn is_positive(self) -> bool {
        matches!(self, Tag::Some | Tag::Ok)
    }
}

/// A field initializer in a struct literal
#[derive(Debug, Clone)]
pub struct FieldInit {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

/// A constant expression (subset of Expr)
#[derive(Debug, Clone, PartialEq)]
pub enum ConstExpr {
    IntLit(i128),
    FloatLit(f64),
    BoolLit(bool),
    Ident(String),
    Binary {
        op: BinOp,
        lhs: Box<ConstExpr>,
        rhs: Box<ConstExpr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<ConstExpr>,
    },
    Paren(Box<ConstExpr>),
    Cast {
        ty: TypeExpr,
        expr: Box<ConstExpr>,
    },
    CStr(String),
    Bytes(String),
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::IntLit { span, .. }
            | Expr::FloatLit { span, .. }
            | Expr::BoolLit { span, .. }
            | Expr::Ident { span, .. }
            | Expr::Binary { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Paren { span, .. }
            | Expr::Call { span, .. }
            | Expr::Field { span, .. }
            | Expr::Addr { span, .. }
            | Expr::AddrM { span, .. }
            | Expr::Deref { span, .. }
            | Expr::At { span, .. }
            | Expr::Cast { span, .. }
            | Expr::SizeOf { span, .. }
            | Expr::CStr { span, .. }
            | Expr::Bytes { span, .. }
            | Expr::None { span, .. }
            | Expr::Null { span, .. }
            | Expr::Some { span, .. }
            | Expr::Ok { span, .. }
            | Expr::Err { span, .. }
            | Expr::Is { span, .. }
            | Expr::UnwrapOr { span, .. }
            | Expr::StructLit { span, .. }
            | Expr::Closure { span, .. } => span.clone(),
        }
    }

    /// The direct sub-expressions of this expression, in evaluation
    /// order. A closure's body is a block, not a sub-expression, so a
    /// closure has none (desugar lifts closures before the policy passes
    /// that use this).
    pub fn children(&self) -> Vec<&Expr> {
        match self {
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::Ident { .. }
            | Expr::SizeOf { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. }
            | Expr::Closure { .. } => Vec::new(),
            Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
            Expr::Unary { operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. } => vec![operand],
            Expr::Paren { inner, .. } => vec![inner],
            Expr::Call { callee, args, .. } => {
                let mut out: Vec<&Expr> = vec![callee];
                out.extend(args.iter());
                out
            }
            Expr::Field { base, .. } => vec![base],
            Expr::At { base, index, .. } => vec![base, index],
            Expr::Cast { expr, .. } => vec![expr],
            Expr::Some { value, .. }
            | Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Is { value, .. } => vec![value],
            Expr::UnwrapOr { value, default, .. } => vec![value, default],
            Expr::StructLit { fields, .. } => fields.iter().map(|f| &f.value).collect(),
        }
    }

    /// [`Expr::children`], mutably.
    pub fn children_mut(&mut self) -> Vec<&mut Expr> {
        match self {
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::Ident { .. }
            | Expr::SizeOf { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. }
            | Expr::Closure { .. } => Vec::new(),
            Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
            Expr::Unary { operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. } => vec![operand],
            Expr::Paren { inner, .. } => vec![inner],
            Expr::Call { callee, args, .. } => {
                let mut out: Vec<&mut Expr> = vec![callee];
                out.extend(args.iter_mut());
                out
            }
            Expr::Field { base, .. } => vec![base],
            Expr::At { base, index, .. } => vec![base, index],
            Expr::Cast { expr, .. } => vec![expr],
            Expr::Some { value, .. }
            | Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Is { value, .. } => vec![value],
            Expr::UnwrapOr { value, default, .. } => vec![value, default],
            Expr::StructLit { fields, .. } => fields.iter_mut().map(|f| &mut f.value).collect(),
        }
    }
}
