# FastC Examples

This directory contains example programs demonstrating FastC features and patterns.

## Showcase (`showcase/`)

| Directory | Story |
|-----------|-------|
| [`agent-bug/`](showcase/agent-bug/) | An agent-written packet parser with a `u32` wraparound bug: `fastc prove` finds the input, the C version overflows the heap on it, the fix is proven and builds at V3. `reproduce.sh` runs it end to end. |

## Collections

[`fixed_vec/`](fixed_vec/) shows how to store four integers inline, reject a
push at capacity and prove indexing and length bounds at V3.

## Spec files (`specs/`)

| Example | What it shows |
|---|---|
| [`frame/`](specs/frame/) | Since 1.4. One spec in `specs/frame.fcs` (with a refined type), two implementations bound with `@implements`, both proven at V3, and the `specs.lock` approval gate catching a weakened spec. |

## Sum types and `match` (since 1.6)

| Example | What it shows |
|---|---|
| [`sum_types.fc`](sum_types.fc) | Enum variants with payloads (structs, enums, `opt` / `res`, slices, an owning `Str`, a `Vec` of the enum itself), exhaustive `match`, `if let E_V(x) = e`, `is(e, E_V)`, matching through a reference, and releasing owning payloads by matching a value. |
| [`generic_enums.fc`](generic_enums.fc) | Generic enums (`enum Maybe[T]`, `enum Either[L, R]`), monomorphized per instantiation; constructors typed by their context or their values; a recursive `Tree[T]` through a `Vec`; an owning `Maybe[Str]`; a generic function over `Maybe[T]`; a V3-proven `@ensures(is(result, Maybe_Just))`; and `use jobs::{Outcome};` importing the enum's variants with it. |
| [`expr_interpreter.fc`](expr_interpreter.fc) | A lexer, a recursive-descent parser into an arena (`Vec[Node]` with index children) and an evaluator for a small expression language with `let`; tokens, nodes, operators and errors are sum types. Its arithmetic helpers, including a `match` over operators, are proven at V3. |
| [`selfhost-probe/lexer.fc`](selfhost-probe/lexer.fc) | A fastC lexer written in fastC (#233). `crates/fastc/tests/selfhost_probe.rs` checks that its token stream matches the compiler's Rust lexer on the prelude and several examples. |

## Tutorial Examples (`tutorials/`)

A progressive series for learning FastC basics:

| File | Topic | Concepts |
|------|-------|----------|
| `01_hello_world.fc` | Hello World | `fn main`, `return` |
| `02_variables.fc` | Variables | `let`, types, arithmetic |
| `03_functions.fc` | Functions | parameters, return types, recursion |
| `04_control_flow.fc` | Control Flow | `if/else`, `while`, `for`, `switch` |
| `05_arrays_slices.fc` | Arrays & Slices | `arr(T,N)`, `slice(T)`, `at()` |
| `06_pointers.fc` | Pointers | `ref`, `mref`, `raw`, `addr`, `deref` |
| `07_optionals.fc` | Optionals | `opt(T)`, `some`, `none`, `if-let` |
| `08_results.fc` | Results | `res(T,E)`, error handling patterns |
| `09_structs.fc` | Structs | `@repr(C)`, struct literals |
| `10_enums.fc` | Enums | variants, `switch`, exhaustive matching |

## Advanced Examples (`advanced/`)

Real-world patterns and techniques:

| File | Description |
|------|-------------|
| `algorithms.fc` | Common algorithms (search, GCD, power) |
| `bitflags.fc` | Bitwise operations for flags/permissions |
| `constants.fc` | Compile-time constants and utilities |
| `error_handling.fc` | Error handling patterns with `opt(T)` |
| `ffi_libc.fc` | FFI bindings to libc functions |
| `nng_echo.fc` | NNG networking library FFI example |
| `recursion.fc` | Recursive algorithms (factorial, fibonacci) |
| `state_machine.fc` | Enum-based state machine pattern |
| `type_patterns.fc` | Type safety patterns (newtypes, wrappers) |
| `unsafe_patterns.fc` | When and how to use `unsafe` blocks |

## Running Examples

```bash
# Type-check an example
cargo run --bin fastc -- check examples/tutorials/01_hello_world.fc

# Compile to C
cargo run --bin fastc -- compile examples/tutorials/01_hello_world.fc -o hello.c

# Compile the generated C and run
clang -std=c11 hello.c -o hello
./hello
```

## FFI Examples

The FFI examples (`ffi_libc.fc`, `nng_echo.fc`) require external libraries:

```bash
# Compile with libc (implicit on most systems)
clang -std=c11 output.c -o program

# Compile with nng library
clang -std=c11 output.c -o program -lnng
```

## Build Integration

See `examples/build-integration/` for integrating FastC with Make, CMake, and Meson.
