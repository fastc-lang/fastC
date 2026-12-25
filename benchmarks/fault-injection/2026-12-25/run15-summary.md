# Fault injection run 15: 5 of 5 faults killed

The 2.0 branch's V3 adoption models (#285), on `feat/2.0-v3-default` at 0042f366: the fault of
`lower-local-vec-elems-kept` (local `Vec` elements, which no run had recorded) and the four of this
branch's payload and procedure models. (Run 14 is #416's, on its own branch.) Suites: lib and 9
integration suites (v3_adoption, vir, res_inspection, adversarial, soundness_differential,
place_differential, v3_stateful, untrusted_types, sum_types), differential harness 150 programs,
seed 0x005eed93; then `adversarial` again with the corpus cases added for these models.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `lower-local-vec-elems-kept` | vir-lower | killed | v3_adoption |
| `lower-payload-kept-after-addrm` | vir-lower | killed | adversarial v3_adoption |
| `lower-unwrap-or-ignores-variant` | vir-lower | killed | adversarial v3_adoption |
| `lower-lent-struct-fields-kept` | vir-lower | killed | adversarial v3_adoption |
| `lower-procedure-writes-in-place` | vir-lower | killed | adversarial v3_adoption |

| Net | Faults caught |
|---|---|
| v3_adoption | 5 |
| adversarial | 4 |

A sixth fault, `lower-unknown-payload-kept` (an assignment whose payload VIR can't state
keeps the old one), was dropped before recording: lowering gives such a payload a fresh unknown
value (a havoc) rather than none, so the guarded path is only reached for a fresh variable, and the
fault could not change a verdict.
