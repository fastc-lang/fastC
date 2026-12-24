# Fault injection run 14: 4 of 4 faults killed

Checked unsigned arithmetic (#403, RFC 0033), on `feat/403-checked-unsigned` (based on `integration/1.6`): the three
faults it adds (the SMT encoding dropping the unsigned overflow fact, the interval tier widening an unsigned overflow
instead of trapping, the C wrapping unsigned arithmetic outside `@overflow(wrap)`) and `iv-unsigned-clamped`, which now
plants its bug in wrapping arithmetic (`@overflow(wrap)`) instead of in all unsigned arithmetic. Suites: lib and 11
integration suites (adversarial, discharge, check_elimination, narrow_arithmetic, vir, verifier_semantics,
interval_loops, soundness_differential with 40 programs and seed 0x005eed93, v3_idioms, slice_len_shifts,
termination), a debug build with the `fault-injection` feature, one run per fault after a clean baseline.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `bv-unsigned-overflow-dropped` | smt | killed | lib adversarial check_elimination discharge slice_len_shifts soundness_differential termination v3_idioms vir |
| `iv-unsigned-overflow-wraps` | interval | killed | lib adversarial discharge slice_len_shifts soundness_differential v3_idioms vir |
| `lower-unsigned-unchecked` | check-removal | killed | adversarial discharge narrow_arithmetic soundness_differential |
| `iv-unsigned-clamped` | interval | killed | lib verifier_semantics |
