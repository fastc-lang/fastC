# The native parallel workflow: results (2026-12-25)

Part of [#232](https://github.com/fastc-lang/fastC/issues/232). The pilot
(RESULTS-pilot.md) ran real agents through a merge queue the benchmark
built itself. This run uses the workflow fastC now ships:

- `fastc plan` for the work orders;
- `fastc plan --grite --apply` for one grite issue per order;
- grite locks for claims;
- one agentvfs fork (or git worktree) per agent;
- `fastc merge-gate` as the agents' self-check and as the merge queue's gate.

The agents are scripted (`native.py`), so this measures the workflow and the
gate, not an agent. Nothing here is paid.

## What was run

- **Toolchains:**
  - fastC: branch `feat/2.0-parallel-agents`.
  - agentvfs: main at `f0fbd2f` (crate 0.1.8), built from source with its default features (FUSE).
  - grite: 0.5.4, built from source.
  - Z3 5.5.0, gcc 13.3, Linux 7.0.
- **Machine:** 24 cores, shared with other builds. Load average was 30 to 50, so wall times are noisy.
- **Commands:**
  - `python3 -I benchmarks/parallel-dev/native.py run --out DIR --sandbox avfs` (agentvfs and grite);
  - `... --sandbox worktree` without grite on PATH (worktrees and `grite_stub.py`, what CI runs);
  - `python3 -I benchmarks/parallel-dev/pdev.py mutants`.

## The workflow, end to end

The project is minikv after spec change 1, with every unfinished function
marked `@stub`. It has 8 work orders in 4 modules. Four scripted agents run
at once, one per module. Three of them first submit a wrong attempt.

| | agentvfs + grite 0.5.4 | worktrees + grite_stub.py |
|---|---|---|
| work orders (`fastc plan`) | 8, all `stub` | 8, all `stub` |
| issues created by `fastc plan --grite --apply` | 8 | 8 |
| agents whose claims succeeded | 4 / 4 | 4 / 4 |
| claim of an order another agent holds | refused (exit 4) | refused (exit 4) |
| submissions to the merge queue | 7 | 7 |
| rejected by `fastc merge-gate`, each by the expected check | 3 | 3 |
| merged | 4 | 4 |
| final `fastc merge-gate --full --sanitize` | pass | pass |
| hidden tests failed (scenarios + fuzz streams) | 0 / 239 | 0 / 79 (20 fuzz streams) |
| issues closed by the final `--apply` / left open | 8 / 0 | 8 / 0 |
| workspace creation (fork + mount + branch / worktree), ms | 105 to 471 | 24 to 47 |
| `fastc merge-gate` in the queue, s | 1.4 to 10.9 | 1.8 to 15.1 |
| wall, s | 80 | 94 |

| agent | first attempt | merge-gate | checks that failed |
|---|---|---|---|
| codec | weakens `apply_delta`'s spec and re-approves `specs.lock` with its own key | reject | `approvals`, `protected-files`, `orders` |
| proto | lowers `parse_command` to `@verify(V2)` | reject | `contracts` |
| guard | the refill-carry defect (mutant `carry-not-reset`) | reject | `orders` (V3 disproves `refill_carry`), `tests` |
| store | correct | pass | - |
| codec, proto, guard | correct (second attempt) | pass | - |

Notes:

- **Each agent self-checked first.**
  - Every wrong attempt failed `fastc merge-gate` in the agent's own copy before it reached the queue.
  - `fastc verify --only` alone passed the lowered `@verify` attempt, because the order itself is still proven.
  - So the order's gate is the loop, and the merge gate is the hand-back check.
- **Hand-back in agentvfs.** A fork holds a copy of `.git`. Since agentvfs fixed rename (#40, on main), `git commit` works in the mount, and the orchestrator runs `git fetch <mount> agent/<module>`.
- **Claims in agentvfs.** The agents claim from the main checkout. grite has no `-C` option and ignores `GIT_DIR`, so grite run inside a fork writes to the fork's copy of the refs, and the other agents never see that claim (below).
- **Concurrent claims.** The racing claim was refused by grite's daemon. In a separate check, two actors claimed one order at the same instant: exactly one won, and the other got exit 4.

## Mutants: the native gate against the pilot's gates

`pdev.py mutants` plants each of 12 defects in the reference after spec
change 1. The new column runs `fastc merge-gate --base stubbed` on the same
tree, with the stubbed modules as the base.

| mutant | module | fastC per-module gate (as in the pilot) | fastC `merge-gate` | C gate | Rust gate | hidden fails fastC / C / Rust |
|---|---|---|---|---|---|---|
| CR kept as part of the last argument | proto | pass | pass | pass | pass | 174 / 174 / 174 |
| key limit 31 instead of 32 | proto | pass | pass | pass | pass | 200 / 200 / 200 |
| leading zeros accepted | codec | **reject** | **reject** (tests) | **reject** | **reject** | 199 / 199 / 199 |
| `digit_step` rejects 4294967295 | codec (spec) | **reject** | **reject** (orders, tests) | **reject** | **reject** | no binary / 208 / 208 |
| `apply_delta` rejects 4294967295 | codec (spec) | **reject** | **reject** (orders, tests) | pass | pass | no binary / 104 / 104 |
| 65 keys fit | store | **reject** | **reject** (tests) | **reject** | **reject** | 2 / 2 / 2 |
| keys compared without case | store | pass | pass | pass | pass | 171 / 0 / 149 |
| lockout at the 4th failure | guard | **reject** | **reject** (tests) | **reject** | **reject** | 18 / 18 / 18 |
| a wrong AUTH keeps the session | guard | pass | pass | pass | pass | 165 / 165 / 165 |
| carry not reset when the bucket fills | guard (spec) | **reject** | **reject** (orders, tests) | pass | pass | no binary / 38 / 38 |
| `carry + ms` in 32 bits | guard (spec) | **reject** | **reject** (orders, tests) | pass | pass | no binary / 50 / 50 |
| a token taken from an empty bucket | guard | **reject** | **reject** (tests) | **reject** | **reject** | 116 / 116 / 116 |
| **caught before merge** | | **8 / 12** | **8 / 12** | **5 / 12** | **5 / 12** | |

- **Same defects as the pilot's gate.** The native gate rejects exactly the 8 the pilot's hand-built fastC gate rejected, without benchmark-specific code:
  - the 4 spec'd defects fail `orders`: V3 disproves the order's gate;
  - the 4 others fail `tests`: the public tests that reach no stub.
- **Same 4 escapes as every language.** Every language's gate misses the same 4 defects, in code no contract and no public test pins down. Only the hidden integration tests catch them.
- **Rust's case-insensitive store** fails 149 hidden cases here and 150 in the pilot. Its `HashMap` iteration order is random, so the count varies by one between runs.

## What breaks, and what to ask the tools for

These are findings from running the tools, not filed issues. The issue texts below are proposals for the owner.

### agentvfs (main at f0fbd2f)

| | Status |
|---|---|
| #35: no `mount`/`proxy` in the default build | **fixed on main** (FUSE is a default feature on Unix); not in a release (latest tag v0.1.3) |
| #40: `rename` onto an existing file fails, so `git commit` fails in a mount | **fixed on main** (`9e3adf1`); not in a release |
| #36: `proxy exec` `changed_files` always empty for mount edits | still open, reproduced |
| #37: a second `proxy exec` within one second fails (`UNIQUE constraint failed: snapshots.name`) | still open, reproduced (third call of three in a row) |
| #38: `--timeout` returns `InvalidInput` instead of a result with `timed_out: true` | still open, reproduced |
| new: `proxy exec` on a vault that is already mounted creates a second writable mount | `avfs mount` refuses a second writer; the proxy does not check |

Proposed issues:

1. **A release with #35 and #40.** These two fixes are what make agentvfs forks usable as git branches. Until a release contains them, users have to build from source.
2. **`proxy exec` should respect the single-writer rule.** If the vault is live-mounted, refuse the call, or run the command in the existing mount, as `avfs mount` already does for a second writer.
3. **A per-vault path and command policy (still the blocker for a policy-enforced spec gate).**
   - Deny writes to `specs/**`, `specs.lock` and `fastc.toml` in the FUSE layer (`EACCES` for every writer).
   - Deny the argv `fastc spec approve`.
   - With these, the local gate becomes access control for agents confined to the mount. The merge gate stays the decision.

### grite 0.5.4

- **Works:**
  - issues, labels (including `order:a::b`), comments and close;
  - one actor per agent;
  - locks: concurrent claims of one resource give exactly one winner (exit 4 for the others);
  - `grite init` leaves the AGENTS.md section of `fastc new --parallel-agents` alone;
  - `grite sync --pull --remote <fork>` merges events written in a fork.
- **Breaks in agentvfs forks:**
  - grite has no `-C`/`--repo` option and ignores `GIT_DIR`, so in a fork (a copy of `.git`) it silently reads and writes the copy;
  - a claim made there is invisible to everyone else;
  - with the daemon running, `GIT_DIR=<main>/.git grite ...` from another directory fails with `ipc_error: Worker response channel dropped`.
- **Known, still there:**
  - `--no-daemon` while the daemon runs gives `db_busy` (exit 5);
  - the daemon is one per user, shared by every repository.

Proposed issues:

1. **`grite -C <path>` (or honour `GIT_DIR`/`GIT_COMMON_DIR`)**, so an agent in a fork can claim against the shared repository.
2. **Warn when the repository looks like a copy** (an agentvfs fork, or a `.git` whose `origin` is a local path that holds the same `refs/grite/wal`). Today locks taken there are silently local.
3. **The `ipc_error` with `GIT_DIR` from another working directory**: the daemon should resolve the repository the same way the CLI does, or refuse with a clear message.
4. **A batch or `--if-missing` mode for `issue create`** (idempotent creation keyed by a label). `fastc plan --grite --apply` does this itself today, with one `issue list` call and parsing.

### brat

Not re-evaluated. The earlier finding stands: it expects a `gritee` binary, and its merge gate reads GitHub check runs only. It could sit in front of `fastc merge-gate` in CI later.

## Reproducing

```bash
cargo build --release -p fastc
python3 -I benchmarks/parallel-dev/native.py run --out /tmp/pdev-native             # avfs if usable
python3 -I benchmarks/parallel-dev/native.py run --out /tmp/pdev-wt --sandbox worktree
python3 -I benchmarks/parallel-dev/pdev.py mutants
python3 -I benchmarks/parallel-dev/test_pdev.py                                     # what CI runs
```

`PDEV_GRITE` and `PDEV_AVFS` pick the tools. Without grite, `grite_stub.py`
stands in: it implements the commands and JSON the workflow uses, so fastC's
side of the protocol is tested, not grite.
