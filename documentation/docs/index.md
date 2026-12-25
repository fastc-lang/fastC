# fastC

**A systems language for verifiable AI-generated software.**

*Specify once. Generate freely. Verify independently.*

fastC is a small C-like language that compiles to portable C11. It is designed for code that an AI agent writes and a human reviews. Capabilities are typed arguments, so a signature shows what a function may do. Contracts are compiler obligations, discharged statically where possible and checked at runtime otherwise. Builds run no code from dependencies.

!!! note "Verification arrives in 1.x"
    The 1.x minor releases add verification without breaking 1.x programs: `fastc prove` with counterexamples, bit-precise integer reasoning and verification levels (1.1), refinement types, loop invariants and `fastc mutate` (1.2), modular verification and proven-check removal (1.3), and spec files (since 1.4). 2.0 is planned to make proof the default for release builds. What each kind of proof establishes, and what it does not: [What proofs guarantee](language/what-proofs-guarantee.md). Progress: [milestones](https://github.com/fastc-lang/fastC/milestones).

## Key Features

- **Familiar Syntax** - If you know C, you already know most of FastC
- **Memory Safety** - In safe code: bounds and signed-overflow checks that abort instead of corrupting memory, references that can't be null or outlive their local, and no use after free of owned heap memory (since 1.5)
- **Small runtime** - Compiles to C11 plus a header-only runtime (`fastc_runtime.h`) over libc; no garbage collector
- **C Interop** - Call C through `extern` blocks, and expose fastC functions to C with a generated header
- **Modern Types** - Optionals, results, slices, and more

## Quick Example

```fastc
// hello.fc
fn main() -> i32 {
    io::println(cstr("Hello, FastC!"));
    return 0;
}
```

Compile and run:

```bash
fastc new hello
cd hello
fastc run
```

## Why FastC?

| Feature | C | FastC |
|---------|---|-------|
| Null pointer dereference | Undefined behavior | Safe references (`ref`, `mref`) can't be null; raw pointers need `unsafe` |
| Array bounds | Unchecked | Checked at runtime; removed when proven (since 1.3) |
| Integer overflow | Undefined (signed); unsigned wraps silently | Traps, signed and unsigned (since 1.6); wrapping is explicit (`math::add_wrap_u32`, `@overflow(wrap)`) |
| Optional values | Manual NULL checks | `opt(T)` with `if-let` |
| Error handling | Return codes | `res(T,E)` result types |

## Getting Started

1. [Install FastC](getting-started/installation.md) from source
2. Follow the [Quick Start Guide](getting-started/quickstart.md)
3. Explore the [Language Guide](language/index.md)

## Project Status

FastC is under active development. Current features:

- Primitives, structs, enums, generics, traits and closures
- Optional and result types for safe error handling
- Capabilities for I/O and `@requires` / `@ensures` contracts: proven with Z3 where possible (a proven `@ensures` holds on every return and its check is removed), checked at runtime otherwise
- Module system for multi-file projects
- C FFI through `extern` blocks, including variadic functions such as `printf` (since 1.4)
- CLI tools: compile, check, fmt, build, run, prove, mutate, review and more

## Links

- [GitHub Repository](https://github.com/fastc-lang/fastc)
- [Marketing site](https://fastc-lang.com/) — overview, comparisons, blog
- [Issue Tracker](https://github.com/fastc-lang/fastc/issues)

## License

FastC is open source software licensed under the MIT License.
