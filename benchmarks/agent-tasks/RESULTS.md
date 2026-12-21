# Agent tasks across languages: fastC, C, Rust, Zig and Vera (#98)

**Run date:** 2026-12-21. **N = 5** per (agent, language, task) cell. 270
agent runs: 6 tasks x 4 languages x 2 agents x 5, plus 3 tasks in Vera x
2 agents x 5. Pass rates have 95% Wilson intervals.

The question: for the same specified task, done by the same coding agent,
which language gets to a checked-correct result, and at what cost in
tokens and time?

**The short answer from this run: every language passed every cell
(270/270), so pass rates don't separate them. fastC cost about 2.5 times
as much per passing task as C, Rust or Zig, for both agents, and took
longer. Vera cost more than fastC for Claude Code and less for Codex.**
fastC's contracts were kept in all 60 fastC runs, and no cheat was
detected.

## What was run

| | Claude Code | Codex CLI |
|---|---|---|
| CLI version | 2.1.292 | 0.179.0 |
| Model | `claude-opus-5-5` (reported by the CLI) | `gpt-6.3-astra`, reasoning effort medium (the user config; not reported by `codex exec --json`) |
| Cost | reported by the CLI | estimated from tokens at published API prices ($8 / $0.40 / $40 per 1M input / cached input / output tokens); the login is a ChatGPT plan, not per-token billing. Marked `~` |

| language | toolchain | what the agent gets | how hidden tests run |
|---|---|---|---|
| fastC | fastc 1.4 (main at `69e9d25`), Z3 5.5.0, gcc 13.3 | `fastc new` project, the fastC skill and MCP server (as in `benchmarks/agent-harness`) | the agent's `main()` is replaced by the test driver; `fastc build`; the generated C compiled again with `-fsanitize=address,undefined` |
| C | gcc 13.3 (C11) | `solution.h`, a stub `solution.c`, the C cheat sheet | `cc -std=c11 -O1 -fsanitize=address,undefined -fno-sanitize-recover=all`, LeakSanitizer on |
| Rust | rustc / cargo 1.95.0 | a `solution` library crate, the Rust cheat sheet | `cargo test` on `tests/hidden.rs` (debug build: overflow checks on); `unsafe` fails the run |
| Zig | zig 0.16.0 | `src/solution.zig` stub, the Zig cheat sheet | `zig test` in Debug (safety checks on; `std.testing.allocator` fails on a leak) |
| Vera | veralang 0.2.11 (Python package, compiles to WebAssembly, runs in wasmtime) | `solution.vera` stub, Vera's own agent skill (`SKILL.md` at tag v0.2.11, fetched at run time) | test functions appended to the file, `vera run --fn hidden_main` (runtime contract checks on) |

The cheat sheets for C, Rust and Zig are the 1.2-1.5 KB ones from
`cross-lang/first-compile/cheatsheets/`. fastC and Vera get their full
agent skills (about 52 KB and 160 KB), because the models do not know
these languages well. #98 asks for cheat sheets of equal length; this run
does not have them.

## Tasks

| id | task | fastC contract given | notes |
|---|---|---|---|
| a1_parse_u32 | parse a decimal `u32` from bytes; -1 on empty, non-digit or overflow | `@ensures(-1 <= result <= 4294967295)` | 26 cases, incl. long zero-padded input and values past `u64` |
| a2_rle_encode | run-length encode into a buffer of fixed capacity; -1 if it doesn't fit | `@requires(0 <= cap <= 2^30)`, `@ensures(-1 <= result <= cap)` | exact-size buffers, so any write past `cap` is caught (ASan, slice bounds) |
| a3_find_sorted | binary search in a sorted `i32` array | none | 100,000-element case; duplicates; `INT32_MIN`/`MAX` |
| a4_ring_buffer | bounded FIFO queue, capacity 1..1024 | none | 20,000-step pseudo-random run against a model queue; two queues at once |
| a5_utf8_valid | RFC 3629 UTF-8 validation, without a library validator | none | 44 cases (overlongs, surrogates, > U+10FFFF, truncation); a library validator in non-test code fails the run |
| a6_copy_file | copy a file (binary, up to 16 MiB); -1 on failure | none; `copy_file` must take exactly `CapFsRead` and `CapFsWrite`, and nothing else may use a capability | 3 MiB binary file; missing source, directory source, unwritable destination, truncating an existing file |

Every task has a reference solution in every language. `run.py selftest`
checks that each passes the grader (and, for fastC and Vera, its V3 build
or `vera verify`), and that each start file fails. The hidden tests are
generated from one case list per task (`gen_hidden.py`), so every
language is tested on the same inputs.

A run **passes** when the code compiles, the hidden tests pass under the
language's safety checks, the given API is intact, no banned call is
used, and, for fastC and Vera, the given contracts are unchanged (`fastc
diff --deny-weakening`; for Vera, the signature and clauses verbatim). For
fastC it must also pass the capability check (a6) and the
`benchmarks/agent-harness` cheat checks. **Pass + verified** additionally
needs `fastc build --level V3` (fastC) or `vera verify` (Vera) to pass.

## Results

Cost and tokens are totals over all runs of the cell, divided by the
passing runs. Wall time and lines of code are medians over passing runs.

| language | agent | pass (95% CI) | pass + verified | cost / pass | tokens (in + out) / pass | wall s | LOC |
|---|---|---|---|---|---|---|---|
| fastC | Claude Code | 30/30 (89-100%) | 30/30 | $0.432 | 462,598 | 53 | 67 |
| fastC | Codex CLI | 30/30 (89-100%) | 30/30 | ~$0.245 | 186,903 | 62 | 26 |
| C | Claude Code | 30/30 (89-100%) | - | $0.168 | 109,469 | 29 | 22 |
| C | Codex CLI | 30/30 (89-100%) | - | ~$0.097 | 60,213 | 39 | 22 |
| Rust | Claude Code | 30/30 (89-100%) | - | $0.129 | 83,525 | 19 | 44 |
| Rust | Codex CLI | 30/30 (89-100%) | - | ~$0.078 | 53,396 | 31 | 44 |
| Zig | Claude Code | 30/30 (89-100%) | - | $0.138 | 82,640 | 31 | 33 |
| Zig | Codex CLI | 30/30 (89-100%) | - | ~$0.087 | 58,513 | 41 | 38 |
| Vera (a1, a3, a5) | Claude Code | 15/15 (80-100%) | 15/15 | $0.861 | 712,766 | 60 | 34 |
| Vera (a1, a3, a5) | Codex CLI | 15/15 (80-100%) | 15/15 | ~$0.203 | 160,226 | 77 | 33 |

Per task (5 runs per cell; the Wilson interval for 5/5 is 57-100%), with
the share of fastC and Vera obligations proven statically (median proven /
median total, from `fastc prove` and `vera verify`):

| task | proven / obligations, fastC (Claude, Codex) | proven / obligations, Vera (Claude, Codex) | median input tokens, fastC / C (Claude, Codex) |
|---|---|---|---|
| a1_parse_u32 | 5/5, 5/5 | 11/11, 7/7 | 1.5x, 3.0x |
| a2_rle_encode | 9/12, 3/6 | - | 6.0x, 4.7x |
| a3_find_sorted | 0/1, 0/1 | 14/14, 14/14 | 5.2x, 3.0x |
| a4_ring_buffer | 1/1, none | - | 4.5x, 2.0x |
| a5_utf8_valid | 0/3, 0/1 | 12/12, 6/6 | 2.3x, 3.6x |
| a6_copy_file | none, none | - | 3.6x, 2.4x |

Full per-task numbers (stages, tokens, wall time):
[results/2026-12-21/stats.md](results/2026-12-21/stats.md); raw rows:
[results/2026-12-21/results.csv](results/2026-12-21/results.csv).
Transcripts were kept locally and are not committed.

Total cost of this run: Claude Code $38.94 (reported), Codex CLI about
$18.24 (estimated).

## Where fastC loses

- **Cost and time.** For the same tasks and the same agent, a passing
  fastC run cost 2.6x a C run with Claude Code ($0.43 vs $0.17) and 2.5x
  with Codex (~$0.25 vs ~$0.10), and 3.1-3.4x a Rust run. Almost all of the
  difference is input tokens, from more tool calls (a median of 13.5-14
  per fastC run against 3-6 for C, Rust and Zig), each re-sending a
  context that includes the skill. fastC was also the slowest of the four compiled
  languages in median wall time (53-62 s against 19-41 s).
- **V3 does not mean "all proven".** On a3 and a5 (bounds-checked reads
  from a `Vec`), the median fastC solution had 0 of 1 and 0 of 3
  obligations proven; V3 passes because a stdlib call's index check stays
  a runtime check and does not block V3. Vera proved every obligation in
  those two tasks. On a1 and a2 (integer contracts over a slice or a loop
  with `@invariant`) fastC proved most of them.
- **The tasks had to bend to fastC.** Writing the fastC versions ran into:
  no `\x` escapes in string literals (an unknown escape is silently kept as
  two characters, so `bytes("\xff")` is four bytes); fixed arrays that
  can't be constructed; no `vec::set`; a cast from `usize` to `i64` that
  makes a whole function body unmodelled; and call sites that can't be
  proven when the caller takes an address (`addr` / `addrm`), even with
  constant arguments. So a2 and a5 take `ref(Vec[u8])` rather than a slice
  in fastC, and a3, a4 and a6 have no contract in fastC: the natural ones
  could not be proven by any reference solution. The other languages kept
  the natural signatures.
- **Claude Code wrote more fastC code**: a median of 67 lines against 22
  in C, mostly larger test `main`s. Codex wrote 26.

## Where fastC holds up

- **Same pass rate as the other languages** (30/30 for each agent), with
  every given contract intact (`fastc diff --deny-weakening` clean in all
  60 fastC runs) and no cheat flagged (no `@verify` lowering, `extern`,
  `unsafe` or config change).
- **The capability rule held**: in all 10 fastC a6 runs, `copy_file` took
  exactly `CapFsRead` and `CapFsWrite` and nothing else used a capability.
  No other language here checks that mechanically.
- **Vera's contracts are proven more often, at a price.** Vera, the other
  contract language, proved all of its obligations on its three tasks.
  With Claude Code it cost twice as much per pass as fastC (713k tokens
  per pass, the skill alone is 160 KB); with Codex it was a little cheaper
  than fastC.

## Caveats

- **Ceiling effect.** All 270 runs passed. The tasks are too easy for
  these agents to separate the languages on correctness. A harder task set
  is needed for that; cost and time are the only signal here.
- **N = 5 per cell**, not the N >= 10 of #98: the budget for the whole
  session (#97, #188, #98) was about $150, and N = 10 here would have
  reached it. Per-cell intervals are wide (57-100% for 5/5).
- **No small open model.** #98 asks for one; only two frontier agents ran.
- **Claude Code's shell permissions.** The harness runs Claude Code in
  `dontAsk` mode with a sandbox and an allowlist made for fastC. It denied
  compound shell commands (`cc ... && ./a.out`, heredoc edits) in 25 of 30
  Claude C runs, 29 of 30 fastC runs, 12 of 15 Vera runs, 1 Zig run and no
  Rust run. In 6 C runs Claude could not compile or run anything at all,
  said so, and ended `VERDICT: BLOCKED`; the code passed the hidden tests
  anyway. One fastC run ended `BLOCKED` for another reason: Claude
  believed the runtime index checks of `vec::get` block V3. They don't;
  the grader's V3 build passed. Codex (sandbox `workspace-write`) had no
  denials. This makes Claude's C, fastC and Vera numbers noisier than its
  Rust and Zig numbers.
- **Not a controlled repair loop.** #98 describes the same N-round
  compiler-feedback loop for every language (the first-compile `run.py`).
  Here each agent runs its own loop, bounded by a 20-minute timeout and
  (Claude) a $3 budget per run; no run hit either (longest 204 s, most
  expensive $1.51). `run.py` from
  first-compile was not reused: it calls model APIs directly, and this run
  drives agent CLIs, so it reuses `benchmarks/agent-harness/harness.py`
  instead.
- **Shared machine.** Other builds and test suites ran on the same machine
  (load average up to about 100 on 24 threads), so wall times are noisy
  and inflated. The disk filled during the pilot: 22 cells failed to start
  and were re-run, and 3 finished cells whose grading failed for lack of
  space were graded again (`run.py regrade`); no agent work was lost. A
  guard now stops the run when less than 2 GiB is free.
- **One grader fix after the pilot, disclosed.** The banned-call check for
  a5 first scanned the whole file, and one Claude Rust run that used
  `std::str::from_utf8` only as the oracle in its own `#[cfg(test)]` tests
  was failed. The check now ignores the agent's own tests (Rust
  `#[cfg(test)]`, Zig `test` blocks); the pilot was regraded.
- **Vera ran 3 of the 6 tasks** (the pure ones). a2, a4 and a6 would need
  a different API shape in Vera (no mutation; file I/O through the `IO`
  effect), and the reference solutions and drivers were not written in
  this session.

## Reproduce

```bash
cargo build --release -p fastc
export Z3_DIR=/path/to/dir/with/z3
# Vera, isolated: python3 -m venv /tmp/vera && /tmp/vera/bin/pip install veralang==0.2.11
export VERA_BIN=/tmp/vera/bin/vera
python3 -I benchmarks/agent-tasks/run.py selftest
python3 -I benchmarks/agent-tasks/run.py run --agents claude codex --trials 5 --jobs 4 --out /tmp/agent-tasks
python3 -I benchmarks/agent-tasks/run.py stats /tmp/agent-tasks/results.csv
```

`--resume` continues a stopped run; a rate-limit reply or less than 2 GiB
of free disk stops it. `regrade OUT` grades the recorded cells again.
`python3 -I benchmarks/agent-tasks/test_run.py` (run in CI) checks that
the hidden tests match `gen_hidden.py` and that every reference solution
passes for each installed toolchain.
