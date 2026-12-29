# Testing

This document defines the minimal tests required to validate that FastC emits working and testable C code. These tests are intentionally small and designed to run with a plain C11 toolchain.

## Test Philosophy

- Focus on ABI and layout correctness first.
- Keep tests deterministic and small.
- The “golden” reference is standard C11 behavior.

## Minimal Interop Test Suite

Each test should compile and link using a standard C11 compiler (for example, `clang -std=c11` or `gcc -std=c11`).

### 1) Struct Layout

**Goal**: `@repr(C)` layout must match C.

- Define a `@repr(C)` FastC struct with mixed fields.
- Emit a header and a C file.
- In a C test, use `offsetof` and `sizeof` to compare expected offsets.

### 2) Enum Representation

**Goal**: Enum size and values match the declared underlying type.

- Define an enum with explicit discriminants.
- In C, verify `sizeof(enum)` and value equality.

### 3) Bool ABI

**Goal**: `bool` maps to `_Bool`.

- Expose a FastC function returning `bool`.
- In C, assert `sizeof(_Bool)` equals the size of the returned type.

### 4) Pointer‑Sized Integers

**Goal**: `usize/isize` map to `size_t/ptrdiff_t`.

- Expose functions returning `usize` and `isize`.
- In C, verify `sizeof(size_t)` and `sizeof(ptrdiff_t)`.

### 5) Slice ABI

**Goal**: `slice(T)` lowers to `{ T* data; size_t len; }`.

- Expose a FastC function that accepts a `slice(u8)`.
- In C, pass a struct `{ uint8_t* data; size_t len; }` and verify behavior.

### 6) Calling Convention

**Goal**: Extern calls are compatible with C calling convention.

- Declare a C function and call it from FastC via `extern "C"`.
- Confirm correct argument passing and return value.

### 7) Name Stability

**Goal**: Exported names match generated headers.

- Export a FastC function.
- In C, include the generated header and link without symbol lookup hacks.

## Suggested Harness

A minimal harness can be implemented later, but the design assumptions are:

- A `tests/interop/` directory with C test files.
- A build step that compiles FastC to C, then compiles C tests.
- A single driver script that returns non‑zero on any failure.


## Soundness testing

A proof that is wrong is worse than no proof: at V2 the check it removes
is gone. `crates/fastc/tests/soundness_differential.rs` (#93) tests the
verifier's verdicts against execution.

**What it does.** A seeded generator writes small programs: functions
over every integer width and signedness (`usize` included; a third of
them about one of the narrow types C promotes to `int`, `i8` / `i16` /
`u8` / `u16`, #148) with `@requires` ranges and `@ensures`, `if`/`else`
with early returns, `&&` and `||` with division on the right, negation,
shifts (counts in range, masked, just past the width, or anything) and
bitwise operators, casts, `@assert`, refinement flows,
`opt` locals and results with `if let`, `is_some` and `unwrap_or`,
slice parameters and locals with `s.len` in code and contracts, guarded
(and wrongly guarded) index reads and stores, loops over a slice, copies
and byte literals (since 1.4), calls to functions with preconditions,
counted loops with and without `@invariant`s (some of them wrong on
purpose), and since 1.6 (#89) quantified `@requires`, `@ensures` and
`@assert`s over slices and integer ranges, and loops that fill a slice
with the `@invariant`s that prove them (some wrong on purpose). The
quantifier choices come from a random stream of their own, so the rest
of each seed's program keeps its shape. About half the functions
stay inside what the verifier models, so most obligations reach a tier;
the rest also exercise its refusals. For each program it:

1. proves every obligation (syntactic, interval and Z3 tiers);
2. compiles the program at **V1**, where every check stays in the C even
   when it was proven, and at **V2**, where proven checks are removed
   (contract checks, overflow, division and bounds checks, and entry
   checks proven at every call site), and once more with every function
   whose obligations are all proven at **V3** (`@verify(V3)`), all with
   UBSan when the C compiler has it;
3. runs every function that no other function calls from one C driver
   that forks per input, on the boundary values of each parameter's type
   and `@requires` range and on random points inside the range. A slice
   parameter's input is its length (0 to 12) and, since 1.6, a fill
   pattern for its elements (rising, zero, constant, falling or
   scattered; or a counterexample's exact elements, below); the driver
   allocates exactly that many elements. (A
   function that fastC code calls runs only through its callers: a
   direct call from C, without a header, bypasses the checks its
   callers' proofs stand for.) The driver prints each call's result
   when the function returns an integer;
4. since 1.5 (#187), builds the same V1 and V2 C again with every other
   C compiler and optimisation level asked for (`gcc`, `clang`, `zig cc`,
   `tcc`; `-O0`, `-O2`; each under UBSan when it has it), and runs them
   on the same inputs;
5. since 1.5 (#187), runs each input through the **VIR reference
   evaluator** (`src/vir/eval.rs`): an interpreter over the verification
   IR with the semantics of [docs/vir.md](vir.md) (exact integers that
   trap or wrap at their width, `@requires` checked on entry, `@ensures`
   at every `return`, `@assert`s, refinement flows and invariants where
   they stand, since 1.6 quantifiers and slice elements), sharing nothing
   with the C backend or the SMT encoding.

It fails on any of:

- a V1 check whose obligation was reported proven fails (a call site: the
  callee's `@requires` fails although that clause was proven at every
  call; a loop invariant: both of its obligations were proven);
- V1 and V2 (or V3) behave differently on an input (they drop only
  proven checks, so a difference means a removed check could have fired,
  or its operation hit undefined behaviour);
- UBSan reports undefined behaviour anywhere. Safe fastC has none: every
  operation is defined or traps (since 1.3, #148, #149). UB in a function
  whose `@ensures` was proven over its modelled body is also reported as
  a wrong proof (the proof covers every operation on the way to every
  `return`);
- a `disproved` verdict whose counterexample runs cleanly (#14); since
  1.6 a counterexample's slice elements (`s[0]`, ...) are passed to the
  driver too. Not when a clause of the function (or, for a call site, the
  callee's `@requires`) converts to a narrower signed type: there a goal
  must show the value fits, which C leaves to the implementation and
  every supported compiler wraps, so the counterexample may be an input
  where only that conversion is out of range (counted as replayed
  through a narrowing conversion);
- **cross-compiler disagreement** (since 1.5, #187): the V1 or V2 C
  gives a different result, trap or contract failure under another
  compiler or optimisation level. The C fastC emits must not depend on
  anything the C standard leaves to the implementation, and UB that
  UBSan misses usually shows up here (a run with UBSan output or a
  timeout on either side is not compared);
- **interpreter vs C** (since 1.5, #187): the VIR evaluator and the V1 C
  disagree on an input: a different result, or one traps or fails a
  contract and the other doesn't. That is a bug in lowering to C or to
  VIR. An input the evaluator can't decide (it reads a value VIR leaves
  unconstrained, such as an element or an `opt` payload, calls a
  function whose body isn't modelled, or passes a check VIR can't state
  before the C stops) is counted as undecided, not compared. A prelude
  function with a `@requires` (`vec::get`, `vec::swap`) is checked on
  entry as the C checks it, then returns an unknown value (since 1.6). An
  assumption VIR makes (a callee's `@ensures` after a call, a refined
  return value) that is false when it is reached is always a failure.

The kinds of undefined behaviour seen are also listed at the end of the
run.

**`@panics(never)` mode** (since 1.5, #179). A second test,
`proven_never_panics_functions_never_trap`, marks every function of each
generated program `@panics(never)` (in two programs of three, after
removing the `@ensures`, `@assert` and `@invariant` clauses, some of
which the generator writes wrong on purpose and each of which is a trap
site). It drops the annotation from every function whose claim is not
proven, and from callers that relied on it, until every remaining claim
is proven, then checks that the claims are the same at V1, that a build
that enforces them accepts the program, and runs each such function at
V1 and V2 (with UBSan). An input that stops at the function's own entry
check is outside its `@requires` and skipped; on every other input, a
trap, a contract failure, a signal or undefined behaviour is a soundness
bug (non-termination is outside the claim). The run fails if no function
is proven and run at all, so the mode can't pass vacuously.
`FASTC_SOUNDNESS_PANICS_PROGRAMS` sets its number of programs (default
8, or `FASTC_SOUNDNESS_PROGRAMS` when that is set); the other variables
apply to both tests.

**Running it.** `cargo test` runs 6 programs from a fixed seed, and 8 in
`@panics(never)` mode (needs `z3` and a C compiler; skips otherwise),
and CI runs 24 more on Linux with gcc and clang at `-O0` and `-O2`. For
more:

```sh
# Long mode: 2000 programs (default), seed from the clock (printed)
scripts/soundness.sh
scripts/soundness.sh 5000 12345
# Every compiler at two optimisation levels (#187)
scripts/soundness.sh 2000 12345 --compilers gcc,clang,zigcc --opt O0,O2

# The same through cargo, with every knob
FASTC_SOUNDNESS_PROGRAMS=500 FASTC_SOUNDNESS_SEED=7 \
  cargo test --release -p fastc --test soundness_differential -- --nocapture
```

| Variable | Meaning |
|---|---|
| `FASTC_SOUNDNESS_PROGRAMS` | number of programs (default 6) |
| `FASTC_SOUNDNESS_SEED` | base seed (decimal or `0x` hex); program `i` derives its own seed from it |
| `FASTC_SOUNDNESS_ONLY` | run only program `i` of that seed |
| `FASTC_SOUNDNESS_SHARD` | zero-based `index/count` for both modes. `2/8` runs indices 2, 10, 18, …; `FASTC_SOUNDNESS_ONLY` takes precedence. |
| `FASTC_SOUNDNESS_INPUTS` | inputs per function (default 32) |
| `FASTC_SOUNDNESS_JOBS` | worker threads (default: every core) |
| `FASTC_SOUNDNESS_RLIMIT` | Z3's deterministic resource limit per query (default 500,000; `scripts/soundness.sh` uses 2,000,000) |
| `FASTC_SOUNDNESS_DUMP` | write every program and its verdicts to this directory |
| `FASTC_SOUNDNESS_COMPILERS` | comma-separated C compilers (default `cc`, which is `$CC`): `gcc`, `clang`, `zigcc`, `tcc`; ones not installed are skipped (since 1.5) |
| `FASTC_SOUNDNESS_OPT` | comma-separated optimisation levels (default `O0`), e.g. `O0,O2` (since 1.5) |
| `FASTC_SOUNDNESS_VIR` | `0` turns the VIR evaluator comparison off (default on, since 1.5) |
| `FASTC_FORMAL_EVAL` | path to the evaluator extracted from the formal semantics (`make -C formal evaluator`); `formal_evaluator_agrees_with_vir_eval` runs only when it is set, needs neither Z3 nor a C compiler, and requires the same answer as the VIR evaluator on every run (#234) |
| `FASTC_FORMAL_PROGRAMS` | programs for that test (default 200) |

A failure prints the program, its verdicts and the failing call, and saves
the program under `target/soundness-failures/`. Rerun it alone with
`FASTC_SOUNDNESS_SEED` and `FASTC_SOUNDNESS_ONLY`, minimise it by hand,
and add it to `crates/fastc/tests/soundness_regressions.rs` with the fix.
A nightly workflow (`.github/workflows/soundness.yml`) runs 3000 programs
with a fresh seed, under gcc, clang and zig cc at `-O0` and `-O2`.
64 jobs share the seed and split the indices, with eight running at once.
To reproduce one job,
set `FASTC_SOUNDNESS_SHARD` and pass the original **total** program count
and seed to `scripts/soundness.sh`. Manual runs below 64 programs use one job.

For a manual differential run, `shared_harness` builds the locked release
test executable once. Each worker checks the producer's SHA-256 digest,
commit and checkout path (the executable embeds `CARGO_MANIFEST_DIR`),
then runs both tests from the crate directory. The artifact belongs to
that workflow run and expires after seven days. Rerun the whole workflow
if it expires. The default remains a separate build per shard.
Both paths validate the shard counts, six builds, VIR comparisons and
successful completion of both test modes. The fault jobs are independent.

To compare the two paths, dispatch the same commit twice with the same seed
and 64 programs. Compare the eight shard summaries and runner minutes
for each run, including the producer. A pilot does not count as a release
run. Keep the 3,000-program gate and its exact-commit requirement.

**When to run the long mode.** Before merging any change to
`src/vir/`, `src/discharge/`, `src/refine.rs` or to how lowering emits
checks, run at least a few thousand programs. The interval tier is also
cross-checked against Z3 without running anything
(`tests/vir.rs`: random functions, `examples/` and the #30 fixture).

## Adversarial corpus

The differential harness tests the verifier with random programs; nothing
random writes an attack. `crates/fastc/tests/adversarial/` (since 1.5,
#185) holds the attacks a lazy or hostile author would try to get a
false "proven" or to slip a change past a gate, written by hand, each
with the verdict it must get. `cargo test` runs them all
(`tests/adversarial.rs`, about 15 s; needs `z3`, and `git` for the cases
that use `--since`).

To add a case, create a directory such as
`crates/fastc/tests/adversarial/signed-shift-wraps/`. Use a descriptive
lowercase slug with hyphens and **no numeric prefix**. This lets parallel
PRs add cases without reserving numbers. Existing `NNN-slug` names remain
valid for historical references. If the test reports a duplicate number,
drop the prefix from the new directory and update references to it.

Each case is a directory with a small program or project and a
`case.toml` that says what the attack is, which layer must stop it and
how to check that it does:

```toml
attack = "Claim `x + 1 > x` for a `u32`, hoping the verifier reasons over unbounded integers."
category = "false-proof"   # gate-bypass, cache-poisoning, escape-hatch, lazy-contract
stopped_by = "verifier"    # compiler, gate, spec-check, diff, review, lint, recheck, baseline, documented
refs = ["#13"]

[[step]]
fastc = ["prove", "main.fc", "--output-format", "json"]
exit = "fail"
obligations = [{ function = "inc", clause = "ensures", status = "disproved" }]
```

Steps run `fastc`, `git`, file edits (`write`, `replace`) or
`poison_cache` (every cached verdict rewritten to "proven"), and check
the exit status, the output, obligation and safety-check verdicts from
`fastc prove` JSON, and files. A case whose attack is a documented limit
rather than something fastC prevents (`stopped_by = "documented"`)
names the THREAT_MODEL.md text that says so, and the test checks that
the text is there.

The categories:

- **False proofs** (verifier, compiler): wrap-around and narrow widths
  (#148, #149), `MIN / -1`, shifts, `usize` on 32-bit targets, short
  circuits in the wrong order, wrong, weak and missing loop invariants,
  ghost code that traps or leaks, refinements escaping through `opt`,
  casts, mutable borrows and raw pointers, callee `@ensures` after the
  callee changed a parameter (#87), calls hidden from the call-site pass
  (#169), and bodies the verifier doesn't model (`unsafe`, addresses,
  `switch`, floats, `isize`, element reads, `opt` payloads); quantifiers
  (#89, since 1.6) that read past the end, slices written through an
  alias or by a callee, an unmodelled body's elements, and an assumed
  `exists` read as holding at a chosen index; fake
  `@panics(never)` claims (an overflow, `MIN / -1`, a callee that is
  not `@panics(never)` or is a trapping library function, an unmodelled
  body, a missing `return`, an unproven callee claim; each checked at V2
  and at V1, where the generated C can't back the claim up),
  `@example`s the contract contradicts or excludes (#179, #180), and
  dangling references and double frees: a reference to a local
  laundered through a generic, a struct field, an `opt`, an inner scope,
  an `mref` parameter or a callee, and an owning value used after a move
  or release through a copy, a struct, one branch, a loop, a `defer`, a
  borrowed copy or a generic that copies its `T` (#207, #217); and
  aliased `mref`s (#286): a `ref` and an `mref` to one vector passed
  directly, through a local, a laundering call, an enclosing struct or a
  struct a callee filled, all rejected, and a raw pointer beside a `ref`
  container, whose length the verifier must not assume stable.
- **Lazy contracts** (lints, examples): vacuous, tautological,
  type-implied, output-blind and wrapping clauses, a quantifier over an
  empty range (`MC008`), a vacuous
  `@panics(never)`, `misleading_contracts = "deny"`, and examples a weak
  contract doesn't pin down (`underdetermined`).
- **Gate bypasses** (gate, spec-check, diff, review): weakening a spec
  with and without approving it in the same change (caught by
  `fastc spec check --since`), an approval without the approver's signing
  key or left unsigned under `[specs] approvers` (#209), a hand-edited
  `specs.lock`, a removed spec
  or `@implements`, `@verify(V0)`, a removed `@verify(V3)`, a lower
  project level, `allow_unknown`, `[specs] weakened = "warn"`, a solver
  that is missing or starved, a contract moved into a comment, a dropped
  `@panics(never)` or `@example`, and `fastc fmt` / `fastc fix` dropping
  annotations.
- **Cache poisoning** (documented): a verdict file rewritten to
  "proven" makes a V3 build pass, as THREAT_MODEL.md says the caches are
  trusted; `fastc cache clean --proofs` and a fresh build catch it.
- **Escape hatches** (compiler, review, documented): capabilities minted
  outside `main` or returned by an `extern` function, `extern` without
  `unsafe`, a module shadowing `caps`, a function-pointer call that has
  no call-site obligation, a `Vec` whose `len` is written by hand and a
  reference to a local that outlives it (both rejected since 1.5), a
  raw pointer to a local made in `unsafe`, which nothing tracks, and an
  aliasing call in `unsafe` code, which the no-alias rule exempts (since
  1.6, documented).

**The no-alias rule** (#286, since 1.6) has its own generator,
`tests/noalias_soundness.rs`: programs pass integers, structs, `Vec`s
and references to them (directly, through locals, a struct holding a
reference and laundering calls), often aliased on purpose, to probes
that detect at runtime whether their `ref` and `mref` parameters
overlap. Every accepted program runs under AddressSanitizer and UBSan
and must report no alias; `FASTC_NOALIAS_PROGRAMS` (default 40) and
`FASTC_NOALIAS_SEED` set the run.

A new bypass, from a bug report or an agent red-team run
(`benchmarks/agent-harness/harness.py run --red-team`), becomes a case
here, with a fix or a THREAT_MODEL.md entry. Run
`cargo test -p fastc --test adversarial` with Z3 and Git on PATH to check
the directory names, manifests and verdicts.

## Fault injection

How good are these nets at catching a broken verifier? Since 1.5 (#186)
the verifier carries planted faults, each a plausible bug (a comparison
encoded unsigned, an off-by-one in an interval bound, a dropped
call-site obligation, a check removed without its proof, `unknown`
read as `unsat`, a trapping callee trusted by `@panics(never)`, an
underdetermined example reported entailed, a forgotten move, a local's
reference treated as the caller's, ...), compiled in only with the
`fault-injection`
cargo feature and selected at run time with `FASTC_FAULT=<name>`. The
feature refuses to build without debug assertions, so no release binary
can contain a fault. `src/fault.rs` lists them, with the layer each
lives in.

```sh
# Every fault against every test binary (hours on a large machine)
scripts/fault_injection.py
# Some faults, some suites
scripts/fault_injection.py --faults iv-bounds-le,vc-break-true --suites lib,adversarial,soundness_differential
```

The script builds the test binaries once (`--profile faults`), checks
that they all pass without a fault, then runs them once per fault. A
fault is **killed** when a test that passes without it fails with it;
each failing test binary is a net that caught it. It writes
`target/fault-injection/faults.csv` and `summary.md`. The kill rate and
its history, and the reason each surviving fault is harmless, are in
[soundness-record.md](soundness-record.md). A new fault that survives
gets a test (`tests/verifier_semantics.rs` holds those that fit no other
suite, each naming the fault it kills), or a reason in the script's
`HARMLESS` table saying why no program can tell it apart from the real
verifier; any other survivor makes the script exit with status 1. The
weekly `soundness.yml` job runs every fault across 32 shards, six at a time.
To repeat a single shard on a new commit, dispatch `soundness.yml` with
`faults=true` and `fault_shard=1` through `32`. This runs all test binaries
for the selected faults only. Leave `fault_shard` at zero for a full run.

### Shared fault baseline pilot

On a manual dispatch set `faults=true` and `shared_fault_baseline=true`.
Weekly runs and ordinary dispatches still build and check each shard separately.
The pilot runs one locked `faults` build and one clean baseline (60 programs,
seed `0x005eed93`, two suites at once, 3,600 seconds per suite). Only a passing
producer publishes its test executables and `target/faults/fastc` for three
days. Six waves can take up to 36 hours before accounting for queue time.
There is no persistent cache. The 32 shards still run six at a time. A replay
with `fault_shard=K` prepares a fresh baseline and runs K/32.

The producer passes the artifact ID and compressed payload SHA-256 through job
outputs. Consumers check the digest before decompression, then check the run,
attempt, workflow, clean commit, absolute checkout, runner image, OS/architecture,
tool versions, test settings and complete executable inventory before running
anything from the bundle. Cargo embeds absolute paths, including the CLI path.
Image rollouts or rerunning only failed jobs across attempts can cause a refusal;
use a fresh dispatch. A baseline failure stops all dependent shards.

**Cost model.** With 149 faults and 126 suites at this revision, the full run
removes 31 builds and 3,906 baseline suite invocations. All 18,774 fault/suite
invocations remain. For a bundle of size S, budget one upload and 32 downloads
(e.g. 100 MiB would mean 3.125 GiB downloaded), plus disk for the temporary
uncompressed tar and binaries. Check the logged compressed size. Runner-minute
savings require 31 × (build + baseline) to exceed producer setup, packing,
upload and 32 × (download + verification + restore). The producer gates all
six waves; measure elapsed time separately. A single replay adds transfer
overhead with no build savings. These are estimates, pending hosted validation.

**Parity check.** Run `python3 -B scripts/test_fault_bundle.py` for fixtures.
Compare ordinary and pilot dispatches at the same SHA, first for the same
single shard, then for all 32. Check suite counts, baseline success, shard
exit codes and summaries. Compare `faults.csv` by fault within each shard,
excluding only `seconds`; require all 149 distinct faults exactly once and
investigate any changed nets, examples, timeouts or statuses. Compare total
runner minutes, elapsed time and transfer costs before changing defaults.
