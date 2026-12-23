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

use crate::vir::{ArithOp, BitOp, CmpOp, Expr, IntTy, Ty};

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
            ..Self::default()
        }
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
            Expr::Cmp(op @ (CmpOp::Eq | CmpOp::Ne), a, b)
                if a.ty() == Ty::Bool
                    && matches!(self.pol, Pol::Pos | Pol::Neg)
                    && self.quants.is_some()
                    && (has_quant(a) || has_quant(b)) =>
            {
                self.bool_eq(*op == CmpOp::Eq, a, b)?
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
            } => self.quant(*all, var, lo, hi, body)?,
        })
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
/// trap in the C fastC emits, or `None` when it never traps: signed
/// `+ - *` overflow (`__builtin_*_overflow`), a zero divisor and signed
/// `MIN / -1` / `MIN % -1`. This is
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
        _ => None,
    })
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

/// SMT sort for a type.
pub(crate) fn sort(t: Ty) -> String {
    match t {
        Ty::Bool => "Bool".to_string(),
        Ty::Int(i) => format!("(_ BitVec {})", i.bits),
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
    fn signed_ops_trap_and_unsigned_ops_wrap() {
        let u32_ = IntTy::new(32, false);
        let mut enc = Encoder::new();
        enc.encode(&Expr::Arith(
            ArithOp::Add,
            Box::new(var("a", u32_)),
            Box::new(var("b", u32_)),
            u32_,
        ))
        .unwrap();
        assert!(enc.traps.is_empty() && enc.ub.is_empty());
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
