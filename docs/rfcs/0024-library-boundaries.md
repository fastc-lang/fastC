# RFC: Library boundaries: checked entry points, integer building blocks and guaranteed tail calls

- Author(s): fastC maintainers
- Discussion: [#325](https://github.com/fastc-lang/fastC/issues/325) (from rbrowse's [#307](https://github.com/fastc-lang/fastC/issues/307) and [#308](https://github.com/fastc-lang/fastC/issues/308) A.1, A.6, A.9); related: [RFC 0014](0014-v3-no-runtime-traps.md) (V3), [RFC 0020](https://github.com/fastc-lang/fastC/pull/360) (IEEE floats, `bit_cast` for floats), [#359](https://github.com/fastc-lang/fastC/pull/359) (several libraries in one binary), [#326](https://github.com/fastc-lang/fastC/issues/326) and [#244](https://github.com/fastc-lang/fastC/issues/244) (keyword reservations, the 2.0 grammar freeze)
- Status: draft (implemented for 1.6 on the `feat/library-boundaries` branch for review)

## Summary

Three things a fastC library needs at its edges, each decided before the 2.0 grammar freeze:

1. **`@export_checked`** on a function keeps the runtime check of every `@requires` on entry, at every verification level (V0 included), even where every call in the program proves it. The generated C header says so above the prototype. A host written in C or Rust can't violate a precondition silently.
2. **Integer building blocks.** `mul_hi(a, b)`, the high half of the exact double-width product of two unsigned integers (`a * b` is the low half); `bit_cast(T, x)` between integer types of one width (`i32` and `u32`, ...); and saturating `add_sat` / `sub_sat` (and, unsigned, `mul_sat`) in `mod math`, with `@ensures` that state the result exactly. No `u128` / `i128` type.
3. **Guaranteed tail calls.** `become f(args);` returns `f(args)` without growing the stack. A call to the function itself is a jump on every C compiler; a call to another function is a C `return` marked `__attribute__((musttail))`, and a C compiler that can't guarantee it stops with an `#error`. `become` is a new keyword.

## Motivation

rbrowse is moving a browser engine to fastC one area at a time, each a library a C or Rust host links (#307).

**Preconditions at the boundary (#308 A.1).** `@requires` on a function a host calls can't be discharged in fastC: the caller isn't fastC. Today the entry check stays whenever `fastc build` writes a header, but that is a property of the build, not of the function: `fastc compile` without `--emit-header`, a build at V0, or a later change to how headers and entry-check removal interact (#359 gives non-interface functions internal linkage) would each remove it. The choice was between trusting the host and weakening the contract.

```text
@export_checked
@requires(len <= 1048576)
pub fn css_parse(input: slice(u8), len: usize) -> i32 { ... }
```

**Wide multiplication (#308 A.6).** Shortest-digit float printing and correctly rounded parsing need the high half of a 64 x 64-bit product. fastC has no 128-bit type, and computing it from 32-bit halves by hand is the kind of code that is easy to get wrong and expensive to verify.

**Reinterpreting integers.** `cast(i32, x)` of a `u32` above `i32`'s maximum is implementation-defined in C, so fastC refuses to model it in a contract and a body can't rely on the value. Hashes, varints and wire formats need the exact two's-complement reinterpretation.

**Saturating counters.** rbrowse's specs carry five copies of the same saturating ledger. Each copy is a chance to get the boundary wrong, and none of them tells a caller's proof what it computes.

**Interpreter dispatch (#308 A.9).** A bytecode interpreter in fastC is a large `switch` the C compiler can't optimise well, or a set of handlers that call each other and grow the stack by one frame per instruction. Guaranteed tail calls let each handler end by jumping to the next, in constant stack space, at every optimisation level.

## Design

### `@export_checked`

A function annotation, like `@noalloc`:

```text
@export_checked
@requires(len <= cap)
pub fn decode(buf: slice(u8), len: usize, cap: usize) -> i32 { ... }
```

- Every `@requires` of the function is checked on entry at every level: V0 (which otherwise checks no contract) included, and at V2 / V3 even when every call site in the program proves it (the #87 removal skips the function). A clause proven true for every input (a tautology) still loses its check: it holds for any argument.
- Refined parameters are checked on entry too, as for any function that can be entered other than by a direct call (#22).
- A violation does what any failed contract check does: it prints the obligation ID, the clause and the function to stderr and aborts the process (`fc_contract_fail`). The function never runs on arguments outside its precondition.
- The generated header has a comment above the prototype:

  ```text
  /* Checked entry point (fastC @export_checked). The caller must meet
   * every precondition below. Each is checked on entry in every build,
   * at every verification level; a call that violates one does not run
   * the function: it prints the clause to stderr and aborts the process.
   *   @requires(len <= 1048576)
   */
  int32_t css_parse(fc_slice_uint8_t input, size_t len);
  ```

- Errors: on a function with no `@requires` (there is nothing to check; the hint says to add the precondition the host must meet), on a generic function (it has no C symbol; export a non-generic wrapper), on a function that is not `pub` (since #307 it is `static`, so no host could call it) and on a test.
- `fastc explain` lists it among the function's annotations, and the LSP hover says what it means.

**Not a default for `pub`.** `pub` means visible to other fastC modules, not callable from C. Making every `pub` function keep its entry checks would cost every library the #87 removal for calls between its own modules, and change the C of existing programs. Today every header-emitting build already keeps every entry check, so the default for a library is already checked; what the annotation adds is that the guarantee belongs to the function, in its signature, where a reviewer and the header can see it, and survives V0 and a build without a header. #359 gives external linkage only to the `pub` functions at the root of the entry file (the ones the header declares); `@export_checked` functions keep their entry checks regardless of the header.

**At V3.** RFC 0014 counts a function's own `@requires` entry check as an entry check, not a goal, so the kept checks never fail V3. Inside the function, proofs assume the `@requires` as before: the check guarantees them.

### `mul_hi(a, b)`

A builtin (keyword), usable in code and in contracts. Both operands have one unsigned type `u8`, `u16`, `u32` or `u64`; the result has that type too. A literal operand takes the other operand's type. It never traps.

```text
let lo: u64 = a * b;          // the low 64 bits (unsigned `*` wraps)
let hi: u64 = mul_hi(a, b);   // the high 64 bits
```

- C: a runtime helper per width. For `u64`, `unsigned __int128` where the compiler has it (GCC, Clang, clang-cl; written with `__extension__` so `-Wpedantic` is quiet), `__umulh` on MSVC for x64 and ARM64, and a 32-bit-halves fallback elsewhere (32-bit MSVC). Narrower widths multiply one type wider.
- VIR: no new construct. Up to 32 bits, `mul_hi` is the product one width up shifted right; for 64 bits, four 32 x 32 -> 64-bit partial products and their carries (`vir::lower::mul_hi`). Every operation in it is one VIR already models exactly, and none can wrap. So the SMT encoding, the interval tier, the reference evaluator, the formal semantics and Pancake need nothing new.
- Signed operands and `usize` are errors with a hint (widen for a signed product; cast to `u64`).

**Why not `u128` / `i128`.** A 128-bit type reaches every layer: literals above 64 bits, `cast` rules, VIR's integer type and its widths, the interval tier's `i128` arithmetic (which would overflow), the C lowering (MSVC has no 128-bit integer at all, so every operation needs a portable lowering), the formal semantics, `fmt`, the FFI rules and the header. The use case is one operation. `mul_hi` gives the full product with `*`, is exact in the verifier with no new theory, and leaves `u128` free to be added later, additively. `mul_wide` (both halves at once) needs a pair type fastC doesn't have; `*` and `mul_hi` are the same two values.

### `bit_cast(T, x)` between integers

`bit_cast(T, x)` reads the bits of the integer `x` as the integer type `T` of the same width: `i8` / `u8`, `i16` / `u16`, `i32` / `u32`, `i64` / `u64` (a type to itself too). Two's complement, so `bit_cast(i32, cast(u32, 4294967295))` is `-1`. A literal `x` takes the type of `T`'s width and the other signedness. Usable in code and in contracts; never traps.

- C: to an unsigned type, the conversion (defined, mod 2^N); to a signed type, a runtime helper that copies the bits with `memcpy` (`fc_bits_as_i32`), since the conversion is implementation-defined above the signed maximum.
- VIR: a same-width `Cast`, which is already the identity on the bitvector.
- Errors with hints: a different width (`bit_cast(i32, x)` for a `u64` `x`; the hint names `cast` for a value conversion), `usize` / `isize` (their width depends on the target), and floats.

**Ownership with RFC 0020.** RFC 0020 (PR #360) adds `bit_cast` between floats and their bits (`f64` / `u64`, `f32` / `u32`). Both RFCs use the one keyword and the one syntax, `bit_cast(T, x)`, typed by the pair of types. This RFC owns the integer pairs, RFC 0020 the float pairs. In the implementation there is one node, `Expr::IntFn { op: IntFn::BitCast(T), .. }`, with both typing rules: when `T` or the operand is a float the type checker applies RFC 0020's rule, else this RFC's, and lowering (to C, to VIR) follows the types the same way. Nothing in either surface syntax changes.

### Saturating arithmetic

In `mod math` (as `math::abs_i32` is), one function per type:

| Function | Types | Result |
|---|---|---|
| `add_sat_<T>(a, b)` | `u8` .. `u64`, `i8` .. `i64` | `a + b`, or the nearest bound when it doesn't fit |
| `sub_sat_<T>(a, b)` | same | `a - b`, or the nearest bound (`0` for unsigned) |
| `mul_sat_<T>(a, b)` | `u8` .. `u64` | `a * b`, or the type's maximum |

Each has `@ensures` that state the result exactly, written so they never trap, e.g. for `u32`:

```text
@ensures((a > (cast(u32, 4294967295) - b)) || (result == (a + b)))
@ensures((a <= (cast(u32, 4294967295) - b)) || (result == 4294967295))
pub fn add_sat_u32(a: u32, b: u32) -> u32
```

A caller's proof assumes them like any callee's `@ensures` (#87): `@ensures(result >= a)` of a function that returns `math::add_sat_u32(a, n)` is proven. The per-type names follow `abs_i32`: a generic function's `@ensures` are not assumed at its call sites (the verifier has no type information for generic standard-library functions), and a builtin would add six keywords for what ordinary functions do. `tests/library_boundaries.rs` proves every body against its contract at V3, and compares every function with Rust's saturating arithmetic on edge values on every installed C compiler. Signed `mul_sat` is left out (rarely needed, and its exact contract is long); it can be added.

### `become f(args);`

A statement. `f(args)` must be a direct call by name to a fastC function (not a function pointer, a method call, an `extern` C function or a generic function), and the enclosing function must not be generic.

```fastc
@requires(n <= 100000000)
fn count(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become count(n - 1, acc + 3);
}
```

**Meaning.** `become f(args)` is `return f(args)` whose frame is gone before `f` runs. For every analysis (the move checker, escape analysis, the verifier's call-site obligations, the `@ensures` a call assumes, refinement flows) it is that `return`; only lowering differs.

**Lowering.**

- **A call to the function itself** assigns the parameters (each argument is first captured in a temporary, so every argument reads the old values) and jumps back to the start of the function, before the `@requires` and refinement entry checks, so they run again exactly as on a call. Every C compiler builds it, at every optimisation level, and it runs in constant stack space.
- **A call to another function** needs both functions to have exactly the same parameter and return types (C's `musttail` requires it; anything else is an error naming both signatures). It is `FC_MUSTTAIL return f(args);`, where the runtime header defines `FC_MUSTTAIL` as `__attribute__((musttail))` when `__has_attribute(musttail)` (Clang 13 and later, GCC 15 and later). Those compilers either make the call a tail call or refuse to compile. When a program has such a call, its C starts with `#ifndef FC_MUSTTAIL` / `#error "fastC: `become` to another function needs a C compiler with __attribute__((musttail)) (Clang 13 or later, GCC 15 or later)"`, so on MSVC and older GCC the build stops with that message instead of silently making an ordinary call. In a `void` function the C is `return f(args);` of a void call, which `-Wpedantic` warns about; the generated C silences that one warning around the statement.

**What `become` refuses**, each with its own error and hint:

| Refused | Why |
|---|---|
| `become e;` where `e` is not a call by name, or names a function pointer | nothing to make a tail call of |
| a call to an `extern` C function, a generic function, or from a generic function | no fastC contract, or no single C signature |
| a call to another function with different parameter or return types | `musttail` needs one signature |
| a pending `defer` | it would run after the callee returns, in a frame that no longer exists |
| `addr` / `addrm` in an argument | the address of something in a frame that no longer exists |
| a local in an argument whose type may hold a pointer (a reference, slice, raw pointer, struct, array, `if let` payload) | it may point into the frame; scalars, `opt` / `res` of scalars, parameters and constants are fine |
| a function that takes an array by value | C passes it as a pointer to the caller's copy |
| `become` inside a `defer` block | a deferred block can't end the function |

**`@ensures` and `become`.** A `return` checks the function's `@ensures` before it leaves. At a `become` that check would have to run after the callee returns, in a frame the tail call has given up, so it can't run at all. A function that contains a `become` therefore must have every `@ensures` proven, at every level that checks contracts (V1 and above); otherwise the build fails with an error naming the clause and why it isn't proven. The proof is the ordinary one: at the `become`, the verifier assumes the callee's `@ensures` (bound to the arguments) and proves the caller's, exactly as for `return f(args)`. Proving every frame's clause from the next frame's, and checking or proving the last frame's at its real `return`, covers every frame by induction. A clause that holds only of the last frame (`@ensures(result == acc)` for an accumulator) is not proven and is refused, never left unchecked.

**Why `become` and not `@tail return f(x);`.** An annotation is something a reader (and an agent) learns to skim; a tail call changes what the program may do with its frame, and the restrictions above (no `defer`, no addresses, one signature) are errors about the statement itself. `become` is the spelling Rust reserved for the same feature (RFC 3407), it is one word, and it can't be mistaken for an optional hint. It is a new keyword, so it lands now, before the 2.0 grammar freeze (#244, #326). A computed-goto lowering of `switch` (also asked for in #308 A.9) is a C compiler's optimisation, not a guarantee a fastC program can state; it is left out.

**Pancake.** The Pancake backend refuses `become` (and `mul_hi` and `bit_cast`, as it refuses other builtins) as outside its verified core, with the construct named.

## Verification and soundness

- `@export_checked` only keeps checks: nothing that was proven or checked before loses a check. A fault (`export-checked-entry-removed`) plants the #87 removal for these functions; `tests/library_boundaries.rs` and adversarial case 197 catch it.
- `mul_hi` and integer `bit_cast` are modelled with operations VIR already models exactly. A proof about them is a proof about the C helpers, whose three `u64` implementations are compared with each other and with Rust's 128-bit arithmetic on every installed compiler. Fault `vir-mul-hi-no-carry` drops the carry of the 64-bit product; the tests catch it. Adversarial case 198 tries to prove a `bit_cast` to a signed type non-negative.
- In the 2.1 preview, the build-time V3 suite proves the contracts and arithmetic safety of saturating addition, subtraction and 8- and 16-bit multiplication. `mul_sat_u32` and `mul_sat_u64` keep runtime checks. A caller's proof assumes the contracts only under the #87 rules. Adversarial case 199 assumes a saturating sum is exact.
- `become` is a `return` of the call for the verifier, so the callee's `@requires` at a `become` is a call-site obligation like any other (adversarial case 196), and its `@ensures` are assumed under the same rules. A self tail call's jump re-runs the entry checks a call runs. The `@ensures` rule above means no postcondition is ever left unchecked and unproven at a tail call; fault `tail-ensures-unchecked` disables it, and adversarial case 195 (an accumulator whose `@ensures` holds only of the last frame) catches it.
- Stack depth was already an assumption (THREAT_MODEL.md); `become` makes a tail-recursive loop independent of it, and nothing else changes.

## Fit with DIRECTION.md

- *Soundness over completeness*: `become` with an unprovable `@ensures` is refused rather than left unchecked, and a C compiler that can't guarantee a tail call refuses to build rather than silently making an ordinary call.
- *Honesty in claims*: `@export_checked` puts the boundary guarantee in the signature and the header, where the host's authors read it.
- *Readable signatures*: `mul_hi`, `bit_cast` and the saturating functions replace hand-written bit manipulation whose meaning a reviewer has to reconstruct.
- *Portable C*: every feature builds on GCC, Clang and MSVC, except a tail call to another function, which is refused with a clear message where it can't be guaranteed.

## Compatibility

Additive, for 1.6. `become`, `bit_cast` and `mul_hi` become keywords, so a program that uses one as a name must rename it; none in the repository, its packages or the documentation does. `bit_cast` is also a keyword of RFC 0020. The new prelude functions are inside `mod math` and only visible through `math::` or `use`.

## Cost

About 1,500 lines: the parser, type checker, a tail-call pass, VIR lowering of the two builtins, C lowering and runtime helpers, `fmt`, LSP, tests and documentation. Twenty prelude functions. No change to VIR, the SMT encoding or the formal semantics. A 64-bit `mul_hi` in a proof is four 64-bit multiplications for the solver, which is no harder than one 128-bit one.

## Alternatives

- **`@export_checked` as the default for `pub` functions in a library build**: see above; it changes existing C and removes an optimisation for calls inside a library, for a guarantee header-emitting builds already give.
- **A lint that exported functions be total** (#308 A.1's alternative): useful, but it rules out every library function with a precondition, which is most of them.
- **`u128` / `i128`**: see above.
- **Saturating operators (`+|`, `-|`)**: new syntax for what three functions do, and an agent reading `+|` has to look it up.
- **`@tail return f(x);`**, **a computed-goto `switch`**: see above.
- **Lower every tail call through a trampoline** so it works on every compiler: it changes the calling convention of every function that can be tail-called, and a host calling such a function from C would see it. `musttail` keeps the C ABI.

## Unresolved questions

- An `@export_checked` function aborts the process on a violated precondition. A host may prefer an error return (`@export_checked(on_violation = -1)`); that needs a rule for every return type and is left for later.
- Whether `become` to another function should be accepted on MSVC through a lowering of mutually tail-calling functions into one function with a `switch` (the functions must then be in one module).
- Signed `mul_sat`, and `mul_hi` for signed operands.
