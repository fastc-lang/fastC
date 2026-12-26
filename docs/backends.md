# Backends

fastC has two backends.

- **C** (the default). fastC emits C11, and a C compiler (gcc, clang,
  zig cc, MSVC, ...) builds it. It handles the whole language.
- **Pancake** (since 1.6, milestone M0 of #234). fastC emits
  [Pancake], a small C-like language whose compiler is the back half of
  the [CakeML] compiler. That compiler is proven correct in HOL4 down to
  machine code for x86-64, AArch64, RISC-V64 and ARMv7, and the proof is
  BSD-3 licensed. The Pancake backend handles only the *verified core*,
  defined below.

For a program in the core, the Pancake backend takes gcc and clang out of
the trusted base for the program's own code. The step from fastC to
Pancake is **tested, and partly proven**: for functions without
contracts (assignments, `if`, `while`, `break`, `continue`, `return`,
checked signed arithmetic and its trap, and calls between such functions,
recursion included), a HOL4 transcription of the lowering, the function
prologue included, is proven to keep VIR's meaning; the rest of the proof
is milestone M2 of #234. The output marks each function the proof
covers. See [What the Pancake path trusts](#what-the-pancake-path-trusts).

## Using the Pancake backend

You need the standalone `pancake` compiler. `scripts/install-pancake.sh`
downloads the pinned CakeML release, checks the archive's SHA-256 against
the digest GitHub publishes for it, builds the compiler (a C compiler and
make, no root) and prints its path. Point `FASTC_PANCAKE` at that path,
or put `pancake` on `PATH`.

```sh
export FASTC_PANCAKE="$(scripts/install-pancake.sh)"

fastc compile --emit pancake prog.fc -o prog.pnk   # Pancake source, prog_ffi.c, fastc_runtime.h
fastc build --backend pancake --cc                 # build/main.pnk, build/main.S, build/main
fastc run --backend pancake                        # build, then run
```

By hand, `fastc build --backend pancake --cc` runs:

```sh
pancake < build/main.pnk > build/main.S
cc -O2 build/main.S build/main_ffi.c -o build/main
```

`fastc compile --emit pancake --output-format json` reports
`pancake_path`, `ffi_c_path` and the functions it compiled.

The C pipeline runs first, so a program gets the same diagnostics,
verification and V3 gating with either backend. A program outside the
core is an error that names the construct and where it is:

```text
Error: fastc::backend

  × Backend error: the Pancake backend does not support local `xs` of a slice (in `main`)
   ╭─[prog.fc:4:5]
  help: the Pancake backend compiles the verified core: integers and bool, control flow,
        calls and contracts (docs/backends.md); build this program with the C backend
```

## The verified core

The core is the integer fragment that VIR, the verification IR, models
exactly ([vir.md](vir.md)). The backend lowers from VIR rather than the
AST, so the formal semantics (`formal/`, and its HOL4 port
`formal-hol4/`) and the backend share one IR.

Only `main` and the functions it reaches are compiled. Each one must be
in the core; other functions in the file are ignored.

**Types.** `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `usize`
and `bool`. `usize` is 64 bits on every Pancake target. Excluded: `isize`,
floats, references and pointers, slices, arrays, structs, enums, `opt`,
`res`, strings and function types.

**Functions.** The parameters and the result must be core types, and the
result may also be `void`. Calls are direct, and recursion is allowed. A
function may not be generic or an `unsafe fn`. `main` takes no parameters
and returns `i32` (the exit code) or `void` (exit code 0).

**Statements.** `let` and `ghost let` of a core type, assignment to a
local or parameter, `if` / `else`, `while`, `for`, `break`, `continue`,
`return`, calls, `discard(e)`, blocks, `@assert(e)`, and loop
`@invariant(e)`. Excluded: `switch`, `defer`, `unsafe` blocks and
`if let`.

**Expressions.** These are allowed:

- literals;
- locals and parameters;
- constants fastC evaluates;
- `+ - * / %`;
- unary `-`, `~` and `!`;
- `& | ^ << >>`;
- comparisons;
- `&&` and `||`, which short-circuit;
- `cast` between integer types where VIR models it: to an unsigned type,
  or widening to a signed type.

A narrowing cast to a signed type is implementation-defined in C, so VIR
doesn't model it and it is excluded.

**Contracts.** `@requires`, `@ensures`, `@assert`, `@invariant` and
refinement types (`type Pos = i32 where self > 0;`) are all allowed. Every
clause is checked at runtime, as at V1. The C backend removes only checks
that are proven never to fail at V2 and V3, so the two builds behave the
same at every level from V1 up. A V0 function with contracts is refused,
because at V0 the C backend doesn't check them.

**I/O.** `io::print_int`, `io::print_i64`, `io::put_char`, `io::read_int`
and `io::read_i64`. The exit code is `main`'s result.

**Exactly modelled.** Every function must also be one VIR models with
nothing left out ([vir.md](vir.md#what-is-not-modelled)). That excludes,
for example:

- a loop whose condition calls a function;
- a call on the right of `&&` or `||`;
- a local declared twice;
- a `usize` constant above 2^32 − 1.

<!-- doc-test: run-stdout -->
```fastc
@requires(n >= 0)
@ensures(result >= 0)
fn fib(n: i64) -> i64 {
    let a: i64 = 0;
    let b: i64 = 1;
    @invariant(a >= 0)
    @invariant(b >= 0)
    for (let i: i64 = 0; i < n; i = i + 1) {
        // Saturate only when the requested term itself no longer fits.
        if (a > (9223372036854775807 - b)) {
            if (i == (n - 1)) { return b; }
            return 9223372036854775807;
        }
        let t: i64 = a + b;
        a = b;
        b = t;
    }
    return a;
}

fn main() -> i32 {
    io::print_i64(fib(30));
    io::put_char(10);
    return 0;
}
```

It prints:

```text
832040
```

The examples in the core include `hello.fc`, `contracts_demo.fc`,
`ensures_demo.fc`, `overflow_example.fc`, `io_stdin_demo.fc`,
`advanced/recursion.fc`, `advanced/algorithms.fc` and
`advanced/bitflags.fc`. There are 22 in all, and
`tests/pancake_backend.rs` lists them.

## How the core is lowered

Every Pancake value is a 64-bit word. A fastC integer is held in its
*canonical* form: sign-extended for a signed type, zero-extended for an
unsigned one. A `bool` is 0 or 1. Each operation keeps the form:

| fastC | Pancake |
|---|---|
| unsigned `+ - *` | the word operation, masked to the width (no mask at 64 bits) |
| signed `+ -`, below 64 bits | the exact word result, trap unless it is in the type's range |
| signed `+ -`, 64 bits | trap when the sign bits show overflow |
| signed `*`, up to 32 bits | the exact word product, range check |
| signed `*`, 64 bits | the routine `fc_smul64`, which traps on overflow |
| `/` `%` | trap on a zero divisor and, signed, on `MIN / -1` at the type's width; then `fc_udivmod` or `fc_sdivmod` (truncating, as in C) |
| `-x` | signed: trap at `MIN`, then `0 - x`; unsigned: `0 - x` masked |
| `<< >>` | trap on a count outside `[0, width)`; signed `<<` traps unless `x` is within `MAX >> n`; `>>` is arithmetic for signed values (`>>`), logical for unsigned ones (`>>>`) |
| `& \| ^`, `~` | the word operation; `~` on an unsigned type is masked |
| comparisons | signed `< <= > >=`, or unsigned `<+ <=+ >+ >=+` |
| `cast` | unchanged for a widening or a 64-bit target; masked to an unsigned type; sign-extended (`(x << k) >> k`) to a narrower signed one |
| `&&` `\|\|` | the right operand's checks run under an `if` |
| contract clause | `if (c == 0) { @fc_contract(...) }` |

This needs 64-bit words, so the backend targets the 64-bit Pancake
targets: x86-64, AArch64 and RISC-V64. `fastc build` uses the host's.
ARMv7 has 32-bit words, and would need `i64` and `u64` split across two
words. That is not done yet.

Every local is declared at the top of its Pancake function. A `for` loop
whose body uses `continue` runs its body in an inner loop, so that
`continue` still reaches the step.

### Pancake's gaps, as routines

Pancake has no division or remainder (`Div` and `Mod` are commented out
of `panLang`), no high half of a multiplication, and no 16-bit load
outside shared memory. The backend fills these gaps with routines written
in Pancake (`src/pancake/routines.rs`). The verified compiler compiles
them like the rest of the program. `fc_udivmod` and `fc_sdivmod` are
proven in HOL4 (M2, below); the others are tested, and are to be proven.

| Routine | What |
|---|---|
| `fc_udivmod(n, d)` | unsigned 64-bit `<n / d, n % d>`, by restoring division, 64 iterations. **Proven** in Pancake's semantics: the text (`formal-hol4/pancake/fc_udivmod.pnk`) parses, by the `pancake` compiler's own parser, to a function whose body returns `<n // d, word_mod n d>` for every `n` and nonzero `d` (`fc_udivmodTheory.udivmod_parses`, `udivmod_body_correct`) |
| `fc_sdivmod(a, b)` | signed, truncating: magnitudes through `fc_udivmod`, then the signs. **Proven**: with `fc_udivmod` in the program and `b` nonzero, it returns `<word_quot a b, word_rem a b>` (`fc_sdivmodTheory.sdivmod_parses`, `sdivmod_body_correct`) |
| `fc_smul64(a, b)` | signed 64-bit product, or a trap: 32-bit limbs of the magnitudes, with every carry checked |
| `fc_load16(addr)`, `fc_store16(addr, v)` | 16-bit little-endian access as two byte accesses. Not used by the core; kept for the memory stage (M4) |

A routine is emitted only when the program needs it.

### The FFI boundary

Pancake reaches the outside world through `ExtCall`. Each call passes two
byte arrays, and the C side of each call is trusted. Every fastC FFI call
passes an empty first array, and its data in the second: one 64-bit
little-endian word at `@base`, or none.

| Pancake call | C stub (`<stem>_ffi.c`) | For |
|---|---|---|
| `@fc_trap(0, 0, 0, 0)` | `fc_trap()` | a failed safety check (overflow, division, shift) |
| `@fc_contract(0, 0, @base, 8)` | `fc_contract_fail(msg)`; the word indexes a table of clause messages | a failed `@requires`, `@ensures`, `@assert`, `@invariant` or refinement |
| `@fc_exit(0, 0, @base, 8)` | `exit(word)` | `main`'s result |
| `@fc_print_i32` / `@fc_print_i64` / `@fc_putchar` | `fc_print_i32` / `fc_print_i64` / `fc_putchar` | `io::print_int`, `io::print_i64`, `io::put_char` |
| `@fc_read_i32` / `@fc_read_i64` | `fc_read_i32` / `fc_read_i64`, written back to the word | `io::read_int`, `io::read_i64` |

The stubs call the same `fastc_runtime.h` functions the C backend calls.
That is why stdout, the exit code and traps are the same in both builds:
a trap prints the same message and aborts (`SIGABRT`). The stub file also
holds the entry point. It allocates the Pancake heap (1 MiB, of which the
core uses one word) and stack (256 MiB; set `FASTC_PANCAKE_STACK_MB` to
change it), then calls `cml_main`. When the stack runs out, the program
prints a message and aborts. The C build would usually crash with
`SIGSEGV` instead.

## What the Pancake path trusts

| Component | Status |
|---|---|
| fastC's front end, checks and VIR lowering | unverified, as for the C backend ([THREAT_MODEL.md](../THREAT_MODEL.md#trusted-computing-base)) |
| fastC to Pancake (`src/pancake/`) | **tested** (see below). For the functions marked `Proven translation ...: yes` in the `.pnk`, a HOL4 transcription of their lowering (the prologue, the statements, and calls between marked functions) is proven against VIR's and Pancake's semantics, traps included (`formal-hol4/pancake/vir_to_pan_funScript.sml`, `compile_fun_correct`, `compile_block_correct`); the Rust code itself is trusted to match that transcription until M2c checks it, and the entry point, contract checks and the composition with the Pancake compiler's theorem are not proven yet (M2) |
| the Pancake routines (division, 64-bit multiplication) | compiled by the verified compiler. `fc_udivmod` and `fc_sdivmod` are proven correct in Pancake's semantics (M2); `fc_smul64` is tested, not proven |
| Pancake to machine code | covered by CakeML's theorem `pan_to_target_compile_semantics`: if the Pancake program's semantics is not `Fail`, the machine code behaves the same. The theorem assumes the CakeML memory-layout preconditions and an FFI oracle that matches the C stubs. |
| the `pancake` binary | built from the release archive's `pancake.S` (the CakeML bootstrap output, from release v3757), checked by SHA-256. We have not rebuilt it from HOL4 |
| assembler, linker | assemble the `.S` (`.byte` directives) and link it |
| the C stubs and the `fastc_runtime.h` functions they call | compiled by gcc or clang: trusted, as the runtime is for the C backend |
| HOL4's kernel and Poly/ML | trusted by every HOL4 proof |

So, for a program in the core, gcc and clang no longer compile the
program's own code. They still compile the stubs and the runtime helpers
for I/O and traps.

## Testing

Every test below compares the C backend (gcc `-O2`) and the Pancake
backend on stdout, exit code, and trap or not:

- **`tests/pancake_backend.rs`**:
  - Every example in the core (22), run with and without stdin.
  - Every operation of the core at every width, on boundary values:
    `+ - * / % & | ^ << >>`, the six comparisons, `-`, `~`, division and
    remainder by constants (powers of two and others), and every cast VIR
    models. That is 17,094 inputs that return, run in one batch per type,
    and 148 that trap, each run on its own. The VIR reference evaluator
    (#187) predicts which inputs trap, so this checks it too.
  - The 16-bit routines round-trip.
  - Constructs outside the core are refused with their names.
- **`tests/soundness_differential.rs`,
  `pancake_backend_agrees_on_generated_programs`**: the soundness
  generator's programs. It takes every root function in the core,
  together with its callees. Inputs that return run in one batch; up to
  40 per function that trap or fail a contract each run on their own.
  The 6 programs of the default run take about 10 seconds. A long run
  of 200 programs (seed `0x7a11`) compared 179 root functions in the
  core on 885 inputs that return and 4,385 that trap or fail a contract,
  with no difference.

CI runs both in the `pancake` job (Linux x86-64, with the toolchain
cached). They skip without a `pancake` compiler, unless
`FASTC_REQUIRE_PANCAKE` is set.

## Performance

`benchmarks/pancake/run.sh` compares runtime on integer programs in the
core. Both builds keep every fastC check: the C backend's in C, the
Pancake backend's in Pancake. See the numbers below.

Measured on 2026-12-21 on a shared 24-core x86-64 Linux machine (load
average around 50, so expect noise). Each figure is the best of 5 runs.
These numbers are for the M0 division routine, which ran one iteration
per quotient bit. The proven routine of M2 always runs 64 iterations, so
expect division by a variable to be slower than the table shows when
quotients are small (`gcd`). It has not been measured again.

| program | what it stresses | C backend, gcc -O2 | Pancake backend | Pancake / C |
|---|---|---:|---:|---:|
| `fib` | calls, checked `i64` `+` | 53 ms | 62 ms | 1.2x |
| `xorshift` | `u64` shifts, xor, wrapping `*` | 179 ms | 180 ms | 1.0x |
| `collatz` | `% 2` and `/ 2`, checked `i64` `*` | 76 ms | 168 ms | 2.2x |
| `sum` | a tight loop of checked `i64` `+` | 30 ms | 114 ms | 3.8x |
| `gcd` | `u32` `%` by a variable (small quotients) | 137 ms | 577 ms | 4.2x |
| `primes` | `i32` `%` by a variable (large quotients) | 315 ms | 10,369 ms | 32.9x |

Calls, shifts and bitwise code run close to gcc `-O2`. A tight loop of
checked arithmetic is about 4x slower: the overflow checks are explicit
compares in Pancake, where gcc uses the flags. Division by a variable is
the outlier, because Pancake has no division instruction and every `/` or
`%` runs the long-division routine (one iteration per quotient bit).
Division by a constant power of two is lowered to shifts. This is the
`Div` / `Mod` gap of #234, and a proven division primitive upstream
(CakeML's `wordLang` already has long division on x86-64) would close it.

The Pancake compiler itself takes 13 to 63 ms on these programs. Build
time is dominated by the C compiler on the FFI stubs, because
`fastc_runtime.h` is large.

The C backend stays the fast path. Choose the Pancake backend when a
verified compiler matters more than division-heavy speed.

## Next

The plan is in #234:

- **M1** moved VIR's semantics to HOL4
  ([`formal-hol4/`](../formal-hol4/README.md)): the semantics, type
  safety, and an evaluator proven sound for it and tested against
  `fastc::vir::eval`.
- **M2** proves the step from fastC to Pancake, and the division routines,
  and composes that proof with Pancake's theorem. In progress: the
  division routines, and the translation of expressions and statements
  (by a simulation from VIR's semantics to Pancake's, traps included), are
  proven
  ([`formal-hol4/pancake/`](../formal-hol4/README.md#m2-proofs-about-pancake-programs));
  the prologue, calls, contracts and the composition are next.
- **M4** fills the memory gaps: 16-bit loads, address-taken locals, and
  FFI for slices and strings.

## Toolchain

| | |
|---|---|
| Release | CakeML [`v3757`](https://github.com/CakeML/cakeml/releases/tag/v3757) (2026-12-10) |
| CakeML commit | `fdca1b784d46507b099f2641e32f013a042aacc4` |
| HOL4 commit | `b92a6db59ff2b41870fb3481adec0323bdb8803f` |
| Poly/ML | 5.9 |
| `pancake-x64.tar.gz` | SHA-256 `b8ee3b43e2180f0f74be1138d321e6540d52d6ebf46b9a0ad0231feb4a6febe4` |

Pancake changes quickly, so the release is pinned and upgraded
deliberately: change `scripts/install-pancake.sh` and the CI cache key
together, then rerun the differential tests.

[Pancake]: https://github.com/CakeML/cakeml/tree/master/pancake
[CakeML]: https://cakeml.org
