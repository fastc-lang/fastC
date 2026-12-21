//! A reference evaluator for VIR (#187): runs a [`Function`] on concrete
//! inputs with the semantics of `docs/vir.md`, as the C fastC emits at V1
//! (every check kept) must behave.
//!
//! It is an oracle for the differential harness
//! (`tests/soundness_differential.rs`): the harness runs each generated
//! function compiled to C and through this evaluator on the same inputs,
//! and any difference (a value, a trap, a contract failure) is a bug in
//! lowering to C or to VIR. The evaluator shares nothing with the C
//! backend but the AST, and nothing with the SMT encoding at all.
//!
//! The semantics, per operation:
//!
//! - integers are exact values of their type; signed `+ - *` and
//!   negation of the minimum trap on overflow, unsigned ones wrap at
//!   their width (`usize` at 64 bits, the host's); `/` and `%` trap on a
//!   zero divisor and, signed, on `MIN / -1`; division truncates;
//! - a shift traps on a count outside `[0, width)` and, signed `<<`, on a
//!   result that doesn't fit; `>>` is arithmetic for signed values;
//! - a conversion to an unsigned type is modulo 2^n; to a signed type it
//!   is the value (VIR only allows those that fit) or else wraps;
//! - `@requires` are checked on entry, `@ensures` at every `return`,
//!   `@assert`s, refinement flows and `@invariant`s (at each loop head)
//!   where they stand: a false one is a [`Outcome::Contract`] failure, as
//!   at V1;
//! - an `Assume` that is not a `@requires` (a refined parameter's
//!   predicate, a callee's `@ensures` after the call, a refined return
//!   value) must hold whenever it is reached: the C checked it, at the
//!   call or in the callee. A false one is [`Outcome::AssumeFailed`], an
//!   inconsistency in VIR itself;
//! - a value VIR leaves unconstrained (an element read, an `opt` payload,
//!   a call to a function without a modelled body) is unknown, and the
//!   run is [`Outcome::Unknown`] as soon as anything reads it.

use std::collections::HashMap;

use super::{ArithOp, BitOp, CheckGoal, CmpOp, Expr, Function, IntTy, Loop, Stmt, Ty};

/// A concrete value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    Int(i128),
    Bool(bool),
}

/// What running a function did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It returned (a value, for a function that returns a modelled one).
    Returned(Option<Value>),
    /// A runtime safety check fired (overflow, division, shift, bounds).
    Trap,
    /// A contract check failed: what failed.
    Contract(String),
    /// An assumption VIR makes was false: VIR disagrees with itself.
    AssumeFailed(String),
    /// The evaluator can't tell: why.
    Unknown(String),
}

/// Why a statement or expression stopped the run.
enum Stop {
    Trap,
    Contract(String),
    AssumeFailed(String),
    Unknown(String),
    Return(Option<Value>),
    Break,
    Continue,
}

impl From<Stop> for Outcome {
    fn from(s: Stop) -> Outcome {
        match s {
            Stop::Trap => Outcome::Trap,
            Stop::Contract(w) => Outcome::Contract(w),
            Stop::AssumeFailed(w) => Outcome::AssumeFailed(w),
            Stop::Unknown(w) => Outcome::Unknown(w),
            Stop::Return(v) => Outcome::Returned(v),
            Stop::Break | Stop::Continue => Outcome::Unknown("`break` outside a loop".into()),
        }
    }
}

/// A variable's value, or unknown (VIR leaves it unconstrained).
type Env = HashMap<String, Option<Value>>;

/// The functions of a program, by mangled name, and a step budget.
pub struct Evaluator<'a> {
    fns: HashMap<&'a str, &'a Function>,
    fuel: u64,
    depth: usize,
    unsure: bool,
}

/// Steps before a run is given up as unknown (a loop that doesn't end).
const FUEL: u64 = 2_000_000;
/// Nested calls before a run is given up as unknown.
const MAX_DEPTH: usize = 64;

impl<'a> Evaluator<'a> {
    pub fn new(fns: &'a [Function]) -> Self {
        Evaluator {
            fns: fns.iter().map(|f| (f.name.as_str(), f)).collect(),
            fuel: FUEL,
            depth: 0,
            unsure: false,
        }
    }

    /// Run `name` on `args`, one per source parameter (unmodelled ones
    /// are ignored; a slice is its length, an `opt` / `res` its variant).
    pub fn run(&mut self, name: &str, args: &[Value]) -> Outcome {
        self.fuel = FUEL;
        self.depth = 0;
        self.unsure = false;
        let Some(f) = self.fns.get(name).copied() else {
            return Outcome::Unknown(format!("no function `{}`", name));
        };
        let args: Vec<Option<Value>> = args.iter().copied().map(Some).collect();
        match self.call(f, &args, true) {
            Ok(v) => Outcome::Returned(v),
            Err(s) => s.into(),
        }
    }

    /// Did the last [`run`](Self::run) pass a check the C performs that
    /// VIR can't state (an `@assert` or refinement outside VIR, an index
    /// that may be out of range)? Then a run that returned may have
    /// stopped there in the C.
    pub fn unsure(&self) -> bool {
        self.unsure
    }

    /// Call `f` with arguments by source position; `top` for the function
    /// the run starts in.
    fn call(
        &mut self,
        f: &Function,
        args: &[Option<Value>],
        top: bool,
    ) -> Result<Option<Value>, Stop> {
        if self.depth >= MAX_DEPTH {
            return Err(Stop::Unknown("calls nest too deep".into()));
        }
        let body = f
            .body
            .as_ref()
            .map_err(|why| Stop::Unknown(format!("`{}` is not modelled: {}", f.name, why)))?;
        let mut env = Env::new();
        for p in &f.params {
            let v = args.get(p.index).copied().flatten();
            env.insert(p.var.name.clone(), v);
        }
        // Refined parameters' predicates hold on entry: the caller checked
        // them at the call. From outside (the run's own function), an input
        // that breaks one is simply not a valid input.
        for fact in &f.param_facts {
            match self.truth(fact, &env) {
                Ok(true) => {}
                Ok(false) | Err(Stop::Trap) if top => {
                    return Err(Stop::Unknown("the input breaks a refinement".into()));
                }
                Ok(false) | Err(Stop::Trap) => {
                    return Err(Stop::AssumeFailed(format!(
                        "a refined parameter of `{}` breaks its predicate",
                        f.name
                    )));
                }
                Err(s) => return Err(s),
            }
        }
        // `@requires`, checked on entry in order.
        for (i, r) in f.requires.iter().enumerate() {
            let r = r.as_ref().map_err(|why| {
                Stop::Unknown(format!("@requires[{}] is not modelled: {}", i, why))
            })?;
            if !self.truth(r, &env)? {
                return Err(Stop::Contract(format!("{} @requires[{}]", f.name, i)));
            }
        }
        // The body starts with the same facts and clauses as `Assume`s;
        // they hold now.
        self.depth += 1;
        let r = self.block(f, body, &mut env);
        self.depth -= 1;
        match r {
            Ok(()) if f.returns_value => Err(Stop::Unknown(
                "fell off the end of a function that returns a value".into(),
            )),
            // A void function falling off the end checks no `@ensures`.
            Ok(()) => Ok(None),
            Err(Stop::Return(v)) => Ok(v),
            Err(Stop::Break | Stop::Continue) => {
                Err(Stop::Unknown("`break` outside a loop".into()))
            }
            Err(s) => Err(s),
        }
    }

    fn tick(&mut self) -> Result<(), Stop> {
        if self.fuel == 0 {
            return Err(Stop::Unknown(
                "out of fuel (a loop that may not end)".into(),
            ));
        }
        self.fuel -= 1;
        Ok(())
    }

    fn block(&mut self, f: &Function, stmts: &[Stmt], env: &mut Env) -> Result<(), Stop> {
        for s in stmts {
            self.stmt(f, s, env)?;
        }
        Ok(())
    }

    fn stmt(&mut self, f: &Function, s: &Stmt, env: &mut Env) -> Result<(), Stop> {
        self.tick()?;
        match s {
            Stmt::Assign { var, value } => {
                let v = self.eval(value, env)?;
                env.insert(var.name.clone(), v);
            }
            Stmt::Eval(e) => {
                self.eval(e, env)?;
            }
            Stmt::Assume(e) => match self.eval(e, env) {
                Ok(Some(Value::Bool(true))) => {}
                Ok(Some(_)) => {
                    return Err(Stop::AssumeFailed(format!(
                        "an assumption in `{}` is false",
                        f.name
                    )));
                }
                Ok(None) => {
                    return Err(Stop::Unknown("an assumption reads an unknown value".into()));
                }
                Err(Stop::Trap) => {
                    return Err(Stop::AssumeFailed(format!(
                        "an assumption in `{}` traps",
                        f.name
                    )));
                }
                Err(s) => return Err(s),
            },
            Stmt::Assert { site, cond } => {
                if !self.truth(cond, env)? {
                    return Err(Stop::Contract(format!(
                        "{} {:?} at {:?}",
                        f.name, site.kind, site.span
                    )));
                }
            }
            Stmt::Ghost { var, value } => {
                // Ghost code may be erased from the C: one that traps
                // decides nothing.
                let v = match self.eval(value, env) {
                    Ok(v) => v,
                    Err(Stop::Trap) => return Err(Stop::Unknown("ghost code traps".into())),
                    Err(s) => return Err(s),
                };
                env.insert(var.name.clone(), v);
            }
            Stmt::Check { goal, .. } => match goal {
                // The operation that follows traps by itself.
                CheckGoal::Op(_) => {}
                // A goal, not an execution: VIR places it before the
                // statement, even when the index is on the right of `&&` /
                // `||`, and leaves the element read unconstrained. An
                // index out of range may or may not trap in the C.
                CheckGoal::InRange { index, len, .. } => {
                    let i = self.int(index, env)?;
                    let n = self.int(len, env)?;
                    if i < 0 || i >= n {
                        self.unsure = true;
                    }
                }
                // A check the C performs that VIR can't state.
                CheckGoal::Unproven(_) => self.unsure = true,
            },
            Stmt::If { cond, then_, else_ } => {
                if self.truth(cond, env)? {
                    self.block(f, then_, env)?;
                } else {
                    self.block(f, else_, env)?;
                }
            }
            Stmt::Call {
                callee, args, dest, ..
            } => {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(match a {
                        Some(a) => self.eval(a, env)?,
                        // An argument VIR doesn't model changes nothing it
                        // tracks, but may trap in the C.
                        None => {
                            self.unsure = true;
                            None
                        }
                    });
                }
                let result = match self.fns.get(callee.replace("::", "__").as_str()).copied() {
                    Some(g) => self.call(g, &vals, false)?,
                    // A prelude function, or a value VIR leaves free.
                    None => None,
                };
                if let Some(d) = dest {
                    env.insert(d.name.clone(), result);
                }
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e, env)?,
                    None => None,
                };
                // `result` is the returned value, known or not (a clause
                // that reads an unknown one is unknown), as in the formal
                // semantics (`formal/theories/Exec.v`).
                let mut at = env.clone();
                if let (Some(r), Some(_)) = (&f.result, e) {
                    at.insert(r.name.clone(), v);
                }
                for (i, ens) in f.ensures.iter().enumerate() {
                    let ens = ens.as_ref().map_err(|why| {
                        Stop::Unknown(format!("@ensures[{}] is not modelled: {}", i, why))
                    })?;
                    if !self.truth(ens, &at)? {
                        return Err(Stop::Contract(format!("{} @ensures[{}]", f.name, i)));
                    }
                }
                return Err(Stop::Return(v));
            }
            Stmt::Loop(l) => self.run_loop(f, l, env)?,
            Stmt::Break => return Err(Stop::Break),
            Stmt::Continue => return Err(Stop::Continue),
        }
        Ok(())
    }

    fn run_loop(&mut self, f: &Function, l: &Loop, env: &mut Env) -> Result<(), Stop> {
        loop {
            self.tick()?;
            for (span, inv) in &l.invariants {
                let inv = inv.as_ref().map_err(|why| {
                    Stop::Unknown(format!("an invariant is not modelled: {}", why))
                })?;
                if !self.truth(inv, env)? {
                    return Err(Stop::Contract(format!(
                        "{} @invariant at {:?}",
                        f.name, span
                    )));
                }
            }
            if !self.truth(&l.cond, env)? {
                return Ok(());
            }
            match self.block(f, &l.body, env) {
                Ok(()) | Err(Stop::Continue) => {}
                Err(Stop::Break) => return Ok(()),
                Err(s) => return Err(s),
            }
            self.block(f, &l.step, env)?;
        }
    }

    /// A bool that must be known.
    fn truth(&mut self, e: &Expr, env: &Env) -> Result<bool, Stop> {
        match self.eval(e, env)? {
            Some(Value::Bool(b)) => Ok(b),
            Some(Value::Int(_)) => Err(Stop::Unknown("an integer used as a condition".into())),
            None => Err(Stop::Unknown("a condition reads an unknown value".into())),
        }
    }

    /// An integer that must be known.
    fn int(&mut self, e: &Expr, env: &Env) -> Result<i128, Stop> {
        match self.eval(e, env)? {
            Some(Value::Int(v)) => Ok(v),
            Some(Value::Bool(_)) => Err(Stop::Unknown("a bool used as an integer".into())),
            None => Err(Stop::Unknown("an operation reads an unknown value".into())),
        }
    }

    /// Evaluate `e`: `None` for an unknown value, which only a variable
    /// can be (an operation on one is [`Stop::Unknown`]).
    fn eval(&mut self, e: &Expr, env: &Env) -> Result<Option<Value>, Stop> {
        Ok(Some(match e {
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Int(v, _) => Value::Int(*v),
            Expr::Var(v) => {
                return match env.get(&v.name) {
                    Some(val) => Ok(*val),
                    None => Err(Stop::Unknown(format!("`{}` is unbound", v.name))),
                };
            }
            Expr::Not(a) => Value::Bool(!self.truth(a, env)?),
            Expr::Neg(a, t) => {
                let x = self.int(a, env)?;
                if t.signed {
                    if x == t.min() {
                        return Err(Stop::Trap);
                    }
                    Value::Int(-x)
                } else {
                    Value::Int(wrap(-x, *t))
                }
            }
            Expr::Arith(op, a, b, t) => {
                let (x, y) = (self.int(a, env)?, self.int(b, env)?);
                Value::Int(arith(*op, x, y, *t)?)
            }
            Expr::Cmp(op, a, b) => {
                let (x, y) = (self.eval(a, env)?, self.eval(b, env)?);
                let (Some(x), Some(y)) = (x, y) else {
                    return Err(Stop::Unknown("a comparison reads an unknown value".into()));
                };
                let ord = match (x, y) {
                    (Value::Int(x), Value::Int(y)) => x.cmp(&y),
                    (Value::Bool(x), Value::Bool(y)) => x.cmp(&y),
                    _ => return Err(Stop::Unknown("a comparison of mixed types".into())),
                };
                use std::cmp::Ordering::*;
                Value::Bool(match op {
                    CmpOp::Eq => ord == Equal,
                    CmpOp::Ne => ord != Equal,
                    CmpOp::Lt => ord == Less,
                    CmpOp::Le => ord != Greater,
                    CmpOp::Gt => ord == Greater,
                    CmpOp::Ge => ord != Less,
                })
            }
            Expr::And(a, b) => Value::Bool(self.truth(a, env)? && self.truth(b, env)?),
            Expr::Or(a, b) => Value::Bool(self.truth(a, env)? || self.truth(b, env)?),
            Expr::Cast(a, _, to) => Value::Int(wrap(self.int(a, env)?, *to)),
            Expr::Bit(op, a, b, t) => {
                let (x, y) = (self.int(a, env)?, self.int(b, env)?);
                Value::Int(bit(*op, x, y, *t)?)
            }
            Expr::BitNot(a, t) => {
                let x = self.int(a, env)?;
                Value::Int(if t.signed { -x - 1 } else { t.max() - x })
            }
        }))
    }
}

/// `v` reduced to `t`'s range, as a two's-complement conversion does.
fn wrap(v: i128, t: IntTy) -> i128 {
    let m = 1i128 << t.bits;
    let r = v.rem_euclid(m);
    if t.signed && r > t.max() { r - m } else { r }
}

fn arith(op: ArithOp, x: i128, y: i128, t: IntTy) -> Result<i128, Stop> {
    let exact = match op {
        ArithOp::Add => x + y,
        ArithOp::Sub => x - y,
        // Operands fit 64 bits, so an unsigned product fits a `u128`.
        ArithOp::Mul if !t.signed => {
            return Ok(wrap((x as u128).wrapping_mul(y as u128) as i128, t));
        }
        ArithOp::Mul => x.checked_mul(y).ok_or(Stop::Trap)?,
        ArithOp::Div | ArithOp::Rem => {
            if y == 0 || (t.signed && x == t.min() && y == -1) {
                return Err(Stop::Trap);
            }
            // Truncating, as in C.
            if op == ArithOp::Div { x / y } else { x % y }
        }
    };
    if t.signed {
        if exact < t.min() || exact > t.max() {
            return Err(Stop::Trap);
        }
        Ok(exact)
    } else {
        Ok(wrap(exact, t))
    }
}

fn bit(op: BitOp, x: i128, y: i128, t: IntTy) -> Result<i128, Stop> {
    let mask = (1u128 << t.bits) - 1;
    let bits = |v: i128| (v as u128) & mask;
    let back = |u: u128| wrap(u as i128, t);
    Ok(match op {
        BitOp::And => back(bits(x) & bits(y)),
        BitOp::Or => back(bits(x) | bits(y)),
        BitOp::Xor => back(bits(x) ^ bits(y)),
        BitOp::Shl | BitOp::Shr => {
            if y < 0 || y >= t.bits as i128 {
                return Err(Stop::Trap);
            }
            if op == BitOp::Shr {
                // `>>` on the value: arithmetic for a negative signed one.
                x >> y
            } else if t.signed {
                let v = x.checked_mul(1i128 << y).ok_or(Stop::Trap)?;
                if v < t.min() || v > t.max() {
                    return Err(Stop::Trap);
                }
                v
            } else {
                back(bits(x) << y)
            }
        }
    })
}

/// The value of an integer input of type `ty`, or a bool, for [`Evaluator::run`].
pub fn input(v: i128, ty: Ty) -> Value {
    match ty {
        Ty::Bool => Value::Bool(v != 0),
        Ty::Int(_) => Value::Int(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verify::VerifyLevel;

    fn run(src: &str, f: &str, args: &[i128]) -> Outcome {
        let fns = crate::vir_program(src, "eval.fc", VerifyLevel::V1).expect("compiles");
        let args: Vec<Value> = args.iter().map(|&v| Value::Int(v)).collect();
        Evaluator::new(&fns).run(f, &args)
    }

    #[test]
    fn arithmetic_traps_and_wraps_like_the_c() {
        let src = "fn f(x: i32) -> i32 { return x + 1; }\n\
                   fn g(x: u8) -> u8 { return x * cast(u8, 3); }\n\
                   fn h(x: i8, y: i8) -> i8 { return x / y; }\n\
                   fn main() -> i32 { return 0; }\n";
        assert_eq!(
            run(src, "f", &[41]),
            Outcome::Returned(Some(Value::Int(42)))
        );
        assert_eq!(run(src, "f", &[i32::MAX as i128]), Outcome::Trap);
        assert_eq!(
            run(src, "g", &[100]),
            Outcome::Returned(Some(Value::Int(44)))
        );
        assert_eq!(
            arith(ArithOp::Mul, 1 << 63, 6, IntTy::new(64, false)).ok(),
            Some(0)
        );
        assert_eq!(run(src, "h", &[-128, -1]), Outcome::Trap);
        assert_eq!(
            run(src, "h", &[-7, 2]),
            Outcome::Returned(Some(Value::Int(-3)))
        );
        assert_eq!(run(src, "h", &[1, 0]), Outcome::Trap);
    }

    #[test]
    fn contracts_are_checked_where_the_c_checks_them() {
        let src = "@requires(x > 0)\n@ensures(result > x)\n\
                   fn f(x: i32) -> i32 { if (x > 10) { return x; } return x + 1; }\n\
                   fn main() -> i32 { return 0; }\n";
        assert_eq!(run(src, "f", &[5]), Outcome::Returned(Some(Value::Int(6))));
        assert!(matches!(run(src, "f", &[0]), Outcome::Contract(w) if w.contains("@requires[0]")));
        assert!(matches!(run(src, "f", &[11]), Outcome::Contract(w) if w.contains("@ensures[0]")));
    }

    #[test]
    fn loops_shifts_and_calls() {
        let src = "@requires((n >= 0) && (n <= 10))\n\
                   fn sum(n: i32) -> i32 {\n\
                     let s: i32 = 0;\n\
                     for (let i: i32 = 0; i < n; i = i + 1) { s = s + i; }\n\
                     return s;\n\
                   }\n\
                   fn sh(x: i32, n: i32) -> i32 { return x << n; }\n\
                   fn twice(n: i32) -> i32 { return sum(n) + sum(n); }\n\
                   fn main() -> i32 { return 0; }\n";
        assert_eq!(
            run(src, "sum", &[4]),
            Outcome::Returned(Some(Value::Int(6)))
        );
        assert_eq!(
            run(src, "twice", &[4]),
            Outcome::Returned(Some(Value::Int(12)))
        );
        assert!(matches!(run(src, "twice", &[11]), Outcome::Contract(_)));
        assert_eq!(
            run(src, "sh", &[1, 30]),
            Outcome::Returned(Some(Value::Int(1 << 30)))
        );
        assert_eq!(run(src, "sh", &[1, 31]), Outcome::Trap);
        assert_eq!(run(src, "sh", &[1, 32]), Outcome::Trap);
        assert_eq!(
            run(src, "sh", &[-1, 3]),
            Outcome::Returned(Some(Value::Int(-8)))
        );
    }

    #[test]
    fn refined_parameters_are_the_callers_to_check() {
        let src = "type Pos = i32 where self > 0;\n\
                   fn g(p: Pos) -> i32 { return p; }\n\
                   fn h(x: i32) -> i32 { if (x > 0) { return g(x); } return 0; }\n\
                   fn main() -> i32 { return 0; }\n";
        assert!(matches!(run(src, "g", &[0]), Outcome::Unknown(_)));
        assert_eq!(run(src, "g", &[3]), Outcome::Returned(Some(Value::Int(3))));
        assert_eq!(run(src, "h", &[5]), Outcome::Returned(Some(Value::Int(5))));
        assert_eq!(run(src, "h", &[-1]), Outcome::Returned(Some(Value::Int(0))));
    }

    #[test]
    fn conversions_and_bit_operators() {
        assert_eq!(wrap(300, IntTy::new(8, false)), 44);
        assert_eq!(wrap(200, IntTy::new(8, true)), -56);
        assert_eq!(wrap(-1, IntTy::USIZE), u64::MAX as i128);
        let i8_ = IntTy::new(8, true);
        assert!(matches!(bit(BitOp::And, -1, 5, i8_), Ok(5)));
        assert!(matches!(bit(BitOp::Xor, -1, 0, i8_), Ok(-1)));
        assert!(matches!(bit(BitOp::Shr, -8, 1, i8_), Ok(-4)));
        assert!(matches!(bit(BitOp::Shl, 64, 1, i8_), Err(Stop::Trap)));
        assert!(matches!(
            bit(BitOp::Shl, 200, 1, IntTy::new(8, false)),
            Ok(144)
        ));
    }
}
