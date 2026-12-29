# Checking emitted scalar C with Frama-C WP (#104)

**WP agreement and time per function are unmeasured.** This experiment
prepares real fastC output for an independent check. The Windows host had
no Frama-C, WSL or Docker. Clang accepts ACSL as comments; the successful
C tests below say nothing about whether WP parses or proves the annotations.
There are no WP verdicts or disagreements to report yet.

The question is whether a source contract proven on VIR still holds for
the **emitted C definition**. [sample.c](sample.c) contains the four
representative definitions and six named postconditions. The adapter
checks that regenerating this sample yields the checked-in text.
No compiler changes are required.

## Measured coverage at `bfe53f08`

Prepared on Windows x86-64 with fastC 1.6, Z3 4.13.3, Python 3.12.16
and Clang 23.1.7. The two coverage denominators are different:

* **Examples:** lexical inventory of line-leading `@requires(` and
  `@ensures(` in `examples/**/*.fc`, including indented annotations.
  33 of 130 files had matches. This excludes `.fcs` files, inherited
  specs and inline clauses. Only [ensures_demo.fc](../../examples/ensures_demo.fc)
  was compiled for this experiment. Its three postconditions were proven
  by fastC. The other 68 postconditions were outside the selected file;
  no inference about their translatability or verdicts follows.

  | Files | `.fc` files | Requires | Ensures | Ensures prepared |
  | --- | ---: | ---: | ---: | ---: |
  | `ensures_demo.fc` | 1 | 0 | 3 | 2 |
  | `tutorials/verify_parser/` | 7 | 19 | 24 | 0 |
  | `templates/` | 3 | 1 | 11 | 0 |
  | `showcase/` | 3 | 6 | 8 | 0 |
  | Remaining examples | 116 | 42 | 25 | 0 |
  | Total | 130 | 68 | 71 | 2 |

* **#30:** compiled the entire unedited `contracts_10k` project generated
  by [the benchmark fixture generator](../../crates/fastc/src/bench/fixture.rs).
  Its V2 discharge report has 980 proven postconditions. The adapter
  prepared **784/980 (80%)** from 588 functions. The repeated groups
  exercise three selected body shapes; they are highly correlated.

  | Family | Functions | Ensures | Ensures prepared | Emitted operation |
  | --- | ---: | ---: | ---: | --- |
  | `area` | 196 | 392 | 392 | `w * h` |
  | `withdraw` | 196 | 196 | 196 | `balance - amount` |
  | `grow` | 196 | 196 | 196 | `x + step`, step 1…97 |
  | `span` | 196 | 196 | 0 | checked subtraction and trap |
  | `combine`, `sum`, `main` | 393 | 0 | 0 | calls, loops, runtime data |

  The 2,156 entry preconditions and 1,978 proven call-site obligations
  are separate. A WP `requires` is an assumption for the callee. These
  isolated units cannot establish the calling context.

Clang compiled all 589 positive definitions with 786 postconditions. The
driver **executed one input**, `pick_larger(1, 0)`. The original returned
1. The negative control replaces the emitted then-branch initializer
`__ensures_result = a` with `__ensures_result = b`, leaving the ACSL
unchanged. The driver caught the wrong return. This simulates a lowering
error after a successful source proof. Exclude the control from coverage
and agreement counts.

The 1.7 prototype with #404 reproduced the full preparation counts,
checked-in sample and both C witness outcomes. Replaying its emitted C
with just the 197 excluded subtraction handlers changed back to `fc_trap();`
gave identical exclusion records and selected units.

## Reproduce

Use Python 3.9+, Z3 and Clang on `PATH`. Run from the repository root
with either the original 1.6 compiler or the 1.7 prototype with #404.
Record the compiler revision as well as `fastc --version`: the prototype
can still print `fastc 1.6`. Use a separate fresh `--out` for each run.

```sh
python3 -B benchmarks/frama-c/test_experiment.py
FASTC_PROVE_JOBS=1 python3 -B benchmarks/frama-c/prepare.py
```

`prepare.py` accepts `--fastc PATH`, `--cc PATH` and `--out DIR`. It
requires a fresh output directory (default `target/frama-c`), creates
its own proof cache and runs `fastc bench --write-fixture contracts_10k`
followed by `fastc compile --level V2 --prove --reproducible` for each
input. Keep the full `.c` and `.json` pairs, `coverage.json` (per-file
inventory, goals, safety checks and exclusions) and `units/*.c`. The
Python tests exercise adapter rejection and mock a zero tool exit; they
never invoke WP.

### Linux replay (proposed, untested here)

Use a Linux x86-64 environment with Frama-C WP, RTE and a Why3-configured
Alt-Ergo. Record versions and confirm Alt-Ergo is detected before use:

```sh
frama-c -version
why3 --version
alt-ergo --version
frama-c -wp-detect
python3 -B benchmarks/frama-c/wp.py
```

The default run uses four single-function units and the mutant. For
example, to inspect one goal set directly:

```sh
frama-c -machdep x86_64 -main pick_larger -lib-entry \
  -wp -wp-fct pick_larger -wp-rte -warn-signed-overflow \
  -wp-prover qed,alt-ergo -wp-timeout 10 -wp-print \
  target/frama-c/units/pick_larger.c
```

Check `target/frama-c/wp-sample/` before scaling. `wp.py --all` runs
589 positive units and the mutant, writing `wp-all/`. Pass the same
`--out DIR` to both scripts if using a different preparation directory.
Each run requires a fresh log subdirectory. `runs.jsonl` records the
arguments, expected IDs, return code, control flag and elapsed wall time
per function, including process startup and preprocessing. The 10-second
prover limit is per goal. Report the median and tail of positive function
times separately for each corpus, including incomplete runs and listing
tool errors separately.

### Review procedure

1. Inspect each `.log` for parsing, preprocessing, prover and model
   warnings. Check that the named function, all expected postconditions,
   frame condition and applicable runtime-error (RTE) checks were analyzed.
   `PO_ef752fbe93` maps to `PO-ef752fbe93` in `demo.json`, for example.
   Record each original ID once, even if WP splits it into multiple goals.
   A zero exit is `needs_review`, never an automatic valid verdict.
2. Require the original `pick_larger` goals to close. The mutant violates
   `PO-ef752fbe93` (`\result >= a`) at `(1,0)`; `\result >= b` still
   holds. A valid verdict on the former would invalidate the experiment.
   Missing goals, parse failures and timeouts cannot validate a control.
3. For each corpus, report fully WP-confirmed IDs divided by all selected
   fastC-proven IDs attempted, with unresolved, timeout, tool error and
   confirmed discrepancy counts alongside. Count confirmation only when
   the associated safety and frame goals also close. This is one-way
   confirmation of a selected positive set. Report excluded and unrun
   IDs separately. Never treat an unproved goal alone as a counterexample.
4. For every discrepancy retain source, raw C, annotated unit, reports,
   command, tool versions and witness. Check domain/width and annotation
   translation, then preprocessing and RTE assumptions. Replay concrete
   inputs on the raw C and compare with the source semantics. Escalate a
   reproducible lowering error under [SECURITY.md](../../SECURITY.md).

## Translation and limits

The adapter reads source predicates independently of the emitted C and
cross-checks their text and order against the discharge report. It accepts
only the selected `i32` signatures and simple `>=`/`<=` comparisons of
parameters, results and small constants. Parameters are never assigned.
It maps `result` to `\result` and adds `assigns \nothing;`. It copies
whole matched function definitions, preserving even internal `#line`
directives. The isolated header supplies `<stdint.h>` and `FC_INTERNAL`
as `static` (omitting the runtime's unused attribute). It neither rewrites
arithmetic nor assumes removed checks as ACSL axioms. The narrow patterns
in [prepare.py](prepare.py) are specific to these inputs, not a parser.

* The predicates need only mathematical comparisons. The **C operations**
  must also be defined at signed 32-bit width. `area` bounds both operands
  by 0…1000, `withdraw` requires `0 <= amount <= balance`, and `grow` adds
  at most 97 to 0…1000. Require WP's signed overflow checks as well as
  return properties. Plain mathematical addition would miss C overflow.
* `abs(INT32_MIN)` and `span(INT32_MIN, INT32_MAX)` can trap. Their
  postconditions hold on normal return. Exclusion requires a retained
  overflow check and an emitted `__builtin_sub_overflow` guard calling
  `fc_trap()` (1.6) or `fc_trap_site` (#404, signed overflow with the
  matching check ID). Neither handler is allowed in selected units.
* A scalar index comparison can translate directly. Actual access safety
  also needs valid memory, extents and aliasing assumptions. No pointer
  bounds, `Str`/`Vec` representation, slices, loops, unsigned wrapping,
  shifts, function calls, FFI or prelude behavior are checked here.

## Recommendation

Keep this opt-in for now. Before a high-assurance CI gate, pin a Linux
toolchain, validate both controls, measure costs, automate per-ID status
collection with a tested WP interface, and reject incomplete coverage of
the requested scope. Preserve logs alongside [certification evidence](../../documentation/docs/reference/certification.md).
The extraction, source interpretation, assumed C environment, WP model
and provers remain trusted. This check stops at C and cannot validate
the production C compiler, linker or machine code.

For a concern about a wrong solver answer, #34's independent certificate
checker can cover many VIR obligations without a second source-to-contract
mapping. A valid certificate for the original query cannot detect the
post-emission mutation above. For lowering assurance, WP targets that
specific gap at the cost of an additional translation and toolchain.
Use both where justified; relative cost and agreement need Linux data.
