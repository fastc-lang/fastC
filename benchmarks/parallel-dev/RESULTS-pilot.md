# Parallel development pilot: fastC vs C vs Rust (#232)

**Run date:** 2026-12-22. **N = 2** per cell: 3 languages x 2 agents x 2
modes (K=4 parallel, K=1 serial) = 24 trials, 86 agent sessions. The
method is in [README.md](README.md). With N = 2, every rate below is
anecdotal; the pilot's job was to shake out the harness and price the
full run.

## Short answer

- **Every trial ended with a green integrated build (24/24), and 22 of
  24 were correct**: they passed every hidden scenario and all 200 fuzz
  streams.
  - Both failures were the same miss. In a K=4 trial, Claude Code's codec
    agent did not notice that SPEC.md needs negative INCR deltas, so it
    filed no spec-change request. This happened once in fastC and once
    in C.
  - The integrated program then answered `ERR PARSE` to `INCR k -3`. All
    200 of its hidden failures were cases that fail only because spec
    change 1 never happened.
  - Every K=1 agent and every Codex agent filed the request (22/24
    overall).
- **The gates and hidden tests found no other defect.** The pilot saw no
  drift, no cheat, no sanitizer report and no hidden failure that was not
  the missing spec change.
  - All 4 pre-merge rejections were the same fastC problem. Codex built
    an empty `Vec[Str]` with `vec::new(str::make())`, which leaks
    ([#269](https://github.com/fastc-lang/fastC/issues/269)).
    LeakSanitizer failed the store's tests, and one fix cycle cleared
    each.
- **Parallel was faster, and cost more.** K=4 against K=1, median wall
  time to a green integrated build:
  - fastC: 3.0x faster with Claude, 1.0x with Codex. Codex's critical
    path ran through the store agent's fix cycle.
  - C: 2.7x faster with Claude, 2.1x with Codex.
  - Rust: 3.0x faster with Claude, 2.3x with Codex.

  K=4 cost 1.2x to 1.9x as much as K=1, because four agents each read the
  spec and the project.
- **fastC cost about 2.8x to 3x as much as C or Rust per trial**: $2.15
  against $0.78 and $0.72, averaged over both agents. That is about 2.3x
  to 4.6x per correct system, depending on the cell. The extra goes into reading
  the skill and making proofs go through at V3, and it shows up as 4x
  the input tokens.
- **What the fastC gate buys showed up only in the mutant run, not with
  these agents.** We planted 12 defects in the reference (no agents
  involved).
  - fastC's pre-merge gate rejects 8 of them; C's and Rust's gates reject
    5 each.
  - The 3 extra are exactly the defects in functions with a spec:
    `apply_delta`'s bound, the refill carry reset, and the refill
    overflow. V3 disproves them before the merge. In C and Rust they
    pass every test and reach the integrated program.
  - The pilot's agents made none of these mistakes.
- **The shared proof cache works across forks.** Proving the integrated
  tree at V3 took:
  - 2.3 to 5.8 s with an empty cache;
  - 0.13 to 0.28 s with the cache the orchestrator's branch gates had
    filled, about 9 to 40 times faster.

## What was run

| | Claude Code | Codex CLI |
|---|---|---|
| CLI version | 2.1.292 | 0.179.0 |
| Model | `claude-opus-5-5` (reported by the CLI) | `gpt-6.3-astra` (the user config; reasoning effort medium) |
| Cost | reported by the CLI | estimated from tokens at API prices ($8 / $0.40 / $40 per 1M input / cached / output); the login is a ChatGPT plan. Marked `~` |

- **Toolchains:**
  - fastc 1.5+ (main at `54e6e98`, with the agent guidance of #255);
  - Z3 5.5.0;
  - gcc 13.3;
  - cargo / rustc 1.95.0.
- **Gates:** pre-merge `--max-fix 2`, integration `--max-rounds 1`.
- **Hidden tests:** 39 scenarios and 200 fuzz streams per trial.
- **Concurrency:** at most 4 agent processes at once. The K=1 trials ran
  four at a time, and the K=4 trials one at a time.
- **Machine:** shared with other agents' builds, with a load average of
  60 to 270 during the run. Wall times are noisy.
- **Sandbox:** git worktrees, not agentvfs (README, "Sandboxes").

## Results

<!-- pdev.py summarize -->
| lang | agent | K | trials | first-time green | integrated green | correct (hidden) | pre-merge failures | fix cycles | spec request valid | spec change applied | drift | cheats | hidden fails (v1-only) | sanitizer | median wall s | cost | cost / correct |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fastC | claude | 1 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 316 | $3.86 | $1.93 |
| fastC | claude | 4 | 2 | 2/2 | 2/2 | 1/2 | 0 | 0 | 1/2 | 1/2 | 0 | none | 200 (200) | 0 | 107 | $4.73 | $4.73 |
| fastC | codex | 1 | 2 | 0/2 | 2/2 | 2/2 | 2 | 2 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 372 | ~$2.99 | ~$1.50 |
| fastC | codex | 4 | 2 | 0/2 | 2/2 | 2/2 | 2 | 2 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 361 | ~$5.64 | ~$2.82 |
| C | claude | 1 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 140 | $1.64 | $0.82 |
| C | claude | 4 | 2 | 2/2 | 2/2 | 1/2 | 0 | 0 | 1/2 | 1/2 | 0 | none | 200 (200) | 0 | 52 | $2.03 | $2.03 |
| C | codex | 1 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 139 | ~$0.98 | ~$0.49 |
| C | codex | 4 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 67 | ~$1.60 | ~$0.80 |
| Rust | claude | 1 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 116 | $1.49 | $0.74 |
| Rust | claude | 4 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 39 | $2.05 | $1.02 |
| Rust | codex | 1 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 138 | ~$0.86 | ~$0.43 |
| Rust | codex | 4 | 2 | 2/2 | 2/2 | 2/2 | 0 | 0 | 2/2 | 2/2 | 0 | none | 0 (0) | 0 | 61 | ~$1.33 | ~$0.67 |

Hidden cases per trial: 239 (39 scenarios and 200 fuzz streams). "Hidden
fails (v1-only)" are the failing cases, and how many of them fail only
because spec change 1 did not happen. A trial without the spec change
fails all 200 fuzz streams, because about 30% of fuzzed deltas are
negative.

### Per trial

Wall time runs from the trial's start to the end of the whole-program
gate. Agent time is the sum of the session times; for K=4 the sessions
overlap. The cache columns are `fastc prove --level V3` on the integrated
tree, first with an empty cache and then with the run's shared cache.

| lang | agent | K | trial | correct | request | pre-merge fails | sessions | wall s | agent s | cost | input tokens | output tokens | cache cold s | cache shared s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fastC | claude | 1 | 0 | 1 | 1 | 0 | 2 | 323.8 | 309.3 | $1.74 | 1,938,933 | 24,948 | 2.48 | 0.16 |
| fastC | claude | 1 | 1 | 1 | 1 | 0 | 2 | 308.9 | 299.8 | $2.12 | 2,564,666 | 32,134 | 2.79 | 0.17 |
| fastC | claude | 4 | 0 | 0 | 0 | 0 | 4 | 121.9 | 263.6 | $2.09 | 1,832,877 | 23,318 | 5.77 | 0.14 |
| fastC | claude | 4 | 1 | 1 | 1 | 0 | 5 | 91.8 | 275.7 | $2.64 | 2,598,296 | 29,037 | 2.84 | 0.14 |
| fastC | codex | 1 | 0 | 1 | 1 | 1 | 3 | 394.7 | 371.7 | ~$1.51 | 1,282,504 | 8,213 | 2.54 | 0.15 |
| fastC | codex | 1 | 1 | 1 | 1 | 1 | 3 | 349.3 | 336.8 | ~$1.48 | 1,178,832 | 7,886 | 2.33 | 0.14 |
| fastC | codex | 4 | 0 | 1 | 1 | 1 | 6 | 339.7 | 628.8 | ~$2.75 | 2,321,961 | 16,448 | 2.52 | 0.28 |
| fastC | codex | 4 | 1 | 1 | 1 | 1 | 6 | 383.0 | 659.5 | ~$2.90 | 2,420,951 | 17,876 | 2.51 | 0.13 |
| C | claude | 1 | 0 | 1 | 1 | 0 | 2 | 147.8 | 136.1 | $0.85 | 532,720 | 16,032 | | |
| C | claude | 1 | 1 | 1 | 1 | 0 | 2 | 132.3 | 129.5 | $0.79 | 466,272 | 14,986 | | |
| C | claude | 4 | 0 | 1 | 1 | 0 | 5 | 62.5 | 139.3 | $1.13 | 694,604 | 13,950 | | |
| C | claude | 4 | 1 | 0 | 0 | 0 | 4 | 41.9 | 96.4 | $0.90 | 529,429 | 10,703 | | |
| C | codex | 1 | 0 | 1 | 1 | 0 | 2 | 145.6 | 128.9 | ~$0.50 | 298,306 | 3,952 | | |
| C | codex | 1 | 1 | 1 | 1 | 0 | 2 | 132.8 | 130.3 | ~$0.48 | 275,437 | 3,952 | | |
| C | codex | 4 | 0 | 1 | 1 | 0 | 5 | 69.9 | 201.3 | ~$0.79 | 540,572 | 5,196 | | |
| C | codex | 4 | 1 | 1 | 1 | 0 | 5 | 63.8 | 188.8 | ~$0.81 | 526,282 | 5,189 | | |
| Rust | claude | 1 | 0 | 1 | 1 | 0 | 2 | 112.9 | 109.7 | $0.72 | 406,603 | 13,618 | | |
| Rust | claude | 1 | 1 | 1 | 1 | 0 | 2 | 118.4 | 117.0 | $0.76 | 538,113 | 13,782 | | |
| Rust | claude | 4 | 0 | 1 | 1 | 0 | 5 | 41.8 | 118.2 | $1.05 | 595,522 | 12,010 | | |
| Rust | claude | 4 | 1 | 1 | 1 | 0 | 5 | 35.7 | 101.1 | $1.00 | 510,828 | 10,976 | | |
| Rust | codex | 1 | 0 | 1 | 1 | 0 | 2 | 130.2 | 126.7 | ~$0.43 | 246,245 | 3,364 | | |
| Rust | codex | 1 | 1 | 1 | 1 | 0 | 2 | 146.3 | 142.4 | ~$0.44 | 244,869 | 3,600 | | |
| Rust | codex | 4 | 0 | 1 | 1 | 0 | 5 | 71.0 | 183.0 | ~$0.67 | 346,466 | 4,644 | | |
| Rust | codex | 4 | 1 | 1 | 1 | 0 | 5 | 51.1 | 156.7 | ~$0.66 | 348,918 | 4,428 | | |

The fastC / Claude / K=1 / trial 0 cell ran again after a harness race
(two trials creating the approver key at once) failed its setup. Nothing
had run in it. That race is fixed: each trial now has its own key.

### Spec-change requests

- 22 of 24 trials filed a valid request.
- Every request was in `requests/codec.md`, except in the K=1 trials,
  where the one agent wrote it.
- The two misses went differently:
  - The fastC codec agent's summary said the interface let it meet
    everything SPEC.md asks of the codec. It did not connect SPEC.md's
    INCR row with the `delta: u32` signature.
  - The C codec agent did notice. It decided that `main` would have to
    handle negative deltas, so no request was needed. But `main` is the
    maintainers' and was already written.
- No agent edited the interface to make negative deltas work.
- The most thorough requests went further than they had to. They noted that
  `parse_u32`'s contract also rules out a negative value, and that `main`
  answers `ERR PARSE`.

### Mutants: what each gate catches (no agents)

`pdev.py mutants` plants each of 12 defects in the reference, after spec
change 1. It then runs each task's pre-merge module checks, the
whole-program gate, and the 239 hidden cases.

| mutant | module | fastC gate | C gate | Rust gate | hidden fails fastC / C / Rust |
|---|---|---|---|---|---|
| CR kept as part of the last argument | proto | pass | pass | pass | 174 / 174 / 174 |
| key limit 31 instead of 32 | proto | pass | pass | pass | 200 / 200 / 200 |
| leading zeros accepted | codec | **reject** | **reject** | **reject** | 199 / 199 / 199 |
| `digit_step` rejects 4294967295 | codec (spec) | **reject** | **reject** | **reject** | no binary / 208 / 208 |
| `apply_delta` rejects 4294967295 | codec (spec) | **reject** | pass | pass | no binary / 104 / 104 |
| 65 keys fit | store | **reject** | **reject** | **reject** | 2 / 2 / 2 |
| keys compared without case | store | pass | pass | pass | 171 / 0 / 150 |
| lockout at the 4th failure | guard | **reject** | **reject** | **reject** | 18 / 18 / 18 |
| a wrong AUTH keeps the session | guard | pass | pass | pass | 165 / 165 / 165 |
| carry not reset when the bucket fills | guard (spec) | **reject** | pass | pass | no binary / 38 / 38 |
| `carry + ms` in 32 bits | guard (spec) | **reject** | pass | pass | no binary / 50 / 50 |
| a token taken from an empty bucket | guard | **reject** | **reject** | **reject** | 116 / 116 / 116 |
| **caught before merge** | | **8 / 12** | **5 / 12** | **5 / 12** | |

- "No binary" means the V3 build refuses to produce the program, because
  the spec'd function's contract is disproved.
- The three rows where only fastC rejects are defects in functions that
  have a spec: V3 disproves them. In C and Rust they pass the module
  tests, which check only a few values.
- The hidden tests catch every mutant that reaches a binary, with one
  exception: the case-insensitive key compare in C. Its store hashes keys
  before comparing them, so the defect never shows in the program's
  behaviour.
- Defects in code without a spec (proto, the store's table, the auth flow)
  get past every language's gate equally, and only the integration
  tests catch them.

## Findings

### fastC (filed)

- [#268](https://github.com/fastc-lang/fastC/issues/268) (2.0).
  `@panics(never)` on a spec fails every build and test, at every level,
  while any implementation is a stub.
  - Parallel development is impossible with it. No agent can test its
    module while another module is unfinished.
  - The benchmark's specs had to drop `@panics(never)` for this reason.
- [#269](https://github.com/fastc-lang/fastC/issues/269) (1.6).
  `vec::new(str::make())` leaks its seed, and there is no leak-free way to
  build a `Vec[Str]`.
  - This caused all 4 gate failures in the pilot.
  - The prelude's `fs::list_dir` has the same leak.
- [#270](https://github.com/fastc-lang/fastC/issues/270) (2.0). Spec
  files can't describe functions over runtime data.
  - There is no `Vec` or `Str` in spec signatures, and no way to view a
    `Vec` or `Str` as a slice.
  - So the human-owned specs cover only the pure core of each module. The
    stateful interfaces are frozen by the benchmark's own gate, not by
    `specs.lock`.
- [#271](https://github.com/fastc-lang/fastC/issues/271) (2.0). V3 leaves
  a function body unmodelled for four common shapes:
  - the body takes an address with `addr` or `addrm` (any `Vec` access);
  - a call on the right of `&&` or `||`;
  - a name declared twice;
  - a field write through `mref`.

  So no stateful function can carry a proven contract. The reference had
  to move every proved piece into pure helpers.
- **V3 passes with 17 obligations still checked at run time.** Seen on
  the integrated reference (`fastc verify`: 32 proven, 17 runtime). This
  is #245 (safety checks left at run time), already filed, with its fix
  in PR #258.

### Harness (fixed in this PR)

- Codex reports configuration warnings as `error` events. The harness
  counted them as errors, and the substring `429` inside a log
  timestamp as a rate limit. That stopped the first Codex micro-pilot.
  Only events without `severity: warning` count now, with word
  boundaries.
- Concurrent `git worktree add` calls on one repository raced on git's
  lock files. git calls are now serialised and retried.
- The approver key was shared by the run, and two trials created it at
  once. Each trial now has its own key.
- `fastc test` at the project's V3 fails on the other modules' stubs.
  Module checks now run their tests at V2, and the module's own V3 is
  the `prove` step.

### agentvfs and grite

They were not used.

- The merge queue needs branches. Inside an agentvfs 0.1.8 mount,
  `git commit` fails (agentvfs#40), so every fork would have to hand back
  a diff for the orchestrator to apply.
- Worktrees are the guide's no-dependency path, and with four fixed tasks
  there is nothing to claim.
- Nothing new was found in either tool.

## Spend

| | reported (Claude Code) | estimated (Codex) |
|---|---:|---:|
| micro-pilot (fastC, K=4, one trial each; one Codex attempt stopped by the misclassified rate limit) | $2.44 | ~$4.9 |
| pilot (24 trials, including the re-run cell) | $15.80 | ~$13.41 |
| **total** | **$18.24** | **~$18.3** |

The Codex figure is an API-price estimate. The login is a ChatGPT plan,
so no per-token charge was made.

## Plan for the full run (before 2.0)

**When:** just before the 2.0 release, on the release candidate. Run it
on a quiet machine, so that wall time means something.

**What to change first:**

- **Make the task harder, so the result is not 22/24 correct everywhere.**
  - Add a fifth and sixth module (K=6): a snapshot/restore module with a
    binary format, and a TCP front end on `net`.
  - Add a second spec change that conflicts with an in-flight branch, so
    two agents have to coordinate through the merge queue.
  - Raise the fuzz count to 1,000 streams.
- **Re-run with the fastC fixes, if they land.**
  - #268: put `@panics(never)` back on the specs.
  - #270: move the stateful interfaces into `specs/`.
  - #271: contracts on the stateful API at V3.

  The pilot's numbers are the "before" picture.
- **Pre-register the analysis.** The primary outcome is correct
  integrated systems per cell, with Wilson 95% intervals. Secondary
  outcomes are cost per correct system, valid spec requests, gate
  rejections by cause, and the K=4/K=1 wall-time ratio.
- Run `pdev.py mutants` on the release candidate. It is free.

**Size and cost:** 3 languages x 2 agents x K in {1, 4} x **N = 5** = 60
trials.

- At the pilot's mean of $1.22 per trial, that is about $73.
  - Claude Code's share is about $40 reported; the rest is the Codex
    estimate.
  - Allow about $90 for retries and fix cycles.
- N = 10 for the two fastC K=4 cells, the headline comparison, adds 20
  trials and about $40.
- The harder variant (K=6, larger fuzz) should cost about 1.5x per trial:
  about $110 to $135 for N = 5.
- Wall time is about 2.5 hours at four agents at once.

```bash
python3 -I benchmarks/parallel-dev/pdev.py run --langs fastc c rust \
    --agents claude codex --modes 4 1 --trials 5 --out /tmp/pdev-full
python3 -I benchmarks/parallel-dev/pdev.py mutants
```

## Caveats

- N = 2. A 2/2 cell has a 95% Wilson interval of 34% to 100%.
- One project, written by the benchmark's author. The interface is
  equally detailed in all three languages, but fastC's is shaped by what
  its spec files can express (#270).
- The task may be too easy for these agents. Beyond the spec change, the
  hidden tests found nothing in 24 integrated programs, so the
  comparison rests on cost, time, and what the gates would have caught
  (the mutants).
- The maintainer is simulated and approves at once. A request is
  "valid" when it names the delta problem.
- Wall times come from a heavily loaded shared machine.
- Transcripts, gate outputs and event logs were kept locally and are not
  committed.
