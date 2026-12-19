//! Verification IR (VIR): a small, typed, loop-free IR used only to
//! generate verification conditions. The C backend never sees it; it keeps
//! lowering from the AST.
//!
//! VIR makes explicit what the AST leaves to context:
//!
//! - every integer has a width and signedness, and every arithmetic
//!   operation says whether it traps (signed `+ - *`, division by zero),
//!   wraps (unsigned 32/64-bit `+ - *`) or is undefined (`MIN / -1`, and,
//!   conservatively, signed negation of the minimum, which v1.0 traps
//!   outside `unsafe`);
//! - calls are statements, with their arguments and call site, so the
//!   callee's `@requires` can be checked where the call happens;
//! - `@requires` clauses are `Assume`s at entry.
//!
//! [`lower`] builds VIR from the typed AST, refusing anything whose C
//! semantics it can't state exactly; [`vc`] turns it into weakest
//! preconditions. The semantics are specified in `docs/vir.md`.

pub mod interval;
pub mod lower;
pub mod vc;

use crate::ast::Span;

/// A fixed-width integer type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IntTy {
    pub bits: u32,
    pub signed: bool,
}

impl IntTy {
    pub const I32: IntTy = IntTy {
        bits: 32,
        signed: true,
    };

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

    /// `i32`, `u8`, ...
    pub fn name(self) -> String {
        format!("{}{}", if self.signed { "i" } else { "u" }, self.bits)
    }
}

/// The type of a VIR value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ty {
    Bool,
    Int(IntTy),
}

impl Ty {
    /// Map a fastC type to a VIR type. `None` for everything VIR does not
    /// model: pointers, floats, aggregates, and `usize` / `isize`, whose
    /// width differs between targets (32-bit on wasm32).
    pub fn of(ty: &crate::ast::TypeExpr) -> Option<Ty> {
        use crate::ast::{PrimitiveType as P, TypeExpr};
        let int = |bits, signed| Some(Ty::Int(IntTy { bits, signed }));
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
                P::Bool => Some(Ty::Bool),
                _ => None,
            },
            _ => None,
        }
    }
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
    /// Integer negation at a 32- or 64-bit type.
    Neg(Box<Expr>, IntTy),
    Arith(ArithOp, Box<Expr>, Box<Expr>, IntTy),
    /// Both operands have the same type.
    Cmp(CmpOp, Box<Expr>, Box<Expr>),
    /// Short-circuit: the right side is evaluated only if the left is true.
    And(Box<Expr>, Box<Expr>),
    /// Short-circuit: the right side is evaluated only if the left is false.
    Or(Box<Expr>, Box<Expr>),
    /// Integer conversion `from -> to`.
    Cast(Box<Expr>, IntTy, IntTy),
}

impl Expr {
    /// The expression's type.
    pub fn ty(&self) -> Ty {
        match self {
            Expr::Bool(_) | Expr::Not(_) | Expr::Cmp(..) | Expr::And(..) | Expr::Or(..) => Ty::Bool,
            Expr::Int(_, t) | Expr::Neg(_, t) | Expr::Arith(_, _, _, t) | Expr::Cast(_, _, t) => {
                Ty::Int(*t)
            }
            Expr::Var(v) => v.ty,
        }
    }
}

/// A statement of a loop-free function body.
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
}

/// SMT symbol for a parameter.
pub fn param_symbol(name: &str) -> String {
    format!("p.{}", sanitize(name))
}

/// SMT symbol for `result`.
pub const RESULT_SYMBOL: &str = "ret.result";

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
