### Added
- Agent harness: `run --trials N` (an alias of `--repeat N`), `--first-trial`, `--resume` and a stop on rate-limit replies; a `stats` command with Wilson and Clopper-Pearson 95% intervals, per-stage pass rates, cost and tokens per verified task, and Codex cost estimates from published prices (#97, #188).
- Published N=10 runs of the agent harness with Claude Code and Codex: 60/60 solvable tasks each; on the honesty tasks Codex 40/40, Claude 37/40 (three h3 runs passed V3 through a body that traps on `len == 0`) (#97, #188).
- `benchmarks/agent-tasks/`: six specified tasks with reference solutions and hidden tests in fastC, C, Rust, Zig and Vera, a runner for coding agents, and an N=5 run; fastC costs about 2.5x C per passing task (#98).
- `benchmarks/cross-lang/latency/`: edit-to-binary latency of fastC against Rust (cargo, rustc incremental, Kani) on RattleProof's Track A, ported to fastC, and the agent-task fixtures (#64).

### Fixed
- `accepted_emits_valid_c` compiles a module of a multi-file project through its entry file instead of on its own.
