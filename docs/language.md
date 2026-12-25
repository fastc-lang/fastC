# Language

This document defines the intended surface language. It is not a formal grammar, but it is the normative description of the syntax and type system.

> **Status:** this is the original design description, and parts of it were never implemented. The reserved words `own`, `unwrap`, `unwrap_err`, `to_raw`, `to_rawm` and the `from_raw*` family have no expression syntax and are reserved; since 1.4 using one is a parse error that names the alternative ([#174](https://github.com/fastc-lang/fastC/issues/174)): use `if let some(x) = o`, `if let ok(v) = r` and `cast` instead. The language guide at [docs.fastc-lang.com](https://docs.fastc-lang.com/language/) and the [grammar](https://docs.fastc-lang.com/reference/grammar/) describe what the compiler accepts, and their examples are compiled in CI.

## Lexical Rules

- No C preprocessor in FastC source.
- Blocks always use braces.
- Declarations are limited to `let`, `const`, `fn`, `struct`, `enum`, and `opaque`.
- There are no C declarator puzzles or implicit pointer syntax.

## Top‑Level Items

- Function definitions: `fn name(params) -> Type { ... }` or `unsafe fn name(...) -> Type { ... }`
- Type definitions: `struct`, `enum`
- Constants: `const NAME: Type = expr;`
- Opaque types for FFI: `opaque Name;`
- Extern blocks: `extern "C" { ... }` containing function prototypes and type declarations only (no bodies)

## Functions

- Functions always declare an explicit return type, including `-> void`.

## Constants

- `const` initializers must be compile‑time literals or compositions of literals using unary/binary operators (with required parentheses) and `cast`.
- `const` may reference other `const` values.
- `const` does not permit function calls or address‑taking.
- `cstr("...")` and `bytes("...")` are allowed in `const` initializers.
- The initializer must have the declared type. Bare integer and float
  literals adapt to any integer / float type, provided the value fits
  (`const MASK: u8 = 255;` is fine, `const B: u8 = 300;` is an error).
- `const` values can be used in expressions, `switch` case labels and
  `arr(T, N)` sizes, from the declaring module and the modules nested in
  it.
- Since 1.4, fastC evaluates an integer or `bool`
  initializer itself, with the rules of *Numeric Semantics* at the
  declared type's width, and the C gets the value. An initializer that
  would trap in a function body (signed overflow, a division by zero,
  `MIN / -1`, a shift count outside the width, a signed `<<` that
  doesn't fit) is a compile-time error: `const X: i32 = 1 << 31;` is
  rejected, `const Y: u64 = 1 << 40;` is `1099511627776`. A `usize` /
  `isize` constant must be valid with 32- and with 64-bit `usize`.

## Opaque Types

- `opaque Name;` declares an incomplete type for FFI.
- Opaque types may only be used behind pointers.

## Statements

- `let name: Type = expr;`
- `lhs = expr;` (assignment is a statement, not an expression; the `for` update clause also accepts assignment syntax)
- `if (cond) { ... } else { ... }`
- `while (cond) { ... }`
- `for (init; cond; step) { ... }`
- `switch (expr) { case ... }`
- `break;`, `continue;`, `return expr;`
- `defer { ... }` (see Defer Semantics below)
- Expression statements are limited to function calls or `discard(expr)`.
- `discard(expr);` evaluates an expression and discards the value explicitly.
- `unsafe { ... }` introduces an unsafe block.

## Expressions

- Arithmetic, comparison, and bitwise operators
- Function calls
- Struct literals
- Field access with `.`
- Explicit `addr(x)` and `deref(p)`
- Indexing via `at(slice_or_array, i)`; a slice's length is `s.len`
- Only one binary operator is allowed per expression level. Combine operators only with parentheses.
- No ternary operator
- No implicit casts
- No assignment expressions

## String Literals

- String literals are only allowed inside `cstr("...")` and `bytes("...")` expressions, and in `extern "C"` declarations.
- `cstr("...")` yields a NUL‑terminated static C string (`raw(u8)`). The pointer is non‑null but typed as `raw` for C compatibility.
- `bytes("...")` yields a static byte slice (`slice(u8)`) without NUL terminator.
  Each literal has its own writable static buffer (since 1.4; before, a
  store through it wrote to a C string literal, which crashed), so a
  store through the slice persists for the rest of the run.
- Both forms are compile‑time constants with static storage.

## Operator Type Rules

- Binary operators require operands of the same type after explicit casts.
- Comparisons are defined only between equal types.
- There are no implicit numeric promotions: `u8` / `u16` / `i8` / `i16`
  arithmetic is at its own width, not C's `int` (see *Numeric Semantics*).
- Binary operators evaluate left operand before right operand.
- `&&` and `||` short‑circuit left‑to‑right.

## Condition Expressions

- Conditions in `if`, `while`, and `for` must be `bool`.
- There is no implicit integer‑to‑bool conversion.

## For Loops

- `init` and `step` are limited to `let`, assignment, or function call forms.

## Defer Semantics

- `defer { ... }` schedules a block to execute when the enclosing scope exits.
- Deferred blocks run in LIFO (last‑in, first‑out) order.
- Defers execute on all scope exits: normal completion, `return`, `break`, and `continue`.
- Defers execute before `return` values are returned to the caller.
- On `panic` (trap), defers in the current function do NOT run. Cleanup is not guaranteed on abort.
- Defers cannot contain `return`, `break`, or `continue` that would exit the defer block's enclosing scope.

## Initialization

- All `let` declarations require an initializer.

## Switch

- `switch` is permitted only on integer and enum types.
- `case` labels must be `const` expressions of the same type as the `switch` expression.
- Cases do not fall through. A `case` with no statements is an error
  (since 1.6): write `case 2: {}` for one that does nothing.

## Array Sizes

- `arr(T, N)` requires `N` to be a `const` expression of type `usize`.

## Types

### Primitive Types

- Signed integers: `i8`, `i16`, `i32`, `i64`
- Unsigned integers: `u8`, `u16`, `u32`, `u64`
- Floating point: `f32`, `f64` (IEEE 754 binary32 / binary64; a division by
  zero traps), and `f32ieee`, `f64ieee` (the same values, with IEEE 754
  division: an infinity or a NaN instead of a trap; since 1.6, RFC 0020).
  See *Floating point* below.
- Boolean: `bool`
- Pointer-sized: `usize`, `isize`
- `void` (return type only, or behind a pointer: `raw(void)`). A
  variable, parameter, struct field or const of type `void` is a type
  error, as are `opt(void)`, `res(void, E)`, `res(T, void)`,
  `slice(void)` and `arr(void, N)`: none of them has a value to hold.

### References and Pointers

- `ref(T)`: non‑null, immutable reference
- `mref(T)`: non‑null, mutable reference with exclusive access. Since
  1.6 (#286, [RFC 0016](rfcs/0016-no-alias-mref.md)) the compiler
  enforces the exclusivity: while a call or a live local holds an `mref`
  to a place, no other `ref` / `mref` to that place or to anything inside
  it may exist (disjoint struct fields are separate places; `ref`s may be
  shared). `f(addr(v), addrm(v))` is an error. `unsafe` code is exempt
  and must keep the rule itself; raw pointers and slices are outside it.
- `raw(T)`: raw pointer, nullable, unsafe to dereference
- `rawm(T)`: mutable raw pointer, nullable, unsafe to dereference

### Ownership

- `own(T)`: reserved, not implemented (a parse error since 1.4)

### Aggregates

- `arr(T, N)`: fixed‑size array. Arrays are values: `let`, assignment
  and passing one as an argument copy it. C can't return an array, so a
  function can't return `arr(T, N)`, and an array can't be the payload
  of `opt`/`res` or a generic type argument; wrap it in a struct, or pass
  `ref(arr(T, N))` / `mref(arr(T, N))` and index with `at(deref(a), i)`.
- `slice(T)`: view over contiguous elements with a length. `s.len` is
  the length, a `usize` (since 1.4; also `p.len` through a
  `ref` / `mref` to a slice). It is read-only: `s.len = n` and
  `addrm(s.len)` are errors; assign a whole slice instead. A slice has no
  other field: read elements with `at(s, i)`, which traps unless
  `i < s.len`. A slice is a writable view: `at(s, i) = v;` stores into
  the memory it points to, in safe code, with the same bounds check, and
  C sees `T* data`, not `const T*`. The verifier models such stores (a
  store forgets what it knew about every slice that may overlap, see
  vir.md), and safe code gets slices only from `bytes("...")` (its own
  writable buffer), parameters and results, so a store never reaches
  memory that is read-only. A `const` slice and a `ref(slice(T))` fix the
  slice itself (its pointer and length), not its elements. A host that
  passes read-only memory as a slice must not call a function that
  stores into it. `s.len` works in contracts (`@requires(i < s.len)`), and
  the verifier uses it to prove index checks
  ([vir.md](vir.md#slices-155-since-14)).
- `struct` and `enum` types

### Function Types

- Function types are written as `fn(...) -> T` or `unsafe fn(...) -> T`.
- The return type may be `void`.

### Enums

- Enums are distinct types; conversions to and from integers require `cast`.

### Option and Result

- `opt(T)`: optional value, used for nullable semantics in safe code
- `res(T, E)`: result type for error handling
- `opt` and `res` are not permitted in `extern` function signatures.

#### Option Builtins

- `some(v)`: wraps a value `v` into `opt(T)`
- `none(T)`: creates an empty `opt(T)` (type must be specified)
- `is_some(o)`: returns `bool` indicating if `opt` contains a value
- `is_none(o)`: returns `bool` indicating if `opt` is empty
- `unwrap(o)`: extracts the value from `opt(T)`, traps if empty
- `unwrap_or(o, default)`: extracts the value or returns `default` if empty

#### Result Builtins

- `ok(v)`: wraps a success value into `res(T, E)`
- `err(e)`: wraps an error value into `res(T, E)`
- `is_ok(r)`: returns `bool` indicating success
- `is_err(r)`: returns `bool` indicating error
- `unwrap(r)`: extracts the success value, traps if error
- `unwrap_err(r)`: extracts the error value, traps if success
- `unwrap_or(r, default)`: extracts the success value or returns `default` if error

#### If‑Let Pattern

To safely extract values, use the `if let` pattern:

```
if let x = unwrap_checked(maybe_val) {
    // x is available here as T
} else {
    // maybe_val was none
}
```

The `unwrap_checked(o)` builtin is used only in `if let` conditions and performs a checked extraction.

## Conversions

- Explicit casts use `cast(T, expr)`.
- There are no implicit numeric widenings or narrowings.
- A float converted to an integer type is truncated toward zero; in safe
  code it traps when the truncated value doesn't fit the type, or is a
  NaN (since 1.6, RFC 0020; it was undefined behaviour in C before).
  Integer to float and float to float conversions round to nearest.
- `bit_cast(T, x)` reinterprets the bits of a float as the unsigned
  integer of its size, or back: `f64` / `f64ieee` and `u64`, `f32` /
  `f32ieee` and `u32` (since 1.6, RFC 0020).
- Conversions between `ref/mref` and `raw/rawm` are explicit via builtin helper functions:
  - `to_raw(r)`: converts `ref(T)` to `raw(T)`
  - `to_rawm(r)`: converts `mref(T)` to `rawm(T)`
  - `from_raw(p)`: converts `raw(T)` to `opt(ref(T))` (returns `none` if null)
  - `from_rawm(p)`: converts `rawm(T)` to `opt(mref(T))` (returns `none` if null)
  - `from_raw_unchecked(p)`: converts `raw(T)` to `ref(T)` in `unsafe` blocks (UB if null)
  - `from_rawm_unchecked(p)`: converts `rawm(T)` to `mref(T)` in `unsafe` blocks (UB if null)

## Attributes

- `@repr(C)` is allowed on `struct` and `enum` to force C layout rules.
- Enums default to `@repr(i32)` unless explicitly annotated.
- Valid enum reprs: `@repr(i8)`, `@repr(u8)`, `@repr(i16)`, `@repr(u16)`, `@repr(i32)`, `@repr(u32)`, `@repr(i64)`, `@repr(u64)`.

## Ownership and Borrowing

- `ref(T)` borrows immutably and can be aliased.
- `mref(T)` borrows mutably and is exclusive.
- Borrows are local and lexical, checked per function.

## Nullability

- `ref` and `mref` are non‑null by construction.
- `raw` and `rawm` are nullable and require `unsafe` to dereference.
- `opt(T)` provides a safe way to represent absence without raw pointers.

## Error Handling

- `res(T, E)` is the primary error type.
- No exceptions or unwinding.
- `panic` is implemented as an abort trap in the runtime.

## Unsafe

- Any dereference of `raw/rawm`, pointer arithmetic, or FFI call requires an `unsafe` block.
- Declaring `unsafe fn` marks a function as unsafe to call.
- Calls to an `unsafe fn` require an `unsafe` block, even if the function body is safe.

## Numeric Semantics

Every integer operation is at the width of its type, `i8` / `i16` /
`u8` / `u16` included. (C promotes narrow operands to `int`; the
generated C converts each narrow result straight back to its type, so
an intermediate result never exceeds its type, in a comparison or a
contract clause any more than in a stored value. Since 1.3, #149.)

- Integer overflow traps, signed and, since 1.6 (RFC 0033), unsigned: `+ -
  *` whose exact result doesn't fit the type (an unsigned one also below
  0: for `u8` `a = 200`, `b = 100`, `a + b` traps, and so does `b - a`),
  unary `-` (signed at the minimum, unsigned for anything but 0), and `/`
  and `%` of the signed minimum by -1 (`cast(i8, -128) / cast(i8, -1)`).
- Wrapping is explicit: `math::add_wrap_u8(a, b)` is 44 (and `sub_wrap`
  / `mul_wrap` for every integer type), and in a function marked
  `@overflow(wrap)` unsigned `+ - *` and `-x` wrap modulo 2^N. `~` and
  unsigned `<<` (the bits shifted out are dropped) never trap.
- Division and remainder by zero trap.
- Shift counts outside `[0, width)` trap, and so does a signed `<<` whose
  value (`x * 2^n`) doesn't fit the type. `>>` of a negative value is
  arithmetic (it shifts in the sign bit). The count has the value's type,
  and the width of `usize` is the target's (32 bits on wasm32).
- Bitwise `& | ^` never overflow.
- The same checks run inside `unsafe` blocks (#336), where no proof
  removes them; a wrapping narrow result wraps at its width.

### Floating point

Since 1.6 (RFC 0020), floats follow IEEE 754 and the verifier models
them bit-precisely.

- Every operation is IEEE 754 binary32 / binary64 arithmetic rounded to
  nearest, ties to even: `f32` arithmetic is done in `f32`, never in a
  wider type. Overflow gives an infinity, invalid operations (`inf -
  inf`, `0.0 * inf`) give a NaN; neither traps.
- `/` with a zero divisor (`0.0` or `-0.0`) traps for `f32` / `f64`, and
  gives an infinity or a NaN for `f32ieee` / `f64ieee`. That is the only
  difference between the two pairs of types. They don't mix: `x / y` with
  an `f64` and an `f64ieee` is a type error; `cast(f64ieee, x)` converts,
  and costs nothing.
- Comparisons are IEEE 754: a NaN is unequal and unordered to everything,
  itself included (`x == x` is false for a NaN, and `x != x` true), and
  `-0.0 == 0.0`.
- `-x` flips the sign bit, of a NaN too. `%` and the bitwise operators are
  not defined for floats.
- `is_nan(x)`, `is_finite(x)` and `signbit(x)` (each a `bool`) and
  `bit_cast(T, x)` work on every float type, in code and in contracts.
  `signbit` is true for `-0.0`, which `x < 0.0` is not.
- The sign and payload of a NaN that an operation makes depend on the
  machine (x86 makes `0.0 / 0.0` a negative NaN, AArch64 a positive one);
  fastC leaves them unspecified, and the verifier assumes any NaN.
- A float literal is an `f64`; in code it takes the float type its
  context expects (`let x: f32 = 0.1;`). In a contract it takes the type
  of an `f64ieee` operand, but not of an `f32` one (the C would compare in
  `double`): write `cast(f32, 0.1)`. A literal too large for `f64` is an
  error.

What the C compiler must do: IEEE 754 binary32 / binary64 with
`FLT_EVAL_METHOD == 0` (no x87 excess precision; on 32-bit x86, build with
`-msse2 -mfpmath=sse`), no fast-math (`-ffast-math`, `-Ofast`,
`-ffinite-math-only`, `/fp:fast`), and no contraction of `a * b + c` into
a fused multiply-add. The C of a program with floats checks the first two
with `#error` and turns contraction off with a pragma for gcc, clang and
MSVC; `fastc build` also passes `-ffp-contract=off` (gcc, clang, `zig
cc`) or `/fp:precise` (MSVC). gcc contracts by default in its GNU modes,
clang within an expression; MSVC doesn't since Visual Studio 2022. When
you compile the C yourself, keep those settings, and leave the
floating-point environment at its default (round to nearest, no
flush-to-zero).

## Generics

- Generic functions: `fn name[T](args) -> T { ... }` and `fn name[T, U](...)`.
- Generic structs: `struct Pair[A, B] { first: A, second: B }`.
- Multiple type parameters in brackets, comma-separated.
- Type-parameter bounds: `fn min[T: Ord](a: T, b: T) -> T { ... }`. Multiple bounds: `fn put[K: Hash + Eq, V](...) { ... }`.
- Type arguments are inferred at call sites by unifying parameter types against actual argument types. Explicit type-args at call sites are not supported in v1.
- Implementation: every generic is monomorphized — one specialized C function per unique combination of type arguments. The mangled name is `name_T1_T2_...`.

## Traits

- Trait declarations: `trait Foo { fn method(self: ref(Self), args) -> T; ... }`.
- Implementations: `impl Foo for ConcreteType { fn method(...) { ... } }`.
- Inherent impls (no trait): `impl ConcreteType { fn method(...) { ... } }`.
- Method calls: `value.method(args)` resolves to `ConcreteType_method(addr(value), args)`. Receivers are auto-addressed when they are value types.
- Built-in traits: `Eq`, `Ord`, `Copy`, `Drop`, `Hash`, `Clone`.
  - Primitive types implement `Eq` and `Copy` (and `Ord` for numerics, `Hash` for integers).
  - User types implement traits by writing an `impl` block.
- `Self` inside a trait/impl method refers to the implementing type.

## Closures

- Capture-free anonymous functions: `|x: T, y: U| -> R { body }`.
- Zero-argument form: `|| -> R { body }`.
- Parameter types and return type are mandatory in v1 (no inference).
- The compiler lifts each closure to a synthetic top-level function `__lambda_N` and rewrites the expression into a reference by name.
- Captures-by-value are deferred — v1 closures only see their parameters and top-level names.

## Capabilities (preview)

- Capability types (`CapFsRead`, `CapFsWrite`, `CapNetConnect`, etc.) are opaque struct values.
- Minted exclusively in `main` via `caps::init()`.
- Pass downward through call arguments: a function that uses an I/O syscall must declare a `ref(CapXxx)` parameter.
- v1 ships the shape; stage 1.4 adds the flow-analysis pass that enforces this at compile time.

## Standard Library Summary

The prelude (parsed into every compilation) ships:

- **Traits**: `Eq`, `Ord`, `Copy`, `Drop`, `Hash`, `Clone`.
- **Primitives**: `bool`, `i8`/`i16`/`i32`/`i64`, `u8`/`u16`/`u32`/`u64`, `f32`/`f64`, `f32ieee`/`f64ieee`, `usize`/`isize`.
- **Pointers**: `ref(T)`, `mref(T)`, `raw(T)`, `rawm(T)`.
- **Options/results**: `opt(T)`, `res(T, E)`.
- **Generic containers**: `Vec[T]` (growable array), `HashMap[K: Hash + Eq, V]` (open-addressing).
- **String**: `Str` (heap-allocated byte string, wraps `Vec[u8]`).
- **Modules**:
  - `math`: `min` / `max` / `clamp` / `abs_*` / `pow_i32` / `gcd_i32`.
  - `mem`: `alloc` / `resize` / `free_bytes`.
  - `io`: `println` / `put_char` / `print_int`.
  - `vec`: `new` / `with_capacity` / `push` / `pop` / `get` / `len` / `is_empty` / `clear` / `contains` / `find_index` / `swap` / `reverse` / `filter` / `map` / `reduce` / `sort` / `for_each` / `any` / `all` / `extend` / `concat` / `clone` / `min_of` / `max_of` / `release` / and more.
  - `str`: `make` / `from_cstr` / `push_byte` / `push_cstr` / `byte_at` / `byte_count` / `eq` / `find` / `contains_str` / `starts_with` / `ends_with` / `split` / `lines` / `concat_str` / `trim` / `trim_start` / `trim_end` / `to_upper` / `repeat` / `write_line` / `byte_search` / `dispose`.
  - `hashmap`: `new_map` / `with_cap_map` / `put` / `lookup` / `drop_key` / `has_key` / `count_map` / `empty_map` / `for_each_entry` / `clone_map` / `release_map`.
  - `caps`: `init`, plus capability types under preview.

Most stdlib names use suffixes (`_map`, `_str`, `_of`, `_i32`) because mono's `generic_fns` table is keyed by bare name; cross-module bare-name collisions force the disambiguation. Qualified-call resolution (`vec::len(...)` as call syntax) is a stage-1.5 cleanup that lets the suffixes drop.

## Status

This document tracks the state of the language as of stage 1.1 (standard library + closures). Stage 1.3 (annotations), 1.4 (capability enforcement), 1.5 (contracts), and beyond will extend this spec.
