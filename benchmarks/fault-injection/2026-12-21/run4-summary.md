# Fault injection run 4: 12 of 12 faults killed

The 12 faults of bounded quantifiers and slice elements (#89, RFC 0012).
Suites: lib, quantifiers, adversarial, soundness_differential (60 programs, seed 0x005eed93).
`vc-unmodelled-elems-kept` survived the first pass: its test's body took an address, which also
makes the parameters unstable, so the fault's path was never reached. The test and corpus case 116
now use a `switch`, and a second pass (quantifiers, adversarial) killed it.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `bv-select-bounds-dropped` | smt | killed | adversarial quantifiers |
| `bv-select-index-le` | smt | killed | adversarial quantifiers soundness_differential |
| `bv-quant-range-inclusive` | smt | killed | quantifiers soundness_differential |
| `bv-quant-forall-as-exists` | smt | killed | quantifiers soundness_differential |
| `bv-quant-body-traps-dropped` | smt | killed | adversarial quantifiers |
| `bv-skolem-shared` | smt | killed | quantifiers |
| `bv-assumed-exists-instantiated` | smt | killed | adversarial quantifiers soundness_differential |
| `vc-unmodelled-elems-kept` | vc | killed | adversarial quantifiers |
| `smt-instantiated-sat-is-final` | smt | killed | quantifiers |
| `iv-select-unchecked` | interval | killed | quantifiers |
| `lower-store-keeps-aliases` | vir-lower | killed | adversarial quantifiers |
| `lower-call-keeps-elems` | vir-lower | killed | adversarial quantifiers soundness_differential |

| Net | Faults caught |
|---|---|
| quantifiers | 12 |
| adversarial | 7 |
| soundness_differential | 5 |
