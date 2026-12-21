# Fault injection: 10 of 10 faults killed

Suites: 75 test binaries; differential harness: 150 programs, seed 0x005eed93.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `escape-local-is-caller` | escape | killed | accepted_emits_valid_c adversarial doc_guides error_golden escape_analysis escape_soundness |
| `escape-inner-scope-ok` | escape | killed | accepted_emits_valid_c adversarial doc_guides error_golden escape_analysis |
| `escape-call-result-fresh` | escape | killed | adversarial doc_guides escape_analysis escape_soundness |
| `escape-mref-args-ignored` | escape | killed | accepted_emits_valid_c adversarial doc_guides error_golden escape_analysis escape_soundness |
| `moves-forget-move` | moves | killed | adversarial doc_guides heap_ownership ownership_soundness |
| `moves-release-not-consuming` | moves | killed | adversarial doc_guides heap_ownership |
| `moves-join-forgets` | moves | killed | adversarial doc_guides heap_ownership ownership_soundness |
| `moves-defer-ignored` | moves | killed | adversarial doc_guides heap_ownership |
| `moves-borrowed-copy-ok` | moves | killed | adversarial doc_guides heap_ownership |
| `moves-generic-copy-ok` | moves | killed | adversarial doc_guides heap_ownership |

| Net | Faults caught |
|---|---|
| adversarial | 10 |
| doc_guides | 10 |
| heap_ownership | 6 |
| escape_analysis | 4 |
| accepted_emits_valid_c | 3 |
| error_golden | 3 |
| escape_soundness | 3 |
| ownership_soundness | 2 |
