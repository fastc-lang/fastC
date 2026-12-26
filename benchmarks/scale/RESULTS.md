# Incremental builds at scale: results

## Linux release through #632

[Hosted run](https://github.com/fastc-lang/fastC/actions/runs/52004335696),
one cold sample and the faster of two warm samples, in seconds:

| Lines | Process | Cold | No change | Body edit | Body edit RSS (MiB) |
|---|---|---:|---:|---:|---:|
| 10K | fresh | 0.53 | 0.09 | 0.11 | 47 |
| 10K | daemon | 0.54 | 0.07 | 0.09 | 29 |
| 100K | fresh | 3.30 | 0.52 | 0.58 | 182 |
| 100K | daemon | 3.33 | 0.40 | 0.44 | 161 |

Fresh rows show peak RSS. Daemon rows show the largest post-request
resident sample, which can miss temporary allocations. New matrix runs
also record `daemon_hwm_mb` from Linux `VmHWM`. This peak spans all
requests since daemon startup, including the cold request. It cannot
isolate memory used by one edit. Earlier reports labelled both kinds of
measurement “peak RSS”. The 10K and 100K edit targets remain unmet.

## Linux release through #554

The [Ubuntu release run through #554](https://github.com/fastc-lang/fastC/actions/runs/51968188545)
measured 90 ms fresh and 80 ms resident for a 10K body edit, and 560 ms
fresh and 470 ms resident at 100K. Neither resident time meets its target.
The variation across hosted runs below matters when comparing changes.

## Linux repeat through #541 (`db73f6bb`)

The [combined release run](https://github.com/fastc-lang/fastC/actions/runs/51962608037)
used the same two-run warm protocol below. Wall times are in seconds.

| Lines | Process | Cold | No change | Body edit |
|---|---|---:|---:|---:|
| 10K | Fresh | 0.36 | 0.07 | 0.09 |
| 10K | Daemon | 0.35 | 0.07 | 0.09 |
| 100K | Fresh | 2.40 | 0.43 | 0.47 |
| 100K | Daemon | 2.42 | 0.36 | 0.40 |

The resident 100K body check saved 70 ms on this host. It still takes
four times the #231 target. At 10K neither configuration reached 10 ms.
These are `check` times; compilation and linking cost extra.

## Linux resident checks (`94f3a768`)

[Ubuntu release run](https://github.com/fastc-lang/fastC/actions/runs/51953471011),
Z3 4.13.3. `matrix.py --fastc fresh=target/release/fastc --fastc
resident+daemon=target/release/fastc --sizes 10k,100k --commands check
--edits cold,noop,body --runs 2 --work "$RUNNER_TEMP"` interleaved fresh
processes and daemon requests. Each request had to appear in the daemon
log. Times are wall seconds, one cold run and the faster of two warm runs.

| Lines | Process | Cold | No change | Body edit | Resident MiB after body edit (max) |
|---|---|---:|---:|---:|---:|
| 10K | Fresh | 0.51 | 0.09 | 0.12 | — |
| 10K | Daemon | 0.50 | 0.08 | 0.10 | 33 |
| 100K | Fresh | 3.21 | 0.56 | 0.62 | — |
| 100K | Daemon | 3.28 | 0.48 | 0.54 | 96 |

The daemon's resident memory after a request differs from peak memory
during a check. Its 10K sample was below 64 MiB, but 100 ms exceeds
#31's 10 ms target. At 100K, 540 ms exceeds #231's 100 ms target.
These runs measured checks only. The socket regression compared output
and exit status for a working program, a type error and a repair before
reusing the same daemon for two builds.

## Windows release compiler (`f5e30629`)

`cargo build --locked --release -p fastc --bin fastc`, Windows x64,
12 logical CPUs, Z3 4.13.3. Wall seconds from `matrix.py --report`,
one cold check and the minimum of three runs for each warm edit:

| Lines | Cold | No change | Body | Signature | Contract | New function |
|---|---:|---:|---:|---:|---:|---:|
| 10K | 1.59 | 0.23 | 0.36 | 0.39 | 0.41 | 0.32 |
| 50K | 5.25 | 0.70 | 0.76 | 0.90 | 0.85 | 0.84 |
| 100K | 10.31 | 1.42 | 1.57 | 1.53 | 1.43 | 1.55 |
| 250K | 24.89 | 3.18 | 3.60 | 3.40 | 2.81 | 3.21 |

These are local `check` measurements. Warm checks still grow with
project size. The run excludes proof time, C compilation, daemon reuse
and peak memory. Release CI budgets require separate measurements.

### Windows peak working set

A second run of the same release binary used `--commands check --edits
cold,noop,body --runs 2 --cold-runs 1` with other tests running locally.
The table gives the maximum compiler working set in MiB for each edit
and minimum wall time for a body edit. Memory and time can come from
different rounds. Child processes are excluded from working set.

| Lines | Cold MiB | No change MiB | Body MiB | Body seconds |
|---|---:|---:|---:|---:|
| 10K | 94.5 | 45.1 | 46.5 | 0.27 |
| 50K | 271.8 | 105.4 | 107.0 | 0.81 |
| 100K | 493.4 | 181.3 | 182.5 | 1.16 |
| 250K | 1143.1 | 389.1 | 390.4 | 3.10 |

## Windows runner smoke test (2026-12-26)

One run per edit, debug compiler `26057be3`, Windows x64, Z3 4.13.3,
with concurrent local builds and tests. Wall seconds for `check` only:

| Lines | Cold | No change | Body | Signature | Contract | New function |
|---|---:|---:|---:|---:|---:|---:|
| 50K | 25.15 | 9.19 | 6.93 | 5.58 | 5.54 | 4.47 |
| 100K | 48.45 | 10.74 | 7.30 | 3.98 | 5.50 | 6.62 |

These timings exercise the runner. Assess #231's targets separately
using repeated runs of a release compiler on CI hardware.

## Earlier measurements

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

**Phase 4 (builds from records and a compiler service,
[below](#phase-4-builds-from-records-and-a-compiler-service))**: a `fastc
build --level V3 --cc` after a one-function body edit at 100K lines takes
1.7 s (2.3 s of CPU, the C compiler and the link included) instead of
3.7 s (4.8 s of CPU), and 1.5 s through the experimental `fastc daemon`;
after a signature edit or a new function, 1.7 to 1.9 s instead of 5.7 to
6.3 s (2.2 to 2.3 s of CPU instead of 32 to 36 s: one or two translation
units are compiled again instead of all 202). At 1M lines, 23 s instead
of 59 s. The build's C, report and program are identical to a clean
build's after every edit.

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

## Phase 4: builds from records and a compiler service

A build (`fastc build`, at every level, V3 included) now elides unchanged
modules as `fastc check` and `fastc prove` do (RFC 0015 phase 4,
`crates/fastc/src/db/units.rs`, `crates/fastc/src/lower/mod.rs`): an
unchanged module's obligations **and its C** come from its record, and only
the edited module, and the modules whose view of it changed, are checked,
proven and lowered. Measured interleaved (each round runs the three
compilers in turn on their own copies of the fixture), minimum of 3 rounds,
`benchmarks/scale/matrix.py`; "before" is `main` at 3a82fd1 (phases 1 to 3),
"daemon" is this branch through `fastc daemon`. CPU is user + system time
of fastc and its children (Z3, the C compiler; for the daemon, the
daemon's and its children's), so it includes the C compiler and the link:

| 100K lines (`scale_100k_nospec`, 200 modules), load 5 to 26 | before | after | after, daemon | CPU before → after → daemon |
|---|---:|---:|---:|---:|
| `fastc build --level V3 --cc` after a body edit | 3.70 s | **1.72 s** | **1.51 s** | 4.76 → 2.25 → 1.49 s |
| after a signature edit (a parameter renamed) | 6.26 s | **1.85 s** | **1.61 s** | 35.5 → 2.33 → 1.62 s |
| after a contract edit | 3.69 s | **1.77 s** | **1.63 s** | 4.88 → 2.31 → 1.57 s |
| after a new function | 5.67 s | **1.73 s** | **1.44 s** | 32.0 → 2.17 → 1.44 s |
| no-op | 0.10 s | 0.10 s | 0.08 s | |
| cold (empty caches) | 16.4 s | 9.42 s | 9.18 s | 52.3 → 49.8 → 38.0 s |
| `fastc build --level V2 --cc` after a body edit (rerun, below) | 4.47 s | 2.07 s | 2.19 s | 5.76 → 2.56 → 1.96 s |
| V2, after a signature edit | 7.44 s | 2.28 s | 2.09 s | 31.0 → 2.67 → 1.87 s |
| V2, after a contract edit | 4.45 s | 2.46 s | 2.22 s | 5.70 → 2.66 → 1.83 s |
| V2, after a new function | 7.56 s | 2.42 s | 1.92 s | 38.9 → 2.36 → 1.71 s |
| peak RSS after an edit | 694 MB | 650 MB | 470 MB (the daemon) | |

(The disk stalled during all three compilers' runs of V2 after a body
edit, 5 to 26 s of wall time for 2 to 6 s of CPU; that row is from a
rerun of the step alone, two rounds.) `fastc check` and `fastc prove`, which phases 1 and 2 already made
incremental, gain from the cheaper passes (load 11 to 26):

| 100K lines | before | after | CPU before → after |
|---|---:|---:|---:|
| `fastc check` after a body edit | 0.74 s | 0.54 s | 0.74 → 0.56 s |
| `fastc check` after a signature edit / contract edit / new function | 0.75 / 0.66 / 0.72 s | 0.50 / 0.48 / 0.50 s | |
| `fastc prove` after a body edit | 2.10 s | 1.61 s | 2.05 → 2.23 s |
| `fastc prove` after a signature edit / contract edit / new function | 2.25 / 1.84 / 1.75 s | 1.88 / 1.43 / 1.32 s | |
| `fastc prove`, no-op | 1.62 s | 1.24 s | 1.63 → 1.72 s |

(`prove` takes more CPU and less wall time after: the records are read
and decoded on several threads.)

| 10K lines (20 modules), load 7 to 21 | before | after | CPU before → after |
|---|---:|---:|---:|
| `fastc check` after a body edit | 0.12 s | 0.09 s | |
| `fastc prove` after a body edit | 0.26 s | 0.24 s | |
| `fastc build --level V3 --cc` after a body edit | 0.61 s | 0.47 s | 0.74 → 0.47 s |
| after a signature edit | 0.85 s | 0.56 s | 2.84 → 0.63 s |
| after a contract edit | 0.68 s | 0.53 s | 0.79 → 0.53 s |
| after a new function | 0.69 s | 0.44 s | 2.61 → 0.45 s |

At 1M lines (`scale_1000k_nospec`, 2,000 modules, one run each, load 6
to 27; "before" from an earlier run of the same compilers on the same
fixture):

| 1M lines | before | after | after, daemon | CPU before → after → daemon |
|---|---:|---:|---:|---:|
| `fastc build --level V3 --cc` after a body edit | 59.3 s | 22.7 s | 21.6 s | 65.8 → 24.3 → 24.2 s |
| after a signature edit | 164 s | 26.6 s | 28.8 s | 1,796 → 23.9 → 16.5 s |
| after a new function | 203 s | 24.0 s | 31.1 s | 2,154 → 24.7 → 22.6 s |
| cold | 389 s | 109 s | 128 s | 2,541 → 446 → 482 s |
| no-op | | 2.5 s | 3.0 s | |
| `fastc check` after a body edit | 9.7 s | 7.3 s | | |
| peak RSS after an edit | 6.4 GB | 6.0 GB | 4.0 GB (the daemon) | |

From 100K to 1M lines (10x) an edit-build costs 13x: the passes over
every function are linear, and the rest is writing the files (the 80 MB
single C file and the project cache's copy of it and of the units, which
the disk of this machine made 2 to 10 s of some runs). A cold build peaks
at 7.8 GB (6.8 GB before): the records being made hold every function's
C until they are written.

The profile at 1M also found **a second quadratic pass**: the no-alias
analysis (`vir::collect_alias_covered`, run by every proof and build)
copied the set of covered type names once per struct, 6 s of a build at
1M lines (0.1 s at 100K); it now looks the struct's type parameters up
beside the set.

**Where the time goes now.** A V3 build after a body edit at 100K lines,
CPU time of the compiler's thread per pass (`fastc build --timing`, which
now reports `cpu_ms`), minimum of 3 runs at load 20 to 30, against the
same passes before:

| pass | before | after |
|---|---:|---:|
| read the records of 199 modules and decode them (on 8 threads; on the daemon, kept decoded) | | 0.11 s wall |
| load and parse the module files (blanked when unchanged) | 0.11 s | 0.07 s |
| desugar, refine, resolve | 0.15 s | 0.10 s |
| type check (every declaration and contract; the edited module's bodies) | 0.65 s | 0.28 s |
| monomorphization | 0.56 s | 0.13 s |
| proofs and the whole-program passes over obligations (with Z3 for the edited functions) | 1.26 s | 0.60 s |
| the trust surface, the assumptions ledger and provenance | (not timed) | 0.30 s |
| lowering to C (the edited module; the others' C replayed) | 0.35 s | 0.17 s |
| emission of the single file and the 202 units | 0.20 s | 0.14 s |
| one unit compiled and 202 objects linked | 0.17 s | 0.14 s wall |

No pass dominates: what is left is linear in the number of functions
(each of the 8,600 functions' declaration and contracts goes through
about a dozen whole-program passes), and in the size of the records.

### What changed

- **The residual-trap check (RFC 0014) was quadratic**: for each function
  with a trap left in its C it scanned every obligation of the program.
  On the fixture before it was made V3-clean (below), it was 19.6 s of a
  25.7 s build after a body edit at 100K lines; now 10 ms.
- **A build takes an unchanged module's C from its record.** A build's
  per-module record carries, for each function, the C body the emitter
  wrote, what each whole-file pass reads of it (the names prelude pruning
  follows, the identifiers the emitter keeps constants and buffers for,
  the `slice`/`opt`/`res` instances and function-pointer types it names),
  its trap facts (the residual-trap check reads them, so a V3 build elides
  too), its `bytes("...")` buffers, whether it lowered a tail call, the
  generic struct and enum instances its body names (monomorphization
  reads them), the names it uses as values (a function whose address is
  taken checks its refined parameters on entry) and its *lowering
  context*: a fingerprint of what its C depends on beyond its own text and
  the interfaces it sees (its obligations as the program-wide passes left
  them, the entry checks every caller proves (#87), whether it can be
  entered other than by a direct call). An elided function is lowered from
  its signature, with its body replayed (`CStmt::Verbatim`); when its
  context is not the recorded one, the build runs again without records.
  A function that uses an `embed(...)` table is never replayed, nor a
  module whose functions are not all recorded.
- **Temporaries, labels and `bytes("...")` buffers are numbered per
  function** (`__tmp0` restarts in every function; buffers are named
  `fc_bytes_<function>_<k>`), so a function's C no longer depends on how
  many temporaries the functions lowered before it used. Before, a new
  temporary in one module renumbered every later module's, and their
  units were all compiled again.
- **Each translation unit declares what it uses** (the buffers and
  constants its functions use, and every function it defines or calls);
  the shared header holds the types. A signature edit compiles the units
  that define or call the function again (2 of 202 at 100K, instead of
  all 202: the header used to declare every function), a new function its
  own module's unit.
- **Whole-program passes cost less for an elided function**: the struct
  pass of monomorphization no longer copies the program's constants into
  every function's scope (an overlay instead), an empty body is not
  rewritten, an elided function is lowered from its signature only, the
  proof-cache interfaces of callees are computed when a key needs them,
  the call-site table borrows contracts, and the report is moved into the
  lowerer and back rather than copied.
- **Records are read and decoded on up to 8 threads.**
- **Module files get base offsets in power-of-two slots**, so an edit
  that changes one file's length rarely moves the spans of the files after
  it (what lets a compiler service keep their parses and decoded records).
- **`fastc build --timing` reports each pass's CPU time** (`cpu_ms`) next
  to its wall time, and times the passes that were not timed before (the
  trust surface, the residual-trap check, gates, the assumptions ledger,
  provenance).

### The compiler service (`fastc daemon`, experimental)

`fastc daemon` (hidden, Unix) serves `fastc build` for one project from a
long-lived process: a `fastc build` run with `FASTC_DAEMON=1` in the
project is built by the daemon (`crates/fastc/src/daemon.rs`). The build
is the same code, run the same way: the client passes its command line,
working directory, environment and its standard streams (as descriptors,
`SCM_RIGHTS`) over `.fastc/daemon.sock`; the daemon runs the command on a
fresh thread with them installed, one build at a time, and the client
exits with its exit code. What the daemon keeps between builds is what a
fresh process reads and decodes before any pass runs
(`crates/fastc/src/db/memo.rs`): the module records (decoded, by key; a
record's file is a function of its key), the module files parsed with
their bodies blanked (by text, file and base offset), and each record
decoded into obligations (by key, while the files its spans are in stay
where they are). That saves about 0.7 s of CPU and 0.1 to 0.3 s of wall
time per build at 100K (the CLI reads the records on several threads, so
it waits less than it computes), and 180 MB of peak memory; the rest of
the build is the passes above.

It is a prototype: only `fastc build` goes to it (not with
`--cache-dir`), requests are served one at a time, terminal colour
detection is the first client's, and it is started and stopped by hand
(`fastc daemon`, `fastc daemon --stop`). The CLI meets the 2 s target on
its own at low load; the service's next step is the language server
(phase 4 of the RFC), which is a long-lived process already.

### Equality

`benchmarks/scale/equiv.py --steps check,prove,build,build_v3` (CI runs
it at 10K) compares, after every edit of the sequence (now with a
signature edit and a new function), each incremental run against a clean
one: the check and proof reports, and for V2 and V3 builds the program's
exit code and output and every file the build writes (the single C file,
its header, every unit, the assumptions), and fails when a build after an
edit took no module from its record. `--daemon` runs the incremental
builds through `fastc daemon` and checks that it served every one. It
passes at 10K and 100K (with the daemon, at 10K). `crates/fastc/tests/build_records.rs` runs a
sequence of edits on a small project with a generic struct instance only
an elided body names, buffers, a function whose address another module
takes (with and without a C header: without one, entry checks every
caller proves are removed, #87), a module with a closure (never elided),
a signature edit and a new function, and compares every build from
records with a clean one at V1, V2 and V3, and the builds through the
daemon with fresh processes'. Turning the lowering-context check off, or
the replay of recorded value names, makes it fail.
`crates/fastc/tests/units_build.rs` checks that a signature edit compiles
2 units and a new function 1.

### The fixture

The scale fixtures are now **V3-clean** (every obligation proven at V3):
before, a V3 build of them failed (7,615 obligations not proven at 100K:
unbounded sums, struct-field arithmetic, calls without `@ensures`), so
the `incremental_build_100k` and `noop_build_100k` budgets were skipped
on CI ("fastc build failed"). The loop in `gN_sum` is guarded, `gN_acc`
bounds its fields, and `gN_grow`, `gN_scale`, `gN_combine`, `tally` and
`chain` gained `@ensures`. A module has 5 function groups instead of 6, to
stay at about 500 lines. `fastc bench --write-fixture` has two more edits,
`signature` (rename `g0_grow`'s parameter) and `newfn` (add a function),
and a 1M-line size, `scale_1000k`.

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
6. **Builds re-ran the whole program** (phase 3's gap). *Phase 4: a build
   takes unchanged modules' obligations and C from their records (1.7 s
   after a body edit at 100K, the C compiler included); `fastc daemon`
   keeps the records decoded between builds (1.6 s). What is left is
   linear in the number of functions: every declaration and contract still
   goes through about a dozen whole-program passes on every build, which a
   query database in a live process (the language server first) would
   keep.*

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
  Since phase 4 the fixtures are proven at V3 throughout and have five
  function groups per module (98K lines and 200 modules at 100K, about
  36K obligations); `scale_1000k` has 2,000 modules. The tables of the
  earlier phases were measured on the earlier fixture.
- **Edits**: body: `g0_grow`'s `return (x + k)` becomes
  `return ((x + n) + k)` in the middle module; contract: its
  `@requires(x <= 1000)` becomes `@requires(x <= 1000 + n)`, which changes
  the proofs of its callers in two modules; signature (phase 4): its
  parameter `x` is renamed `pN` throughout, which changes its interface
  (the modules that may call it are checked again) but no proof; new
  function (phase 4): a function with a contract is added at the end of
  the module. Each run uses a new `n`.
- **Commands**: `fastc check src/main.fc`, `fastc prove src/main.fc`,
  `fastc build --level V3`, and the C compiler command `fastc build --cc`
  runs (`cc build/main.c -o build/main -g -O0 -lm`; `-O2` for release).
  "No-op" re-runs with nothing changed; "cold" deletes `.fastc/`, `build/`
  and the global build cache first.
- **Timing**: wall clock per process, and user + sys CPU time from
  `wait4`; peak RSS from `wait4`. Scripts: `run.py` (all sizes), `ab.py`
  (interleaved), `matrix.py` (phase 4: every command after every kind of
  edit for several compilers, interleaved, also through `fastc daemon`;
  `matrix.py --report` makes the tables), `lsp_latency.py` (LSP),
  `report.py` (tables).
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
