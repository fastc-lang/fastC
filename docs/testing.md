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
and counted loops with and without `@invariant`s (some of them wrong on
purpose). About half the functions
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
   parameter's input is its length (0 to 12); the driver allocates
   exactly that many elements. (A
   function that fastC code calls runs only through its callers: a
   direct call from C, without a header, bypasses the checks its
   callers' proofs stand for.)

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
- a `disproved` verdict whose counterexample runs cleanly (#14).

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
`@panics(never)` mode (needs
`z3` and a C compiler; skips otherwise). For more:

```sh
# Long mode: 2000 programs (default), seed from the clock (printed)
scripts/soundness.sh
scripts/soundness.sh 5000 12345

# The same through cargo, with every knob
FASTC_SOUNDNESS_PROGRAMS=500 FASTC_SOUNDNESS_SEED=7 \
  cargo test --release -p fastc --test soundness_differential -- --nocapture
```

| Variable | Meaning |
|---|---|
| `FASTC_SOUNDNESS_PROGRAMS` | number of programs (default 6) |
| `FASTC_SOUNDNESS_SEED` | base seed (decimal or `0x` hex); program `i` derives its own seed from it |
| `FASTC_SOUNDNESS_ONLY` | run only program `i` of that seed |
| `FASTC_SOUNDNESS_INPUTS` | inputs per function (default 32) |
| `FASTC_SOUNDNESS_JOBS` | worker threads (default: every core) |
| `FASTC_SOUNDNESS_RLIMIT` | Z3's deterministic resource limit per query (default 500,000; `scripts/soundness.sh` uses 2,000,000) |
| `FASTC_SOUNDNESS_DUMP` | write every program and its verdicts to this directory |

A failure prints the program, its verdicts and the failing call, and saves
the program under `target/soundness-failures/`. Rerun it alone with
`FASTC_SOUNDNESS_SEED` and `FASTC_SOUNDNESS_ONLY`, minimise it by hand,
and add it to `crates/fastc/tests/soundness_regressions.rs` with the fix.
A nightly workflow (`.github/workflows/soundness.yml`) runs 3000 programs
with a fresh seed.

**When to run the long mode.** Before merging any change to
`src/vir/`, `src/discharge/`, `src/refine.rs` or to how lowering emits
checks, run at least a few thousand programs. The interval tier is also
cross-checked against Z3 without running anything
(`tests/vir.rs`: random functions, `examples/` and the #30 fixture).
