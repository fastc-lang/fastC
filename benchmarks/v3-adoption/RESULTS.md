# V3 adoption: examples and documentation programs (#285)

`run.py` proves every program of `examples/` (115 files; module files of
project examples are proven through their `main.fc`) and every
documentation block with a `main` that is meant to compile (163 blocks
under `documentation/docs/` and `docs/`) with `fastc prove --level V3`,
then runs `fastc fix --v3 --write` on a copy and proves it again. V3 is
the RFC 0014 meaning: no runtime trap left (#258), with the verifier
coverage of #273 and #288.

## 2026-12-22 (Z3 5.5.0, this branch on #288)

| corpus | programs | pass V3 before | pass V3 after `fix --v3` | programs changed | clauses added |
|---|---|---|---|---|---|
| examples/ | 115 | 45 (39%) | 50 (43%) | 20 | 32 |
| documentation blocks | 163 | 67 (41%) | 80 (49%) | 19 | 23 |
| total | 278 | 112 (40%) | 130 (47%) | 39 | 55 |

**The #285 target (90% after `fix --v3` and a handful of hand
annotations) is not met.** `fix --v3` takes 18 programs to V3 and
removes blocking obligations from 21 more; 148 still fail. What blocks
them after the fix (occurrences, in how many programs):

| what blocks | occurrences | programs | why the fix can't add it |
|---|---|---|---|
| overflow in `main` | 112 | 53 | demo arithmetic on values `main` gets from calls whose result no exact `@ensures` can state: loops, struct fields, prelude calls (`vec::len`, `str::len`) |
| overflow in a function | 84 | 38 | the function already has a contract (adding a `@requires` would weaken it: these are real traps at the type's edge, e.g. `0 - x` at `MIN`), or the operands come from calls, loops or struct fields |
| `call_site` | 69 | 36 | prelude preconditions on vectors whose length VIR does not track (containers of `Str`, vectors behind struct fields or `mref` aliases) |
| `residual_trap` | 50 | 43 | bodies the verifier does not model: an address taken of a local, `unsafe`, `switch`, pointers, a missing `return` |
| `bounds`, `div_by_zero`, `shift` | 22 | 15 | contracted functions, or indexes computed in loops over data |
| `ensures`, `refinement`, `invariant_preserved` | 12 | 12 | contracts that don't hold or need a richer invariant |

So reaching 90% needs verifier coverage first (#271: specs over struct
fields and containers, modelled `main` bodies with addresses and
`switch`), then hand-written contracts on the demo functions that have
real edge-case traps. The fix itself is conservative by design: it never
weakens a contract, so a function whose contract is too weak for its
body keeps blocking until a person decides.

## CI

`.github/workflows/ci.yml` (job `skill`) runs

    python3 -I benchmarks/v3-adoption/run.py --fastc target/release/fastc \
        --check benchmarks/v3-adoption/baseline.json --tolerance 10

and fails when fewer programs pass V3 after the fix than `baseline.json`
records, minus the tolerance per corpus (the runner's apt Z3 is older
than the 5.5.0 the baseline was made with, and Z3 releases prove a
little more or less). Raise the baseline when the numbers go up.
