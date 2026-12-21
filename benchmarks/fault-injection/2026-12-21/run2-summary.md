# Fault injection: 13 of 18 faults killed, 5 survived but can't change a verdict

Suites: 68 test binaries; differential harness: 150 programs, seed 0x005eed93.

| Fault | Layer | Status | Caught by |
|---|---|---|---|
| `bv-shr-logical` | smt | killed | verifier_semantics |
| `vc-ghost-traps-assumed` | vc | killed | verifier_semantics |
| `iv-rem-bound` | interval | killed | verifier_semantics |
| `lower-narrow-cview-ignored` | vir-lower | harmless | VIR's model of lowering's type inference agrees with the typechecker on every expression VIR lowers (a literal on the left is i32, a constant or a call its declared type), so the refusal never fires today; it guards against the two drifting |
| `lower-signed-narrowing-cast` | vir-lower | harmless | every C compiler fastC supports (gcc, clang, zig cc, MSVC) converts to a narrower signed type by two's-complement truncation, which is what the fault models; VIR refuses it only because C11 leaves it implementation-defined |
| `elim-detail-ignored` | check-removal | harmless | a proven check's detail (type i32, len 4, slice s) always matches lowering's own view of the operation, because VIR refuses arithmetic whose C type would differ; the comparison is the backstop for that refusal |
| `elim-in-spec` | check-removal | harmless | VIR places safety checks only in body code, never in a clause, @assert, @invariant or ghost expression, so no proven check has a span inside a specification |
| `elim-duplicate-span` | check-removal | harmless | no two obligations of one function share a kind and a non-empty span (synthetic code gets an empty span, which never removes a check) |
| `panics-callee-not-never-ok` | panics | killed | accepted_emits_valid_c adversarial error_golden panics_examples |
| `panics-library-callee-ok` | panics | killed | adversarial panics_examples |
| `panics-unmodelled-ok` | panics | killed | adversarial panics_examples |
| `panics-checks-ignored` | panics | killed | adversarial annotations_v13 panics_examples |
| `panics-missing-return-ok` | panics | killed | adversarial panics_examples |
| `panics-no-propagation` | panics | killed | adversarial panics_examples |
| `example-underdetermined-entailed` | examples | killed | adversarial doc_guides panics_examples |
| `example-contradicted-ok` | examples | killed | adversarial doc_guides panics_examples |
| `example-requires-ignored` | examples | killed | adversarial doc_guides panics_examples |
| `example-params-unstable-ok` | examples | killed | adversarial doc_guides |

| Net | Faults caught |
|---|---|
| adversarial | 10 |
| panics_examples | 9 |
| doc_guides | 4 |
| verifier_semantics | 3 |
| accepted_emits_valid_c | 1 |
| annotations_v13 | 1 |
| error_golden | 1 |
