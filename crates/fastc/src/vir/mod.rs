//! Verification IR (VIR): a small, typed IR used only to generate
//! verification conditions. The C backend never sees it; it keeps
//! lowering from the AST.
//!
//! VIR makes explicit what the AST leaves to context:
//!
//! - every integer has a width and signedness, and every arithmetic
//!   operation says whether it traps (`+ - *`, signed and since 1.6
//!   unsigned, division by zero, signed `MIN / -1`), wraps (`Wrap`:
//!   unsigned `+ - *` in an `@overflow(wrap)` function, RFC 0033) or is
//!   undefined (conservatively, signed negation of the minimum, which
//!   v1.0 traps outside `unsafe`);
//! - calls are statements, with their arguments and call site, so the
//!   callee's `@requires` can be checked where the call happens;
//! - `@requires` clauses, and the refinements of refined parameters
//!   (#22), are `Assume`s at entry;
//! - `@assert` statements and the flows of values into refined types are
//!   `Assert`s: a goal at that point, and a fact after it;
//! - a loop (#23, #94) is a `Loop`: the variables it changes are
//!   havocked, its `@invariant`s (if any) assumed at the head, and its
//!   condition (or a `break`) leads out. The interval tier runs it to a
//!   fixpoint instead;
//! - integer arithmetic is at its type's width, `u8` / `u16` / `i8` /
//!   `i16` included (#149: the C converts each narrow result back from
//!   `int`); `usize` is 64-bit with facts that make every target agree
//!   (see [`IntTy`]). Shifts and bitwise operators too (#163): a shift
//!   traps on a count outside the width and, signed, on a `<<` that
//!   doesn't fit;
//! - a slice is modelled by its length (#155), so an index into it has a
//!   bounds obligation against `s.len`, and, since 1.6, by its elements
//!   when they are integers ([`Ty::Elems`], an SMT array): `at(s, i)`
//!   reads them, `at(s, i) = v` writes them, and a write through any other
//!   slice, pointer or field, or any call, forgets them (they may alias);
//! - a bounded quantifier (RFC 0012), `forall(i in lo..hi, p)` /
//!   `exists(..)`, is [`Expr::Quant`], in specifications only.
//!
//! [`lower`] builds VIR from the typed AST, refusing anything whose C
//! semantics it can't state exactly; [`vc`] turns it into weakest
//! preconditions. The semantics are specified in `docs/vir.md`.

pub mod eval;
pub mod interval;
pub mod lower;
pub mod sexp;
pub mod vc;

use crate::ast::Span;

/// A fixed-width integer type, or `usize`.
///
/// `usize` is 32-bit on wasm32 and 64-bit elsewhere, and a proof must
/// hold on every target. VIR gives it 64 bits (`bits` is 64) and both
/// tiers check it at both widths, with every `usize` input below 2^32 and
/// arithmetic wrapping modulo 2^32 in the 32-bit one. See `docs/vir.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IntTy {
    pub bits: u32,
    pub signed: bool,
    /// `usize` (then `bits` is 64 and `signed` false).
    pub size: bool,
}

impl IntTy {
    pub const I32: IntTy = IntTy::new(32, true);

    /// The tag of an enum with payloads (RFC 0011): a `u32`, see
    /// [`Ty::of_in`].
    pub const TAG: IntTy = IntTy::new(32, false);

    /// `usize`.
    pub const USIZE: IntTy = IntTy {
        bits: 64,
        signed: false,
        size: true,
    };

    /// The fixed-width type `iN` or `uN`.
    pub const fn new(bits: u32, signed: bool) -> IntTy {
        IntTy {
            bits,
            signed,
            size: false,
        }
    }

    /// Largest `usize` on every target (the 32-bit maximum).
    pub const SIZE_MAX_ALL: i128 = u32::MAX as i128;

    /// Smallest value.
    pub fn min(self) -> i128 {
        if self.signed {
            -(1i128 << (self.bits - 1))
        } else {
            0
        }
    }

    /// Largest value.
    pub fn max(self) -> i128 {
        if self.signed {
            (1i128 << (self.bits - 1)) - 1
        } else {
            (1i128 << self.bits) - 1
        }
    }

    /// `i32`, `u8`, `usize`, ...
    pub fn name(self) -> String {
        if self.size {
            return "usize".to_string();
        }
        format!("{}{}", if self.signed { "i" } else { "u" }, self.bits)
    }
}

/// A float type (RFC 0020): IEEE 754 binary32 or binary64, and whether
/// it is an IEEE-mode type (`f32ieee` / `f64ieee`), whose division never
/// traps. `f32` / `f64` divide the same way except that a zero divisor
/// (`0.0` or `-0.0`) traps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FloatTy {
    /// 32 or 64.
    pub bits: u32,
    pub ieee: bool,
}

impl FloatTy {
    pub const F64: FloatTy = FloatTy {
        bits: 64,
        ieee: false,
    };

    /// `f32`, `f64`, `f32ieee` or `f64ieee`.
    pub fn name(self) -> &'static str {
        match (self.bits, self.ieee) {
            (32, false) => "f32",
            (32, true) => "f32ieee",
            (_, false) => "f64",
            (_, true) => "f64ieee",
        }
    }

    /// Exponent and significand widths, as SMT-LIB counts them (the
    /// significand includes the hidden bit): `(8, 24)` or `(11, 53)`.
    pub fn smt_widths(self) -> (u32, u32) {
        if self.bits == 32 { (8, 24) } else { (11, 53) }
    }

    /// The unsigned integer type of its bits (`u32` or `u64`).
    pub fn bits_ty(self) -> IntTy {
        IntTy::new(self.bits, false)
    }

    /// The same format, as the other mode (for comparing formats).
    pub fn same_format(self, other: FloatTy) -> bool {
        self.bits == other.bits
    }
}

/// A float classification (RFC 0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FTest {
    /// `is_nan(x)`.
    IsNan,
    /// `is_finite(x)`: neither an infinity nor a NaN.
    IsFinite,
    /// `signbit(x)`: the sign bit. A NaN's sign bit depends on how it was
    /// made (x86 makes `0.0 / 0.0` negative, ARM positive), so for a NaN
    /// it is any value.
    Signbit,
}

/// The type of a VIR value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ty {
    Bool,
    Int(IntTy),
    /// A float (RFC 0020), an SMT floating-point value. All NaNs are one
    /// value there; where the bits of a NaN show (`bit_cast`, `signbit`),
    /// they are any NaN's bits.
    Float(FloatTy),
    /// The elements of a slice of this integer type (since 1.6, RFC
    /// 0012): a total map from a 64-bit index to an element, of which
    /// only `[0, s.len)` is ever read. An SMT array.
    Elems(IntTy),
}

impl Ty {
    /// Map a fastC type to a VIR type. `None` for everything VIR does not
    /// model: pointers, aggregates, and `isize`. (Floats are modelled
    /// since 1.6, RFC 0020.) (`usize` is
    /// modelled under both of its widths; see [`IntTy`].)
    pub fn of(ty: &crate::ast::TypeExpr) -> Option<Ty> {
        use crate::ast::{PrimitiveType as P, TypeExpr};
        let int = |bits, signed| Some(Ty::Int(IntTy::new(bits, signed)));
        match ty {
            TypeExpr::Primitive(p) => match p {
                P::I8 => int(8, true),
                P::I16 => int(16, true),
                P::I32 => int(32, true),
                P::I64 => int(64, true),
                P::U8 => int(8, false),
                P::U16 => int(16, false),
                P::U32 => int(32, false),
                P::U64 => int(64, false),
                P::Usize => Some(Ty::Int(IntTy::USIZE)),
                P::Bool => Some(Ty::Bool),
                P::F32 | P::F64 | P::F32Ieee | P::F64Ieee => Some(Ty::Float(FloatTy {
                    bits: p.float_bits().unwrap_or(64),
                    ieee: p.is_ieee_float(),
                })),
                P::Isize => None,
            },
            _ => None,
        }
    }

    /// [`Ty::of`], plus the enums with payloads in `enums` (RFC 0011),
    /// modelled by their tag: a `u32` where variant `k` of `n` is `k`,
    /// and every value from `n - 1` up is the last variant (see
    /// [`tag_is`]). So every value VIR can give a tag denotes a variant,
    /// and a model never shows a tag the C can't have.
    pub fn of_in(
        ty: &crate::ast::TypeExpr,
        enums: Option<&std::collections::HashMap<String, crate::ast::EnumDecl>>,
    ) -> Option<Ty> {
        match ty {
            crate::ast::TypeExpr::Named(n)
                if enums
                    .and_then(|e| e.get(n))
                    .is_some_and(crate::typecheck::has_payload) =>
            {
                Some(Ty::Int(IntTy::TAG))
            }
            _ => Ty::of(ty),
        }
    }
}

/// `tag` holds variant `k` of an enum with `n` variants: `tag == k`, and
/// for the last variant `tag >= n - 1` (see [`Ty::of_in`]).
pub fn tag_is(tag: Expr, k: usize, n: usize) -> Expr {
    if n <= 1 {
        return Expr::Bool(true);
    }
    let op = if k + 1 >= n { CmpOp::Ge } else { CmpOp::Eq };
    Expr::Cmp(
        op,
        Box::new(tag),
        Box::new(Expr::Int(k.min(n - 1) as i128, IntTy::TAG)),
    )
}

/// A variable. `name` is its SMT symbol, unique within the function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Var {
    pub name: String,
    pub ty: Ty,
}

/// Integer arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

/// Bitwise operators and shifts (#163). Both operands have the type of
/// the operation (the typechecker makes a shift's count the same type as
/// its value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitOp {
    And,
    Or,
    Xor,
    /// `<<`: traps on a count outside `[0, width)` and, signed, on a value
    /// that doesn't fit (`x * 2^n` out of range); a `u8` / `u16` result
    /// wraps at its width (#149).
    Shl,
    /// `>>`: traps on a count outside `[0, width)`; arithmetic (sign
    /// filling) for a signed value.
    Shr,
}

/// Comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// A side-effect-free expression. Evaluation may trap or be undefined;
/// see `docs/vir.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Bool(bool),
    /// A constant; it must fit its type.
    Int(i128, IntTy),
    Var(Var),
    Not(Box<Expr>),
    /// Integer negation. Signed, it traps at `MIN`; unsigned (since 1.6,
    /// RFC 0033), unless the operand is 0.
    Neg(Box<Expr>, IntTy),
    /// `+ - * / %`. Since 1.6 (RFC 0033) `+ - *` trap when the exact
    /// result doesn't fit the type, signed or unsigned.
    Arith(ArithOp, Box<Expr>, Box<Expr>, IntTy),
    /// Wrapping `+ - *` (only those) at an unsigned type (RFC 0033): the
    /// exact result reduced modulo `2^N`, never a trap. An unsigned
    /// operation in an `@overflow(wrap)` function, and the operations VIR
    /// builds itself from values that can't overflow (`mul_hi`, a vector's
    /// length).
    Wrap(ArithOp, Box<Expr>, Box<Expr>, IntTy),
    /// Both operands have the same type.
    Cmp(CmpOp, Box<Expr>, Box<Expr>),
    /// Short-circuit: the right side is evaluated only if the left is true.
    And(Box<Expr>, Box<Expr>),
    /// Short-circuit: the right side is evaluated only if the left is false.
    Or(Box<Expr>, Box<Expr>),
    /// Integer conversion `from -> to`.
    Cast(Box<Expr>, IntTy, IntTy),
    /// `bit_cast(T, x)` between integer types of one width (RFC 0024): the
    /// same bits read as `to`. Unlike a [`Expr::Cast`] to a signed type,
    /// always defined.
    BitCast(Box<Expr>, IntTy, IntTy),
    /// A bitwise operator or a shift at its type's width (#163).
    Bit(BitOp, Box<Expr>, Box<Expr>, IntTy),
    /// `~x` at its type's width (#163).
    BitNot(Box<Expr>, IntTy),
    /// `at(s, index)`: element `index` of the elements `arr` (an
    /// [`Ty::Elems`] of `elem`), which traps unless `0 <= index < len`
    /// (compared exactly, as the C does: a signed index is tested for
    /// `< 0`). `index` is any integer type (since 1.6, RFC 0012).
    Select {
        arr: Box<Expr>,
        index: Box<Expr>,
        len: Box<Expr>,
        elem: IntTy,
    },
    /// `arr` with element `index` replaced by `value`: the elements after
    /// `at(s, index) = value`, which traps unless `0 <= index < len`.
    Store {
        arr: Box<Expr>,
        index: Box<Expr>,
        len: Box<Expr>,
        value: Box<Expr>,
        elem: IntTy,
    },
    /// A float constant, by its bits (RFC 0020). Never a NaN: source
    /// literals are finite.
    Float(u64, FloatTy),
    /// `-x` on a float: the sign flipped, never a trap.
    FNeg(Box<Expr>, FloatTy),
    /// `+ - * /` on floats (never `%`), rounded to nearest, ties to even,
    /// as C computes them with `FLT_EVAL_METHOD == 0`. Only `/` can trap:
    /// on a zero divisor (`0.0` or `-0.0`) unless the type is an IEEE
    /// type.
    FArith(ArithOp, Box<Expr>, Box<Expr>, FloatTy),
    /// A conversion `from -> to` where one side is a float (RFC 0020):
    /// float to float rounds to nearest (exact when widening; free
    /// between `f64` and `f64ieee`), integer to float rounds to nearest,
    /// and float to a fixed-width integer truncates toward zero and traps
    /// unless the truncated value fits (the C checks it since 1.6).
    FCast(Box<Expr>, Ty, Ty),
    /// `is_nan(x)`, `is_finite(x)`, `signbit(x)` (RFC 0020).
    FTest(FTest, Box<Expr>, FloatTy),
    /// `bit_cast(uN, x)` for a float `x` (RFC 0020): its bits; any NaN's
    /// bits when `x` is a NaN.
    Bits(Box<Expr>, FloatTy),
    /// `bit_cast(fN, x)` for an integer `x` (RFC 0020): the float with
    /// those bits.
    FromBits(Box<Expr>, FloatTy),
    /// `forall(var in lo..hi, body)` (`all`) or `exists(..)` (RFC 0012).
    /// `var` is bound in `body` only and ranges over `lo <= var < hi`
    /// (none when `hi <= lo`). The C evaluates `lo`, then `hi`, then
    /// `body` for `var = lo, lo + 1, ...` until the answer is known, so
    /// the body's traps are only known not to happen when the quantifier
    /// is a goal (then every iteration must be trap-free).
    Quant {
        all: bool,
        var: Var,
        lo: Box<Expr>,
        hi: Box<Expr>,
        body: Box<Expr>,
    },
    /// `value`, then `body` with `var` bound to it (RFC 0023): an argument
    /// of a call inlined into a specification, or a local of its callee.
    /// `var` is bound in `body` only, and its name is unique.
    Let {
        var: Var,
        value: Box<Expr>,
        body: Box<Expr>,
    },
    /// `cond`, then `then_` if it holds and `else_` if not (RFC 0023):
    /// the branches of an inlined callee. Only the branch taken is
    /// evaluated, so its traps are known not to happen only under the
    /// condition that leads to it.
    Ite {
        cond: Box<Expr>,
        then_: Box<Expr>,
        else_: Box<Expr>,
    },
    /// `cond`, which traps unless it holds, then `body` (RFC 0023): an
    /// inlined callee's `@requires`, checked on entry, or its `@assert`.
    Guard {
        cond: Box<Expr>,
        body: Box<Expr>,
    },
}

impl Expr {
    /// The expression's type.
    pub fn ty(&self) -> Ty {
        match self {
            Expr::Bool(_) | Expr::Not(_) | Expr::Cmp(..) | Expr::And(..) | Expr::Or(..) => Ty::Bool,
            Expr::Int(_, t)
            | Expr::Neg(_, t)
            | Expr::Arith(_, _, _, t)
            | Expr::Wrap(_, _, _, t)
            | Expr::Cast(_, _, t)
            | Expr::BitCast(_, _, t)
            | Expr::Bit(_, _, _, t)
            | Expr::BitNot(_, t) => Ty::Int(*t),
            Expr::Var(v) => v.ty,
            Expr::Select { elem, .. } => Ty::Int(*elem),
            Expr::Store { elem, .. } => Ty::Elems(*elem),
            Expr::Quant { .. } | Expr::FTest(..) => Ty::Bool,
            Expr::Float(_, t)
            | Expr::FNeg(_, t)
            | Expr::FArith(_, _, _, t)
            | Expr::FromBits(_, t) => Ty::Float(*t),
            Expr::FCast(_, _, to) => *to,
            Expr::Bits(_, t) => Ty::Int(t.bits_ty()),
            Expr::Let { body, .. } | Expr::Guard { body, .. } => body.ty(),
            Expr::Ite { then_, .. } => then_.ty(),
        }
    }
}

/// What an [`Stmt::Assert`] checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SiteKind {
    /// `@assert(e);`, keyed by the statement's span.
    Assert,
    /// A value flowing into a refined type, keyed by the value's span.
    Flow,
    /// The overflow check of a `+ - *` or of a negation, keyed by the
    /// operation's span (#63; unsigned ones since 1.6, RFC 0033).
    Overflow,
    /// The zero-divisor check of a `/` or `%`, keyed by the operation's
    /// span (#63).
    DivZero,
    /// The bounds check of an index `at(a, i)`, read or written, keyed by
    /// its span (#88).
    Bounds,
    /// The count (and, signed `<<`, overflow) check of a shift, keyed by
    /// the operation's span (#163).
    Shift,
    /// Code the C runs that VIR leaves out because it changes nothing VIR
    /// tracks (an expression it can't lower, evaluated for its effects):
    /// it may still trap. Never an obligation; a marker for the reference
    /// evaluator (#187), keyed by the expression's span.
    Opaque,
}

/// What a [`Stmt::Check`] requires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckGoal {
    /// The top operation of this `Arith`, `Neg` or shift does not trap
    /// (`+ - *` or negation overflow, a zero divisor, a shift count
    /// out of range or a signed `<<` that overflows), given that its
    /// operands were evaluated without trapping.
    Op(Expr),
    /// `0 <= index < len`, compared exactly (as the C does: a signed index
    /// is tested for `< 0`, then compared unsigned at 64 bits). `len` is a
    /// `usize`: an array's length, or a slice's (#155).
    InRange {
        index: Expr,
        len: Expr,
        /// What the length is the length of, as lowering to C must see it
        /// to remove the check: `len N` for an array of `N` elements,
        /// `slice s` for the slice named `s`.
        of: String,
    },
    /// `lo <= hi <= len`, the check of a sub-slice `at(s, lo..hi)` (RFC
    /// 0022). `lo`, `hi` and `len` are `usize`s, compared unsigned as the
    /// C does; `of` is as for `InRange`.
    SubRange {
        lo: Expr,
        hi: Expr,
        len: Expr,
        of: String,
    },
    /// A check the C performs that VIR can't state (an index into a slice
    /// whose length it doesn't know, or an index it doesn't model): never
    /// proven, listed so the report covers every check (#168). Also marks
    /// an `@assert` or a refinement flow whose condition VIR can't state
    /// (site kind `Assert` / `Flow`, never an obligation): the C checks it
    /// there, which the reference evaluator (#187) must know.
    Unproven(String),
}

/// A checked point in a body.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Site {
    pub kind: SiteKind,
    pub span: Span,
}

/// A termination measure (#294, RFC 0018): what gets smaller on every
/// iteration of a loop or every call around a recursive cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measure {
    /// The `@decreases` clause, or the loop's condition for an inferred
    /// measure.
    pub span: Span,
    pub kind: MeasureKind,
}

/// The two kinds of measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasureKind {
    /// `@decreases(e1, ..., en)`: integer components compared
    /// lexicographically, each lowered or why not. Each must be defined
    /// and non-negative where it is compared (an iteration's start, a
    /// function's entry), and the tuple must get strictly smaller.
    Explicit(Vec<Result<Expr, String>>),
    /// Inferred from a loop condition `lo < hi` or `lo <= hi` (or `hi >
    /// lo`, `hi >= lo`, or the first conjunct of an `&&` that is one): the
    /// gap `hi - lo`, as an unbounded integer, is positive (`<`) or
    /// non-negative (`<=`) whenever the body runs, and an iteration must
    /// not lower `lo`, not raise `hi`, and move one of them. No arithmetic,
    /// so nothing can overflow.
    Gap { lo: Expr, hi: Expr },
}

impl Measure {
    /// `@decreases(...)` as written, rather than inferred.
    pub fn is_explicit(&self) -> bool {
        matches!(self.kind, MeasureKind::Explicit(_))
    }
}

/// The measure of a loop with condition `cond` and no `@decreases`, when
/// its condition has the shape [`MeasureKind::Gap`] needs (#294).
pub fn inferred_measure(cond: &Expr, span: &Span) -> Option<Measure> {
    match cond {
        Expr::And(l, _) => inferred_measure(l, span),
        Expr::Cmp(op, a, b) if matches!(a.ty(), Ty::Int(_)) => {
            let (lo, hi) = match op {
                CmpOp::Lt | CmpOp::Le => (a, b),
                CmpOp::Gt | CmpOp::Ge => (b, a),
                CmpOp::Eq | CmpOp::Ne => return None,
            };
            Some(Measure {
                span: span.clone(),
                kind: MeasureKind::Gap {
                    lo: (**lo).clone(),
                    hi: (**hi).clone(),
                },
            })
        }
        _ => None,
    }
}

/// A loop with invariants (#23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loop {
    /// The loop statement's span.
    pub span: Span,
    /// Each `@invariant`, keyed by its source span, or why it can't be
    /// lowered (then it is simply not assumed).
    pub invariants: Vec<(Span, Result<Expr, String>)>,
    /// The variables the loop may change, each with the facts that hold
    /// whatever value it takes (the refinement of a refined variable).
    pub havoc: Vec<(Var, Option<Expr>)>,
    /// Evaluated at the head of every iteration, after the invariants.
    pub cond: Expr,
    /// The safety checks of `cond`'s operations ([`Stmt::Check`]s), which
    /// the C performs at the head of every iteration, before it tests the
    /// condition: each must hold at every head, on entry and at every back
    /// edge (#403). A condition that calls a function is lowered into the
    /// body instead (its checks with it), and this is empty.
    pub cond_checks: Vec<Stmt>,
    pub body: Vec<Stmt>,
    /// A `for` loop's step, run after the body and on `continue`.
    pub step: Vec<Stmt>,
    /// Its `@decreases` measure, or the one its condition gives (#294);
    /// `None` when it has neither.
    pub decreases: Option<Measure>,
}

/// A statement of a function body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt {
    /// `var := value` (a `let` or an assignment to a local).
    Assign { var: Var, value: Expr },
    /// A call. Arguments VIR can't represent are `None`; they are known
    /// not to affect modelled state. `dest`, if any, receives an
    /// unconstrained value of its type.
    Call {
        site: Span,
        callee: String,
        args: Vec<Option<Expr>>,
        /// The elements of each slice argument VIR models (RFC 0012), by
        /// position: what the callee's elements parameter (a
        /// [`Ty::Elems`] [`Param`] at that position) is bound to.
        elems: Vec<Option<Expr>>,
        dest: Option<Var>,
    },
    /// Evaluate for its traps and discard (`discard(e);`).
    Eval(Expr),
    If {
        cond: Expr,
        then_: Vec<Stmt>,
        else_: Vec<Stmt>,
    },
    /// `return e;` checks every `@ensures` with `result` bound to `e`.
    Return(Option<Expr>),
    /// Execution continues only if the condition holds (it traps
    /// otherwise): a `@requires` checked on entry.
    Assume(Expr),
    /// A checked point: an `@assert`, or a value flowing into a refined
    /// type. The target of its own obligation; for every other goal,
    /// execution continues only if it holds (its check traps otherwise, or
    /// it was proven).
    Assert { site: Site, cond: Expr },
    /// `ghost let`: `var := value`, with nothing assumed about traps. The
    /// ghost code may be erased from the C, so a goal after it holds only
    /// if `value` can't trap and is defined.
    Ghost { var: Var, value: Expr },
    /// A loop with invariants.
    Loop(Box<Loop>),
    /// A runtime safety check the C performs here (#63, #88): the target
    /// of its own obligation, and nothing for any other goal (its trap
    /// facts are already those of the operation that follows).
    Check { site: Site, goal: CheckGoal },
    /// `break` out of the innermost loop.
    Break,
    /// `continue` the innermost loop.
    Continue,
}

/// A modelled parameter.
#[derive(Debug, Clone)]
pub struct Param {
    /// Source name.
    pub source: String,
    /// Position in the parameter list (unmodelled ones included).
    pub index: usize,
    pub var: Var,
}

/// A function in VIR. Anything that could not be lowered carries the
/// reason, so it can be reported.
#[derive(Debug, Clone)]
pub struct Function {
    /// Mangled name (`mod__fn`).
    pub name: String,
    /// Parameters VIR models, in declaration order.
    pub params: Vec<Param>,
    /// `result` in `@ensures`, when the return type is modelled.
    pub result: Option<Var>,
    /// Each `@requires`, over the parameters.
    pub requires: Vec<Result<Expr, String>>,
    /// Each `@ensures`, over the parameters (current values at the
    /// `return`) and `result`.
    pub ensures: Vec<Result<Expr, String>>,
    /// The body, or why it isn't modelled.
    pub body: Result<Vec<Stmt>, String>,
    /// Does the function return a value? (Falling off the end of a
    /// non-void function is not a valid execution.)
    pub returns_value: bool,
    /// Do the parameters keep their entry values throughout the body?
    /// (See [`lower::params_stable`].) When the body isn't modelled and
    /// this is false, a clause over the parameters can't be related to
    /// their entry values.
    pub params_stable: bool,
    /// What the refined parameters' types guarantee on entry (#22).
    pub param_facts: Vec<Expr>,
    /// When the body is modelled only after abstracting a branch condition
    /// VIR cannot encode (#127): why. The abstraction over-approximates
    /// (both branches stay possible), so a proof still holds, but a
    /// counterexample may rely on the abstracted condition and is only
    /// inconclusive.
    pub abstracted: Option<String>,
    /// The callee `@ensures` clauses assumed after calls in the body
    /// (#87): callee (mangled), clause index, and the clause over the
    /// callee's parameters and `result`.
    pub assumed: Vec<(String, usize, Expr)>,
    /// Does the function model an enum tag (RFC 0011): a parameter,
    /// `result`, local or `match` of an enum with payloads, a constructor
    /// or `is(e, V)`? The tag is a plain `u32`, but the formal semantics
    /// doesn't relate it to the enum yet (see `sexp::beyond_the_semantics`).
    pub tags: bool,
    /// The elements of a slice `result`, when modelled (RFC 0012).
    pub result_elems: Option<Var>,
    /// The payload of an `opt` / `res` `result`, when modelled (#285, see
    /// [`PAYLOAD_SUFFIX`]): assigned before every `return`, so an
    /// `@ensures` reads it there (`unwrap_or(result, d)`).
    pub result_payload: Option<Var>,
    /// The callees (mangled, sorted) whose calls keep every slice's
    /// elements because they never write memory ([`Ctx::pure_fns`], RFC
    /// 0012). A property of their bodies, not their signatures, so the
    /// function proof cache keys on it.
    pub pure_callees: Vec<String>,
    /// Why the length of a container parameter is not tracked in the body
    /// (another parameter could change it), when that is so: said where a
    /// call-site precondition needs the length.
    pub len_note: Option<String>,
    /// The function's `@decreases` measure over its parameters on entry
    /// (#294): always [`MeasureKind::Explicit`].
    pub decreases: Option<Measure>,
    /// The functions inlined into its specifications (RFC 0023), each with
    /// its definition, sorted: a property of their bodies, so the
    /// function proof cache keys on it.
    pub inlined: Vec<String>,
}

/// What a call may assume about a callee once it returns (#87): the
/// callee's `@ensures` clauses that hold whenever execution continues
/// past the call, over its parameters and `result`.
#[derive(Debug, Clone)]
pub struct CalleeEnsures {
    /// The callee's modelled parameters.
    pub params: Vec<Param>,
    /// `result`, when the return type is modelled.
    pub result: Option<Var>,
    /// The elements of a slice `result` (RFC 0012).
    pub result_elems: Option<Var>,
    /// The payload of an `opt` / `res` `result` (#285).
    pub result_payload: Option<Var>,
    /// Clause index and clause.
    pub clauses: Vec<(usize, Expr)>,
}

/// The argument a callee parameter `var` at position `index` is bound to
/// at a call with arguments `args` and slice elements `elems` (see
/// [`Stmt::Call`]): the elements for a [`Ty::Elems`] parameter (RFC 0012),
/// else the argument. `None` when VIR doesn't model it.
pub fn arg_for<'e>(
    var: &Var,
    index: usize,
    args: &'e [Option<Expr>],
    elems: &'e [Option<Expr>],
) -> Option<&'e Expr> {
    let from = if matches!(var.ty, Ty::Elems(_)) {
        elems
    } else {
        args
    };
    from.get(index)?.as_ref()
}

/// The elements parameters of `f` (RFC 0012), and the variables that
/// stand for them at a `return`: `p.s/elems@ret`.
pub fn elems_at_return(f: &Function) -> Vec<(Var, Var)> {
    f.params
        .iter()
        .filter(|p| matches!(p.var.ty, Ty::Elems(_)))
        .map(|p| {
            (
                p.var.clone(),
                Var {
                    name: format!("{}@ret", p.var.name),
                    ty: p.var.ty,
                },
            )
        })
        .collect()
}

/// `e`, an `@ensures` of `f`, about the slices' elements at the `return`
/// rather than on entry (RFC 0012): the body may have written them, so a
/// comparison with a `@requires` must not read them as one value.
pub fn at_return(f: &Function, e: &Expr) -> Expr {
    elems_at_return(f).iter().fold(e.clone(), |e, (from, to)| {
        subst_var(&e, &from.name, &Expr::Var(to.clone()))
    })
}

/// SMT symbol of `self` in a lowered refinement predicate.
pub const SELF_SYMBOL: &str = "r.self";

/// `e` with the variable named `name` replaced by `with`. `with` must be
/// side-effect-free and trap-free (a variable or a constant).
pub fn subst_var(e: &Expr, name: &str, with: &Expr) -> Expr {
    map_vars(e, &VarMap::Subst { name, with })
}

/// `e` with every variable `x` renamed `<prefix>x` (RFC 0023): a fresh
/// copy of an inlined callee, every one of whose variables is bound in
/// it (parameters, locals and quantifier variables).
pub fn rename_vars(e: &Expr, prefix: &str) -> Expr {
    map_vars(e, &VarMap::Rename(prefix))
}

/// What [`map_vars`] does to the variables of an expression.
enum VarMap<'a> {
    /// Replace the free occurrences of `name` by `with` ([`subst_var`]).
    Subst { name: &'a str, with: &'a Expr },
    /// Rename every variable, binders included ([`rename_vars`]).
    Rename(&'a str),
}

impl VarMap<'_> {
    fn var(&self, v: &Var) -> Option<Expr> {
        match self {
            VarMap::Subst { name, with } => (v.name == *name).then(|| (*with).clone()),
            VarMap::Rename(_) => Some(Expr::Var(self.binder(v))),
        }
    }

    /// The variable a quantifier or `Let` binds, as it is in the result.
    fn binder(&self, v: &Var) -> Var {
        match self {
            VarMap::Subst { .. } => v.clone(),
            VarMap::Rename(prefix) => Var {
                name: format!("{}{}", prefix, v.name),
                ty: v.ty,
            },
        }
    }

    /// Does binding `v` hide the variable being replaced from its body?
    fn shadows(&self, v: &Var) -> bool {
        matches!(self, VarMap::Subst { name, .. } if v.name == *name)
    }
}

/// [`subst_var`] and [`rename_vars`]: one walk over every node, so a new
/// node is handled by both.
fn map_vars(e: &Expr, m: &VarMap<'_>) -> Expr {
    let go = |x: &Expr| Box::new(map_vars(x, m));
    match e {
        Expr::Var(v) => m.var(v).unwrap_or_else(|| e.clone()),
        Expr::Bool(_) | Expr::Int(..) => e.clone(),
        Expr::Not(a) => Expr::Not(go(a)),
        Expr::Neg(a, t) => Expr::Neg(go(a), *t),
        Expr::Arith(op, a, b, t) => Expr::Arith(*op, go(a), go(b), *t),
        Expr::Wrap(op, a, b, t) => Expr::Wrap(*op, go(a), go(b), *t),
        Expr::Cmp(op, a, b) => Expr::Cmp(*op, go(a), go(b)),
        Expr::And(a, b) => Expr::And(go(a), go(b)),
        Expr::Or(a, b) => Expr::Or(go(a), go(b)),
        Expr::Cast(a, f, t) => Expr::Cast(go(a), *f, *t),
        Expr::BitCast(a, f, t) => Expr::BitCast(go(a), *f, *t),
        Expr::Bit(op, a, b, t) => Expr::Bit(*op, go(a), go(b), *t),
        Expr::BitNot(a, t) => Expr::BitNot(go(a), *t),
        Expr::Float(..) => e.clone(),
        Expr::FNeg(a, t) => Expr::FNeg(go(a), *t),
        Expr::FArith(op, a, b, t) => Expr::FArith(*op, go(a), go(b), *t),
        Expr::FCast(a, f, t) => Expr::FCast(go(a), *f, *t),
        Expr::FTest(k, a, t) => Expr::FTest(*k, go(a), *t),
        Expr::Bits(a, t) => Expr::Bits(go(a), *t),
        Expr::FromBits(a, t) => Expr::FromBits(go(a), *t),
        Expr::Select {
            arr,
            index,
            len,
            elem,
        } => Expr::Select {
            arr: go(arr),
            index: go(index),
            len: go(len),
            elem: *elem,
        },
        Expr::Store {
            arr,
            index,
            len,
            value,
            elem,
        } => Expr::Store {
            arr: go(arr),
            index: go(index),
            len: go(len),
            value: go(value),
            elem: *elem,
        },
        // `var` is bound in the body: when substituting, an occurrence of
        // `name` there is the quantifier's own (bound names are unique, so
        // `with` never mentions it).
        Expr::Quant {
            all,
            var,
            lo,
            hi,
            body,
        } => Expr::Quant {
            all: *all,
            var: m.binder(var),
            lo: go(lo),
            hi: go(hi),
            body: if m.shadows(var) {
                body.clone()
            } else {
                go(body)
            },
        },
        Expr::Let { var, value, body } => Expr::Let {
            var: m.binder(var),
            value: go(value),
            body: if m.shadows(var) {
                body.clone()
            } else {
                go(body)
            },
        },
        Expr::Ite { cond, then_, else_ } => Expr::Ite {
            cond: go(cond),
            then_: go(then_),
            else_: go(else_),
        },
        Expr::Guard { cond, body } => Expr::Guard {
            cond: go(cond),
            body: go(body),
        },
    }
}

/// The number of nodes of `e`.
pub fn size(e: &Expr) -> usize {
    let mut n = 0;
    walk(e, &mut |_| n += 1);
    n
}

/// Call `f` on `e` and every sub-expression of it (pre-order).
pub fn walk(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    match e {
        Expr::Bool(_) | Expr::Int(..) | Expr::Var(_) | Expr::Float(..) => {}
        Expr::Not(a)
        | Expr::Neg(a, _)
        | Expr::Cast(a, _, _)
        | Expr::BitCast(a, _, _)
        | Expr::BitNot(a, _)
        | Expr::FNeg(a, _)
        | Expr::FCast(a, _, _)
        | Expr::FTest(_, a, _)
        | Expr::Bits(a, _)
        | Expr::FromBits(a, _) => walk(a, f),
        Expr::FArith(_, a, b, _)
        | Expr::Arith(_, a, b, _)
        | Expr::Wrap(_, a, b, _)
        | Expr::Bit(_, a, b, _)
        | Expr::Cmp(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b) => {
            walk(a, f);
            walk(b, f);
        }
        Expr::Select {
            arr, index, len, ..
        } => {
            walk(arr, f);
            walk(index, f);
            walk(len, f);
        }
        Expr::Store {
            arr,
            index,
            len,
            value,
            ..
        } => {
            walk(arr, f);
            walk(index, f);
            walk(len, f);
            walk(value, f);
        }
        Expr::Quant { lo, hi, body, .. } => {
            walk(lo, f);
            walk(hi, f);
            walk(body, f);
        }
        Expr::Let { value, body, .. } => {
            walk(value, f);
            walk(body, f);
        }
        Expr::Ite { cond, then_, else_ } => {
            walk(cond, f);
            walk(then_, f);
            walk(else_, f);
        }
        Expr::Guard { cond, body } => {
            walk(cond, f);
            walk(body, f);
        }
    }
}

/// Program-wide context for lowering functions to VIR: constants, and
/// the refinements (#22) with their predicates in VIR.
#[derive(Debug, Default)]
pub struct Ctx<'a> {
    pub refinements: Option<&'a crate::refine::Refinements>,
    /// Each refined alias's predicate over [`SELF_SYMBOL`], or why it
    /// can't be lowered.
    pub preds: std::collections::HashMap<String, Result<Expr, String>>,
    /// Integer and bool constants whose value is a literal, by the name
    /// references carry after qualification (`MAX`, `net::PORT`).
    pub consts: std::collections::HashMap<String, Expr>,
    /// The length of every slice constant (`bytes("...")`), by name (#155).
    pub slice_consts: std::collections::HashMap<String, i128>,
    /// For each function (mangled) whose `@ensures` a caller may assume
    /// after a direct call: the clauses, see [`CalleeEnsures`].
    pub callee_ensures: std::collections::HashMap<String, CalleeEnsures>,
    /// Every enum, by canonical name: binders of a `match` take their
    /// payload types from it (RFC 0011).
    pub enums: std::collections::HashMap<String, crate::ast::EnumDecl>,
    /// The modelled return type of every function, by mangled name: the
    /// type lowering to C gives a direct call when it picks an overflow
    /// check (`Lower::infer_expr_type` reads the declared return type).
    pub returns: std::collections::HashMap<String, Ty>,
    /// The functions, by mangled name, that never write memory (RFC
    /// 0012): no store through an index, a pointer or a field, no
    /// `unsafe`, and calls only to such functions. A call to one keeps the
    /// elements of every slice; any other call forgets them.
    pub pure_fns: std::collections::HashSet<String>,
    /// Functions that return their one container parameter's length
    /// (`vec::len` and its instances), by mangled name: a call is that
    /// length (since 1.6, #245).
    pub len_accessors: std::collections::HashSet<String>,
    /// The prelude's types ([`PreludeTypes`]).
    pub prelude: PreludeTypes,
    /// The struct, enum and opaque types (by name, after
    /// monomorphisation) through which memory can only be changed by
    /// references the no-alias rule tracks (#286, RFC 0016): no raw
    /// pointer outside the prelude's own containers, no function value,
    /// no type VIR can't see. See [`collect_alias_covered`].
    pub alias_covered: std::collections::HashSet<String>,
    /// Fields of non-generic user and library module structs, by every
    /// name a parameter type may spell it (`Guard`, `guard::Guard`): what
    /// a place behind a reference parameter can be (#271).
    pub structs: std::collections::HashMap<String, Vec<(String, crate::ast::TypeExpr)>>,
    /// The parameter types of every function that is not generic, by
    /// mangled name: a call binds the callee's places to the caller's
    /// (#271, `lower::places_of`).
    pub param_types: std::collections::HashMap<String, Vec<crate::ast::TypeExpr>>,
    /// The functions a call in a specification is inlined to (RFC 0023),
    /// by mangled name: see [`Inline`].
    pub inline: std::collections::HashMap<String, Inline>,
    /// Why each other function a specification may call is not inlined,
    /// by mangled name, for messages.
    pub inline_why: std::collections::HashMap<String, String>,
    /// The transparent functions (#285, see
    /// [`crate::spec_calls::transparent_shape`]), by mangled name, as
    /// [`Inline`]s: a direct call to one in a function body returns the
    /// value of its body, as a call to a specification function does.
    /// Never inlined into a specification. Each with where its
    /// declaration starts: a call uses it only from the same source file,
    /// or when it is the prelude's ([`same_unit`]).
    pub transparent: std::collections::HashMap<String, (Inline, usize)>,
    /// The functions the prelude defines (monomorphized instances
    /// included), by mangled name (`math__min_i32`): calls whose value
    /// VIR may state from what the prelude's code computes (#285).
    pub prelude_fns: std::collections::HashSet<String>,
    /// Model the values of calls to transparent functions and to the
    /// prelude's `math::min` / `max` / `clamp` (#285). Only for proofs:
    /// VIR that is run or compiled (the reference evaluator, the Pancake
    /// backend) keeps every call a call.
    pub exact_calls: bool,
}

/// A function a specification calls, as the verifier inlines it (RFC
/// 0023): its modelled parameters, its `@requires` when its entry check
/// runs (each traps unless it holds, in order), and its body as one
/// expression over the parameters. Every variable in `guard` and `body`
/// is a parameter or bound inside them, so a copy with its variables
/// renamed apart ([`rename_vars`]) can be bound to any arguments.
#[derive(Debug, Clone)]
pub struct Inline {
    pub params: Vec<Param>,
    /// The `@requires` checked on entry, in order; empty when the callee
    /// runs at V0 (which checks none).
    pub guard: Vec<Expr>,
    pub body: Expr,
    /// For a function that returns an `opt` / `res` (#285, transparent
    /// functions only), `body` is its variant, and this its payload when
    /// VIR models it (see [`PAYLOAD_SUFFIX`]).
    pub payload: Option<Expr>,
    /// Does it return an `opt` / `res` (`body` is the variant)? Such a
    /// function is only ever inlined at a call (#285), never into an
    /// expression.
    pub tagged: bool,
    /// For a transparent procedure (#285: it returns nothing and writes
    /// through `mref` parameters), the value each place behind a
    /// reference parameter (#271) holds when it returns, by the place's
    /// parameter variable; `body` is then `true` and means nothing. Only
    /// ever applied at a call, to the caller's places the arguments point
    /// to.
    pub writes: Vec<(Var, Expr)>,
}

/// May a function starting at `caller` use the body of a transparent
/// function starting at `callee` (#285)? When both are in the same source
/// file, or the callee is the prelude's. Per-module checking (RFC 0015)
/// elides the bodies of unchanged module files: within one file a caller
/// is proven again exactly when the callee's body is there, and the
/// prelude's bodies are always there, so a proof never depends on whether
/// another file's bodies were elided.
pub fn same_unit(caller: usize, callee: usize) -> bool {
    use crate::diag::files::{MODULE_BASE, PRELUDE_BASE};
    if callee >= PRELUDE_BASE {
        return true;
    }
    if caller < MODULE_BASE || callee < MODULE_BASE {
        return caller < MODULE_BASE && callee < MODULE_BASE;
    }
    match (
        crate::diag::files::file_range(caller),
        crate::diag::files::file_range(callee),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The callee of the `Stmt::Call` that gives a new local `Vec`'s tracked
/// elements (#285) their unknown start. Unlike any other unknown value,
/// a model may rely on it: none of those elements is read before it is
/// written, so every value of them is one a run can have.
pub const FRESH_VEC_ELEMS: &str = "<new vector's elements>";

/// The types the prelude declares, as far as VIR needs them (#245).
#[derive(Debug, Clone, Default)]
pub struct PreludeTypes {
    /// Every struct and opaque type (after monomorphisation: `Vec_i32`,
    /// `Str`, `CapFsRead`), by name.
    pub all: std::collections::HashSet<String>,
    /// The structs with a `len: usize` field (`Vec_i32`, `Deque_u8`): a
    /// `ref` to one is modelled by its length.
    pub with_len: std::collections::HashSet<String>,
    /// Concrete prelude containers with both length and capacity fields.
    pub with_cap: std::collections::HashSet<String>,
    /// The concrete backing vector of the prelude string, when resolved.
    pub str_data: Option<crate::ast::TypeExpr>,
}

impl<'a> Ctx<'a> {
    /// Collect constants from `file` and lower every refinement predicate
    /// with the typechecker's `types`.
    pub fn new(
        file: &crate::ast::File,
        types: Option<&crate::typecheck::TypeTable>,
        refinements: Option<&'a crate::refine::Refinements>,
    ) -> Self {
        let mut ctx = Ctx {
            refinements,
            preds: Default::default(),
            consts: Default::default(),
            slice_consts: Default::default(),
            callee_ensures: Default::default(),
            returns: Default::default(),
            pure_fns: Default::default(),
            len_accessors: Default::default(),
            prelude: Default::default(),
            alias_covered: Default::default(),
            enums: Default::default(),
            structs: Default::default(),
            param_types: Default::default(),
            inline: Default::default(),
            inline_why: Default::default(),
            transparent: Default::default(),
            prelude_fns: Default::default(),
            exact_calls: false,
        };
        collect_prelude_types(&file.items, &mut ctx.prelude);
        ctx.alias_covered = collect_alias_covered(&file.items);
        collect_structs(&file.items, &mut Vec::new(), &mut ctx.structs);
        // Inside a module its structs are spelled bare (`Guard`): also
        // known by that name when no other module has one so named.
        let mut bare: std::collections::HashMap<String, Vec<String>> = Default::default();
        for k in ctx.structs.keys().filter(|k| k.contains("::")) {
            let b = k.rsplit("::").next().unwrap_or(k).to_string();
            bare.entry(b).or_default().push(k.clone());
        }
        for (b, full) in bare {
            if ctx.structs.contains_key(&b) {
                // A top-level struct of that name too: a bare spelling is
                // ambiguous, so it names neither (no places, no fields).
                ctx.structs.remove(&b);
            } else if let [only] = full.as_slice() {
                let fields = ctx.structs[only].clone();
                ctx.structs.insert(b, fields);
            }
        }
        collect_param_types(&file.items, &mut Vec::new(), &mut ctx.param_types);
        collect_consts(
            &file.items,
            &mut Vec::new(),
            &mut ctx.consts,
            &mut ctx.slice_consts,
        );
        collect_enums(&file.items, &mut Vec::new(), &mut ctx.enums);
        collect_returns(&file.items, &mut Vec::new(), &ctx.enums, &mut ctx.returns);
        collect_prelude_fns(&file.items, &mut Vec::new(), &mut ctx.prelude_fns);
        ctx.pure_fns = pure_functions(&file.items, &ctx.enums);
        let mut accessors = Default::default();
        collect_len_accessors(&file.items, &mut Vec::new(), &ctx, &mut accessors);
        ctx.len_accessors = accessors;
        if let Some(r) = refinements {
            for (name, def) in &r.defs {
                let lowered = lower::refinement_pred(def, types, &ctx);
                ctx.preds.insert(name.clone(), lowered);
            }
        }
        ctx
    }

    /// The predicate of refined alias `alias` instantiated at `value` (a
    /// variable).
    pub fn instantiate(&self, alias: &str, value: &Expr) -> Result<Expr, String> {
        let p = self
            .preds
            .get(alias)
            .ok_or_else(|| format!("unknown refinement `{}`", alias))?
            .clone()?;
        Ok(subst_var(&p, SELF_SYMBOL, value))
    }

    /// The refined alias of `function`'s parameter `index`.
    pub fn param_refinement(&self, function: &str, index: usize) -> Option<&str> {
        self.refinements?
            .signature(function)?
            .params
            .get(index)?
            .as_deref()
    }

    /// The refined alias of `function`'s return type.
    pub fn ret_refinement(&self, function: &str) -> Option<&str> {
        self.refinements?.signature(function)?.ret.as_deref()
    }

    /// The flow at `span` in `function`.
    pub fn flow(&self, function: &str, span: &Span) -> Option<&crate::refine::Flow> {
        self.refinements?.flow(function, span)
    }
}

/// The functions that never write memory (see [`Ctx::pure_fns`]), by
/// mangled name: the greatest set closed under "its calls are all to
/// members", found by removing offenders until none is left.
fn pure_functions(
    items: &[crate::ast::Item],
    enums: &std::collections::HashMap<String, crate::ast::EnumDecl>,
) -> std::collections::HashSet<String> {
    use crate::ast::{Expr as E, Item, Stmt as S};
    // A variant constructor (`E_V(..)`, RFC 0011) builds a value and
    // writes no memory: it is not a callee.
    let variants: std::collections::HashSet<String> = enums
        .iter()
        .flat_map(|(e, d)| {
            d.variants
                .iter()
                .map(move |v| format!("{}_{}", e, v.name).replace("::", "__"))
        })
        .collect();
    fn collect<'i>(
        items: &'i [Item],
        path: &mut Vec<String>,
        out: &mut Vec<(String, &'i crate::ast::FnDecl)>,
    ) {
        for item in items {
            match item {
                Item::Fn(f) => {
                    let mut p = path.clone();
                    p.push(f.name.clone());
                    out.push((p.join("__"), f));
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
    let mut fns = Vec::new();
    collect(items, &mut Vec::new(), &mut fns);
    let elision = crate::db::units::elision().filter(|e| e.proving());
    // What each function calls, or `None` when it may write memory itself.
    let calls: Vec<(String, Option<Vec<String>>)> = fns
        .iter()
        .map(|(name, f)| {
            // An elided body is empty. Recover its local writes and
            // edges before computing the fixed point over this program.
            if let Some(record) = elision
                .as_ref()
                .and_then(|e| e.get(f.span.start))
                .and_then(|f| f.prove.as_ref())
            {
                return (name.clone(), record.memory_calls.clone());
            }
            let mut ok = f.generics.is_empty() && !f.is_unsafe && !f.is_test;
            let mut locals: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
            lower::for_each_stmt_in_block(&f.body, &mut |s| match s {
                S::Assign { lhs, .. } if !matches!(lhs, E::Ident { .. }) => ok = false,
                S::Unsafe { .. } => ok = false,
                S::Let { name, .. } | S::GhostLet { name, .. } => locals.push(name),
                S::IfLet {
                    name, else_name, ..
                } => {
                    locals.push(name);
                    locals.extend(else_name.iter().map(String::as_str));
                }
                S::Match { arms, .. } => {
                    for arm in arms {
                        locals.extend(arm.pattern.kind.bound_names());
                    }
                }
                S::For {
                    init: Some(crate::ast::ForInit::Assign { lhs, .. }),
                    step,
                    ..
                } => {
                    ok &= matches!(lhs, E::Ident { .. });
                    if let Some(crate::ast::ForStep::Assign { lhs, .. }) = step {
                        ok &= matches!(lhs, E::Ident { .. });
                    }
                }
                S::For {
                    init,
                    step: Some(crate::ast::ForStep::Assign { lhs, .. }),
                    ..
                } => {
                    if let Some(crate::ast::ForInit::Let { name, .. }) = init {
                        locals.push(name);
                    }
                    ok &= matches!(lhs, E::Ident { .. });
                }
                S::For {
                    init: Some(crate::ast::ForInit::Let { name, .. }),
                    ..
                } => locals.push(name),
                _ => {}
            });
            let mut exprs = Vec::new();
            lower::exprs_of_body(f, &mut exprs);
            let mut callees = Vec::new();
            for e in exprs {
                lower::visit(e, &mut |x| {
                    if let E::Call { callee, .. } = x {
                        match lower::callee_name(callee) {
                            // A call through a local holds a function
                            // pointer: unknown.
                            Some(c)
                                if !locals.contains(&c.as_str())
                                    && variants.contains(&c.replace("::", "__")) => {}
                            Some(c) if !locals.contains(&c.as_str()) => {
                                callees.push(c.replace("::", "__"))
                            }
                            _ => ok = false,
                        }
                    }
                });
            }
            (name.clone(), ok.then_some(callees))
        })
        .collect();
    let mut pure: std::collections::HashSet<String> = calls
        .iter()
        .filter(|(_, c)| c.is_some())
        .map(|(n, _)| n.clone())
        .collect();
    loop {
        let before = pure.len();
        for (name, c) in &calls {
            if let Some(c) = c
                && c.iter().any(|callee| !pure.contains(callee))
            {
                pure.remove(name);
            }
        }
        if pure.len() == before {
            break;
        }
    }
    if let Some(e) = elision {
        for ((_, f), (_, edges)) in fns.into_iter().zip(calls) {
            if let Some(record) = e.get(f.span.start).and_then(|f| f.prove.as_ref()) {
                if record
                    .memory_deps
                    .iter()
                    .any(|(name, was_pure)| pure.contains(name) != *was_pure)
                {
                    e.mark_stale();
                }
            } else {
                e.note_memory(f.span.start, edges);
            }
        }
    }
    pure
}

/// The struct and opaque types declared in the prelude (by their span),
/// and those of them with a `len: usize` field. Prelude types are
/// declared at the top level.
fn collect_prelude_types(items: &[crate::ast::Item], out: &mut PreludeTypes) {
    use crate::ast::{Item, PrimitiveType, TypeExpr};
    let prelude = |span: &Span| span.start >= crate::diag::files::PRELUDE_BASE;
    for item in items {
        match item {
            Item::Struct(s) if prelude(&s.span) => {
                out.all.insert(s.name.clone());
                if s.fields
                    .iter()
                    .any(|f| f.name == "len" && f.ty == TypeExpr::Primitive(PrimitiveType::Usize))
                {
                    out.with_len.insert(s.name.clone());
                    if s.fields.iter().any(|f| {
                        f.name == "cap" && f.ty == TypeExpr::Primitive(PrimitiveType::Usize)
                    }) {
                        out.with_cap.insert(s.name.clone());
                    }
                }
                if s.name == "Str" {
                    out.str_data = s
                        .fields
                        .iter()
                        .find(|f| f.name == "data")
                        .map(|f| f.ty.clone());
                }
            }
            Item::Opaque(o) if prelude(&o.span) => {
                out.all.insert(o.name.clone());
            }
            _ => {}
        }
    }
}

/// The types whose values can change memory only through references the
/// no-alias rule tracks (#286, RFC 0016): enums; the prelude's opaque
/// types; and structs whose fields are all of a covered type (`ref` /
/// `mref` / `opt` / `res` / arrays of one, primitives, slices of
/// primitives). A prelude struct's raw-pointer fields (a `Vec`'s buffer)
/// count as covered when what they point to is: the buffer is the
/// container's own, written only by the prelude, which keeps the rule.
/// A raw pointer anywhere else, a function value, or a name not declared
/// here is not covered. Computed as a greatest fixpoint, so a recursive
/// struct is covered unless something in it is not.
pub fn collect_alias_covered(items: &[crate::ast::Item]) -> std::collections::HashSet<String> {
    use crate::ast::{Item, TypeExpr};
    let prelude = |span: &Span| span.start >= crate::diag::files::PRELUDE_BASE;
    // (name, declared in the prelude, field types, type parameters)
    type Decl = (String, bool, Vec<TypeExpr>, Vec<String>);
    let mut structs: Vec<Decl> = Vec::new();
    let mut covered = std::collections::HashSet::new();
    fn walk(
        items: &[Item],
        path: &mut Vec<String>,
        prelude: &dyn Fn(&Span) -> bool,
        structs: &mut Vec<Decl>,
        covered: &mut std::collections::HashSet<String>,
    ) {
        let named = |path: &[String], n: &str| {
            let mut out = vec![n.to_string()];
            if !path.is_empty() {
                out.push(format!("{}::{}", path.join("::"), n));
            }
            out
        };
        for item in items {
            match item {
                Item::Struct(s) => {
                    for n in named(path, &s.name) {
                        structs.push((
                            n,
                            prelude(&s.span),
                            s.fields.iter().map(|f| f.ty.clone()).collect(),
                            s.generics.iter().map(|g| g.name.clone()).collect(),
                        ));
                    }
                }
                Item::Enum(e) => {
                    for n in named(path, &e.name) {
                        covered.insert(n);
                    }
                }
                Item::Opaque(o) if prelude(&o.span) => {
                    for n in named(path, &o.name) {
                        covered.insert(n);
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, prelude, structs, covered);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    walk(items, &mut Vec::new(), &prelude, &mut structs, &mut covered);
    for (n, ..) in &structs {
        covered.insert(n.clone());
    }
    fn ok(ty: &TypeExpr, in_prelude: bool, covered: &dyn Fn(&str) -> bool) -> bool {
        match ty {
            TypeExpr::Primitive(_) | TypeExpr::Void => true,
            TypeExpr::Ref(t)
            | TypeExpr::Mref(t)
            | TypeExpr::Opt(t)
            | TypeExpr::Arr(t, _)
            | TypeExpr::Untrusted(t) => ok(t, in_prelude, covered),
            TypeExpr::Res(a, b) => ok(a, in_prelude, covered) && ok(b, in_prelude, covered),
            TypeExpr::Slice(t) => matches!(**t, TypeExpr::Primitive(_)),
            TypeExpr::Raw(t) | TypeExpr::Rawm(t) => {
                crate::fault::active("vir-noalias-raw-covered")
                    || (in_prelude && ok(t, in_prelude, covered))
            }
            TypeExpr::Named(n) => covered(n),
            TypeExpr::NamedGeneric(n, args) => {
                covered(n) && args.iter().all(|a| ok(a, in_prelude, covered))
            }
            TypeExpr::Fn { .. } | TypeExpr::Own(_) | TypeExpr::Infer => false,
        }
    }
    loop {
        let before = covered.len();
        for (n, in_prelude, fields, generics) in &structs {
            // A generic declaration's own type parameters stand for
            // whatever its uses pass, which are checked there. (Looked up
            // beside the set, not added to a copy of it: a copy per struct
            // was quadratic, 6 s of a build at 1M lines, #231.)
            let is_covered = |t: &str| covered.contains(t) || generics.iter().any(|g| g == t);
            if covered.contains(n) && !fields.iter().all(|t| ok(t, *in_prelude, &is_covered)) {
                covered.remove(n);
            }
        }
        if covered.len() == before {
            break;
        }
    }
    covered
}

/// Non-generic user and library module structs with their fields (#271), by their
/// name, their path (`guard::Guard`) and their mangled path.
fn collect_structs(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    out: &mut std::collections::HashMap<String, Vec<(String, crate::ast::TypeExpr)>>,
) {
    for item in items {
        match item {
            crate::ast::Item::Struct(s)
                // Built-in containers at the prelude root have dedicated
                // views. Module records use ordinary field and alias rules.
                if s.generics.is_empty()
                    && (s.span.start < crate::diag::files::PRELUDE_BASE || !path.is_empty()) =>
            {
                let fields: Vec<(String, crate::ast::TypeExpr)> = s
                    .fields
                    .iter()
                    .map(|f| (f.name.clone(), f.ty.clone()))
                    .collect();
                let mut p = path.clone();
                p.push(s.name.clone());
                out.insert(p.join("::"), fields.clone());
                out.insert(p.join("__"), fields.clone());
                if path.is_empty() {
                    out.insert(s.name.clone(), fields);
                }
            }
            crate::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_structs(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// The parameter types of every function that is not generic, by
/// mangled name (#271).
fn collect_param_types(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    out: &mut std::collections::HashMap<String, Vec<crate::ast::TypeExpr>>,
) {
    for item in items {
        match item {
            crate::ast::Item::Fn(f) if f.generics.is_empty() => {
                let mut p = path.clone();
                p.push(f.name.clone());
                out.insert(
                    p.join("__"),
                    f.params.iter().map(|p| p.ty.clone()).collect(),
                );
            }
            crate::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_param_types(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// The functions [`lower::is_len_accessor`] recognises, by mangled name.
fn collect_len_accessors(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    ctx: &Ctx<'_>,
    out: &mut std::collections::HashSet<String>,
) {
    for item in items {
        match item {
            crate::ast::Item::Fn(f) if lower::is_len_accessor(f, &ctx.prelude) => {
                let mut p = path.clone();
                p.push(f.name.clone());
                out.insert(p.join("__"));
            }
            crate::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_len_accessors(body, path, ctx, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// Every enum declaration, by canonical name (`E`, `m::E`).
fn collect_enums(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    out: &mut std::collections::HashMap<String, crate::ast::EnumDecl>,
) {
    for item in items {
        match item {
            crate::ast::Item::Enum(e) => {
                let mut p = path.clone();
                p.push(e.name.clone());
                out.insert(p.join("::"), e.clone());
            }
            crate::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_enums(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// The modelled return types of non-generic functions, by mangled name.
/// The mangled names of the functions the prelude defines (#285).
fn collect_prelude_fns(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    out: &mut std::collections::HashSet<String>,
) {
    for item in items {
        match item {
            crate::ast::Item::Fn(f) if f.span.start >= crate::diag::files::PRELUDE_BASE => {
                let mut p = path.clone();
                p.push(f.name.clone());
                out.insert(p.join("__"));
            }
            crate::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_prelude_fns(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

fn collect_returns(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    enums: &std::collections::HashMap<String, crate::ast::EnumDecl>,
    out: &mut std::collections::HashMap<String, Ty>,
) {
    for item in items {
        match item {
            crate::ast::Item::Fn(f) if f.generics.is_empty() => {
                if let Some(t) = Ty::of_in(&f.return_type, Some(enums)) {
                    let mut p = path.clone();
                    p.push(f.name.clone());
                    out.insert(p.join("__"), t);
                }
            }
            crate::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_returns(body, path, enums, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// Integer and bool constants whose value fastC evaluates (#163) and
/// that is the same on every target, and the length of every slice
/// constant (`bytes("...")`, #155).
fn collect_consts(
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    out: &mut std::collections::HashMap<String, Expr>,
    slices: &mut std::collections::HashMap<String, i128>,
) {
    let table = crate::consteval::Table::new(items);
    collect_consts_in(items, items, path, &table, out, slices);
}

fn collect_consts_in(
    root: &[crate::ast::Item],
    items: &[crate::ast::Item],
    path: &mut Vec<String>,
    table: &crate::consteval::Table,
    out: &mut std::collections::HashMap<String, Expr>,
    slices: &mut std::collections::HashMap<String, i128>,
) {
    use crate::ast::{ConstExpr, Item, TypeExpr};
    use crate::consteval::Value;
    for item in items {
        match item {
            Item::Const(c) => {
                let name = if path.is_empty() {
                    c.name.clone()
                } else {
                    format!("{}::{}", path.join("::"), c.name)
                };
                if let TypeExpr::Slice(elem) = &c.ty {
                    let mut v = &c.value;
                    while let ConstExpr::Paren(inner) = v {
                        v = inner;
                    }
                    if let ConstExpr::Bytes(b) = v {
                        slices.insert(name, b.len() as i128);
                    } else if let ConstExpr::Embed(e) = v
                        && let Some(d) = &e.data
                        && let Some(size) = crate::embed::element_size_in(elem, root)
                        && size > 0
                    {
                        // An embedded table's length is known (RFC 0026).
                        slices.insert(name, (d.bytes.len() / size) as i128);
                    }
                    continue;
                }
                // A float constant whose initializer is a literal (RFC
                // 0020): the C converts the `double` literal to the type,
                // rounding to nearest, as Rust's `as f32` does.
                if let Some(Ty::Float(t)) = Ty::of(&c.ty) {
                    if let Some(v) = float_const(&c.value) {
                        out.insert(name, float_value(v, t));
                    }
                    continue;
                }
                let e = match (table.eval(&c.value, &c.ty, path), Ty::of(&c.ty)) {
                    // A `usize` constant must have the same value on every
                    // target.
                    (Ok(Some(Value::Int(v))), Some(Ty::Int(t)))
                        if v >= t.min() && v <= t.max() && !(t.size && v > IntTy::SIZE_MAX_ALL) =>
                    {
                        Expr::Int(v, t)
                    }
                    (Ok(Some(Value::Bool(b))), Some(Ty::Bool)) => Expr::Bool(b),
                    _ => continue,
                };
                out.insert(name, e);
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_consts_in(root, body, path, table, out, slices);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// The value of a float constant's initializer when it is a literal,
/// possibly negated or parenthesized (RFC 0020).
fn float_const(e: &crate::ast::ConstExpr) -> Option<f64> {
    use crate::ast::{ConstExpr, UnaryOp};
    match e {
        ConstExpr::FloatLit(v) if v.is_finite() => Some(*v),
        ConstExpr::Paren(inner) => float_const(inner),
        ConstExpr::Unary {
            op: UnaryOp::Neg,
            operand,
        } => float_const(operand).map(|v| -v),
        _ => None,
    }
}

/// The constant `v` (a `double`) converted to the float type `t`, as the C
/// converts it (to nearest, ties to even).
pub fn float_value(v: f64, t: FloatTy) -> Expr {
    if t.bits == 32 {
        Expr::Float(u64::from((v as f32).to_bits()), t)
    } else {
        Expr::Float(v.to_bits(), t)
    }
}

/// SMT symbol for a parameter.
pub fn param_symbol(name: &str) -> String {
    format!("p.{}", sanitize(name))
}

/// SMT symbol for `result`.
pub const RESULT_SYMBOL: &str = "ret.result";

/// Suffix of the SMT symbol holding the variant of an `opt` / `res`
/// parameter or `result` (#137): true for `some` / `ok`. Sanitized source
/// names have no `.`, so it can't collide with another symbol.
pub const VARIANT_SUFFIX: &str = ".variant";

/// Suffix of the SMT symbol holding the payload of an `opt` / `res`
/// parameter or `result` (#285): the value inside `some(v)` / `ok(v)`,
/// when its type is an integer, a `bool` or an enum tag. Whatever it holds
/// for `none` / `err` is never read: `unwrap_or` and `if let` read it only
/// under the variant that has it.
pub const PAYLOAD_SUFFIX: &str = ".payload";

/// The VIR type of the payload of `some(v)` / `ok(v)` in a value of type
/// `ty` (#285), when `ty` is an `opt` / `res` whose payload VIR models (an
/// integer, a `bool`, an enum with payloads by its tag; not a float).
pub fn payload_ty(
    ty: &crate::ast::TypeExpr,
    enums: Option<&std::collections::HashMap<String, crate::ast::EnumDecl>>,
) -> Option<Ty> {
    use crate::ast::TypeExpr;
    let inner = match ty {
        TypeExpr::Opt(t) | TypeExpr::Res(t, _) => t,
        _ => return None,
    };
    Ty::of_in(inner, enums).filter(|t| matches!(t, Ty::Int(_) | Ty::Bool))
}

/// The parameters (by position) of a function with parameter types
/// `params` whose payload VIR models ([`payload_ty`], #285), in order:
/// each is a VIR parameter after the declared ones and their places
/// (`lower::places_of`), which calls bind.
pub fn payloads_of(
    params: &[crate::ast::TypeExpr],
    enums: Option<&std::collections::HashMap<String, crate::ast::EnumDecl>>,
) -> Vec<(usize, Ty)> {
    params
        .iter()
        .enumerate()
        .filter_map(|(i, t)| payload_ty(t, enums).map(|p| (i, p)))
        .collect()
}

/// Suffix of the SMT symbol holding the length of a slice parameter or
/// `result` (#155), a `usize`. Sanitized source names have no `/`, so it
/// can't collide with another symbol (a parameter named `len` is `p.len`).
pub const LEN_SUFFIX: &str = "/len";

/// Suffix of the SMT symbol holding the elements of a slice parameter,
/// local or `result` (since 1.6, RFC 0012), a [`Ty::Elems`]. Like
/// [`LEN_SUFFIX`], it can't collide with a sanitized source name.
pub const ELEMS_SUFFIX: &str = "/elems";

/// Marks the SMT symbol of a place behind a reference parameter (#271):
/// `p.g/@tokens` for `deref(g).tokens`, `p.n/@` for `deref(n)`. A
/// counterexample names it as the source does.
pub const PLACE_MARK: &str = "/@";

/// The SMT symbol of the place `field` (or the pointee, `None`) behind the
/// reference parameter `param` (#271).
pub fn place_symbol(param: &str, field: Option<&str>) -> String {
    format!(
        "{}{}{}",
        param_symbol(param),
        PLACE_MARK,
        field.map(sanitize).unwrap_or_default()
    )
}

/// How the source writes that place: `deref(g).tokens`, `deref(n)`.
pub fn place_source(param: &str, field: Option<&str>) -> String {
    match field {
        Some(f) => format!("deref({}).{}", param, f),
        None => format!("deref({})", param),
    }
}

/// How a counterexample names the variable `symbol`, written `source` in
/// the program: `o is some/ok` for the variant of an `opt` / `res`, and
/// `s.len` for the length of a slice.
pub fn source_label(symbol: &str, source: &str) -> String {
    // `p.variant` is a parameter named `variant`; `p.o.variant` is the
    // variant of `o`.
    if symbol.ends_with(VARIANT_SUFFIX) && symbol.matches('.').count() >= 2 {
        format!("{} is some/ok", source)
    } else if symbol.ends_with(PAYLOAD_SUFFIX) && symbol.matches('.').count() >= 2 {
        format!("payload of {}", source)
    } else if symbol.ends_with(LEN_SUFFIX) {
        format!("{}.len", source)
    } else if symbol.ends_with(ELEMS_SUFFIX) {
        format!("{}[]", source)
    } else {
        source.to_string()
    }
}

/// Keep `[A-Za-z0-9_]`, replace the rest: VIR symbols add `.`-separated
/// prefixes, so a sanitized source name can never collide with them.
pub fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}
