# Changelog

All notable changes to FastC will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Verification levels V0-V3 (#18). V0: contracts unchecked. V1: every
  contract checked at runtime; discharge reports but never removes a
  check. V2 (default): proven checks are removed, and the rest stay as
  runtime checks. V3: every `@ensures` and call-site obligation must be
  proven, or the build fails with one diagnostic per unproven obligation
  giving its ID, function, goal, status, and counterexample or suggested
  `@requires`.
- `[verification]` in `fastc.toml`: `default = "V2"`, `release = "V2"`,
  `allow_unknown = false`. V3 is opt-in (`release = "V3"`, `--level V3`,
  `@verify(V3)`); the `release` default will move to V3 once
  path-sensitive verification (#20) ships. Unknown keys and invalid levels are rejected.
- `--level V0..V3` on `fastc compile`, `fastc build` and `fastc prove`.
  `fastc prove --level V3` exits non-zero on anything unproven.
- `@verify(V3)` on a function raises that function's level only.
- `discharge.json` entries carry `level` and `runtime_check`.
- Function-level proof cache (#26) in `.fastc/cache/queries/discharge/`.
  An unchanged function reuses its obligation records (status, tier,
  counterexample, suggestion, level) without encoding or running Z3. The
  key covers the function's canonical source and contracts, its callees'
  signatures and contracts, the verification level, the solver setup and
  the compiler identity, so editing a function re-proves only it and the
  callers whose callee contracts changed. A warm `fastc prove` starts
  no Z3 process.
- Spec-weakening detection in `fastc diff` (#25). For functions in both
  versions it reports `ensures-weakened` (the new `@ensures` don't imply
  an old clause) and `requires-strengthened` (the old `@requires` don't
  imply a new clause). With Z3 the implications are checked bit-precisely
  and come with a counterexample; equivalent rewrites are not flagged.
  Without Z3, a removed or changed clause (including `<` loosened to `<=`)
  is flagged and marked `syntactic`. Findings appear in the markdown and
  JSON (`spec_weakened`) output and in the MCP `diff` tool, which also
  takes `format` and `deny_weakening`. `--deny-weakening` exits 1 on any
  finding, for CI and agent guardrails.

### Changed
- `fastc diff --format json` is printed by a JSON serializer: same
  fields, keys in alphabetical order.
- `fastc build` runs the Z3 tier at V2 and above whenever `z3` is on
  `PATH` (before, project builds never ran it). Without Z3, V2 prints a
  one-line warning and V3 fails with an "install z3" error. The build
  cache key now includes the level and whether Z3 is available.
- `fastc prove --function` matches call-site obligations of functions
  inside modules (it used to compare against the module name).
- `--strict` help text says it only concerns Power-of-10 rules.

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
