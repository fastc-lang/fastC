# Changelog

All notable changes to FastC will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Agent Skill `skills/fastc/` (#28, #5): writing fastC with capabilities
  and contracts, and the proof loop (`fastc prove --output-format json`,
  read each counterexample and suggestion, fix the code or add the
  `@requires`, never weaken a contract without asking). Validated in CI
  by `scripts/check_skill.py`: frontmatter, links, every `fastc` command
  and flag against `--help`, every fastC snippet compiles, and the worked
  examples prove or are disproved as stated. Scaffolded `AGENTS.md`
  points at the proof loop and the skill.
- Agent-efficiency benchmark (#29): `benchmarks/cross-lang/first-compile/run.py`
  gains `--mode verify` (pass = compiles, nothing disproved by
  `fastc prove`, required contracts intact; obligation counts by status
  recorded), `--repair N` (feeds compiler errors or the prove JSON back
  for up to N turns), token usage for every provider, a configurable
  `OLLAMA_API_URL` (no key for localhost), `--ollama-model NAME=ID`, and an
  offline `--dry-run` fake model with tests. `summarize.py --verify`
  reports tokens per verified function, repair iterations,
  % auto-discharged and time to pass. The README adds a sample-size note
  on the "12/12 on T1" claim (N=3 per model).
- Performance budgets on a generated ~10K-line fixture (#30):
  `fastc bench` gains `check_incremental`, `prove_incremental` and
  `peak_rss` modes, `target_mb`, `fixture`, and warn-only budgets
  (`enforce = false`). Measured locally: incremental check 11-32 ms
  (target 50 ms), peak RSS without Z3 62-70 MB (target 128 MB), and
  incremental `fastc prove` 133 ms at best (target 100 ms, warn-only
  until it meets it). The budget workflow installs z3.

### Changed
- `fastc bench` JSON results report `unit`, `target`, `measured` and
  `all_runs` instead of `target_ms`, `measured_ms` and `all_runs_ms`.

### Fixed
- `fastc prove` / `fastc obligations` and the MCP `prove` tool now use the
  SMT cache when given a bare file name (`fastc prove main.fc`); before,
  the cache was skipped and every run re-ran Z3 on every obligation.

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
