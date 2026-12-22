# Incremental builds at scale: results

Question (#231): **are we capable of incremental builds at scale?**

Short answer: **not yet, and the gap is now measured.** At 100K lines,
after this change, a warm `fastc prove` takes about 2.3 s and `fastc
check` about 1.3 s whatever the edit, because every run re-checks the
whole program; the C compiler then recompiles one 8 MB translation unit
(about 7.5 s at `-O0`). Before this change it was worse in a way that
would not have survived 2.0: the warm proof cache, lowering and the JSON
report were quadratic in the size of the program, so at 250K lines a
no-op `fastc prove` took about two minutes and a V3 build after a
one-line edit almost four. This change removes the quadratic costs, runs
the front end once per `fastc check`, and proves in parallel: 2.8x
(`check`) to 7.4x (`prove`) faster at 100K and 9x to 30x at 250K, with
identical verdicts.
[RFC 0015](../../docs/rfcs/0015-incremental-builds-at-scale.md) lays out
the remaining work against #231's targets.

**Phase 1 (per-module check, [below](#phase-1-per-module-check))**:
`fastc check` after an edit at 100K lines takes 0.31 s instead of 1.5 s
(4.7x, interleaved, load 33 to 55) and 0.8 s instead of 3.9 s at 250K,
with peak memory down from 556 MB to 172 MB at 100K; the LSP checks a
module file in its project (#253). **Phase 2 (obligation records,
[below](#phase-2-obligation-records))**: a warm `fastc prove` after a body
edit at 100K takes about 2.5 s instead of 11 s on a heavily loaded machine
(and about 1 s of CPU), with byte-identical reports. **Phase 3
(translation units, [below](#phase-3-translation-units))**: a no-op
`fastc build --cc` at 100K takes 0.13 s of CPU instead of 8.3 s, and a
build after a body edit 4.9 s instead of 21 s.

## Phase 1: per-module check

`fastc check` reads every module file whose text and whose dependencies'
function interfaces are unchanged since a successful check with its
function bodies blanked, and takes those functions' call edges and lints
from the check's record (RFC 0015 phase 1, `crates/fastc/src/db/units.rs`).
The prelude is cached the same way. Interleaved with `main` at #256 as
before (`ab.py --steps check,check_body,check_contract,...`, each round
runs the old compiler then the new one), minimum of the rounds:

| 100K lines (200 modules), 5 rounds, load 33 to 55 | before | after | speed-up | peak RSS before → after |
|---|---:|---:|---:|---:|
| `fastc check`, no-op | 1.51 s | 0.31 s | 4.8x | 556 → 172 MB |
| `fastc check` after a body edit | 1.54 s | 0.31 s | 4.9x | 556 → 172 MB |
| `fastc check` after a contract edit | 1.47 s | 0.32 s | 4.5x | 556 → 173 MB |
| `fastc prove`, no-op (unchanged by phase 1) | 6.0 s | 7.4 s | load | 715 → 606 MB |
| `fastc prove` after a body edit (unchanged by phase 1) | 6.5 s | 6.5 s | load | 716 → 606 MB |

| 10K lines (20 modules), 5 rounds, load 48 to 77 | before | after | speed-up |
|---|---:|---:|---:|
| `fastc check`, no-op | 0.42 s | 0.050 s | 8x |
| `fastc check` after a body edit | 0.30 s | 0.085 s | 3.5x |
| `fastc check` after a contract edit | 0.47 s | 0.089 s | 5x |
| `fastc prove` after a body edit | 0.67 s | 0.50 s | 1.3x |

| 250K lines (500 modules), 3 rounds, load 36 to 66 | before | after | speed-up | peak RSS before → after |
|---|---:|---:|---:|---:|
| `fastc check`, no-op | 4.00 s | 0.78 s | 5.1x | 1309 → 949 MB (first round, no records yet) |
| `fastc check` after a body edit | 3.88 s | 0.79 s | 4.9x | 1309 → 379 MB |
| `fastc check` after a contract edit | 3.83 s | 0.90 s | 4.3x | 1309 → 379 MB |

The 100K rows ran with the prelude cached too; the 10K and 250K rows
before it was. The prove rows did not
change in this phase beyond a cheaper monomorphization (only signatures of
functions are copied now); their spread is the machine's load. A contract
edit re-checks the edited module and the modules that call it (here 2
of 200); a type, `impl` or constant edit re-checks every module. What is
left of a warm `fastc check` at 100K (pass times from `--timing`, load
about 30): reading and hashing the 200 files and their records and
parsing the blanked files 42 ms, monomorphization 60 ms, VIR lowering of
the lints 30 ms, type checking 40 ms (declarations and the edited module),
resolve 32 ms, desugar 17 ms, the call-graph passes 14 ms, process
start-up and output the rest. Every module's declarations and contracts
are still checked on every run, which is what keeps a CLI check above
0.1 s; the compiler service (phase 4) keeps them in memory.

The LSP, `didChange` to diagnostics and to the background proof, minimum
of 3 edits (`lsp_latency.py`, load 25 to 40):

| 100K lines, LSP | before | after |
|---|---:|---:|
| `src/main.fc` → diagnostics | 0.81 s | 0.18 s |
| `src/main.fc` → `fastc/proved` | 4.1 s | 2.8 s |
| `src/m0100.fc` (a module file) → diagnostics | wrong: one false `undefined name` error | 0.20 s, checked in its project (#253) |
| `src/m0100.fc` → `fastc/proved` | never proven | 3.2 s |

**Equality.** `benchmarks/scale/equiv.py` (a CI job, *Incremental equals
clean*) runs a scripted sequence of edits on `scale_10k` (two body edits,
a contract edit, a reset, a type error and its fix, a misleading contract
and its removal, an entry-file edit) and after each one compares `fastc
check` (text, exit code and JSON) and `fastc prove --output-format json`
with warm caches against a clean run without caches: identical, with
18 to 21 of the 21 units (20 modules and the prelude) checked from their
records. `crates/fastc/tests/module_queries.rs` does the same on a small
project with closures, generics, impls, `@noalloc` and `@purity(pure)`
reached through an elided module, lints, nested module files and failing
checks.

## Phase 3: translation units

A dev build is split into one translation unit per source file plus a
shared header (RFC 0015 phase 3); `fastc build --cc` compiles only the
units whose objects are not cached, in parallel, and skips the link when
nothing changed. `--release` still compiles one unit.

Interleaved, phase 2 (before, one 8 MB unit) against phase 3 (after),
`fastc build --level V3 --cc` of `scale_100k_nospec` (202 units), minimum
of 3 rounds, load 70 to 140. CPU is user + system time of fastc and its
children (Z3, the C compiler): on this loaded machine wall time is mostly
waiting for a CPU, so CPU time is the comparison:

| 100K lines | before, wall | before, CPU | after, wall | after, CPU |
|---|---:|---:|---:|---:|
| no-op build | 23.1 s | 8.3 s | 0.37 s | 0.13 s |
| build after a body edit | 32.2 s | 20.6 s | 11.1 s | 4.9 s |
| build after a contract edit | 41.1 s | 18.4 s | 10.2 s | 4.2 s |

After a body edit one unit of 202 is compiled (about 0.15 s of `cc -O0`)
and 202 objects are linked; the rest is fastC: a build still runs the
front end, lowering and emission over every module (`--timing` of one such
build: front end about 0.7 s, discharge with the function records 0.8 s
plus Z3 for the edited function, lowering 0.3 s, emission 0.2 s, at load
about 90). Eliding unchanged modules in a build, as `check` and `prove` do,
is the remaining step to the 2 s target.

The split program behaves as the single file: `tests/units_build.rs`
builds a three-module program with each C compiler of the host (CI: `cl`,
`clang-cl` and mingw-w64 `gcc` on Windows) with warnings as errors,
compares its exit code and output with the single file compiled whole,
and checks that a body edit recompiles one unit and a no-op links nothing.
`equiv.py --steps build` compares the program a split build makes (exit
code, output) and the C and assumptions it writes with a clean build after
every edit of the sequence.

## Phase 2: obligation records

`fastc prove` elides unchanged modules as `fastc check` does, and takes
their functions' obligations from the module's record; the function-level
proof cache holds each function's obligations too, so an unchanged
function in a module that is proven again is not rebuilt (RFC 0015 phase
2, `crates/fastc/src/discharge/record.rs`). On the way, the assumptions
ledger every `fastc prove` prints (#183) and entry-check planning (#87)
stopped scanning the report once per obligation: the ledger alone took 6 s
of a warm `fastc prove` at 100K lines.

Interleaved, phase 1 (before) against phase 2 (after), minimum of the
rounds; the machine was shared with other agents' builds and tests, so
the load is high and every number is an upper bound:

| 100K lines (200 modules), 5 rounds, load 47 to 57 | before | after | peak RSS before → after |
|---|---:|---:|---:|
| `fastc prove`, no-op | 12.1 s | 1.97 s | 629 → 555 MB |
| `fastc prove` after a body edit | 11.2 s | 2.45 s | 629 → 557 MB |
| `fastc prove` after a contract edit | 15.7 s | 2.88 s | 629 → 559 MB |

| 10K lines (20 modules), 5 rounds, load 174 to 257 | before | after |
|---|---:|---:|
| `fastc prove`, no-op | 0.30 s | 0.17 s |
| `fastc prove` after a body edit | 0.58 s | 0.22 s |
| `fastc prove` after a contract edit | 0.88 s | 0.77 s |

Single runs at 100K: a no-op `fastc prove` took 1.06 s of CPU (load 113),
against 4.5 s of CPU over 16 threads (2.0 s wall) with the modules' records
switched off (`FASTC_INCREMENTAL=0`, function records still on). The
single-file 10K budget fixture (`contracts_10k`, one file, so only the
entry file's record and the function records apply): a warm `fastc prove`
in 0.15 s of CPU instead of 0.53 to 0.75 s (load 131).

What is left of a warm no-op `fastc prove` at 100K (pass times from
`--timing`): reading the 201 module records (100 KB each) 110 ms and
decoding their 39K obligations 120 ms, loading the module files 45 ms,
the front end over declarations 230 ms, discharge bookkeeping, levels,
entry-check planning and the lints of refined types 300 ms, and printing
the 39K-line report.

**Equality.** `equiv.py` compares `fastc prove --output-format json` too:
identical to a clean run after every edit of the sequence, with 19 to 22 of
the 22 units (the entry file, 20 modules, the prelude) proven from their
records. The function records were compared on every `.fc` file under
`examples/` and the adversarial corpus (217 files: `fastc prove
--output-format json` warm against cold, identical), and both on every
project in the repository with an entry file (`check` and `prove`, warm
against clean, identical). `module_queries.rs` has a test in which a body edit in one
module changes whether another module may assume its `@ensures` (the
callee starts assigning a parameter): the elided module's record does not
hold, the proof runs again without records, and the report matches a
clean one; turning that check off makes the test fail.

## Summary at 100K lines

Interleaved before/after (each round runs the old compiler, then the new
one, so both see the same machine load), minimum of 5 rounds, 200 modules:

| 100K lines, warm | before | after | speed-up | CPU before → after | peak RSS before → after |
|---|---:|---:|---:|---:|---:|
| `fastc check` (after a contract edit) | 3.75 s | 1.32 s | 2.8x | 3.75 → 1.32 s | 597 → 554 MB |
| `fastc prove`, no-op | 16.60 s | 2.25 s | 7.4x | 16.59 → 4.95 s | 573 → 693 MB |
| `fastc prove` after a body edit | 16.52 s | 2.28 s | 7.2x | 16.50 → 5.13 s | 573 → 693 MB |
| `fastc prove` after a contract edit | 16.55 s | 2.32 s | 7.1x | 16.51 → 5.12 s | 573 → 693 MB |

Load average during the run: 4 (1 min), 24 (15 min).

Cold runs (empty caches), minimum of 2 interleaved rounds:

| 100K lines, cold (empty caches) | before | after | speed-up | CPU before → after |
|---|---:|---:|---:|---:|
| `fastc prove` | 20.9 s | 3.63 s | 5.8x | 20.2 → 13.5 s |
| `fastc build --level V3`, fastC only | 19.7 s | 3.58 s | 5.5x | 19.0 → 13.4 s |
| `cc -O0` on the emitted C (8.0 MB, 229K lines) | 7.6 s | 7.2 s | same C | |
| no-op `fastc build --level V3 --cc` | 7.3 s | 7.4 s | the C compiler reruns | |

CPU time rises relative to wall time after: up to 16 functions are
proven at once, so Z3 runs in parallel.

LSP, `didChange` of `src/main.fc` to its diagnostics and to the
background proof (`proveDebounceMs: 0`), minimum of 3 edits:

| 100K lines, LSP | before | after |
|---|---:|---:|
| `didChange` of `src/main.fc` → its diagnostics (whole-program check) | 0.80 s | 0.76 s |
| `didChange` of `src/main.fc` → `fastc/proved` (background proof, warm caches) | 20.9 s | 2.86 s |
| `didChange` of a module file (`src/m0100.fc`) → its diagnostics | | 0.024 s, but **wrong**: one false `undefined name 'm0099::g0_grow'` error, and no proof |

Minimum of 6 edits over two sessions. The LSP's check path is unchanged
by this work (it never ran the lints' second pass); its proofs go through
the same discharge as `fastc prove`.

## All sizes

Before is `main` at 1.5 (7766664); after is this branch. One process per
run; edits are distinct for every run, so their SMT queries are new.
Minimum of 3 runs (2 at 250K; cold rows 1 run). The before and after
columns ran at different times on a shared machine, so compare them
loosely; the interleaved tables above are the fair comparison.

Wall clock, seconds, before → after:

| Measurement | 10k | 50k | 100k | 250k |
|---|---:|---:|---:|---:|
| `fastc check`, cold | 1.59 → 0.21 | 4.55 → 0.68 | 4.73 → 1.36 | 35.8 → 3.12 |
| `fastc check`, no-op re-run | 1.39 → 0.20 | 3.22 → 0.67 | 9.73 → 1.37 | 34.5 → 3.21 |
| `fastc check` after a body edit | 1.37 → 0.19 | 3.04 → 0.72 | 12.1 → 1.38 | 29.8 → 3.34 |
| `fastc check` after a contract edit | 1.40 → 0.18 | 4.68 → 0.74 | 8.38 → 1.33 | 29.0 → 3.30 |
| `fastc prove`, cold caches | 7.26 → 1.74 | 24.3 → 3.52 | 84.4 → 3.74 | 182.9 → 20.2 |
| `fastc prove`, no-op (warm caches) | 0.59 → 0.28 | 5.77 → 1.90 | 43.8 → 2.28 | 114.0 → 7.86 |
| `fastc prove` after a body edit | 0.80 → 0.28 | 5.94 → 1.52 | 50.1 → 2.28 | 115.8 → 8.46 |
| `fastc prove` after a contract edit | 0.76 → 0.32 | 5.81 → 1.12 | 19.0 → 2.46 | 121.8 → 7.77 |
| `fastc build --level V3` (fastC only), cold | 5.19 → 1.68 | 10.5 → 2.56 | 21.0 → 3.85 | 191.9 → 8.60 |
| C compiler on the output, `-O0` | 1.03 → 0.80 | 4.00 → 3.92 | 8.57 → 7.53 | 27.6 → 18.8 |
| C compiler on the output, `-O2` | 3.33 → 2.41 | 13.3 → 12.3 | 31.1 → 28.3 | 161.8 → 62.7 |
| no-op `fastc build --level V3 --cc` | 0.88 → 0.77 | 4.10 → 3.63 | 8.95 → 7.44 | 57.3 → 23.3 |
| `fastc build --level V3` after a body edit | 0.72 → 0.30 | 4.94 → 1.27 | 16.6 → 2.85 | 227.8 → 7.12 |
| `fastc build --level V3` after a contract edit | 1.44 → 0.35 | 6.26 → 1.29 | 43.0 → 2.43 | 200.4 → 15.0 |
| peak RSS of fastc (MB) | 99 → 117 | 311 → 372 | 577 → 714 | 1411 → 1711 |
| emitted C (MB / K lines) | 0.8 / 23 | 4.0 / 115 | 8.0 / 229 | 20.1 / 571 |
| lines / modules | 10147 / 20 | 50625 / 100 | 101223 / 200 | 253025 / 500 |

CPU time (user + sys), seconds, before → after:

| Measurement | 10k | 50k | 100k | 250k |
|---|---:|---:|---:|---:|
| `fastc check`, cold | 1.03 → 0.21 | 4.49 → 0.68 | 4.71 → 1.36 | 34.4 → 3.12 |
| `fastc check`, no-op re-run | 1.08 → 0.20 | 3.19 → 0.67 | 9.67 → 1.37 | 31.9 → 3.21 |
| `fastc check` after a body edit | 1.01 → 0.19 | 3.03 → 0.72 | 11.8 → 1.38 | 29.7 → 3.34 |
| `fastc check` after a contract edit | 0.95 → 0.18 | 3.79 → 0.74 | 8.29 → 1.33 | 28.6 → 3.29 |
| `fastc prove`, cold caches | 5.55 → 7.47 | 13.7 → 11.2 | 63.9 → 13.6 | 174.1 → 38.9 |
| `fastc prove`, no-op (warm caches) | 0.59 → 0.58 | 5.77 → 3.29 | 28.2 → 5.07 | 113.6 → 15.5 |
| `fastc prove` after a body edit | 0.80 → 0.57 | 5.94 → 3.11 | 34.3 → 5.17 | 114.2 → 18.5 |
| `fastc prove` after a contract edit | 0.70 → 0.59 | 5.78 → 2.58 | 18.9 → 5.47 | 117.5 → 14.4 |
| `fastc build --level V3` (fastC only), cold | 4.17 → 7.37 | 9.71 → 9.94 | 20.5 → 14.0 | 148.8 → 23.6 |
| C compiler on the output, `-O0` | 0.86 → 0.80 | 3.91 → 3.61 | 8.34 → 7.32 | 23.2 → 18.3 |
| C compiler on the output, `-O2` | 3.31 → 2.41 | 13.3 → 12.2 | 30.7 → 28.0 | 69.7 → 62.5 |
| no-op `fastc build --level V3 --cc` | 0.88 → 0.77 | 4.03 → 3.61 | 7.60 → 7.29 | 23.7 → 19.9 |
| `fastc build --level V3` after a body edit | 0.71 → 0.60 | 4.94 → 2.68 | 16.4 → 6.23 | 143.8 → 17.0 |
| `fastc build --level V3` after a contract edit | 1.15 → 0.66 | 5.84 → 2.84 | 42.4 → 5.17 | 167.3 → 13.6 |
| peak RSS of fastc (MB) | 99 → 117 | 311 → 372 | 577 → 714 | 1411 → 1711 |
| emitted C (MB / K lines) | 0.8 / 23 | 4.0 / 115 | 8.0 / 229 | 20.1 / 571 |
| lines / modules | 10147 / 20 | 50625 / 100 | 101223 / 200 | 253025 / 500 |

### Scaling

Before (main at 1.5), one scale for all rows:

```text
check_body
    10k #                                          1.37 s
    50k #                                          3.04 s
   100k ##                                        12.13 s
   250k #####                                     29.80 s
prove_body
    10k #                                          0.80 s
    50k #                                          5.94 s
   100k #########                                 50.06 s
   250k ####################                     115.78 s
build_body
    10k #                                          0.72 s
    50k #                                          4.94 s
   100k ###                                       16.58 s
   250k ######################################## 227.81 s
cc_O0
    10k #                                          1.03 s
    50k #                                          4.00 s
   100k ##                                         8.57 s
   250k #####                                     27.61 s
```

After:

```text
check_body
    10k #                                          0.19 s
    50k ##                                         0.72 s
   100k ###                                        1.38 s
   250k #######                                    3.34 s
prove_body
    10k #                                          0.28 s
    50k ###                                        1.52 s
   100k #####                                      2.28 s
   250k ##################                         8.46 s
build_body
    10k #                                          0.30 s
    50k ###                                        1.27 s
   100k ######                                     2.85 s
   250k ###############                            7.12 s
cc_O0
    10k ##                                         0.80 s
    50k ########                                   3.92 s
   100k ################                           7.53 s
   250k ########################################  18.76 s
```

`check_body`, `prove_body` and `build_body` are the runs after a
one-function-body edit; `cc_O0` is the C compiler on the whole emitted
program, which any edit reruns. Before, the proof and build rows grow
quadratically: from 100K to 250K lines (2.5x), a no-op `fastc prove` went
from 16.6 s (interleaved run) to 114 s, and a V3 build after a body edit
from 16.6 s to 228 s. After, they grow about linearly (single-threaded,
in-process: 5.0 s at 100K and 12.5 s at 250K for a warm `prove`), and the
C compiler is the largest cost of an edit-build cycle.

## Where the time goes

Sampling profiles (pprof at 997 Hz on a harness linking the `fastc`
library, single-threaded) at 100K lines.

**Warm `fastc prove`, before** (18.6 s in the harness):

| | share |
|---|---:|
| Proof cache keys: SHA-256 of a key carrying every same-named function's contract in all 200 modules | 23% |
| Formatting those contracts and types into the keys (`expr_to_source`, `format!`) | 25% |
| Lowering to C (linear scans of the 39K-obligation report per check site), output discarded by `prove` | 16% |
| Rebuilding cached functions' obligations (VCs, interval analysis) | 14% |
| Front end (parse, resolve, typecheck, mono, policy passes) | 8% |
| Other | 14% |

**Warm `fastc prove`, after this change**, run on one thread
(`FASTC_PROVE_JOBS=1`, 5.0 s in the harness; 12.5 s at 250K):

| | share |
|---|---:|
| Rebuilding cached functions' obligations to overlay cached verdicts (call-site, safety-check, `@ensures` and refinement VCs, with interval analysis) | ~30% |
| Front end (parse, resolve, typecheck, mono, policy passes) | ~20% |
| Proof cache keys (canonical text, type fingerprints, SHA-256) and record lookups | ~9% |
| Misleading-contract lints (every lint query encoded, hashed and looked up) | ~5% |
| VIR lowering and program collection | ~4% |
| Other discharge work (per-function bookkeeping, IDs, entry-check planning, report assembly) | ~32% |

With 16 proof threads the per-function part shrinks and the front end,
which is sequential, sets the floor: the 2.3 s warm `fastc prove` at 100K
is about 1.3 s of front end and about 1 s of everything else.

**`fastc check` (front end)**, by pass (`--timing`, 100K): typecheck ~40%
(expression type recording, escape and move analysis), mono ~15%, the
whole-program policy passes (`noalloc_check`, `annotation_check`,
`module_graph`, `cap_check`) ~15%, module loading and parsing ~10%, resolve
~10%, desugar and refinement preparation ~8%, AST clones and drops spread
through all of them. No pass dominates and none is superlinear (1.7 s at
100K, 3.1 s at 250K in-process): the front end needs caching per module,
not a faster pass.

## What this change fixed

| Fix | Before | After |
|---|---|---|
| Proof cache key: qualified callees resolved, the declared name ignored, interfaces formatted once | key of each function ~O(modules) | ~O(its callees) |
| Lowering looks up the discharge report through an index | O(checks x obligations) | O(checks) |
| `fastc prove` (and `check`'s lints) skip generating C they throw away | lowering + emission on every run | only for `@panics(never)` / `@example` |
| `fastc check` runs the front end once, lints without generating obligations | front end twice, plus full syntactic discharge and C | front end once, plus lints |
| Functions proven on up to 16 threads, merged in order | one thread | `FASTC_PROVE_JOBS`, default available parallelism |
| Type fingerprint sort with a cached key | key built per comparison | per element |
| `fastc prove --output-format json` and the text report look up partner invariants and assumed `@ensures` through the index | O(obligations²) (4.5 s of a 7 s run at 100K) | O(obligations) |

Verdicts: identical. `fastc prove --output-format json` is byte-identical
between the old and new compiler on `scale_10k` cold, warm and after body
and contract edits; an incremental run is byte-identical to a clean run
after each edit kind; the C of `fastc build --level V3` is byte-identical;
`fastc check` (text and JSON, exit code) is identical on all 243 `.fc`
files under `examples/` and `crates/fastc/tests/`, and `fastc prove
--output-format json` on the 84 examples and adversarial cases. New
proof-cache tests edit one module's contract and check that the other
module's same-named functions stay cached while every caller (same module,
another module, root) is re-proven and matches an uncached run.

## What remains (see RFC 0015)

1. **The front end re-checks everything** (about 1.3 s at 100K, 3.2 s at
   250K for `fastc check`). Needs per-module queries (phase 1) and, for the
   100 ms target, a warm process (phase 4). *Phase 1 done for `fastc
   check` (0.31 s at 100K, see above); `prove` and `build` still run the
   whole front end.*
2. **Warm proofs still rebuild every cached function's obligations**
   (phase 2, obligation fingerprints), and the lints re-encode every query.
   *Phase 2 done: unchanged modules and functions are proven from their
   records.*
3. **One C translation unit**: `cc -O0` takes about 7.5 s at 100K and 19
   to 28 s at 250K for any edit, `-O2` about 30 s and 60 to 160 s; a no-op
   `fastc build --cc` reruns it (phase 3, per-module objects and a link
   skip).
   *Phase 3 done for dev builds: one unit per module, an object cache and a
   link skip; `--release` keeps one unit.*
4. **The LSP** re-checks the whole program on every edit of `main.fc`, and
   checks a module file on its own, so every cross-module reference in it
   is reported as unresolved (measured: `m0100.fc` of `scale_100k` gets
   `undefined name 'm0099::g0_grow'` and is never proven; #253). Phase 4.
   *Phase 1 checks a module file through its project's entry file and
   checks module by module (0.2 s at 100K, #253 fixed).*
5. **Memory**: peak RSS is about 1.4 to 1.7 GB at 250K lines (about 6.5 KB
   per line), slightly more with parallel proofs.

## Methodology

- **Fixtures**: `fastc bench --write-fixture scale_{10k,50k,100k,250k}`,
  deterministic. One module file per 500 lines (20 to 500 modules), each
  with a refined type, a struct, a generic struct and function, `Vec` and
  `HashMap` use, syntactic and Z3-only contracts (branches, a loop with
  `@invariant`s), a refinement flow, a call into the previous module, and
  an `@implements` binding to `specs/core.fcs`. Nothing is disproved;
  about 39K obligations at 100K, 10K of them reach Z3 on a cold run.
  `fastc build` uses the `_nospec` variant: the spec gate refuses specs no
  person approved in `specs.lock`, and the generator must not approve.
- **Edits**: body: `g0_grow`'s `return (x + k)` becomes
  `return ((x + n) + k)` in the middle module; contract: its
  `@requires(x <= 1000)` becomes `@requires(x <= 1000 + n)`, which changes
  the proofs of its callers in two modules. Each run uses a new `n`.
- **Commands**: `fastc check src/main.fc`, `fastc prove src/main.fc`,
  `fastc build --level V3`, and the C compiler command `fastc build --cc`
  runs (`cc build/main.c -o build/main -g -O0 -lm`; `-O2` for release).
  "No-op" re-runs with nothing changed; "cold" deletes `.fastc/`, `build/`
  and the global build cache first.
- **Timing**: wall clock per process, and user + sys CPU time from
  `wait4`; peak RSS from `wait4`. Scripts: `run.py` (all sizes), `ab.py`
  (interleaved), `lsp_latency.py` (LSP), `report.py` (tables).
- **Machine**: 12th Gen Intel i9-12950HX (24 threads), 62 GB, Pop!_OS 24.04,
  gcc 13.3, Z3 (`z3 --version`: 5.5.0), Rust 1.95 release build. **Shared with
  other agents' builds**: load average ranged from 5 to 165 during the
  runs (recorded in the JSON). Every number is a minimum over runs, which
  filters most of the noise; CPU time is shown because it is less
  sensitive to load than wall time for single-threaded work.

## Caveats

- The load on the machine makes single numbers uncertain by up to 2x
  (the same `cc -O0` on the same file took 8 s and 28 s an hour apart).
  The trends (quadratic vs linear, which pass dominates) are robust; the
  interleaved tables are the best before/after comparison.
- The fixtures are generated: uniform module sizes, a linear chain of
  module dependencies and one shape of function. Real programs have
  deeper call graphs, bigger functions and more generics, which move the
  balance between front end, proofs and C. #99's realistic program is the
  cross-check.
- `fastc prove` prints every obligation (97K lines at 250K), and that
  output is part of its time.
- Parallel proofs raise peak memory (about +15% at 10K to 100K) and
  multiply CPU time on a cold run (Z3 processes in parallel); wall time
  falls.
- The 10K budget fixture `contracts_10k` is a single file; the scale
  fixtures are what #231 asks about.
