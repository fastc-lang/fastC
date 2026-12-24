# RFC: Unsigned arithmetic is checked: overflow is an obligation and a trap

- Author(s): fastC maintainers
- Discussion: [#403](https://github.com/fastc-lang/fastC/issues/403) (found by the fastC vs Blood comparison, 2026-12-24); related: [RFC 0014](0014-v3-no-runtime-traps.md) (V3 means no runtime trap is left), [RFC 0024](0024-library-boundaries.md) (saturating arithmetic, `mul_hi`, `bit_cast`), [RFC 0031](0031-stability.md) (the stability promise), [#149](https://github.com/fastc-lang/fastC/issues/149) (narrow integers)
- Status: accepted for 1.6 (owner decision, 2026-12-24)

## Summary

Unsigned `+`, `-` and `*` on `u8`, `u16`, `u32`, `u64` and `usize`, and unary `-` on an unsigned value, become checked operations, like signed ones. A result that doesn't fit the type (above the maximum, or below 0) traps at run time. Each such operation is an `overflow` obligation in the verifier; discharge tries to prove it with the same three tiers as for signed arithmetic, a proven one loses its runtime check at V2 and V3, and at V3 an unproven one fails the build.

Wrapping becomes explicit, in two forms:

- `math::add_wrap_<T>`, `math::sub_wrap_<T>` and `math::mul_wrap_<T>` for every integer type (`u8` .. `u64`, `usize`, `i8` .. `i64`): the result modulo 2^N, never a trap, with an `@ensures` that states it exactly.
- `@overflow(wrap)` on a function: its unsigned `+ - *` and `-x` wrap, in its body and its contract clauses, and carry no obligation. Signed arithmetic in it is unchanged.

## Motivation

Before this RFC, signed arithmetic trapped on overflow or was proven not to, but unsigned arithmetic wrapped, silently, and generated no obligation. THREAT_MODEL.md listed it as an accepted escape hatch. So V3's promise, "every safety check proven, no runtime check left", did not cover the most common arithmetic in systems code. A `u32` decimal parser with its overflow guard removed returned `some(0)` for `"4294967296"`, and `fastc verify --level V3` reported it as passing with no runtime checks left:

```fastc
fn parse_u32(s: slice(u8)) -> opt(u32) {
    if (s.len == cast(usize, 0)) {
        return none(u32);
    }
    let v: u32 = cast(u32, 0);
    let i: usize = cast(usize, 0);
    while (i < s.len) {
        let c: u8 = at(s, i);
        if ((c < cast(u8, 48)) || (c > cast(u8, 57))) {
            return none(u32);
        }
        v = ((v * cast(u32, 10)) + cast(u32, (c - cast(u8, 48))));  // wrapped before 1.6
        i = (i + cast(usize, 1));
    }
    return some(v);
}
```

Every length, index and counter in fastC is a `usize`, so `len - 1` on an empty buffer and `off + n` past the end of an address space were the same kind of silent wrap, caught only if a later bounds check happened to fire. Blood, Swift and Rust's debug builds check unsigned overflow by default and make wrapping explicit; Zig and Ada do the same. Code that really means modulo arithmetic (hashes, checksums, PRNGs, cryptography) is a small and easily marked minority.

## Design

### The rule

| Operation | Before 1.6 | Since 1.6 |
|---|---|---|
| signed `+ - *`, signed `-x` | trap on overflow; obligation | unchanged |
| unsigned `+ - *` (`u8` .. `u64`, `usize`) | wraps modulo 2^N; no obligation | **trap when the exact result is above the maximum or below 0; obligation** |
| unsigned `-x` | wraps (`2^N - x`) | **trap unless `x` is 0; obligation** |
| `/` `%` (zero divisor, signed `MIN / -1`) | trap; obligation | unchanged |
| `<<` `>>` (count outside `[0, width)`, signed `<<` overflow) | trap; obligation | unchanged: unsigned `<<` still drops the bits shifted out |
| `& \| ^ ~`, casts to an unsigned type | exact / modulo 2^N | unchanged |
| any of the above in an `@overflow(wrap)` function | | unsigned `+ - *` and `-x` wrap; everything else unchanged |
| `math::*_wrap_<T>` | | wraps, never traps, no obligation |

`usize` is checked at the target's width: a `usize` sum that fits 64 bits but not 32 traps on a 32-bit target (wasm32), and the verifier, which asks every `usize` query in both worlds, must prove it fits in both.

Shifts were already consistent: a count outside `[0, width)` traps for every type (unsigned too), and only signed `<<` checks the value, since an unsigned `<<` that drops bits is the common, intended way to build masks and pack fields. Division by zero was already checked for signed and unsigned types alike.

Constants (`const`, `case` labels) follow the body's rules (#163): an unsigned constant whose evaluation overflows is a compile-time error, as a signed one already was.

### Verifier

VIR's `Arith(+ | - | *, a, b, t)` now traps for every integer type, and `Neg` for unsigned types unless the operand is 0. The SMT encoding's trap condition for unsigned `l op r` at `N` bits is the exact-result condition: `l <= l + r` (no carry out of the sum), `r <= l` (no borrow), and for a product `l == 0 || r <= MAX / l` (exact, by floor division, and cheaper for the solvers than a product at `2N` bits: on the `h4_alloc_size` benchmark reference it proves in 5 s where the double-width form needed ten times the default resource limit). For a `usize` the 32-bit world adds that the exact 64-bit result (exact there, as both operands are below 2^32) is at most 2^32 - 1. The interval tier treats an unsigned `+ - *` like a signed one: as a goal it must fit, and code that ran is clamped to the type's range. The reference evaluator (`vir::eval`), the Rocq semantics (`formal/theories/Ints.v`: `arith` now uses `checked` for `+ - *`, `neg` traps for unsigned operands other than 0) and the HOL4 semantics (`formal-hol4/virIntsScript.sml`, the same) all agree, and their proofs are re-checked.

**Loop conditions.** The C checks a loop condition's operations at the head of every iteration (`while (i + 1) < n`). Before this RFC VIR never made those checks obligations (their trap facts were assumed), which was harmless while nearly every loop counter was an unchecked unsigned value, and is not once `i + 1` on a `usize` is checked: a V3 function with such a condition would fail as a residual trap. So a loop's VIR now carries its condition's checks (`Loop::cond_checks`), each a goal that must hold on entry and at every back edge, given that it held at the head (an induction step, like an invariant's), in the SMT and the interval tiers; a proven one is removed from the C. A condition that calls a function is lowered into the body as before, its checks with it.

**Counted loops.** The termination rule of RFC 0018 recognises a counted loop (`while (i < n) { ...; i = i + 1; }`: a strict bound that the loop doesn't change, one step per iteration, no address taken) and argues that its step can neither wrap nor overflow, as `i < n <= MAX` held since the iteration began. Lowering to C uses the same rule to leave out the step's overflow check when the counter is unsigned, at every level, V0 included, with no proof needed; this keeps the prelude's loops (which are never discharged) and V0 / V1 code as cheap as before for the most common unsigned operation. Signed counters keep their checks, as before.

A wrapping operation is a new VIR node, `Wrap(+ | - | *, a, b, t)` for unsigned `t`: modulo 2^N (a `usize` at the target's width) in every tier, never a trap. VIR lowering produces it for unsigned arithmetic in an `@overflow(wrap)` function, in its body and its clauses; a caller that assumes such a function's `@ensures` therefore assumes the wrapped value, exactly. The formal semantics has it too (`EWrap` in `formal/theories/Syntax.v` and `formal-hol4/virSyntaxScript.sml`, evaluated by `wrapping`, proven never to trap and to stay in range), so the formal differential tests run `@overflow(wrap)` functions like any other. The Pancake backend lowers a wrapping operation to the masked word operation, which is a pure expression; the HOL4 proof of the translation of pure expressions (`formal-hol4/pancake/vir_to_panScript.sml`, RFC 0013 M2b) covers it, and covered unsigned `+ - *` before 1.6. A checked unsigned `+ - *` now has an overflow test and an `fc_trap` call before it, as a signed one does, so it moves to the part of M2b that translates statements and traps. The operations VIR builds itself (`mul_hi`'s partial products, a vector's length after `push`, a sub-slice's length) never overflow and stay checked operations, whose trap facts always hold.

### Generated C

An unchecked unsigned `+ - *` is emitted like a signed one, through `__builtin_add_overflow` / `__builtin_sub_overflow` / `__builtin_mul_overflow` into a temporary of the operation's type, then `fc_trap()` on overflow; GCC and Clang compute the exact result, so a `u8` sum that doesn't fit 8 bits traps although C would compute it in `int`. Unsigned `-x` is `__builtin_sub_overflow(0, x, &t)`. Where the builtins don't exist (MSVC without clang-cl, TinyCC) both runtime headers (`runtime/fastc_runtime.h` and `crates/fastc/runtime/fastc_runtime.h`, which stay identical) map them to portable functions picked by the result's type with `_Generic`, which now include `uint8_t` .. `uint64_t` (`size_t` is one of those on every supported target). A proven check is plain C arithmetic, as before; an `@overflow(wrap)` function's unsigned arithmetic is the wrapping C it always was (narrow results converted back to their width, a `u16` product computed in `uint32_t`, #148). The Pancake backend emits the same checks.

### Explicit wrapping

**Functions.** `mod math` gets, for every integer type `T` in `u8 u16 u32 u64 usize i8 i16 i32 i64`:

```fastc
/// `a + b` modulo 2^32: the sum, wrapped. Never traps.
@overflow(wrap)
@verify(V3)
@panics(never)
@ensures(result == (a + b))
pub fn add_wrap_u32(a: u32, b: u32) -> u32 {
    return (a + b);
}
```

and `sub_wrap_<T>`, `mul_wrap_<T>` likewise. The signed ones go through `bit_cast` to the unsigned type of the same width (`bit_cast(i32, (bit_cast(u32, a) + bit_cast(u32, b)))`), so they are two's-complement wrapping without any implementation-defined conversion. Their bodies are proven when fastC is built, like the other `@verify(V3)` prelude functions.

**Naming.** The names follow RFC 0024's saturating functions, `math::add_sat_u32`, which in turn follow `abs_i32`: one function per type, operation first, behaviour second. A generic `wrapping_add[T]` would read better, but a generic function's `@ensures` are not assumed at its call sites (the verifier has no type information for generic standard-library functions), so a caller could prove nothing about the result; and a builtin `wrapping_add` would add three keywords before the 2.0 grammar freeze for what nine-times-three ordinary functions do. `add_wrap` / `add_sat` / `checked_add_u64` now sit side by side in `mod math`: wrap, saturate, or ask.

**`@overflow(wrap)`.** A function annotation, accepted wherever `@noalloc` is. `wrap` is its only mode (checked is the default and needs no annotation). It affects only the function it is on: a callee keeps its own rule, and so does a closure written inside it. Its scope is the function rather than a block because the code that wraps (a hash's mixing step, a checksum's loop, a PRNG's next state) is usually a whole small function, and a function-level marker is one line a reviewer sees next to the signature (and `fastc context` lists with it); a block form can be added later if a need appears. The annotation turns off overflow checking for unsigned arithmetic only: index and length arithmetic in such a function wraps too, so keep wrapping functions small and their indexing in bounds (the prelude's SHA-256 `compress` does exactly its 64 rounds).

### Diagnostics and `fastc fix`

At V3 an unproven unsigned overflow check fails the build like a signed one, with its counterexample, and the suggestion names every way out:

> the unsigned arithmetic may overflow (or, `-`, go below zero), which traps (RFC 0033): guard the operation (`if (a <= MAX - b)`, `if (a >= b)`), prove a bound with @requires or a refined type, or compute in a wider type; if wrapping is intended (a hash, a checksum), say so with `math::add_wrap_u32(a, b)` (and `sub_wrap` / `mul_wrap`, for each unsigned type) or mark the function `@overflow(wrap)`

The `MC006` lint (unsigned arithmetic in a contract clause that can overflow within the `@requires` range) now says the clause's check traps there; in an `@overflow(wrap)` function it says, as before, that the clause is about the wrapped value.

`fastc fix` does not rewrite arithmetic: whether a wrap was intended is a decision about the program, not a mechanical fix, and guessing `@overflow(wrap)` would hide exactly the bugs this RFC is for. Below V3 a program that relied on wrapping compiles unchanged and traps where it used to wrap; the trap message, the V3 diagnostic and the changelog name the two spellings of intent.

## Migration

The prelude's fastC code was audited for arithmetic that relies on wrapping. Its SHA-256 compression function (`crypto::compress`) adds modulo 2^32 and is now `@overflow(wrap)`; `vec::try_reserve` computed `SIZE_MAX` as `0 - 1` and now writes `~cast(usize, 0)`. `str::push_i64` took the magnitude of a negative `i64` as `0 - cast(u64, n)` and now computes it as `cast(u64, -(n + 1)) + 1`, exact for every negative `n` without wrapping. The prelude functions documented as trap-free are proven when fastC is built (see *The prelude's trap-free functions*). SipHash (`hashmap`, #378), the PRNG, base64 and uuid are C runtime code or don't wrap. The benchmark references that must pass V3 (`benchmarks/agent-tasks-hard`, `benchmarks/equal-guarantee`) were migrated the way user code will be: sequence numbers (`h6_seqwin`, `m3_seqwin_31`) and a long division's borrow (`s4_muldiv`) wrap explicitly with `math::sub_wrap_*` / `add_wrap_*`, as their Rust references do with `wrapping_sub`; a C-literal parser that kept multiplying after detecting overflow (`s7_c_literal`) stops; the parallel-development benchmark's FNV-1a step (`benchmarks/parallel-dev`) multiplies with `math::mul_wrap_u32`, as its Rust reference does with `wrapping_mul`, and its approved spec states the step through a 64-bit product cast back to `u32`, since a spec can't call `mul_wrap`; positions and counters gained the bounds V3 needs (`@requires(i <= s.len)`, loop invariants, a guard on a state machine's fields, saturating arithmetic where a sum of bounded parts is not worth an invariant). Every reference passes `selftest` again, at V3. Examples and tests that wrapped on purpose (the narrow-integer tests of #148 and #149, adversarial cases about wrapping) now say so with `@overflow(wrap)`, and keep testing what they tested; new tests check that the same operations trap without it.

## Compatibility

This is a breaking change for programs that relied on wrapping (VERSIONING.md: "behaves differently under the new version"), and RFC 0031 would hold such a change for a major version. It ships in 1.6 for three reasons. 1.6 is not released yet, so no released fastC changes behaviour. The old rule was a soundness gap in what V3 claims: V3 is documented as "every safety check proven", and VERSIONING.md lets a fix that makes behaviour match the documentation, and a soundness fix, ship in a minor. And the cost of waiting grows with every line of 1.6 code written against wrapping. The changelog lists it under "Changed (stricter)" and marks it **Breaking**.

## Performance

Measured on an i9-12950HX shared with other builds (min of 7 runs; `cc -O2`):

Runtime (default build, `cc -O2`, the checks discharge can't remove kept; median of 7 runs, ms; GCC 13 / Clang 18):

| Benchmark | Before (GCC / Clang) | After (GCC / Clang) | What it does |
|---|---|---|---|
| `usum`: `total + (i & 1023) * k`, 300M iterations, `k` from argc | 118 / 72 | 148 / 136 | two unsigned operations no tier can bound: the worst case; Clang no longer vectorises the loop |
| `idx`: sum of `v[j] + v[j + 1]` over a 1M-element `Vec[u32]`, 200 passes | 87 / 24 | 168 / 72 | at V2 the index arithmetic is proven and removed, the two unbounded sums stay; the loop no longer vectorises |
| `sha`: prelude SHA-256 over 4 MiB, 8 times | 117 / 126 | 118 / 124 | `compress` is `@overflow(wrap)`: no change |
| `hm`: `HashMap[u64, u64]`, 2M inserts and 2M lookups | 373 / 293 | 383 / 294 | prelude index arithmetic: within noise to +3% |
| `fnv`: FNV-1a 64 over 1 MiB, 300 passes (`@overflow(wrap)` after) | 341 / 344 | 342 / 342 | wrapping is free |
| `cross-lang` `sum`, `fib40`, `mandelbrot` | | unchanged | signed arithmetic only |

The worst cases are tight reductions whose sum the verifier can't bound (`usum`, `idx`): there an unproven check costs a branch per operation and, more, the vectorisation of the loop. A V3 program has no unproven check in its own code, so that code costs nothing: the V3 templates (`examples/templates/`) build to the same C for every function of theirs. What a V3 program still pays for is the prelude, which is never discharged in its build: the functions proven when fastC is built (*The prelude's trap-free functions*) have no check left, but the other prelude functions with unsigned index arithmetic keep theirs (`vec::pop`, `sort`, `reverse`, `concat`, `str::from_cstr`, `split`, `find`, `trim_*`, the `hashmap` probes, the `json`, `toml`, `csv` and `cli` scanners), one branch per operation the counted-loop rule doesn't cover. The self-hosting probe, which is not built at V3, gains the checks its index arithmetic needs.

The proven functions against 1.5 (`main` before this RFC) and against the same code with its checks kept (`--keep-checks`, what they would cost unproven); median of 7, ms, GCC 13 / Clang 18:

| Benchmark | 1.5 | Proven | Checks kept |
|---|---|---|---|
| `vec::push` of a `u64`, 40 rounds of 5M | 97 / 93 | 98 / 95 | 100 / 98 |
| `deque` push and pop at both ends, 50M | 322 / 339 | 322 / 336 | 328 / 339 |
| `str::push_u64`, `push_i64`, `push_hex_u64`, 5M each | 321 / 217 | 287 / 215 | 420 / 228 |
| `vec::dedup` of 2M, then 20M `binary_search` | 2628 / 2672 | 2635 / 2709 | 2665 / 2978 |

Within noise of 1.5, and `str` is faster (its digit reversal was rewritten as a loop on `j - i > 1`, which both compilers handle better); the growth guard is one comparison on the slow path. Kept checks would have cost up to 31% (`str`, GCC) and 11% (`binary_search`, Clang).

Compile time (`fastc bench`, same machine, under load; before / after, ms): `clean_examples` 1494 / 1521, `single_file_check` 111 / 110, `incremental_edit` 112 / 109, `incremental_check_10k` 96 / 97, `incremental_prove_10k` 325 / 328, `incremental_prove_100k` 1083 / 1092, `peak_rss_100k` 496 / 496 MB: within noise. Proof time grows where unsigned arithmetic needs Z3: the `h4_alloc_size` reference takes 5 s to prove at V3 instead of 0.2 s (its unsigned `*` and `+` were not obligations before).

A proven check costs nothing: it is removed. An unproven one is a branch on the operation's carry or overflow flag (GCC and Clang fuse `__builtin_*_overflow` with the instruction), which a loop that can't be vectorised barely notices; a loop the C compiler vectorised may no longer vectorise when its sum is checked.

## Alternatives

- **Keep wrapping, lint it.** A lint can't tell a wrap that is a bug from one that is intended, and V3's promise would still not cover the arithmetic.
- **Trap only at V3, wrap below.** One program would have two meanings depending on a build flag; a V2 build of a parser would still return `some(0)`.
- **Wrapping types** (`Wrapping[u32]`, as in Rust). Heavier to write for the common case (a hash step), needs operator overloading or a parallel set of operators, and doesn't exist in fastC today.
- **A generic `wrapping_add[T]`, or builtins.** See *Naming*.
- **`@overflow(wrap)` on a block.** Possible later; a function is the unit reviewers and `fastc review` already show.

## The prelude's trap-free functions

*Resolved (owner decision, 2026-12-24): proven, not wrapped.* The prelude is never discharged in a user's build, so its checks stay, and with this RFC its unsigned index and digit arithmetic would be checked too. The functions `fastc-core.md` documents as trap-free, and so callable from `@panics(never)` code (`str::push_u64`, `push_i64`, `push_hex_u64`, `push_str`, `push_padded`, `from_i64`; the `deque` pushes, pops, `front` and `back`; `vec::reserve`, `dedup`, `binary_search`, and the `vec::push` they rest on) would have kept overflow checks, and a `@panics(never)` caller would have been rejected. A blanket `@overflow(wrap)` over the prelude's internals was rejected: it would hide exactly the bug class this RFC is about.

Instead each of them is proven when fastC is built, like the codecs of RFC 0021: `@verify(V3)` and `@panics(never)`, so lowering compiles it without checks (`prelude::is_proven_by_build`), and fastC's test suite proves every safety check in it from the prelude's own source (`tests/text_codecs.rs`, `prelude_proven_by_build_functions_are_proven_at_v3`, which fails if any `@verify(V3)` prelude function is left unproven or unreached). What that took:

- **Raw memory behind two helpers.** VIR does not model `unsafe` blocks, and lowering keeps the checks of arithmetic inside one. The containers' element reads and writes go through `mem::read_at` and `mem::write_at` (an `unsafe` block each, no arithmetic), so the index arithmetic is in code VIR models.
- **Generic functions, per specialisation.** Monomorphised copies have no type table, so VIR did not model them. A run that proves the prelude (`DischargeConfig::prove_prelude`, set only by fastC's tests) gives a proven generic function's specialisations the typechecker's types of the generic body, with the type arguments substituted; the test proves each at a numeric and a struct element type. The arithmetic is on `usize` indices, so it does not depend on the element type.
- **No container invariant needed.** Each function is proven for whatever its fields hold, from local guards: loop invariants (`lo <= hi` in `binary_search`, `1 <= kept <= i` in `dedup`), a bounded first loop in `push_hex_u64` (a `u64` has 16 hex digits), a reversal loop rewritten as `while (i < j)`, and growth that can't overflow. The verifier's existing assumption that a container's length is at most `isize::MAX` (docs/vir.md) is now kept by construction: growing a `Vec` or `Deque` past `isize::MAX` elements, or reserving more, calls `mem::capacity_overflow` (runtime `fc_capacity_overflow`), an allocation failure like a refused allocation (it stops the program, and `@panics(never)` lists it under `allocation`); `vec::try_push` and `try_reserve` return `err(AllocError_CapacityOverflow)` there instead, and are proven too.
- **Wrapping where it is the meaning.** A `Deque`'s slot is `(head + i) % cap` for a power-of-two `cap`, computed as `math::add_wrap_usize(head, i) & (cap - 1)` (and `push_front`'s `(head - 1) % cap` with `sub_wrap_usize`): a power of two divides 2^N, so the wrapped sum masked by `cap - 1` is exactly the intended index whatever the fields hold. These two are the only wrapping operations added.
- **Callees still count.** The panics analysis took a proven prelude function at its word, callees included. A specialisation can call the program's own `Eq` / `Ord` impl (`vec::binary_search` calls `less_than`), which no proof at a test's element type covers, so a proven prelude function now passes on its callees' traps (not the prelude callees' entry checks, which its proof meets); a `@panics(never)` caller of `binary_search` over a type whose `less_than` can overflow is rejected (`tests/stdlib_str_collections.rs`).

Their C has no overflow check and no trap (`trap_free_additions_have_no_checks_in_their_c`), so they cost what they cost in 1.5, plus one predictable comparison where growth meets the capacity limit (see *Performance*).

## Unresolved questions

- A `fastc fix` mode that turns a V3 counterexample into a suggested guard.
