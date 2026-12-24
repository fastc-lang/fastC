# Fault injection run 12: 40 of 40 faults killed

The 1.6 integration branch (`integration/1.6`, 18 pull requests merged together): the 17 faults no run had
recorded (#288, #355, #356, #362, #321) and the 23 of runs 9 to 11 (#371, #287, #293) again on the merged
verifier. Suites: lib and 26 integration suites (adversarial, termination, spec_calls, specs_over_data,
v3_stateful, place_differential, library_boundaries, alloc, verifier_semantics, soundness_differential
with 40 programs and seed 0x005eed93, and 17 more), in four shards. `lower-untyped-requires-off`
(completeness only) survived those suites and was killed by `accepted_emits_valid_c` in a second pass over
all 122 test binaries.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `bv-narrowing-cast-defined` | smt | killed | v3_counters verifier_semantics |
| `alloc-indirect-ok` | alloc | killed | alloc |
| `alloc-loop-ok` | alloc | killed | alloc |
| `vc-subrange-goal-true` | vc | killed | adversarial |
| `vir-mul-hi-no-carry` | vir-lower | killed | library_boundaries |
| `export-checked-entry-removed` | check-removal | killed | adversarial library_boundaries |
| `tail-ensures-unchecked` | check-removal | killed | adversarial library_boundaries |
| `term-step-goal-true` | termination | killed | adversarial termination |
| `term-bound-unchecked` | termination | killed | termination |
| `term-gap-no-progress` | termination | killed | adversarial termination |
| `term-recursion-unchecked` | termination | killed | termination |
| `term-callee-unchecked` | termination | killed | adversarial termination |
| `term-indirect-ok` | termination | killed | adversarial termination |
| `term-counted-nonstrict` | termination | killed | adversarial termination |
| `term-counted-continue-ok` | termination | killed | adversarial termination |
| `term-counted-steps-collapsed` | termination | killed | adversarial termination |
| `term-model-confirmed` | termination | killed | termination |
| `lower-views-always-stable` | vir-lower | killed | adversarial specs_over_data |
| `lower-views-mref-harmless` | vir-lower | killed | specs_over_data |
| `lower-prelude-reads-unknown` | vir-lower | killed | specs_over_data |
| `lower-untyped-requires-off` | vir-lower | killed | accepted_emits_valid_c |
| `lower-rebound-container-len-kept` | vir-lower | killed | adversarial specs_over_data |
| `elim-container-at-unchecked` | check-removal | killed | specs_over_data |
| `vir-address-through-deref-refused` | vir-lower | killed | v3_counters v3_stateful |
| `lower-nested-call-args-refused` | vir-lower | killed | v3_stateful |
| `lower-call-arg-address-refused` | vir-lower | killed | v3_stateful |
| `lower-lent-locals-kept` | vir-lower | killed | adversarial termination v3_stateful |
| `lower-places-off` | vir-lower | killed | place_differential v3_stateful |
| `lower-places-always-tracked` | vir-lower | killed | adversarial v3_stateful |
| `lower-lent-places-kept` | vir-lower | killed | place_differential v3_stateful |
| `lower-place-stores-kept` | vir-lower | killed | adversarial v3_stateful |
| `spec-call-recursion-allowed` | spec-calls | killed | adversarial spec_calls |
| `spec-call-loop-allowed` | spec-calls | killed | adversarial spec_calls |
| `inline-requires-dropped` | spec-calls | killed | adversarial spec_calls |
| `inline-unguarded` | spec-calls | killed | adversarial spec_calls |
| `inline-v0-guarded` | spec-calls | killed | spec_calls |
| `inline-args-substituted` | spec-calls | killed | spec_calls |
| `spec-pred-change-unweighed` | spec-calls | killed | adversarial spec_calls |
| `spec-pred-capture` | spec-calls | killed | spec_calls |
| `pred-checks-dropped-unproven` | spec-calls | killed | spec_calls |
