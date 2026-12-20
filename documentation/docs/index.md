# fastC

**A systems language for verifiable AI-generated software.**

*Specify once. Generate freely. Verify independently.*

fastC is a small C-like language that compiles to portable C11. It is designed for code that an AI agent writes and a human reviews. Capabilities are typed arguments, so a signature shows what a function may do. Contracts are compiler obligations, discharged statically where possible and checked at runtime otherwise. Builds run no code from dependencies.

!!! note "Verification is arriving in 1.x"
    The 1.x minor releases centre the language on verification, additively: `fastc prove --json` with counterexamples, bit-precise integer reasoning, verification levels, refinement types and separate spec files. None of this ships in 1.0; 2.0 then makes proof the default for release builds. Progress: [milestones](https://github.com/fastc-lang/fastC/milestones).

## Key Features

- **Familiar Syntax** - If you know C, you already know most of FastC
- **Memory Safety** - Bounds checking, null safety, and overflow detection
- **Zero Runtime** - Compiles to standard C11 with no runtime dependencies
- **C Interop** - Seamless FFI with existing C libraries
- **Modern Types** - Optionals, results, slices, and more

## Quick Example

```fastc
// hello.fc
fn main() -> i32 {
    let message: slice(u8) = c"Hello, FastC!";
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
| Null pointer dereference | Undefined behavior | Compile-time prevention |
| Array bounds | Unchecked | Runtime checked (safe mode) |
| Integer overflow | Undefined (signed) | Runtime checked (safe mode) |
| Optional values | Manual NULL checks | `opt(T)` with `if-let` |
| Error handling | Return codes | `res(T,E)` result types |

## Getting Started

1. [Install FastC](getting-started/installation.md) from source
2. Follow the [Quick Start Guide](getting-started/quickstart.md)
3. Explore the [Language Guide](language/index.md)

## Project Status

FastC is under active development. Current features:

- Complete type system with primitives, structs, enums
- Optional and result types for safe error handling
- Module system for multi-file projects
- Full C FFI support
- CLI tools: compile, check, format, build, run

## Links

- [GitHub Repository](https://github.com/fastc-lang/fastc)
- [Marketing site](https://fastc-lang.com/) — overview, comparisons, blog
- [Issue Tracker](https://github.com/fastc-lang/fastc/issues)

## License

FastC is open source software licensed under the MIT License.
