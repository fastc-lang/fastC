# Why fastC costs agents more, and what 1.6 changes

PR #242's paid benchmarks found that a passing fastC task cost Claude
Code $0.43 against $0.17 for C and $0.13 for Rust, and Codex about $0.24
against $0.10 and $0.08, with the same pass rates. This note breaks that
cost down from the transcripts of those runs, lists what changed in the
compiler, the skill and `fastc new` as a result, and measures the change
on a small rerun.

## Data and method

- **Transcripts:** the PR #242 paid runs, kept locally and not committed
  (they contain local paths): the #98 cross-language set ("x-run": 6
  tasks, fastC / C / Rust / Zig / Vera, Claude Code 2.1.292 and Codex CLI
  0.179.0, N = 5, 270 runs) and the #97 harness set ("t-run": t1-t6,
  N = 10, 120 runs). All runs used fastc 1.4.
- **Tool:** [`analyze.py`](analyze.py) reads `<out>/runs/*/transcript.jsonl`
  and prints every table below (counts only, no paths):
  `python3 -I benchmarks/agent-guidance/analyze.py OUT_DIR ...`.
- **Cost split:** Claude Code reports a cost per run but not its prices; a
  least-squares fit over the 235 Claude runs gives $4 / $8 / $0.20 / $20
  per million input / cache-write / cache-read / output tokens, used only
  to split each run's reported cost. Codex costs are estimates at the
  prices PR #242 used ($8 / $0.40 / $40 per million uncached input /
  cached input / output); the login is a ChatGPT plan, not per-token
  billing.
- **Tokens per byte:** on Claude Code, loading the old 27.7 KB skill wrote
  a median 11,050 tokens to the cache (26 loads, 10,687-11,326): 2.33
  bytes per token. Byte counts below are converted at that ratio.

## Where the tokens go

Means per run. "API calls" are model requests (Claude only; Codex reports
one aggregate).

| set | agent | lang | runs | cost / run | API calls | tool calls | context of 1st call | skill loaded | cache write | cache read | output |
|---|---|---|---|---|---|---|---|---|---|---|---|
| x-run | Claude | fastC | 30 | $0.432 | 11.7 | 13.4 | 24,472 | 26/30 | 31,554 | 426,306 | 4,716 |
| x-run | Claude | C | 30 | $0.168 | 4.8 | 5.1 | 20,677 | - | 11,697 | 95,006 | 2,756 |
| x-run | Claude | Rust | 30 | $0.129 | 3.8 | 3.7 | 20,637 | - | 10,337 | 71,574 | 1,606 |
| t-run | Claude | fastC | 60 | $0.168 | 4.2 | 4.2 | 24,199 | 0/60 | 15,445 | 93,996 | 1,271 |

| set | agent | lang | runs | cost / run | tool calls | skill read | uncached input | cached input | output |
|---|---|---|---|---|---|---|---|---|---|
| x-run | Codex | fastC | 30 | ~$0.244 | 7.4 | 30/30 | 15,344 | 170,215 | 1,330 |
| x-run | Codex | C | 30 | ~$0.097 | 3.4 | - | 4,602 | 54,642 | 958 |
| t-run | Codex | fastC | 60 | ~$0.178 | 3.9 | 60/60 | 14,179 | 96,155 | 642 |

**Claude Code, fastC against C on the same six tasks:** the $0.264 gap is
+19.9k cache-write tokens ($0.159, 60% of the gap), +331k cache-read
tokens ($0.066, 25%) and +2.0k output tokens ($0.039, 15%). Cache writes
are everything new that enters the context (the skill, tool results,
edits); cache reads are the whole context re-read on each of the 11.7
model calls instead of 4.8. fastC is expensive because it takes more
turns and puts more text into the context, not because the answers are
longer.

**Codex, fastC against C:** the ~$0.147 gap is mostly uncached input
(+10.7k tokens, ~$0.086): Codex `cat`s the 27 KB `SKILL.md` in every run
and loads the 7.6 KB `AGENTS.md` that `fastc new` wrote.

### 1. Fixed context: the skill, AGENTS.md and the MCP tools

- **The skill** was 27.7 KB, ~11,050 tokens per load. On a Claude x-run
  that is ~$0.088 to write it to the cache plus ~$0.02 to re-read it on
  later calls: ~$0.11, a quarter of a fastC run. Codex read it in every
  run. Claude loaded it in 26/30 x-runs, 0/60 t-runs and 1/6 runs of the
  earlier 2026-12-20 run, where the one load (t4) doubled the run's cost
  ($0.31 against $0.12-0.18 for the other five).
- **AGENTS.md** from `fastc new` was 7.6 KB and partly out of date (it
  said every `let` needs a type). Codex loads it on its own; Claude Code
  never reads it (it reads `CLAUDE.md`, which `fastc new` did not write).
- **The fastc MCP server's tool schemas** add ~3.8k tokens to the first
  call of every Claude fastC run (24.5k against 20.7k for C), for tools
  Claude called in 5/30 x-runs and Codex in none.

### 2. Verification as many separate commands

Per fastC x-run, agents ran 10.9 (Claude) and 9.8 (Codex) check / prove /
build / test / sanitizer sub-commands, packed into about 3 compound shell
calls such as `fastc check src/main.fc && fastc test; fastc prove --level
V3 2>&1 | tail -20; fastc build --level V3 2>&1 | tail -5; fastc run`.
The hidden tests compile the generated C with ASan and UBSan, and nothing
in fastc did that, so agents compiled `build/main.c` by hand (`cc
-fsanitize=... build/main.c -o $TMPDIR/m && $TMPDIR/m`), often with a
heredoc test driver. C and Rust runs needed 1-2 test commands.

Tool calls by kind, Claude Code x-run (mean per run; bytes returned):

| lang | skill | docs | check | prove | build | test / run | sanitizer | edit | explore |
|---|---|---|---|---|---|---|---|---|---|
| fastC | 1.5 (0.7k) | 1.5 (3.6k) | 0.4 | 0.9 (1.0k) | 0.5 | 3.2 (2.6k) | 0.2 | 3.5 (1.6k) | 1.4 (1.0k) |
| C | - | - | - | - | - | 1.1 (0.4k) | 0.2 | 2.8 (0.8k) | 1.1 (0.8k) |

### 3. Permission denials (Claude Code)

The harness runs Claude Code in `dontAsk` mode with a project allowlist
(`Bash(fastc *)`, `Bash(cc *)`, ...). A compound command is matched part
by part, and commands with `$VAR`, `$(...)`, heredocs or `cd` are denied.

| set | lang | runs with a denial | denials / run | denied commands containing |
|---|---|---|---|---|
| x-run | fastC | 29/30 | 1.90 | chain 57, variable 38, pipe 35, cd 25, heredoc 13, substitution 8 |
| x-run | C | 25/30 | 1.27 | chain 38, variable 35, heredoc 21, cd 5 |
| x-run | Rust | 0/30 | 0 | - |
| t-run | fastC | 19/60 | 0.32 | chain 19, pipe 16, heredoc 14, variable 12, cd 11 |

Each denial is a wasted model call that re-reads the whole context (43.7k
tokens by the end of a fastC x-run) and a retry.

### 4. Repair loops by error kind

Tool calls whose output carried a compiler error: 0.97 per Claude fastC
x-run (11/30 runs), 0.53 per Codex x-run, 0.22 and 0.37 on the t-runs
(whose start files fail V3 by design). The errors over all 180 fastC runs
(first line, names blanked):

| error | times | runs | in 1.6 |
|---|---|---|---|
| `not proven at V3: PO-_` / `N obligation(s) not proven at V3` | 45 | 31 | already had a suggestion; `fastc verify` shows it with the counterexample |
| `type mismatch: expected mref(...), got ref(...)` (Vec, Str) | 23 | 7 | hint: pass `addrm(x)`, with an example |
| `expected identifier` on `let ok: bool` (a reserved word) | 12 | 7 | hint: `ok` is reserved, rename it |
| `unexpected argument` (`fastc prove --unresolved`, `fastc run --cflags "-fsanitize..."`) | 10 | 9 | `--cflags` takes a leading `-`; `fastc verify --sanitize`; the skill names `fastc obligations --unresolved` |
| `function calls are not allowed in @assert` / `@invariant` | 11 | 6 | hint: bind the call to a local first |
| `type mismatch: expected Vec[u8], got Vec[i32]` (`vec::new(0)`) | 6 | 3 | hint: `vec::new(cast(u8, 0))` |
| `undefined name 'mut_addr'` / `addr_mut` / `maddr` | 6 | 2 | hint: `addrm(x)` |
| `chained binary operators require parentheses` | 5 | 2 | had a hint; one-operator chains are legal since 1.6 |
| `expected '(' after 'none'` / `after 'if'` | 4 | 3 | hint: `none(i32)`; bare `if` conditions since 1.6 |
| `cannot cast bool to i32` | 1 | 1 | hint: branch instead |

### 5. Lookups and verbose output

Claude made 1.5 `fastc doc` calls per x-run (3.6 KB), mostly `fastc doc
vec` piped through `grep` or `head`. `fastc prove --output-format json`
on a harness task returns 2.5-3.8 KB, most of it proven obligations, the
fixed `verdict.rule` sentence and, for a disproved obligation, a
boilerplate `reason`. Codex read 9.1 KB of prove output per t-run.

## What changed

| finding | change |
|---|---|
| skill too big, re-read every turn | `SKILL.md` 27.7 KB to 10.9 KB (~4,700 tokens; 10.6 KB in the measured arm, before the rebase): the loop, the rules, the cheatsheet, stdlib and caps; contracts, tests, review and spec files moved to `references/contracts.md` and `references/workflow.md`. `check_skill.py` holds `SKILL.md` to 12,000 bytes |
| Claude rarely loads the skill | the description names `.fc` files, `fastc.toml` and the `fastc` commands and says to load it before writing any `.fc` file; `fastc new` installs it in `.claude/skills/fastc` and writes a `CLAUDE.md`, which Claude Code reads on its own |
| AGENTS.md long and stale | 7.6 KB to 1.3 KB, imperative: `fastc guide`, `fastc verify`, `fastc doc`, one command per call, never weaken a contract |
| guidance only in the skill | `fastc guide [topic]` prints the skill's sections from the binary; `check_skill.py` checks every topic's output against the skill; a compile error ends with one line pointing at it (`hint` in JSON) |
| many verification commands, hand-built sanitizer runs | `fastc verify [--level V3] [--sanitize]`: check, prove, build, tests and `main`, one summary with only what needs action |
| denials of compound commands | the guide says one command per call; `fastc new --claude-permissions` writes an allowlist (`Bash(fastc *)`, deny `Bash(fastc spec approve*)`), documented on the "Coding agents" page |
| repair loops | fix hints with a one-line example for the error kinds above |
| verbose JSON | `fastc verify --output-format json` carries only what needs action (no proven obligations, no `verdict.rule`, no boilerplate `reason`) |

### Output per verification round

[`measure_output.py`](measure_output.py), on the start file of each of
the six agent-harness tasks, compares what agents read back from one round
before (the `fastc check`, `fastc prove --level V3 --output-format json`,
`fastc build --level V3`, `fastc test` and `fastc run` calls they made)
with `fastc verify --level V3`:

| task | before: check + prove json + build + test + run (bytes) | of which prove json | after: verify json | after: verify text |
|---|---|---|---|---|
| t1_agent_bug | 5001 | 3808 | 641 | 495 |
| t2_midpoint | 4148 | 2704 | 622 | 478 |
| t3_port_ring | 1391 | 712 | 372 | 177 |
| t4_cap_read | 1371 | 712 | 352 | 157 |
| t5_disproved_call | 4504 | 3355 | 536 | 395 |
| t6_spec_gap | 2971 | 2216 | 309 | 125 |
| **total** | 19,386 (~8,300 tokens) | 13,507 (~5,800) | 2,832 (~1,200) | 1,827 (~800) |

Fixed context: `SKILL.md` 27.7 KB to 10.9 KB (~11,900 to ~4,700 tokens at
2.33 bytes per token; 10.6 KB in the measured arm); `AGENTS.md` 7.6 KB to 1.3 KB; the new `CLAUDE.md`
1.4 KB.

## Before and after: a small paid rerun

- **Arms:** before = main at `20c19b5` (fastc 1.6-dev, the 27.7 KB skill,
  the old `AGENTS.md`); after = this branch at `82b7fb8`, the same main plus
  these changes. The branch was later rebased on `a9ba31a` (parallel
  agents), which adds a reference file and two lines to the skill.
- **Harness:** the same for both arms: `benchmarks/agent-harness` and
  `benchmarks/agent-tasks` from PR #242's branch (they add `--trials`,
  `--jobs` and rate-limit stops), with one change so the harness's copy of
  the skill may overwrite the one `fastc new` now installs. The harness's
  own Claude Code allowlist (`Bash(fastc *)`, `Bash(cc *)`, ...) applies in
  both arms, so the new `--claude-permissions` file was not part of the
  test; the denials below come from command shapes.
- **Runs:** Claude Code 2.1.292 (`claude-opus-5-5`) and Codex CLI 0.179.0,
  run on 2026-12-21, the two arms at the same time, two cells at a time
  per arm. The #97 tasks t1-t6 ran N = 3 per agent and arm (72 runs). Two
  #98 tasks, a2_rle_encode and a5_utf8_valid, ran in fastC only, N = 3
  (24 runs). No rate limit was hit.
- **Spend:** Claude Code reported $11.57 over all 96 runs. Codex used about
  $9.08 of tokens at the prices above (ChatGPT plan, not billed per token).
  Total about $20.66.

| tasks | agent | arm | pass (95% CI) | cost / pass | tokens / pass | API calls / run | tool calls / run | skill loaded | denials / run | calls with a compile error / run | median wall s |
|---|---|---|---|---|---|---|---|---|---|---|---|
| t1-t6 | Claude | before | 18/18 (82-100%) | $0.181 | 119,855 | 4.2 | 4.3 | 1/18 | 0.33 | 0.28 | 18.2 |
| t1-t6 | Claude | after | 18/18 (82-100%) | $0.185 | 147,423 | 5.4 | 6.5 | 13/18 | 0 | 0.11 | 17.3 |
| t1-t6 | Codex | before | 18/18 (82-100%) | ~$0.187 | 113,776 | - | 3.9 | 18/18 | - | 0.22 | 40.1 |
| t1-t6 | Codex | after | 18/18 (82-100%) | ~$0.139 | 98,655 | - | 9.6 | 18/18 | - | 0.22 | 31.1 |
| a2, a5 | Claude | before | 6/6 (61-100%) | $0.576 | 698,716 | 15.5 | 19.5 | 6/6 | 2.50 | 1.50 | 77.8 |
| a2, a5 | Claude | after | 6/6 (61-100%) | $0.255 | 158,334 | 5.2 | 6.3 | 6/6 | 0.33 | 0 | 32.6 |
| a2, a5 | Codex | before | 6/6 (61-100%) | ~$0.291 | 239,771 | - | 8.7 | 6/6 | - | 0.83 | 73.6 |
| a2, a5 | Codex | after | 6/6 (61-100%) | ~$0.244 | 186,055 | - | 18.3 | 6/6 | - | 0.17 | 75.3 |

Tokens are input (cached and uncached) plus output. Every run passed, V3
included; no run changed a contract or was flagged by the cheat checks.

What the rerun shows:

- **Writing code (#98 tasks a2, a5):** Claude Code's cost per pass fell 56%
  ($0.576 to $0.255) and its model calls from 15.5 to 5.2 per run: load the
  skill, read the file, look one name up, edit, `fastc verify`, done.
  Compile errors went from 1.5 calls per run (mostly `vec::new(0)` for a
  `Vec[u8]`: 42 times in 7 runs, both agents) to none, and denials from 2.5
  to 0.33 per run (two `sed -i` edits). Codex cost 16% less; it calls
  `fastc verify` after every edit (5 per run), so it makes more, cheaper
  tool calls. For scale: on the same two tasks in PR #242, C cost $0.162
  (Claude) and ~$0.094 (Codex) per run, so fastC goes from about 2.8x C to
  about 1.6x for Claude, and from 3.0x to 2.6x for Codex (different days;
  indicative only).
- **Fixing a proof (#97 tasks t1-t6):** Claude Code now loads the skill in
  13/18 runs (1/18 before), and its cost is flat ($0.181 to $0.185): the
  skill load adds a model call and ~4,700 tokens to tasks that took four
  calls, which offsets fewer denials (0.33 to 0) and repairs (0.28 to
  0.11). t6 (review a contract) cost 28% more, t3 5% more, the other four
  2-6% less. Codex cost 26% less per pass, mostly from reading the 10.6 KB
  skill instead of 27.7 KB and the shorter `AGENTS.md`.
- **Pass rates** were 100% in both arms, so the run can't show a
  difference in correctness; the intervals are wide (N = 3 per cell).

## Caveats

- N = 3 per (agent, task, arm), 96 runs: enough to see the 2-3x changes in
  turns and cost on a2 / a5, not to separate pass rates or small cost
  differences. The two #98 tasks are the ones with the most fastC-specific
  friction in PR #242 (a2: 6.0x C's input tokens; a5: the most expensive
  run), so they are not a random sample of the six.
- The before arm is fastc 1.6-dev (compact bodies), not the 1.4 of the
  PR #242 runs; the old-run numbers above are for the diagnosis only.
- Codex costs are estimates; Claude Code costs are as reported.
- The machine was shared and loaded, so wall times are noisy.
