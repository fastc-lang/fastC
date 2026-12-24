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
    /// `is(e, E_V)`: does the enum value `e` hold variant `E_V`? (since
    /// 1.6, RFC 0011). A `bool`, usable in contracts. Parsed as a call;
    /// desugar rewrites it unless the program defines a function `is`.
    /// `variant` is the variant's name as written, qualified by
    /// resolution.
    IsVariant {
        value: Box<Expr>,
        variant: String,
        span: Span,
    },
    /// `unwrap_or(e, d)`: the payload of `some(v)` / `ok(v)`, or `d`
    /// (#137). Both operands are evaluated, left to right.
    UnwrapOr {
        value: Box<Expr>,
        default: Box<Expr>,
        span: Span,
    },
    /// A float builtin (RFC 0020): `is_nan(x)`, `is_finite(x)` and
    /// `signbit(x)`, each a `bool`, usable in contracts. (`bit_cast` on a
    /// float is an [`Expr::IntFn`].)
    FloatFn {
        op: FloatFn,
        value: Box<Expr>,
        span: Span,
    },
    /// An array literal (since 1.6, RFC 0022): `[a, b, c]`, or `[v; N]`
    /// (`elems` is `[v]` and `count` is `N`), `N` copies of `v`, which is
    /// evaluated once. Its type is `arr(T, N)`: `T` and `N` come from the
    /// context when it fixes them, else from the elements.
    ArrayLit {
        elems: Vec<Expr>,
        count: Option<Box<ConstExpr>>,
        span: Span,
    },
    /// A sub-slice (since 1.6, RFC 0022): `at(s, lo..hi)`, the elements
    /// `lo` to `hi - 1` of a slice or array, as a `slice(T)`. Traps unless
    /// `lo <= hi <= len`; a proof removes the check.
    SubSlice {
        base: Box<Expr>,
        lo: Box<Expr>,
        hi: Box<Expr>,
        span: Span,
    },
    /// An integer builtin (RFC 0024): `bit_cast(T, x)` (one argument) and
    /// `mul_hi(a, b)` (two). Usable in code and in contracts.
    IntFn {
        op: IntFn,
        args: Vec<Expr>,
        span: Span,
    },
    /// Struct literal: Name { field: value, ... }
    StructLit {
        name: String,
        fields: Vec<FieldInit>,
        span: Span,
    },
    /// A bounded quantifier (since 1.6, RFC 0012):
    /// `forall(i in lo..hi, body)` / `exists(i in lo..hi, body)`. `i`
    /// ranges over the half-open `[lo, hi)`, with the type of the bounds
    /// (`usize` when both are literals). Only in specifications:
    /// contract clauses, `@assert` and `@invariant`.
    Quant {
        kind: QuantKind,
        var: String,
        /// The span of the bound variable's name.
        var_span: Span,
        lo: Box<Expr>,
        hi: Box<Expr>,
        body: Box<Expr>,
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

/// The float builtins of RFC 0020.
#[derive(Debug, Clone, PartialEq)]
pub enum FloatFn {
    /// `is_nan(x)`: `x` is a NaN (any payload, either sign).
    IsNan,
    /// `is_finite(x)`: `x` is neither an infinity nor a NaN.
    IsFinite,
    /// `signbit(x)`: the sign bit of `x` is set (`-0.0`, negative values,
    /// `-inf`, and NaNs whose sign bit is set).
    Signbit,
}

impl FloatFn {
    /// The keyword the builtin is written with.
    pub fn keyword(&self) -> &'static str {
        match self {
            FloatFn::IsNan => "is_nan",
            FloatFn::IsFinite => "is_finite",
            FloatFn::Signbit => "signbit",
        }
    }
}

/// The integer builtins of RFC 0024.
#[derive(Debug, Clone, PartialEq)]
pub enum IntFn {
    /// `bit_cast(T, x)`: the bits of `x` read as `T`, a type of the same
    /// width: between integers (two's complement, e.g. `u32` <-> `i32`,
    /// RFC 0024) or between a float and the unsigned integer of its bits
    /// (`f64` / `f64ieee` <-> `u64`, `f32` / `f32ieee` <-> `u32`, RFC
    /// 0020). One form for both: the type checker tells them apart.
    BitCast(TypeExpr),
    /// `mul_hi(a, b)`: the high half of the exact double-width product of
    /// two unsigned integers of one type (`u8` .. `u64`). With `a * b`
    /// (the low half, which wraps) it gives the full product.
    MulHi,
}

impl IntFn {
    /// The keyword the builtin is written with.
    pub fn keyword(&self) -> &'static str {
        match self {
            IntFn::BitCast(_) => "bit_cast",
            IntFn::MulHi => "mul_hi",
        }
    }
}

/// Which bounded quantifier (RFC 0012).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuantKind {
    /// `forall`: the body holds for every index in the range.
    Forall,
    /// `exists`: the body holds for some index in the range.
    Exists,
}

impl QuantKind {
    /// `forall` or `exists`.
    pub fn keyword(self) -> &'static str {
        match self {
            QuantKind::Forall => "forall",
            QuantKind::Exists => "exists",
        }
    }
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
    /// An array literal of constants (since 1.6, RFC 0022): `[a, b, c]`,
    /// or `[v; N]` (`elems` is `[v]`, `count` is `N`).
    Array {
        elems: Vec<ConstExpr>,
        count: Option<Box<ConstExpr>>,
    },
    /// `embed("name")` (since 1.6, RFC 0026): the data file `fastc.toml`
    /// declares as `[embed] name = "..."`, as a `slice(T)` constant.
    Embed(EmbedRef),
}

/// An `embed("name")` initializer. The parser records the name; loading
/// the program inside its project ([`crate::embed::resolve`]) reads the
/// file, checks its size and its hash against `fastc.lock`, and fills
/// `data`.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbedRef {
    /// The `[embed]` key in `fastc.toml`.
    pub name: String,
    /// The file's contents, once loaded.
    pub data: Option<EmbedData>,
}

/// The contents of an embedded data file.
#[derive(Clone)]
pub struct EmbedData {
    /// The file, relative to the project root, with `/` separators.
    pub path: String,
    /// SHA-256 of the contents, lowercase hex.
    pub sha256: String,
    /// The contents. Shared: every copy of the AST points at one buffer.
    pub bytes: std::sync::Arc<[u8]>,
}

/// The bytes are not printed: a table can be megabytes.
impl std::fmt::Debug for EmbedData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbedData")
            .field("path", &self.path)
            .field("sha256", &self.sha256)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// Two loads are the same data when their hashes agree.
impl PartialEq for EmbedData {
    fn eq(&self, other: &Self) -> bool {
        self.sha256 == other.sha256 && self.bytes.len() == other.bytes.len()
    }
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
            | Expr::IsVariant { span, .. }
            | Expr::UnwrapOr { span, .. }
            | Expr::FloatFn { span, .. }
            | Expr::IntFn { span, .. }
            | Expr::StructLit { span, .. }
            | Expr::ArrayLit { span, .. }
            | Expr::SubSlice { span, .. }
            | Expr::Quant { span, .. }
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
            | Expr::Is { value, .. }
            | Expr::IsVariant { value, .. }
            | Expr::FloatFn { value, .. } => vec![value],
            Expr::UnwrapOr { value, default, .. } => vec![value, default],
            Expr::IntFn { args, .. } => args.iter().collect(),
            Expr::StructLit { fields, .. } => fields.iter().map(|f| &f.value).collect(),
            Expr::ArrayLit { elems, .. } => elems.iter().collect(),
            Expr::SubSlice { base, lo, hi, .. } => vec![base, lo, hi],
            Expr::Quant { lo, hi, body, .. } => vec![lo, hi, body],
        }
    }
}

impl Expr {
    /// For a [`Expr::Quant`], the same quantifier with its range bounds
    /// and body replaced by `f` of each (in that order); `None` for any
    /// other expression. The bound variable is kept.
    pub fn map_quant(&self, mut f: impl FnMut(&Expr) -> Expr) -> Option<Expr> {
        let Expr::Quant {
            kind,
            var,
            var_span,
            lo,
            hi,
            body,
            span,
        } = self
        else {
            return None;
        };
        Some(Expr::Quant {
            kind: *kind,
            var: var.clone(),
            var_span: var_span.clone(),
            lo: Box::new(f(lo)),
            hi: Box::new(f(hi)),
            body: Box::new(f(body)),
            span: span.clone(),
        })
    }
}

impl Expr {
    /// The same expression with each direct sub-expression replaced by
    /// `f` of it (in evaluation order). A closure's body is a block, not
    /// a sub-expression, so a closure is copied unchanged.
    pub fn map_children(&self, mut f: impl FnMut(&Expr) -> Expr) -> Expr {
        let mut g = |e: &Expr| Box::new(f(e));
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
            | Expr::Closure { .. } => self.clone(),
            Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
                op: *op,
                lhs: g(lhs),
                rhs: g(rhs),
                span: span.clone(),
            },
            Expr::Unary { op, operand, span } => Expr::Unary {
                op: *op,
                operand: g(operand),
                span: span.clone(),
            },
            Expr::Paren { inner, span } => Expr::Paren {
                inner: g(inner),
                span: span.clone(),
            },
            Expr::Call { callee, args, span } => {
                let callee = g(callee);
                Expr::Call {
                    callee,
                    args: args.iter().map(|a| *g(a)).collect(),
                    span: span.clone(),
                }
            }
            Expr::Field { base, field, span } => Expr::Field {
                base: g(base),
                field: field.clone(),
                span: span.clone(),
            },
            Expr::Addr { operand, span } => Expr::Addr {
                operand: g(operand),
                span: span.clone(),
            },
            Expr::AddrM { operand, span } => Expr::AddrM {
                operand: g(operand),
                span: span.clone(),
            },
            Expr::Deref { operand, span } => Expr::Deref {
                operand: g(operand),
                span: span.clone(),
            },
            Expr::At { base, index, span } => {
                let base = g(base);
                Expr::At {
                    base,
                    index: g(index),
                    span: span.clone(),
                }
            }
            Expr::Cast { ty, expr, span } => Expr::Cast {
                ty: ty.clone(),
                expr: g(expr),
                span: span.clone(),
            },
            Expr::Some { value, span } => Expr::Some {
                value: g(value),
                span: span.clone(),
            },
            Expr::Ok { value, span } => Expr::Ok {
                value: g(value),
                span: span.clone(),
            },
            Expr::Err { value, span } => Expr::Err {
                value: g(value),
                span: span.clone(),
            },
            Expr::Is { tag, value, span } => Expr::Is {
                tag: *tag,
                value: g(value),
                span: span.clone(),
            },
            Expr::IsVariant {
                value,
                variant,
                span,
            } => Expr::IsVariant {
                value: g(value),
                variant: variant.clone(),
                span: span.clone(),
            },
            Expr::FloatFn { op, value, span } => Expr::FloatFn {
                op: op.clone(),
                value: g(value),
                span: span.clone(),
            },
            Expr::UnwrapOr {
                value,
                default,
                span,
            } => {
                let value = g(value);
                Expr::UnwrapOr {
                    value,
                    default: g(default),
                    span: span.clone(),
                }
            }
            Expr::IntFn { op, args, span } => Expr::IntFn {
                op: op.clone(),
                args: args.iter().map(|a| *g(a)).collect(),
                span: span.clone(),
            },
            Expr::StructLit { name, fields, span } => Expr::StructLit {
                name: name.clone(),
                fields: fields
                    .iter()
                    .map(|fi| FieldInit {
                        name: fi.name.clone(),
                        value: *g(&fi.value),
                        span: fi.span.clone(),
                    })
                    .collect(),
                span: span.clone(),
            },
            Expr::ArrayLit { elems, count, span } => Expr::ArrayLit {
                elems: elems.iter().map(|e| *g(e)).collect(),
                count: count.clone(),
                span: span.clone(),
            },
            Expr::SubSlice { base, lo, hi, span } => {
                let base = g(base);
                let lo = g(lo);
                Expr::SubSlice {
                    base,
                    lo,
                    hi: g(hi),
                    span: span.clone(),
                }
            }
            Expr::Quant { .. } => self.map_quant(|e| *g(e)).expect("a quantifier"),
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
            | Expr::Is { value, .. }
            | Expr::IsVariant { value, .. }
            | Expr::FloatFn { value, .. } => vec![value],
            Expr::UnwrapOr { value, default, .. } => vec![value, default],
            Expr::IntFn { args, .. } => args.iter_mut().collect(),
            Expr::StructLit { fields, .. } => fields.iter_mut().map(|f| &mut f.value).collect(),
            Expr::ArrayLit { elems, .. } => elems.iter_mut().collect(),
            Expr::SubSlice { base, lo, hi, .. } => vec![base, lo, hi],
            Expr::Quant { lo, hi, body, .. } => vec![lo, hi, body],
        }
    }
}
