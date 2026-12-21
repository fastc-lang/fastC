# Fault injection: 44 of 52 faults killed

Suites: 65 test binaries; differential harness: 150 programs, seed 0x005eed93.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `bv-signed-cmp-unsigned` | smt | killed | check_elimination discharge lib prove_cli refinement_differential refinements res_inspection soundness_differential soundness_regressions tutorial_verify_parser verification_levels vir |
| `bv-lt-as-le` | smt | killed | accepted_emits_valid_c check_elimination discharge lib refinement_differential refinements res_inspection soundness_differential spec_files vir |
| `bv-mul-overflow-narrow` | smt | killed | soundness_differential soundness_regressions |
| `bv-add-overflow-dropped` | smt | killed | check_elimination discharge interval_loops lib vir |
| `bv-div-min-minus-one` | smt | killed | check_elimination vir |
| `bv-div-zero-dropped` | smt | killed | check_elimination vir |
| `bv-cast-sign-extend` | smt | killed | soundness_differential |
| `bv-usize-no-wrap32` | smt | killed | discharge |
| `bv-shift-count-off-by-one` | smt | killed | check_elimination soundness_differential vir |
| `bv-shl-signed-overflow-dropped` | smt | killed | check_elimination soundness_differential vir |
| `bv-shr-logical` | smt | survived | - |
| `bv-short-circuit-unguarded` | smt | killed | lib soundness_differential soundness_regressions vir |
| `bv-neg-min-defined` | smt | killed | lib |
| `vc-else-assumes-cond` | vc | killed | check_elimination proof_determinism refinement_differential refinements res_inspection showcase_agent_bug soundness_differential spec_files vir |
| `vc-callsite-skipped` | vc | killed | check_elimination discharge ffi_variadic_null proof_cache res_inspection slice_len_shifts soundness_differential verification_levels vir |
| `vc-bounds-goal-true` | vc | killed | check_elimination slice_len_shifts soundness_differential |
| `vc-ghost-traps-assumed` | vc | survived | - |
| `vc-loop-no-havoc` | vc | killed | check_elimination discharge first_run refinement_differential soundness_differential spec_files vir |
| `vc-break-true` | vc | killed | soundness_differential |
| `vc-void-falloff-true` | vc | killed | vir |
| `vc-usize-64-only` | vc | killed | check_elimination discharge |
| `vc-goal-traps-dropped` | vc | killed | soundness_regressions vir |
| `smt-unknown-is-unsat` | smt | killed | proof_determinism soundness_differential |
| `iv-add-hi-off-by-one` | interval | killed | check_elimination interval_loops lib refinement_differential soundness_differential vir |
| `iv-unsigned-clamped` | interval | killed | lib soundness_differential vir |
| `iv-narrow-le-off-by-one` | interval | killed | check_elimination interval_loops refinement_differential soundness_differential vir |
| `iv-cast-clamped` | interval | killed | soundness_differential |
| `iv-goal-exec-mode` | interval | killed | vir |
| `iv-loop-one-round` | interval | killed | check_elimination discharge first_run interval_loops refinement_differential soundness_differential spec_files vir |
| `iv-lt-fact-kept` | interval | killed | check_elimination lib |
| `iv-bounds-le` | interval | killed | check_elimination lib soundness_differential |
| `iv-rem-bound` | interval | survived | - |
| `iv-usize-64-only` | interval | killed | check_elimination |
| `syn-signed-nonneg` | syntactic | killed | discharge lib prove_cli soundness_differential |
| `syn-fold-unbounded` | syntactic | killed | lib soundness_regressions |
| `syn-strict-tautology` | syntactic | killed | lib |
| `lower-drop-requires` | vir-lower | killed | accepted_emits_valid_c check_elimination discharge interval_loops proof_cache proof_determinism refinements res_inspection showcase_agent_bug soundness_regressions spec_files verification_levels vir |
| `lower-narrow-cview-ignored` | vir-lower | survived | - |
| `lower-callee-ensures-unstable` | vir-lower | killed | check_elimination |
| `lower-step-not-havocked` | vir-lower | killed | soundness_differential |
| `lower-params-stable` | vir-lower | killed | check_elimination vir |
| `lower-signed-narrowing-cast` | vir-lower | survived | - |
| `refine-nonneg-is-nonzero` | refine | killed | lib |
| `elim-detail-ignored` | check-removal | survived | - |
| `elim-in-spec` | check-removal | survived | - |
| `elim-at-v1` | check-removal | killed | refinements verification_levels |
| `elim-duplicate-span` | check-removal | survived | - |
| `entry-removed-exported` | check-removal | killed | build_discharge check_elimination showcase_agent_bug |
| `entry-syntactic-grade` | check-removal | killed | check_elimination |
| `entry-one-site-enough` | check-removal | killed | check_elimination doc_guides res_inspection soundness_differential spec_quality |
| `callsite-for-skipped` | check-removal | killed | check_elimination lib soundness_differential |
| `v3-unknown-passes` | gate | killed | lib proof_determinism |

| Net | Faults caught |
|---|---|
| check_elimination | 25 |
| soundness_differential | 23 |
| vir | 20 |
| lib | 15 |
| discharge | 10 |
| refinement_differential | 7 |
| res_inspection | 6 |
| soundness_regressions | 6 |
| interval_loops | 5 |
| refinements | 5 |
| spec_files | 5 |
| proof_determinism | 4 |
| verification_levels | 4 |
| showcase_agent_bug | 3 |
| accepted_emits_valid_c | 2 |
| first_run | 2 |
| proof_cache | 2 |
| prove_cli | 2 |
| slice_len_shifts | 2 |
| build_discharge | 1 |
| doc_guides | 1 |
| ffi_variadic_null | 1 |
| spec_quality | 1 |
| tutorial_verify_parser | 1 |
