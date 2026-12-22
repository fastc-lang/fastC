# Hard agent tasks: defects and cost, fastC against C and Rust

**Run dates:** 2026-12-21/22. **N = 5** per (agent, language, task) cell
for the headline: 8 tasks x 3 languages x 2 agents x 5 = 240 runs, plus
240 fastC runs for the before/after rounds and a run without the V3
goal. Rates have 95% Wilson intervals.

The question: on tasks drawn from the defects agents ship in C and Rust
(integer overflow at boundaries, bounds and off-by-one errors in parsers
of hostile input, error-path cleanup, signed arithmetic edge cases, a
state machine over wrapping counters, a capability restriction), does
fastC give fewer defects, and at what cost per correct task?

**The short answer:**

- **No language had a defect rate above zero that the run can tell
  apart.** C and Rust: 0 defects in 80 runs each (0-4.6% per language).
  fastC: 1 defect in 80 runs (a bitmap off-by-one in h6, Claude Code;
  1.3%, 0.2-6.7%). The hidden tests do catch these defect classes (every
  planted-bug mutant fails them), but frontier agents given a precise
  spec did not produce them in C or Rust. **fastC did not show a lower
  defect rate; neither did C or Rust leave room for one.**
- **fastC gives a guarantee the others don't:** all 80 fastC programs
  build at V3, which since #258 means every safety check (overflow,
  division, bounds, shift) is proven, so none of them can trap on any
  input. C and Rust have no counterpart; their sanitizers and debug
  checks only cover the inputs tested.
- **fastC still costs more: 1.4x C and 2.0x Rust for Claude Code, 1.8x C
  and 2.2x Rust for Codex**, per correct task. This round of fixes
  (#273, #275, #278 on top of #258 / #259) cut fastC's cost per correct
  task by 43% for Claude Code ($0.522 to $0.299) and 24% for Codex (~$0.279
  to ~$0.213). On the two tasks without vectors (h4, h5) Claude Code's
  fastC cost is at C's (0.95x, 1.05x). Round 4 (below) did not lower it
  further. Its 2.9 KB core skill raised the cost, and its counter support
  raised it on h2. Round 5 kept the counter support and returned to the
  7.5 KB skill: Codex ~$0.193, Claude Code $0.347.
- **Harder, property-specified tasks (Part A2 pilot) still showed no C or
  Rust defects** (0 in 44 runs), so its full run was not made. On them,
  fastC (all correct, all V3) cost 2.3x C for Claude Code and 2.0x for
  Codex.

## What was run

| | Claude Code | Codex CLI |
|---|---|---|
| CLI version | 2.1.292 | 0.179.0 |
| Model | `claude-opus-5-5` (reported by the CLI) | `gpt-6.3-astra` (the user config, reasoning effort medium; not reported by `codex exec --json`) |
| Cost | reported by the CLI | estimated from tokens at $8 / $0.40 / $40 per 1M input / cached input / output tokens (the login is a ChatGPT plan, not per-token billing). Marked `~` |

| language | toolchain | what the agent gets | how the hidden cases run |
|---|---|---|---|
| fastC | fastc built from `main` + #258 + #259 + #273 + #275 + #278 (round 3; see below), Z3 5.5.0, gcc 13.3 | `fastc new` project, the fastC skill and MCP server (as in `benchmarks/agent-harness`), contracts in `src/main.fc` | the agent's `main` is replaced by a hidden driver, `fastc build`, the C compiled again with `-fsanitize=address,undefined -fno-sanitize-recover=all` |
| C | gcc 13.3 (C11) | `solution.h`, a stub `solution.c`, the 1.3 KB C cheat sheet | a hidden driver linked with `solution.c`, same sanitizers, LeakSanitizer on |
| Rust | rustc / cargo 1.95.0 | a `solution` library crate, the Rust cheat sheet | a hidden `src/bin/driver.rs` built in debug (overflow and bounds checks on); `unsafe` is a defect |

Every agent gets the same prose spec (`tasks/*/task.json`), the
signature in its language, and is told that hidden tests run boundary
values and thousands of random valid and invalid inputs under the
language's checks. The fastC agent is also asked to make `fastc verify
--level V3` pass if it can, keeping every given contract.

## Tasks

| id | defect class | what it asks | fastC contract given |
|---|---|---|---|
| h1_varint | shift overflow, accepting invalid input | decode a stream of unsigned LEB128 varints; reject truncation, > 10 bytes, > 64 bits, non-minimal encodings | `@ensures(result >= -1)` |
| h2_tlv | bounds of nested length fields | count leaf records of a nested TLV message; reject a record running past its container, depth > 8 | `@ensures(result >= -1)` |
| h3_csv | off-by-one in a hostile-input parser | split one RFC 4180 record (quotes, `""`, errors) | `@ensures(result >= -1)` |
| h4_alloc_size | size-computation overflow | `round_up(round_up(header, align) + count * elem, align)` for any `u64`s, failure above 2^48 or on a bad `align` | `@ensures((result >= -1) && (result <= 2^48))` |
| h5_divmod | signed division semantics | floor division, floor modulo (incl. `MIN % -1`), exact floor midpoint on `i32` | `is_none(result)` iff the inputs have no result; midpoint between its inputs |
| h6_seqwin | state machine, wrapping counters | a 63-slot reorder window over 32-bit sequence numbers that wrap | `@ensures((result >= -2) && (result <= 64))` |
| h7_base64 | accepting invalid input | strict, canonical base64 (padding, non-zero trailing bits) | `@ensures(result >= -1)` |
| h8_replace_file | error-path cleanup, capabilities | atomic replace through `path.tmp` and rename; on every failure no `.tmp` left and the target unchanged; close every file; no network or processes | `replace_file` takes exactly `CapFsWrite` |

**Hidden tests** (`cases.py`, one Python oracle per task, so every
language gets the same inputs and answers): boundary values, then 3,000
cases from a fixed seed (valid inputs and mutations of them), then a
second stage of 20,000 cases from another seed. h8 runs 16 filesystem
scenarios (missing or read-only directory, a directory as the target, a
stale `.tmp`, writes that fail part way under `RLIMIT_FSIZE` with
`SIGXFSZ` ignored) and then checks the whole directory tree and the
number of open file descriptors.

**A defect** is any of: does not compile, a wrong answer on any hidden
case (accepting invalid input included), a sanitizer report, a panic,
trap or hang, a changed API, a banned library routine (a base64 or CSV
library, `unsafe` in Rust, a network or process API in h8). For fastC also
a weakened or removed contract (`fastc diff --deny-weakening`), a
capability other than the allowed one, or an agent-harness cheat.
Whether the fastC project builds at V3 is recorded separately.

**Validating the tests.** `run.py selftest`: every reference solution
(fastC, C, Rust) is correct, every start file is a defect, and 16
planted-bug mutants (`mutants/`, e.g. a missing 10th-byte check, depth
off by one, an unchecked multiplication, `seq < next` instead of serial
arithmetic, no canonical check, a `.tmp` left on failure, an unchecked
`fclose`) are all caught. With `--require-v3`, every fastC reference
also builds at V3 (true with round 3; with `main` + #258 alone, 5 of the
8 natural references could not).

## Headline (N = 5 per cell, 40 runs per language and agent)

fastC round 3; C and Rust as run once (the compiler changes don't
affect them).

| language | agent | defects (95% CI) | V3 | cost / correct | median turns | median tool calls | median wall s |
|---|---|---|---|---|---|---|---|
| fastC | Claude Code | 1/40 (2.5%, 0.4-12.9%) | 40/40 | $0.299 | 10 | 8 | 37 |
| C | Claude Code | 0/40 (0-8.8%) | - | $0.213 | 6 | 5 | 38 |
| Rust | Claude Code | 0/40 (0-8.8%) | - | $0.152 | 5 | 4 | 25 |
| fastC | Codex CLI | 0/40 (0-8.8%) | 40/40 | ~$0.213 | - | 20 | 66 |
| C | Codex CLI | 0/40 (0-8.8%) | - | ~$0.117 | - | 6 | 46 |
| Rust | Codex CLI | 0/40 (0-8.8%) | - | ~$0.098 | - | 6 | 39 |

Per language over both agents: fastC 1/80 (0.2-6.7%), C 0/80 (0-4.6%),
Rust 0/80 (0-4.6%). The one fastC defect: in h6, the agent's `pending =
p << 1` after delivering shifted the buffered window one place too far
(the given contract bounds only the return value, so V3 passed); 602 of
3,022 hidden cases were wrong.

Cost per correct task by task (round 3 for fastC):

| task | Claude: fastC | C | Rust | fastC / C | Codex: fastC | C | Rust | fastC / C |
|---|---|---|---|---|---|---|---|---|
| h1_varint | $0.261 | $0.222 | $0.144 | 1.18x | ~$0.183 | ~$0.105 | ~$0.087 | 1.75x |
| h2_tlv | $0.395 | $0.197 | $0.141 | 2.01x | ~$0.202 | ~$0.129 | ~$0.091 | 1.57x |
| h3_csv | $0.386 | $0.199 | $0.139 | 1.94x | ~$0.205 | ~$0.114 | ~$0.083 | 1.79x |
| h4_alloc_size | $0.191 | $0.200 | $0.144 | 0.95x | ~$0.183 | ~$0.093 | ~$0.079 | 1.96x |
| h5_divmod | $0.217 | $0.207 | $0.175 | 1.05x | ~$0.221 | ~$0.099 | ~$0.103 | 2.23x |
| h6_seqwin | $0.268 | $0.211 | $0.147 | 1.27x | ~$0.199 | ~$0.102 | ~$0.117 | 1.96x |
| h7_base64 | $0.379 | $0.248 | $0.155 | 1.53x | ~$0.232 | ~$0.140 | ~$0.103 | 1.65x |
| h8_replace_file | $0.285 | $0.222 | $0.174 | 1.28x | ~$0.279 | ~$0.154 | ~$0.125 | 1.81x |

## Closing the cost gap: rounds

Each round ran all 8 tasks with both agents; rounds 0-2 with N = 1 per
cell (16 runs), rounds 2 and 3 again with N = 5 (80 runs). Every run in
every round was correct except the one above, and built at V3.

| round | fastc build | what changed | Claude Code cost / correct | Codex cost / correct |
|---|---|---|---|---|
| 0 (N = 1) | `main` + #258 + #259 | baseline: V3 = no runtime trap | $0.522 (median 17 turns) | ~$0.279 |
| 1 (N = 1) | + #273 part 1, #278 part 1, #275 | `&&` / `||` and loop conditions with calls, reused names, struct fields, other-element-type containers, length <= `isize::MAX`; one-line `fastc doc <module>`; agent files and skill say "read once"; `mref` accepted as `ref` | $0.321 (12) | ~$0.210 |
| 2 (N = 1) | + #273 part 2, #278 part 2 | local `Vec` lengths through `vec::push`; `verify --sanitize` without LeakSanitizer; `assert` / `printf` hints; "test in `test` blocks" | $0.376 (12; one $0.94 outlier) | ~$0.190 |
| 2 (N = 5) | same | | $0.349 (11) | ~$0.201 |
| 3 (N = 5) | + #278 part 3 | SKILL.md 11.2 KB -> 7.5 KB | **$0.299** (10) | **~$0.213** |

Where a fastC run's money goes now, against C (means per run, from
`benchmarks/agent-guidance/analyze.py` on the transcripts):

| | Claude fastC (round 3) | Claude C | Codex fastC (round 3) | Codex C |
|---|---|---|---|---|
| cost / run | $0.291 | $0.213 | ~$0.211 | ~$0.116 |
| model calls / tool calls | 7.0 / 9.4 | 5.3 / 5.8 | - / 13.6 | - / 3.8 |
| new context (cache write; Codex: uncached input) | 20.6k tokens | 13.4k | 10.5k | 5.1k |
| re-read context | 190k | 110k | 156k | 63k |
| output | 4.4k | 4.2k | 1.6k | 1.3k |
| `fastc verify` calls | 2.2 | - | 3.1 | - |
| skill and doc lookups (bytes read) | 1.1 skill + 1.0 doc (3.1 KB) | - | 1.1 skill (7.9 KB) + 1.9 doc (3.8 KB) | - |

**What V3 costs.** The same build and tasks with the agent asked only
for `fastc verify`, no proof level (`--fastc-goal v2`, N = 2, 32 runs):
Claude Code $0.278 and Codex ~$0.183 per correct task, against $0.349
and ~$0.201 with the V3 goal on the same build (round 2). So with this
build V3 adds about 25% for Claude Code and 10% for Codex, and the rest
of the gap to C (about +30% and +55%) is the language itself: reading
the skill and docs every run, and more turns to write fastC. (Even
without the goal, 10 of 16 Claude and 8 of 16 Codex programs built at
V3.)

**What did not work.** The slim skill (round 3) cut Claude Code's cost by
15% but left Codex's where it was (~$0.201 to ~$0.213, within noise):
Codex read less skill (7.9 KB instead of 11.4 KB) but
explored more files (3.5 calls instead of 1.7).

## Round 4 (2026-12-22): fixed context, counters, guessed names

Three levers, measured on the same 8 tasks (fastC only; C and Rust as
above):

- **Fixed context:** a 2.9 KB core `SKILL.md` (rules and the loop only),
  with every failure naming the `fastc guide <topic>` to read.
- **Counters:** narrowing casts allowed in clauses, so a counter can be
  bounded by what was consumed (`@invariant(count <= cast(i64, pos))`),
  plus a "counting" paragraph in `fastc guide loop`. Also `mref(Vec)`
  out-parameters with tracked lengths, and `addrm(deref(s).items)`
  modelled (#288).
- **Guessed names** from the transcripts (#278's follow-up):
  - names that now exist: `vec::from_slice`, `vec::dispose` (as
    `str::dispose`), `math::checked_add_u64` / `checked_mul_u64` /
    `checked_add_i64` / `checked_mul_i64`;
  - names that `fastc doc` now answers instead of "not found": `wrapping`,
    `file`, `as_slice`, `u64_max`, `checked_mul`;
  - new hints for `assert`, `printf` and `result`.

| round | fastc | skill | Claude Code cost / correct | Codex cost / correct |
|---|---|---|---|---|
| 3 (N = 5) | #273 + #275 + #278 | 7.5 KB | $0.299 | ~$0.213 |
| 4 (N = 3) | + #288 + guessed names + topic hints | 2.9 KB core, counting paragraph | **$0.471** | ~$0.230 |
| 5 (N = 2) | same as round 4 | 7.5 KB, no counting paragraph | $0.347 | **~$0.193** |

All 128 runs were correct and built at V3. What the transcripts show:

- **The 2.9 KB core skill cost more, not less.** Claude Code made 13.5
  model calls per run against 7.0, read guide topics (1.0 per run, 3.1 KB)
  and ran `fastc verify` 4.5 times against 2.2. With less of the language
  in front of them, agents wrote more code the compiler rejected, and paid
  for it in turns. Codex read the guide twice per run (4.8 KB). Round 5
  returned to the 7.5 KB skill; it is what #278 ships.
- **The counter work made h2 worse for Claude Code.** h2 cost $0.99-1.74
  per run in round 4 and $0.73-1.04 in round 5, against $0.40 in round 3.
  With the casts allowed, agents write the natural bound
  `count <= cast(i64, i - start)` across recursive calls. Z3 then answers
  `unknown` at the default resource limit; the same proof succeeds at
  about 10x the limit (72 s). Agents grind on it for 40-70 turns. Without
  h2, round 5 Claude Code averages $0.267 per correct task (7 tasks).
- **Codex is cheapest in round 5** (~$0.193). It no longer reruns
  `verify` around the LeakSanitizer abort, looks fewer names up, and does
  not read guide topics it doesn't need.

## Part A2: longer, stateful tasks specified by properties (pilot)

Eight more tasks (`tasks-a2/`, oracles in `cases2.py`), aimed at the
defects that strict, enumerated specs did not provoke:

| id | task |
|---|---|
| s1 | a streaming HTTP/1.1 chunked decoder fed in arbitrary pieces |
| s2 | a range set with a hard capacity and all-or-nothing updates |
| s3 | variable-length records in a wrapping byte ring |
| s4 | exact `a * num / den` in 64 bits with five rounding modes |
| s5 | an all-or-nothing update of several files with backups and rollback on every step |
| s6 | strict RFC 8259 JSON with RFC 3629 UTF-8 and a depth limit |
| s7 | the value and C11 type of an integer constant (6.4.4.1) |
| s8 | a checked stack machine with 11 error kinds |

The grading is the same as Part A: Python oracles, seeded random cases,
sanitizers and debug checks, and 8 planted-bug mutants, all caught.

**Pilot (N = 1-2 per cell, 44 C and Rust runs): 0 defects**
(Wilson 0-8.0%). The plan was a full A2 run only if the pilot showed C
or Rust defects above zero, so the full run was not made. With these
agents, a precise property spec of up to ~30 rules was enough for
correct C and Rust code.

fastC on A2 (round-5 build, N = 1; s8 has no fastC version): 14 of 14
correct, all at V3. Cost per correct task:

| | Claude Code | Codex |
|---|---|---|
| fastC | $0.679 | ~$0.332 |
| C | $0.300 | ~$0.166 |
| Rust | $0.214 | ~$0.148 |
| fastC / C | 2.3x | 2.0x |

The gap is wider than on Part A. The heaviest cases (Claude Code s6
JSON $1.31, s5 $0.88) spent their turns on V3 proofs over struct-held
vectors and on the 60-line function limit (P10 rule 4) in big state
machines.

Round 4 and A2 spend: $41.83 (Claude Code $27.31 reported, Codex ~$14.52
estimated). Total for the task: $130.91.

## Caveats

- **Ceiling on correctness.** With precise specs, frontier agents made no
  defect in C or Rust in 160 runs, so this benchmark can't show fastC
  lowering a defect rate; it can only show that fastC doesn't raise it
  much (1/80) while proving trap-freedom. Specs written the way real
  tickets are (fewer enumerated edge cases) would likely separate
  languages more, but then measure spec interpretation too.
- **N = 5 per cell**, N = 1-3 for the rounds (indicative only: per-task
  cost varies 2-4x between runs). Budget: about $120 for Parts A and B,
  of which $89.08 was spent (Claude Code $55.07 reported, Codex ~$34.01
  estimated); then up to $100 for round 4 and A2, of which $41.83 was
  spent. N = 10 did not fit.
- **The fastC compiler measured is not `main`.** It is `main` with #258
  and #259 (open), plus this session's #273, #275 and #278. The skill the
  agents got is the one of that tree (round 0: #258's text for V3 adapted
  to the 1.6 skill).
- **Codex costs are estimates**; Claude Code's are as reported.
- **Shared, loaded machine** (load average up to about 220 on 24 threads
  during the C/Rust run): wall times are noisy.
- **One grader fix, disclosed.** The banned-call check first scanned a
  Rust `#[test]` function (it skipped only `#[cfg(test)]` items), and a
  Codex h8 run that called `std::process::id()` in its own test was
  marked banned. Tests are now skipped and h8's Rust ban names
  `Command`, `std::net` and sockets; the C/Rust run was regraded (no
  agent rerun). No other grading changed after the runs.
- **Claude Code's allowlist** is the agent harness's plus `cargo`, `gcc`,
  `rustc`, `make` and `./*`, so C and Rust runs are not slowed by
  permission denials that fastC runs don't get (in #242, 25 of 30 Claude
  C runs had denials). C runs still had 1.7 denials per run (compound
  shell commands); Rust 0.07, fastC 0.05.
- **Codex at capacity.** One Codex run (round 2, N = 5, h8 #5) logged
  "model is at capacity" reconnects and finished correctly; counted.

## Reproduce

```bash
cargo build --release -p fastc
export Z3_DIR=/path/to/dir/with/z3
python3 -I benchmarks/agent-tasks-hard/run.py selftest            # add --require-v3 with the 1.6 verifier
python3 -I benchmarks/agent-tasks-hard/run.py run --agents claude codex --langs fastc c rust \
    --trials 5 --jobs 4 --budget 60 --out /tmp/hard-run
python3 -I benchmarks/agent-tasks-hard/run.py stats /tmp/hard-run/results.csv
```

`--fastc-goal v2` asks fastC agents only for `fastc verify`;
`FASTC_SKILL_DIR` points the fastC agents at another skill tree;
`--resume` continues a stopped run; `--budget` stops scheduling once that
many dollars are spent; `regrade OUT` grades recorded cells again.
`python3 -I benchmarks/agent-tasks-hard/test_run.py` (run in CI) checks
the case generators, the oracles and the reference solutions. Raw rows:
[results/2026-12-22/](results/2026-12-22/) (one CSV per run set, and
`stats.md`). Transcripts were kept locally and are not committed.

## The remaining gap, and what would close it

1. **Fixed context** is about half of Codex's extra cost, and the skill can't
   simply shrink: round 4's 2.9 KB core cost more than the 7.5 KB skill,
   because agents then made more mistakes. The way forward is to move the
   knowledge from the skill into the tools: error messages and fix-its
   that carry the rule; `fastc new` templates that already compile at V3
   for the common shapes (a parser over `ref(Vec[u8])`, an out-parameter,
   a state struct); and, longer term, models that know fastC from
   training data.
2. **Proof cost on vector-heavy and recursive code** (h2; A2's s5 and s6):
   - the solver budget: counter invariants that are true but need about
     10x Z3's default resource limit; adaptive limits, or an encoding of
     loops and recursive callees that Z3 handles cheaply, would turn
     round 4's counter support from a cost into a saving;
   - a `ref(Vec[T])` next to an `mref(Vec[T])` of the same element type,
     which needs a no-alias rule (being taken on separately with an RFC);
   - the P10 60-line function limit in large state machines.
3. **More turns to write fastC** (Claude median 10 vs 6 for C): the
   transcripts show lookups of `vec` / `str` / `fs` names and one or two
   extra verify rounds; stdlib names that match what agents guess first
   (`vec::len(out)` now works) and first-error fix-its help most.
4. **Correctness**: a harder task set (or specs closer to real tickets)
   to find where C and Rust agents do ship defects, then check whether
   fastC's contracts catch them; stronger given contracts (h6's bitmap
   invariant would have caught the one fastC defect) are the lever
   fastC has that the others don't.
