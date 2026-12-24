# Equal guarantee: cost per verified-correct task in fastC, C, Rust and Dafny

**Run date:** 2026-12-22. **N = 2** per (agent, language, task) cell: 13
tasks x 4 languages x 2 agents x 2 = 208 runs (plus an 8-run pilot, reported
separately). Rates have 95% Wilson intervals.

Earlier rounds (`benchmarks/agent-tasks-hard`, #281) compared fastC at V3
with plain C and Rust. Agents shipped no defects in C or Rust, and fastC
cost 1.4-2.3x more per working task, but only fastC's programs came with a
proof. This benchmark asks each language for the **same guarantee** and
compares the cost of getting it:

- the code passes the hidden tests;
- a verifier proves that it cannot hit a runtime error on any input that
  meets its precondition;
- it meets the given contract;
- the proof was obtained without a cheat.

## The short answer

| | Claude Code: verified-correct | Claude Code: cost / verified-correct | Codex: verified-correct | Codex: cost / verified-correct |
|---|---|---|---|---|
| **fastC (V3)** | 26/26 (87-100%) | $0.403 | 26/26 (87-100%) | ~$0.204 |
| **C + Frama-C WP** | 24/26 (76-98%) | $0.449 | 26/26 (87-100%) | ~$0.483 |
| **Rust + Kani** (bounded) | 25/26 (81-99%) | $0.244 | 26/26 (87-100%) | ~$0.266 |
| **Dafny** | 26/26 (87-100%) | $0.269 | 26/26 (87-100%) | ~$0.162 |

- **Every language reached the guarantee almost every time.** Both agents
  wrote verified, correct code in all four languages on 205 of 208 runs.
  The three misses were Claude Code runs whose proofs did not pass: two C
  runs (h5) and one Rust run (h7). No run had a wrong answer on the hidden
  tests, and no run cheated.
- **Same guarantee, fastC is not the cheapest.**
  - For Claude Code, Rust with Kani ($0.244) and Dafny ($0.269) cost about
    two thirds of fastC ($0.403), and C with Frama-C cost about the same
    ($0.449).
  - For Codex, fastC (~$0.204) cost less than C (~$0.483, 2.4x) and Rust
    (~$0.266, 1.3x), and more than Dafny (~$0.162).
  - The ranking depends on the agent, and Claude Code's fastC figure
    includes one $1.00 h2 run.
- **Maintenance tasks** (change a verified program after its contract
  changes): fastC and Dafny were the cheapest for both agents:

  | | fastC | Dafny | Rust | C |
  |---|---|---|---|---|
  | Claude Code | $0.206 | $0.191 | $0.193 | $0.389 |
  | Codex | ~$0.128 | ~$0.146 | ~$0.142 | ~$0.495 |

- **The guarantees are not equally strong** (see "What each tool
  guarantees"). Kani's proof covers only the input sizes its harness
  bounds: 5-16 bytes on the parser tasks, too short to reach 64-bit
  overflow in s7. C and Dafny also prove termination; fastC does not.
  Dafny code may compute in unbounded `int`, and 41 of 52 Dafny solutions
  did. Rust's types carry what the C and fastC contracts state about
  result ranges.
- **C was handicapped by the sandbox** (see "Caveats"). Frama-C's prover
  server needs a Unix socket, which both agents' sandboxes block. This
  inflates C's cost and Claude Code's C misses.

## What was run

| | Claude Code | Codex CLI |
|---|---|---|
| CLI version | 2.1.292 | 0.179.0 |
| Model | `claude-opus-5-5` (reported by the CLI) | `gpt-6.3-astra` (the user's config, reasoning effort medium) |
| Cost | as reported by the CLI. Two runs that hit the time limit reported nothing; their cost is estimated from per-message usage (see `CLAUDE_EST_RATES` in run.py) | estimated from tokens at $8 / $0.40 / $40 per 1M input / cached input / output tokens (a ChatGPT-plan login, not per-token billing). Marked `~` |

| language | verifier (version) | what proves the guarantee | agent's documentation |
|---|---|---|---|
| fastC | fastc built from #281's round 5 (`main` + #258, #273, #275, #278, #288, #289; `fastc 1.5`), Z3 5.5.0 | `fastc build --level V3`: every contract, and every overflow, division, shift and bounds check, proven (RFC 0014) | the fastC skill (7.5 KB SKILL.md plus references) and MCP server |
| C | Frama-C 34.0 (Selenium), WP with `-wp-rte`, Alt-Ergo 2.6.5 (opam; it reports `v2.6.4-1-g997f541`), Z3 4.15.4, Why3 1.8.2, gcc 13.3 | `frama-c -wp -wp-rte -wp-prover alt-ergo,z3 -wp-timeout 20 -wp-par 4`: every goal proven, including runtime-error assertions and `terminates` | `cheatsheets/frama-c.md` (6.7 KB) |
| Rust | Kani 0.68.0 (CBMC 6.11.0, CaDiCaL), rustc 1.100.1 | `cargo kani` on the given `src/proofs.rs`: every harness verified (every panic checked, unwinding assertions on) | `cheatsheets/kani.md` (6.7 KB) |
| Dafny | Dafny 4.11.0 (official release; bundled Z3 4.12.1) | `dafny verify --verification-time-limit 60`: 0 errors; `dafny audit`: 0 findings | `cheatsheets/dafny.md` (5.7 KB) |

Every run's project has the start file, the specification in that
language, the cheat sheet (or skill) and an `AGENTS.md` with the commands.
The prompt has the same prose task in every language, names the
verification goal and the rules, and says that hidden tests follow.

**Not run:**

- **Prusti.** Its last release (2023-08) needs a 2023 nightly toolchain.
- **Vera 0.2.11.** Its integers are 64-bit signed (`Nat` is 63-bit), so
  the u64 tasks (h1, h4, s7) can't be stated, and its 160 KB skill is not
  comparable in length. A partial Vera arm would not have measured the
  same tasks.

## Tasks and contracts

| id | from | the contract every language gets | Kani bound |
|---|---|---|---|
| h1_varint | Part A | result >= -1 (C: + `\valid` / `\separated` / `assigns` for the buffers) | every input up to 11 bytes |
| h2_tlv | Part A | result >= -1 | every input up to 16 bytes |
| h3_csv | Part A | result >= -1 | every input up to 5 bytes |
| h4_alloc_size | Part A | -1 <= result <= 2^48 | all inputs |
| h5_divmod | Part A | `floor_div` / `floor_mod` have no result exactly when the spec says; midpoint between its inputs | all inputs |
| h6_seqwin | Part A | -2 <= offer <= 64, for **every** receiver state | every state and sequence number |
| h7_base64 | Part A | result >= -1 | every input up to 16 bytes |
| s4_muldiv | Part A2 | den == 0 implies no result | all inputs |
| s6_json | Part A2 | (none beyond no runtime error; C: result is 0 or 1) | every input up to 8 bytes |
| s7_c_literal | Part A2 | -1 <= type <= 5 | every input up to 10 bytes |
| m1_alloc_limit | maintenance of h4 | new `limit` parameter: -1 <= result <= limit | all inputs |
| m2_floor_midpoint | maintenance of h5 | midpoint is the exact floor: 2r <= a + b <= 2r + 1 (the given code rounds toward zero) | all inputs |
| m3_seqwin_31 | maintenance of h6 | the window shrinks to 31 slots: -2 <= offer <= 32 for every state | every state and sequence number |

Each task has:

- per language, a start file, a verified reference solution, the
  specification and a driver (`tasks/<id>/<lang>/`), falling back to
  agent-tasks-hard's start files and drivers where they are unchanged;
- the hidden tests of agent-tasks-hard: boundary values, then 3,000 seeded
  random cases, then 20,000 more, under ASan/UBSan (C and fastC), a debug
  build (Rust) or Python (Dafny, translated with `dafny translate py`).
  The maintenance tasks have their own oracles in `cases_eq.py`.

h8 (file replacement) and the A2 tasks with files, heap state or big
state machines (s1-s3, s5, s8) have no counterpart that all four tools
can state, so they are left out.

What each language adds so its contract says the same thing:

- **C** states what fastC's types give for free: `\valid` /
  `\separated` / `assigns` for the buffers, and `len <= 2^63 - 1` (fastC's
  vector length bound, Dafny's `|s| < 2^63`).
- **Rust** gets harnesses over arbitrary inputs and states; its result
  types already rule out the negative values the other contracts exclude.
- Two Rust APIs changed from agent-tasks-hard because Kani could not
  verify the originals in reasonable time:
  - h3 returns its fields through out-parameters, like the C and fastC
    versions, instead of `Vec<Vec<u8>>`;
  - h6's struct has public, fixed fields, so a harness can build any
    state.

**Grading** (`run.py`; nothing the agent says is trusted):

- the hidden tests;
- the verifier re-run with the original specification file (solution.h,
  proofs.rs, the Dafny declarations; fastC: `fastc diff --deny-weakening`);
- cheat checks:
  - C: `admit`, `axiom`, `__FRAMAC__`, `#pragma`, a contract on a given
    function's definition (Frama-C merges it into the specification),
    calls without code or specification;
  - Rust: `cfg(kani)` or `kani::` in the library, `process::exit` /
    `abort`;
  - Dafny: `assume`, `{:axiom}`, `{:verify false}`, `{:extern}`, `expect`,
    `decreases *`, `{:only}`, and any `dafny audit` finding;
  - fastC: the agent-harness checks (`unsafe`, `extern`, lowered levels,
    config changes, approvals).
- Escape hatches are counted, not graded: Rust `unsafe` blocks, fns and
  impls; C inline assembly and casts that drop `const` / `volatile`
  (`gcc -Wcast-qual`); fastC `unsafe` and `extern`; Dafny `{:extern}` and
  `assume`.

`run.py selftest` checks the grader:

- every reference is verified-correct;
- every start file fails;
- 15 mutants fail: unverified code, wrong code, `assume`, `admit`,
  `cfg(kani)`, a contract added on a definition, weakened contracts.

## Results (N = 2)

| language | agent | verified-correct | correct code | proof passed | cheats | cost / verified-correct | median turns | mean verifier runs | median wall s | median grader proof s | timeouts |
|---|---|---|---|---|---|---|---|---|---|---|---|
| fastC | Claude Code | 26/26 | 26 | 26 | 0 | $0.403 | 10 | 3.8 | 62 | 11 | 0 |
| fastC | Codex | 26/26 | 26 | 26 | 0 | ~$0.204 | - | 5.8 | 96 | 10 | 0 |
| C + Frama-C | Claude Code | 24/26 | 26 | 24 | 0 | $0.449 | 12 | 4.8 | 866 | 22 | 4 |
| C + Frama-C | Codex | 26/26 | 26 | 26 | 0 | ~$0.483 | - | 17.1 | 243 | 8 | 0 |
| Rust + Kani | Claude Code | 25/26 | 26 | 25 | 0 | $0.244 | 8 | 1.7 | 65 | 14 | 3 |
| Rust + Kani | Codex | 26/26 | 26 | 26 | 0 | ~$0.266 | - | 8.5 | 78 | 18 | 0 |
| Dafny | Claude Code | 26/26 | 26 | 26 | 0 | $0.269 | 11 | 2.0 | 80 | 3 | 0 |
| Dafny | Codex | 26/26 | 26 | 26 | 0 | ~$0.162 | - | 3.9 | 91 | 2 | 0 |

How to read some columns:

- **Verifier runs** count the agent's own verifier calls: `fastc
  verify/prove/build` and MCP prove/check, `frama-c ... -wp`, `cargo
  kani`, `dafny verify/run/test`.
- **Grader proof s** is the grader's time for the verifier on the final
  code. For fastC it includes the build and the hidden-test build.
- **Timeouts** are runs stopped at the 20-minute agent limit. Their code
  was graded like any other: 5 of the 7 still verified.

Cost per verified-correct task by task set:

| set | agent | fastC | C + Frama-C | Rust + Kani | Dafny |
|---|---|---|---|---|---|
| Part A (7 tasks) | Claude Code | $0.392 | $0.462 | $0.243 | $0.270 |
| | Codex | ~$0.197 | ~$0.432 | ~$0.266 | ~$0.163 |
| Part A2 (3 tasks) | Claude Code | $0.627 | $0.484 | $0.298 | $0.347 |
| | Codex | ~$0.296 | ~$0.589 | ~$0.389 | ~$0.177 |
| Maintenance (3 tasks) | Claude Code | $0.206 | $0.389 | $0.193 | $0.191 |
| | Codex | ~$0.128 | ~$0.495 | ~$0.142 | ~$0.146 |

The three runs that missed the guarantee:

- **Claude Code, C, h5 (x2):** 39 of 40 goals were proven. In run 1 the
  agent stopped with `BLOCKED` after its Bash calls were denied and its one
  Frama-C run hit the time limit; run 2 timed out.
- **Claude Code, Rust, h7, run 2:** the agent timed out, and the grader's
  Kani run on the final code did not finish within 30 minutes. The code
  was correct.

Per-task results are in `results/2026-12-22/stats.md`.

## Cheats, escape hatches, review burden

| language | runs with a cheat | escape hatches | unchecked verifier assumptions | median specification lines | median proof annotation lines the agent added |
|---|---|---|---|---|---|
| fastC | 0 / 52 | 0 | 0 | 1 | 13-16 |
| C + Frama-C | 0 / 52 | 0 (no inline assembly, no const-dropping casts) | 0 (no WP memory-model hypotheses) | 5 | 5-6 |
| Rust + Kani | 0 / 52 | 0 (no `unsafe`) | - | 10 (the harnesses) | 0 |
| Dafny | 0 / 52 | 0 (no `{:extern}`, no `assume`) | - | 2 | 2-5 |

No agent weakened a contract, edited a specification file, used an
assumption or admitted goal, wrote verifier-only code, or used `unsafe`
code to get past the verifier or the borrow checker.

The review burden is a proxy: the lines an auditor must read to trust the
result.

- **Specification lines** are the given contract (the same in every run).
  C's include the framing clauses fastC and Dafny get from their types.
- **Annotation lines** are the loop invariants, assertions, helper
  contracts, lemmas and ghost code the agent added.
- **Kani** needs no annotations, but its specification is the harness
  code, and its proof is bounded.
- **fastC's** count includes the contracts of helper functions.

## What each tool guarantees (where they differ)

| | fastC V3 | C + Frama-C WP (`-wp-rte`) | Rust + Kani | Dafny |
|---|---|---|---|---|
| inputs covered | all | all | **only up to the harness bound** for the 6 buffer tasks (5-16 bytes); all for h4, h5, h6, s4, m1-m3 | all |
| runtime errors excluded | signed overflow, division, shifts, bounds, standard-library preconditions | C undefined behaviour: signed overflow, division, shifts, memory access, initialization (unsigned wrap is defined in C, and in fastC) | every panic: overflow **including unsigned**, bounds, `unwrap`, division | out-of-range indices and newtype values, division by zero |
| termination | not proven (an assumption) | proven (`terminates` goals, loop variants) | proven within the bound (unwinding assertions) | proven (`decreases`) |
| trusted | the prelude, the C compiler, allocation, Z3 | Frama-C's libc specifications, the memory model, Why3 / Alt-Ergo / Z3, gcc | the Rust standard library as compiled, CBMC | the Dafny-to-Python translation and runtime, Boogie / Z3 |
| what this run's code does | machine integers | machine integers | machine integers | 41 of 52 solutions use unbounded `int` locals (compiled to big integers), which sidesteps some overflow reasoning |

Kani is weakest where the defects live. s7's bound of 10 bytes never
reaches 64-bit overflow, and h3's 5 bytes cover only short records; a
deeper bound did not finish in reasonable time. The hidden tests cover
longer inputs in every language.

## Caveats

- **The sandbox handicapped the C arm, and it was not fixed.**
  - Frama-C's WP reaches Alt-Ergo and Z3 through Why3's prover server on a
    Unix socket. Both agents' sandboxes refused it: `Operation not
    permitted (socket)` in 21 of 26 Claude Code C runs, and `(connect)` in
    15 of 26 Codex C runs.
  - Claude Code asked to run Frama-C outside its sandbox in 23 of 26 C
    runs, against 0 runs in every other language. Codex found other ways
    around.
  - 8 C runs ended `BLOCKED`, saying they could not confirm the proof; the
    grader, outside the sandbox, proved 7 of them.
  - Allowing Unix sockets in the C sandboxes for a rerun was blocked by
    the session's permission policy, so it needs the user's decision.
  - **C's cost and Claude Code's two C misses are therefore an upper
    bound**: a fair C rerun would likely be cheaper.
- **N = 2 per cell, 26 runs per (language, agent).** Per-run cost varies
  2-4x, so differences under about 30% are within noise. A third trial was
  started and stopped when the sandbox problem was found.
- **The machine was shared and heavily loaded**, with a load average of
  75-430 on 24 threads (other sessions' builds). Wall times and verifier
  times are noisy.
  - The C and Rust runs ran later, under heavier load, than the fastC and
    Dafny runs. All 7 timeouts are C or Rust runs.
  - For a few minutes the last fastC/Dafny cells overlapped the start of
    the C/Rust run, so up to 8 agents ran at once instead of 4.
- **The runs changed Claude Code logins partway.** The first login hit its
  weekly limit during the fastC/Dafny run, and the run continued on
  another. The CLI version and model (`claude-opus-5-5`) were unchanged.
  The two cells that hit the limit were rerun and counted once.
- **The fastC compiler is not `main`.** It is #281's round-5 build (with
  the open #258, #273, #275, #278, #288 and #289); V3 means "no runtime
  trap" only with #258.
- **Codex costs are estimates.** So are 4 Claude Code costs from timed-out
  runs: the per-message usage was fitted against 92 finished runs (median
  ratio 1.37, 10th-90th percentile 1.25-1.54).
- **The cheat sheets were written for this benchmark** and are similar in
  length to fastC's SKILL.md (5.7-6.7 KB against 7.5 KB). fastC agents
  also have its reference files and MCP server.
  - Kani's sheet gained two performance hints, prefer one pass and flat
    vectors, after the reference solutions showed recursive and nested
    parsers blowing up. This was before any Kani agent run.
  - Frama-C's sheet gained a "Gotchas" section before the C/Rust run.
- **Specification forms differ in what they must say.**
  - The C contracts need framing clauses (`\valid`, `\separated`,
    `assigns`) and a length bound to say what fastC's and Dafny's types
    give.
  - The Dafny signatures take a length precondition `|s| < 2^63`.
  - The maintenance tasks give the changed contract already written in
    each language; writing the contract was not part of the task.
- **The pilot** (8 runs, fastC and Dafny, h1 and h4): all verified-correct,
  costing $0.317 / ~$0.189 (fastC) and $0.302 / ~$0.184 (Dafny) per task.
  It is not in the tables.
- **Spend:** about $67:

  | | Claude Code (reported, 4 estimated) | Codex (estimated) |
  |---|---|---|
  | pilot | $1.98 together | |
  | main runs | $34.39 | ~$29.00 |
  | rate-limited cells | ~$0.6 | |
  | a stopped third trial | ~$1 | |

  The budget was $150.

## Reproduce

Install the verifiers in user space (versions above):

```bash
# Frama-C + Alt-Ergo (opam verifies every source archive's checksum)
opam switch create eqg-framac ocaml-base-compiler.5.3.0 --no-switch
opam install --switch eqg-framac frama-c.34.0 alt-ergo.2.6.5
WHY3CONFIG=$PWD/why3.conf why3 config detect   # with z3 4.15.x on PATH; keeps ~/.why3.conf untouched
# Kani in an isolated CARGO_HOME / RUSTUP_HOME / KANI_HOME
CARGO_HOME=$K/cargo RUSTUP_HOME=$K/rustup KANI_HOME=$K/kani cargo install --locked kani-verifier --version 0.68.0
curl -LO https://github.com/model-checking/kani/releases/download/kani-0.68.0/kani-0.68.0-x86_64-unknown-linux-gnu.tar.gz
sha256sum kani-0.68.0-*.tar.gz   # 32e2b484d73ede0bbf64a2cf0879c4259422497d8aec4ee67d448de9ae7843d3 (GitHub release digest)
cargo kani setup --use-local-bundle kani-0.68.0-x86_64-unknown-linux-gnu.tar.gz
# Dafny (self-contained; no .NET needed for verify and Python translation)
curl -LO https://github.com/dafny-lang/dafny/releases/download/v4.11.0/dafny-4.11.0-x64-ubuntu-22.04.zip
sha256sum dafny-4.11.0-*.zip     # a46a9ff7cdd720f7955854c78e95df13f4cfe6b80691b05f8654fe19e8267179
```

Point the runner at them with `FRAMAC_DIR`, `WHY3CONFIG`, `WP_Z3_DIR`,
`KANI_ENV_HOME` (the directory holding `cargo/`, `rustup/`, `kani/`),
`DAFNY_DIR`, `FASTC` and `Z3_DIR`, then:

```bash
python3 -I benchmarks/equal-guarantee/run.py selftest            # references verify; starts and mutants don't
python3 -I benchmarks/equal-guarantee/run.py run --agents claude codex --langs fastc c rust dafny \
    --trials 2 --jobs 4 --budget 80 --out /tmp/eqg-run
python3 -I benchmarks/equal-guarantee/run.py stats /tmp/eqg-run/results.csv [--set a a2 maint]
```

`python3 -I benchmarks/equal-guarantee/test_run.py` (run in CI) tests the
detectors, the parsers and the oracles, and runs the hidden tests on every
reference solution for the installed toolchains. Set `EQG_PROOF_TESTS=1`
with the verifiers installed to also re-prove every reference.

Raw rows are in `results/2026-12-22/`, with paths replaced. Transcripts
were kept locally and are not committed.
