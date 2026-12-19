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
  `@verify(V3)`). Path-sensitive verification (#20) has shipped, so the
  `release` default can now move to V3; that is a separate change. Unknown
  keys and invalid levels are rejected.
- `--level V0..V3` on `fastc compile`, `fastc build` and `fastc prove`.
  `fastc prove --level V3` exits non-zero on anything unproven.
- `@verify(V3)` on a function raises that function's level only.
- `discharge.json` entries carry `level` and `runtime_check`.
- Contract clauses are typechecked (#19). A clause must be a `bool`
  condition over the parameters (and `result` in `@ensures`), with the
  body's typing rules, so `@requires(x + true)` and unknown names are
  compile errors. An integer literal takes the type of the operand it
  meets (`balance >= 0` for an `i64`) and must fit it (`n > -1` for an
  unsigned `n` is rejected, since C would compare against `UINT_MAX`).
- The typechecker returns a typed side table (`TypeChecker::take_types`),
  keyed by function and expression span, which verification uses.
- Verification IR (VIR, #20; `crates/fastc/src/vir/`, specified in
  `docs/vir.md`): a typed, loop-free IR built from the typed AST for
  verification only (the C backend is unchanged). Weakest-precondition VCs
  over `if`/`else`, `let`, assignments to locals, calls and multiple
  returns, so branch conditions are assumptions and every `return` must
  satisfy each `@ensures`. `abs` and `pick_larger` in
  `examples/ensures_demo.fc` are now proven; a false `@ensures` on a
  branchy body is disproved with a counterexample that is a real execution.
- Call-site obligations assume the enclosing branch conditions and
  assignments when VIR models the caller: `if (x > 0) { f(x); }` now
  passes V3 for `f` with `@requires(x > 0)`.
- Suggested `@requires` for disproved `@ensures` (#15) now cover branchy
  bodies, and are offered only when satisfiable with the existing
  `@requires`.
- Interval tier (#21) between the syntactic tier and Z3: an interval
  analysis over VIR, with branch narrowing and the same trap and
  undefined-behaviour rules. It needs no solver. Proofs report
  `"tier": "interval"`. `discharge.json` has a `"tiers"` count, and the
  `fastc prove` summary splits proofs by tier. On `examples/` it proves 1
  of the 3 obligations Z3 proves (`abs`).

### Changed
- Bodies VIR doesn't model (loops, `switch`, `unsafe` blocks, taking an
  address, ...) report why in the obligation's reason.
- `ContractObligation::body_result_expr` is replaced by `vc`, the VIR query
  (or why the clause could not be encoded).
- `fastc build` runs the Z3 tier at V2 and above whenever `z3` is on
  `PATH` (before, project builds never ran it). Without Z3, V2 prints a
  one-line warning and V3 fails with an "install z3" error. The build
  cache key now includes the level and whether Z3 is available.
- `fastc prove --function` matches call-site obligations of functions
  inside modules (it used to compare against the module name).
- `--strict` help text says it only concerns Power-of-10 rules.

### Fixed
- Soundness of the SMT tier (#20). Each of these could prove a clause that
  fails at runtime:
  - Signed negation was treated as trapping at the minimum value. fastC
    doesn't check it (C leaves it undefined), so it must now be proven not
    to happen.
  - `u8`/`u16` arithmetic was modelled as wrapping at 8/16 bits. C computes
    it in `int`, so it is no longer modelled.
  - Overflow facts on the right of `&&` / `||` were assumed even when that
    side is never evaluated.
  - An `@ensures` over a parameter assumed the entry `@requires`, even when
    the (unmodelled) body changes the parameter before `return`.
  - Call-site obligations in a caller that reassigns or shadows a parameter,
    or that sit in an `unsafe` block, assumed the parameter's entry value.
  - Integer literals in contracts were 64-bit in the solver but `i32` in the
    generated overflow checks.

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
