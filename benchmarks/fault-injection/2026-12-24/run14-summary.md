# Fault injection run 14: 4 of 4 faults killed

Checked unsigned arithmetic (#403, RFC 0033), on `feat/403-checked-unsigned` rebased onto `main` after generic enums
and structs (#421, #424) and V3 explanations (#408): the three faults it adds (the SMT encoding dropping the unsigned
overflow fact, the interval tier widening an unsigned overflow instead of trapping, the C wrapping unsigned arithmetic
outside `@overflow(wrap)`) and `iv-unsigned-clamped`, which now plants its bug in wrapping arithmetic
(`@overflow(wrap)`) instead of in all unsigned arithmetic. Suites: lib and 11 integration suites (adversarial,
discharge, check_elimination, narrow_arithmetic, vir, verifier_semantics, interval_loops, soundness_differential with
40 programs and seed 0x005eed93, v3_idioms, slice_len_shifts, termination), the `faults` profile with the
`fault-injection` feature, one run per fault after a clean baseline. Run 13's two faults
(`enum-instance-payloads-unsubstituted`, `struct-instance-fields-unsubstituted`) were run again on the same tree and
are still killed.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `iv-unsigned-clamped` | interval | killed | lib verifier_semantics |
| `bv-unsigned-overflow-dropped` | smt | killed | adversarial check_elimination discharge lib slice_len_shifts soundness_differential termination v3_idioms vir |
| `iv-unsigned-overflow-wraps` | interval | killed | adversarial discharge lib slice_len_shifts soundness_differential v3_idioms vir |
| `lower-unsigned-unchecked` | check-removal | killed | adversarial discharge narrow_arithmetic soundness_differential |

| Net | Faults caught |
|---|---|
| adversarial | 3 |
| discharge | 3 |
| lib | 3 |
| soundness_differential | 3 |
| slice_len_shifts | 2 |
| v3_idioms | 2 |
| vir | 2 |
| check_elimination | 1 |
| narrow_arithmetic | 1 |
| termination | 1 |
| verifier_semantics | 1 |
