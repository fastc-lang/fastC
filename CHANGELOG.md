# Changelog

All notable changes to FastC will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed
- An installed `fastc` (`cargo install`, or a release binary) can now
  build programs. The runtime header `fastc_runtime.h` is compiled into
  the binary; `fastc build` / `fastc run` write it to `build/` and
  `fastc compile -o FILE` writes it next to `FILE`
  (`--no-runtime-header` opts out, `FASTC_RUNTIME` still selects a
  custom runtime). Before, `fastc run` and the README quick start failed
  with `fastc_runtime.h: No such file or directory` outside a checkout.
- `fastc add` and `fastc fetch` of `https://` URLs failed with
  "there is no TLS stream available": git2 0.21 no longer enables
  `https` by default. The feature is now on.
- `fastc check` now runs the same policy passes as `fastc compile`
  (capability fabrication, `caps::init()` outside `main`, `@noalloc`,
  annotations, module headers, generics), so it no longer says
  "No errors found." for a file that then fails to compile.
- `fastc build` / `fastc run` show the full diagnostic (snippet, labels,
  hint) instead of a bare "Multiple errors occurred".
- `fastc run` exits with the program's exit code (128 + signal when it
  is killed by a signal) instead of always 0.
- A parse error in a module file (`mod foo;`) is shown against
  `src/foo.fc` with its line and column; before, it had no location.
- MCP server: notifications such as `notifications/initialized` are no
  longer answered with an error; `ping` is supported; `protocolVersion`
  is negotiated (2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05);
  `serverInfo` is `{"name": "fastc", "version": <crate version>}`; tool
  failures are results with `isError: true`; an unknown tool is
  `-32602`; `diff` on a missing file is an error instead of an empty
  diff; `context` honours `module`; `explain`, `context` and
  `caps_summary` include `mod foo;` modules.
- `fastc prove --function` accepts `account::withdraw` as well as the
  mangled `account__withdraw`.

### Changed
- Diagnostics: types are written as fastC types (`ref(CapFsRead)`, not
  `Ref(Named("CapFsRead"))`), every report names its file
  (`[src/main.fc:3:5]`), empty `help:` lines are gone, and
  `--output-format json` spans carry `line` and `column`.
- New hints for common first-program mistakes: a missing capability
  argument (with how to obtain one), implicit numeric conversion
  (`cast(i64, x)`), a bare string literal (`cstr("...")`), `let`
  without a type, `let mut`, C-style `int main()`, chained operators
  (and `fastc fix` now inserts the parentheses when that keeps C's
  meaning), and an undefined name that exists in a module
  (`use io::println;`). Arity errors name the callee and its signature
  and no longer cascade into type mismatches.
- A failed runtime contract prints
  `fastc: contract violated: PO-…: @ensures(result >= 0) in account::withdraw`
  (the same ID `fastc prove` reports) before aborting; other runtime
  traps print a one-line reason.
- `fastc new` prints `fastc run` as the next step, the scaffolded
  `main.fc` prints a greeting, the Makefile rebuilds when any module
  changes and links `-lm`, and the scaffolded `AGENTS.md` describes the
  check / obligations / prove loop, common syntax differences from C and
  the real MCP setup (`fastc mcp`, not a `fastc-mcp` binary).
- `fastc context` accepts a project directory and includes modules.
- `fastc --help` gives one-line summaries and a getting-started block.

### Documentation
- MCP client setup for Claude Code (`claude mcp add fastc -- fastc mcp`),
  Codex CLI, Gemini CLI, VS Code, Cursor and OpenCode, each marked with
  the version it was tested with or why it could not be verified
  (#3).
- Installation, quick start and runtime pages match what the commands
  do today, including prebuilt binaries and Z3.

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
- CI had never passed. It now runs on Linux, macOS and Windows, with an
  MSRV job, cargo-deny and a committed `Cargo.lock`.
- Cleared all open security advisories (vite in the playground
  frontend; git2).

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
