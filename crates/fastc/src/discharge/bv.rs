//! Bit-precise SMT encoding (`QF_BV`) of VIR expressions (#13, #20).
//!
//! Integers are fixed-width bitvectors, matching the C that fastC emits.
//! Encoding an expression yields its term plus two kinds of side facts:
//!
//! - **Trap facts** ([`Encoder::traps`]): conditions under which the
//!   expression does *not* trap. Signed `+ - *` trap on overflow (fastC
//!   lowers them to `__builtin_*_overflow` checks), and division and
//!   remainder trap on a zero divisor and, signed, on `MIN / -1` and
//!   `MIN % -1` (since 1.3, #149). An execution that gets past the expression satisfied
//!   them, so verification may *assume* them for code that already ran;
//!   for a goal whose runtime check is being removed they must be
//!   *proven*, since removing the check removes its traps too.
//! - **Definedness facts** ([`Encoder::ub`]): conditions under which the
//!   expression is not undefined behaviour in C. Negating the minimum
//!   signed value traps since v1.0 (#40), but not inside `unsafe` and not
//!   for a negated literal, so it is treated as undefined
//!   (conservatively).
//!   These are never assumed: they must always be proven. An
//!   operation runs only after its operands, so its definedness fact is
//!   conditioned on its operands not having trapped.
//!
//! The right operand of `&&` / `||` is evaluated only when the left one
//! doesn't decide the result, and since v1.0 (#56) so are its overflow
//! and division checks (lowering used to hoist them in front of the `if`
//! that implements the short circuit). Trap facts and definedness facts
//! of the right operand are therefore *guarded* by the left operand
//! ([`Encoder::traps`], [`Encoder::ub`]), both where they are assumed and
//! where a goal must meet them. (Before 1.3 a goal had to meet them
//! unguarded, which was conservative for proofs but produced spurious
//! counterexamples, #93.) [`Encoder::traps_all`] keeps the unguarded
//! trap facts, which tell where an operation's operands may have
//! trapped.
//!
//! - **Unsigned** `+ - *` and negation wrap, exactly as bitvectors do, at
//!   every width: since 1.3 (#149) the C converts each `u8` / `u16`
//!   result, which it computes in `int`, back to its type. `i8` / `i16`
//!   results are converted back too, after their overflow checks, so they
//!   are exact at their width like `i32` / `i64`.
//! - **`usize`** is 32-bit on wasm32 and 64-bit elsewhere, and a proof
//!   must hold on every target. It is a 64-bit bitvector here, and every
//!   query is checked in two worlds, told apart by the boolean [`W32`]:
//!   in the 32-bit world every `usize` input is at most `2^32 - 1` (see
//!   `vir::vc::Query::script`), and `usize` `+ - *` and conversions into
//!   `usize` are reduced modulo 2^32, so they wrap as wasm32 does. A
//!   counterexample in that world says so (`usize_bits: 32`).
//! - **Shifts and bitwise operators** (#163) are bitvector operations at
//!   the type's width: `bvshl` (wrapping at a `u8` / `u16` width, as the C
//!   converts back), `bvashr` / `bvlshr`, `bvand`, `bvor`, `bvxor`, `bvnot`.
//!   A shift traps on a count outside `[0, width)` (the width of `usize`
//!   is 32 in the 32-bit world) and a signed `<<` on a value that doesn't
//!   fit, which shifting back exposes: `(x << n) >> n != x`.
//! - **Floats** (RFC 0020) are their bits: a bitvector of 32 or 64 bits,
//!   read as an SMT-LIB floating-point value (`to_fp`, `QF_BVFP`) by the
//!   operations that compute. So `bit_cast` is the identity, `signbit` is
//!   the top bit and `-x` flips it, exactly as the hardware does, for a
//!   NaN too. Every operation rounds to nearest, ties to even (`RNE`), as
//!   C computes with `FLT_EVAL_METHOD == 0` and no contraction; `==` is
//!   `fp.eq` (a NaN equals nothing, `-0.0 == 0.0`), never `=` on the
//!   bits. A division traps on a zero divisor unless its type is an IEEE
//!   type, and a conversion to an integer traps unless the truncated value
//!   fits (the C checks both). The result of an operation is a fresh
//!   bitvector `b` with the *definition* `to_fp(b) = value`
//!   ([`Encoder::defs`]): SMT has one NaN, a program many (x86 and ARM
//!   give `0.0 / 0.0` different signs), and the definition pins `b` for
//!   every other value and leaves it any NaN's bits for a NaN. Some `b`
//!   always satisfies a definition, so it is a hypothesis of goals and
//!   assumptions alike. Float arithmetic is not allowed inside a
//!   quantifier, where one constant would stand for many values.

use crate::vir::{ArithOp, BitOp, CmpOp, Expr, FTest, FloatTy, IntTy, Ty};

/// The SMT boolean that selects the 32-bit `usize` world.
pub(crate) const W32: &str = "w.usize32";

/// Where a formula sits in a verification condition, which must be
/// valid (RFC 0012): `Pos` where it is a goal (a universal statement is
/// proven), `Neg` where it is assumed, `Both` where it is both (or
/// unknown).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Pol {
    Pos,
    Neg,
    #[default]
    Both,
}

impl Pol {
    fn flip(self) -> Pol {
        match self {
            Pol::Pos => Pol::Neg,
            Pol::Neg => Pol::Pos,
            Pol::Both => Pol::Both,
        }
    }
}

/// The most candidate terms a quantifier is instantiated at (RFC 0012).
pub(crate) const MAX_CANDIDATES: usize = 12;

/// State shared by the encoders of one query, for quantifiers (RFC 0012).
///
/// A quantifier whose polarity says it is universal in the VC (`forall`
/// in a goal, `exists` assumed) is replaced by its body at a fresh
/// constant: a *witness* for a goal, a *skolem* constant for an
/// assumption. The VC must hold for every value of every constant, so
/// that is the same formula. The other two (`forall` assumed, `exists` in
/// a goal) are *instantiated*: replaced by the conjunction (assumed
/// `forall`) or disjunction (`exists` goal) of the body at a bounded set
/// of candidate terms. That weakens an assumption and strengthens a goal,
/// so a proof still holds, but the query may now fail where the
/// quantified one holds ([`QuantState::instantiated`]). Everything stays
/// quantifier-free, which Z3 decides far faster.
///
/// Each skolem constant stands for one assumption: two never share one
/// (the first use of a quantifier occurrence gets its declared name
/// `sk.<id>`, any later use a fresh one), and skolem and witness
/// constants are distinct, so the formula is equivalent.
#[derive(Debug, Default)]
pub(crate) struct QuantState {
    /// Each quantifier occurrence the query may encode, by the name of
    /// its variable (unique to the occurrence in its function): its id.
    pub ids: std::collections::HashMap<String, usize>,
    /// The ids whose skolem constant `sk.<id>` is taken.
    pub used: std::collections::HashSet<usize>,
    /// Terms to instantiate at, by width: the function's element indexes
    /// and the variables they read, and the skolem constants of its
    /// `exists` occurrences.
    pub candidates: Vec<(u32, String)>,
    /// The witnesses made so far, by width: terms to instantiate an
    /// assumption at (a goal is about its witness).
    pub witnesses: Vec<(u32, String)>,
    /// Constants made while encoding, to declare.
    pub fresh: Vec<Fresh>,
    /// Was any quantifier instantiated (so a failure is inconclusive)?
    pub instantiated: bool,
    /// Instantiate nothing: a quantifier no constant replaces stays an
    /// SMT quantifier (the exact query, asked when the instantiated one
    /// fails).
    pub exact: bool,
    counter: usize,
}

/// A constant made while encoding a quantifier: its symbol, its sort,
/// and for a witness the quantified variable's name and occurrence.
pub(crate) type Fresh = (String, Ty, Option<(String, usize)>);

/// [`QuantState`], shared by the encoders of a query.
pub(crate) type Quants = std::rc::Rc<std::cell::RefCell<QuantState>>;

/// Encoder state: the side facts of everything encoded so far.
#[derive(Debug, Default)]
pub(crate) struct Encoder {
    /// Short-circuit guards in force.
    guards: Vec<String>,
    /// No-trap conditions, guarded by short-circuit context: safe to assume
    /// for an expression that was evaluated.
    pub traps: Vec<String>,
    /// The same conditions unguarded: what a goal must satisfy.
    pub traps_all: Vec<String>,
    /// No-undefined-behaviour conditions, unguarded. Never assumed.
    pub ub: Vec<String>,
    /// Conditions a goal must meet but code that ran may not assume (RFC
    /// 0012): that no iteration of a quantifier's body traps. The loop
    /// that checks it stops at the first iteration that decides it, so a
    /// quantifier that ran without trapping says nothing about later
    /// iterations; a goal asks for all of them (conservative).
    pub goal_traps: Vec<String>,
    /// Quantifiers encode without SMT quantifiers where the polarity
    /// allows (see [`QuantState`]); `None`: as SMT quantifiers.
    quants: Option<Quants>,
    /// The polarity of what is being encoded.
    pol: Pol,
    /// Encoding an assumption (rather than a goal): which terms an
    /// instantiated quantifier is instantiated at (RFC 0012).
    hyp: bool,
    /// For an assumption: the VC it is assumed in. An instance whose
    /// element reads appear nowhere in it can't help prove it, and is
    /// left out (fewer instances, a far cheaper query).
    relevant: Option<std::rc::Rc<String>>,
    /// How many of `ub` are a narrowing conversion to a signed type that
    /// must fit (whose out-of-range value gcc and clang define to wrap).
    pub ub_casts: usize,
    /// Definitions of the fresh constants that stand for a float's bits
    /// (RFC 0020): `to_fp(b) = x`. Some `b` satisfies each whatever `x`
    /// is, so they are hypotheses of everything the expression is part
    /// of, a goal included.
    pub defs: Vec<String>,
    /// Encoding a quantifier, where a fresh constant would stand for one
    /// value at every index.
    in_quant: bool,
}

/// The counter behind the fresh constants of float encodings (RFC 0020).
/// Their names are made canonical per query ([`canonical_fresh`]), so a
/// script never depends on how many queries were encoded before it.
static FRESH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The prefix of the fresh constants of float encodings: `fq.<n>.b32`
/// and `fq.<n>.b64`, the bits of a float an operation made.
pub(crate) const FRESH_PREFIX: &str = "fq.";

/// Is `c` a character that ends an SMT symbol in fastC's scripts?
fn symbol_end(c: u8) -> bool {
    c.is_ascii_whitespace() || c == b'(' || c == b')'
}

/// The fresh constants `vc` reads ([`FRESH_PREFIX`]), renumbered `0, 1,
/// ...` in order of first appearance, with their sorts, and `vc` with
/// the new names: the same formula (each is a distinct free constant),
/// in a text that does not depend on the process's counter.
pub(crate) fn canonical_fresh(vc: &str) -> (String, Vec<(String, &'static str)>) {
    let mut seen: Vec<String> = Vec::new();
    let mut decls: Vec<(String, &'static str)> = Vec::new();
    let mut out = String::with_capacity(vc.len());
    let bytes = vc.as_bytes();
    let mut i = 0;
    while let Some(k) = vc[i..].find(FRESH_PREFIX) {
        let at = i + k;
        let mut end = at;
        while end < bytes.len() && !symbol_end(bytes[end]) {
            end += 1;
        }
        out.push_str(&vc[i..at]);
        let tok = &vc[at..end];
        let parts: Vec<&str> = tok.split('.').collect();
        let sort = match parts.get(2) {
            Some(&"b32") => Some("(_ BitVec 32)"),
            Some(&"b64") => Some("(_ BitVec 64)"),
            _ => None,
        };
        match sort {
            Some(sort)
                if (at == 0 || symbol_end(bytes[at - 1]))
                    && parts.len() == 3
                    && parts[1].chars().all(|c| c.is_ascii_digit()) =>
            {
                let n = match seen.iter().position(|t| t == tok) {
                    Some(n) => n,
                    None => {
                        seen.push(tok.to_string());
                        seen.len() - 1
                    }
                };
                let name = format!("{}{}.{}", FRESH_PREFIX, n, parts[2]);
                if n == decls.len() {
                    decls.push((name.clone(), sort));
                }
                out.push_str(&name);
            }
            _ => out.push_str(tok),
        }
        i = end.max(at + 1);
    }
    out.push_str(&vc[i..]);
    (out, decls)
}

impl Encoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// An encoder for a formula at polarity `pol` that replaces
    /// quantifiers where it can (RFC 0012).
    pub fn with(quants: &Quants, pol: Pol) -> Self {
        Encoder {
            quants: Some(quants.clone()),
            pol,
            hyp: pol == Pol::Neg,
            ..Self::default()
        }
    }

    /// An encoder for a sub-formula at polarity `pol`, sharing the
    /// quantifier state.
    fn sub(&self, pol: Pol) -> Self {
        Encoder {
            quants: self.quants.clone(),
            pol,
            hyp: self.hyp,
            relevant: self.relevant.clone(),
            in_quant: self.in_quant,
            ..Self::default()
        }
    }

    /// A fresh constant for a float encoding (RFC 0020), with sort suffix
    /// `kind` (`b32` or `b64`). Refused inside a quantifier.
    fn fresh(&mut self, kind: &str) -> Result<String, String> {
        if self.in_quant && !crate::fault::active("fp-fresh-in-quantifier") {
            return Err("float arithmetic or a float conversion inside a quantifier".into());
        }
        let n = FRESH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(format!("{}{}.{}", FRESH_PREFIX, n, kind))
    }

    /// The same encoder, for an assumption made in the VC `text`.
    pub fn relevant_to(mut self, text: &str) -> Self {
        if self.quants.is_some() {
            self.relevant = Some(std::rc::Rc::new(text.to_string()));
        }
        self
    }

    fn guarded(&self, fact: String) -> String {
        if self.guards.is_empty() || crate::fault::active("bv-short-circuit-unguarded") {
            fact
        } else {
            format!("(=> {} {})", and_all(&self.guards), fact)
        }
    }

    fn trap(&mut self, fact: String) {
        let f = self.guarded(fact.clone());
        self.traps.push(f);
        self.traps_all.push(fact);
    }

    /// Record that the operation is defined only if `fact` holds. Its
    /// operands are evaluated first, so the fact matters only when they
    /// didn't trap: `since` is where the operands' trap facts start.
    fn undefined(&mut self, fact: String, since: usize) {
        let f = self.guarded(implies(&self.traps_all[since..], &fact));
        self.ub.push(f);
    }

    /// Encode `e` as an SMT term, collecting its side facts.
    pub fn encode(&mut self, e: &Expr) -> Result<String, String> {
        Ok(match e {
            Expr::Bool(b) => b.to_string(),
            Expr::Int(v, t) => bv_literal(*v, *t)?,
            Expr::Var(v) => v.name.clone(),
            Expr::Not(a) => {
                self.pol = self.pol.flip();
                let x = self.encode(a);
                self.pol = self.pol.flip();
                format!("(not {})", x?)
            }
            Expr::Neg(a, t) => {
                let since = self.traps_all.len();
                let x = self.encode(a)?;
                if t.signed && !crate::fault::active("bv-neg-min-defined") {
                    self.undefined(
                        format!("(distinct {} {})", x, bv_literal(t.min(), *t)?),
                        since,
                    );
                }
                // Unsigned negation is `0 - x`: it traps unless `x` is 0
                // (RFC 0033).
                if let Some(fact) = neg_trap(&x, *t)? {
                    self.trap(fact);
                }
                format!("(bvneg {})", x)
            }
            Expr::Arith(op, a, b, t) => {
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                let f = arith_fn(*op, *t);
                if let Some(fact) = arith_trap(*op, &l, &r, *t)? {
                    self.trap(fact);
                }
                let res = format!("({} {} {})", f, l, r);
                // `usize` wraps at the target's width.
                if t.size && matches!(op, ArithOp::Add | ArithOp::Sub | ArithOp::Mul) {
                    wrap32(&res)
                } else {
                    res
                }
            }
            // Wrapping unsigned `+ - *` (RFC 0033): no trap, modulo 2^N
            // (a `usize` at the target's width).
            Expr::Wrap(op, a, b, t) => {
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                if t.signed || !matches!(op, ArithOp::Add | ArithOp::Sub | ArithOp::Mul) {
                    return Err("a wrapping operation that is not an unsigned + - *".into());
                }
                let res = format!("({} {} {})", arith_fn(*op, *t), l, r);
                if t.size { wrap32(&res) } else { res }
            }
            Expr::Cmp(op @ (CmpOp::Eq | CmpOp::Ne), a, b)
                if a.ty() == Ty::Bool
                    && matches!(self.pol, Pol::Pos | Pol::Neg)
                    && self.quants.is_some()
                    && (has_quant(a) || has_quant(b)) =>
            {
                self.bool_eq(*op == CmpOp::Eq, a, b)?
            }
            Expr::Cmp(op, a, b) if matches!(a.ty(), Ty::Float(_)) => {
                let Ty::Float(t) = a.ty() else {
                    unreachable!("matched above")
                };
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                // The structural fault compares the bits.
                let (l, r) = if crate::fault::active("fp-eq-structural")
                    && matches!(op, CmpOp::Eq | CmpOp::Ne)
                {
                    (l, r)
                } else {
                    (as_fp(&l, t), as_fp(&r, t))
                };
                // IEEE comparisons (RFC 0020): a NaN is unordered, so
                // every comparison with one is false except `!=`; `-0.0`
                // equals `0.0`. SMT `=` is the identity of values, which
                // is neither.
                let structural = crate::fault::active("fp-eq-structural");
                match op {
                    CmpOp::Eq if structural => format!("(= {} {})", l, r),
                    CmpOp::Ne if structural => format!("(not (= {} {}))", l, r),
                    CmpOp::Eq => format!("(fp.eq {} {})", l, r),
                    CmpOp::Ne => format!("(not (fp.eq {} {}))", l, r),
                    CmpOp::Lt => format!("(fp.lt {} {})", l, r),
                    CmpOp::Le => format!("(fp.leq {} {})", l, r),
                    CmpOp::Gt => format!("(fp.gt {} {})", l, r),
                    CmpOp::Ge => format!("(fp.geq {} {})", l, r),
                }
            }
            Expr::Cmp(op, a, b) => {
                let ty = a.ty();
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                let s = matches!(ty, Ty::Int(IntTy { signed: true, .. }))
                    && !crate::fault::active("bv-signed-cmp-unsigned");
                let f = match op {
                    CmpOp::Eq => "=",
                    CmpOp::Ne => "distinct",
                    CmpOp::Lt if s => "bvslt",
                    CmpOp::Le if s => "bvsle",
                    CmpOp::Gt if s => "bvsgt",
                    CmpOp::Ge if s => "bvsge",
                    CmpOp::Lt => "bvult",
                    CmpOp::Le => "bvule",
                    CmpOp::Gt => "bvugt",
                    CmpOp::Ge => "bvuge",
                };
                let f = match f {
                    "bvslt" if crate::fault::active("bv-lt-as-le") => "bvsle",
                    "bvult" if crate::fault::active("bv-lt-as-le") => "bvule",
                    f => f,
                };
                format!("({} {} {})", f, l, r)
            }
            Expr::And(a, b) | Expr::Or(a, b) => {
                let l = self.encode(a)?;
                let is_and = matches!(e, Expr::And(..));
                // The guard is the left side's exact value: a quantifier
                // in it is not replaced (RFC 0012).
                let g = if has_quant(a) && self.quants.is_some() {
                    self.sub(Pol::Both).encode(a)?
                } else {
                    l.clone()
                };
                self.guards
                    .push(if is_and { g } else { format!("(not {})", g) });
                let r = self.encode(b);
                self.guards.pop();
                format!("({} {} {})", if is_and { "and" } else { "or" }, l, r?)
            }
            // `bit_cast` between one width (RFC 0024): the same bits,
            // always defined.
            Expr::BitCast(a, _, _) => self.encode(a)?,
            Expr::Cast(a, from, to) => {
                let since = self.traps_all.len();
                let x = self.encode(a)?;
                // A narrowing conversion to a signed type is defined only
                // when the value fits (C leaves the rest to the
                // implementation); VIR lowers one only in a contract
                // clause, so a goal must also show the value fits.
                let fits = to.signed && to.bits > from.bits
                    || (to.signed == from.signed && to.bits >= from.bits);
                if to.signed && !fits && !crate::fault::active("bv-narrowing-cast-defined") {
                    let fact = if from.signed {
                        format!(
                            "(and (bvsge {x} {}) (bvsle {x} {}))",
                            bv_literal(to.min(), *from)?,
                            bv_literal(to.max(), *from)?
                        )
                    } else {
                        let max = if from.size {
                            to.max().min(IntTy::USIZE.max())
                        } else {
                            to.max().min(from.max())
                        };
                        format!("(bvule {x} {})", bv_literal(max, *from)?)
                    };
                    self.undefined(fact, since);
                    self.ub_casts += 1;
                }
                let wide = if to.bits > from.bits {
                    let ext = if from.signed && !crate::fault::active("bv-cast-sign-extend") {
                        "sign_extend"
                    } else {
                        "zero_extend"
                    };
                    format!("((_ {} {}) {})", ext, to.bits - from.bits, x)
                } else if to.bits < from.bits {
                    format!("((_ extract {} 0) {})", to.bits - 1, x)
                } else {
                    x
                };
                // Into a `usize`: modulo 2^32 in the 32-bit world.
                if to.size && !from.size {
                    wrap32(&wide)
                } else {
                    wide
                }
            }
            Expr::Bit(op, a, b, t) => {
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                if let Some(fact) = shift_trap(*op, &l, &r, *t)? {
                    self.trap(fact);
                }
                let f = match op {
                    BitOp::And => "bvand",
                    BitOp::Or => "bvor",
                    BitOp::Xor => "bvxor",
                    BitOp::Shl => "bvshl",
                    BitOp::Shr if t.signed && !crate::fault::active("bv-shr-logical") => "bvashr",
                    BitOp::Shr => "bvlshr",
                };
                let res = format!("({} {} {})", f, l, r);
                // A `usize` `<<` wraps at the target's width.
                if t.size && *op == BitOp::Shl {
                    wrap32(&res)
                } else {
                    res
                }
            }
            Expr::BitNot(a, t) => {
                let x = self.encode(a)?;
                let res = format!("(bvnot {})", x);
                if t.size { wrap32(&res) } else { res }
            }
            Expr::Select {
                arr, index, len, ..
            } => {
                let a = self.encode(arr)?;
                let i = self.in_range(index, len)?;
                format!("(select {} {})", a, i)
            }
            Expr::Store {
                arr,
                index,
                len,
                value,
                ..
            } => {
                let a = self.encode(arr)?;
                let i = self.in_range(index, len)?;
                let v = self.encode(value)?;
                format!("(store {} {} {})", a, i, v)
            }
            Expr::Quant {
                all,
                var,
                lo,
                hi,
                body,
            } => {
                let was = std::mem::replace(&mut self.in_quant, true);
                let q = self.quant(*all, var, lo, hi, body);
                self.in_quant = was;
                q?
            }
            Expr::Float(bits, t) => bits_literal(*bits, *t),
            // `-x` flips the sign bit, of a NaN too (`xorpd`, `fneg`).
            Expr::FNeg(a, t) => {
                let x = self.encode(a)?;
                format!("(bvxor {} {})", x, bits_literal(1u64 << (t.bits - 1), *t))
            }
            Expr::FArith(op, a, b, t) => {
                let (l, r) = (self.encode(a)?, self.encode(b)?);
                let f = match op {
                    ArithOp::Add => "fp.add",
                    ArithOp::Sub => "fp.sub",
                    ArithOp::Mul => "fp.mul",
                    ArithOp::Div => "fp.div",
                    ArithOp::Rem => return Err("`%` on floats".into()),
                };
                if let Some(fact) = float_div_trap(*op, &as_fp(&r, *t), *t) {
                    self.trap(fact);
                }
                let value = format!("({} {} {} {})", f, rounding(), as_fp(&l, *t), as_fp(&r, *t));
                self.float_result(&value, *t)?
            }
            Expr::FCast(a, from, to) => {
                let x = self.encode(a)?;
                match (from, to) {
                    // `f64` and `f64ieee` (`f32` and `f32ieee`): the same bits.
                    (Ty::Float(f), Ty::Float(t)) if f.same_format(*t) => x,
                    (Ty::Float(f), Ty::Float(t)) => {
                        let (e, sb) = t.smt_widths();
                        let value =
                            format!("((_ to_fp {} {}) {} {})", e, sb, rounding(), as_fp(&x, *f));
                        self.float_result(&value, *t)?
                    }
                    (Ty::Int(i), Ty::Float(t)) => {
                        let (e, sb) = t.smt_widths();
                        let f = if i.signed { "to_fp" } else { "to_fp_unsigned" };
                        let value = format!("((_ {} {} {}) {} {})", f, e, sb, rounding(), x);
                        self.float_result(&value, *t)?
                    }
                    (Ty::Float(f), Ty::Int(i)) => {
                        let v = as_fp(&x, *f);
                        if let Some(fact) = float_to_int_trap(&v, *f, *i)? {
                            self.trap(fact);
                        }
                        let conv = if i.signed { "fp.to_sbv" } else { "fp.to_ubv" };
                        format!("((_ {} {}) RTZ {})", conv, i.bits, v)
                    }
                    _ => return Err("a conversion VIR does not model".into()),
                }
            }
            Expr::FTest(k, a, t) => {
                let x = self.encode(a)?;
                let v = as_fp(&x, *t);
                match k {
                    FTest::IsNan => format!("(fp.isNaN {})", v),
                    FTest::IsFinite => {
                        format!("(not (or (fp.isInfinite {}) (fp.isNaN {})))", v, v)
                    }
                    // The sign bit itself, a NaN's included.
                    FTest::Signbit => {
                        format!("(= ((_ extract {} {}) {}) #b1)", t.bits - 1, t.bits - 1, x)
                    }
                }
            }
            // A float is its bits: `bit_cast` changes nothing.
            Expr::Bits(a, _) | Expr::FromBits(a, _) => self.encode(a)?,
            // An inlined call (RFC 0023). `value` is evaluated first; the
            // body's side facts mention `var`, so each is stated under the
            // same `let` as the body's term.
            Expr::Let { var, value, body } => {
                let v = self.encode(value)?;
                let marks = self.marks();
                let b = self.encode(body)?;
                // A fact that doesn't mention `var` is stated without the
                // `let` (the same meaning), so it doesn't name the value
                // `var` is bound to: a model of it never rests on that
                // value (#285).
                let bind = |f: &str| {
                    let uses = f
                        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
                        .any(|tok| tok == var.name);
                    if uses {
                        format!("(let (({} {})) {})", var.name, v, f)
                    } else {
                        f.to_string()
                    }
                };
                self.wrap_since(marks, &bind);
                bind(&b)
            }
            // Only the branch taken runs: its side facts are guarded by
            // the condition, as for the right side of `&&` / `||`.
            Expr::Ite { cond, then_, else_ } => {
                let c = self.encode_exact(cond)?;
                self.guards.push(c.clone());
                let t = self.encode(then_);
                self.guards.pop();
                let t = t?;
                self.guards.push(format!("(not {})", c));
                let e = self.encode(else_);
                self.guards.pop();
                format!("(ite {} {} {})", c, t, e?)
            }
            // A callee's `@requires`: the call traps unless it holds.
            Expr::Guard { cond, body } => {
                let c = self.encode_exact(cond)?;
                if !crate::fault::active("inline-requires-dropped") {
                    self.trap(c);
                }
                self.encode(body)?
            }
        })
    }

    /// The bits of the float an operation computes, `value` (an SMT
    /// floating-point term of type `t`; RFC 0020): a fresh bitvector `b`
    /// defined by `to_fp(b) = value`. That is `value`'s bits when it is not
    /// a NaN, and any NaN's bits when it is: the sign and payload of a NaN
    /// an operation makes depend on the machine.
    fn float_result(&mut self, value: &str, t: FloatTy) -> Result<String, String> {
        let b = self.fresh(if t.bits == 32 { "b32" } else { "b64" })?;
        let (e, sb) = t.smt_widths();
        let def = format!("(= ((_ to_fp {} {}) {}) {})", e, sb, b, value);
        if crate::fault::active("fp-nan-sign-fixed") {
            // The planted bug: every NaN an operation makes has the
            // default bits.
            let canonical = if t.bits == 32 {
                "#x7fc00000"
            } else {
                "#x7ff8000000000000"
            };
            self.defs.push(format!(
                "(and {} (=> (fp.isNaN {}) (= {} {})))",
                def, value, b, canonical
            ));
        } else {
            self.defs.push(def);
        }
        Ok(b)
    }

    /// Where each list of side facts ends now (see [`Self::wrap_since`]).
    fn marks(&self) -> [usize; 5] {
        [
            self.traps.len(),
            self.traps_all.len(),
            self.ub.len(),
            self.goal_traps.len(),
            self.defs.len(),
        ]
    }

    /// Rewrite every side fact recorded since `marks` with `f`: the
    /// definitions of a float's bits too (RFC 0020), which mention the
    /// `let`-bound variable when the body computes with it.
    fn wrap_since(&mut self, marks: [usize; 5], f: &dyn Fn(&str) -> String) {
        for (list, from) in [
            (&mut self.traps, marks[0]),
            (&mut self.traps_all, marks[1]),
            (&mut self.ub, marks[2]),
            (&mut self.goal_traps, marks[3]),
            (&mut self.defs, marks[4]),
        ] {
            for x in &mut list[from..] {
                *x = f(x);
            }
        }
    }

    /// Encode `e` at both polarities (a condition that decides which code
    /// runs): a quantifier in it is not replaced (RFC 0012).
    fn encode_exact(&mut self, e: &Expr) -> Result<String, String> {
        if has_quant(e) && self.quants.is_some() {
            let mut sub = self.sub(Pol::Both);
            sub.guards = self.guards.clone();
            let t = sub.encode(e)?;
            self.traps.extend(sub.traps);
            self.traps_all.extend(sub.traps_all);
            self.ub.extend(sub.ub);
            self.ub_casts += sub.ub_casts;
            self.goal_traps.extend(sub.goal_traps);
            self.defs.extend(sub.defs);
            Ok(t)
        } else {
            let pol = std::mem::replace(&mut self.pol, Pol::Both);
            let t = self.encode(e);
            self.pol = pol;
            t
        }
    }

    /// Encode an element index `index` into a slice of length `len`: the
    /// trap fact `0 <= index < len` (compared exactly, as the C does), and
    /// the index as the array's 64-bit position.
    fn in_range(&mut self, index: &Expr, len: &Expr) -> Result<String, String> {
        let Ty::Int(t) = index.ty() else {
            return Err("an element index is not an integer".into());
        };
        if len.ty() != Ty::Int(IntTy::USIZE) {
            return Err("a length is not a usize".into());
        }
        let x = self.encode(index)?;
        let n = self.encode(len)?;
        let wide = widen64(&x, t);
        let mut fact = Vec::new();
        if t.signed {
            fact.push(format!("(bvsge {} {})", x, bv_literal(0, t)?));
        }
        let lt = if crate::fault::active("bv-select-index-le") {
            "bvule"
        } else {
            "bvult"
        };
        fact.push(format!("({} {} {})", lt, wide, n));
        if !crate::fault::active("bv-select-bounds-dropped") {
            self.trap(and_all(&fact));
        }
        Ok(wide)
    }

    /// `a == b` (`eq`) or `a != b` on bools at a polarity, with a
    /// quantifier in them (RFC 0012): spelled with each side at the
    /// polarity it has there, so the quantifiers can be replaced. Both
    /// sides are evaluated, as in the C; their facts are kept.
    fn bool_eq(&mut self, eq: bool, a: &Expr, b: &Expr) -> Result<String, String> {
        let p = self.pol;
        // At polarity `p` and its flip.
        let mut side = |x: &Expr, p: Pol| -> Result<String, String> {
            let mut sub = self.sub(p);
            sub.guards = self.guards.clone();
            let t = sub.encode(x)?;
            self.traps.extend(sub.traps);
            self.traps_all.extend(sub.traps_all);
            self.ub.extend(sub.ub);
            self.ub_casts += sub.ub_casts;
            self.goal_traps.extend(sub.goal_traps);
            Ok(t)
        };
        let (ap, an) = (side(a, p)?, side(a, p.flip())?);
        let (bp, bn) = (side(b, p)?, side(b, p.flip())?);
        // `a == b` is `(a => b) && (b => a)` where it is a goal, and
        // `(a && b) || (!a && !b)` where it is assumed; `a != b` the
        // negation of the other one.
        Ok(match (eq, p) {
            (true, Pol::Pos) => format!("(and (=> {} {}) (=> {} {}))", an, bp, bn, ap),
            (true, _) => format!("(or (and {} {}) (and (not {}) (not {})))", ap, bp, an, bn),
            (false, Pol::Pos) => {
                format!("(or (and {} (not {})) (and (not {}) {}))", ap, bn, an, bp)
            }
            (false, _) => format!("(and (or {} {}) (or (not {}) (not {})))", ap, bp, an, bn),
        })
    }

    /// `forall(var in lo..hi, body)` / `exists(..)` (RFC 0012). As an SMT
    /// quantifier over a bitvector `var` of the range's type, unless the
    /// encoder replaces quantifiers (see [`QuantState`]). The bounds' side
    /// facts are the quantifier's own; the body's become facts about every
    /// `var` in range: its definedness always (it must be defined for
    /// every index, which only asks more), its traps only for a goal
    /// ([`Encoder::goal_traps`]).
    fn quant(
        &mut self,
        all: bool,
        var: &crate::vir::Var,
        lo: &Expr,
        hi: &Expr,
        body: &Expr,
    ) -> Result<String, String> {
        let Ty::Int(t) = var.ty else {
            return Err("a quantifier's variable is not an integer".into());
        };
        let l = self.encode(lo)?;
        let h = self.encode(hi)?;
        let (le, lt) = if t.signed {
            ("bvsle", "bvslt")
        } else {
            ("bvule", "bvult")
        };
        let range = if crate::fault::active("bv-quant-range-inclusive") {
            format!(
                "(and ({} {} {}) ({} {} {}))",
                le, l, var.name, le, var.name, h
            )
        } else {
            format!(
                "(and ({} {} {}) ({} {} {}))",
                le, l, var.name, lt, var.name, h
            )
        };
        let exists = all == crate::fault::active("bv-quant-forall-as-exists");
        let quants = match (&self.quants, self.pol) {
            (Some(q), Pol::Pos | Pol::Neg) => q.clone(),
            _ => return self.quant_exact(exists, var, &range, body),
        };
        let id = quants.borrow().ids.get(&var.name).copied();
        // The body at polarity `p`, over `var`; and the formula it makes
        // at the term `c` (`var` replaced in the text: its name is unique).
        let form = |b: &str, c: &str| -> String {
            let f = if exists {
                format!("(and {} {})", range, b)
            } else {
                format!("(=> {} {})", range, b)
            };
            replace_token(&f, &var.name, c)
        };
        // The body's facts, for every index: encoded at a goal's polarity.
        let mut facts = self.sub(Pol::Pos);
        let pos_body = facts.encode(body)?;
        let universal = (!exists && self.pol == Pol::Pos)
            || (exists
                && self.pol == Pol::Neg
                && !crate::fault::active("bv-assumed-exists-instantiated"));
        let fresh = |st: &mut QuantState, prefix: &str, witness: bool| -> String {
            st.counter += 1;
            let name = format!("{}.{}", prefix, st.counter);
            let w = witness.then(|| (source_of(&var.name), id.unwrap_or(usize::MAX)));
            st.fresh.push((name.clone(), var.ty, w));
            name
        };
        let value = if universal && !exists {
            // A goal's `forall`: its body at a witness, which also stands
            // for every index in its facts.
            let w = {
                let mut st = quants.borrow_mut();
                let w = fresh(&mut st, "w", true);
                st.witnesses.insert(0, (t.bits, w.clone()));
                w
            };
            self.quant_facts_from(facts, &w, var, &range);
            return Ok(form(&pos_body, &w));
        } else if universal {
            // An assumed `exists`: its body at a skolem constant.
            let c = {
                let mut st = quants.borrow_mut();
                match id {
                    Some(id) if st.used.insert(id) || crate::fault::active("bv-skolem-shared") => {
                        format!("sk.{}", id)
                    }
                    _ => fresh(&mut st, "sk.f", false),
                }
            };
            let b = self.sub(self.pol).encode(body)?;
            form(&b, &c)
        } else if quants.borrow().exact {
            return self.quant_exact(exists, var, &range, body);
        } else {
            // Instantiated: at the bounds and the function's terms of the
            // variable's width; an assumption also at the witnesses made
            // so far (the goals it may serve), where it is relevant to
            // what follows.
            let terms: Vec<String> = {
                let mut st = quants.borrow_mut();
                st.instantiated = true;
                let mut terms = vec![l.clone(), format!("(bvsub {} {})", h, bv_literal(1, t)?)];
                let witnesses = if self.hyp { &st.witnesses[..] } else { &[] };
                for (bits, c) in witnesses.iter().chain(&st.candidates) {
                    if *bits == t.bits && !terms.contains(c) {
                        terms.push(c.clone());
                    }
                }
                terms
            };
            // A body with a quantifier is encoded afresh at each term, so
            // each instance gets constants of its own.
            let nested = has_quant(body);
            let once = if nested {
                None
            } else {
                Some(self.sub(self.pol).encode(body)?)
            };
            let mut parts = Vec::new();
            for c in &terms {
                if parts.len() >= MAX_CANDIDATES {
                    break;
                }
                let b = match &once {
                    Some(b) => b.clone(),
                    None => self.sub(self.pol).encode(body)?,
                };
                let f = form(&b, c);
                if self.hyp
                    && let Some(text) = &self.relevant
                    && !relevant(&f, text)
                {
                    continue;
                }
                parts.push(f);
            }
            if exists {
                format!("(or false {})", parts.join(" "))
            } else {
                format!("(and true {})", parts.join(" "))
            }
        };
        // The body's facts for every index, at a fresh witness, when it
        // has any.
        if !(facts.traps.is_empty() && facts.goal_traps.is_empty() && facts.ub.is_empty()) {
            let w = fresh(&mut quants.borrow_mut(), "w", false);
            self.quant_facts_from(facts, &w, var, &range);
        }
        Ok(value)
    }

    /// Record the facts the body's encoding `sub` (over the variable)
    /// collected, at the constant `c`, as facts of this quantifier: its
    /// traps for a goal, its definedness always, each for every index in
    /// range.
    fn quant_facts_from(&mut self, sub: Encoder, c: &str, var: &crate::vir::Var, range: &str) {
        let at = |facts: &[String]| -> Option<String> {
            (!facts.is_empty())
                .then(|| replace_token(&format!("(=> {} {})", range, and_all(facts)), &var.name, c))
        };
        let mut traps = sub.traps;
        traps.extend(sub.goal_traps);
        if let Some(f) = at(&traps)
            && !crate::fault::active("bv-quant-body-traps-dropped")
        {
            let f = self.guarded(f);
            self.goal_traps.push(f);
        }
        if let Some(f) = at(&sub.ub) {
            let f = self.guarded(f);
            self.ub.push(f);
            if sub.ub.len() == sub.ub_casts {
                self.ub_casts += 1;
            }
        }
    }

    /// A quantifier as an SMT quantifier (RFC 0012), its body's facts
    /// quantified the same way.
    fn quant_exact(
        &mut self,
        exists: bool,
        var: &crate::vir::Var,
        range: &str,
        body: &Expr,
    ) -> Result<String, String> {
        let mut inner = self.sub(Pol::Both);
        let b = inner.encode(body)?;
        let bind = format!("(({} {}))", var.name, sort(var.ty));
        let every = |facts: &[String]| -> Option<String> {
            (!facts.is_empty())
                .then(|| format!("(forall {} (=> {} {}))", bind, range, and_all(facts)))
        };
        let mut traps = inner.traps;
        traps.extend(inner.goal_traps);
        if let Some(f) = every(&traps)
            && !crate::fault::active("bv-quant-body-traps-dropped")
        {
            let f = self.guarded(f);
            self.goal_traps.push(f);
        }
        if let Some(f) = every(&inner.ub) {
            let f = self.guarded(f);
            self.ub.push(f);
            if inner.ub.len() == inner.ub_casts {
                self.ub_casts += 1;
            }
        }
        Ok(if exists {
            format!("(exists {} (and {} {}))", bind, range, b)
        } else {
            format!("(forall {} (=> {} {}))", bind, range, b)
        })
    }
}

/// `text` with every whole token `tok` (an SMT symbol) replaced by `with`.
pub(crate) fn replace_token(text: &str, tok: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let boundary = |c: u8| c.is_ascii_whitespace() || c == b'(' || c == b')';
    let mut i = 0;
    while let Some(k) = text[i..].find(tok) {
        let at = i + k;
        let end = at + tok.len();
        let before = at == 0 || boundary(bytes[at - 1]);
        let after = end == bytes.len() || boundary(bytes[end]);
        out.push_str(&text[i..at]);
        out.push_str(if before && after { with } else { tok });
        i = end;
    }
    out.push_str(&text[i..]);
    out
}

/// Is the instance `inst` relevant to the VC `text`: does one of its
/// element reads (`(select ...)`) appear in it? An instance that reads no
/// element always is.
fn relevant(inst: &str, text: &str) -> bool {
    let mut reads = false;
    let mut from = 0;
    while let Some(k) = inst[from..].find("(select ") {
        let start = from + k;
        let mut depth = 0usize;
        let mut end = start;
        for (j, c) in inst[start..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = start + j + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        if end > start {
            reads = true;
            if text.contains(&inst[start..end]) {
                return true;
            }
        }
        from = start + 1;
    }
    !reads
}

/// Does `e` contain a quantifier (RFC 0012)?
pub(crate) fn has_quant(e: &Expr) -> bool {
    let mut found = false;
    crate::vir::walk(e, &mut |x| found |= matches!(x, Expr::Quant { .. }));
    found
}

/// The source name of a quantified variable's symbol (`q.3.k` -> `k`).
fn source_of(symbol: &str) -> String {
    symbol.rsplit('.').next().unwrap_or(symbol).to_string()
}

/// The 64-bit value of the integer `x` of type `t`, sign- or
/// zero-extended by its signedness.
pub(crate) fn widen64(x: &str, t: IntTy) -> String {
    if t.bits < 64 {
        let ext = if t.signed {
            "sign_extend"
        } else {
            "zero_extend"
        };
        format!("((_ {} {}) {})", ext, 64 - t.bits, x)
    } else {
        x.to_string()
    }
}

/// The condition under which the shift `l op r` at `t` does not trap in
/// the C fastC emits (#149, #163), or `None` for `& | ^`: the count is in
/// `[0, width)`, and a signed `<<` loses nothing (shifting the result back
/// gives `l`). This is the condition a removed shift check must be proven
/// to satisfy.
pub(crate) fn shift_trap(op: BitOp, l: &str, r: &str, t: IntTy) -> Result<Option<String>, String> {
    if !matches!(op, BitOp::Shl | BitOp::Shr) {
        return Ok(None);
    }
    let width = if t.size {
        format!(
            "(ite {} {} {})",
            W32,
            bv_literal(32, t)?,
            bv_literal(64, t)?
        )
    } else {
        bv_literal(t.bits as i128, t)?
    };
    let off_by_one = crate::fault::active("bv-shift-count-off-by-one");
    let count = if t.signed {
        format!(
            "(and (bvsge {} {}) ({} {} {}))",
            r,
            bv_literal(0, t)?,
            if off_by_one { "bvsle" } else { "bvslt" },
            r,
            width
        )
    } else {
        format!(
            "({} {} {})",
            if off_by_one { "bvule" } else { "bvult" },
            r,
            width
        )
    };
    Ok(Some(
        if op == BitOp::Shl && t.signed && !crate::fault::active("bv-shl-signed-overflow-dropped") {
            format!(
                "(and {} (= (bvashr (bvshl {} {}) {}) {}))",
                count, l, r, r, l
            )
        } else {
            count
        },
    ))
}

/// The SMT function of `op` at `t`.
fn arith_fn(op: ArithOp, t: IntTy) -> &'static str {
    match (op, t.signed) {
        (ArithOp::Add, _) => "bvadd",
        (ArithOp::Sub, _) => "bvsub",
        (ArithOp::Mul, _) => "bvmul",
        (ArithOp::Div, true) => "bvsdiv",
        (ArithOp::Div, false) => "bvudiv",
        (ArithOp::Rem, true) => "bvsrem",
        (ArithOp::Rem, false) => "bvurem",
    }
}

/// The condition under which the top operation `l op r` at `t` does not
/// trap in the C fastC emits, or `None` when it never traps: `+ - *`
/// overflow (`__builtin_*_overflow`; unsigned since 1.6, RFC 0033), a zero
/// divisor and signed `MIN / -1` / `MIN % -1`. This is
/// the condition a removed check must be proven to satisfy (#63).
pub(crate) fn arith_trap(
    op: ArithOp,
    l: &str,
    r: &str,
    t: IntTy,
) -> Result<Option<String>, String> {
    let f = arith_fn(op, t);
    Ok(match op {
        ArithOp::Add if t.signed && crate::fault::active("bv-add-overflow-dropped") => None,
        ArithOp::Div | ArithOp::Rem if t.signed && crate::fault::active("bv-div-min-minus-one") => {
            Some(format!("(distinct {} {})", r, bv_literal(0, t)?))
        }
        ArithOp::Div | ArithOp::Rem if !t.signed && crate::fault::active("bv-div-zero-dropped") => {
            None
        }
        ArithOp::Add | ArithOp::Sub | ArithOp::Mul if t.signed => {
            // Exact iff the operation in a wider type agrees with the
            // sign-extended narrow result.
            let ext = if op == ArithOp::Mul && !crate::fault::active("bv-mul-overflow-narrow") {
                t.bits
            } else {
                1
            };
            let sx = |v: &str| format!("((_ sign_extend {}) {})", ext, v);
            Some(format!(
                "(= {} ({} {} {}))",
                sx(&format!("({} {} {})", f, l, r)),
                f,
                sx(l),
                sx(r)
            ))
        }
        ArithOp::Add | ArithOp::Sub | ArithOp::Mul
            if crate::fault::active("bv-unsigned-overflow-dropped") =>
        {
            None
        }
        ArithOp::Add | ArithOp::Sub | ArithOp::Mul => Some(unsigned_fits(op, l, r, t)?),
        // A zero divisor; signed, also `MIN / -1` and `MIN % -1` (#149).
        ArithOp::Div | ArithOp::Rem if t.signed => Some(format!(
            "(and (distinct {} {}) (not (and (= {} {}) (= {} {}))))",
            r,
            bv_literal(0, t)?,
            l,
            bv_literal(t.min(), t)?,
            r,
            bv_literal(-1, t)?
        )),
        ArithOp::Div | ArithOp::Rem => Some(format!("(distinct {} {})", r, bv_literal(0, t)?)),
    })
}

/// Unsigned `l op r` (`+ - *`) at `t` gives its exact result, so its
/// overflow check passes (RFC 0033): `l + r` does not carry out (`l <=
/// l + r` modulo 2^N), `r <= l`, and `l == 0` or `r <= MAX / l`. A
/// `usize` must also fit 32 bits in the 32-bit world,
/// where both operands are below 2^32, so the 64-bit sum or product is
/// exact and is compared with `2^32 - 1`.
fn unsigned_fits(op: ArithOp, l: &str, r: &str, t: IntTy) -> Result<String, String> {
    let at_width = match op {
        ArithOp::Add => format!("(bvule {} (bvadd {} {}))", l, l, r),
        ArithOp::Sub => return Ok(format!("(bvule {} {})", r, l)),
        // `l * r <= MAX` iff `l == 0` or `r <= MAX / l` (exact, by
        // floor division): cheaper for the solvers than a product at twice
        // the width, and the same shape as the usual guard.
        _ => format!(
            "(or (= {} {}) (bvule {} (bvudiv {} {})))",
            l,
            bv_literal(0, t)?,
            r,
            bv_literal(t.max(), t)?,
            l
        ),
    };
    if !t.size {
        return Ok(at_width);
    }
    let exact = format!("({} {} {})", arith_fn(op, t), l, r);
    Ok(format!(
        "(ite {} (bvule {} {}) {})",
        W32,
        exact,
        bv_literal(IntTy::SIZE_MAX_ALL, t)?,
        at_width
    ))
}

/// The condition under which negating `x` at `t` does not trap: an
/// unsigned `-x` is `0 - x`, exact only for 0 (RFC 0033). `None` for a
/// signed type, whose negation of `MIN` is treated as undefined instead.
pub(crate) fn neg_trap(x: &str, t: IntTy) -> Result<Option<String>, String> {
    if t.signed || crate::fault::active("bv-unsigned-overflow-dropped") {
        return Ok(None);
    }
    Ok(Some(format!("(= {} {})", x, bv_literal(0, t)?)))
}

/// A 64-bit `usize` value as the target computes it: reduced modulo 2^32
/// in the 32-bit world ([`W32`]), where every `usize` input is below
/// 2^32 and so `+ - *` on them wrap exactly like this.
fn wrap32(v: &str) -> String {
    if crate::fault::active("bv-usize-no-wrap32") {
        return v.to_string();
    }
    format!(
        "(ite {} ((_ zero_extend 32) ((_ extract 31 0) {})) {})",
        W32, v, v
    )
}

/// `(and c1 c2 ...)`, `c1` alone, or `true` for none.
pub(crate) fn and_all(conds: &[String]) -> String {
    match conds {
        [] => "true".to_string(),
        [one] => one.clone(),
        many => format!("(and {})", many.join(" ")),
    }
}

/// `(=> (and hyps) body)`, or `body` when there are no hypotheses.
pub(crate) fn implies(hyps: &[String], body: &str) -> String {
    if hyps.is_empty() {
        body.to_string()
    } else {
        format!("(=> {} {})", and_all(hyps), body)
    }
}

/// The bitvector constant `value` at type `t`; an error if it doesn't fit.
pub(crate) fn bv_literal(value: i128, t: IntTy) -> Result<String, String> {
    if value < t.min() || value > t.max() {
        return Err(format!("literal {} does not fit {}", value, t.name()));
    }
    let bits = value.rem_euclid(1i128 << t.bits);
    Ok(format!("(_ bv{} {})", bits, t.bits))
}

/// The rounding mode of every float operation (RFC 0020): to nearest,
/// ties to even, C's default and the only mode fastC code runs in.
fn rounding() -> &'static str {
    if crate::fault::active("fp-round-toward-zero") {
        "RTZ"
    } else {
        "RNE"
    }
}

/// The float with the bits `x` (a bitvector term), as an SMT
/// floating-point term.
pub(crate) fn as_fp(x: &str, t: FloatTy) -> String {
    let (e, sb) = t.smt_widths();
    format!("((_ to_fp {} {}) {})", e, sb, x)
}

/// The bits of a float constant, as an SMT bitvector.
pub(crate) fn bits_literal(bits: u64, t: FloatTy) -> String {
    if t.bits == 32 {
        format!("#x{:08x}", bits as u32)
    } else {
        format!("#x{:016x}", bits)
    }
}

/// The float constant with these bits, as an SMT floating-point term.
pub(crate) fn fp_literal(bits: u64, t: FloatTy) -> String {
    let (e, sb) = t.smt_widths();
    if t.bits == 32 {
        format!("((_ to_fp {} {}) #x{:08x})", e, sb, bits as u32)
    } else {
        format!("((_ to_fp {} {}) #x{:016x})", e, sb, bits)
    }
}

/// The condition under which the float operation `op` with divisor `r`
/// at `t` does not trap in the C fastC emits (RFC 0020), or `None` when it
/// never traps: a `/` outside the IEEE types traps on `0.0` and `-0.0`.
pub(crate) fn float_div_trap(op: ArithOp, r: &str, t: FloatTy) -> Option<String> {
    if op != ArithOp::Div || t.ieee {
        return None;
    }
    // The planted bug: the division is taken never to trap.
    if crate::fault::active("fp-div-zero-dropped") {
        return Some("true".to_string());
    }
    Some(format!("(not (fp.isZero {}))", r))
}

/// The range a float of type `from` must be in for its conversion to the
/// fixed-width integer type `to` to be defined (RFC 0020): `lo < x` (or
/// `lo <= x` when `lo_inclusive`) and `x < hi`, each bound exactly
/// representable in `from`, so the C compares against the same values.
/// C truncates toward zero, so `x` fits when `MIN - 1 < x < MAX + 1`;
/// `MIN - 1` is used when the format holds it, else `MIN` itself (then the
/// next value below `MIN` is at most `MIN - 1`).
pub fn float_to_int_range(from_bits: u32, to: IntTy) -> (f64, bool, f64) {
    let precision = if from_bits == 32 { 24 } else { 53 };
    if !to.signed {
        return (-1.0, false, 2f64.powi(to.bits as i32));
    }
    let hi = 2f64.powi(to.bits as i32 - 1);
    if to.bits <= precision {
        (-hi - 1.0, false, hi)
    } else {
        (-hi, true, hi)
    }
}

/// The condition under which converting the float `x` of type `f` to the
/// integer type `i` does not trap (RFC 0020): the truncated value fits.
/// A NaN fails every comparison, so it traps.
pub(crate) fn float_to_int_trap(x: &str, f: FloatTy, i: IntTy) -> Result<Option<String>, String> {
    if i.size {
        return Err("a float converted to a `usize`".into());
    }
    // The planted bug: every value is taken to fit.
    if crate::fault::active("fp-f2i-range-dropped") {
        return Ok(Some("true".to_string()));
    }
    let (lo, lo_inclusive, hi) = float_to_int_range(f.bits, i);
    let lit = |v: f64| {
        if f.bits == 32 {
            fp_literal(u64::from((v as f32).to_bits()), f)
        } else {
            fp_literal(v.to_bits(), f)
        }
    };
    Ok(Some(format!(
        "(and ({} {} {}) (fp.lt {} {}))",
        if lo_inclusive { "fp.leq" } else { "fp.lt" },
        lit(lo),
        x,
        x,
        lit(hi)
    )))
}

/// SMT sort for a type.
pub(crate) fn sort(t: Ty) -> String {
    match t {
        Ty::Bool => "Bool".to_string(),
        Ty::Int(i) => format!("(_ BitVec {})", i.bits),
        // A float is its bits (RFC 0020); operations read them `to_fp`.
        Ty::Float(f) => format!("(_ BitVec {})", f.bits),
        Ty::Elems(i) => format!("(Array (_ BitVec 64) (_ BitVec {}))", i.bits),
    }
}

/// Render a model value (`#x0000000a`, `#b1010`, `true`) as a JSON
/// literal, reading bitvectors as signed or unsigned per `ty`.
pub(crate) fn model_value(raw: &str, ty: Ty) -> Option<String> {
    match ty {
        // An array is shown through its probed elements (`s[0]`, ...).
        Ty::Elems(_) => None,
        Ty::Bool => matches!(raw, "true" | "false").then(|| raw.to_string()),
        // A float is shown by its value; a NaN or an infinity, which JSON
        // has no number for, as a string (RFC 0020).
        Ty::Float(f) => {
            let bits = match (raw.strip_prefix("#x"), raw.strip_prefix("#b")) {
                (Some(h), _) => u64::from_str_radix(h, 16).ok()?,
                (_, Some(b)) => u64::from_str_radix(b, 2).ok()?,
                _ => return None,
            };
            let v = if f.bits == 32 {
                f64::from(f32::from_bits(bits as u32))
            } else {
                f64::from_bits(bits)
            };
            Some(if v.is_nan() {
                // Its sign and payload too: a NaN's sign is visible.
                let sign = if bits >> (f.bits - 1) & 1 == 1 {
                    "-"
                } else {
                    ""
                };
                format!("\"{}NaN (bits {:#x})\"", sign, bits)
            } else if v.is_infinite() {
                format!("\"{}inf\"", if v < 0.0 { "-" } else { "" })
            } else if f.bits == 32 {
                format!("{:?}", f32::from_bits(bits as u32))
            } else {
                format!("{:?}", v)
            })
        }
        Ty::Int(t) => {
            let bits = match (raw.strip_prefix("#x"), raw.strip_prefix("#b")) {
                (Some(h), _) => u128::from_str_radix(h, 16).ok()?,
                (_, Some(b)) => u128::from_str_radix(b, 2).ok()?,
                _ => return None,
            };
            if t.signed && t.bits < 128 && bits >> (t.bits - 1) & 1 == 1 {
                Some(((bits as i128) - (1i128 << t.bits)).to_string())
            } else {
                Some(bits.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::Var;

    fn var(n: &str, t: IntTy) -> Expr {
        Expr::Var(Var {
            name: n.to_string(),
            ty: Ty::Int(t),
        })
    }

    #[test]
    fn signed_and_unsigned_ops_trap_and_wrapping_ones_do_not() {
        let u32_ = IntTy::new(32, false);
        let mut enc = Encoder::new();
        enc.encode(&Expr::Wrap(
            ArithOp::Add,
            Box::new(var("a", u32_)),
            Box::new(var("b", u32_)),
            u32_,
        ))
        .unwrap();
        assert!(enc.traps.is_empty() && enc.ub.is_empty());
        // Unsigned `+` is checked since 1.6 (RFC 0033).
        enc.encode(&Expr::Arith(
            ArithOp::Add,
            Box::new(var("a", u32_)),
            Box::new(var("b", u32_)),
            u32_,
        ))
        .unwrap();
        assert_eq!(enc.traps, vec!["(bvule a (bvadd a b))".to_string()]);
        enc.traps.clear();
        enc.encode(&Expr::Arith(
            ArithOp::Add,
            Box::new(var("x", IntTy::I32)),
            Box::new(var("y", IntTy::I32)),
            IntTy::I32,
        ))
        .unwrap();
        assert_eq!(enc.traps.len(), 1);
        assert!(enc.ub.is_empty());
    }

    #[test]
    fn signed_negation_is_undefined_not_a_trap() {
        let mut enc = Encoder::new();
        enc.encode(&Expr::Neg(Box::new(var("x", IntTy::I32)), IntTy::I32))
            .unwrap();
        assert!(enc.traps.is_empty());
        assert_eq!(enc.ub, vec!["(distinct x (_ bv2147483648 32))".to_string()]);
    }

    #[test]
    fn short_circuit_guards_only_assumable_trap_facts() {
        let mut enc = Encoder::new();
        let gt = Expr::Cmp(
            CmpOp::Gt,
            Box::new(var("x", IntTy::I32)),
            Box::new(Expr::Int(0, IntTy::I32)),
        );
        let sum = Expr::Cmp(
            CmpOp::Gt,
            Box::new(Expr::Arith(
                ArithOp::Add,
                Box::new(var("x", IntTy::I32)),
                Box::new(Expr::Int(1, IntTy::I32)),
                IntTy::I32,
            )),
            Box::new(Expr::Int(0, IntTy::I32)),
        );
        enc.encode(&Expr::Or(Box::new(gt), Box::new(sum))).unwrap();
        assert_eq!(enc.traps.len(), 1);
        assert!(
            enc.traps[0].starts_with("(=> (not (bvsgt x (_ bv0 32)))"),
            "{}",
            enc.traps[0]
        );
        assert!(enc.traps_all[0].starts_with("(= "), "{}", enc.traps_all[0]);
    }
}
