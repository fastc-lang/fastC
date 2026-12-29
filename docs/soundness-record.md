# Soundness record

Every bug found so far that broke, or could have broken, one of the
guarantees in [THREAT_MODEL.md](../THREAT_MODEL.md): a "proven" that
was false, undefined behaviour or a missing check in safe code, or an
obligation that was silently not checked. It also records how good the
tests are at catching such bugs (the fault-injection kill rate). It is
updated with every release (see the release checklist in
[VERSIONING.md](../VERSIONING.md#release-checklist)), and new rows are
added when the bug is fixed.

"A soundness bug is a release-blocking bug" ([DIRECTION.md](../DIRECTION.md)).
This page is how we show what that has meant in practice.

## Kinds

| Code | Meaning |
|---|---|
| **F** | A false "proven" was possible: a check could be removed, or a V3 build pass, for a claim that fails at runtime. |
| **U** | Safe code could hit undefined behaviour, or a safety check the documentation promised was not emitted. No proof needed. |
| **G** | An obligation was dropped or a gate could be passed silently: the runtime check stayed, but V3 or a review did not hold the author to it. |
| **W** | Wrong but defined behaviour (a value, a trap where none should be, compiler-dependent order); no proof affected. |

The *net* is what found it: **harness** (the differential soundness
harness, `tests/soundness_differential.rs`, #93), **review** (reading
code or docs while working on something else), **tutorial** (writing a
docs example or tutorial), **corpus** (the adversarial corpus, #185),
**faults** (a fault-injection run, #186), **user** (a report from a
project using fastC), **integration** (rebasing a change onto main and
finding a bug already there, before a release).

## Ledger

| # | Issue | Bug | Kind | Layer | Introduced | Fixed | Net |
|---|---|---|---|---|---|---|---|
| 1 | [#11](https://github.com/fastc-lang/fastC/pull/11), [#13](https://github.com/fastc-lang/fastC/issues/13) | The Z3 tier reasoned about unsigned arithmetic with unbounded integers (`Int`), although it wraps: `x + 1 > x` for a `u32` was "proven". A stop-gap kept those checks at runtime in 1.0; 1.1 encodes every integer as a bitvector (`QF_BV`). | F | SMT encoding | 0.1 | 1.0 (stop-gap), 1.1 | review |
| 2 | [#40](https://github.com/fastc-lang/fastC/issues/40) | Signed negation had no overflow check: `-INT32_MIN` was undefined in the C. | U | lowering to C | 0.1 | 1.0 | review |
| 3 | [#56](https://github.com/fastc-lang/fastC/pull/56) | Checks of the right side of `&&` / `||` were hoisted before the short circuit: `(y != 0) && (x / y > 1)` trapped for `y = 0`. | W | lowering to C | 0.1 | 1.0 | review |
| 4 | #20 | `MIN / -1` was not required to be proven absent (undefined in C at the time). | F | VC generation | 1.0 | 1.1 | review |
| 5 | #20 | `u8` / `u16` arithmetic was modelled as wrapping at 8 / 16 bits, while the C computed it in `int`. | F | SMT encoding | 1.0 | 1.1 | review |
| 6 | #20 | Overflow facts of the right side of `&&` / `\|\|` were assumed even when it never ran. | F | SMT encoding | 1.0 | 1.1 | review |
| 7 | #20 | An `@ensures` over a parameter assumed the entry `@requires` although an unmodelled body changed the parameter before `return`. | F | VC generation | 1.0 | 1.1 | review |
| 8 | #20 | A call-site obligation in a caller that reassigns or shadows a parameter, or in an `unsafe` block, assumed the parameter's entry value. | F | call-site obligations | 1.0 | 1.1 | review |
| 9 | #20 | Integer literals in contracts were 64-bit in the solver and `i32` in the generated overflow checks. | F | SMT encoding | 1.0 | 1.1 | review |
| 10 | [#118](https://github.com/fastc-lang/fastC/issues/118) | A user function named like a prelude function (`byte_at`) compiled to a call to the prelude's. | W | resolve | 1.0 | 1.1 | review |
| 11 | [#146](https://github.com/fastc-lang/fastC/issues/146) | The syntactic tier folded literal arithmetic with unbounded integers: `(5 * 2147483646) > -11` was "proven" and its check, with the overflow trap, removed at V2. | F | syntactic tier | 1.0 | 1.3 | harness |
| 12 | [#147](https://github.com/fastc-lang/fastC/issues/147) | Spurious counterexamples from short-circuit right sides and call results. | — (lost proofs only) | SMT encoding | 1.1 | 1.3 | harness |
| 13 | [#148](https://github.com/fastc-lang/fastC/issues/148) | `u16 * u16` (and chained `u8 *`) overflowed C `int`: undefined behaviour in safe code. | U | lowering to C | 0.1 | 1.3 | harness (UBSan) |
| 14 | [#149](https://github.com/fastc-lang/fastC/issues/149) | `u8` / `u16` results did not wrap at their width (computed in `int`), contrary to the docs; `MIN / -1`, `MIN % -1`, out-of-range shift counts and signed `<<` overflow were undefined in the C. | U | lowering to C | 0.1 | 1.3 | harness |
| 15 | 1.3 CHANGELOG | `at(a, i)` on an `arr(T, N)` had no bounds check in the C. | U | lowering to C | 0.1 | 1.3 | review |
| 16 | 1.3 CHANGELOG | A negative signed 64-bit index could pass a slice bounds check on a 32-bit target. | U | lowering to C | 0.1 | 1.3 | review |
| 17 | 1.3 CHANGELOG | Arithmetic whose left operand's type lowering did not know (`p.get() * x`) was emitted without its overflow check. | U | lowering to C | 0.1 | 1.3 | review |
| 18 | [#58](https://github.com/fastc-lang/fastC/issues/58) | Two calls in one C expression ran in C's unspecified order. | W | lowering to C | 0.1 | 1.3 | review |
| 19 | [#163](https://github.com/fastc-lang/fastC/issues/163) | A shift whose operand type lowering couldn't infer was emitted without its count and overflow checks. | U | lowering to C | 1.3 | 1.4 | review |
| 20 | 1.4 CHANGELOG | `const X: u64 = 1 << 40;` was emitted as C arithmetic in `int` (undefined). | U | lowering to C | 0.1 | 1.4 | review |
| 21 | 1.4 CHANGELOG | A store through a `bytes("...")` slice wrote into a C string literal: undefined, a crash in practice. | U | lowering to C | 1.0 | 1.4 | harness |
| 22 | [#169](https://github.com/fastc-lang/fastC/issues/169) | A cast in a callee's `@requires` (and calls in `for`, `switch` and nested expressions) produced no call-site obligation: V3 passed without checking the call; the callee's entry check stayed. | G | call-site obligations | 1.0 | 1.4 | tutorial |
| 23 | [#197](https://github.com/fastc-lang/fastC/issues/197) | `vec::get` and `vec::swap` indexed the buffer without a bounds check in safe code. | U | prelude | 1.0 | 1.4 | review |
| 24 | [#167](https://github.com/fastc-lang/fastC/issues/167) | A plain `fn` in an `extern` block was callable without `unsafe`. | G | typecheck | 1.0 | 1.4 | tutorial |
| 25 | [#168](https://github.com/fastc-lang/fastC/issues/168) | Bounds checks on slice parameters were left out of the report's `checks`. | G | report | 1.3 | 1.4 | tutorial |
| 26 | [#206](https://github.com/fastc-lang/fastC/issues/206) | A `u64` literal above `INT64_MAX` was emitted without a suffix (rejected under `-Werror`). | W | lowering to C | 0.1 | 1.4 | review |
| 27 | 1.4 CHANGELOG | `fastc fmt` and `fastc fix` dropped `@verify(..)`, silently lowering a function's level. | G | formatter | 1.1 | 1.4 | review |
| 28 | #185 | `fastc review` did not show `allow_unknown = true`, so a V3 that passed only because `unknown` was allowed read as a plain pass. | G | review | 1.1 | 1.5 | corpus |
| 29 | #185 | `fastc diff --deny-weakening` did not flag a removed or lowered `@verify(..)`. | G | diff | 1.1 | 1.5 | corpus |
| 30 | #185 | `fastc cache clean --proofs` left the build caches, so after a poisoned proof cache a rebuild could still be served C without the checks. | G | caches | 1.4 | 1.5 | corpus |
| 31 | #187 | The index checks in an `opt` / `res` payload (`some(at(s, i))`) were not in VIR: not listed in the report (as #168), and not assumed afterwards. | G | lowering to VIR | 1.3 | 1.5 | VIR evaluator |
| 32 | [#308](https://github.com/fastc-lang/fastC/issues/308) B.3, [#322](https://github.com/fastc-lang/fastC/issues/322) | The syntactic tier took `x == x` (and `x <= x`, `x >= x`) for a tautology whatever `x`'s type: `@ensures(result == result)` on an `f64` was "proven" and its check removed, although it is false for a NaN (and MC003 reported it as a tautology). Since 1.6 only names of a non-float type count, and the SMT tier models floats (RFC 0020). | F | syntactic tier | 1.0 | 1.6 | user (rbrowse's specs) |
| 33 | [#322](https://github.com/fastc-lang/fastC/issues/322) | `cast(i32, x)` of a float that doesn't fit (or a NaN) was a plain C conversion: undefined behaviour in safe code. Since 1.6 it traps, and the check is an obligation (RFC 0020). | U | lowering to C | 0.1 | 1.6 | review |
| 34 | [#336](https://github.com/fastc-lang/fastC/issues/336) | Signed `+ - *`, negation, division and shifts inside an `unsafe` block were emitted unchecked, with no `-fwrapv`: overflow there was undefined behaviour, which the documentation of `unsafe` did not say. They are now checked as in safe code. | U | lowering to C | 0.1 | 1.6 | review |
| 35 | [#383](https://github.com/fastc-lang/fastC/issues/383) | In a `match` arm, a binder named like a local `Vec` whose length was tracked took the outer vector's length: `vec::get(addr(v), 3)` on an empty payload `v` was "proven" and aborted at run time. A local shadowed by a binder is no longer tracked (test `sum_types::a_binder_shadowing_a_tracked_vector_is_another_vector`, corpus case `match-binder-shadows-a-tracked-vector`). Never released. | F | lowering to VIR | 1.6, before release ([#241](https://github.com/fastc-lang/fastC/pull/241)'s `match` binders, for [#243](https://github.com/fastc-lang/fastC/issues/243), with [#273](https://github.com/fastc-lang/fastC/pull/273)'s local `Vec` lengths) | 1.6 ([#287](https://github.com/fastc-lang/fastC/pull/287) for [#270](https://github.com/fastc-lang/fastC/issues/270), before release) | integration |
| 36 | [#287](https://github.com/fastc-lang/fastC/pull/287) | A `ref(Vec)` parameter the body reassigns (`v = w;`) kept its entry length past the `@requires`: `@ensures(v.len == 1)` was "proven" although `v` then named a vector of length 2. A reassigned or shadowed container parameter's length is now known only in the `@requires` (corpus case `133-view-parameter-reassigned`, fault `lower-rebound-container-len-kept`, also caught by `specs_over_data::a_writable_view_is_not_stable`). Never released. | F | lowering to VIR | 1.6, before release ([#258](https://github.com/fastc-lang/fastC/pull/258)'s container lengths, for [#245](https://github.com/fastc-lang/fastC/issues/245)) | 1.6 ([#287](https://github.com/fastc-lang/fastC/pull/287) for [#270](https://github.com/fastc-lang/fastC/issues/270), before release) | corpus (case 133, written for #270 while rebasing it onto #258) |
| 37 | [#412](https://github.com/fastc-lang/fastC/pull/412) | The obligation records of [#303](https://github.com/fastc-lang/fastC/pull/303) (RFC 0015 phase 2) did not carry what the allocation pass (#295), the termination pass (#294) and monomorphization read from a body. `fastc prove` with a module proven from its record lost its allocation assumptions, its termination verdicts and obligations, and the obligations of the generic instances its body makes, so an `@alloc(none)`, `@alloc(bounded)` or `@terminates` claim that does not hold was reported as holding. A record now carries them, and does not hold when a recorded callee changes kind or a recursive cycle changes (`module_queries::alloc_claims_fail_the_same_from_records`, `termination_claims_fail_the_same_from_records`, `generic_instances_of_records_are_proven`). `fastc build` never proved from records. Never released. | G | proof records | 1.6, before release ([#303](https://github.com/fastc-lang/fastC/pull/303)'s records) | 1.6 ([#412](https://github.com/fastc-lang/fastC/pull/412), before release) | integration (CI's incremental-equals-clean check) |
| 38 | [#422](https://github.com/fastc-lang/fastC/issues/422) | The slice-view rule (RFC 0017) read a call's generic struct result only through its type arguments: `fn keep(s: slice(u8)) -> Holder[i32]`, with a `slice(u8)` field, let a view of a vector ride out of the call in that field and be read after `vec::release`, a heap use-after-free in safe code. Fields are now read at the instance's arguments, by every analysis (test `generic_structs::a_view_cannot_ride_out_in_a_generic_struct_field`, corpus case `generic-struct-view-rides-out-in-a-field`). Never released. | U | typecheck | 1.6, before release (RFC 0017's views, #270) | 1.6 ([#424](https://github.com/fastc-lang/fastC/pull/424) for #422, before release) | review |
| 39 | [#422](https://github.com/fastc-lang/fastC/issues/422) | The untrusted-data rule (RFC 0025) read a generic struct's fields without its type arguments when asking whether a value holds a mutable reference: a trusted `Box[Inner]`, with `Inner` holding an `mref` to a local, could be passed as `untrusted(Box[Inner])`, and the callee could store peer data through it into the trusted local, which then decided a branch with no validator. Now refused (test `generic_structs::untrusted_reads_a_generic_struct_at_its_arguments`, corpus case `generic-struct-mref-hidden-from-untrusted`). Never released. | G | typecheck | 1.6, before release (RFC 0025, #314) | 1.6 ([#424](https://github.com/fastc-lang/fastC/pull/424) for #422, before release) | review |
| 40 | [#421](https://github.com/fastc-lang/fastC/pull/421) | `[v; N]` copies `v` into every element, and took any enum value to own nothing: `[Name_Given(s); 2]`, with a `Str` payload, made two owners of one buffer in safe code (a double free or a use after free once either is released). Ownership now follows the payloads, at a generic instance's type arguments too, and such a `[v; N]` is refused like any owning value (corpus case `owning-enum-duplicated-by-an-array-repeat`, test `sum_types::analyses_see_generic_payloads`). Never released. | U | typecheck | 1.6, before release ([#241](https://github.com/fastc-lang/fastC/pull/241)'s enum payloads, for [#243](https://github.com/fastc-lang/fastC/issues/243), with [#356](https://github.com/fastc-lang/fastC/pull/356)'s `[v; N]`, for [#292](https://github.com/fastc-lang/fastC/issues/292)) | 1.6 ([#421](https://github.com/fastc-lang/fastC/pull/421), before release) | review (found while writing generic enums, #421) |
| 41 | [#329](https://github.com/fastc-lang/fastC/issues/329), [#544](https://github.com/fastc-lang/fastC/pull/544) | Vector length reasoning could mistake a user function for a specialized prelude reader, constructor or mutation and discharge a false postcondition. These shortcuts now require a direct call to a prelude declaration. Test: `v3_counters::vector_effects_require_prelude_identity`. | F | lowering to VIR | 1.6 (container readers and local vector lengths, before release) | 1.6 (backport of #544, before release) | review |
| 42 | [#575](https://github.com/fastc-lang/fastC/pull/575) | A mutable call could change what VIR read for an earlier operand or argument. The C backend also needed to save a sub-slice's lower bound before evaluating the upper bound. | F | lowering to VIR and C | 1.6 (lent locals, #271) | 1.6 | review |
| 43 | [#608](https://github.com/fastc-lang/fastC/pull/608) | Rebuilding inlined predicates lost a cached callee's parameter assignments, allowing an invalid postcondition assumption. | F | module proof records | 1.6 (#303) | 1.6 | review |
| 44 | [#609](https://github.com/fastc-lang/fastC/pull/609) | A cached caller could still assume an unchanged slice after a helper started writing to it, directly or transitively. | F | module proof records | 1.6 (#303) | 1.6 | review |
| 45 | [#641](https://github.com/fastc-lang/fastC/pull/641), [#645](https://github.com/fastc-lang/fastC/pull/645) | A field refinement could be checked before a preceding field or target index changed its value. Regression: `field_refinements_observe_earlier_writes_only`. The 1.5 verifier kept the check for `PO-099dbb417e` because the body took a local's address. | F | lowering to VIR and C | 1.6 (lent locals, #271) | 1.6 | review |
| 46 | [#645](https://github.com/fastc-lang/fastC/pull/645) | A slice store could use the index after a mutation in the right-hand side, although the original index had passed the bounds check. | F | lowering to VIR and C | 1.6 (slice element tracking, #238) | 1.6 | review |
| 47 | [#645](https://github.com/fastc-lang/fastC/pull/645) | An implicit void return omitted runtime postconditions. The checks now follow deferred statements. | U | lowering to C | 1.0 (runtime postconditions) | 1.6 | review |
| 48 | [#511](https://github.com/fastc-lang/fastC/pull/511) | A root alias such as `a__Value` could inherit the predicate of `a::Value`, proving an invalid return or dropping a division guard. Refinement keys now preserve module boundaries. | F | refinement predicates | 1.2 (#135) | 1.6 | review |
| 49 | [#513](https://github.com/fastc-lang/fastC/pull/513), [#518](https://github.com/fastc-lang/fastC/pull/518) | Structs with the same name in different modules could share the wrong field predicate. Literals and writes now use the declaring struct, including through references and shadowed module paths. | F | refinement predicates | 1.2 (#135) | 1.6 | review |
| 50 | [#402](https://github.com/fastc-lang/fastC/issues/402) | A mutable borrow of a field could pass the type checker even when the enclosing value was reached through a read-only reference. Assignment and `addrm` now check the full projection. Test: `mref_as_ref::a_read_only_projection_cannot_be_borrowed_for_writing`. | G | typecheck | 1.0 (present in the first stable release) | 1.6 | review |
| 51 | [#275](https://github.com/fastc-lang/fastC/issues/275), [#402](https://github.com/fastc-lang/fastC/issues/402) | The new `mref` to `ref` conversion was also applied inside callback and writable slot types. Only a reference passed as a value can be converted. Test: `mref_as_ref::reference_conversion_is_only_for_the_value_itself`. | G | typecheck | 1.6 (#275, before release) | 1.6 | review |

Among the false proofs found during 1.6 development were #32, a
shape the syntactic tier took for a tautology without asking the type;
#35, where two 1.6 changes (`match` binders and local vector lengths)
met on main before a release, found while rebasing a third change onto
them; #36, a gap in 1.6's container lengths that a corpus case for
another 1.6 change found before a release; and #41, which attributed
prelude behavior to user functions. Entries 42–46 cover evaluation order
and incremental proof reuse. #37, also never released, let
`fastc prove` report allocation and termination claims as holding from
incomplete proof records. #38 and #40, also never released, let safe
code free memory it could still read: #40 when two 1.6 changes (enum
payloads and `[v; N]`) met on main.
Every **F** so far was in how the verifier encodes values or what it
assumes; every **U** but two in how lowering emits C (#38 and #40, both
in 1.6 before release, were type checker rules: one read a generic
struct without its type arguments, the other took every enum value to
own nothing).

### By release

| Introduced in | F | U | G | W |
|---|---|---|---|---|
| 0.1 (prototype) | 1 | 9 | 0 | 3 |
| 1.0 | 8 | 3 | 3 | 1 |
| 1.1 | 0 | 0 | 3 | 0 |
| 1.2 | 2 | 0 | 0 | 0 |
| 1.3 | 0 | 1 | 2 | 0 |
| 1.4 | 0 | 0 | 1 | 0 |
| 1.6 (fixed before release) | 8 | 2 | 3 | 0 |

(#147, which only lost proofs, is not counted.)

| Net | Bugs found |
|---|---|
| review | 35 |
| harness | 5 |
| tutorial | 3 |
| corpus | 4 |
| VIR evaluator | 1 |
| user | 1 |
| integration | 2 |

Since it was added in 1.3, the harness has found five bugs, four of
which broke a guarantee (#146, #148, #149, the `bytes` store). Bugs it
can't see (a gate, a report, a formatter) were found by people writing
docs and tutorials, and since 1.5 by the adversarial corpus.

When adding a [corpus case](testing.md#adversarial-corpus), name the
directory with a descriptive slug alone and cite that slug here. Keep
existing case numbers for historical references. If a new case shares
a number with an existing case, remove the new case's prefix.

## Fault injection: the kill rate

How good are the tests at catching a broken verifier? We plant one
plausible bug at a time in the verifier and in check removal, run every
test binary, and count the faults some test catches (#186). The faults
are hand-written, in the places a real bug would be: the SMT encoding
(a comparison encoded unsigned, a wrong width in an overflow fact, a
logical shift for a signed `>>`), VC generation (the `else` branch
assuming the condition, a skipped call-site obligation, a bounds goal of
`true`, a loop that havocs nothing), the interval tier (off-by-ones in
bounds and narrowing, no fixpoint, a stale `x < y` fact), the syntactic
tier, lowering to VIR (a dropped `@requires`, a parameter assumed
stable), refinements, check and entry-check removal, the V3 gate,
`@panics(never)`, `@example`, the escape analysis (a local's reference
treated as the caller's, a call result that points nowhere), move
semantics (a forgotten move, a release that doesn't consume, a `defer`
left unchecked) and the no-alias rule (a call whose arguments may
overlap, a field taken as disjoint from its struct), and in 1.6 termination measures, calls in specifications, views of vectors and strings, places behind references, allocation claims, library boundaries, the analyses of generic enum and struct instances and checked unsigned arithmetic. `src/fault.rs` lists all of them.

| Run | Faults | Caught | Survived | What changed |
|---|---|---|---|---|
| 1 (2026-12-21) | 52 | **44** (85%) | 8 | the nets of 1.4: unit tests, every integration test, the differential harness (150 programs) |
| 2 (2026-12-21) | the 8 survivors, plus 10 new faults in `@panics(never)` and `@example` | 13 | 5, none of which can change a verdict | `tests/verifier_semantics.rs`, the adversarial corpus, the VIR evaluator |
| 3 (2026-12-21) | 10 new faults in the escape analysis and move semantics | 10 | 0 | |
| 4 (2026-12-21, 1.6) | 12 new faults in bounded quantifiers and slice elements (#89, RFC 0012) | 12 | 0 | `tests/quantifiers.rs`, corpus cases 113-118, quantified programs in the differential harness |
| 5 (2026-12-22, 1.6) | 4 new faults for 1.6's V3 rule and verifier models (#245): the V3 gate accepting kept checks, the address of a modelled local, a `ref(Vec)` length assumed stable, a tracked length not forgotten after an aliasing call | 4 | 0 | adversarial cases 119-124, `tests/v3_runtime_traps.rs` |
| 6 (2026-12-22, 1.6) | 6 new faults for 1.6's no-alias rule (#286): the call rule off, the binding rule off, a `ref` never conflicting with an `mref`, a field never overlapping its struct, references held in locals reaching nothing, and a raw pointer counted as covered by the rule in VIR | 6 | 0 | `tests/no_alias.rs`, `tests/noalias_soundness.rs`, adversarial cases 123 and 125-130 |
| 7 (2026-12-22, 1.6) | 3 new faults in `@stub` (#268): a deferred claim that hides a failing callee, a stub passing V3, a stub in a release build | 3 | 0 | `tests/stubs.rs`, golden diagnostics, adversarial cases 146 and 147 |
| 8 (2026-12-22, 1.6) | 7 new faults for floats (#322, RFC 0020): `==` as identity of values, a trapping division or a float-to-integer conversion taken never to trap, a NaN's bits fixed, rounding toward zero, a fresh constant shared across a quantifier's indexes, `x == x` a tautology for floats | 7 | 0 | adversarial cases 235-241, `tests/ieee_floats.rs` |
| 9 (2026-12-22, 1.6) | 9 new faults for calls in specifications (#324, RFC 0023): recursion or a loop allowed in a callee, the callee's `@requires` dropped or not a trap, a V0 callee's `@requires` assumed, arguments substituted instead of evaluated, a spec predicate change never a weakening, a captured quantifier variable, a predicate's checks dropped without a proof | 9 | 0 | `tests/spec_calls.rs`, adversarial cases 190-194 |
| 10 (2026-12-22, 1.6) | 6 new faults in vector and string views and their contract reads (#270, RFC 0017; two can only cost proofs), incl. a slice or any `mref` taken as disjoint from a view, and a reassigned `ref(Vec)` parameter keeping its entry length, a real gap of #245 that corpus case 133 found | 6 | 0 | `tests/specs_over_data.rs`, the new vector differential (`tests/vector_differential.rs`, 20 programs per run), corpus cases 132-137 |
| 11 (2026-12-22, 1.6) | 8 new faults in stateful code (#271): places behind reference parameters (always tracked, lent places or a stored-over struct kept, none at all), lent locals kept, and four that can only cost proofs (addresses through `deref`, lent locals, nested call arguments) | 8 | 0 | `tests/v3_stateful.rs`, the new place differential (`tests/place_differential.rs`, 20 programs per run), corpus cases 140-145 |
| 12 (2026-12-24, 1.6) | the 1.6 integration branch: 17 faults no run had recorded, #288's narrowing conversion in a clause counted as defined, #355's two `@alloc` faults (an indirect call allocating nothing, a pre-sized container in a loop counted as bounded), #356's sub-slice check removed without a proof, #362's three (`mul_hi` without the carry, an `@export_checked` entry check removed, a tail call's `@ensures` left unchecked) and #321's ten termination faults (a measure never required to decrease or to be non-negative, recursion and callees unchecked, an indirect call taken to terminate, the counted-loop rule's `<=`, `continue` and collapsed steps, any model taken as a counterexample); and the 23 faults of runs 9 to 11 again, on the merged verifier | 17 | 0 | `tests/termination.rs`, `tests/library_boundaries.rs`, `tests/alloc.rs`, `tests/v3_counters.rs`, `tests/verifier_semantics.rs`, adversarial corpus; the 23 of runs 9 to 11 are all still caught (`lower-untyped-requires-off` only by `accepted_emits_valid_c`). CSV in [`benchmarks/fault-injection/2026-12-24/`](../benchmarks/fault-injection/2026-12-24/) |
| 13 (2026-12-24, 1.6) | 2 new faults for generic types in the type checker's analyses: a generic enum's payloads (#292) or a generic struct's fields (#422) read without the instance's type arguments, so `Opt2[Str]` or `Box[Str]` owns nothing and `Box[Inner]` holds no `mref` | 2 | 0 | `tests/sum_types.rs`, `tests/generic_structs.rs`, `accepted_emits_valid_c`, corpus cases `generic-enum-owning-instance-copied`, `generic-struct-owning-instance-copied` and `generic-struct-mref-hidden-from-untrusted`. CSV in [`benchmarks/fault-injection/2026-12-24/`](../benchmarks/fault-injection/2026-12-24/) |
| 14 (2026-12-24, 1.6) | 3 new faults for checked unsigned arithmetic (#403, RFC 0033): the SMT encoding dropping the unsigned overflow fact, the interval tier widening an unsigned overflow instead of trapping, the C wrapping unsigned arithmetic outside `@overflow(wrap)`; and `iv-unsigned-clamped` again, now planted in wrapping arithmetic; run 13's two again on the merged tree, still caught | 4 | 0 | `discharge`, `narrow_arithmetic`, `v3_idioms`, `vir`, `verifier_semantics`, the differential harness, corpus cases `u32-parser-without-overflow-guard` and `unsigned-decrement-below-zero-at-v3`. CSV in [`benchmarks/fault-injection/2026-12-24/`](../benchmarks/fault-injection/2026-12-24/) |
| 15 (2026-12-28, 1.6) | 5 existing faults from shard 3 | 5 | 0 | The [first run](https://github.com/fastc-lang/fastC/actions/runs/52156271031) missed `iv-select-unchecked`: the quantified upper bound `s.len + 1` could itself overflow. A separate case with an independent bound now tests the element read. The [shard replay](https://github.com/fastc-lang/fastC/actions/runs/52202995217) on `7815051b` caught all five, with no timeouts. |
| **Now** | **149** | **145** (97%) | 4 | Combined results: 31 shards on `df3da749` and the shard 3 replay on `7815051b`, counting each fault once. |

The three survivors of run 1 that could produce a false "proven" were
real gaps, each now killed by a case in `tests/verifier_semantics.rs`:

- `bv-shr-logical`: signed `>>` encoded as a logical shift. No test
  claimed anything about shifting a negative value that only Z3 decides.
- `vc-ghost-traps-assumed`: ghost code's traps assumed, as if it always
  ran. No test had ghost code that can overflow followed by a goal.
- `iv-rem-bound`: the interval tier's bound on `x % b` one too tight. The
  interval tier is cross-checked against Z3 only where Z3 agrees, so an
  interval proof Z3 would refute goes unnoticed unless something runs it.

Of the five survivors of run 2, `lower-signed-narrowing-cast` is now
caught by `soundness_differential` and `vir`. C11 leaves the conversion
implementation-defined. Since 1.6 VIR requires the value to fit in a
clause (#288) and gives an out-of-range value an unknown result in a
body (#247). The four remaining faults have the following safeguards:

| Fault | Why no program can tell it apart |
|---|---|
| `lower-narrow-cview-ignored` | VIR's model of lowering's type inference agrees with the typechecker on every expression VIR lowers, so the refusal it guards never fires. |
| `elim-detail-ignored` | A proven check's detail (`type i32`, `len 4`, `slice s`) always matches lowering's view, because VIR refuses arithmetic whose C type would differ. |
| `elim-in-spec` | VIR places safety checks only in body code, so no proven check has a span inside a specification. |
| `elim-duplicate-span` | No two obligations of one function share a kind and a non-empty span. |

Which nets caught the 44 faults of run 1 (a fault can be caught by
several): `check_elimination` 25, the differential harness 23, `vir`
(interval tier against Z3) 20, the unit tests 15, `discharge` 10,
`refinement_differential` 7, and 17 other suites between 1 and 6. The
differential harness alone caught 23 of 52 (44%), and was the only net
for 4 (a sign extension, `break`, a cast in the interval tier, a `for`
step). All 10 `@panics(never)` and `@example` faults were caught by that
feature's own tests (`tests/panics_examples.rs`, `doc_guides`) and by
the adversarial corpus, and so were all 10 escape and move faults
(`escape_analysis`, `escape_soundness`, `heap_ownership`,
`ownership_soundness`, `doc_guides`, and the corpus's dangling-reference
and double-free cases). The 12 quantifier faults of run 4 (an element
read without its bounds fact or with `<=` for `<`, an inclusive range,
`forall` read as `exists`, a goal's body traps dropped, a skolem constant
shared by two assumptions, an assumed `exists` tried only at the
candidates, an unmodelled body's `@ensures` reading the entry elements,
a model of an instantiated query taken as a counterexample, an
interval-tier element read assumed in range, a store or a call that
keeps every other slice) were all caught by `tests/quantifiers.rs`, 7
also by the corpus and 5 by the differential harness. One survived a
first pass because its test never reached the faulty path, and the test
was fixed before the run was recorded.

**Reproduce:** `scripts/fault_injection.py` (every fault, every test
binary, 150 differential programs per run; several hours on 24 cores),
or `--faults a,b` / `--suites x,y` / `--shard K/N`. The CSVs
and summaries of the runs are in
[`benchmarks/fault-injection/2026-12-21/`](../benchmarks/fault-injection/2026-12-21/).
A weekly job in `.github/workflows/soundness.yml` runs every fault, and
fails if one survives that is not in the script's `HARMLESS` table.

What the number does not say: these faults are ours, and a test suite
can be good at catching the bugs its authors imagine. Rattle's kernel
mutation caught 130 of 149 faults before tests were added for the
misses; we are at 44 of 52 before and 79 of 84 after, 67 of 72 in 1.5 and 145 of 149 in 1.6, with the 4 others
argued harmless rather than caught.

### Generated verifier mutations (#222)

The weekly Soundness workflow also samples two of 2,048 zero-based
round-robin shards from `cargo-mutants` 27.1.0. The pair advances each
week. Each shard currently contains two or three changes. We restrict
generation to VIR, discharge, refinement, and the generation and removal
of safety checks in lowering. Each change requires a separate rebuild.
This small sample gives us individual cases to investigate; it cannot
establish a kill rate for the entire verifier.

Each job runs a clean baseline and reports caught / (caught + missed)
in the Actions summary. Unbuildable changes are listed separately. A
timeout, failed baseline or incomplete shard gets no score. A survivor
fails the job. Before labelling one equivalent, explain why it cannot
affect a verdict or emitted check. Otherwise add a regression and replay
the change. Keep the commit, plan, test logs and classification together.

To replay, set `mutant_shard` on the Soundness workflow at the same
revision, or use `python3 scripts/verifier_mutants.py --shard 0` to list
the changes and add `--run` in a clean disposable Linux checkout with
Rust, cargo-mutants 27.1.0, GCC and Z3. Mutation happens in place.
The `faults` profile runs the library tests, `check_elimination`,
`soundness_differential` (60 programs), `vir`, `discharge`,
`refinement_differential`, `verifier_semantics` and `adversarial`.
Plans and raw results are under `target/verifier-mutants/<shard>/`.
