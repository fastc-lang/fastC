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
| skill too big, re-read every turn | `SKILL.md` 27.7 KB to 10.6 KB (~4,500 tokens): the loop, the rules, the cheatsheet, stdlib and caps; contracts, tests, review and spec files moved to `references/contracts.md` and `references/workflow.md`. `check_skill.py` holds `SKILL.md` to 12,000 bytes |
| Claude rarely loads the skill | the description names `.fc` files, `fastc.toml` and the `fastc` commands and says to load it before writing any `.fc` file; `fastc new` installs it in `.claude/skills/fastc` and writes a `CLAUDE.md`, which Claude Code reads on its own |
| AGENTS.md long and stale | 7.6 KB to 1.3 KB, imperative: `fastc guide`, `fastc verify`, `fastc doc`, one command per call, never weaken a contract |
| guidance only in the skill | `fastc guide [topic]` prints the skill's sections from the binary; `check_skill.py` checks every topic's output against the skill; a compile error ends with one line pointing at it (`hint` in JSON) |
| many verification commands, hand-built sanitizer runs | `fastc verify [--level V3] [--sanitize]`: check, prove, build, tests and `main`, one summary with only what needs action |
| denials of compound commands | the guide says one command per call; `fastc new --claude-permissions` writes an allowlist (`Bash(fastc *)`, deny `Bash(fastc spec approve*)`), documented on the "Coding agents" page |
| repair loops | fix hints with a one-line example for the error kinds above |
| verbose JSON | `fastc verify --output-format json` carries only what needs action (no proven obligations, no `verdict.rule`, no boilerplate `reason`) |
