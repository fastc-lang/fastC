# Fault injection run 13: 2 of 2 faults killed

Generic enums and structs (#292, #422), on `fix/422-generic-struct-analyses` (stacked on #421): the fault
#421 added for generic enum instances, which no run had recorded, and #422's for generic struct instances.
Suites: lib and 15 integration suites (adversarial, generic_structs, sum_types, heap_ownership,
ownership_soundness, escape_analysis, escape_soundness, no_alias, noalias_soundness, untrusted_types,
safe_code_holes, specs_over_data, accepted_emits_valid_c, error_golden, doc_guides).

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `enum-instance-payloads-unsubstituted` | typecheck | killed | accepted_emits_valid_c adversarial sum_types |
| `struct-instance-fields-unsubstituted` | typecheck | killed | accepted_emits_valid_c adversarial generic_structs |

| Net | Faults caught |
|---|---|
| accepted_emits_valid_c | 2 |
| adversarial | 2 |
| generic_structs | 1 |
| sum_types | 1 |
