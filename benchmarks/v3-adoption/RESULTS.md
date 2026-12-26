# V3 adoption: examples and documentation programs (#285)

The proposed 2.0 release default (#50) is V3. These numbers measure
how many repository programs meet V3 as written (before) or after
`fastc fix --v3` (after).

`run.py` proves every program of `examples/` (module files of
project examples are proven through their `main.fc`) and every
documentation block with a `main` that is meant to compile (blocks
under `documentation/docs/` and `docs/`) with `fastc prove --level V3`,
then runs `fastc fix --v3 --write` on a copy of each eligible program
with blockers and proves that copy again. V3 is
the RFC 0014 meaning: no runtime trap left (#258), with the verifier
coverage of #273 and #288.

## Windows and Linux replay through #575

With compiler and corpus `468eb3a0`, Windows x64, Z3 4.13.3, two workers
and 64 trials, 116/125 examples and 166/188 documentation programs passed
unchanged (282/313). Running `fix --v3` on copies added 42 clauses to 31
programs. All 125 examples and 188 documentation programs then passed.
The runner checked that each of the 22 excluded intentional traps had
a blocker and skipped the fixer for those programs.

[Linux release validation](https://github.com/fastc-lang/fastC/actions/runs/51978292785/job/160708631912)
at `2da339d4` reported the same counts for each corpus, including the
number of changed programs, added clauses and excluded traps.

This repeats the #574 result with the operand-order correction. The
measurement covers the selected programs and their obligations; prelude
assumptions and independent compiler correctness proofs remain separate.

## Windows guide updates through #571

With compiler `886f0ca5`, corpus `aa5987c1`, Z3 4.13.3, two workers
and 64 trials, 281/313 passed before fixes and 312/313 (99.7%) after.
Examples stayed at 116/125 before and 125/125 after. Documentation
reached 165/188 before and 187/188 after. The remaining program at
`documentation/docs/language/fastc-core.md:645` needs length facts
for the digest and the streaming context. The 22 intentional traps
remained excluded and all had blockers.

## Linux integration through #567

[Release run 51973683741](https://github.com/fastc-lang/fastC/actions/runs/51973683741)
at `0949fd13` used two workers and 64 trials. Examples passed 116/125
before and 125/125 after fixes. Documentation passed 158/188 before
and 180/188 after. The combined result was 274/313 before and 305/313
(97.4%) after. Both Linux entry-wrapper stack checks passed.

## Windows integration through #567

Compiler `886f0ca5`, corpus `43b639c8`, Windows x64, Z3 4.13.3,
two workers and 64 trials. This run supplies `baseline.json`.

| Corpus | Before | After | Programs edited | Clauses added | Intentional traps excluded |
|---|---:|---:|---:|---:|---:|
| Examples | 116/125 (92.8%) | 125/125 (100%) | 9 | 14 | 5 |
| Documentation | 156/188 (83.0%) | 178/188 (94.7%) | 22 | 28 | 17 |
| Total | 272/313 (86.9%) | 303/313 (96.8%) | 31 | 42 | 22 |

All five examples that failed in the [Linux run through #558](https://github.com/fastc-lang/fastC/actions/runs/51969779464)
passed on Windows before fixes. The ten outstanding documentation programs
include both Linux `@stack` examples: Windows cannot bound the CRT calls
inside the `main` wrapper. The runner keeps both in the denominator.

## Linux integration through #554

[Ubuntu release run 51968188545](https://github.com/fastc-lang/fastC/actions/runs/51968188545)
at `826c23d5` used two workers and 64 trials with the same gates as below.

| Corpus | Before | After | Programs edited | Clauses added | Intentional traps excluded |
|---|---:|---:|---:|---:|---:|
| Examples | 110/125 (88.0%) | 119/125 (95.2%) | 10 | 17 | 5 |
| Documentation | 157/188 (83.5%) | 179/188 (95.2%) | 22 | 28 | 17 |
| Total | 267/313 (85.3%) | 298/313 (95.2%) | 32 | 45 | 22 |

Six examples and nine documentation programs still failed after fixes.
The later sum-type example passed separately on Windows with exit code 154.

## Linux integration through #519 (Z3 4.13.3)

[Ubuntu release run](https://github.com/fastc-lang/fastC/actions/runs/51953471011)
at `94f3a768`, two workers and 64 trials. The baseline comparison used
`--tolerance 10`; the separate `--min-percent 90` gate checks each corpus
after fixes without rounding or tolerance.

| Corpus | Before | After | Programs edited | Clauses added | Intentional traps excluded |
|---|---:|---:|---:|---:|---:|
| Examples | 107/125 (85.6%) | 116/125 (92.8%) | 10 | 17 | 5 |
| Documentation | 156/188 (83.0%) | 178/188 (94.7%) | 22 | 28 | 17 |
| Total | 263/313 (84.0%) | 294/313 (93.9%) | 32 | 45 | 22 |

Both corpora cleared the gate. Nine examples and ten documentation
programs still failed V3 after fixes.

The [Linux repeat through #541](https://github.com/fastc-lang/fastC/actions/runs/51962608037)
at `db73f6bb` reproduced every count in this table. The later #547 run
on Windows checked only `tcp_echo_server.fc`, `compact_bodies.fc` and
the compact sum guide block. All three passed before fixes.

## Integration through #483 (Windows x64, Z3 4.13.3)

Compiler `f5e30629`, corpus and runner `bcb2c331`, two workers, 64 trials,
`--check benchmarks/v3-adoption/baseline.json --min-percent 90`. Both
corpora passed independently. The slot map passed unchanged, the only
addition to either pass list. All 22 intentional traps had blockers.
Two `@stack` documentation programs failed to compile on Windows and
remain in the denominator. The baseline uses the measured line numbers;
the integration's later prose shifts nine refinement examples by eight
lines without changing their source.

| corpus | programs | before | after `fix --v3` | changed | clauses added | intentional traps |
|---|---:|---:|---:|---:|---:|---:|
| examples | 125 | 106 | 115 (92.0%) | 10 | 17 | 5 |
| documentation | 188 | 154 | 176 (93.6%) | 22 | 28 | 17 |
| total | 313 | 260 | 291 (93.0%) | 32 | 45 | 22 |

## Integration through #474 (runner `1057b7bf`, Windows x64, Z3 4.13.3)

Both corpora passed the exact 90% gate. All 22 marked traps had V3
blockers. The run used the integrated compiler built at `26057be3`,
four workers, 64 trials, `--check benchmarks/v3-adoption/baseline.json`
and `--min-percent 90`. It passed the previous count baseline; the
new baseline records this run. The gains include source changes in
the examples and guides. Linux CI must confirm its own results.

| corpus | programs | before | after `fix --v3` | changed | clauses added | intentional traps |
|---|---:|---:|---:|---:|---:|---:|
| examples | 124 | 105 | 114 (91.9%) | 10 | 17 | 5 |
| documentation | 188 | 154 | 176 (93.6%) | 22 | 28 | 17 |
| total | 312 | 259 | 290 (92.9%) | 32 | 45 | 22 |

## Integration through #470 (`69f22c50`, Windows x64, Z3 4.13.3)

The 64-trial run passed the count baseline. Pooled adoption reached
90.7%, but the examples needed one more pass to reach 90% independently.
The older table rounded 111/124 to 90%.

| corpus | programs | before | after `fix --v3` | changed | clauses added | intentional traps |
|---|---:|---:|---:|---:|---:|---:|
| examples | 124 | 102 | 111 (89.5%) | 11 | 18 | 5 |
| documentation | 188 | 150 | 172 (91.5%) | 22 | 28 | 17 |
| total | 312 | 252 | 283 (90.7%) | 33 | 46 | 22 |

## 2026-12-25, PR #439 with main incorporated (`54ee8333`, Windows x64, Z3 4.13.3)

All 332 programs ran. Including the 22 intentional traps, **169/332**
passed before and **200/332 (60.2%)** after. All 22 failed V3 as expected.
The runner's adoption metric tracks them separately:

| corpus | programs | before | after `fix --v3` | changed | clauses added | intentional traps |
|---|---:|---:|---:|---:|---:|---:|
| examples | 123 | 62 | 71 | 17 | 28 | 5 |
| documentation | 187 | 107 | 129 | 25 | 32 | 17 |
| total | 310 | 169 | 200 (64.5%) | 42 | 60 | 22 |

The baseline check passed. The #285 target of 90% requires 279/310,
another 79 passes. Of the 110 failures, 108 had proof blockers and two
were compile errors: `documentation/docs/cli/stack.md:7` and
`docs/rfcs/0029-stack.md:12` require Linux x86-64 `cc` for `@stack`.
Both count as failures here.

Prioritize overflow (82 programs): track generic helper results
(`generic_id.fc`) and bound loop accumulators (`grep_lite.fc`). Also
track vector lengths through calls (`closure_demo.fc`) and check
return coverage (`advanced/state_machine.fc`): `call_site` and
`residual_trap` each affect 26 programs. Categories overlap.

Reproduce from the repository root in PowerShell with Z3 on `PATH`
(Python 3.11.8, Rust 1.101.0):

```powershell
$env:CARGO_TARGET_DIR = "$env:TEMP\opencode\fc-adopt-target"
$env:CARGO_BUILD_JOBS = "2"
$env:CARGO_INCREMENTAL = "0"
$env:CARGO_PROFILE_DEV_DEBUG = "0"
$env:FASTC_Z3 = (Get-Command z3.exe).Source
cargo build --locked --bin fastc
python -I -X utf8 benchmarks/v3-adoption/run.py --fastc "$env:CARGO_TARGET_DIR\debug\fastc.exe" `
  --jobs 4 --trials 64 --check benchmarks/v3-adoption/baseline.json --out adoption-local.json
```

## 2026-12-25, continued (Z3 5.5.0, 2.0 branch: #285 payloads, procedures, corpus)

The corpus now leaves out the programs that keep a check that can fail
on purpose: 22 of them (17 documentation blocks marked `<!-- doc-test:
traps -->`, 5 examples with a `// v3-adoption: traps (...)` line):
cookbook recipes that show a disproved call or a failing contract,
refinement and invariant failures, the intermediate steps of the
verify-a-parser tutorial, the agent-bug showcase's buggy version, and
similar. `run.py` still proves them, lists them, and fails `--check`
when one passes V3 (the marker would be stale). A `fastc review`
transcript quoted in a four-backtick fence is no longer counted as a
program. So the corpus is 307 programs (123 examples, 184 documentation
blocks); 329 counting the excluded ones.

| step | pass V3 before `fix --v3` | pass V3 after `fix --v3` |
|---|---|---|
| start of this run (96c87f64, 330 programs) | 154 (47%) | 173 (52%) |
| 1. corpus: accidental edge traps fixed, intentional ones excluded (307 programs) | 165 (54%) | 184 (60%) |
| 2. prelude readers promise their ranges | 166 (54%) | 185 (60%) |
| 3. `opt` / `res` payloads modelled; `fix --v3` states payload contracts | 174 (57%) | 198 (64%) |
| 4. `fix --v3` bounds typed counters and accumulators | 174 (57%) | 200 (65%) |
| 5. transparent procedures (out-parameters); place preconditions | 175 (57%) | **205 (67%)** |

| corpus | programs | pass V3 before | pass V3 after `fix --v3` | programs changed | clauses added | excluded |
|---|---|---|---|---|---|---|
| examples/ | 123 | 64 (52%) | 73 (59%) | 17 | 28 | 5 |
| documentation blocks | 184 | 111 (60%) | 132 (72%) | 23 | 30 | 17 |
| total | 307 | 175 (57%) | 205 (67%) | 40 | 58 | 22 |

Counting the 22 excluded programs as failures, 205 of 329 (62%) pass.

What each step did:

1. **Accidental edge traps** in teaching programs are fixed the way a
   reader would write them: `abs` excludes `-2147483648`, divisions
   exclude `MIN / -1` or take a `Positive` divisor, helpers get bounded
   `@requires`, the `hashmap` callbacks saturate, `sum4` adds in an
   `i64`; the reason is said where the page discusses the function.
2. **Prelude readers' ranges**: `fs::size_bytes >= -1`, `fs::exists` in
   `{0, 1}`, `cli::count >= 0`, and the lengths `vec::len` /
   `str::byte_count` did not already cover (`hashset::count`,
   `str16::unit_count`, `latin1::len`, `peer::str_len`) at most
   `isize::MAX`. The C-backed ones are trusted and checked at their
   `return`. (On this branch unsigned arithmetic wraps, so the length
   bounds pay off mostly once #416 checks it.)
3. **Payloads**: the payload of `some(v)` / `ok(v)` (integer or `bool`)
   is a variable beside the variant, through `if let`, `match`,
   `unwrap_or` (also in clauses), variables, arguments, returns and
   transparent helpers that take or return an `opt` / `res`; a callee's
   `@ensures` over `unwrap_or(result, d)` is assumed. `fix --v3` adds
   `@requires((unwrap_or(o, 0) >= -1073741824) && ...)` for a payload an
   `if let` binds, and the exact result of a helper returning an `opt`.
4. **Loops**: `fix --v3` bounds a counter of another type than its index
   through a cast, and an accumulator of literals or narrower terms by
   the index times the terms' range.
5. **Out-parameters**: a short procedure that writes only through `mref`
   parameters to scalars or structs is seen through at its calls; struct
   locals stay tracked when lent whole by `addrm`; `fix --v3` states
   preconditions over `deref(x)` and struct fields. Recursion is left as
   it was (a recursive helper's result is unknown without an `@ensures`).

With #416 (checked unsigned arithmetic, `feat/403-checked-unsigned` at
77e5bcef, not merged) merged into this branch (one documentation
conflict, resolved by keeping both texts): 171 (55%) before and **202 of
309 (65%)** after the fix (#416 adds two documentation blocks). Checked
unsigned arithmetic costs 5 programs (`unsafe` bodies whose unsigned
arithmetic is now a check no obligation describes, and unsigned
accumulators over data: `arrays-slices.md` `sum`, `tcp_echo_server`'s
byte count, `functions.md`'s `u64` counter at its edge).

**The #285 target (90%) is not met (67%).** What blocks the 102 programs
that fail after the fix (occurrences, in how many programs):

| what blocks | occurrences | programs | |
|---|---|---|---|
| overflow on a value the verifier leaves unknown | 170 | 55 | contents of a `HashMap` (`hashmap::lookup` / `put` results), strings built by the prelude (`str::byte_count` of a built `Str`, cast to `i32`), recursive helpers, calls through function pointers or closures (`vec::reduce`, `apply`), generic helpers (their instances have no types for VIR), enum payloads (`match` on `Shape_Rect(w, h)`), helpers that return structs, procedures with two `mref` parameters of one type, results of `extern` functions |
| prelude call site on an argument VIR does not model | 60 | 25 | indexing vectors whose length depends on data (`str::split`, `vec::map`, a JSON tokenizer's output, `vec::concat`), vectors of `Str`, addresses of struct fields as values |
| `residual_trap` | 37 | 23 | `unsafe`, `switch` without a `return` on every path, addresses of locals, a name declared twice with different types, C checks no obligation describes |
| overflow in a loop the invariants don't bound | 41 | 20 | accumulators over input of unbounded length (real for a long enough input: need a bound on the input, a guard or a wider type), loops over `HashMap` data |
| overflow that really fires at the type's edge | 19 | 12 | closures (no contract possible), recursive helpers, helpers whose author has to choose a bound (`fib`, `sum_to_n`, `pow`) |

Next steps that would move the most programs: enum payloads (as `opt` /
`res` ones are now), types for generic instances (so they can be
transparent), the lengths of strings built from literals, and, for the
programs themselves, guards before indexing vectors of data-dependent
length.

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
        --check benchmarks/v3-adoption/baseline.json --tolerance 10 --min-percent 90

and fails when fewer programs pass V3 after the fix than `baseline.json`
records, minus the tolerance per corpus (Z3 versions can prove slightly
different sets of goals). Raise the baseline when the numbers go up.

Independently, `--min-percent 90` requires at least 90% after fixes
in each corpus, using integer counts without the solver tolerance.
It requires `--check` and rejects partial runs selected with `--only`.
For a focused comparison without a percentage gate, save `--only PATTERN
--out subset.json`, then use `--only PATTERN --check subset.json`. Both
runs must select the same program names.
