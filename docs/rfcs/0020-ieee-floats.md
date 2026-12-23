# RFC: IEEE 754 floats that verification can see

- Author(s): fastC maintainers
- Discussion: [#322](https://github.com/fastc-lang/fastC/issues/322) (from [#307](https://github.com/fastc-lang/fastC/issues/307) item 2 and [#308](https://github.com/fastc-lang/fastC/issues/308) A.6 and B.3); related: [#244](https://github.com/fastc-lang/fastC/issues/244) (the 2.0 grammar freeze), [RFC 0014](0014-v3-no-runtime-traps.md) (V3 means no runtime trap is left)
- Status: draft (implemented for 1.6 on the `feat/ieee-floats` branch for review)

## Summary

fastC gets two IEEE-mode float types, `f32ieee` and `f64ieee`, whose arithmetic follows IEEE 754 throughout: division by zero gives an infinity or a NaN instead of trapping. `f32` / `f64` keep their meaning (a zero divisor traps). Four builtins work on every float type, in code and in contracts: `is_nan(x)`, `is_finite(x)`, `signbit(x)` and `bit_cast(T, x)` (between `f64` / `f64ieee` and `u64`, and between `f32` / `f32ieee` and `u32`). The verifier models floats bit-precisely with the SMT floating-point theory (`QF_BVFP`), so float contracts and float safety checks are proven or disproved like integer ones, under the same deterministic resource limit, and V3 (RFC 0014) can pass for float code. `x == x` is no longer a tautology for a float. Converting a float to an integer, undefined in C when the value does not fit, now traps in safe code. The generated C states the compiler settings IEEE semantics need, and checks the ones it can.

## Motivation

rbrowse (#307, #308) needs IEEE semantics for CSS values, layout geometry and JavaScript `Number`: infinities and NaN from division by zero, signed zero (`Math.sign(-0)`, `1 / -0`), and contracts that can tell `+0.0` from `-0.0`. In 1.5:

- Division by zero traps, even `0.0 / 0.0`, so a JavaScript engine can't compute `1 / -0` in fastC at all.
- Contracts can't say anything about NaN or the sign of zero, and floats are opaque to the verifier, so every float contract stays a runtime check and a V3 function with a float division fails (RFC 0014).
- `@ensures(result == result)` on an `f64` is reported as a tautology (MC003) and proven by the syntactic tier, but it is false for a NaN (#308 B.3). The runtime check was removed.
- `cast(i32, x)` for an `f64` `x` compiles to a C conversion that is undefined behaviour when `x` is a NaN or out of range: safe code with undefined behaviour.

The only workaround was to move IEEE values across a boundary as `u64` bits and reason about the bits (#308 A.6), with no way to turn them into a float in fastC.

## Design

### Two IEEE types, not an annotation

```fastc
@ensures(!signbit(result) || (result != 0.0))
fn from_bits(bits: u64) -> f64ieee {
    return bit_cast(f64ieee, bits);
}

@ensures(is_nan(result) || (result >= 0.0))
fn speed(distance: f64ieee, time: f64ieee) -> f64ieee {
    if ((distance < 0.0) || (time <= 0.0)) {
        return 0.0;
    }
    return distance / time;    // never traps: inf or NaN instead
}
```

`f32ieee` and `f64ieee` are new primitive types with the representation of `f32` / `f64` (C `float` / `double`). They differ in one place: `/` never traps. Every other operation is the same for both modes, and it is IEEE 754 in both: rounding to nearest, ties to even; infinities and NaN from overflow and invalid operations (`inf - inf`, `0.0 * inf`); NaN compares unequal and unordered with everything, itself included; `-0.0 == 0.0`.

The choice between a type and an annotation (`@float(ieee)` on a function or module) was decided for the type, because:

- **The meaning is where the value is.** A signature, a spec file (`.fcs`), a struct field and `fastc review` all show `f64ieee`. With an annotation, `a / b` means two different things depending on an attribute that may be a screen away, or in another file for a module-level one. An agent reading or editing one function sees everything that decides what its expressions do.
- **Code moves without changing meaning.** Agents copy code between functions and modules all the time, and in parallel (#232). With a type, `a / b` copied anywhere means the same thing for the same operands; with an annotation it silently changes from trapping to IEEE, or back, at the destination.
- **Crossings are explicit and checked.** `f64` and `f64ieee` don't mix: `x / y` with one of each is a type error whose hint names `cast(f64ieee, x)` (which costs nothing). An annotation would make the boundary invisible.
- **It composes.** A type works in a struct field, a `Vec[f64ieee]`, an `opt`, a generic instantiation, a refinement (`type Ratio = f64ieee where ...`) and an `extern` signature. An annotation can't say that one field of a struct is IEEE.
- **Specs approve it.** A function's parameter and return types are part of the approved signature (#62, #214), so switching a spec'd function to IEEE semantics is a spec change that needs approval. An annotation would need its own approval rule.
- **The verifier reads it per operation.** VIR's float type carries the mode, so each division knows whether it traps from its operand types alone.
- **2.0.** The words `f32ieee`, `f64ieee`, `is_nan`, `is_finite`, `signbit` and `bit_cast` become keywords now, before the grammar freeze (#244), like `is_some` did in 1.3. If 2.0 later makes `f64` itself IEEE (see *Unresolved questions*), `f64ieee` stays valid as a synonym and nothing breaks; a module-level mode would have to be kept as dead syntax or removed.

The default stays trapping. Changing `f64` to IEEE division would be a breaking change in 1.x (VERSIONING.md: a trap that silently becomes a NaN is new behaviour, not a fix), and the trap is still what most code wants: a division by zero in code that never expected an infinity is a bug better stopped than propagated as NaN through every later result. Code that wants IEEE says so in its types.

### Literals

A float literal is an `f64` (a C `double`), as before. In a body, it takes the float type its context expects (RFC 0010's C2 rule, now also for `f32ieee` and `f64ieee`): `let y: f64ieee = x / 0.0;` is `x / cast(f64ieee, 0.0)` after elaboration. In a contract, a float literal next to an `f64ieee` operand takes that type (the C compares the same `double`). Next to an `f32` it does not: the C would evaluate `x == 0.1` for a `float x` in `double`, which differs from an `f32` comparison, so the clause writes `cast(f32, 0.1)`. A literal too large for `f64` (`1e999`, infinity in Rust, an out-of-range constant in C) is an error: write `bit_cast(f64, 0x7ff0000000000000)` for an infinity. A float `const` with a literal initializer is modelled by its value.

### The builtins

| Builtin | Type | Meaning |
|---|---|---|
| `is_nan(x)` | any float -> `bool` | `x` is a NaN (any payload, either sign) |
| `is_finite(x)` | any float -> `bool` | `x` is neither an infinity nor a NaN |
| `signbit(x)` | any float -> `bool` | the sign bit of `x`: true for `-0.0`, negative values, `-inf` and a NaN with its sign bit set |
| `bit_cast(u64, x)` / `bit_cast(u32, x)` | `f64` / `f64ieee` -> `u64`; `f32` / `f32ieee` -> `u32` | the bits of `x` |
| `bit_cast(f64, n)`, `bit_cast(f64ieee, n)`, `bit_cast(f32, n)`, `bit_cast(f32ieee, n)` | `u64` / `u32` -> the float | the float with those bits |

They are keywords (like `is_some`), usable in code, `@requires`, `@ensures`, `@assert`, `@invariant` and refinement predicates. Misuse has its own diagnostics (`is_nan` of an integer, `bit_cast` between types of different sizes, each with the right spelling as a hint). The C calls runtime helpers (`fc_f64_is_nan`, `fc_f64_bits`, ...) that read the bits with `memcpy`, so they are exact even under compiler options that let `x != x` fold to false.

### Other changes to floats

- **Float to integer conversions trap.** `cast(i32, x)` for a float `x` traps in safe code unless the value, truncated toward zero, fits the type (a NaN never does). In C the conversion is undefined behaviour otherwise. The check is an `overflow` safety check (detail `type i32 from f64`): proven and removed at V2/V3 like any other, and at V3 it must be proven. `unsafe` code is unchecked, as for integer arithmetic.
- **`%` and the bitwise operators on floats** are type errors (they reached the C compiler as errors before).
- **`math::abs_f32` / `abs_f64`** return `+0.0` for `-0.0` (they returned `-0.0`), and clear a NaN's sign, like C's `fabs`.

### What the C compiler must do, and what fastC checks

fastC emits C11 and computes floats with C's `+ - * /` and conversions, so the guarantees hold only if the C compiler implements IEEE 754 binary32 / binary64 arithmetic with each operation rounded to nearest on its own. Defaults per compiler:

| Compiler, target | Default | What fastC does |
|---|---|---|
| gcc, x86-64 / AArch64 | SSE2 / NEON, `FLT_EVAL_METHOD == 0`; but **`-ffp-contract=fast`** in GNU modes (the default `-std=gnu17`): `a * b + c` becomes a fused multiply-add where the target has one (AArch64, x86-64 with `-march=haswell` or later), rounding once instead of twice | `fastc build` passes `-ffp-contract=off`; the C has `#pragma GCC optimize("fp-contract=off")` |
| clang (and `zig cc`), x86-64 / AArch64 | `FLT_EVAL_METHOD == 0`; `-ffp-contract=on`: fuses within one expression | `-ffp-contract=off` and `#pragma STDC FP_CONTRACT OFF` (an explicit `-ffp-contract=fast` overrides the pragma) |
| MSVC `cl`, x64 (and x86 with the default `/arch:SSE2`) | `/fp:precise`; no contractions by default since Visual Studio 2022 (before, `/fp:precise` allowed them) | passes `/fp:precise` explicitly; `#pragma fp_contract(off)` for older versions |
| tcc | SSE2 on x86-64, never fuses | nothing needed (tcc doesn't take the flag) |
| gcc / clang, 32-bit x86 with x87 | `FLT_EVAL_METHOD == 2`: intermediate results in 80-bit registers, double rounding | `#error` unless built with `-msse2 -mfpmath=sse` |
| any, `-ffast-math`, `-Ofast`, `-ffinite-math-only`, `/fp:fast` | NaN and signed-zero rules dropped, reassociation | `#error` (`__FAST_MATH__`, `__FINITE_MATH_ONLY__`, `_M_FP_FAST`) |

The checks and pragmas are emitted only in programs that use floats, right after the includes; the runtime header also refuses to compile where `float` / `double` are not binary32 / binary64. Flags that can't be detected (`-fno-signed-zeros`, `-fassociative-math`, `-freciprocal-math` on their own) and a changed floating-point environment at run time (a rounding mode set with `fesetround`, flush-to-zero or denormals-are-zero set by foreign code or by linking with `-ffast-math`'s `crtfastmath.o`) are outside the guarantee and listed in THREAT_MODEL.md. A decimal literal is converted by the C compiler, which must round correctly (gcc, clang and current MSVC do); the verifier reads the value Rust's correctly rounded parser gives.

### Verification

VIR gets a float type (`f32`, `f64`, `f32ieee`, `f64ieee`), float constants, `+ - * /`, negation, comparisons, conversions (float to float, integer to float, float to fixed-width integer) and the four builtins. `docs/vir.md` has the rules; in short:

- **A float is its bits.** Every float value is a 32- or 64-bit bitvector, read as an SMT-LIB floating-point value (`to_fp`) by the operations that compute. So `bit_cast` is the identity, `signbit` is the top bit and `-x` flips it, exactly as the hardware does, for a NaN too.
- **Operations round to nearest** (`RNE`); comparisons are `fp.eq`, `fp.lt`, ..., never `=` on the values.
- **A NaN's bits depend on the machine.** SMT-LIB has one NaN, a program many: x86 makes `0.0 / 0.0` a negative NaN and AArch64 a positive one. The result of an operation is a fresh bitvector `b` with the definition `to_fp(b) = value`, which is `value`'s bits when it is not a NaN and any NaN's bits when it is. A definition always has a solution, so it is a hypothesis of goals and assumptions alike. A counterexample may therefore rely on a NaN sign this machine does not produce; the RFC's semantics leaves it unspecified, so it is still a real execution of the language.
- **Traps.** A `/` outside the IEEE types traps on `0.0` and `-0.0` (a `div_by_zero` safety check); a float-to-integer conversion traps unless the truncated value fits (an `overflow` safety check). Both are obligations with V3's rules: proven checks are removed at V2/V3, and at V3 an unproven one fails the build with a float-specific hint (`@requires(d != 0.0)`, or compute in `f64ieee`; a range for the conversion).
- **Where floats are not modelled**, the obligation says why, per function or clause: float arithmetic inside a quantifier (one fresh constant would stand for many values), a float converted to `usize` (its range depends on the target), and a float literal typed `f32` that was not elaborated into a cast. Float struct fields and slices of floats are opaque, as for other aggregates.
- **Solvers.** Z3 and cvc5 both decide `QF_BVFP` (`QF_ABVFP` with slice elements); the script uses only standard SMT-LIB (no `fp.to_ieee_bv`, which cvc5 lacks), so `cvc5`, `portfolio` and `cross-check` work unchanged. The resource limit is the same deterministic `rlimit`; a float query that spends it is `unknown` with the limit named, as for integers. The fresh constants are named in order of appearance in each script, so a script (and its cache key) never depends on what was encoded before.
- **The syntactic tier and MC003** no longer treat `x == x` (or `<=`, `>=`) as true unless `x` is known not to be a float (a parameter or `result` of a non-float type). The SMT tier decides the rest: `@ensures(result == result)` returning a float parameter is disproved with `x = NaN`.
- **The interval tier** proves nothing that evaluates a float, and the formal semantics (`formal/`, #234) has no floats yet: functions with floats are outlined in its programs, like those with slice elements.
- **The Pancake backend** refuses float types, literals and builtins (`fragment::check`), as it refused floats before.

Before this RFC, a float made a body unmodelled. Every float obligation was a runtime check, so nothing about floats was ever wrongly proven, with one exception: the syntactic tier's `x == x`, fixed here. The new model can only prove things that hold for every IEEE 754 execution with the settings above.

## Verification and soundness

The encoding is tested three ways against IEEE 754 as Rust implements it (Rust's `f32` / `f64` arithmetic, comparisons and `as` conversions are IEEE 754 with rounding to nearest):

- **Differential, C against Rust**: every operation and conversion on a grid of special values (both zeros, both infinities, NaNs of both signs and several payloads, the smallest and largest subnormals and normals, values on rounding boundaries) is compiled by fastC, run with gcc and clang at `-O0` and `-O2`, and compared with Rust's result, bit for bit except for a NaN's sign and payload (`tests/ieee_floats.rs`).
- **Verifier against Rust**: for the same grid, a clause stating Rust's result is proven, and one stating any other result is disproved, for every operation; and the reference evaluator `vir::eval` computes floats with Rust's operations.
- **Adversarial cases and planted faults**: cases 235-241 attack the new rules (the NaN tautology, `-0.0` slipping past `< 0.0`, a NaN's sign, rounding, a trapping division, an out-of-range conversion, an IEEE division passed off as trapping); faults `fp-eq-structural`, `fp-div-zero-dropped`, `fp-nan-sign-fixed`, `fp-round-toward-zero`, `fp-f2i-range-dropped`, `fp-fresh-in-quantifier` and `syn-float-reflexive` plant the matching verifier bugs, and the tests catch each.

## Fit with DIRECTION.md

- *Soundness over completeness* (1): a NaN's sign and payload are modelled as unknown rather than guessed, so a proof never depends on one machine's choice; the settings the model relies on are checked in the C where they can be.
- *Readable signatures* (2): the semantics of a value is in its type.
- *Honesty in claims* (6): the trust placed in the C compiler's float settings is stated, per compiler, here and in THREAT_MODEL.md; `result == result` is no longer reported as proven.
- *No silent weakening*: the default float types keep trapping; IEEE semantics is opted into, visibly, per value.

## Compatibility

Additive except for these, which ship under **Changed (stricter)** in 1.6:

- `f32ieee`, `f64ieee`, `is_nan`, `is_finite`, `signbit` and `bit_cast` are keywords; a program using one as a name must rename it. No program in the repository, its packages or the documentation does.
- A float converted to an integer it does not fit traps (it was undefined behaviour in C).
- `%` and bitwise operators on floats are type errors (they were C compiler errors).
- A float literal too large for `f64` is an error (it was infinity with a C compiler warning).
- `@ensures(x == x)` (and `<=`, `>=`) on a float is no longer proven by its shape, nor reported as MC003; it is decided by the SMT tier like any other clause.
- Programs with floats that are compiled with fast-math options, or for x87 without SSE2, fail to compile with an `#error` that names the option.
- `math::abs_f32` / `abs_f64` of `-0.0` is `+0.0`.

Float code that was unmodelled before is now modelled, so at V3 its float divisions and conversions must be proven (RFC 0014), and some of its contracts may now be disproved where they were runtime checks.

## Cost

The language grows by two type names and four builtins. Float queries are bit-blasted and cost more than integer ones; they run under the same resource limit, so the verdict stays deterministic and a query that is too hard is `unknown`, never wrong. The implementation is about 1,700 lines across the parser, type checker, C lowering, VIR, the SMT encoding, the reference evaluator and the runtime header.

## Alternatives

- **`@float(ieee)` per function or module.** Rejected for the reasons above: meaning far from the expression, code that changes meaning when moved, no per-field or per-element choice.
- **Make `f64` IEEE in 1.6.** Breaking; and it removes the trap from code that never expected an infinity.
- **One float type with a trapping and a non-trapping division operator** (`/` and, say, `/.`). It puts the choice on each expression, where an agent can pick the wrong one; and contracts about NaN still need the builtins.
- **Model floats as SMT floating-point values only** (no bits). Simpler, but it loses the sign of a NaN through `-x`, so `signbit(abs(x))` could not be proven, and `bit_cast` from a float needs `fp.to_ieee_bv`, which only Z3 supports.
- **Keep floats unmodelled** and document `result == result`. That leaves V3 unreachable for any float division, and the A.6 bit-level workaround as the only way to state a fact about `-0.0`.

## Unresolved questions

- Whether 2.0 should make `f64` / `f32` IEEE by default (with `f64ieee` as a synonym) and offer the trapping division as an explicit check; this RFC keeps the 1.x meaning.
- Correctly rounded shortest number-to-string and parsing, also asked for in #322, need 128-bit or wide multiplication (`mul_wide` / `u128`, the integer-building-blocks issue). They are a library on top of `bit_cast` and are left to that issue; nothing in this RFC's language surface needs to change for them.
- `floor`, `fmod`, `sqrt` and the rest of `math.h` (#308 B.6): as prelude functions with contracts, or as builtins the verifier models (`fp.roundToIntegral`, `fp.rem`, `fp.sqrt` are in SMT-LIB).
- Slices and struct fields of floats in the verifier.
