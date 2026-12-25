# V3 adoption: examples and documentation programs (#285)

Since 2.0 (#50) V3 is the default level of `fastc build --release`, so
these numbers are the share of the repository's programs whose release
build passes as written (before) or after `fastc fix --v3` (after).

`run.py` proves every program of `examples/` (128 programs; module files of
project examples are proven through their `main.fc`) and every
documentation block with a `main` that is meant to compile (202 blocks
under `documentation/docs/` and `docs/`) with `fastc prove --level V3`,
then runs `fastc fix --v3 --write` on a copy and proves it again. V3 is
the RFC 0014 meaning: no runtime trap left (#258), with the verifier
coverage of #273 and #288.

## 2026-12-25 (Z3 5.5.0, 2.0 branch: V3 release default #50, verifier coverage #285)

The corpus has grown since 2026-12-22 (330 programs: 128 examples, 202
documentation blocks). Measured on `main` at 3a82fd19 (with #408's
explanations), then after each change of this branch:

| fastc | pass V3 before `fix --v3` | pass V3 after `fix --v3` |
|---|---|---|
| `main` (3a82fd19) | 143 (43%) | 161 (49%) |
| + transparent helpers: a direct call to a short, loop-free, read-only function returns its body's value | 150 (45%) | 167 (51%) |
| + elements of local integer `Vec`s through `vec::push` / `set` / ...; `math::min` / `max` / `clamp` exact | 152 (46%) | 170 (52%) |
| + helpers with refined parameters | 153 (46%) | 171 (52%) |
| + fields of local structs initialised by a literal; models through a transparent call are real runs | 154 (47%) | 173 (52%) |

| corpus | programs | pass V3 before | pass V3 after `fix --v3` | programs changed | clauses added |
|---|---|---|---|---|---|
| examples/ | 128 | 59 (46%) | 67 (52%) | 21 | 35 |
| documentation blocks | 202 | 95 (47%) | 106 (52%) | 15 | 18 |
| total | 330 | 154 (47%) | 173 (52%) | 36 | 53 |

For comparison, the unsigned-arithmetic branch (#416,
`feat/403-checked-unsigned` at 3dcc9629, which predates #408 and #421)
gave 138 (42%) before and 156 of 329 (47%) after the fix: unsigned
overflow becomes an obligation, so it lowers these numbers by about five
programs when it lands, until #423 proves the prelude functions it leaves
with checks.

Outside the corpus: every `fastc new` project (binary, library,
ffi-wrapper, `--specs`, `--template parser|out-param|state-machine`)
builds with `fastc build --release` at V3 as generated, and 10 of the 12
fastc-core packages build at V3 (unchanged: `fastc-core-base64` and
`fastc-core-sqlite` fail at V3 with this compiler and with `main`'s, as
RFC 0014 recorded).

**The #285 target (90%) is still far.** What blocks the 157 programs that
fail after the fix (occurrences, in how many programs):

| what blocks | occurrences | programs | |
|---|---|---|---|
| overflow on a value the verifier leaves unknown | 195 | 73 | results of prelude calls (`str::len`, `hashmap::get`, `vec::get` on vectors from other functions), `opt` / `res` payloads, recursive helpers, functions with an `mref` result, structs from calls |
| overflow that really fires at the type's edge | 39 | 26 | functions with a contract (adding a `@requires` would weaken it) or called through a function pointer |
| overflow in a loop the invariants don't bound | 39 | 21 | accumulators over data: need a bound on the input or a guard |
| prelude call site on an argument VIR does not model | 33 | 15 | vectors of `Str`, vectors returned by `vec::map` / `str::split`, addresses of struct fields |
| `residual_trap` | 40 | 29 | `unsafe`, `switch` without a `return`, addresses of locals, C checks no obligation describes |
| bounds in loops, `ensures`, `div_by_zero`, `shift`, `refinement` | 40 | 30 | richer invariants, real edge cases |

Next steps that would move the most programs: postconditions for the
prelude's readers (`str::len`, `vec::len` of returned vectors,
`hashmap::get`), `opt` / `res` payloads of transparent functions, and #423.

## 2026-12-22 (Z3 5.5.0, this branch on `main` with RFC 0014, #258)

| corpus | programs | pass V3 before | pass V3 after `fix --v3` | programs changed | clauses added |
|---|---|---|---|---|---|
| examples/ | 116 | 45 (39%) | 50 (43%) | 21 | 33 |
| documentation blocks | 166 | 68 (41%) | 81 (49%) | 19 | 23 |
| total | 282 | 113 (40%) | 131 (46%) | 40 | 56 |

**The #285 target (90% after `fix --v3` and a handful of hand
annotations) is not met.** `fix --v3` takes 18 programs to V3 and
removes blocking obligations from 22 more; 151 still fail. What blocks
them after the fix (occurrences, in how many programs):

| what blocks | occurrences | programs | why the fix can't add it |
|---|---|---|---|
| overflow in `main` | 100 | 46 | demo arithmetic on values `main` gets from calls whose result no exact `@ensures` can state: loops, struct fields, prelude calls (`vec::len`, `str::len`) |
| `call_site` | 97 | 43 | prelude preconditions on vectors whose length VIR does not track here (local vectors and `mref` parameters are tracked by #273 / #288, not yet on `main`; containers of `Str`, vectors behind struct fields) |
| overflow in a function | 60 | 29 | the function already has a contract (adding a `@requires` would weaken it: these are real traps at the type's edge, e.g. `0 - x` at `MIN`), or the operands come from calls, loops or struct fields |
| `residual_trap` | 70 | 59 | bodies the verifier does not model: an address taken of a local, `unsafe`, `switch`, pointers, a missing `return` |
| `bounds`, `div_by_zero`, `shift` | 22 | 15 | contracted functions, or indexes computed in loops over data |
| `ensures`, `refinement`, `invariant_preserved` | 12 | 12 | contracts that don't hold or need a richer invariant |

On the #288 stack (local `Vec` lengths, struct fields, `mref` vector
parameters) the same run gave 112 -> 130 of 278 (an older corpus), so
that coverage moves few of these programs on its own.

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
