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
//! - integers are exact values of their type; `+ - *` trap when the
//!   exact result doesn't fit, signed or unsigned (since 1.6, RFC 0033;
//!   `usize` at 64 bits, the host's), as do signed negation of the
//!   minimum and unsigned negation of anything but 0; a wrapping
//!   operation ([`Expr::Wrap`]) is modulo 2^N; `/` and `%` trap on a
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
//!   run is [`Outcome::Unknown`] as soon as anything reads it;
//! - a prelude function with a `@requires` (`vec::get`: `i <
//!   (deref(v)).len`) is in [`crate::vir_program`] as a
//!   [`contract_stub`]: the call fails its precondition as the C does,
//!   and otherwise returns an unknown value;
//! - a slice's elements (RFC 0012) are known when the run is given them
//!   ([`Evaluator::run_with_elems`]); an element read or write traps
//!   outside `[0, len)`, and elements VIR forgets (after a call, or a
//!   write through another slice) are unknown;
//! - `forall` / `exists` run their body for `lo, lo + 1, ...` until the
//!   answer is known, as the C's loop does;
//! - floats (RFC 0020) are Rust's `f32` / `f64`, which are IEEE 754 with
//!   rounding to nearest: `/` traps on a zero divisor outside the IEEE
//!   types, a conversion to an integer traps unless the truncated value
//!   fits, and a NaN's bits are whatever this machine makes (the SMT model
//!   allows any).

use std::collections::HashMap;

use super::{ArithOp, BitOp, CheckGoal, CmpOp, Expr, Function, IntTy, Loop, Stmt, Ty};

/// A concrete value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    Int(i128),
    Bool(bool),
    /// A slice's elements (RFC 0012): an index into the evaluator's
    /// arrays.
    Arr(usize),
    /// A float (RFC 0020): its bits, and its width (32 or 64).
    Float(u64, u32),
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
    /// The element arrays [`Value::Arr`] points into; a write makes a new
    /// one.
    arrays: Vec<Vec<i128>>,
    /// The loop whose termination measure the run checks (#294), if any.
    watch: Option<Watch>,
    /// Steps each run may take.
    budget: u64,
}

/// A loop measure to check as a run goes (#294): at the loop with this
/// span, the measure where an iteration's body starts must be defined,
/// and at the next back edge non-negative (`bound`), or the measure must
/// be smaller there (`!bound`). A failure is a [`Outcome::Contract`]
/// whose text starts with [`MEASURE_FAILED`].
#[derive(Debug, Clone)]
pub struct Watch {
    pub span: crate::ast::Span,
    pub bound: bool,
}

/// The start of the [`Outcome::Contract`] text of a measure failure.
pub const MEASURE_FAILED: &str = "@decreases";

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
            arrays: Vec::new(),
            watch: None,
            budget: FUEL,
        }
    }

    /// Check the measure of the loop `watch` names in every later run
    /// (#294).
    pub fn watch(&mut self, watch: Watch) {
        self.watch = Some(watch);
    }

    /// Give every later run `fuel` steps instead of the default.
    pub fn with_fuel(mut self, fuel: u64) -> Self {
        self.budget = fuel;
        self
    }

    /// Run `name` on `args`, one per source parameter (unmodelled ones
    /// are ignored; a slice is its length, an `opt` / `res` its variant).
    pub fn run(&mut self, name: &str, args: &[Value]) -> Outcome {
        self.run_with_elems(name, args, &[])
    }

    /// [`run`](Self::run), with the elements of the slice arguments (RFC
    /// 0012), by position: `None` (or a missing entry) leaves them
    /// unknown.
    pub fn run_with_elems(
        &mut self,
        name: &str,
        args: &[Value],
        elems: &[Option<Vec<i128>>],
    ) -> Outcome {
        self.fuel = self.budget;
        self.depth = 0;
        self.unsure = false;
        self.arrays.clear();
        let Some(f) = self.fns.get(name).copied() else {
            return Outcome::Unknown(format!("no function `{}`", name));
        };
        let args: Vec<Option<Value>> = args.iter().copied().map(Some).collect();
        let elems: Vec<Option<Value>> = elems
            .iter()
            .map(|e| {
                e.as_ref().map(|v| {
                    self.arrays.push(v.clone());
                    Value::Arr(self.arrays.len() - 1)
                })
            })
            .collect();
        match self.call(f, &args, &elems, true) {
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

    /// Call `f` with arguments, and the elements of slice arguments, by
    /// source position; `top` for the function the run starts in.
    fn call(
        &mut self,
        f: &Function,
        args: &[Option<Value>],
        elems: &[Option<Value>],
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
            let from = if matches!(p.var.ty, Ty::Elems(_)) {
                elems
            } else {
                args
            };
            let v = from.get(p.index).copied().flatten();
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
                // The check of a sub-slice (RFC 0022): a goal placed before
                // the statement, as for an index.
                CheckGoal::SubRange { lo, hi, len, .. } => {
                    let l = self.int(lo, env)?;
                    let h = self.int(hi, env)?;
                    let n = self.int(len, env)?;
                    if l > h || h > n {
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
                callee,
                args,
                elems,
                dest,
                ..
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
                let mut evals = Vec::with_capacity(elems.len());
                for e in elems {
                    evals.push(match e {
                        Some(e) => self.eval(e, env)?,
                        None => None,
                    });
                }
                let result = match self.fns.get(callee.replace("::", "__").as_str()).copied() {
                    Some(g) => self.call(g, &vals, &evals, false)?,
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

    /// The measure of `l` now, as integers: its components, or the gap's
    /// `(lo, hi)`. A trap is a measure failure.
    fn measure_now(&mut self, l: &Loop, env: &Env) -> Result<Vec<i128>, Stop> {
        let failed = |what: &str| Stop::Contract(format!("{} {}", MEASURE_FAILED, what));
        let m = l
            .decreases
            .as_ref()
            .ok_or_else(|| Stop::Unknown("the loop has no measure".into()))?;
        let exprs: Vec<&Expr> = match &m.kind {
            super::MeasureKind::Explicit(cs) => cs
                .iter()
                .map(|c| {
                    c.as_ref()
                        .map_err(|why| Stop::Unknown(format!("the measure: {}", why)))
                })
                .collect::<Result<_, _>>()?,
            super::MeasureKind::Gap { lo, hi } => vec![lo, hi],
        };
        let mut out = Vec::with_capacity(exprs.len());
        for e in exprs {
            match self.int(e, env) {
                Ok(v) => out.push(v),
                Err(Stop::Trap) => return Err(failed("traps")),
                Err(s) => return Err(s),
            }
        }
        Ok(out)
    }

    /// Does the measure go from `old` to `new` the way it must (#294)?
    fn measure_decreased(l: &Loop, old: &[i128], new: &[i128]) -> bool {
        match l.decreases.as_ref().map(|m| &m.kind) {
            Some(super::MeasureKind::Gap { .. }) => {
                let (lo0, hi0, lo, hi) = (old[0], old[1], new[0], new[1]);
                lo >= lo0 && hi <= hi0 && (lo > lo0 || hi < hi0)
            }
            _ => {
                for (n, o) in new.iter().zip(old) {
                    if n < o {
                        return true;
                    }
                    if n > o {
                        return false;
                    }
                }
                false
            }
        }
    }

    fn run_loop(&mut self, f: &Function, l: &Loop, env: &mut Env) -> Result<(), Stop> {
        let watched = self.watch.clone().filter(|w| w.span == l.span);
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
            let old = match &watched {
                Some(w) => Some(match self.measure_now(l, env) {
                    // A measure that traps where the body starts fails
                    // its bound, not its decrease.
                    Err(Stop::Contract(_)) if !w.bound => {
                        return Err(Stop::Unknown("the measure traps".into()));
                    }
                    r => r?,
                }),
                None => None,
            };
            match self.block(f, &l.body, env) {
                Ok(()) | Err(Stop::Continue) => {}
                Err(Stop::Break) => return Ok(()),
                Err(s) => return Err(s),
            }
            self.block(f, &l.step, env)?;
            match (&watched, &old) {
                // Going around again: the measure was non-negative.
                (Some(w), Some(old)) if w.bound => {
                    let explicit = l.decreases.as_ref().is_some_and(|m| m.is_explicit());
                    if explicit && old.iter().any(|v| *v < 0) {
                        return Err(Stop::Contract(format!(
                            "{} is negative in an iteration that goes around again",
                            MEASURE_FAILED
                        )));
                    }
                }
                (Some(_), Some(old)) => {
                    let new = self.measure_now(l, env)?;
                    if !Self::measure_decreased(l, old, &new) {
                        return Err(Stop::Contract(format!(
                            "{} does not decrease in an iteration",
                            MEASURE_FAILED
                        )));
                    }
                }
                _ => {}
            }
        }
    }

    /// A bool that must be known.
    fn truth(&mut self, e: &Expr, env: &Env) -> Result<bool, Stop> {
        match self.eval(e, env)? {
            Some(Value::Bool(b)) => Ok(b),
            Some(Value::Int(_) | Value::Arr(_) | Value::Float(..)) => {
                Err(Stop::Unknown("a non-bool used as a condition".into()))
            }
            None => Err(Stop::Unknown("a condition reads an unknown value".into())),
        }
    }

    /// The bits of a float that must be known (RFC 0020).
    fn float(&mut self, e: &Expr, env: &Env) -> Result<u64, Stop> {
        match self.eval(e, env)? {
            Some(Value::Float(bits, _)) => Ok(bits),
            Some(_) => Err(Stop::Unknown("a non-float used as a float".into())),
            None => Err(Stop::Unknown("an operation reads an unknown value".into())),
        }
    }

    /// An integer that must be known.
    fn int(&mut self, e: &Expr, env: &Env) -> Result<i128, Stop> {
        match self.eval(e, env)? {
            Some(Value::Int(v)) => Ok(v),
            Some(Value::Bool(_) | Value::Arr(_) | Value::Float(..)) => {
                Err(Stop::Unknown("a non-integer used as an integer".into()))
            }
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
                    // `0 - x`: exact only for 0 (RFC 0033).
                    if x != 0 {
                        return Err(Stop::Trap);
                    }
                    Value::Int(0)
                }
            }
            Expr::Arith(op, a, b, t) => {
                let (x, y) = (self.int(a, env)?, self.int(b, env)?);
                Value::Int(arith(*op, x, y, *t)?)
            }
            Expr::Wrap(op, a, b, t) => {
                let (x, y) = (self.int(a, env)?, self.int(b, env)?);
                Value::Int(wrapping(*op, x, y, *t)?)
            }
            Expr::Cmp(op, a, b) => {
                let (x, y) = (self.eval(a, env)?, self.eval(b, env)?);
                let (Some(x), Some(y)) = (x, y) else {
                    return Err(Stop::Unknown("a comparison reads an unknown value".into()));
                };
                let ord = match (x, y) {
                    (Value::Int(x), Value::Int(y)) => x.cmp(&y),
                    (Value::Bool(x), Value::Bool(y)) => x.cmp(&y),
                    // IEEE 754 (RFC 0020): a NaN is unordered, so only `!=`
                    // holds for it; `-0.0 == 0.0`.
                    (Value::Float(x, w), Value::Float(y, _)) => {
                        let (x, y) = (to_f64(x, w), to_f64(y, w));
                        match x.partial_cmp(&y) {
                            Some(o) => o,
                            None => return Ok(Some(Value::Bool(*op == CmpOp::Ne))),
                        }
                    }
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
            Expr::Cast(a, _, to) | Expr::BitCast(a, _, to) => {
                Value::Int(wrap(self.int(a, env)?, *to))
            }
            Expr::Bit(op, a, b, t) => {
                let (x, y) = (self.int(a, env)?, self.int(b, env)?);
                Value::Int(bit(*op, x, y, *t)?)
            }
            Expr::BitNot(a, t) => {
                let x = self.int(a, env)?;
                Value::Int(if t.signed { -x - 1 } else { t.max() - x })
            }
            Expr::Float(bits, t) => Value::Float(*bits, t.bits),
            Expr::FNeg(a, t) => {
                let x = self.float(a, env)?;
                Value::Float(x ^ (1u64 << (t.bits - 1)), t.bits)
            }
            Expr::FArith(op, a, b, t) => {
                let (x, y) = (self.float(a, env)?, self.float(b, env)?);
                Value::Float(float_arith(*op, x, y, *t)?, t.bits)
            }
            Expr::FCast(a, from, to) => match (from, to) {
                (Ty::Float(f), Ty::Float(t)) => {
                    let x = self.float(a, env)?;
                    Value::Float(from_f64(to_f64(x, f.bits), t.bits), t.bits)
                }
                (Ty::Int(_), Ty::Float(t)) => {
                    let x = self.int(a, env)?;
                    // `as` rounds to nearest, ties to even, like C.
                    let bits = if t.bits == 32 {
                        u64::from((x as f32).to_bits())
                    } else {
                        (x as f64).to_bits()
                    };
                    Value::Float(bits, t.bits)
                }
                (Ty::Float(f), Ty::Int(i)) => {
                    let x = to_f64(self.float(a, env)?, f.bits);
                    if x.is_nan() {
                        return Err(Stop::Trap);
                    }
                    // Truncated toward zero; `as` saturates, so a huge or
                    // infinite value lands outside every range.
                    let t = x.trunc() as i128;
                    if t < i.min() || t > i.max() {
                        return Err(Stop::Trap);
                    }
                    Value::Int(t)
                }
                _ => return Err(Stop::Unknown("a conversion VIR does not model".into())),
            },
            Expr::FTest(k, a, t) => {
                let x = self.float(a, env)?;
                let v = to_f64(x, t.bits);
                Value::Bool(match k {
                    super::FTest::IsNan => v.is_nan(),
                    super::FTest::IsFinite => v.is_finite(),
                    super::FTest::Signbit => x >> (t.bits - 1) & 1 == 1,
                })
            }
            Expr::Bits(a, _) => Value::Int(i128::from(self.float(a, env)?)),
            Expr::FromBits(a, t) => {
                let x = self.int(a, env)?;
                Value::Float(x as u64, t.bits)
            }
            Expr::Select {
                arr, index, len, ..
            } => {
                let i = self.element(index, len, env)?;
                let Some(Value::Arr(h)) = self.eval(arr, env)? else {
                    return Err(Stop::Unknown(
                        "an element read reads unknown elements".into(),
                    ));
                };
                match self.arrays[h].get(i) {
                    Some(v) => Value::Int(*v),
                    None => return Err(Stop::Unknown("an element past the known ones".into())),
                }
            }
            Expr::Store {
                arr,
                index,
                len,
                value,
                ..
            } => {
                let i = self.element(index, len, env)?;
                let v = self.int(value, env)?;
                let Some(Value::Arr(h)) = self.eval(arr, env)? else {
                    // Still unknown after the write.
                    return Ok(None);
                };
                let mut next = self.arrays[h].clone();
                match next.get_mut(i) {
                    Some(slot) => *slot = v,
                    None => return Err(Stop::Unknown("an element past the known ones".into())),
                }
                self.arrays.push(next);
                Value::Arr(self.arrays.len() - 1)
            }
            Expr::Quant {
                all,
                var,
                lo,
                hi,
                body,
            } => {
                let (l, h) = (self.int(lo, env)?, self.int(hi, env)?);
                let mut inner = env.clone();
                let mut k = l;
                let mut answer = *all;
                while k < h {
                    self.tick()?;
                    inner.insert(var.name.clone(), Some(Value::Int(k)));
                    if self.truth(body, &inner)? != *all {
                        answer = !*all;
                        break;
                    }
                    k += 1;
                }
                Value::Bool(answer)
            }
            // An inlined call (RFC 0023).
            Expr::Let { var, value, body } => {
                let v = self.eval(value, env)?;
                let mut inner = env.clone();
                inner.insert(var.name.clone(), v);
                return self.eval(body, &inner);
            }
            Expr::Ite { cond, then_, else_ } => {
                return if self.truth(cond, env)? {
                    self.eval(then_, env)
                } else {
                    self.eval(else_, env)
                };
            }
            Expr::Guard { cond, body } => {
                if !self.truth(cond, env)? {
                    return Err(Stop::Trap);
                }
                return self.eval(body, env);
            }
        }))
    }

    /// An element index `index` into a slice of length `len`: it traps
    /// outside `[0, len)`.
    fn element(&mut self, index: &Expr, len: &Expr, env: &Env) -> Result<usize, Stop> {
        let i = self.int(index, env)?;
        let n = self.int(len, env)?;
        if i < 0 || i >= n {
            return Err(Stop::Trap);
        }
        usize::try_from(i).map_err(|_| Stop::Unknown("an index past the host's memory".into()))
    }
}

/// The float with bits `bits` of width `w`, exactly, as an `f64`.
fn to_f64(bits: u64, w: u32) -> f64 {
    if w == 32 {
        f64::from(f32::from_bits(bits as u32))
    } else {
        f64::from_bits(bits)
    }
}

/// The bits of `v` rounded to width `w` (to nearest, ties to even).
fn from_f64(v: f64, w: u32) -> u64 {
    if w == 32 {
        u64::from((v as f32).to_bits())
    } else {
        v.to_bits()
    }
}

/// `x op y` on floats of type `t` (RFC 0020), in the type's own width.
fn float_arith(op: ArithOp, x: u64, y: u64, t: super::FloatTy) -> Result<u64, Stop> {
    if op == ArithOp::Div && !t.ieee && to_f64(y, t.bits) == 0.0 {
        return Err(Stop::Trap);
    }
    Ok(if t.bits == 32 {
        let (a, b) = (f32::from_bits(x as u32), f32::from_bits(y as u32));
        let r = match op {
            ArithOp::Add => a + b,
            ArithOp::Sub => a - b,
            ArithOp::Mul => a * b,
            ArithOp::Div => a / b,
            ArithOp::Rem => return Err(Stop::Unknown("`%` on floats".into())),
        };
        u64::from(r.to_bits())
    } else {
        let (a, b) = (f64::from_bits(x), f64::from_bits(y));
        let r = match op {
            ArithOp::Add => a + b,
            ArithOp::Sub => a - b,
            ArithOp::Mul => a * b,
            ArithOp::Div => a / b,
            ArithOp::Rem => return Err(Stop::Unknown("`%` on floats".into())),
        };
        r.to_bits()
    })
}

/// `v` reduced to `t`'s range, as a two's-complement conversion does.
fn wrap(v: i128, t: IntTy) -> i128 {
    let m = 1i128 << t.bits;
    let r = v.rem_euclid(m);
    if t.signed && r > t.max() { r - m } else { r }
}

/// Wrapping unsigned `x op y` (RFC 0033): modulo 2^N, never a trap.
fn wrapping(op: ArithOp, x: i128, y: i128, t: IntTy) -> Result<i128, Stop> {
    Ok(match op {
        ArithOp::Add => wrap(x + y, t),
        ArithOp::Sub => wrap(x - y, t),
        // Operands fit 64 bits, so an unsigned product fits a `u128`.
        ArithOp::Mul => wrap((x as u128).wrapping_mul(y as u128) as i128, t),
        ArithOp::Div | ArithOp::Rem => {
            return Err(Stop::Unknown("a wrapping division".into()));
        }
    })
}

/// `x op y`: `+ - *` trap unless the exact result fits `t`, signed or
/// unsigned (since 1.6, RFC 0033).
fn arith(op: ArithOp, x: i128, y: i128, t: IntTy) -> Result<i128, Stop> {
    let exact = match op {
        ArithOp::Add => x + y,
        ArithOp::Sub => x - y,
        // Operands fit 64 bits, so an unsigned product fits a `u128`.
        ArithOp::Mul if !t.signed => {
            let p = (x as u128).checked_mul(y as u128).ok_or(Stop::Trap)?;
            i128::try_from(p).map_err(|_| Stop::Trap)?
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
    if exact < t.min() || exact > t.max() {
        return Err(Stop::Trap);
    }
    Ok(exact)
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
        Ty::Int(_) | Ty::Elems(_) => Value::Int(v),
        // A float input is given by its bits (RFC 0020).
        Ty::Float(t) => Value::Float(v as u64, t.bits),
    }
}

/// `f` as the evaluator runs a function whose `@requires` the C checks
/// on entry but whose body it does not run: a prelude function such as
/// `vec::get`, whose body VIR doesn't model. The stub keeps the
/// parameters, the refinement facts and the `@requires`, drops the
/// `@ensures` (the caller assumes them itself) and returns a value VIR
/// leaves free. A call to it fails its precondition as the C does;
/// otherwise it returns an unknown value, as a call to a function the
/// program doesn't have. Without the stub the evaluator also went on when
/// the precondition was false (`vec::get` of an empty vector returned). A
/// `@requires` VIR can't lower makes the call unknown. The formal
/// semantics (`formal/theories/Exec.v`) runs the stub as it is.
pub fn contract_stub(mut f: Function) -> Function {
    let mut read = std::collections::HashSet::new();
    for e in f
        .requires
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .chain(&f.param_facts)
    {
        super::walk(e, &mut |x| {
            if let Expr::Var(v) = x {
                read.insert(v.name.clone());
            }
        });
    }
    // A vector's elements no clause reads: left out, so the stub (and
    // whatever calls it) stays inside the formal semantics, which has no
    // elements.
    f.params
        .retain(|p| !matches!(p.var.ty, Ty::Elems(_)) || read.contains(&p.var.name));
    f.ensures.clear();
    f.body = Ok(vec![Stmt::Return(None)]);
    f.result_elems = None;
    f.abstracted = None;
    f.assumed.clear();
    f.decreases = None;
    f
}

/// The callees (by the name the evaluator looks them up by, `::` as
/// `__`) of the calls in `body`, added to `out`.
pub fn callees(body: &[Stmt], out: &mut std::collections::BTreeSet<String>) {
    for s in body {
        match s {
            Stmt::Call { callee, .. } => {
                out.insert(callee.replace("::", "__"));
            }
            Stmt::If { then_, else_, .. } => {
                callees(then_, out);
                callees(else_, out);
            }
            Stmt::Loop(l) => {
                callees(&l.body, out);
                callees(&l.step, out);
            }
            _ => {}
        }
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
                   @overflow(wrap)\n\
                   fn w(x: u8) -> u8 { return x * cast(u8, 3); }\n\
                   fn h(x: i8, y: i8) -> i8 { return x / y; }\n\
                   fn main() -> i32 { return 0; }\n";
        assert_eq!(
            run(src, "f", &[41]),
            Outcome::Returned(Some(Value::Int(42)))
        );
        assert_eq!(run(src, "f", &[i32::MAX as i128]), Outcome::Trap);
        // Unsigned `*` traps since 1.6 (RFC 0033), unless it wraps.
        assert_eq!(
            run(src, "g", &[85]),
            Outcome::Returned(Some(Value::Int(255)))
        );
        assert_eq!(run(src, "g", &[100]), Outcome::Trap);
        assert_eq!(
            run(src, "w", &[100]),
            Outcome::Returned(Some(Value::Int(44)))
        );
        assert!(matches!(
            arith(ArithOp::Mul, 1 << 63, 6, IntTy::new(64, false)),
            Err(Stop::Trap)
        ));
        assert!(matches!(
            wrapping(ArithOp::Mul, 1 << 63, 6, IntTy::new(64, false)),
            Ok(0)
        ));
        assert!(matches!(
            arith(ArithOp::Sub, 2, 3, IntTy::USIZE),
            Err(Stop::Trap)
        ));
        assert_eq!(run(src, "h", &[-128, -1]), Outcome::Trap);
        assert_eq!(
            run(src, "h", &[-7, 2]),
            Outcome::Returned(Some(Value::Int(-3)))
        );
        assert_eq!(run(src, "h", &[1, 0]), Outcome::Trap);
    }

    #[test]
    fn signed_narrowing_preserves_operand_traps() {
        // Soundness program 1633: checked unsigned negation traps before
        // the implementation-defined conversion to i8.
        let src = "fn f(y: i8) -> i8 { return cast(i8, -cast(u32, y)); }\n\
                   fn main() -> i32 { return 0; }\n";
        for y in [-1, 7] {
            assert_eq!(run(src, "f", &[y]), Outcome::Trap);
        }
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
    fn quantifiers_and_slice_elements() {
        // RFC 0012: elements are known when the run is given them; a
        // quantifier runs its body over the range.
        let src = "@requires(forall(k in 0..s.len, at(s, k) < cast(u8, 100)))\n\
                   @ensures(forall(k in 0..s.len, at(s, k) == v))\n\
                   fn fill(s: slice(u8), v: u8) -> u8 {\n\
                     let i: usize = cast(usize, 0);\n\
                     @invariant(forall(k in 0..i, at(s, k) == v))\n\
                     while (i < s.len) { at(s, i) = v; i = i + cast(usize, 1); }\n\
                     return v;\n\
                   }\n\
                   @ensures(result == exists(k in 0..s.len, at(s, k) == x))\n\
                   fn has(s: slice(u8), x: u8) -> bool { return true; }\n\
                   fn past(s: slice(u8)) -> bool {\n\
                     @assert(forall(k in 0..(s.len + cast(usize, 1)), at(s, k) != cast(u8, 9)));\n\
                     return true;\n\
                   }\n\
                   fn main() -> i32 { return 0; }\n";
        let fns = crate::vir_program(src, "eval.fc", VerifyLevel::V1).expect("compiles");
        let mut ev = Evaluator::new(&fns);
        let int = Value::Int;
        assert_eq!(
            ev.run_with_elems("fill", &[int(3), int(5)], &[Some(vec![1, 2, 3])]),
            Outcome::Returned(Some(int(5)))
        );
        assert!(matches!(
            ev.run_with_elems("fill", &[int(2), int(5)], &[Some(vec![1, 200])]),
            Outcome::Contract(w) if w.contains("@requires[0]")
        ));
        // Without the elements, the precondition can't be decided.
        assert!(matches!(
            ev.run("fill", &[int(2), int(5)]),
            Outcome::Unknown(_)
        ));
        // `has` claims `x` occurs: true when it does, a contract failure
        // when it doesn't, and an empty slice has nothing.
        assert_eq!(
            ev.run_with_elems("has", &[int(2), int(7)], &[Some(vec![4, 7])]),
            Outcome::Returned(Some(Value::Bool(true)))
        );
        assert!(matches!(
            ev.run_with_elems("has", &[int(2), int(8)], &[Some(vec![4, 7])]),
            Outcome::Contract(_)
        ));
        assert!(matches!(
            ev.run_with_elems("has", &[int(0), int(8)], &[Some(vec![])]),
            Outcome::Contract(_)
        ));
        // The loop reads `s[s.len]` once every other element passed: a trap.
        assert_eq!(
            ev.run_with_elems("past", &[int(2)], &[Some(vec![1, 2])]),
            Outcome::Trap
        );
        // It stops at the first element that decides the answer.
        assert!(matches!(
            ev.run_with_elems("past", &[int(2)], &[Some(vec![9, 2])]),
            Outcome::Contract(_)
        ));
    }

    /// A prelude function's `@requires` is checked where the C checks it,
    /// on entry: `vec::get` past a tracked local vector's length fails it,
    /// as at V1. The evaluator used to pass over the call (the differential
    /// harness's program 114 of 150 at seed `0x005eed93`).
    #[test]
    fn prelude_preconditions_are_checked() {
        let src = "fn f(x: u64, k: usize) -> u64 {\n\
                   let w: Vec[u16] = vec::new(cast(u16, 0));\n\
                   vec::push(addrm(w), cast(u16, 7));\n\
                   let t: u16 = vec::get(addr(w), k);\n\
                   vec::release(addrm(w));\n\
                   return x;\n\
                   }\n\
                   fn main() -> i32 { return 0; }\n";
        let fns = crate::vir_program(src, "eval.fc", VerifyLevel::V1).expect("compiles");
        let stub = fns
            .iter()
            .find(|f| f.name.starts_with("vec__get"))
            .expect("a stub for vec::get");
        assert!(
            stub.requires.iter().all(Result::is_ok),
            "{:?}",
            stub.requires
        );
        assert!(!fns.iter().any(|f| f.name.starts_with("vec__push")));
        assert_eq!(
            run(src, "f", &[5, 0]),
            Outcome::Returned(Some(Value::Int(5)))
        );
        assert!(matches!(
            run(src, "f", &[5, 1]),
            Outcome::Contract(w) if w.starts_with("vec__get")
        ));
        // The stub reads no elements, so the formal semantics can run it.
        let beyond = crate::vir::sexp::beyond_the_semantics(&fns);
        assert!(!beyond.contains(&stub.name), "{:?}", beyond);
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
