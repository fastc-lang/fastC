### Added
- `benchmarks/agent-tasks-hard`: eight tasks from the defect classes agents ship in C and Rust (overflow at boundaries, hostile-input parsers, signed division, wrapping counters, error-path cleanup, a capability restriction), with one prose spec, reference solutions in fastC, C and Rust, hidden seeded tests from a Python oracle under sanitizers and debug checks, planted-bug mutants, and a runner for Claude Code and Codex CLI that grades defects, V3 and cost per correct task. First results (N = 5): no defects in C or Rust, 1 in 80 fastC runs, every fastC program proven trap-free at V3; fastC costs 1.4x C (Claude Code) and 1.8x (Codex) per correct task (#281).

### Fixed
- The C for the literal `-2147483648` (an `i32` minimum) is `(-2147483647 - 1)`: MSVC types `2147483648` as `unsigned long`, so the plain literal warned (C4146) and failed under `/WX` (#281).
