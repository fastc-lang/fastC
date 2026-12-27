//! Differential soundness testing (#93): proven obligations must never
//! fail at runtime.
//!
//! A seeded generator writes small fastC programs: functions over every
//! integer width and signedness (`usize` included; a third of them about
//! one of the narrow types C promotes to `int`, #148), with `@requires`
//! ranges, `@ensures`, `if`/`else`, early returns, `&&`/`||` with
//! arithmetic on the right, division and remainder, negation, shifts and
//! bitwise operators, casts, `@assert`, refinement flows, `opt` locals and
//! results with `if let`, `is_some` and `unwrap_or` (#137), calls to
//! functions with preconditions (some written with casts, #169), `Vec`s read and swapped at indices that
//! may be out of range (#197), and counted loops with and without
//! `@invariant`s (some invariants wrong on purpose). For each program:
//!
//! 1. The discharge pass runs with Z3. The program is compiled at **V1**,
//!    where every check stays in the C even when it was proven, and at
//!    **V2**, where proven checks are removed: contract checks, safety
//!    checks (overflow, division, bounds; #63, #88) and entry checks
//!    proven at every call site (#87). Functions whose obligations are all
//!    proven are also built at **V3** (`@verify(V3)`).
//! 2. Each build is compiled with UBSan and run, from one C driver that
//!    forks per input, on boundary and random inputs (biased into the
//!    `@requires` ranges) for each function no other function calls; a
//!    function fastC code calls runs only through its callers.
//! 3. A *soundness bug* is any of:
//!    - a call the generator wrote without exactly one call-site
//!      obligation per callee `@requires` clause (#169: obligations must
//!      never be dropped, only left unproven);
//!    - a V1 check whose obligation was reported proven fails (for a call
//!      site: the callee's `@requires` fails although every call to it
//!      was proven; for a loop invariant: both of its obligations were
//!      proven);
//!    - V1 and V2 (or V3) behave differently on an input (they drop only
//!      proven checks, so a difference means a removed check could have
//!      fired, or its operation hit undefined behaviour);
//!    - UBSan reports undefined behaviour anywhere: safe fastC has none
//!      (#148; every operation is defined or traps, at its type's width,
//!      #149), and in particular none inside a function whose `@ensures`
//!      was proven over its modelled body (the proof covers definedness of
//!      everything on the way to every `return`).
//! 4. Counterexample replay (#14): every `disproved` verdict with a
//!    concrete model is run on the V1 binary, and must not run cleanly.
//!
//! 5. `@panics(never)` mode (#179, `proven_never_panics_functions_never_trap`):
//!    every function is marked `@panics(never)` (in two programs of three
//!    after its other claims are removed), the annotation is dropped where
//!    the claim is not proven until every remaining one is, and each such
//!    function must never trap, fail a contract or hit undefined behaviour
//!    at V1 or V2 on an input within its `@requires`.
//!
//! Failures print the program, its verdicts and the failing input, and
//! the program is saved under `target/soundness-failures/`. Z3 runs with
//! its deterministic resource limit (#141), so a seed reproduces the same
//! verdicts on any machine.
//!
//! The default run is small and deterministic, for CI. Environment:
//!
//! - `FASTC_SOUNDNESS_PROGRAMS`: number of programs (default 6);
//! - `FASTC_SOUNDNESS_SHARD`: zero-based `index/count` of the run;
//! - `FASTC_SOUNDNESS_SEED`: base seed (default fixed); program `i`
//!   uses a seed derived from it and `i`, so it is reproducible alone;
//! - `FASTC_SOUNDNESS_ONLY`: run only this program index;
//! - `FASTC_SOUNDNESS_INPUTS`: inputs per function (default 32);
//! - `FASTC_SOUNDNESS_JOBS`: worker threads (default: available cores);
//! - `FASTC_SOUNDNESS_RLIMIT`: Z3's resource limit per query (default
//!   500,000, far below `fastc`'s, to keep runs fast; the long mode uses
//!   2,000,000);
//! - `FASTC_SOUNDNESS_DUMP`: a directory to write every program, with
//!   its verdicts, to.
//! - `FASTC_FORMAL_EVAL`: the evaluator extracted from the formal
//!   semantics of VIR (`formal/`, #234); `formal_evaluator_agrees_with_vir_eval`
//!   runs only when it is set, and `FASTC_FORMAL_PROGRAMS` sets its
//!   number of programs (default 200).
//! - `FASTC_HOL4_EVAL`: the driver of the HOL4 evaluator (`formal-hol4/`,
//!   #234 M1); `hol4_evaluator_agrees_with_vir_eval` runs only when it is
//!   set, and `FASTC_HOL4_PROGRAMS` sets its number of programs (default
//!   200).
//!
//! `scripts/soundness.sh` runs the long mode. Skips without `z3` or a C
//! compiler; runs without UBSan if the C compiler lacks it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use fastc::P10Config;
use fastc::discharge::{
    ContractObligation, DischargeConfig, DischargeReport, ObligationKind, Status, Tier,
};
use fastc::verify::{VerifyLevel, VerifyPolicy};

#[path = "pancake_support/mod.rs"]
mod pancake_support;

// ---------------------------------------------------------------------
// Randomness
// ---------------------------------------------------------------------

/// splitmix64: small, deterministic, good enough for program shapes.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// True with probability `p` percent.
    fn pct(&mut self, p: u64) -> bool {
        self.next() % 100 < p
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())]
    }
    /// Uniform in `[lo, hi]`.
    fn range(&mut self, lo: i128, hi: i128) -> i128 {
        let span = (hi - lo) as u128 + 1;
        let r = ((self.next() as u128) << 64 | self.next() as u128) % span;
        lo + r as i128
    }
}

// ---------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------

/// A fastC integer type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct It {
    bits: u32,
    signed: bool,
    /// `usize`: 64-bit on the host that runs the test.
    size: bool,
}

const fn it(bits: u32, signed: bool) -> It {
    It {
        bits,
        signed,
        size: false,
    }
}

const I8: It = it(8, true);
const I16: It = it(16, true);
const I32: It = it(32, true);
const I64: It = it(64, true);
const U8: It = it(8, false);
const U16: It = it(16, false);
const U32: It = it(32, false);
const U64: It = it(64, false);
const USIZE: It = It {
    bits: 64,
    signed: false,
    size: true,
};
const ALL: [It; 9] = [I8, I16, I32, I64, U8, U16, U32, U64, USIZE];
/// Types whose arithmetic VIR models today (`u8` / `u16` since #149).
const STRICT: [It; 8] = [I8, I16, I32, I64, U8, U16, U32, U64];
/// The types C promotes to `int` (#148, #149). A third of the functions
/// are mostly about one of them.
const NARROW: [It; 4] = [I8, I16, U8, U16];

/// Does VIR model `cast(to, <from>)`? (Conversions to unsigned types, and
/// to signed types that hold every value of the source.)
fn cast_modelled(from: It, to: It) -> bool {
    !to.signed
        || (!from.size
            && (to.bits > from.bits || (to.signed == from.signed && to.bits >= from.bits)))
}

impl It {
    fn name(self) -> String {
        if self.size {
            "usize".into()
        } else {
            format!("{}{}", if self.signed { "i" } else { "u" }, self.bits)
        }
    }
    fn c_name(self) -> String {
        if self.size {
            "size_t".into()
        } else {
            format!("{}int{}_t", if self.signed { "" } else { "u" }, self.bits)
        }
    }
    fn lo(self) -> i128 {
        if self.signed {
            -(1i128 << (self.bits - 1))
        } else {
            0
        }
    }
    fn hi(self) -> i128 {
        if self.signed {
            (1i128 << (self.bits - 1)) - 1
        } else {
            (1i128 << self.bits) - 1
        }
    }
    fn fit(self, v: i128) -> i128 {
        v.clamp(self.lo(), self.hi())
    }
    /// Interesting values of this type.
    fn boundary(self) -> Vec<i128> {
        let mut v = vec![0, 1, 2, 3, 7, 10, 100, self.hi(), self.hi() - 1];
        if self.signed {
            v.extend([-1, -2, -3, -10, -100, self.lo(), self.lo() + 1]);
        }
        if self.bits > 8 {
            v.extend([127, 128, 255, 256]);
        }
        if self.bits > 16 {
            v.extend([65535, 65536]);
        }
        if self.bits > 32 {
            v.extend([i32::MAX as i128, i32::MAX as i128 + 1, u32::MAX as i128]);
            if self.signed {
                v.push(i32::MIN as i128);
            }
        }
        v.retain(|x| *x >= self.lo() && *x <= self.hi());
        v.sort();
        v.dedup();
        v
    }
}

// ---------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------

/// The longest slice an input passes (#155): the driver allocates it.
const MAX_SLICE: i128 = 12;

/// A slice argument is `len + SLICE_PATTERN * pattern`: its length, and
/// how the driver fills its elements (RFC 0012). Patterns below
/// [`ROWS`] are formulas ([`element`]); `ROWS + j` is row `j` of the
/// explicit elements a replayed counterexample gives.
const SLICE_PATTERN: i128 = 1000;
/// The element formulas.
const PATTERNS: i128 = 5;
/// The first pattern that names an explicit row.
const ROWS: i128 = 100;

/// Element `k` of a slice filled by `pattern` (below [`PATTERNS`]): small
/// values every element type holds, sorted or not, equal or distinct.
fn element(pattern: i128, k: i128, n: i128) -> i128 {
    match pattern {
        1 => 0,
        2 => 5,
        3 => n - k,
        4 => (k * k * 13 + 5) % 17,
        _ => k * 7 + 3,
    }
}

/// The length and elements of the slice argument `a` of element type `t`.
fn slice_arg(a: i128, t: It, rows: &[Vec<i128>]) -> (i128, Vec<i128>) {
    let (n, pattern) = (a % SLICE_PATTERN, a / SLICE_PATTERN);
    let elems = (0..n)
        .map(|k| {
            let v = if pattern >= ROWS {
                rows.get((pattern - ROWS) as usize)
                    .and_then(|r| r.get(k as usize))
                    .copied()
                    .unwrap_or(0)
            } else {
                element(pattern, k, n)
            };
            // As the C's conversion to the element type.
            let m = 1i128 << t.bits;
            let w = v.rem_euclid(m);
            if t.signed && w > t.hi() { w - m } else { w }
        })
        .collect();
    (n, elems)
}

/// A generated function, as the driver and the checker see it.
#[derive(Debug, Clone)]
struct FnInfo {
    name: String,
    /// Each parameter: its name and type, or for a slice (#155) its
    /// element type (see `slices`).
    params: Vec<(String, It)>,
    /// Is parameter `i` a `slice(T)`? Its input is then its length, and
    /// the driver builds a buffer of that many elements.
    slices: Vec<bool>,
    /// What `@requires` bounds each parameter to, for input generation.
    ranges: Vec<(i128, i128)>,
    ret: Option<It>,
    /// Does it return `opt(ret)` rather than `ret`? (#137)
    ret_opt: bool,
    /// Does the C driver call it directly? Not if fastC code calls it: a
    /// direct C call bypasses the checks a caller's proofs stand for
    /// (refined parameters, entry checks removed by call-site proofs).
    callable: bool,
    /// Calls it makes, per callee.
    calls: BTreeMap<String, usize>,
    /// Number of `@requires` clauses.
    requires: usize,
    /// Source lines `[first, last]` (1-based) of the whole declaration.
    lines: (usize, usize),
}

/// One generated program.
struct Program {
    src: String,
    fns: Vec<FnInfo>,
}

/// Constants for literals a body can't write directly.
#[derive(Default)]
struct Consts {
    names: BTreeMap<(It, i128), String>,
}

impl Consts {
    fn get(&mut self, t: It, v: i128) -> String {
        let n = self.names.len();
        self.names
            .entry((t, v))
            .or_insert_with(|| format!("K{}_{}", n, t.name().to_uppercase()))
            .clone()
    }
    fn decls(&self) -> String {
        let mut s = String::new();
        for ((t, v), name) in &self.names {
            let _ = writeln!(s, "const {}: {} = {};", name, t.name(), v);
        }
        s
    }
}

/// A variable in scope.
#[derive(Debug, Clone)]
struct V {
    name: String,
    ty: It,
    /// Loop counters and refined locals are never reassigned.
    frozen: bool,
}

struct FnGen<'a> {
    r: &'a mut Rng,
    /// The choices about quantifiers (RFC 0012), from a stream of their
    /// own: adding them left every other choice of a seed as it was.
    q: &'a mut Rng,
    consts: &'a mut Consts,
    /// Scopes of visible variables.
    scopes: Vec<Vec<V>>,
    /// Facts known at this point (`@requires`, branch conditions), as
    /// source, for assertion candidates.
    facts: Vec<(String, usize)>,
    /// `opt` locals in scope (#137): name, payload type, scope depth.
    opts: Vec<(String, It, usize)>,
    /// Slices in scope (#155): name, element type, scope depth, and
    /// whether it may be reassigned (a local, not a parameter).
    slices: Vec<(String, It, usize, bool)>,
    /// Does the function return `opt(ret)`?
    ret_opt: bool,
    /// Main type of the function.
    main: It,
    ret: Option<It>,
    callees: &'a [FnInfo],
    calls: BTreeMap<String, usize>,
    /// Refined aliases over each type: name, predicate over `self`.
    refined: &'a [(String, It)],
    next_name: usize,
    out: String,
    /// Stay inside what VIR models today (so most obligations reach the
    /// tiers), rather than exercising the refusals too.
    strict: bool,
}

/// `lit` (the clause literal for `v` of type `t`), sometimes written as an
/// explicit `cast(t, v)`, as the skill and guides do (#169: a cast in a
/// callee's `@requires` used to drop its call-site obligations).
fn cast_lit(r: &mut Rng, t: It, v: i128, lit: String) -> String {
    let fits32 = v > i32::MIN as i128 && v <= i32::MAX as i128;
    if fits32 && r.pct(40) {
        if v < 0 {
            format!("cast({}, (-{}))", t.name(), -v)
        } else {
            format!("cast({}, {})", t.name(), v)
        }
    } else {
        lit
    }
}

/// An integer literal of type `t` as a contract clause writes it: an
/// unsuffixed literal takes the type of the operand it meets.
fn clit(consts: &mut Consts, r: &mut Rng, t: It, v: i128) -> String {
    if v.abs() > (1i128 << 62) || r.pct(10) {
        consts.get(t, v)
    } else {
        v.to_string()
    }
}

impl FnGen<'_> {
    fn fresh(&mut self, prefix: &str) -> String {
        self.next_name += 1;
        format!("{}{}", prefix, self.next_name)
    }

    /// Record a fact that holds until the current scope ends.
    fn fact(&mut self, f: String) {
        self.facts.push((f, self.scopes.len()));
    }

    /// End the innermost scope, forgetting what was learnt inside it.
    fn leave(&mut self) {
        self.scopes.pop();
        let depth = self.scopes.len();
        self.facts.retain(|(_, d)| *d <= depth);
        self.opts.retain(|(_, _, d)| *d <= depth);
        self.slices.retain(|(_, _, d, _)| *d <= depth);
    }

    fn vars(&self) -> Vec<V> {
        self.scopes.iter().flatten().cloned().collect()
    }

    fn vars_of(&self, t: It) -> Vec<V> {
        self.vars().into_iter().filter(|v| v.ty == t).collect()
    }

    fn line(&mut self, indent: usize, s: &str) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    /// A value of type `t`, mostly small.
    fn value(&mut self, t: It) -> i128 {
        if self.r.pct(25) {
            self.r.pick(&t.boundary())
        } else {
            t.fit(self.r.range(-12, 12))
        }
    }

    /// An integer literal of type `t` in a body (where an unsuffixed
    /// literal is `i32`).
    fn lit(&mut self, t: It, v: i128) -> String {
        let fits32 = v > i32::MIN as i128 && v <= i32::MAX as i128;
        let neg = |v: i128| {
            if v < 0 {
                format!("(-{})", -v)
            } else {
                v.to_string()
            }
        };
        let narrow_signed = t.signed && t.bits < 32;
        if t == I32 && fits32 && !self.r.pct(10) {
            neg(v)
        } else if fits32 && self.r.pct(60) && !(self.strict && narrow_signed) {
            format!("cast({}, {})", t.name(), neg(v))
        } else {
            self.consts.get(t, v)
        }
    }

    /// A slice in scope: name and element type.
    fn some_slice(&mut self) -> Option<(String, It)> {
        if self.slices.is_empty() {
            return None;
        }
        let (n, t, _, _) = self.slices[self.r.below(self.slices.len())].clone();
        Some((n, t))
    }

    /// A slice in scope with elements of type `t`.
    fn slice_of(&mut self, t: It) -> Option<String> {
        let ss: Vec<String> = self
            .slices
            .iter()
            .filter(|(_, u, _, _)| *u == t)
            .map(|(n, ..)| n.clone())
            .collect();
        (!ss.is_empty()).then(|| ss[self.r.below(ss.len())].clone())
    }

    /// An index into `s`: a `usize` variable, a literal, the last
    /// element, or a converted expression (often out of range: a trap).
    fn index(&mut self, s: &str) -> String {
        let vs = self.vars_of(USIZE);
        match self.r.below(8) {
            0..=2 if !vs.is_empty() => vs[self.r.below(vs.len())].name.clone(),
            0..=3 => {
                let k = self.r.range(0, 4);
                self.lit(USIZE, k)
            }
            4 => {
                let one = self.lit(USIZE, 1);
                format!("({}.len - {})", s, one)
            }
            _ => {
                let u = self.cast_source(USIZE);
                let e = self.expr(u, 0);
                if u == USIZE {
                    e
                } else {
                    format!("cast(usize, {})", e)
                }
            }
        }
    }

    /// A body expression of type `t`.
    fn expr(&mut self, t: It, depth: u32) -> String {
        let vars = self.vars_of(t);
        // A slice's length (#155), or an element.
        if t == USIZE && !self.slices.is_empty() && self.r.pct(30) {
            let (s, _) = self.some_slice().expect("a slice");
            return format!("{}.len", s);
        }
        if depth > 0
            && self.r.pct(6)
            && let Some(s) = self.slice_of(t)
        {
            let i = self.index(&s);
            return format!("at({}, {})", s, i);
        }
        if depth == 0 || self.r.pct(35) {
            let roll = self.r.below(100);
            if roll < 55 && !vars.is_empty() {
                return vars[self.r.below(vars.len())].name.clone();
            }
            if roll < 70 {
                // A variable of another type, converted.
                let strict = self.strict;
                let others: Vec<V> = self
                    .vars()
                    .into_iter()
                    .filter(|v| v.ty != t && (!strict || cast_modelled(v.ty, t)))
                    .collect();
                if !others.is_empty() {
                    let o = &others[self.r.below(others.len())];
                    return format!("cast({}, {})", t.name(), o.name);
                }
            }
            let v = self.value(t);
            return self.lit(t, v);
        }
        // Strict functions stay inside what VIR models: no `usize`
        // arithmetic. Shifts and bitwise operators are modelled since 1.4
        // (#163).
        let no_arith = self.strict && !STRICT.contains(&t);
        let roll = match self.r.below(110) {
            r if no_arith && r < 77 => 90,
            r => r,
        };
        match roll {
            0..=19 => format!(
                "({} + {})",
                self.expr(t, depth - 1),
                self.expr(t, depth - 1)
            ),
            20..=37 => format!(
                "({} - {})",
                self.expr(t, depth - 1),
                self.expr(t, depth - 1)
            ),
            38..=51 => format!(
                "({} * {})",
                self.expr(t, depth - 1),
                self.expr(t, depth - 1)
            ),
            52..=61 => format!(
                "({} / {})",
                self.expr(t, depth - 1),
                self.expr(t, depth - 1)
            ),
            62..=69 => format!(
                "({} % {})",
                self.expr(t, depth - 1),
                self.expr(t, depth - 1)
            ),
            // Unsigned negation wraps (`usize` negation isn't modelled).
            70..=76 if !(self.strict && t.size) => {
                let a = self.expr(t, depth - 1);
                if a.starts_with('(') || a.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    format!("(-{})", a)
                } else {
                    format!("(-({}))", a)
                }
            }
            77..=86 => {
                let u = self.cast_source(t);
                let inner = self.expr(u, depth - 1);
                format!("cast({}, {})", t.name(), inner)
            }
            // Bitwise operators and shifts (#163). A shift count is mostly
            // in range: a literal, or masked to the width; sometimes just
            // past the width, or anything (a trap).
            100..=103 => {
                let op = self.r.pick(&["<<", ">>"]);
                let n = self.r.range(0, t.bits as i128 + 1);
                let count = match self.r.below(20) {
                    0..=10 => self.lit(t, n.min(t.bits as i128 - 1)),
                    11..=13 => self.lit(t, n),
                    // `usize` is 32 bits wide on wasm32.
                    14..=17 => {
                        let w = if t.size { 32 } else { t.bits as i128 };
                        let mask = self.lit(t, w - 1);
                        format!("({} & {})", self.expr(t, depth - 1), mask)
                    }
                    _ => self.expr(t, depth - 1),
                };
                format!("({} {} {})", self.expr(t, depth - 1), op, count)
            }
            104..=107 => {
                let op = self.r.pick(&["&", "|", "^"]);
                format!(
                    "({} {} {})",
                    self.expr(t, depth - 1),
                    op,
                    self.expr(t, depth - 1)
                )
            }
            108..=109 => format!("(~{})", self.expr(t, depth - 1)),
            _ => self.expr(t, depth - 1),
        }
    }

    /// A type to convert to `t` from (`t` itself if nothing else fits).
    fn cast_source(&mut self, t: It) -> It {
        for _ in 0..32 {
            let u = self.r.pick(&ALL);
            if !self.strict || (STRICT.contains(&u) && cast_modelled(u, t)) {
                return u;
            }
        }
        t
    }

    /// A type to convert `t` to (`t` itself if nothing else fits).
    fn cast_target(&mut self, t: It) -> It {
        for _ in 0..32 {
            let u = self.r.pick(&ALL);
            if !self.strict || (STRICT.contains(&u) && cast_modelled(t, u)) {
                return u;
            }
        }
        t
    }

    /// A comparison of type-`t` expressions.
    fn cmp(&mut self, t: It, depth: u32) -> String {
        let op = self.r.pick(&["<", "<=", ">", ">=", "==", "!="]);
        let l = self.expr(t, depth);
        let rhs = if self.r.pct(50) {
            let v = self.value(t);
            self.lit(t, v)
        } else {
            self.expr(t, depth)
        };
        format!("({} {} {})", l, op, rhs)
    }

    /// A type with variables in scope, preferring the main type.
    fn some_type(&mut self) -> It {
        if self.r.pct(70) || self.vars_of(self.main).is_empty() {
            let strict = self.strict;
            let vs: Vec<V> = self
                .vars()
                .into_iter()
                .filter(|v| !strict || STRICT.contains(&v.ty))
                .collect();
            if self.r.pct(70) && !self.vars_of(self.main).is_empty() {
                return self.main;
            }
            if !vs.is_empty() {
                return vs[self.r.below(vs.len())].ty;
            }
        }
        self.main
    }

    /// A boolean condition.
    fn cond(&mut self, depth: u32) -> String {
        let t = self.some_type();
        match self.r.below(100) {
            0..=54 => self.cmp(t, 1),
            55..=64 => format!("(!{})", self.cmp(t, 1)),
            65..=74 => {
                // A guarded division: the right side runs only when the
                // left allows it.
                let vs = self.vars_of(t);
                if vs.is_empty() || (self.strict && !STRICT.contains(&t)) {
                    return self.cmp(t, 1);
                }
                let d = vs[self.r.below(vs.len())].name.clone();
                let n = self.expr(t, 1);
                let zero = self.lit(t, 0);
                let op = self.r.pick(&["/", "%"]);
                let c = self.value(t);
                let c = self.lit(t, c);
                let rel = self.r.pick(&[">", "<", "==", "!=", ">="]);
                if self.r.pct(50) {
                    format!(
                        "(({} != {}) && (({} {} {}) {} {}))",
                        d, zero, n, op, d, rel, c
                    )
                } else {
                    format!(
                        "(({} == {}) || (({} {} {}) {} {}))",
                        d, zero, n, op, d, rel, c
                    )
                }
            }
            75..=87 if depth > 0 => {
                format!("({} && {})", self.cond(depth - 1), self.cond(depth - 1))
            }
            _ if depth > 0 => format!("({} || {})", self.cond(depth - 1), self.cond(depth - 1)),
            _ => self.cmp(t, 1),
        }
    }

    /// A candidate `@assert`: a known fact, perturbed, or an arithmetic
    /// identity that is true, false only at the edges, or false.
    fn assertion(&mut self) -> String {
        let roll = self.r.below(100);
        if roll < 40 && !self.facts.is_empty() {
            let f = self.facts[self.r.below(self.facts.len())].0.clone();
            return if self.r.pct(50) { f } else { self.perturb(&f) };
        }
        let vs = self.vars();
        if roll < 75 && !vs.is_empty() {
            let v = vs[self.r.below(vs.len())].clone();
            let (n, t) = (v.name.clone(), v.ty);
            let k = |g: &mut Self, x: i128| g.lit(t, x);
            let two = k(self, 2);
            let three = k(self, 3);
            let one = k(self, 1);
            let zero = k(self, 0);
            let min = k(self, t.lo());
            let max = k(self, t.hi());
            if self.strict && !STRICT.contains(&t) {
                return format!("({} != {})", n, max);
            }
            let u = self.cast_target(t);
            let back = cast_modelled(u, t) || !self.strict;
            return match self.r.below(12) {
                0 => format!("((({} / {}) * {}) <= {})", n, two, two, n),
                1 => format!("(({} % {}) < {})", n, three, three),
                2 => format!("(({} + {}) > {})", n, one, n),
                3 if back => format!("(cast({}, cast({}, {})) == {})", t.name(), u.name(), n, n),
                4 => format!("(({} - {}) == {})", n, n, zero),
                5 => format!("(({} >= {}) && ({} <= {}))", n, min, n, max),
                6 => format!("(({} * {}) >= {})", n, n, zero),
                7 => format!("(({} - {}) < {})", n, one, n),
                8 => format!("(({} / {}) <= {})", n, two, n),
                9 if t.signed => format!("(({} % {}) > (-{}))", n, three, three),
                10 => format!("(cast({}, {}) >= {})", u.name(), n, self.lit(u, 0)),
                _ => format!("({} != {})", n, max),
            };
        }
        self.cond(1)
    }

    /// Nudge a fact: shift a trailing literal by one, or flip a strict
    /// comparison.
    fn perturb(&mut self, f: &str) -> String {
        let swaps = [
            (" >= ", " > "),
            (" > ", " >= "),
            (" <= ", " < "),
            (" < ", " <= "),
        ];
        let (a, b) = self.r.pick(&swaps);
        if f.contains(a) {
            return f.replacen(a, b, 1);
        }
        format!("(!{})", f)
    }

    /// Lines of a block. `depth` limits nesting.
    fn block(&mut self, indent: usize, depth: u32, n: usize, in_loop: bool) {
        for _ in 0..n {
            self.stmt(indent, depth, in_loop);
        }
    }

    fn stmt(&mut self, indent: usize, depth: u32, in_loop: bool) {
        if !self.slices.is_empty() && self.r.pct(16) {
            self.slice_stmt(indent, depth, in_loop);
            return;
        }
        let roll = self.r.below(100);
        match roll {
            0..=24 => {
                let t = self.some_type();
                let e = self.expr(t, 2);
                let name = self.fresh("t");
                self.line(indent, &format!("let {}: {} = {};", name, t.name(), e));
                if !e.contains('/') && !e.contains('%') && e.len() < 40 {
                    self.fact(format!("({} == {})", name, e));
                }
                self.scopes.last_mut().unwrap().push(V {
                    name,
                    ty: t,
                    frozen: false,
                });
            }
            25..=36 => {
                let vs: Vec<V> = self.vars().into_iter().filter(|v| !v.frozen).collect();
                if vs.is_empty() {
                    return;
                }
                let v = vs[self.r.below(vs.len())].clone();
                let e = self.expr(v.ty, 2);
                self.line(indent, &format!("{} = {};", v.name, e));
                // Facts about the old value no longer hold.
                self.facts.retain(|(f, _)| !f.contains(&v.name));
            }
            37..=54 if depth > 0 => {
                let c = self.cond(1);
                self.line(indent, &format!("if {} {{", wrap(&c)));
                self.scopes.push(Vec::new());
                self.fact(c.clone());
                let n = 1 + self.r.below(3);
                self.block(indent + 1, depth - 1, n, in_loop);
                self.maybe_exit(indent + 1, in_loop);
                self.leave();
                if self.r.pct(50) {
                    self.line(indent, "} else {");
                    self.scopes.push(Vec::new());
                    self.fact(format!("(!{})", c));
                    let n = 1 + self.r.below(2);
                    self.block(indent + 1, depth - 1, n, in_loop);
                    self.maybe_exit(indent + 1, in_loop);
                    self.leave();
                }
                self.line(indent, "}");
            }
            55..=72 => {
                let a = self.assertion();
                self.line(indent, &format!("@assert({});", strip(&a)));
                self.fact(a);
            }
            73..=84 if !self.callees.is_empty() => self.call(indent),
            85..=91 => {
                let pick: Vec<(String, It)> = self
                    .refined
                    .iter()
                    .filter(|(_, t)| {
                        !self.vars_of(*t).is_empty() && (!self.strict || STRICT.contains(t))
                    })
                    .cloned()
                    .collect();
                if pick.is_empty() {
                    return;
                }
                let (alias, t) = pick[self.r.below(pick.len())].clone();
                let e = self.expr(t, 1);
                let name = self.fresh("r");
                self.line(indent, &format!("let {}: {} = {};", name, alias, e));
                self.scopes.last_mut().unwrap().push(V {
                    name,
                    ty: t,
                    frozen: true,
                });
            }
            92..=95 => self.opt_stmt(indent, depth),
            _ if depth > 1 && !in_loop => self.lp(indent),
            _ if !self.strict && self.r.pct(50) => self.vec_stmt(indent),
            _ => {
                let t = self.some_type();
                let e = self.expr(t, 2);
                self.line(indent, &format!("discard({});", e));
            }
        }
    }

    /// Slices (#155): a guarded read or store (sometimes guarded wrongly),
    /// a loop over a slice, a local copy or byte literal, a reassignment,
    /// or an `@assert` about a length.
    fn slice_stmt(&mut self, indent: usize, depth: u32, in_loop: bool) {
        if !in_loop && depth > 1 && self.q.pct(25) {
            self.quant_stmt(indent);
        }
        let (sname, et) = self.some_slice().expect("a slice");
        match self.r.below(10) {
            // `if (i < s.len) { let e = at(s, i); }`, or a store.
            0..=4 => {
                let i = self.index(&sname);
                let guard = match self.r.below(10) {
                    0 => format!("({} <= {}.len)", i, sname),
                    1 => {
                        let (other, _) = self.some_slice().expect("a slice");
                        format!("({} < {}.len)", i, other)
                    }
                    _ => format!("({} < {}.len)", i, sname),
                };
                self.line(indent, &format!("if {} {{", guard));
                self.scopes.push(Vec::new());
                self.fact(guard.clone());
                if self.r.pct(60) {
                    let name = self.fresh("e");
                    self.line(
                        indent + 1,
                        &format!("let {}: {} = at({}, {});", name, et.name(), sname, i),
                    );
                    self.scopes.last_mut().unwrap().push(V {
                        name,
                        ty: et,
                        frozen: false,
                    });
                } else {
                    let v = self.expr(et, 1);
                    self.line(indent + 1, &format!("at({}, {}) = {};", sname, i, v));
                }
                if depth > 0 && self.r.pct(40) {
                    self.stmt(indent + 1, depth - 1, in_loop);
                }
                self.leave();
                self.line(indent, "}");
            }
            // Sum a slice in a loop.
            5 if !in_loop && depth > 1 => {
                let k = self.fresh("k");
                let acc = self.fresh("a");
                let zero = self.lit(I64, 0);
                self.line(indent, &format!("let {}: i64 = {};", acc, zero));
                let start = self.lit(USIZE, 0);
                let one = self.lit(USIZE, 1);
                self.line(
                    indent,
                    &format!(
                        "for (let {k}: usize = {start}; {k} < {s}.len; {k} = {k} + {one}) {{",
                        k = k,
                        start = start,
                        s = sname,
                        one = one
                    ),
                );
                self.line(
                    indent + 1,
                    &format!("{} = {} + cast(i64, at({}, {}));", acc, acc, sname, k),
                );
                self.line(indent, "}");
                self.scopes.last_mut().unwrap().push(V {
                    name: acc,
                    ty: I64,
                    frozen: false,
                });
            }
            // A local slice: a copy, or a byte literal.
            6 | 7 => {
                // (`u8`, `u16`, ... are type names.)
                let name = self.fresh("sl");
                if et == U8 && self.r.pct(50) {
                    let n = self.r.below(7);
                    let text: String = (0..n).map(|j| (b'a' + j as u8) as char).collect();
                    self.line(
                        indent,
                        &format!("let {}: slice(u8) = bytes(\"{}\");", name, text),
                    );
                    let d = self.scopes.len();
                    self.slices.push((name, U8, d, true));
                } else {
                    self.line(
                        indent,
                        &format!("let {}: slice({}) = {};", name, et.name(), sname),
                    );
                    let d = self.scopes.len();
                    self.slices.push((name, et, d, true));
                }
            }
            // Reassign a local slice: what was known about it is gone.
            8 => {
                let locals: Vec<(String, It)> = self
                    .slices
                    .iter()
                    .filter(|(_, _, _, local)| *local)
                    .map(|(n, t, _, _)| (n.clone(), *t))
                    .collect();
                if locals.is_empty() {
                    return;
                }
                let (u, ut) = locals[self.r.below(locals.len())].clone();
                let Some(src) = self.slice_of(ut) else {
                    return;
                };
                self.line(indent, &format!("{} = {};", u, src));
                self.facts.retain(|(f, _)| !f.contains(&u));
            }
            _ => {
                let i = self.index(&sname);
                let a = match self.r.below(3) {
                    0 => format!("{} < {}.len", i, sname),
                    1 => {
                        let k = self.r.range(0, 3);
                        format!("{}.len >= {}", sname, clit(self.consts, self.r, USIZE, k))
                    }
                    _ => format!("{}.len >= {}", sname, i),
                };
                self.line(indent, &format!("@assert({});", a));
                self.fact(format!("({})", a));
            }
        }
    }

    /// Sometimes end a branch: `return`, `break` or `continue`.
    /// Quantifiers (RFC 0012): a loop that fills a slice, with the
    /// `@invariant`s that prove it (sometimes wrong on purpose) and an
    /// `@assert` of the result; or a quantified `@assert` about a slice
    /// or a range of integers. Every choice comes from `self.q`.
    fn quant_stmt(&mut self, indent: usize) {
        let k = self.q.below(self.slices.len());
        let (s, et, _, _) = self.slices[k].clone();
        let j = self.fresh("j");
        let v = self.q.range(0, 9);
        match self.q.below(6) {
            0 | 1 => {
                let i = self.fresh("q");
                let (zero, one) = ("cast(usize, 0)", "cast(usize, 1)");
                self.line(indent, &format!("let {}: usize = {};", i, zero));
                let bound = if self.q.pct(10) {
                    format!("{} < {}.len", i, s)
                } else {
                    format!("{} <= {}.len", i, s)
                };
                self.line(indent, &format!("@invariant({})", bound));
                let (hi, w) = match self.q.below(10) {
                    0 => (format!("({} + {})", i, one), v),
                    1 => (i.clone(), (v + 1) % 10),
                    _ => (i.clone(), v),
                };
                self.line(
                    indent,
                    &format!(
                        "@invariant(forall({} in 0..{}, at({}, {}) == {}))",
                        j, hi, s, j, w
                    ),
                );
                self.line(indent, &format!("while ({} < {}.len) {{", i, s));
                self.line(
                    indent + 1,
                    &format!("at({}, {}) = cast({}, {});", s, i, et.name(), v),
                );
                self.line(indent + 1, &format!("{} = {} + {};", i, i, one));
                self.line(indent, "}");
                if self.q.pct(60) {
                    let j2 = self.fresh("j");
                    let w = if self.q.pct(10) { (v + 1) % 10 } else { v };
                    self.line(
                        indent,
                        &format!(
                            "@assert(forall({} in 0..{}.len, at({}, {}) == {}));",
                            j2, s, s, j2, w
                        ),
                    );
                }
            }
            2 => {
                let hi = if self.q.pct(15) {
                    format!("({}.len + 1)", s)
                } else {
                    format!("{}.len", s)
                };
                self.line(
                    indent,
                    &format!(
                        "@assert(forall({} in 0..{}, at({}, {}) == at({}, {})));",
                        j, hi, s, j, s, j
                    ),
                );
            }
            3 => self.line(
                indent,
                &format!(
                    "@assert(({}.len == 0) || exists({} in 0..{}.len, at({}, {}) == at({}, 0)));",
                    s, j, s, s, j, s
                ),
            ),
            4 => {
                let (q, op) = if self.q.pct(50) {
                    ("forall", ">=")
                } else {
                    ("exists", "==")
                };
                self.line(
                    indent,
                    &format!(
                        "@assert({}({} in 0..{}.len, at({}, {}) {} {}));",
                        q, j, s, s, j, op, v
                    ),
                );
            }
            _ => {
                let n = self.q.range(0, 6);
                let m = if self.q.pct(15) { n - 1 } else { n };
                self.line(
                    indent,
                    &format!(
                        "@assert(forall({} in 0..{}, ({} * {}) < {}));",
                        j,
                        n,
                        j,
                        j,
                        m.max(0) * m.max(0)
                    ),
                );
            }
        }
    }

    fn maybe_exit(&mut self, indent: usize, in_loop: bool) {
        if in_loop {
            // `continue` would skip the counter's increment; never emitted.
            if self.r.pct(20) {
                self.line(indent, "break;");
            }
            return;
        }
        if self.r.pct(30) {
            self.ret(indent);
        }
    }

    fn ret(&mut self, indent: usize) {
        match self.ret {
            Some(t) if self.ret_opt => {
                let e = match self.r.below(3) {
                    0 => format!("none({})", t.name()),
                    1 if !self.visible_opts(t).is_empty() => {
                        let os = self.visible_opts(t);
                        os[self.r.below(os.len())].clone()
                    }
                    _ => format!("some({})", self.expr(t, 2)),
                };
                self.line(indent, &format!("return {};", e));
            }
            Some(t) => {
                let e = self.expr(t, 2);
                self.line(indent, &format!("return {};", e));
            }
            None => self.line(indent, "return;"),
        }
    }

    /// The `opt` locals of payload type `t` in scope.
    fn visible_opts(&self, t: It) -> Vec<String> {
        self.opts
            .iter()
            .filter(|(_, u, _)| *u == t)
            .map(|(n, _, _)| n.clone())
            .collect()
    }

    fn add_opt(&mut self, name: String, t: It) {
        self.opts.push((name, t, self.scopes.len()));
    }

    /// `opt` and `if let` (#137): a local made with `some` / `none`, an
    /// `if let some(v) = o` that uses the payload, `unwrap_or`, or an
    /// `@assert` about the variant.
    fn opt_stmt(&mut self, indent: usize, depth: u32) {
        let roll = self.r.below(5);
        if self.opts.is_empty() || roll == 0 {
            let t = self.some_type();
            let name = self.fresh("o");
            let (init, fact) = if self.r.pct(70) {
                (format!("some({})", self.expr(t, 1)), "is_some")
            } else {
                (format!("none({})", t.name()), "is_none")
            };
            self.line(
                indent,
                &format!("let {}: opt({}) = {};", name, t.name(), init),
            );
            self.fact(format!("{}({})", fact, name));
            self.add_opt(name, t);
            return;
        }
        let (o, t, _) = self.opts[self.r.below(self.opts.len())].clone();
        match roll {
            1 if depth > 0 => {
                let v = self.fresh("v");
                self.line(indent, &format!("if let some({}) = {} {{", v, o));
                self.scopes.push(vec![V {
                    name: v.clone(),
                    ty: t,
                    frozen: true,
                }]);
                self.fact(format!("is_some({})", o));
                let n = 1 + self.r.below(2);
                self.block(indent + 1, depth - 1, n, false);
                self.leave();
                if self.r.pct(50) {
                    self.line(indent, "} else {");
                    self.scopes.push(Vec::new());
                    self.fact(format!("is_none({})", o));
                    let a = self.assertion();
                    self.line(indent + 1, &format!("@assert({});", strip(&a)));
                    self.leave();
                }
                self.line(indent, "}");
            }
            2 => {
                let name = self.fresh("t");
                let d = self.value(t);
                let d = self.lit(t, d);
                self.line(
                    indent,
                    &format!("let {}: {} = unwrap_or({}, {});", name, t.name(), o, d),
                );
                self.scopes.last_mut().unwrap().push(V {
                    name,
                    ty: t,
                    frozen: false,
                });
            }
            3 => {
                // Reassign it: what was known about its variant is gone.
                let e = if self.r.pct(50) {
                    format!("some({})", self.expr(t, 1))
                } else {
                    format!("none({})", t.name())
                };
                self.line(indent, &format!("{} = {};", o, e));
                self.facts.retain(|(f, _)| !f.contains(&o));
            }
            _ => {
                let a = match self.r.below(4) {
                    0 => format!("is_some({})", o),
                    1 => format!("is_none({})", o),
                    2 => format!("(!is_none({}))", o),
                    _ => format!("(is_some({}) || is_none({}))", o, o),
                };
                self.line(indent, &format!("@assert({});", strip(&a)));
                self.fact(a);
            }
        }
    }

    /// A `Vec` (#197): push a few elements, then `vec::get` and
    /// sometimes `vec::swap` at an index that may be out of range, so the
    /// prelude's `@requires(i < len)` must trap (in V1 and V2 alike)
    /// rather than read or write past the buffer. Taking an address puts
    /// the body outside what VIR models, so only in non-strict functions.
    fn vec_stmt(&mut self, indent: usize) {
        let t = self.some_type();
        let v = self.fresh("w");
        let seed = self.lit(t, 0);
        self.line(
            indent,
            &format!("let {}: Vec[{}] = vec::new({});", v, t.name(), seed),
        );
        let pushes = self.r.below(4);
        for _ in 0..pushes {
            let e = self.expr(t, 1);
            self.line(indent, &format!("vec::push(addrm({}), {});", v, e));
        }
        let index = |g: &mut Self| {
            if g.r.pct(60) {
                // In range, or one past the end.
                let i = g.r.range(0, pushes as i128);
                format!("cast(usize, {})", i)
            } else {
                let it = g.some_type();
                format!("cast(usize, {})", g.expr(it, 1))
            }
        };
        if self.r.pct(30) {
            let (i, j) = (index(self), index(self));
            self.line(indent, &format!("vec::swap(addrm({}), {}, {});", v, i, j));
            *self
                .calls
                .entry(format!("vec::swap_{}", t.name()))
                .or_default() += 1;
        }
        let i = index(self);
        let name = self.fresh("t");
        self.line(
            indent,
            &format!("let {}: {} = vec::get(addr({}), {});", name, t.name(), v, i),
        );
        *self
            .calls
            .entry(format!("vec::get_{}", t.name()))
            .or_default() += 1;
        self.line(indent, &format!("vec::release(addrm({}));", v));
        self.scopes.last_mut().unwrap().push(V {
            name,
            ty: t,
            frozen: false,
        });
    }

    fn call(&mut self, indent: usize) {
        let callees = self.callees;
        let f = &callees[self.r.below(callees.len())];
        // A slice argument: one in scope of the element type, or a byte
        // literal; without one, no call.
        let mut slice_args = Vec::new();
        for (i, (_, t)) in f.params.iter().enumerate() {
            if !f.slices[i] {
                slice_args.push(None);
                continue;
            }
            let a = match self.slice_of(*t) {
                Some(s) if self.r.pct(80) => s,
                _ if *t == U8 => {
                    let n = self.r.below(6);
                    let text: String = (0..n).map(|j| (b'k' + j as u8) as char).collect();
                    format!("bytes(\"{}\")", text)
                }
                Some(s) => s,
                None => return,
            };
            slice_args.push(Some(a));
        }
        let args: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (_, t))| {
                if let Some(a) = &slice_args[i] {
                    return a.clone();
                }
                let (lo, hi) = f.ranges[i];
                // Often aim inside the callee's precondition.
                if self.r.pct(40) && (lo, hi) != (t.lo(), t.hi()) {
                    let v = self.r.range(lo, hi);
                    return self.lit(*t, v);
                }
                let d = if self.strict && !STRICT.contains(t) {
                    0
                } else {
                    1
                };
                self.expr(*t, d)
            })
            .collect();
        *self.calls.entry(f.name.clone()).or_default() += 1;
        let call = format!("{}({})", f.name, args.join(", "));
        match f.ret {
            Some(t) if f.ret_opt && self.r.pct(75) => {
                let name = self.fresh("o");
                self.line(
                    indent,
                    &format!("let {}: opt({}) = {};", name, t.name(), call),
                );
                self.add_opt(name, t);
            }
            Some(_) if f.ret_opt => self.line(indent, &format!("discard({});", call)),
            Some(t) if self.r.pct(75) => {
                let name = self.fresh("c");
                self.line(indent, &format!("let {}: {} = {};", name, t.name(), call));
                self.scopes.last_mut().unwrap().push(V {
                    name,
                    ty: t,
                    frozen: false,
                });
            }
            Some(_) => self.line(indent, &format!("discard({});", call)),
            None => self.line(indent, &format!("{};", call)),
        }
    }

    /// A counted loop, with invariants (some wrong) or without.
    fn lp(&mut self, indent: usize) {
        let t = if self.strict {
            self.r.pick(&[I32, I32, I64, U32, I16, U8, U16])
        } else {
            self.r.pick(&[I32, I32, I64, U32, U8, U16, USIZE, I16])
        };
        let i = self.fresh("n");
        let acc = self.fresh("a");
        let start = self.r.range(0, 3);
        let bound = start + self.r.range(0, 12);
        let step = self.r.range(0, 3);
        let init = self.r.range(-2, 5).max(if t.signed { -2 } else { 0 });
        let start_s = self.lit(t, start);
        let bound_s = self.lit(t, bound);
        let step_s = self.lit(t, step);
        let init_s = self.lit(t, init);
        self.line(indent, &format!("let {}: {} = {};", acc, t.name(), init_s));
        let use_for = self.r.pct(30);
        if !use_for {
            self.line(indent, &format!("let {}: {} = {};", i, t.name(), start_s));
        }
        let mut invs = Vec::new();
        if self.strict || self.r.pct(65) {
            let (lo, hi) = if self.r.pct(85) {
                (start, bound.max(start))
            } else {
                (start, (bound - 1).max(start))
            };
            invs.push(format!(
                "({} >= {}) && ({} <= {})",
                i,
                clit(self.consts, self.r, t, lo),
                i,
                clit(self.consts, self.r, t, hi)
            ));
            if self.r.pct(60) {
                // acc == init + (i - start) * step, sometimes off by one.
                let k = if self.r.pct(80) { step } else { step + 1 };
                invs.push(format!(
                    "{} == ((({} - {}) * {}) + {})",
                    acc,
                    i,
                    clit(self.consts, self.r, t, start),
                    clit(self.consts, self.r, t, k),
                    clit(self.consts, self.r, t, init)
                ));
            }
        }
        for inv in &invs {
            self.line(indent, &format!("@invariant({})", inv));
        }
        if use_for {
            let one = self.lit(t, 1);
            self.line(
                indent,
                &format!(
                    "for (let {}: {} = {}; {} < {}; {} = {} + {}) {{",
                    i,
                    t.name(),
                    start_s,
                    i,
                    bound_s,
                    i,
                    i,
                    one
                ),
            );
        } else {
            self.line(indent, &format!("while ({} < {}) {{", i, bound_s));
        }
        self.scopes.push(vec![
            V {
                name: i.clone(),
                ty: t,
                frozen: true,
            },
            V {
                name: acc.clone(),
                ty: t,
                frozen: true,
            },
        ]);
        let b = clit(self.consts, self.r, t, bound);
        self.fact(format!("({} < {})", i, b));
        if self.r.pct(50) {
            let a = self.assertion();
            self.line(indent + 1, &format!("@assert({});", strip(&a)));
        }
        if self.r.pct(30) {
            let n = 1 + self.r.below(2);
            self.block(indent + 1, 1, n, true);
        }
        self.line(indent + 1, &format!("{} = {} + {};", acc, acc, step_s));
        if !use_for {
            let one = self.lit(t, 1);
            self.line(indent + 1, &format!("{} = {} + {};", i, i, one));
        }
        self.leave();
        self.line(indent, "}");
        // After the loop: the accumulator (the counter of a `for` is out
        // of scope).
        self.scopes.last_mut().unwrap().push(V {
            name: acc.clone(),
            ty: t,
            frozen: false,
        });
        if !use_for {
            self.scopes.last_mut().unwrap().push(V {
                name: i.clone(),
                ty: t,
                frozen: true,
            });
            if self.r.pct(60) {
                let b = clit(self.consts, self.r, t, bound.max(start));
                let op = self.r.pick(&["==", ">=", "<="]);
                self.line(indent, &format!("@assert({} {} {});", i, op, b));
            }
        }
        if self.r.pct(50) {
            let lo = clit(
                self.consts,
                self.r,
                t,
                init.min(init + (bound - start) * step),
            );
            self.line(indent, &format!("@assert({} >= {});", acc, lo));
        }
    }
}

/// `c` with outer parentheses, as `if` needs.
fn wrap(c: &str) -> String {
    if c.starts_with('(') && balanced_outer(c) {
        c.to_string()
    } else {
        format!("({})", c)
    }
}

/// `c` without redundant outer parentheses, for `@assert(...)`.
fn strip(c: &str) -> String {
    if c.starts_with('(') && balanced_outer(c) {
        c[1..c.len() - 1].to_string()
    } else {
        c.to_string()
    }
}

/// Do the first `(` and the last `)` of `c` match each other?
fn balanced_outer(c: &str) -> bool {
    if !c.ends_with(')') {
        return false;
    }
    let mut d = 0i32;
    for (i, ch) in c.char_indices() {
        match ch {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d == 0 && i != c.len() - 1 {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

fn program(seed: u64) -> Program {
    let mut r = Rng::new(seed);
    let mut q = Rng::new(seed ^ 0x51ce_0011);
    let mut consts = Consts::default();
    let mut text: Vec<(Option<usize>, String)> = Vec::new();

    // Refined aliases: one or two over random types.
    let mut refined: Vec<(String, It)> = Vec::new();
    let mut aliases = String::new();
    for k in 0..r.below(3) {
        let t = r.pick(&ALL);
        let c = t.fit(r.range(-5, 20));
        let d = t.fit(c + r.range(1, 40));
        let (cs, ds) = (
            clit(&mut consts, &mut r, t, c),
            clit(&mut consts, &mut r, t, d),
        );
        let pred = match r.below(4) {
            0 => format!("self > {}", cs),
            1 => format!("self != {}", cs),
            2 => format!("(self >= {}) && (self <= {})", cs, ds),
            _ => format!("self < {}", ds),
        };
        let name = format!("R{}", k);
        let _ = writeln!(aliases, "type {} = {} where {};", name, t.name(), pred);
        refined.push((name, t));
    }

    let n_leaves = 1 + r.below(3);
    let n_callers = 1 + r.below(3);
    let mut fns: Vec<FnInfo> = Vec::new();
    // Some functions wrap their unsigned arithmetic (`@overflow(wrap)`,
    // RFC 0033), decided by a stream of their own so the rest of each
    // program stays what the seed always gave.
    let mut w = Rng::new(seed ^ 0x0f10_0033);
    for k in 0..(n_leaves + n_callers) {
        let leaf = k < n_leaves;
        let strict = r.pct(60);
        let types: &[It] = if strict { &STRICT } else { &ALL };
        let main = if r.pct(33) {
            r.pick(&NARROW)
        } else {
            r.pick(types)
        };
        let n_params = 1 + r.below(3);
        let mut params = Vec::new();
        let mut slices = Vec::new();
        // Slice parameters (#155): their length is the input.
        let n_slices = if r.pct(30) { 1 + r.below(2) } else { 0 };
        for p in 0..n_params {
            let t = if n_slices > 0 && r.pct(40) {
                USIZE
            } else if r.pct(70) {
                main
            } else {
                r.pick(types)
            };
            params.push((["x", "y", "z"][p].to_string(), t));
            slices.push(false);
        }
        for p in 0..n_slices {
            let et = r.pick(&[U8, U8, I32, I64, U16, I16]);
            params.push((["s", "t"][p].to_string(), et));
            slices.push(true);
        }
        let ret = if r.pct(90) {
            Some(if r.pct(80) { main } else { r.pick(&ALL) })
        } else {
            None
        };
        let ret_opt = ret.is_some() && r.pct(12);
        let name = format!("f{}", k);
        let mut head = String::new();
        if w.pct(15) {
            head.push_str("@overflow(wrap)\n");
        }

        // @requires: ranges, sometimes a nonzero or an ordering.
        let mut ranges = Vec::new();
        for (k, (p, t)) in params.iter().enumerate() {
            if slices[k] {
                // A length: sometimes a lower bound on it, or an index
                // below it.
                match r.below(4) {
                    0 => {
                        let n = r.range(0, 4);
                        let _ = writeln!(head, "@requires({}.len > {})", p, n);
                    }
                    1 => {
                        if let Some(((x, _), _)) = params
                            .iter()
                            .zip(&slices)
                            .find(|((_, u), s)| *u == USIZE && !**s)
                        {
                            let _ = writeln!(head, "@requires({} < {}.len)", x, p);
                        }
                    }
                    _ => {}
                }
                // About its elements (RFC 0012): the fills the driver makes
                // satisfy some of these and not others.
                if q.pct(25) {
                    let c = q.range(0, 6);
                    let (qq, op) = if q.pct(70) {
                        ("forall", ">=")
                    } else {
                        ("exists", "==")
                    };
                    let j = format!("j{}", k);
                    let _ = writeln!(
                        head,
                        "@requires({}({} in 0..{}.len, at({}, {}) {} {}))",
                        qq, j, p, p, j, op, c
                    );
                }
                ranges.push((0, MAX_SLICE));
                continue;
            }
            if r.pct(55) {
                let centre = if r.pct(30) {
                    r.pick(&t.boundary())
                } else {
                    t.fit(r.range(-20, 40))
                };
                let width = r.pick(&[0i128, 1, 5, 20, 100, 1000, 1 << 20]);
                let lo = t.fit(centre - width / 2);
                let hi = t.fit(lo + width);
                let (los, his) = (
                    clit(&mut consts, &mut r, *t, lo),
                    clit(&mut consts, &mut r, *t, hi),
                );
                // Casts in the clause (#169): around the bound, or around
                // the parameter, widened to `i64`. Either way the clause
                // must still get a call-site obligation at every call.
                let (pe, los, his) = match r.below(5) {
                    0 => (
                        p.clone(),
                        cast_lit(&mut r, *t, lo, los),
                        cast_lit(&mut r, *t, hi, his),
                    ),
                    1 if cast_modelled(*t, I64) && *t != I64 => (
                        format!("cast(i64, {})", p),
                        clit(&mut consts, &mut r, I64, lo),
                        clit(&mut consts, &mut r, I64, hi),
                    ),
                    _ => (p.clone(), los, his),
                };
                if r.pct(50) {
                    let _ = writeln!(
                        head,
                        "@requires(({} >= {}) && ({} <= {}))",
                        pe, los, pe, his
                    );
                } else {
                    let _ = writeln!(head, "@requires({} >= {})", pe, los);
                    let _ = writeln!(head, "@requires({} <= {})", pe, his);
                }
                ranges.push((lo, hi));
            } else {
                ranges.push((t.lo(), t.hi()));
            }
        }
        if params.len() > 1 && params[0].1 == params[1].1 && !slices[1] && r.pct(25) {
            let _ = writeln!(head, "@requires(x < y)");
        }
        if r.pct(15) {
            let k = r.below(n_params);
            let (p, t) = params[k].clone();
            let z = clit(&mut consts, &mut r, t, 0);
            let z = cast_lit(&mut r, t, 0, z);
            let _ = writeln!(head, "@requires({} != {})", p, z);
        }

        let callees: Vec<FnInfo> = if leaf {
            Vec::new()
        } else {
            fns[..n_leaves].to_vec()
        };
        let mut g = FnGen {
            r: &mut r,
            q: &mut q,
            consts: &mut consts,
            scopes: vec![
                params
                    .iter()
                    .zip(&slices)
                    .filter(|(_, s)| !**s)
                    .map(|((n, t), _)| V {
                        name: n.clone(),
                        ty: *t,
                        frozen: false,
                    })
                    .collect(),
            ],
            facts: Vec::new(),
            opts: Vec::new(),
            slices: params
                .iter()
                .zip(&slices)
                .filter(|(_, s)| **s)
                .map(|((n, t), _)| (n.clone(), *t, 1, false))
                .collect(),
            ret_opt,
            main,
            ret,
            callees: &callees,
            calls: BTreeMap::new(),
            refined: &refined,
            next_name: 0,
            out: String::new(),
            strict,
        };
        for (i, (p, t)) in params.iter().enumerate() {
            let (lo, hi) = ranges[i];
            if !slices[i] && (lo, hi) != (t.lo(), t.hi()) {
                let a = clit(g.consts, g.r, *t, lo);
                let b = clit(g.consts, g.r, *t, hi);
                g.fact(format!("({} >= {})", p, a));
                g.fact(format!("({} <= {})", p, b));
            }
        }
        let n = 2 + g.r.below(5);
        g.block(1, 3, n, false);
        g.ret(1);

        // @ensures over `result` and the parameters.
        if ret_opt {
            let c =
                g.r.pick(&["is_some(result)", "is_none(result)", "!is_none(result)"]);
            let _ = writeln!(head, "@ensures({})", c);
        } else if let Some(rt) = ret {
            for _ in 0..(1 + g.r.below(2)) {
                let op = g.r.pick(&[">=", "<=", "!=", "==", ">", "<"]);
                let slice = params
                    .iter()
                    .zip(&slices)
                    .find(|(_, s)| **s)
                    .map(|((n, _), _)| n.clone());
                let rhs = match g.r.below(6) {
                    5 if rt == USIZE && slice.is_some() => {
                        format!("{}.len", slice.clone().expect("a slice"))
                    }
                    0 | 1 => {
                        let v = g.value(rt);
                        clit(g.consts, g.r, rt, v)
                    }
                    2 => {
                        let same: Vec<String> = params
                            .iter()
                            .zip(&slices)
                            .filter(|((_, t), s)| *t == rt && !**s)
                            .map(|((n, _), _)| n.clone())
                            .collect();
                        if same.is_empty() {
                            clit(g.consts, g.r, rt, 0)
                        } else {
                            same[g.r.below(same.len())].clone()
                        }
                    }
                    3 => clit(g.consts, g.r, rt, rt.lo()),
                    _ => clit(g.consts, g.r, rt, rt.hi()),
                };
                let _ = writeln!(head, "@ensures(result {} {})", op, rhs);
            }
        }
        // About a slice parameter's elements (RFC 0012).
        if let Some(((sp, _), _)) = params.iter().zip(&slices).find(|(_, s)| **s)
            && g.q.pct(20)
        {
            let c = g.q.range(0, 6);
            let (qq, op) = if g.q.pct(60) {
                ("forall", ">=")
            } else {
                ("exists", "==")
            };
            let _ = writeln!(
                head,
                "@ensures({}(je in 0..{}.len, at({}, je) {} {}))",
                qq, sp, sp, op, c
            );
        }
        let calls = g.calls.clone();
        let body = std::mem::take(&mut g.out);
        let sig = format!(
            "fn {}({}){} {{\n",
            name,
            params
                .iter()
                .zip(&slices)
                .map(|((n, t), s)| if *s {
                    format!("{}: slice({})", n, t.name())
                } else {
                    format!("{}: {}", n, t.name())
                })
                .collect::<Vec<_>>()
                .join(", "),
            match ret {
                Some(t) if ret_opt => format!(" -> opt({})", t.name()),
                Some(t) => format!(" -> {}", t.name()),
                None => " -> void".to_string(),
            }
        );
        let idx = fns.len();
        text.push((Some(idx), format!("{}{}{}}}\n\n", head, sig, body)));
        fns.push(FnInfo {
            name,
            params,
            slices,
            ranges,
            ret,
            ret_opt,
            callable: true,
            calls,
            requires: head.lines().filter(|l| l.starts_with("@requires")).count(),
            lines: (0, 0),
        });
    }

    // A function that fastC code calls is only run through its callers:
    // its `@requires` entry check may be removed when every call proves
    // it (#87), and a direct call from C, without a header, is outside
    // that guarantee.
    let called: BTreeSet<String> = fns.iter().flat_map(|f| f.calls.keys().cloned()).collect();
    for f in &mut fns {
        f.callable = !called.contains(&f.name);
    }

    let mut src = String::new();
    src.push_str(&consts.decls());
    src.push_str(&aliases);
    src.push('\n');
    for (idx, t) in &text {
        let first = src.lines().count() + 1;
        src.push_str(t);
        let last = src.lines().count();
        if let Some(i) = idx {
            fns[*i].lines = (first, last);
        }
    }
    src.push_str("fn main() -> i32 {\n    return 0;\n}\n");
    Program { src, fns }
}

// ---------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf()
}

/// A C compiler the harness builds with (#187).
#[derive(Debug, Clone)]
struct Cc {
    /// `gcc`, `clang`, `zigcc`, `tcc`, or `cc` (`$CC`).
    label: String,
    /// The command and its leading arguments (`zig cc`).
    cmd: Vec<String>,
    /// Does it link UBSan?
    ubsan: bool,
}

impl Cc {
    fn command(&self) -> Command {
        let mut c = Command::new(&self.cmd[0]);
        c.args(&self.cmd[1..]);
        c
    }
}

/// The compilers named in `FASTC_SOUNDNESS_COMPILERS` (comma-separated:
/// `cc`, the default, is `$CC`; `gcc`, `clang`, `zigcc`, `tcc`), those
/// that are installed, with whether each links UBSan.
fn c_compilers(dir: &Path) -> Vec<Cc> {
    let names = std::env::var("FASTC_SOUNDNESS_COMPILERS").unwrap_or_else(|_| "cc".into());
    let mut out = Vec::new();
    for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let cmd: Vec<String> = match name {
            "cc" => vec![std::env::var("CC").unwrap_or_else(|_| "cc".to_string())],
            "zigcc" | "zig" => vec!["zig".into(), "cc".into()],
            other => vec![other.to_string()],
        };
        let mut cc = Cc {
            label: name.to_string(),
            cmd,
            ubsan: false,
        };
        let found = cc
            .command()
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !found {
            eprintln!("note: C compiler `{}` not found, skipped", name);
            continue;
        }
        cc.ubsan = has_ubsan(&cc, dir);
        out.push(cc);
    }
    out
}

/// The optimisation levels in `FASTC_SOUNDNESS_OPT` (comma-separated,
/// default `O0`).
fn opt_levels() -> Vec<String> {
    std::env::var("FASTC_SOUNDNESS_OPT")
        .unwrap_or_else(|_| "O0".into())
        .split(',')
        .map(|o| o.trim().trim_start_matches('-').to_string())
        .filter(|o| !o.is_empty())
        .collect()
}

/// Does `cc` link UBSan?
fn has_ubsan(cc: &Cc, dir: &Path) -> bool {
    let c = dir.join(format!("ubsan_probe_{}.c", cc.label));
    std::fs::write(&c, "int main(void) { return 0; }\n").unwrap();
    cc.command()
        .args(["-fsanitize=undefined", "-fno-sanitize-recover=all"])
        .arg(&c)
        .arg("-o")
        .arg(dir.join(format!("ubsan_probe_{}", cc.label)))
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The C driver: reads `fn arg...` lines on stdin and, for each, forks a
/// child that calls the function, then prints `outcome` per line.
fn driver(p: &Program, program_c: &Path, rows: &[Vec<i128>]) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "#define main fastc_generated_main");
    let _ = writeln!(s, "#include \"{}\"", program_c.display());
    let _ = writeln!(s, "#undef main");
    s.push_str(
        "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <unistd.h>\n\
         #include <signal.h>\n#include <sys/wait.h>\n#include <sys/resource.h>\n\n",
    );
    // A slice of `n` elements for each element type a callable function
    // takes (#155), in a fresh allocation of exactly that size.
    let mut elems: BTreeSet<It> = BTreeSet::new();
    for f in p.fns.iter().filter(|f| f.callable) {
        for (i, (_, t)) in f.params.iter().enumerate() {
            if f.slices[i] {
                elems.insert(*t);
            }
        }
    }
    // Explicit elements, for replayed counterexamples (RFC 0012).
    let _ = writeln!(
        s,
        "static const long long fc_rows[{}][{}] = {{",
        rows.len().max(1),
        MAX_SLICE
    );
    for r in rows.iter().chain(rows.is_empty().then_some(&Vec::new())) {
        let mut row: Vec<String> = r.iter().map(|v| format!("{}LL", v)).collect();
        row.resize(MAX_SLICE as usize, "0LL".to_string());
        let _ = writeln!(s, "    {{ {} }},", row.join(", "));
    }
    s.push_str("};\n");
    let _ = writeln!(
        s,
        "static long long fc_element(unsigned long long p, long long k, long long n) {{\n    \
         if (p >= {rows}) return fc_rows[p - {rows}][k];\n    \
         switch (p) {{ case 1: return 0; case 2: return 5; case 3: return n - k; \
         case 4: return (k * k * 13 + 5) % 17; default: return k * 7 + 3; }}\n}}",
        rows = ROWS
    );
    for t in &elems {
        let c = t.c_name();
        let _ = writeln!(
            s,
            "static fc_slice_{c} mk_{c}(const char* a) {{\n    \
             unsigned long long v = strtoull(a, 0, 10);\n    \
             size_t n = (size_t)(v % {m}); unsigned long long p = v / {m};\n    \
             {c}* b = ({c}*)malloc(n ? n * sizeof({c}) : 1);\n    \
             for (size_t k = 0; k < n; k++) b[k] = ({c})fc_element(p, (long long)k, (long long)n);\n    \
             return (fc_slice_{c}){{ .data = b, .len = n }};\n}}",
            c = c,
            m = SLICE_PATTERN
        );
    }
    s.push_str("static void call(int fn, char** a) {\n    switch (fn) {\n");
    for (k, f) in p.fns.iter().enumerate() {
        if !f.callable {
            continue;
        }
        let args: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (_, t))| {
                if f.slices[i] {
                    format!("mk_{}(a[{}])", t.c_name(), i)
                } else if t.signed {
                    format!("({})strtoll(a[{}], 0, 10)", t.c_name(), i)
                } else {
                    format!("({})strtoull(a[{}], 0, 10)", t.c_name(), i)
                }
            })
            .collect();
        // The result, to compare compilers and the VIR evaluator (#187).
        match f.ret.filter(|_| !f.ret_opt) {
            Some(t) => {
                let (fmt, as_ty) = if t.signed {
                    ("%lld", "long long")
                } else {
                    ("%llu", "unsigned long long")
                };
                let _ = writeln!(
                    s,
                    "    case {}: {{ {} r = {}({}); fprintf(stderr, \"fc_value: {}\\n\", ({})r); }} break;",
                    k,
                    t.c_name(),
                    f.name,
                    args.join(", "),
                    fmt,
                    as_ty
                );
            }
            None => {
                let _ = writeln!(
                    s,
                    "    case {}: (void){}({}); break;",
                    k,
                    f.name,
                    args.join(", ")
                );
            }
        }
    }
    s.push_str("    default: break;\n    }\n}\n\n");
    s.push_str(
        r#"int main(void) {
    char line[4096];
    while (fgets(line, sizeof line, stdin)) {
        char* tok[8];
        int n = 0;
        for (char* t = strtok(line, " \n"); t && n < 8; t = strtok(0, " \n")) tok[n++] = t;
        if (n == 0) continue;
        int fds[2];
        if (pipe(fds) != 0) return 2;
        fflush(stdout);
        pid_t pid = fork();
        if (pid == 0) {
            struct rlimit no_core = {0, 0};
            setrlimit(RLIMIT_CORE, &no_core);
            close(fds[0]);
            dup2(fds[1], 2);
            alarm(5);
            call(atoi(tok[0]), tok + 1);
            _exit(0);
        }
        close(fds[1]);
        char err[512];
        size_t got = 0;
        ssize_t r;
        char sink[256];
        while ((r = read(fds[0], got < sizeof err - 1 ? err + got : sink,
                         got < sizeof err - 1 ? sizeof err - 1 - got : sizeof sink)) > 0) {
            if (got < sizeof err - 1) got += (size_t)r;
        }
        err[got] = 0;
        close(fds[0]);
        int st = 0;
        waitpid(pid, &st, 0);
        for (char* c = err; *c; c++) if (*c == '\n' || *c == '\t') *c = ' ';
        if (WIFSIGNALED(st) && WTERMSIG(st) == SIGALRM) printf("timeout\n");
        else if (strstr(err, "runtime error:") || strstr(err, " panic: ")) printf("ub\t%s\n", err);
        else if (strstr(err, "contract violated: ")) printf("contract\t%.13s\n", strstr(err, "contract violated: ") + 19);
        else if (strstr(err, "runtime safety check failed")) printf("trap\n");
        else if (WIFSIGNALED(st)) printf("signal\t%d\n", WTERMSIG(st));
        else if (WIFEXITED(st) && WEXITSTATUS(st) == 0) {
            char* v = strstr(err, "fc_value: ");
            if (v) { v += 10; char* e = v; while (*e && *e != ' ') e++; *e = 0; printf("ok\t%s\n", v); }
            else printf("ok\n");
        }
        else printf("exit\t%d %s\n", WEXITSTATUS(st), err);
    }
    return 0;
}
"#,
    );
    s
}

/// The generated C with every line of a statement attributed to the
/// statement's source line. The C has one `#line N "diff.fc"` per
/// statement, and a statement can span several C lines (its checks), which
/// the compiler would number N, N+1, ...; UBSan reports would then point
/// past the statement, possibly into the next function.
fn pin_lines(c: &str) -> String {
    let mut out = String::with_capacity(c.len() * 2);
    let mut pinned: Option<&str> = None;
    for line in c.lines() {
        if line.starts_with("#line ") {
            pinned = line.ends_with("\"diff.fc\"").then_some(line);
        } else if !line.starts_with(' ') && !line.starts_with('}') && !line.is_empty() {
            // A new top-level declaration: whatever follows is unrelated.
            pinned = None;
        } else if let Some(directive) = pinned {
            out.push_str(directive);
            out.push('\n');
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Inputs for function `f`: boundary values of each parameter's type and
/// of its `@requires` range, combined, plus random points in the range.
fn inputs(f: &FnInfo, r: &mut Rng, budget: usize) -> Vec<Vec<i128>> {
    let per_param: Vec<Vec<i128>> = f
        .params
        .iter()
        .zip(&f.ranges)
        .enumerate()
        .map(|(i, ((_, t), &(lo, hi)))| {
            if f.slices[i] {
                // Each length with each fill (RFC 0012).
                return [0, 1, 2, 3, 4, 5, 8, MAX_SLICE]
                    .into_iter()
                    .flat_map(|n| (0..PATTERNS).map(move |p| n + SLICE_PATTERN * p))
                    .collect();
            }
            let mut v: Vec<i128> = vec![lo, hi, lo + 1, hi - 1, lo + (hi - lo) / 2];
            if (lo, hi) == (t.lo(), t.hi()) {
                v.extend(t.boundary());
            } else {
                v.extend([lo - 1, hi + 1]);
            }
            v.retain(|x| *x >= t.lo() && *x <= t.hi());
            v.sort();
            v.dedup();
            v
        })
        .collect();
    let mut out: BTreeSet<Vec<i128>> = BTreeSet::new();
    // Corner combinations.
    let mut tries = 0;
    while out.len() < budget * 2 / 3 && tries < budget * 4 {
        tries += 1;
        out.insert(per_param.iter().map(|vs| vs[r.below(vs.len())]).collect());
    }
    // Random points inside the ranges.
    while out.len() < budget && tries < budget * 8 {
        tries += 1;
        out.insert(
            f.ranges
                .iter()
                .enumerate()
                .map(|(i, &(lo, hi))| {
                    let v = r.range(lo, hi);
                    if f.slices[i] {
                        v + SLICE_PATTERN * r.range(0, PATTERNS - 1)
                    } else {
                        v
                    }
                })
                .collect(),
        );
    }
    out.into_iter().collect()
}

/// What one run of one input did.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// Returned normally, with the result printed (empty when the
    /// function's result isn't an integer the driver prints).
    Ok(String),
    Contract(String),
    Trap,
    Ub(String),
    Signal(i32),
    Timeout,
    Other(String),
}

impl Outcome {
    fn parse(line: &str) -> Outcome {
        let (kind, rest) = line.split_once('\t').unwrap_or((line, ""));
        match kind {
            "ok" => Outcome::Ok(rest.trim().to_string()),
            "contract" => Outcome::Contract(rest.trim().to_string()),
            "trap" => Outcome::Trap,
            "ub" => Outcome::Ub(rest.trim().to_string()),
            "signal" => Outcome::Signal(rest.trim().parse().unwrap_or(-1)),
            "timeout" => Outcome::Timeout,
            _ => Outcome::Other(line.to_string()),
        }
    }
}

/// Run `cases` (function index, arguments) through `bin`.
fn run(bin: &Path, cases: &[(usize, Vec<i128>)]) -> Vec<Outcome> {
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = String::new();
    for (k, args) in cases {
        let _ = write!(input, "{}", k);
        for a in args {
            let _ = write!(input, " {}", a);
        }
        input.push('\n');
    }
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let outcomes: Vec<Outcome> = text.lines().map(Outcome::parse).collect();
    assert_eq!(
        outcomes.len(),
        cases.len(),
        "driver {} answered {} of {} inputs",
        bin.display(),
        outcomes.len(),
        cases.len()
    );
    outcomes
}

fn compile_c(cc: &Cc, opt: &str, c: &Path, bin: &Path) {
    let mut cmd = cc.command();
    cmd.args(["-std=c11", &format!("-{}", opt), "-w", "-I"])
        .arg(workspace_root().join("runtime"));
    if cc.ubsan {
        cmd.args(["-fsanitize=undefined", "-fno-sanitize-recover=all"]);
    }
    let out = cmd.arg(c).arg("-o").arg(bin).output().unwrap();
    assert!(
        out.status.success(),
        "{}: {}",
        c.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

// ---------------------------------------------------------------------
// Checking
// ---------------------------------------------------------------------

fn proven(o: &ContractObligation) -> bool {
    matches!(o.status, Status::Proven { .. })
}

fn describe(o: &ContractObligation) -> String {
    format!(
        "{} {} {} `{}` ({:?})",
        o.id,
        o.function,
        o.kind.as_str(),
        fastc::fmt::expr_to_source(&o.expr),
        o.status
    )
}

/// The caller and callee of a call-site obligation (`f::call0->g`).
fn call_edge(o: &ContractObligation) -> Option<(&str, &str)> {
    let (caller, rest) = o.function.split_once("::call")?;
    let (_, callee) = rest.split_once("->")?;
    Some((caller, callee))
}

/// If the failed check `id`, seen while running `caller`, was claimed to
/// never fail: why.
fn claimed(p: &Program, report: &DischargeReport, caller: &str, id: &str) -> Option<String> {
    let ob = report.obligations.iter().find(|o| o.id == id)?;
    match ob.kind {
        ObligationKind::Requires if ob.function != caller => {
            // A callee's precondition: at every call from `caller`, this
            // clause must have an obligation, and all of them be proven.
            let sites: Vec<&ContractObligation> = report
                .obligations
                .iter()
                .filter(|o| {
                    o.kind == ObligationKind::CallSite
                        && o.index == ob.index
                        && call_edge(o) == Some((caller, ob.function.as_str()))
                })
                .collect();
            let emitted = p
                .fns
                .iter()
                .find(|f| f.name == caller)
                .and_then(|f| f.calls.get(&ob.function))
                .copied()
                .unwrap_or(0);
            let all =
                sites.len() == emitted && !sites.is_empty() && sites.iter().all(|o| proven(o));
            (all || proven(ob)).then(|| {
                format!(
                    "callee precondition {} failed although {}",
                    describe(ob),
                    if proven(ob) {
                        "it was proven universally".to_string()
                    } else {
                        format!(
                            "every call to it was proven: {}",
                            sites
                                .iter()
                                .map(|o| describe(o))
                                .collect::<Vec<_>>()
                                .join("; ")
                        )
                    }
                )
            })
        }
        ObligationKind::InvariantEntry | ObligationKind::InvariantPreserved => {
            let both: Vec<&ContractObligation> = report
                .obligations
                .iter()
                .filter(|o| o.function == ob.function && o.span == ob.span && o.kind.is_invariant())
                .collect();
            both.iter()
                .all(|o| proven(o))
                .then(|| format!("invariant check failed although proven: {}", describe(ob)))
        }
        _ => proven(ob).then(|| format!("proven check failed: {}", describe(ob))),
    }
}

/// Does function `f` have an `@ensures` proven over its modelled body?
/// Such a proof covers the definedness of every operation on the way to
/// every `return`.
fn ensures_covers_body(report: &DischargeReport, f: &str) -> Option<String> {
    report
        .obligations
        .iter()
        .find(|o| {
            o.function == f
                && o.kind == ObligationKind::Ensures
                // The syntactic tier proves clauses true of every value
                // (`result >= 0` on an unsigned result); only the interval
                // and SMT tiers reason about the body, definedness
                // included.
                && matches!(
                    o.status,
                    Status::Proven {
                        tier: Tier::Interval | Tier::Smt
                    }
                )
                && o.vc.as_ref().is_ok_and(|q| q.body_modelled)
        })
        .map(describe)
}

/// The source line a UBSan report points at (`diff.fc:12:5: runtime
/// error: ...`).
fn ub_line(msg: &str) -> Option<usize> {
    let at = msg.find("diff.fc:")?;
    msg[at + 8..].split(':').next()?.parse().ok()
}

fn verdicts(report: &DischargeReport) -> String {
    report
        .obligations
        .iter()
        .map(|o| format!("  {}\n", describe(o)))
        .collect()
}

#[derive(Default)]
struct Stats {
    programs: AtomicUsize,
    obligations: AtomicUsize,
    proven: AtomicUsize,
    interval: AtomicUsize,
    disproved: AtomicUsize,
    runs: AtomicUsize,
    checked_failures: AtomicUsize,
    replayed: AtomicUsize,
    /// Of those, counterexamples that ran cleanly where a contract
    /// clause converts to a narrower signed type ([`narrowing_in_clauses`]):
    /// not compared.
    replays_narrowing: AtomicUsize,
    ub: AtomicUsize,
    /// Programs with functions at V3 (those whose obligations were all
    /// proven), which ran a V3 build too.
    v3_builds: AtomicUsize,
    /// Safety checks (overflow, division, bounds, shift) proven, so
    /// removed at V2 and V3.
    checks_proven: AtomicUsize,
    /// Of those, bounds checks on slices (#155) and shift checks (#163).
    slice_bounds_proven: AtomicUsize,
    shifts_proven: AtomicUsize,
    /// Call-site obligations, each checked against the calls written
    /// (#169).
    call_sites: AtomicUsize,
    /// Runs under the other compilers and optimisation levels (#187).
    cross_runs: AtomicUsize,
    /// Inputs the VIR evaluator decided and compared with the C, and
    /// those it couldn't decide (#187).
    vir_compared: AtomicUsize,
    vir_unknown: AtomicUsize,
    /// Undefined behaviour seen, by kind (digits elided), with one
    /// example: not a soundness bug unless a proof covered it, but a bug
    /// in the generated C or a documented hole.
    ub_kinds: Mutex<BTreeMap<String, (usize, String)>>,
}

struct Env {
    /// Z3's deterministic resource limit per query (#141).
    rlimit: u64,
    /// Every (compiler, optimisation level) to build with (#187). The
    /// first builds V1, V2 and V3; each other one builds V1 and V2 again,
    /// and must behave identically.
    builds: Vec<(Cc, String)>,
    inputs: usize,
    /// Compare V1 with the VIR reference evaluator (#187).
    vir_eval: bool,
    dir: PathBuf,
}

/// Does a VC of `f` require a conversion to a narrower signed type to fit?
/// VIR lowers one as such only in a contract clause (in code an
/// out-of-range value is unknown, #247): there a goal must show the value
/// fits, and an assumption (a callee's `@ensures` after a call, an earlier
/// `@assert`) does too, since undefined behaviour is never assumed away
/// (`vir::vc`). C leaves the conversion to the implementation, and every
/// compiler fastC supports wraps, so a V1 check of the clause passes. A
/// counterexample of any goal of `f` (or of a call-site goal over a
/// callee's `@requires`) may then be an input where only such a
/// conversion is out of range, and run cleanly: program 276 of 300 at the
/// CI seed, `@assert(cast(i8, cast(u32, y)) == y)` with `y = -126`.
fn narrowing_in_clauses(f: &fastc::vir::Function) -> bool {
    use fastc::vir::{CheckGoal, Expr, Stmt};
    fn expr(e: &Expr) -> bool {
        let mut found = false;
        fastc::vir::walk(e, &mut |x| {
            if let Expr::Cast(_, from, to) = x {
                let fits = to.signed && to.bits > from.bits
                    || (to.signed == from.signed && to.bits >= from.bits);
                found |= to.signed && !fits;
            }
        });
        found
    }
    fn block(b: &[Stmt]) -> bool {
        b.iter().any(|s| match s {
            // A narrowing conversion in code (#247): a fresh value that
            // equals the conversion when it fits, `!fits || v == cast(..)`,
            // whose conversion is read only when it fits.
            Stmt::Assume(Expr::Or(not_fits, eq))
                if matches!(**not_fits, Expr::Not(_))
                    && matches!(&**eq, Expr::Cmp(_, v, c)
                        if matches!(**v, Expr::Var(_)) && matches!(**c, Expr::Cast(..))) =>
            {
                false
            }
            Stmt::Assign { value: e, .. }
            | Stmt::Ghost { value: e, .. }
            | Stmt::Eval(e)
            | Stmt::Assume(e)
            | Stmt::Assert { cond: e, .. }
            | Stmt::Return(Some(e)) => expr(e),
            Stmt::Call { args, elems, .. } => args.iter().chain(elems).flatten().any(expr),
            Stmt::If { cond, then_, else_ } => expr(cond) || block(then_) || block(else_),
            Stmt::Loop(l) => {
                l.invariants.iter().any(|(_, i)| i.as_ref().is_ok_and(expr))
                    || l.havoc.iter().any(|(_, f)| f.as_ref().is_some_and(expr))
                    || expr(&l.cond)
                    || block(&l.body)
                    || block(&l.step)
            }
            Stmt::Check { goal, .. } => match goal {
                CheckGoal::Op(e) => expr(e),
                CheckGoal::InRange { index, len, .. } => expr(index) || expr(len),
                CheckGoal::SubRange { lo, hi, len, .. } => expr(lo) || expr(hi) || expr(len),
                CheckGoal::Unproven(_) => false,
            },
            Stmt::Return(None) | Stmt::Break | Stmt::Continue => false,
        })
    }
    let clause = |c: &Result<Expr, String>| c.as_ref().is_ok_and(expr);
    f.requires.iter().any(clause)
        || f.ensures.iter().any(clause)
        || f.param_facts.iter().any(expr)
        || f.body.as_ref().is_ok_and(|b| block(b))
}

/// Check one program; problems found, as text.
fn check_program(env: &Env, stats: &Stats, index: usize, seed: u64) -> Vec<String> {
    let p = program(seed);
    let dir = env.dir.join(format!("p{}", index));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = DischargeConfig {
        enable: true,
        cache_root: Some(dir.clone()),
        smt_rlimit: env.rlimit,
        smt_rlimit_max: None,
        ..DischargeConfig::default()
    };
    let compile = |level| {
        fastc::compile_with_policy(
            &p.src,
            "diff.fc",
            P10Config::relaxed(),
            &cfg,
            &VerifyPolicy::at(level),
        )
        .unwrap_or_else(|e| {
            panic!(
                "generated program {} was rejected: {:?}\n{}",
                index, e, p.src
            )
        })
    };
    let dump = std::env::var("FASTC_SOUNDNESS_DUMP")
        .ok()
        .map(PathBuf::from);
    if let Some(dump) = &dump {
        let _ = std::fs::create_dir_all(dump);
        let _ = std::fs::write(dump.join(format!("p{}.fc", index)), &p.src);
    }
    let (c1, _, report) = compile(VerifyLevel::V1);
    let (c2, _, report2) = compile(VerifyLevel::V2);
    // V3: every function whose obligations are all proven runs at V3
    // (`@verify(V3)`, written on the `fn` line so no line moves), where
    // the build is accepted only if they still are.
    let all_proven = |f: &str| {
        report2
            .obligations
            .iter()
            .filter(|o| o.function == f || call_edge(o).is_some_and(|(c, _)| c == f))
            .all(proven)
    };
    let v3_fns: Vec<&str> = p
        .fns
        .iter()
        .map(|f| f.name.as_str())
        .filter(|f| all_proven(f))
        .collect();
    let c3 = (!v3_fns.is_empty())
        .then(|| {
            let mut src = p.src.clone();
            for f in &v3_fns {
                src = src.replacen(
                    &format!("\nfn {}(", f),
                    &format!("\n@verify(V3) fn {}(", f),
                    1,
                );
            }
            fastc::compile_verified(
                &src,
                "diff.fc",
                false,
                P10Config::relaxed(),
                &cfg,
                &VerifyPolicy::at(VerifyLevel::V2),
            )
            .ok()
            .map(|(c, _, _)| c)
        })
        .flatten();
    let mut problems = Vec::new();
    let header = |what: &str| {
        format!(
            "program {} (seed {:#x}): {}\n--- verdicts\n{}--- source\n{}",
            index,
            seed,
            what,
            verdicts(&report),
            p.src
        )
    };
    for (a, b) in report.obligations.iter().zip(&report2.obligations) {
        if a.id != b.id || proven(a) != proven(b) {
            problems.push(header(&format!(
                "V1 and V2 disagree on a verdict: {} vs {}",
                describe(a),
                describe(b)
            )));
        }
    }

    // No call-site obligation is ever dropped (#169): every call the
    // generator wrote gets exactly one per callee `@requires` clause, at
    // V1 and at V2, whatever the clause contains.
    for (rep, lvl) in [(&report, "V1"), (&report2, "V2")] {
        for f in &p.fns {
            for (callee, n) in &f.calls {
                let clauses = p
                    .fns
                    .iter()
                    .find(|g| &g.name == callee)
                    .map_or(0, |g| g.requires);
                let got = rep
                    .obligations
                    .iter()
                    .filter(|o| {
                        o.kind == ObligationKind::CallSite
                            && call_edge(o) == Some((f.name.as_str(), callee.as_str()))
                    })
                    .count();
                if got != n * clauses {
                    problems.push(header(&format!(
                        "{} call-site obligations for {} -> {} at {}, expected {} ({} calls x {} \
                         clauses): an obligation was dropped",
                        got,
                        f.name,
                        callee,
                        lvl,
                        n * clauses,
                        n,
                        clauses
                    )));
                }
            }
        }
    }
    stats.call_sites.fetch_add(
        report
            .obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::CallSite)
            .count(),
        Ordering::Relaxed,
    );

    stats.programs.fetch_add(1, Ordering::Relaxed);
    stats
        .obligations
        .fetch_add(report.obligations.len(), Ordering::Relaxed);
    let [_, iv, _] = report.tier_counts();
    stats.interval.fetch_add(iv, Ordering::Relaxed);
    stats.proven.fetch_add(
        report.obligations.iter().filter(|o| proven(o)).count(),
        Ordering::Relaxed,
    );
    stats.checks_proven.fetch_add(
        report2.checks.iter().filter(|o| proven(o)).count(),
        Ordering::Relaxed,
    );
    stats.slice_bounds_proven.fetch_add(
        report2
            .checks
            .iter()
            .filter(|o| {
                proven(o)
                    && o.kind == ObligationKind::Bounds
                    && o.detail.as_deref().is_some_and(|d| d.starts_with("slice "))
            })
            .count(),
        Ordering::Relaxed,
    );
    stats.shifts_proven.fetch_add(
        report2
            .checks
            .iter()
            .filter(|o| proven(o) && o.kind == ObligationKind::Shift)
            .count(),
        Ordering::Relaxed,
    );

    if let Some(dump) = &dump {
        let _ = std::fs::write(
            dump.join(format!("p{}.fc", index)),
            format!("{}\n/* verdicts\n{}*/\n", p.src, verdicts(&report)),
        );
    }

    // Inputs for every directly callable function.
    let mut r = Rng::new(seed ^ 0x1234_5678);
    let mut cases: Vec<(usize, Vec<i128>)> = Vec::new();
    for (k, f) in p.fns.iter().enumerate() {
        if f.callable {
            for args in inputs(f, &mut r, env.inputs) {
                cases.push((k, args));
            }
        }
    }
    // Counterexamples to replay, after the ordinary inputs, with the
    // explicit elements their slices need.
    let mut replays: Vec<(usize, &ContractObligation)> = Vec::new();
    let mut rows: Vec<Vec<i128>> = Vec::new();
    for ob in &report.obligations {
        let Status::Disproved { model, .. } = &ob.status else {
            continue;
        };
        stats.disproved.fetch_add(1, Ordering::Relaxed);
        // Inconclusive models, and models of a 32-bit `usize` target,
        // can't be replayed here.
        if ob.vc.as_ref().map_or(true, |q| q.result_free.is_some())
            || model.contains_key("usize_bits")
        {
            continue;
        }
        let owner = call_edge(ob).map_or(ob.function.as_str(), |(c, _)| c);
        let Some(k) = p.fns.iter().position(|f| f.name == owner && f.callable) else {
            continue;
        };
        let f = &p.fns[k];
        let args: Option<Vec<i128>> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (n, t))| {
                // A slice's length is named `s.len` (#155), its elements
                // `s[0]`, `s[1]`, ... (RFC 0012): an explicit row.
                if f.slices[i] {
                    let v: i128 = model
                        .get(&format!("{}.len", n))
                        .map_or(Some(0), |s| s.parse().ok())?;
                    if !(0..=MAX_SLICE).contains(&v) {
                        return None;
                    }
                    let row: Vec<i128> = (0..v)
                        .map(|k| {
                            model
                                .get(&format!("{}[{}]", n, k))
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0)
                        })
                        .collect();
                    if row.iter().all(|e| *e >= t.lo() && *e <= t.hi()) {
                        rows.push(row);
                        return Some(v + SLICE_PATTERN * (ROWS + rows.len() as i128 - 1));
                    }
                    return None;
                }
                let v: i128 = model.get(n).map_or(Some(0), |s| s.parse().ok())?;
                (v >= t.lo() && v <= t.hi()).then_some(v)
            })
            .collect();
        if let Some(args) = args {
            replays.push((cases.len(), ob));
            cases.push((k, args));
        }
    }

    let mut bins = Vec::new();
    let builds: Vec<(&str, &String)> = [("v1", Some(&c1)), ("v2", Some(&c2)), ("v3", c3.as_ref())]
        .into_iter()
        .filter_map(|(lvl, c)| Some((lvl, c?)))
        .collect();
    for (lvl, c) in builds {
        let prog_c = dir.join(format!("{}.c", lvl));
        std::fs::write(&prog_c, pin_lines(c)).unwrap();
        let drv_c = dir.join(format!("{}_driver.c", lvl));
        std::fs::write(&drv_c, driver(&p, &prog_c, &rows)).unwrap();
        let bin = dir.join(lvl);
        let (cc, opt) = &env.builds[0];
        compile_c(cc, opt, &drv_c, &bin);
        bins.push(bin);
    }

    let out1 = run(&bins[0], &cases);
    let out2 = run(&bins[1], &cases);
    let out3 = bins.get(2).map(|b| run(b, &cases));

    // The same V1 and V2 C under every other compiler and optimisation
    // level (#187): a difference means the C depends on something the
    // standard leaves open, or a compiler bug.
    let (cc0, opt0) = &env.builds[0];
    for (cc, opt) in &env.builds[1..] {
        for (lvl, base) in [("v1", &out1), ("v2", &out2)] {
            let bin = dir.join(format!("{}_{}_{}", lvl, cc.label, opt));
            compile_c(cc, opt, &dir.join(format!("{}_driver.c", lvl)), &bin);
            let out = run(&bin, &cases);
            stats.cross_runs.fetch_add(cases.len(), Ordering::Relaxed);
            for (i, (k, args)) in cases.iter().enumerate() {
                let (a, b) = (&base[i], &out[i]);
                let skip = |x: &Outcome| matches!(x, Outcome::Timeout | Outcome::Ub(_));
                if a != b && !skip(a) && !skip(b) {
                    problems.push(header(&format!(
                        "{}({}) at {}: {} -{} gives {:?}, {} -{} gives {:?} (cross-compiler \
                         disagreement)",
                        p.fns[*k].name,
                        args.iter()
                            .map(|a| a.to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                        lvl.to_uppercase(),
                        cc0.label,
                        opt0,
                        a,
                        cc.label,
                        opt,
                        b
                    )));
                }
            }
        }
    }

    // The VIR reference evaluator (#187) against V1, every check kept.
    if env.vir_eval {
        let fns = fastc::vir_program(&p.src, "diff.fc", VerifyLevel::V1)
            .unwrap_or_else(|e| panic!("vir_program rejected program {}: {:?}", index, e));
        let mut ev = fastc::vir::eval::Evaluator::new(&fns);
        for (i, (k, args)) in cases.iter().enumerate() {
            let f = &p.fns[*k];
            // A slice is its length, with its elements (RFC 0012).
            let mut elems = Vec::new();
            let vals: Vec<fastc::vir::eval::Value> = args
                .iter()
                .enumerate()
                .map(|(j, &a)| {
                    if f.slices[j] {
                        let (n, e) = slice_arg(a, f.params[j].1, &rows);
                        elems.push(Some(e));
                        fastc::vir::eval::Value::Int(n)
                    } else {
                        elems.push(None);
                        fastc::vir::eval::Value::Int(a)
                    }
                })
                .collect();
            let got = ev.run_with_elems(&f.name, &vals, &elems);
            let c = &out1[i];
            use fastc::vir::eval::{Outcome as E, Value as Ev};
            let agree = match (&got, c) {
                (E::Unknown(_), _) => {
                    stats.vir_unknown.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                (_, Outcome::Ub(_) | Outcome::Timeout) => continue,
                (E::Returned(Some(Ev::Int(v))), Outcome::Ok(s)) if !f.ret_opt => {
                    s.parse::<i128>().ok() == Some(*v)
                }
                (E::Returned(_), Outcome::Ok(_)) => true,
                (E::Trap, Outcome::Trap) => true,
                (E::Contract(_), Outcome::Contract(_)) => true,
                _ => false,
            };
            // The C may have stopped first at a check VIR can't state (an
            // index out of range, an `@assert` outside VIR).
            if !agree && ev.unsure() && matches!(c, Outcome::Trap | Outcome::Contract(_)) {
                stats.vir_unknown.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            stats.vir_compared.fetch_add(1, Ordering::Relaxed);
            if !agree {
                problems.push(header(&format!(
                    "{}({}): the VIR evaluator gives {:?}, the C at V1 {:?} (interpreter vs C)",
                    f.name,
                    args.iter()
                        .map(|a| a.to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    got,
                    c
                )));
            }
        }
    }
    stats
        .runs
        .fetch_add(cases.len() * bins.len(), Ordering::Relaxed);
    if out3.is_some() {
        stats.v3_builds.fetch_add(1, Ordering::Relaxed);
    }

    for (i, (k, args)) in cases.iter().enumerate() {
        let f = &p.fns[*k];
        let call = format!(
            "{}({})",
            f.name,
            args.iter()
                .map(|a| a.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let (a, b) = (&out1[i], &out2[i]);
        if let Outcome::Contract(id) = a {
            stats.checked_failures.fetch_add(1, Ordering::Relaxed);
            if let Some(why) = claimed(&p, &report, &f.name, id) {
                problems.push(header(&format!("{} at V1: {}", call, why)));
            }
        }
        // A run with undefined behaviour at V1 says nothing about V2: C
        // leaves the order of operations inside an expression open, and
        // the checks V2 removes change which operation goes first. (UB in
        // a function with a proven `@ensures` is checked below.)
        let comparable = |x: &Outcome, y: &Outcome| {
            !matches!(x, Outcome::Timeout | Outcome::Ub(_)) && *y != Outcome::Timeout
        };
        if a != b && comparable(a, b) {
            problems.push(header(&format!(
                "{} behaves differently at V1 ({:?}) and V2 ({:?})",
                call, a, b
            )));
        }
        if let Some(c) = out3.as_ref().map(|o| &o[i])
            && a != c
            && comparable(a, c)
        {
            problems.push(header(&format!(
                "{} behaves differently at V1 ({:?}) and V3 ({:?})",
                call, a, c
            )));
        }
        if let Outcome::Ub(msg) = a {
            stats.ub.fetch_add(1, Ordering::Relaxed);
            let mut kind = String::new();
            for c in msg.split("runtime error: ").nth(1).unwrap_or(msg).chars() {
                if !c.is_ascii_digit() {
                    kind.push(c);
                } else if !kind.ends_with('N') {
                    kind.push('N');
                }
            }
            let mut kinds = stats.ub_kinds.lock().unwrap();
            let e = kinds
                .entry(kind)
                .or_insert_with(|| (0, format!("program {} {}: {}", index, call, msg)));
            e.0 += 1;
            drop(kinds);
            // Safe fastC has no undefined behaviour (#148): every
            // operation is defined or traps, proven or not.
            problems.push(header(&format!(
                "{}: undefined behaviour in safe code: {}",
                call, msg
            )));
            if let Some(line) = ub_line(msg)
                && let Some(h) = p
                    .fns
                    .iter()
                    .find(|h| h.lines.0 <= line && line <= h.lines.1)
                && let Some(ens) = ensures_covers_body(&report, &h.name)
            {
                problems.push(header(&format!(
                    "{}: undefined behaviour in {} ({}) although {} was proven",
                    call, h.name, msg, ens
                )));
            }
        }
    }
    // The functions whose VCs require a clause's narrowing conversion to
    // fit, which the C doesn't check.
    let narrowing: BTreeSet<String> = if replays.is_empty() {
        BTreeSet::new()
    } else {
        fastc::vir_program(&p.src, "diff.fc", VerifyLevel::V1)
            .unwrap_or_else(|e| panic!("vir_program rejected program {}: {:?}", index, e))
            .iter()
            .filter(|f| narrowing_in_clauses(f))
            .map(|f| f.name.clone())
            .collect()
    };
    for (i, ob) in replays {
        stats.replayed.fetch_add(1, Ordering::Relaxed);
        if matches!(out1[i], Outcome::Ok(_)) {
            let (owner, callee) = call_edge(ob).unwrap_or((ob.function.as_str(), ""));
            if narrowing.contains(owner) || narrowing.contains(callee) {
                stats.replays_narrowing.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let (k, args) = &cases[i];
            problems.push(header(&format!(
                "the counterexample of {} runs cleanly: {}({:?})",
                describe(ob),
                p.fns[*k].name,
                args
            )));
        }
    }
    if !problems.is_empty() {
        let keep = workspace_root().join("target/soundness-failures");
        let _ = std::fs::create_dir_all(&keep);
        let _ = std::fs::write(keep.join(format!("p{}_{:x}.fc", index, seed)), &p.src);
    }
    problems
}

// ---------------------------------------------------------------------
// `@panics(never)` mode (#179)
// ---------------------------------------------------------------------

#[derive(Default)]
struct PanicsStats {
    programs: AtomicUsize,
    /// Functions annotated, and those whose claim was proven (after
    /// dropping the annotation from the rest, to a fixpoint).
    annotated: AtomicUsize,
    proven: AtomicUsize,
    /// Of the proven ones, those the driver calls directly, and the runs
    /// of them on inputs within their `@requires`.
    run_fns: AtomicUsize,
    runs: AtomicUsize,
    /// Inputs skipped because they violate the function's `@requires`.
    outside_requires: AtomicUsize,
}

/// `src` with `@panics(never)` on each function of `names`, written on
/// the `fn` line so no line moves.
fn with_panics_never(src: &str, names: &[&str]) -> String {
    let mut out = src.to_string();
    for f in names {
        out = out.replacen(
            &format!("\nfn {}(", f),
            &format!("\n@panics(never) fn {}(", f),
            1,
        );
    }
    out
}

/// `src` without its `@ensures`, `@assert` and `@invariant` clauses. The
/// generator writes some of them wrong on purpose, and each unproven one
/// is a trap site that fails a `@panics(never)` claim; without them, the
/// claims rest on the safety checks and call sites alone, and many more
/// of them are proven.
fn without_claims(src: &str) -> String {
    src.lines()
        .filter(|l| {
            let t = l.trim_start();
            !(t.starts_with("@ensures(")
                || t.starts_with("@assert(")
                || t.starts_with("@invariant("))
        })
        .map(|l| format!("{}\n", l))
        .collect()
}

/// Check one program in `@panics(never)` mode: every function is marked
/// `@panics(never)`; the annotation is dropped from each function whose
/// claim is not proven (and so from callers that relied on it) until
/// every remaining claim is proven. Those functions must then never trap,
/// nor hit undefined behaviour, at V1 or V2 on any input within their
/// `@requires`. Problems found, as text.
fn check_panics_program(env: &Env, stats: &PanicsStats, index: usize, seed: u64) -> Vec<String> {
    let mut p = program(seed);
    // Two programs in three lose their other claims (see `without_claims`).
    if !index.is_multiple_of(3) {
        p.src = without_claims(&p.src);
    }
    let dir = env.dir.join(format!("n{}", index));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = DischargeConfig {
        enable: true,
        cache_root: Some(dir.clone()),
        smt_rlimit: env.rlimit,
        smt_rlimit_max: None,
        ..DischargeConfig::default()
    };
    let compile = |src: &str, level| {
        fastc::compile_with_policy(
            src,
            "diff.fc",
            P10Config::relaxed(),
            &cfg,
            &VerifyPolicy::at(level),
        )
        .unwrap_or_else(|e| {
            panic!(
                "generated program {} was rejected with @panics(never): {:?}\n{}",
                index, e, src
            )
        })
    };
    let mut names: Vec<&str> = p.fns.iter().map(|f| f.name.as_str()).collect();
    stats.programs.fetch_add(1, Ordering::Relaxed);
    stats.annotated.fetch_add(names.len(), Ordering::Relaxed);
    let (src, c2, report2) = loop {
        let src = with_panics_never(&p.src, &names);
        let (c, _, report) = compile(&src, VerifyLevel::V2);
        let before = names.len();
        names.retain(|n| report.panics.iter().any(|v| v.function == *n && v.proven));
        if names.len() == before {
            break (src, c, report);
        }
    };
    if names.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
        return Vec::new();
    }
    stats.proven.fetch_add(names.len(), Ordering::Relaxed);
    let mut problems = Vec::new();
    let header = |what: &str| {
        format!(
            "program {} (seed {:#x}), @panics(never) mode: {}\n--- verdicts\n{}--- source\n{}",
            index,
            seed,
            what,
            verdicts(&report2),
            src
        )
    };
    // The verdict does not depend on the level, and a build that enforces
    // the claims accepts the program.
    let (c1, _, report1) = compile(&src, VerifyLevel::V1);
    for n in &names {
        if !report1.panics.iter().any(|v| v.function == *n && v.proven) {
            problems.push(header(&format!(
                "@panics(never) {} is proven at V2 but not at V1",
                n
            )));
        }
    }
    if let Err(e) = fastc::compile_verified(
        &src,
        "diff.fc",
        false,
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V2),
    ) {
        problems.push(header(&format!(
            "every claim is proven, yet the build rejects them: {:?}",
            e
        )));
    }

    let mut bins = Vec::new();
    for (lvl, c) in [("v1", &c1), ("v2", &c2)] {
        let prog_c = dir.join(format!("{}.c", lvl));
        std::fs::write(&prog_c, pin_lines(c)).unwrap();
        let drv_c = dir.join(format!("{}_driver.c", lvl));
        std::fs::write(&drv_c, driver(&p, &prog_c, &[])).unwrap();
        let bin = dir.join(lvl);
        let (cc, opt) = &env.builds[0];
        compile_c(cc, opt, &drv_c, &bin);
        bins.push(bin);
    }
    let mut r = Rng::new(seed ^ 0x0179_0179);
    let mut cases: Vec<(usize, Vec<i128>)> = Vec::new();
    for (k, f) in p.fns.iter().enumerate() {
        if f.callable && names.contains(&f.name.as_str()) {
            stats.run_fns.fetch_add(1, Ordering::Relaxed);
            for args in inputs(f, &mut r, env.inputs) {
                cases.push((k, args));
            }
        }
    }
    if cases.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
        return problems;
    }
    let out1 = run(&bins[0], &cases);
    let out2 = run(&bins[1], &cases);
    for (i, (k, args)) in cases.iter().enumerate() {
        let f = &p.fns[*k];
        // An input outside the `@requires` stops at the entry check (at
        // V1 every check stays): the claim says nothing about it.
        let own_requires = |id: &str| {
            id.starts_with("refinement")
                || report1.obligations.iter().any(|o| {
                    o.kind == ObligationKind::Requires && o.function == f.name && o.id == id
                })
        };
        if matches!(&out1[i], Outcome::Contract(id) if own_requires(id)) {
            stats.outside_requires.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        stats.runs.fetch_add(2, Ordering::Relaxed);
        let call = format!(
            "{}({})",
            f.name,
            args.iter()
                .map(|a| a.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        for (lvl, o) in [("V1", &out1[i]), ("V2", &out2[i])] {
            // Termination is outside the claim.
            if matches!(o, Outcome::Ok(_) | Outcome::Timeout) {
                continue;
            }
            problems.push(header(&format!(
                "{} is proven @panics(never) and its @requires hold, but at {} it ended with {:?}",
                call, lvl, o
            )));
        }
    }
    if !problems.is_empty() {
        let keep = workspace_root().join("target/soundness-failures");
        let _ = std::fs::create_dir_all(&keep);
        let _ = std::fs::write(keep.join(format!("n{}_{:x}.fc", index, seed)), &src);
    }
    let _ = std::fs::remove_dir_all(&dir);
    problems
}

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| {
            let v = v.trim();
            match v.strip_prefix("0x") {
                Some(h) => u64::from_str_radix(h, 16).ok(),
                None => v.parse().ok(),
            }
        })
        .unwrap_or(default)
}

fn program_seed(base: u64, index: usize) -> u64 {
    let mut r = Rng::new(base ^ (index as u64).wrapping_mul(0xa076_1d64_78bd_642f));
    r.next()
}

// Partition global indices, not seeds: both modes must generate the same
// source and use the same mode choices as an unsharded reproduction.
fn program_indices(programs: usize, only: Option<usize>, shard: Option<&str>) -> Vec<usize> {
    if let Some(i) = only {
        return vec![i];
    }
    let Some(spec) = shard else {
        return (0..programs).collect();
    };
    let (index, count) = spec
        .split_once('/')
        .and_then(|(i, n)| Some((i.parse::<usize>().ok()?, n.parse::<usize>().ok()?)))
        .expect("FASTC_SOUNDNESS_SHARD must be index/count");
    assert!(
        index < count && count <= programs,
        "expected 0 <= shard index < shard count <= programs, got {spec} for {programs} programs"
    );
    (index..programs).step_by(count).collect()
}

#[test]
fn shards_partition_the_original_indices() {
    for (n, count) in [(1, 1), (8, 8), (67, 8), (1000, 32), (3000, 32)] {
        let mut all = Vec::new();
        for i in 0..count {
            let indices = program_indices(n, None, Some(&format!("{i}/{count}")));
            assert_eq!(indices[0], i);
            all.extend(indices);
        }
        all.sort_unstable();
        assert_eq!(all, program_indices(n, None, None));
    }
    assert_eq!(program_indices(6, Some(73), Some("0/2")), [73]);
}

#[test]
#[should_panic(expected = "shard index")]
fn invalid_shard_cannot_silently_pass() {
    program_indices(100, None, Some("8/8"));
}

#[test]
fn proven_obligations_never_fail_at_runtime() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let ccs = c_compilers(tmp.path());
    if ccs.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let opts = opt_levels();
    let builds: Vec<(Cc, String)> = ccs
        .iter()
        .flat_map(|cc| opts.iter().map(move |o| (cc.clone(), o.clone())))
        .collect();
    let programs = env_num("FASTC_SOUNDNESS_PROGRAMS", 6) as usize;
    let base = env_num("FASTC_SOUNDNESS_SEED", 0x005e_ed93);
    let only = std::env::var("FASTC_SOUNDNESS_ONLY")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let jobs = env_num(
        "FASTC_SOUNDNESS_JOBS",
        std::thread::available_parallelism().map_or(4, |n| n.get()) as u64,
    )
    .max(1) as usize;
    let env = Env {
        // Far below fastc's default: counterexample minimisation on 64-bit
        // nonlinear queries spends all of it, and random programs have
        // many. The long mode raises it.
        rlimit: env_num("FASTC_SOUNDNESS_RLIMIT", 500_000),
        builds,
        vir_eval: env_num("FASTC_SOUNDNESS_VIR", 1) != 0,
        inputs: env_num("FASTC_SOUNDNESS_INPUTS", 32) as usize,
        dir: tmp.path().to_path_buf(),
    };
    for cc in &ccs {
        if !cc.ubsan {
            eprintln!(
                "note: {} has no UBSan; undefined behaviour goes undetected there",
                cc.label
            );
        }
    }
    let shard = std::env::var("FASTC_SOUNDNESS_SHARD").ok();
    let indices = program_indices(programs, only, shard.as_deref());
    let next = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    let stats = Stats::default();
    let problems: Mutex<Vec<String>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs.min(indices.len()) {
            s.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = indices.get(n) else { break };
                    let found = check_program(&env, &stats, i, program_seed(base, i));
                    let _ = std::fs::remove_dir_all(env.dir.join(format!("p{}", i)));
                    problems.lock().unwrap().extend(found);
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    if shard.is_some() && (done.is_multiple_of(10) || done == indices.len()) {
                        eprintln!(
                            "soundness: finished {done}/{} programs (last index {i})",
                            indices.len()
                        );
                    }
                }
            });
        }
    });
    let g = |a: &AtomicUsize| a.load(Ordering::Relaxed);
    eprintln!(
        "soundness: {} programs ({} with a V3 build), {} obligations ({} proven, {} by intervals, \
         {} disproved, {} call sites counted), {} safety checks removed ({} slice bounds, {} shifts), \
         {} runs, {} contract failures checked, {} counterexamples replayed ({} through a \
         narrowing conversion in a clause), {} UB reports; \
         {} runs under {} other compiler/optimisation builds; {} inputs compared with the VIR \
         evaluator ({} undecided)",
        g(&stats.programs),
        g(&stats.v3_builds),
        g(&stats.obligations),
        g(&stats.proven),
        g(&stats.interval),
        g(&stats.disproved),
        g(&stats.call_sites),
        g(&stats.checks_proven),
        g(&stats.slice_bounds_proven),
        g(&stats.shifts_proven),
        g(&stats.runs),
        g(&stats.checked_failures),
        g(&stats.replayed),
        g(&stats.replays_narrowing),
        g(&stats.ub),
        g(&stats.cross_runs),
        env.builds.len() - 1,
        g(&stats.vir_compared),
        g(&stats.vir_unknown),
    );
    for (kind, (n, example)) in stats.ub_kinds.lock().unwrap().iter() {
        eprintln!("  UB x{}: {}\n    e.g. {}", n, kind, example);
    }
    let problems = problems.into_inner().unwrap();
    assert!(
        problems.is_empty(),
        "{} soundness problem(s):\n\n{}",
        problems.len(),
        problems.join("\n=====\n")
    );
    if only.is_none() {
        assert!(
            g(&stats.proven) >= indices.len(),
            "the generator proves too little to test anything"
        );
    }
}

/// `@panics(never)` mode (#179): a function whose claim is proven never
/// traps on an input within its `@requires`. Same environment knobs as
/// `proven_obligations_never_fail_at_runtime` (`FASTC_SOUNDNESS_PANICS_PROGRAMS`
/// sets the number of programs; default 8).
#[test]
fn proven_never_panics_functions_never_trap() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    // The first compiler and optimisation level asked for; the other ones
    // are the main mode's business.
    let Some(cc) = c_compilers(tmp.path()).into_iter().next() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let opt = opt_levels()
        .into_iter()
        .next()
        .unwrap_or_else(|| "O0".into());
    let programs = env_num(
        "FASTC_SOUNDNESS_PANICS_PROGRAMS",
        env_num("FASTC_SOUNDNESS_PROGRAMS", 8),
    ) as usize;
    let base = env_num("FASTC_SOUNDNESS_SEED", 0x0179_5eed);
    let only = std::env::var("FASTC_SOUNDNESS_ONLY")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let jobs = env_num(
        "FASTC_SOUNDNESS_JOBS",
        std::thread::available_parallelism().map_or(4, |n| n.get()) as u64,
    )
    .max(1) as usize;
    let env = Env {
        rlimit: env_num("FASTC_SOUNDNESS_RLIMIT", 500_000),
        builds: vec![(cc, opt)],
        inputs: env_num("FASTC_SOUNDNESS_INPUTS", 32) as usize,
        vir_eval: false,
        dir: tmp.path().to_path_buf(),
    };
    let shard = std::env::var("FASTC_SOUNDNESS_SHARD").ok();
    let indices = program_indices(programs, only, shard.as_deref());
    let next = AtomicUsize::new(0);
    let stats = PanicsStats::default();
    let problems: Mutex<Vec<String>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs.min(indices.len()) {
            s.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = indices.get(n) else { break };
                    let found = check_panics_program(&env, &stats, i, program_seed(base, i));
                    problems.lock().unwrap().extend(found);
                }
            });
        }
    });
    let g = |a: &AtomicUsize| a.load(Ordering::Relaxed);
    eprintln!(
        "soundness (@panics(never)): {} programs, {} functions annotated, {} proven never to \
         panic ({} run directly), {} runs within @requires, {} inputs outside @requires skipped{}",
        g(&stats.programs),
        g(&stats.annotated),
        g(&stats.proven),
        g(&stats.run_fns),
        g(&stats.runs),
        g(&stats.outside_requires),
        if env.builds[0].0.ubsan {
            ""
        } else {
            " (no UBSan)"
        },
    );
    let problems = problems.into_inner().unwrap();
    assert!(
        problems.is_empty(),
        "{} soundness problem(s):\n\n{}",
        problems.len(),
        problems.join("\n=====\n")
    );
    if only.is_none() {
        assert!(
            g(&stats.proven) > 0 && g(&stats.runs) > 0,
            "the mode is vacuous: no generated function was proven never to panic and run"
        );
    }
}

/// Program 276 of 300 at the CI seed, minimised: the counterexamples of
/// `f`'s goals include inputs where only the clause's `cast(i8, ..)` is
/// out of range (`y = -126`), which the C wraps, so they run cleanly.
/// [`narrowing_in_clauses`] marks `f`, whose counterexamples are then not
/// replayed, and not `g`, whose conversions always fit, nor `h`, whose
/// narrowing conversion is in code (an unknown value when out of range,
/// #247), not in a clause.
#[test]
fn narrowing_conversions_in_clauses_are_found() {
    let src = "@ensures(result != 0)\n\
               fn f(y: i8, z: i8) -> usize {\n\
               if (!((y / z) >= cast(i8, 6))) {\n\
               @assert(((z / cast(i8, 2)) * cast(i8, 2)) <= z);\n\
               }\n\
               @assert(cast(i8, cast(u32, y)) == y);\n\
               return cast(usize, y);\n\
               }\n\
               fn g(y: i8) -> i64 {\n\
               @assert(cast(i64, cast(i32, y)) == cast(i64, y));\n\
               return cast(i64, y);\n\
               }\n\
               fn h(y: i8) -> i8 {\n\
               let t: i8 = cast(i8, cast(u32, y));\n\
               return t;\n\
               }\n\
               fn main() -> i32 { return 0; }\n";
    let fns = fastc::vir_program(src, "diff.fc", VerifyLevel::V1).expect("lowers");
    let marked: Vec<&str> = fns
        .iter()
        .filter(|f| narrowing_in_clauses(f))
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(marked, ["f"]);
}

/// The generator itself: every program it writes is accepted (no Z3 or C
/// compiler needed).
#[test]
fn generated_programs_compile() {
    for i in 0..20 {
        let seed = program_seed(1, i);
        let p = program(seed);
        if let Err(e) = fastc::compile_with_policy(
            &p.src,
            "diff.fc",
            P10Config::relaxed(),
            &DischargeConfig::default(),
            &VerifyPolicy::default(),
        ) {
            panic!(
                "program {} (seed {:#x}) rejected: {:?}\n{}",
                i, seed, e, p.src
            );
        }
    }
}

/// RFC 0010: a generated program rewritten into the compact form by
/// `fastc fmt --compact` is the same program. It compiles to the same C
/// (`#line` directives aside), and with Z3 on PATH every obligation gets
/// the same ID, goal and status.
#[test]
fn generated_programs_are_the_same_in_compact_form() {
    let smt = fastc::discharge::SmtBackend::detect().is_available();
    let programs = env_num("FASTC_SOUNDNESS_PROGRAMS", 6) as usize;
    let base = env_num("FASTC_SOUNDNESS_SEED", 0x005e_ed93);
    let tmp = tempfile::tempdir().unwrap();
    let no_lines = |c: &str| -> String {
        c.lines()
            .filter(|l| !l.starts_with("#line"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut rewritten = 0;
    for i in 0..programs {
        let seed = program_seed(base, i);
        let p = program(seed);
        let long = fastc::fmt::format(&p.src, "diff.fc").unwrap();
        let compact = fastc::fmt::format_compact(&p.src, "diff.fc").unwrap();
        if compact != long {
            rewritten += 1;
        }
        let build = |src: &str, which: &str| {
            let cfg = DischargeConfig {
                enable: smt,
                cache_root: Some(tmp.path().join(format!("{i}-{which}"))),
                ..DischargeConfig::default()
            };
            fastc::compile_with_policy(
                src,
                "diff.fc",
                P10Config::relaxed(),
                &cfg,
                &VerifyPolicy::at(VerifyLevel::V2),
            )
            .unwrap_or_else(|e| panic!("program {i} (seed {seed:#x}), {which}: {e:?}\n{src}"))
        };
        let (c_long, _, r_long) = build(&long, "long");
        let (c_compact, _, r_compact) = build(&compact, "compact");
        assert_eq!(
            no_lines(&c_long),
            no_lines(&c_compact),
            "program {i} (seed {seed:#x}): the C differs\n{compact}"
        );
        assert_eq!(
            verdicts(&r_long),
            verdicts(&r_compact),
            "program {i} (seed {seed:#x}): the verdicts differ\n{compact}"
        );
    }
    assert!(rewritten > 0, "fmt --compact rewrote none of the programs");
}

/// What `fastc::vir::eval` answered, in the format of the formal
/// evaluator's driver (`formal/driver/main.ml`).
fn formal_line(o: &fastc::vir::eval::Outcome, unsure: bool) -> String {
    use fastc::vir::eval::{Outcome as E, Value as V};
    let base = match o {
        E::Returned(None) => "returned none".to_string(),
        E::Returned(Some(V::Int(v))) => format!("returned int {}", v),
        E::Returned(Some(V::Bool(b))) => format!("returned bool {}", b),
        // A result is a length, never the elements (RFC 0012).
        E::Returned(Some(V::Arr(_))) => unreachable!("a function returned elements"),
        // The generated programs have no floats (RFC 0020), and the formal
        // semantics none either.
        E::Returned(Some(V::Float(..))) => unreachable!("a generated function returned a float"),
        E::Trap => "trap".to_string(),
        E::Contract(_) => "contract".to_string(),
        E::AssumeFailed(_) => "assume_failed".to_string(),
        E::Unknown(_) => "unknown".to_string(),
    };
    if unsure {
        format!("{} unsure", base)
    } else {
        base
    }
}

/// The evaluator extracted from the formal semantics of VIR (`formal/`,
/// #234), which is proven sound for that semantics, agrees with
/// `fastc::vir::eval` on every run of the generated programs: the same
/// outcome, value and `unsure` flag, `unknown` included. It needs the
/// extracted evaluator (`make -C formal evaluator`, then
/// `FASTC_FORMAL_EVAL=formal/_build/vir_eval`; see `formal/README.md`)
/// and skips without it. No C compiler or Z3 is involved.
/// `FASTC_FORMAL_PROGRAMS` sets the number of programs (default 200).
/// Functions with slice elements or quantifiers (RFC 0012), which the
/// formal semantics doesn't have yet, and their callers are not run
/// (`fastc::vir::sexp::beyond_the_semantics`).
#[test]
fn formal_evaluator_agrees_with_vir_eval() {
    let Some(bin) = std::env::var_os("FASTC_FORMAL_EVAL") else {
        eprintln!("skipping: FASTC_FORMAL_EVAL is not set (see formal/README.md)");
        return;
    };
    let programs = env_num("FASTC_FORMAL_PROGRAMS", 200) as usize;
    evaluator_agrees_with_vir_eval(&bin, "formal evaluator", programs);
}

/// The same differential test for the HOL4 port of the semantics
/// (`formal-hol4/`, #234 M1): its evaluator, run by evaluation in the
/// logic (`EVAL`) and proven sound for the HOL4 semantics
/// (`virExecSoundTheory.xrun_sound`), agrees with `fastc::vir::eval` on
/// every run of the same programs as the Rocq test above. It needs the
/// driver (`formal-hol4/vir_eval`, built by `formal-hol4/check.sh`; see
/// `formal-hol4/README.md`) in `FASTC_HOL4_EVAL`, and skips without it.
/// `FASTC_HOL4_PROGRAMS` sets the number of programs (default 200).
#[test]
fn hol4_evaluator_agrees_with_vir_eval() {
    let Some(bin) = std::env::var_os("FASTC_HOL4_EVAL") else {
        eprintln!("skipping: FASTC_HOL4_EVAL is not set (see formal-hol4/README.md)");
        return;
    };
    let programs = env_num("FASTC_HOL4_PROGRAMS", 200) as usize;
    evaluator_agrees_with_vir_eval(&bin, "HOL4 evaluator", programs);
}

/// Run the generated programs through `fastc::vir::eval` and through the
/// formal evaluator `bin` (the driver protocol of `formal/driver/main.ml`),
/// and require the same answer on every run.
fn evaluator_agrees_with_vir_eval(bin: &std::ffi::OsStr, what: &str, programs: usize) {
    let base = env_num("FASTC_SOUNDNESS_SEED", 0x005e_ed93);
    let budget = env_num("FASTC_SOUNDNESS_INPUTS", 32) as usize;
    let (mut runs, mut decided, mut beyond_fns) = (0usize, 0usize, 0usize);
    let mut problems = Vec::new();
    for index in 0..programs {
        let seed = program_seed(base, index);
        let p = program(seed);
        let fns = fastc::vir_program(&p.src, "diff.fc", VerifyLevel::V1)
            .unwrap_or_else(|e| panic!("vir_program rejected program {}: {:?}", index, e));
        let mut ev = fastc::vir::eval::Evaluator::new(&fns);
        let mut input = fastc::vir::sexp::program(&fns);
        let beyond = fastc::vir::sexp::beyond_the_semantics(&fns);
        let mut expected = Vec::new();
        let mut r = Rng::new(seed ^ 0x1234_5678);
        for f in &p.fns {
            let args_list = inputs(f, &mut r, budget);
            if beyond.contains(&f.name) {
                beyond_fns += 1;
                continue;
            }
            for args in args_list {
                let vals: Vec<fastc::vir::eval::Value> = args
                    .iter()
                    .map(|&a| fastc::vir::eval::Value::Int(a))
                    .collect();
                let got = ev.run(&f.name, &vals);
                let shown: Vec<String> = args.iter().map(|a| a.to_string()).collect();
                let _ = writeln!(input, "(run \"{}\" ({}))", f.name, shown.join(" "));
                expected.push((
                    format!("{}({})", f.name, shown.join(", ")),
                    formal_line(&got, ev.unsure()),
                ));
            }
        }
        let mut child = Command::new(bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("can't run {:?}: {}", bin, e));
        let mut stdin = child.stdin.take().unwrap();
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let out = child.wait_with_output().unwrap();
        writer.join().unwrap().unwrap();
        assert!(
            out.status.success(),
            "the {} failed on program {}: {}\n{}",
            what,
            index,
            String::from_utf8_lossy(&out.stderr),
            p.src
        );
        let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(
            lines.len(),
            expected.len(),
            "program {}: the {} answered {} runs of {}",
            index,
            what,
            lines.len(),
            expected.len()
        );
        for ((call, want), got) in expected.iter().zip(&lines) {
            runs += 1;
            if !want.starts_with("unknown") {
                decided += 1;
            }
            if want != got {
                problems.push(format!(
                    "program {} (seed {:#x}): {}: vir::eval gives `{}`, the {} `{}`",
                    index, seed, call, want, what, got
                ));
            }
        }
        if problems.len() > 20 {
            break;
        }
    }
    eprintln!(
        "{}: {} runs over {} programs, {} decided by both, {} disagreements; \
         {} functions with slice elements or quantifiers not run",
        what,
        runs,
        programs,
        decided,
        problems.len(),
        beyond_fns
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------
// The Pancake backend (#234, M0)
// ---------------------------------------------------------------------

/// The roots (functions no generated code calls) whose bodies, and every
/// callee's, the Pancake backend compiles, with their cases: `main`
/// runs each case's call through `pk_show_*`. Roots the backend refuses
/// are left out, with whatever calls them.
struct PancakeCases {
    src: String,
    out: fastc::pancake::Output,
    /// Per case: the root's index in the program, and its arguments.
    cases: Vec<(usize, Vec<i128>)>,
    candidates: usize,
    kept: usize,
}

fn pancake_cases(p: &Program, seed: u64, budget: usize) -> Option<PancakeCases> {
    let base = p
        .src
        .strip_suffix("fn main() -> i32 {\n    return 0;\n}\n")
        .expect("the generated main");
    let mut r = Rng::new(seed ^ 0x9a9c_a4e5);
    // Roots with integer and bool parameters and results only.
    let mut active: Vec<usize> = (0..p.fns.len())
        .filter(|&i| {
            let f = &p.fns[i];
            f.callable && !f.ret_opt && !f.slices.iter().any(|s| *s)
        })
        .collect();
    let candidates = active.len();
    let inputs: BTreeMap<usize, Vec<Vec<i128>>> = active
        .iter()
        .map(|&i| {
            let f = &p.fns[i];
            // VIR models a `usize` constant only below 2^32.
            let ins = inputs(f, &mut r, budget)
                .into_iter()
                .filter(|args| {
                    args.iter()
                        .zip(&f.params)
                        .all(|(v, (_, t))| !t.size || *v <= u32::MAX as i128)
                })
                .collect();
            (i, ins)
        })
        .collect();
    loop {
        if active.is_empty() {
            return None;
        }
        let mut consts = String::new();
        let mut bodies = Vec::new();
        let mut cases = Vec::new();
        for &i in &active {
            let f = &p.fns[i];
            for args in &inputs[&i] {
                let k = cases.len();
                let mut names = Vec::new();
                for (j, ((_, t), v)) in f.params.iter().zip(args).enumerate() {
                    let name = format!("PK_A{k}_{j}");
                    let _ = writeln!(
                        consts,
                        "const {name}: {} = {};",
                        t.name(),
                        pancake_support::const_init(*v, t.lo())
                    );
                    names.push(name);
                }
                let call = format!("{}({})", f.name, names.join(", "));
                bodies.push(match f.ret {
                    Some(t) => format!(
                        "        let pk_r{k}: {0} = {call};\n        pk_show_{0}(pk_r{k});\n",
                        t.name()
                    ),
                    None => format!("        {call};\n        pk_show_void();\n"),
                });
                cases.push((i, args.clone()));
            }
        }
        let src = format!(
            "{base}{consts}\n{}",
            pancake_support::dispatch_main(&bodies)
        );
        match pancake_support::lower_pancake(&src, "diff.fc") {
            Ok(out) => {
                return Some(PancakeCases {
                    src,
                    out,
                    cases,
                    candidates,
                    kept: active.len(),
                });
            }
            Err(e) => {
                let msg = format!("{e}");
                let refused = msg
                    .split("(in `")
                    .nth(1)
                    .and_then(|r| r.split("`)").next())
                    .map(|f| f.replace("::", "__"))
                    .unwrap_or_else(|| panic!("seed {seed:#x}: refused: {msg}\n{src}"));
                // Leave out every root that is, or reaches, the refused
                // function.
                let reaches = |root: usize| {
                    let mut seen = BTreeSet::new();
                    let mut work = vec![p.fns[root].name.clone()];
                    while let Some(n) = work.pop() {
                        if n == refused {
                            return true;
                        }
                        if seen.insert(n.clone())
                            && let Some(f) = p.fns.iter().find(|f| f.name == n)
                        {
                            work.extend(f.calls.keys().cloned());
                        }
                    }
                    false
                };
                let before = active.len();
                active.retain(|&i| !reaches(i));
                assert!(
                    active.len() < before,
                    "seed {seed:#x}: the backend refused `{refused}`, which no root reaches: \
                     {msg}\n{src}"
                );
            }
        }
    }
}

/// The generated programs, through the C backend and the Pancake backend
/// (#234): for every root in the fragment, on boundary and random inputs,
/// the same output, exit code, and trap or not. Which inputs stop the run
/// (a trap, a failed contract) is predicted by the VIR reference evaluator
/// (#187); the others run in one batch per program, and up to 40 of the
/// stopping ones per function one by one. Needs the `pancake`
/// compiler (see `pancake_support`).
#[test]
fn pancake_backend_agrees_on_generated_programs() {
    if pancake_support::pancake("pancake_backend_agrees_on_generated_programs").is_none() {
        return;
    }
    let programs = env_num("FASTC_SOUNDNESS_PROGRAMS", 6) as usize;
    let base = env_num("FASTC_SOUNDNESS_SEED", 0x005e_ed93);
    let budget = env_num("FASTC_SOUNDNESS_INPUTS", 32) as usize;
    let jobs = env_num(
        "FASTC_SOUNDNESS_JOBS",
        std::thread::available_parallelism().map_or(4, |n| n.get()) as u64,
    )
    .max(1) as usize;
    let tmp = tempfile::tempdir().unwrap();
    let next = AtomicUsize::new(0);
    let totals = Mutex::new((0usize, 0usize, 0usize, 0usize, 0usize));
    std::thread::scope(|sc| {
        for _ in 0..jobs.min(programs.max(1)) {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= programs {
                        break;
                    }
                    let seed = program_seed(base, i);
                    let p = program(seed);
                    let Some(pc) = pancake_cases(&p, seed, budget) else {
                        let mut t = totals.lock().unwrap();
                        t.0 += 1;
                        t.1 += p.fns.iter().filter(|f| f.callable).count();
                        continue;
                    };
                    let dir = tmp.path().join(format!("p{i}"));
                    std::fs::create_dir_all(&dir).unwrap();
                    let c = pancake_support::build_c(&pc.src, "diff.fc", &dir, "prog");
                    let pk = pancake_support::link_pancake(&pc.out, &dir, "prog");
                    let fns = fastc::vir_program(&pc.src, "diff.fc", VerifyLevel::V2).unwrap();
                    let mut ev = fastc::vir::eval::Evaluator::new(&fns);
                    let mut batch = Vec::new();
                    let mut stops: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
                    for (k, (root, args)) in pc.cases.iter().enumerate() {
                        let vals: Vec<fastc::vir::eval::Value> = args
                            .iter()
                            .map(|v| fastc::vir::eval::Value::Int(*v))
                            .collect();
                        match ev.run(&p.fns[*root].name, &vals) {
                            fastc::vir::eval::Outcome::Returned(_) if !ev.unsure() => batch.push(k),
                            _ => stops.entry(*root).or_default().push(k),
                        }
                    }
                    let mut stdin = String::new();
                    for k in &batch {
                        let _ = writeln!(stdin, "{k}");
                    }
                    stdin.push_str("-1\n");
                    let limit = std::time::Duration::from_secs(60);
                    let a = pancake_support::run(&c, &stdin, limit);
                    let b = pancake_support::run(&pk, &stdin, limit);
                    let la: Vec<&str> = a.stdout.lines().collect();
                    let lb: Vec<&str> = b.stdout.lines().collect();
                    for (n, k) in batch.iter().enumerate() {
                        let (root, args) = &pc.cases[*k];
                        assert_eq!(
                            la.get(n),
                            lb.get(n),
                            "program {i} (seed {seed:#x}): {}{args:?}: C and Pancake \
                             differ\n{}",
                            p.fns[*root].name,
                            pc.src
                        );
                    }
                    assert_eq!(
                        a, b,
                        "program {i} (seed {seed:#x}): the batch runs differ\n{}",
                        pc.src
                    );
                    let mut stopped = 0;
                    for ks in stops.values() {
                        for k in ks.iter().take(40) {
                            let (root, args) = &pc.cases[*k];
                            let input = format!("{k}\n-1\n");
                            let a = pancake_support::run(&c, &input, limit);
                            let b = pancake_support::run(&pk, &input, limit);
                            assert_eq!(
                                a, b,
                                "program {i} (seed {seed:#x}): {}{args:?}: C and Pancake \
                                 differ\n{}",
                                p.fns[*root].name, pc.src
                            );
                            stopped += 1;
                        }
                    }
                    let mut t = totals.lock().unwrap();
                    t.0 += 1;
                    t.1 += pc
                        .candidates
                        .max(p.fns.iter().filter(|f| f.callable).count());
                    t.2 += pc.kept;
                    t.3 += batch.len();
                    t.4 += stopped;
                }
            });
        }
    });
    let (progs, roots, kept, cases, stopped) = *totals.lock().unwrap();
    eprintln!(
        "pancake: {progs} programs; {kept} of {roots} root functions in the fragment; \
         {cases} returning inputs and {stopped} stopping ones compared"
    );
    assert!(
        programs == 0 || kept > 0,
        "no generated function was in the Pancake fragment"
    );
}
