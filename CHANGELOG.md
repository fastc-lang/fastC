# Changelog

All notable changes to FastC will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.0] - 2026-12-XX

The first tagged release. The stable surface and the stability
commitment are in [docs/v1.0.md](docs/v1.0.md); what the guarantees mean,
and their known limits, are in [THREAT_MODEL.md](THREAT_MODEL.md).

### Language
- Functions, structs, enums with payloads, `impl` blocks, traits with
  default methods and generic bounds, and built-in `Eq`/`Ord`/`Copy`/
  `Drop`/`Hash`/`Clone`.
- Monomorphized generics, closures with literal captures, and modules
  (`mod` / `use`).
- Capability-typed I/O: `CapFsRead`, `CapNetConnect` and the others are
  minted only by `caps::init()` in `main`.
- `@requires` / `@ensures` contracts with three-tier discharge
  (syntactic, opt-in Z3 via `--prove`, runtime trap), and a
  `discharge.json` report.
- Annotations: `@mem`, `@panics`, `@purity`, `@complexity`, and
  module-level headers.
- Power-of-10 rules at three safety levels.

### Tooling
- `compile`, `check`, `build`, `run`, `new`, `init`, `fmt`, `fix`,
  `explain`, `context`, `diff`, `cert-report`, `bench`, `target`,
  `add`, `fetch`, `lock` and `mcp`.
- Structured JSON output for agents, including the error envelope for
  `compile` and `check --output-format json`.
- Cross-compilation to eight targets via `zig cc`.
- Vendor-first dependencies pinned by sha256; release binaries signed
  with cosign keyless and covered by SLSA L3 provenance.

### Standard library
- Prelude modules: `math`, `mem`, `io`, `log`, `json`, `toml`, `cli`,
  `http`, `time`, `env`, `fs`, `rand`, `caps`, `vec`, `hashmap`, `str`.
- The `fastc-core` package set, in preview at `v0.1.0`.

### Fixed before release
- **Soundness:** the Z3 tier proved contracts about unsigned
  arithmetic using unbounded-integer reasoning, although unsigned
  arithmetic wraps. Such obligations now keep their runtime check.
- Every fastC program failed to compile on Linux (glibc hid the POSIX
  declarations used by the runtime header under `-std=c11`).
- `fastc build` never ran contract discharge, and functions inside
  `mod` blocks were never discharged.
- `--no-prove` did not disable the syntactic tier as documented.
- Signed negation (`-x`) was not overflow-checked, so `-INT32_MIN` was
  undefined behaviour in the emitted C. It now traps, like signed
  `+`, `-` and `*`.
- The project build cache could serve one project's C to another with
  identical sources in a different directory (wrong `#line` paths), and
  cache files were written non-atomically, so parallel builds could read
  a truncated file. Keys now include the project location (outside
  `--reproducible`), and every cache write is atomic.
- Evaluation order and count in the emitted C. Runtime checks and
  temporaries hoisted out of an expression ran even where fastC would
  not evaluate it, causing spurious traps and stale values:
  - the right operand of `&&` / `||` was checked unconditionally, so
    `(y != 0) && ((x / y) > 1)` trapped when `y` was zero;
  - the checks and temporaries of a `while` condition (any `&&`/`||`,
    or a checked `+ - * / %`) ran once, before the loop, so later
    iterations tested a stale value or skipped the check;
  - `for` loops and `defer` blocks were silently dropped from the
    output. They are now lowered, including `continue` running the
    step and defers running on `return`, `break` and `continue`;
  - a call hoisted out of a later operand ran before an earlier
    argument or operand was read, and a call used as a divisor or as a
    slice index was evaluated twice.
- The build caches were keyed on the version string only, so a compiler
  rebuilt from source could be served C emitted by an older build. They
  now key on the compiler binary's identity too.
- CI had never passed. It now runs on Linux, macOS and Windows, with an
  MSRV job, cargo-deny and a committed `Cargo.lock`.
- Cleared all open security advisories (vite in the playground
  frontend; git2).
- **Data loss:** `fastc fmt` (and `fastc fix`, which runs it) deleted
  every function attribute: `@requires` / `@ensures` contracts,
  `@panics`, `@purity`, `@mem`, `@complexity`, `@noalloc`, `@nodiverg`,
  `@pure` and `@test`. It also dropped generic parameters, the trait of
  `impl Trait for Type`, `//!` module headers, `test { }` blocks, `pub`
  modifiers, doc comments on enums, consts, traits and impls, and every
  comment after the first item; it printed hex/binary/octal literals in
  decimal, and wrote output that no longer parsed for `void` functions,
  `if let` and whole-number float constants. The formatter now
  reproduces everything the parser accepts, keeping attribute order, and
  a round-trip test over every example and the prelude checks that
  formatting changes neither the AST, the code tokens nor the comments.

### Requirements
- Rust 1.89 or later to build the compiler. A C11 compiler to build
  output. Z3 is optional, for `--prove`.
- Generated C targets POSIX systems; Windows output is not supported
  yet.

## [0.1.0] - unreleased prototype

### Added
- Initial release
- Lexer with all FastC tokens
- Recursive-descent parser
- Name resolution
- Type checking with `unsafe` tracking
- C11 code emission
- Pointer types: `ref(T)`, `mref(T)`, `raw(T)`, `rawm(T)`
- Array types: `arr(T, N)`, `slice(T)`
- Optional type: `opt(T)` with `some`, `none`, `if let`
- Result type: `res(T, E)` with `ok`, `err`
- Struct and enum definitions
- `extern "C"` blocks for FFI
- `@repr(C)` attribute for C-compatible layout
- Header generation with `--emit-header`
- Short-circuit `&&` and `||` operators
- Division by zero runtime checks
- Guaranteed evaluation order

### Security
- Safe/unsafe boundary enforcement
- Bounds checking for array access in safe code

[Unreleased]: https://github.com/fastc-lang/fastc/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/fastc-lang/fastc/releases/tag/v0.1.0
