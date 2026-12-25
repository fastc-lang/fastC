//! Verifier fault injection (#186): plausible verifier bugs, planted one
//! at a time, to measure how many of them the test suites catch.
//!
//! Each fault is a named point in the verifier (`discharge/`, `vir/`,
//! `refine.rs`) or in check removal (`lower/`) guarded by
//! [`active`]`("name")`. With the `fault-injection` cargo feature, the
//! environment variable `FASTC_FAULT` selects at most one fault, and the
//! guarded code then does the wrong thing on purpose. Without the
//! feature, [`active`] is a constant `false` and every fault compiles
//! away: release binaries never contain one, and the feature refuses to
//! build without debug assertions (use `--profile faults`, which has
//! them, for a fast build).
//!
//! `scripts/fault_injection.py` runs the suites once per fault and
//! reports the kill rate; see `docs/soundness-record.md`.

#[cfg(all(feature = "fault-injection", not(debug_assertions)))]
compile_error!(
    "the `fault-injection` feature plants verifier bugs; it is for test builds only \
     (build with `--profile faults` or a debug profile, never `--release`)"
);

/// Every fault: its name, the layer it lives in, and what it breaks.
/// `scripts/fault_injection.py` runs each, and a unit test checks that
/// every name here is used in the source and the other way round.
pub const FAULTS: &[(&str, &str, &str)] = &[
    // --- SMT encoding (discharge/bv.rs)
    (
        "bv-signed-cmp-unsigned",
        "smt",
        "signed comparisons encoded as unsigned ones",
    ),
    ("bv-lt-as-le", "smt", "`<` encoded as `<=` (off by one)"),
    (
        "bv-mul-overflow-narrow",
        "smt",
        "signed `*` overflow fact computed one bit wider instead of double width",
    ),
    (
        "bv-add-overflow-dropped",
        "smt",
        "signed `+` never traps in the encoding",
    ),
    (
        "bv-div-min-minus-one",
        "smt",
        "signed `MIN / -1` is not a trap",
    ),
    (
        "bv-div-zero-dropped",
        "smt",
        "unsigned division by zero is not a trap",
    ),
    (
        "bv-narrowing-cast-defined",
        "smt",
        "a narrowing conversion to a signed type in a clause counts as defined (wraps) when it doesn't fit",
    ),
    (
        "bv-cast-sign-extend",
        "smt",
        "widening a signed value zero-extends it",
    ),
    (
        "bv-usize-no-wrap32",
        "smt",
        "`usize` arithmetic does not wrap at 32 bits in the 32-bit world",
    ),
    (
        "bv-shift-count-off-by-one",
        "smt",
        "a shift count equal to the width is accepted",
    ),
    (
        "bv-shl-signed-overflow-dropped",
        "smt",
        "a signed `<<` that overflows is not a trap",
    ),
    (
        "bv-shr-logical",
        "smt",
        "signed `>>` encoded as a logical shift",
    ),
    (
        "bv-short-circuit-unguarded",
        "smt",
        "trap facts of the right side of `&&` / `||` assumed unguarded",
    ),
    (
        "bv-neg-min-defined",
        "smt",
        "negating the minimum is not undefined",
    ),
    // --- VC generation (vir/vc.rs) and the SMT driver (discharge/smt.rs)
    (
        "vc-else-assumes-cond",
        "vc",
        "the `else` branch assumes the condition instead of its negation",
    ),
    (
        "vc-callsite-skipped",
        "vc",
        "a call-site obligation is `true` (the callee's precondition is never required)",
    ),
    (
        "vc-bounds-goal-true",
        "vc",
        "a bounds check's goal is `true` (removed without a proof)",
    ),
    (
        "vc-subrange-goal-true",
        "vc",
        "a sub-slice's check `lo <= hi <= len` is `true` (removed without a proof, RFC 0022)",
    ),
    (
        "vc-ghost-traps-assumed",
        "vc",
        "ghost code's traps are assumed, as if it always ran",
    ),
    (
        "vc-loop-no-havoc",
        "vc",
        "a loop does not havoc the variables it changes",
    ),
    (
        "vc-break-true",
        "vc",
        "`break` leads to `true` instead of the code after the loop",
    ),
    (
        "vc-void-falloff-true",
        "vc",
        "falling off the end of a void function satisfies every `@ensures`",
    ),
    (
        "vc-usize-64-only",
        "vc",
        "queries about `usize` are asked only in the 64-bit world",
    ),
    (
        "vc-goal-traps-dropped",
        "vc",
        "a goal's own trap facts are not required",
    ),
    (
        "smt-unknown-is-unsat",
        "smt",
        "Z3's `unknown` is read as `unsat` (proven)",
    ),
    // --- Quantifiers and slice elements (RFC 0012)
    (
        "bv-select-bounds-dropped",
        "smt",
        "an element read or write `at(s, i)` has no `i < s.len` trap fact",
    ),
    (
        "bv-select-index-le",
        "smt",
        "an element index equal to the length is in bounds",
    ),
    (
        "bv-quant-range-inclusive",
        "smt",
        "a quantifier's range `lo..hi` includes `hi`",
    ),
    (
        "bv-quant-forall-as-exists",
        "smt",
        "`forall` is encoded as `exists` and the other way round",
    ),
    (
        "bv-quant-body-traps-dropped",
        "smt",
        "a quantified goal need not be trap-free for every index",
    ),
    (
        "bv-skolem-shared",
        "smt",
        "every assumption of one `exists` shares one skolem constant",
    ),
    (
        "bv-assumed-exists-instantiated",
        "smt",
        "an assumed `exists` is taken to hold at one of the candidate indexes",
    ),
    (
        "vc-unmodelled-elems-kept",
        "vc",
        "an unmodelled body's `@ensures` reads the slices' elements as they were on entry",
    ),
    (
        "smt-instantiated-sat-is-final",
        "smt",
        "a model of a query that instantiated a quantifier is a counterexample (no exact retry)",
    ),
    (
        "iv-select-unchecked",
        "interval",
        "an element read in a goal is assumed in bounds",
    ),
    (
        "lower-store-keeps-aliases",
        "vir-lower",
        "a store into one slice keeps the elements of every other slice (no aliasing)",
    ),
    // --- Vectors and strings in specs (vir/lower.rs, lower/mod.rs, RFC 0017)
    (
        "lower-views-always-stable",
        "vir-lower",
        "a vector or string parameter's view is stable even when the function can write it",
    ),
    (
        "lower-views-mref-harmless",
        "vir-lower",
        "a slice or any `mref` parameter is taken as disjoint from a vector or string view",
    ),
    (
        "lower-prelude-reads-unknown",
        "vir-lower",
        "`vec::get` / `str::byte_at` of a view return an unknown value (completeness only)",
    ),
    (
        "lower-untyped-requires-off",
        "vir-lower",
        "a monomorphized prelude function's vector `@requires` are not lowered (completeness)",
    ),
    (
        "lower-rebound-container-len-kept",
        "vir-lower",
        "a reassigned `ref(Vec)` parameter keeps its entry length",
    ),
    (
        "elim-container-at-unchecked",
        "check-removal",
        "`at(v, i)` of a vector in a contract clause reads without its bounds check",
    ),
    (
        "lower-call-keeps-elems",
        "vir-lower",
        "a call keeps the elements of every slice (callees never write them)",
    ),
    // --- Stateful code (vir/lower.rs, #271)
    (
        "vir-address-through-deref-refused",
        "vir-lower",
        "`addr(deref(p).f)` leaves the body unmodelled (completeness)",
    ),
    (
        "lower-nested-call-args-refused",
        "vir-lower",
        "a call argument that is a call of an unmodelled type leaves the body unmodelled (completeness)",
    ),
    (
        "lower-call-arg-address-refused",
        "vir-lower",
        "`f(addrm(x))` of a modelled local leaves the body unmodelled (completeness)",
    ),
    (
        "lower-lent-locals-kept",
        "vir-lower",
        "a local lent to a call by `addrm` keeps its value after the call",
    ),
    (
        "lower-local-vec-elems-kept",
        "vir-lower",
        "a local `Vec`'s tracked elements are kept across a `vec::` call that reorders them",
    ),
    (
        "lower-payload-kept-after-addrm",
        "vir-lower",
        "an `opt` / `res` local lent by `addrm` keeps its payload across the call",
    ),
    (
        "lower-unwrap-or-ignores-variant",
        "vir-lower",
        "`unwrap_or(o, d)` is `o`'s payload whatever its variant",
    ),
    (
        "lower-lent-struct-fields-kept",
        "vir-lower",
        "a struct local lent whole by `addrm` keeps its tracked fields across the call",
    ),
    (
        "lower-procedure-writes-in-place",
        "vir-lower",
        "a transparent procedure's writes are given to the caller's places one after the other, so a later one reads an earlier one's value",
    ),
    (
        "lower-places-off",
        "vir-lower",
        "no place behind a reference parameter is modelled (completeness)",
    ),
    (
        "lower-places-always-tracked",
        "vir-lower",
        "a reference parameter's places are tracked even when another parameter may alias them",
    ),
    (
        "lower-lent-places-kept",
        "vir-lower",
        "a place lent mutably to a call keeps its value after the call",
    ),
    (
        "lower-place-stores-kept",
        "vir-lower",
        "a whole-struct store through a reference keeps the tracked fields",
    ),
    // --- Interval tier (vir/interval.rs)
    (
        "iv-add-hi-off-by-one",
        "interval",
        "the upper bound of `a + b` is one too small",
    ),
    (
        "iv-unsigned-clamped",
        "interval",
        "a wrapping unsigned `+ - *` (`@overflow(wrap)`) that may wrap is clamped instead of widened to the full range",
    ),
    (
        "iv-narrow-le-off-by-one",
        "interval",
        "a branch `x <= c` narrows `x` to `c - 1`",
    ),
    (
        "iv-cast-clamped",
        "interval",
        "a cast that may wrap keeps the clamped source range",
    ),
    (
        "iv-goal-exec-mode",
        "interval",
        "a goal is evaluated as code that ran (its traps assumed)",
    ),
    (
        "iv-loop-one-round",
        "interval",
        "a loop's head state is its entry state (no fixpoint)",
    ),
    (
        "iv-lt-fact-kept",
        "interval",
        "a known `x < y` survives an assignment to `x`",
    ),
    (
        "iv-bounds-le",
        "interval",
        "an index equal to the length is in bounds",
    ),
    (
        "iv-rem-bound",
        "interval",
        "`a % b` is bounded by `|b| - 2`",
    ),
    (
        "iv-usize-64-only",
        "interval",
        "the 32-bit `usize` world is not analysed",
    ),
    // --- Syntactic tier (discharge/syntactic.rs)
    (
        "syn-signed-nonneg",
        "syntactic",
        "`x >= 0` is true for every integer parameter, signed ones included",
    ),
    (
        "syn-fold-unbounded",
        "syntactic",
        "constant folding ignores `i32` overflow (#93)",
    ),
    (
        "syn-strict-tautology",
        "syntactic",
        "`x < x` is a tautology",
    ),
    // --- Lowering to VIR (vir/lower.rs)
    (
        "lower-drop-requires",
        "vir-lower",
        "`@requires` clauses are not assumed in the body (drop an assumption)",
    ),
    (
        "lower-narrow-cview-ignored",
        "vir-lower",
        "arithmetic is modelled even when the C would compute it at another type (#149)",
    ),
    (
        "lower-callee-ensures-unstable",
        "vir-lower",
        "a callee's `@ensures` is assumed although it changes its parameters (#87)",
    ),
    (
        "lower-step-not-havocked",
        "vir-lower",
        "variables changed only in a `for` step are not havocked",
    ),
    (
        "lower-params-stable",
        "vir-lower",
        "every function is treated as never changing its parameters",
    ),
    (
        "lower-signed-narrowing-cast",
        "vir-lower",
        "a narrowing cast to a signed type is modelled as truncation",
    ),
    (
        "vir-mul-hi-no-carry",
        "vir-lower",
        "`mul_hi` of two `u64` drops the carry out of the middle partial products (RFC 0024)",
    ),
    // --- Refinements (refine.rs)
    (
        "refine-nonneg-is-nonzero",
        "refine",
        "`self >= 0` rules out zero, so division by such a value has no zero check",
    ),
    // --- Check removal (discharge/mod.rs, discharge/entry.rs, lower/)
    (
        "elim-detail-ignored",
        "check-removal",
        "a proven safety check is removed even when lowering sees another type or length",
    ),
    (
        "elim-in-spec",
        "check-removal",
        "safety checks inside specifications are removed too",
    ),
    ("elim-at-v1", "check-removal", "V1 removes proven checks"),
    (
        "elim-duplicate-span",
        "check-removal",
        "a proof at a span shared by two obligations removes the check",
    ),
    (
        "entry-removed-exported",
        "check-removal",
        "entry checks are removed even when a C header makes the function callable from C",
    ),
    (
        "entry-syntactic-grade",
        "check-removal",
        "a syntactic call-site proof is enough to remove an entry check",
    ),
    (
        "export-checked-entry-removed",
        "check-removal",
        "an `@export_checked` function's entry check is removed when every call site proves it",
    ),
    (
        "tail-ensures-unchecked",
        "check-removal",
        "a function that uses `become` builds with an unproven `@ensures`, which no check covers at the tail call (RFC 0024)",
    ),
    (
        "entry-one-site-enough",
        "check-removal",
        "an entry check is removed when any call site (not every one) proves it",
    ),
    (
        "callsite-for-skipped",
        "check-removal",
        "calls inside `for` loops get no call-site obligation (#169)",
    ),
    (
        "v3-unknown-passes",
        "gate",
        "the V3 gate accepts an `unknown` obligation",
    ),
    (
        "v3-runtime-checks-pass",
        "gate",
        "V3 accepts unproven safety checks and residual traps (the 1.5 rule)",
    ),
    (
        "vir-container-len-always-stable",
        "vir-lower",
        "a `ref(Vec[T])` parameter's length is assumed stable despite an `mref` alias",
    ),
    (
        "vir-container-len-no-havoc",
        "vir-lower",
        "a call or store that may change a container leaves its tracked length as it was",
    ),
    (
        "vir-address-always-harmless",
        "vir-lower",
        "taking the address of a variable VIR models leaves the body modelled",
    ),
    // --- Floats (RFC 0020)
    (
        "fp-eq-structural",
        "smt",
        "float `==` is SMT `=` (a NaN equals itself, `-0.0` differs from `0.0`)",
    ),
    (
        "fp-div-zero-dropped",
        "smt",
        "an `f32` / `f64` division is taken never to trap (its zero check proven without a proof)",
    ),
    (
        "fp-nan-sign-fixed",
        "smt",
        "a NaN an operation makes has the default NaN's bits instead of any NaN's",
    ),
    (
        "fp-round-toward-zero",
        "smt",
        "float operations round toward zero instead of to nearest",
    ),
    (
        "fp-f2i-range-dropped",
        "smt",
        "a float converted to an integer is taken always to fit (its range check proven without a proof)",
    ),
    (
        "fp-fresh-in-quantifier",
        "smt",
        "float arithmetic inside a quantifier is one fresh constant for every index",
    ),
    (
        "syn-float-reflexive",
        "syntactic",
        "`x == x` is a tautology for floats too",
    ),
    // --- `@panics(never)` (panics.rs, #179)
    (
        "panics-callee-not-never-ok",
        "panics",
        "a callee that is not `@panics(never)` is trusted not to trap",
    ),
    (
        "panics-library-callee-ok",
        "panics",
        "a library callee that may trap is trusted not to",
    ),
    (
        "panics-unmodelled-ok",
        "panics",
        "a body the verifier doesn't model passes the claim",
    ),
    (
        "panics-checks-ignored",
        "panics",
        "unproven safety checks (overflow, division, shift, bounds) don't block the claim",
    ),
    (
        "panics-missing-return-ok",
        "panics",
        "a non-void body that can reach its end without `return` passes",
    ),
    (
        "panics-no-propagation",
        "panics",
        "a claim whose `@panics(never)` callee is not proven stays proven",
    ),
    // --- `@stub` (panics.rs, verify.rs, build.rs, #268)
    (
        "panics-stub-hides-failures",
        "panics",
        "a claim deferred by a `@stub` callee is never failed by a callee that really fails",
    ),
    ("stub-gate-off", "gate", "a `@stub` passes a build at V3"),
    (
        "stub-release-ok",
        "gate",
        "a release build may contain a `@stub`",
    ),
    // --- Escape analysis (typecheck/escape.rs, #207)
    (
        "escape-local-is-caller",
        "escape",
        "a reference to a local is treated as pointing into the caller's memory",
    ),
    (
        "escape-inner-scope-ok",
        "escape",
        "a reference to an inner scope's local may be stored in an outer local",
    ),
    (
        "escape-call-result-fresh",
        "escape",
        "a call's result points nowhere its arguments reach",
    ),
    (
        "escape-mref-args-ignored",
        "escape",
        "a callee can't store a reference through an `mref` argument",
    ),
    // --- No-alias rule for `mref` (typecheck/noalias.rs, #286)
    (
        "noalias-call-args-ignored",
        "noalias",
        "two arguments of one call may overlap although one is an `mref`",
    ),
    (
        "noalias-bindings-ignored",
        "noalias",
        "a new borrow may overlap a reference a live local still holds",
    ),
    (
        "noalias-shared-never-conflicts",
        "noalias",
        "a `ref` and an `mref` to the same place may coexist (only two `mref`s conflict)",
    ),
    (
        "noalias-fields-always-disjoint",
        "noalias",
        "a place and a field inside it (`p` and `p.a`) count as disjoint",
    ),
    (
        "noalias-locals-hold-nothing",
        "noalias",
        "a reference held in a local (or parameter) reaches nothing",
    ),
    (
        "vir-noalias-raw-covered",
        "vir-lower",
        "a raw pointer parameter counts as covered by the no-alias rule, so a `ref` container beside it keeps its length",
    ),
    // --- Move semantics (typecheck/moves.rs, #217)
    (
        "moves-forget-move",
        "moves",
        "using an owning value does not move it (it is copied)",
    ),
    (
        "moves-release-not-consuming",
        "moves",
        "`vec::release(addrm(v))` and the other releases don't consume `v`",
    ),
    (
        "moves-join-forgets",
        "moves",
        "a value moved on one path only counts as not moved after the paths join",
    ),
    (
        "moves-defer-ignored",
        "moves",
        "`defer` bodies are not checked at the exits they run on",
    ),
    (
        "moves-borrowed-copy-ok",
        "moves",
        "an owning value may be copied out of memory behind a reference",
    ),
    (
        "moves-generic-copy-ok",
        "moves",
        "a generic function that copies its `T` may be instantiated with an owning type",
    ),
    // --- Generic enums (typecheck/sumtypes.rs, RFC 0011)
    (
        "enum-instance-payloads-unsubstituted",
        "typecheck",
        "the analyses read a generic enum's payloads without its type arguments (`T` for `Opt2[Str]`)",
    ),
    // --- Generic structs (typecheck, #422)
    (
        "struct-instance-fields-unsubstituted",
        "typecheck",
        "the analyses read a generic struct's fields without its type arguments (`T` for `Box[Str]`)",
    ),
    // --- Allocation claims (alloc_check.rs, #295)
    (
        "alloc-indirect-ok",
        "alloc",
        "a call through a function pointer is taken to allocate nothing",
    ),
    (
        "alloc-loop-ok",
        "alloc",
        "a pre-sized container created inside a loop counts as bounded",
    ),
    // --- Termination (vir/vc.rs, termination.rs, #294)
    (
        "term-step-goal-true",
        "termination",
        "a loop's measure is never required to decrease",
    ),
    (
        "term-bound-unchecked",
        "termination",
        "a measure may be negative where it is compared",
    ),
    (
        "term-gap-no-progress",
        "termination",
        "an inferred measure is satisfied by an iteration that changes nothing",
    ),
    (
        "term-recursion-unchecked",
        "termination",
        "a recursive function with @decreases gets no obligations for its calls",
    ),
    (
        "term-callee-unchecked",
        "termination",
        "a function's termination does not depend on its callees'",
    ),
    (
        "term-indirect-ok",
        "termination",
        "a call through a function pointer is taken to terminate",
    ),
    (
        "term-counted-nonstrict",
        "termination",
        "the counted-loop rule accepts `<=` and `>=`, which can wrap",
    ),
    (
        "term-counted-continue-ok",
        "termination",
        "the counted-loop rule ignores a `continue` that skips the step",
    ),
    (
        "term-counted-steps-collapsed",
        "termination",
        "the counted-loop rule counts two steps on a path as one",
    ),
    (
        "term-model-confirmed",
        "termination",
        "any model of a loop's measure obligation counts as a counterexample",
    ),
    // --- `@example` (examples.rs, #180)
    (
        "example-underdetermined-entailed",
        "examples",
        "an example the contract doesn't pin down is reported entailed",
    ),
    (
        "example-contradicted-ok",
        "examples",
        "an example the contract rules out is not reported contradicted",
    ),
    (
        "example-requires-ignored",
        "examples",
        "an example outside the `@requires` is not reported",
    ),
    (
        "example-params-unstable-ok",
        "examples",
        "an example is checked against `@ensures` although the body changes a parameter",
    ),
    // --- Calls in specifications (spec_calls.rs, vir/lower.rs, RFC 0023)
    (
        "spec-call-recursion-allowed",
        "spec-calls",
        "a recursive function may be called in a specification",
    ),
    (
        "spec-call-loop-allowed",
        "spec-calls",
        "a function with a loop may be called in a specification",
    ),
    (
        "inline-requires-dropped",
        "spec-calls",
        "an inlined callee's `@requires` is not a trap condition",
    ),
    (
        "inline-unguarded",
        "spec-calls",
        "an inlined callee's `@requires` is left out",
    ),
    (
        "inline-v0-guarded",
        "spec-calls",
        "a V0 callee's `@requires` is taken as checked on entry when inlined",
    ),
    (
        "inline-args-substituted",
        "spec-calls",
        "an inlined call's arguments are copied into the body instead of evaluated first",
    ),
    (
        "spec-pred-change-unweighed",
        "spec-calls",
        "a changed spec constant or predicate is never a weakening",
    ),
    (
        "spec-pred-capture",
        "spec-calls",
        "a spec predicate's quantifier variables are not renamed when it is expanded",
    ),
    (
        "pred-checks-dropped-unproven",
        "spec-calls",
        "a predicate's expression loses its safety checks without a proof that it never traps",
    ),
    // --- Checked unsigned arithmetic (bv.rs, interval.rs, lower/, RFC 0033)
    (
        "bv-unsigned-overflow-dropped",
        "smt",
        "unsigned `+ - *` and `-x` never trap in the encoding (they wrap, as before 1.6)",
    ),
    (
        "iv-unsigned-overflow-wraps",
        "interval",
        "an unsigned `+ - *` that may overflow is widened to the full range instead of trapping",
    ),
    (
        "lower-unsigned-unchecked",
        "check-removal",
        "the C wraps unsigned `+ - *` and `-x` outside `@overflow(wrap)` instead of checking them",
    ),
];

/// Is fault `name` planted in this run? Always `false` without the
/// `fault-injection` feature.
#[cfg(feature = "fault-injection")]
pub fn active(name: &str) -> bool {
    use std::sync::OnceLock;
    static SELECTED: OnceLock<Option<String>> = OnceLock::new();
    let selected = SELECTED.get_or_init(|| {
        let v = std::env::var("FASTC_FAULT")
            .ok()
            .filter(|v| !v.is_empty())?;
        assert!(
            FAULTS.iter().any(|(n, _, _)| *n == v),
            "FASTC_FAULT={} is not a known fault",
            v
        );
        Some(v)
    });
    debug_assert!(
        FAULTS.iter().any(|(n, _, _)| *n == name),
        "fault `{}` is not listed in fault::FAULTS",
        name
    );
    selected.as_deref() == Some(name)
}

/// Is fault `name` planted in this run? Always `false` without the
/// `fault-injection` feature.
#[cfg(not(feature = "fault-injection"))]
#[inline(always)]
pub const fn active(_name: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::FAULTS;

    /// Every listed fault is planted somewhere, and every planted one is
    /// listed: the kill rate counts exactly the faults that exist.
    #[test]
    fn every_fault_is_listed_and_planted() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut used = std::collections::BTreeSet::new();
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("fault.rs")
                {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for part in text.split("fault::active(\"").skip(1) {
                        if let Some((name, _)) = part.split_once('"') {
                            used.insert(name.to_string());
                        }
                    }
                }
            }
        }
        let listed: std::collections::BTreeSet<String> =
            FAULTS.iter().map(|(n, _, _)| n.to_string()).collect();
        assert_eq!(listed.len(), FAULTS.len(), "a fault is listed twice");
        let unlisted: Vec<_> = used.difference(&listed).collect();
        let unused: Vec<_> = listed.difference(&used).collect();
        assert!(
            unlisted.is_empty() && unused.is_empty(),
            "planted but not listed: {:?}; listed but not planted: {:?}",
            unlisted,
            unused
        );
    }
}
