# Parallel agents: one work order, one workspace

Use this when several agents work on one fastC project at once, or one agent
tries several approaches. The unit of work is a **work order**: one approved
spec function to implement (`fastc plan`). Each order gets its own copy of the
project: an [agentvfs](https://github.com/tokenshore/agentvfs) fork when
`avfs` is installed, a git worktree otherwise. The rules are the same either
way.

## The workflow (2.0)

```text
plan -> claim (grite) -> fork or worktree -> verify --only loop -> merge-gate -> hand back -> merge queue
```

1. **Pick an order.** `fastc plan --json` (MCP: `plan`) lists every order:
   its `id`, `approved_hash`, the `files` it touches, its `dependencies`,
   its `status` and its `gate`. Take an unfinished one (`stub` or
   `unimplemented`) whose dependencies are `done`. Two orders that share a
   file (two spec functions in one module) are usually one assignment.
2. **Claim it** before you edit anything (grite, below):
   `grite lock acquire order:<id> --ttl 3600`. Exit 4: someone else has it;
   pick another.
3. **Work in your own copy, on your own branch**, named after you and the
   order with `::` written as `-`: branch `agent/<you>/<order>`, fork
   `<project>-<you>-<order>`.
4. **The loop is the order's gate**: `fastc verify --level V3 --only <id>`
   after every edit (details: `fastc prove --output-format json`). It checks
   the implementation, its callees and the tests that call it, at V3.
5. **Before handing back**: `fastc merge-gate --base <base> --order <id>`
   (MCP: `merge_gate`). It fails when anything in `specs/`, `specs.lock` or
   `fastc.toml` changed, an approval changed without a sign-off, a contract
   in a file you changed got weaker or a check was switched off (`@verify`
   lowered, `@stub` or `unsafe` added, `@implements` removed, `extern`
   added), a finished order fails its gate, or a test that reaches no stub
   fails. Fix the implementation; never the spec, never a contract.
6. **Hand back** by committing on your branch (git works inside an agentvfs
   mount); the orchestrator fetches it and runs the same gate on the merged
   tree. Release the claim afterwards.

## The rules

1. **One workspace per order.** Never let two agents edit the same copy.
2. **Claim before you start** (when the project uses grite).
3. **Checkpoint before a risky edit** (a refactor, a change to a function
   other functions call, anything you may want to undo).
4. **Disproved, weakened or a gate failure: roll back, don't weaken.** Restore
   the checkpoint and try a different fix. Never make a check pass by
   weakening an `@ensures`, loosening a callee's `@requires`, lowering
   `@verify`, or removing an `@implements`, `@example` or `@panics(never)`.
5. **Never touch `specs/`, `specs.lock` or `fastc.toml`**, and never run
   `fastc spec approve`. If the spec looks wrong, file a spec-change request
   (below) and stop work on that order.
6. **Unfinished functions are `@stub`** (since 1.6): other orders' code that
   isn't written yet. Their `@panics(never)` is deferred and tests that reach
   them wait, so you can build and test below V3; a V3 build of the whole
   project fails until every stub is gone. Never add `@stub` to your own
   order's functions to pass.
7. **Done means `fastc merge-gate` passes in your copy.** Your green run is
   evidence, not the decision: the merge queue re-runs it on the merged tree.

## With agentvfs

The orchestrator sets up one vault for the project, warms a shared proof
cache from it, and forks it per order. agentvfs needs FUSE (`mount`, `proxy`);
build it from source (agentvfs main), where FUSE is on by default and
`git commit` works in a mount.

```bash
# Orchestrator, once: the project as a vault, and a trusted proof cache.
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared"
(cd project && fastc prove --output-format json > /dev/null)
avfs vault create project-base --no-use
avfs --vault project-base import -r project /

# Orchestrator, per order: a fork, mounted where the agent will work.
avfs vault fork project-base project-ada-mathx-dist
mkdir -p /tmp/project-ada-mathx-dist
avfs mount project-ada-mathx-dist /tmp/project-ada-mathx-dist
```

The agent works in the mount with its own file tools, the shared cache
read-only, on its own branch:

```bash
cd /tmp/project-ada-mathx-dist
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1
git checkout -b agent/ada/mathx-dist
avfs --vault project-ada-mathx-dist checkpoint save before-refactor
fastc verify --level V3 --only mathx::dist
# disproved, a weakened spec, or the gate fails: undo everything since then
avfs --vault project-ada-mathx-dist checkpoint restore before-refactor
fastc merge-gate --base main --order mathx::dist
git add -A && git commit -qm "mathx::dist"
```

The orchestrator fetches the branch from the mount, runs the gate on the
merged tree in its own checkout, and deletes the fork:

```bash
git fetch /tmp/project-ada-mathx-dist agent/ada/mathx-dist:agent/ada/mathx-dist
git checkout --detach main && git merge --no-ff agent/ada/mathx-dist
fastc merge-gate --base main --order mathx::dist && git branch -f main HEAD
avfs unmount /tmp/project-ada-mathx-dist
avfs vault delete project-ada-mathx-dist -y
```

`avfs --vault <fork> proxy exec --json -- fastc prove --output-format json`
runs one command through the fork's boundary and reports it as JSON (read
`result.exit_code` and `result.stdout`). Known limits, so they don't surprise
you:

- Two `proxy exec` calls on one vault within the same second fail with
  `UNIQUE constraint failed: snapshots.name` (agentvfs#37). Wait a second,
  or run `fastc` directly in the mounted directory.
- `changed_files` is always empty for edits made through the mount
  (agentvfs#36). Use `git status` or the gate's `changed` list.
- `proxy exec` mounts a vault a second time even while it is mounted
  elsewhere; don't run it on a fork that is mounted for an agent.
- The proxy's policy is built in: it cannot deny writes to `specs/` or deny
  `fastc spec approve`. It doesn't protect the spec gate; the merge gate does.

## Without agentvfs: git worktrees

The same workflow with plain git. The worktree is the fork, a commit is the
checkpoint, and the branch is the hand-back:

```bash
git worktree add ../project-ada-mathx-dist -b agent/ada/mathx-dist
cd ../project-ada-mathx-dist
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1
git add -A && git commit -qm "checkpoint: before refactor"
fastc verify --level V3 --only mathx::dist
git reset --hard HEAD   # roll back to the checkpoint
fastc merge-gate --base main --order mathx::dist
```

## A shared proof cache

`FASTC_CACHE_DIR=<dir>` keeps the proof caches of every copy in one
directory, so a copy re-proves only the functions it changed. The keys are
content addresses and writes are atomic, so copies can share it safely and
never see a verdict for code they don't have. Two modes:

- **Read-write** (`FASTC_CACHE_DIR` only): every copy reads and writes it. Use
  it when every writer is trusted the same, such as one person's worktrees or
  CI.
- **Read-mostly** (`FASTC_CACHE_READONLY=1` as well): `fastc` reads it after a
  miss in the copy's own `.fastc/cache` and writes only there. Use it for
  agents. Anyone who can write the directory can plant a verdict, so make it
  writable only by the orchestrator.

`fastc cache info` shows the shared directory as scope `shared`.

## Orders, claims and spec-change requests with grite

[grite](https://github.com/tokenshore/grite) keeps issues and locks in the
repository's git refs (`refs/grite/*`), so they work offline and survive
sessions. The commands below are grite 0.5.4's. `fastc plan --grite --apply`
(run by the orchestrator in the main checkout) files one issue per unfinished
order, labelled `fastc-order`, `order:<id>` and `spec:<hash>`, and closes the
issues of finished orders and of superseded spec versions.

**Run grite from the main checkout.** Git worktrees share its refs, so grite
works in them as is. An agentvfs fork holds a *copy* of `.git`: grite run in
the fork writes to the copy (it has no `-C` option and ignores `GIT_DIR`), and
a claim made there is invisible to every other agent. Locks are advisory and
per actor: use your own (`grite actor init --label <you>`, then `--actor <id>`).

```bash
cd "$MAIN"   # the main checkout, not your fork
grite issue list --label fastc-order --state open
grite --actor "$ME" lock acquire order:mathx::dist --ttl 3600   # exit 4: taken
# ... work in your copy, run the gate, hand back ...
grite --actor "$ME" issue comment "$ISSUE" --body "merge-gate passes on agent/ada/mathx-dist"
grite --actor "$ME" lock release order:mathx::dist
```

Comments written in a fork by mistake are not lost: from the main checkout,
`git remote add ada-fork /tmp/project-ada-mathx-dist` and
`grite sync --pull --remote ada-fork` merge them.

Turn `fastc` findings into issues instead of working around them. A
disproved obligation, with its ID and counterexample:

```bash
fastc prove --output-format json \
  | jq -c '.obligations[] | select(.status == "disproved")' \
  | while read -r ob; do
      grite issue create --json --label fastc --label disproved \
        --title "disproved $(jq -r '"\(.id) in \(.function)"' <<< "$ob")" \
        --body "$(jq -r '"goal: \(.goal)\ncounterexample: \(.counterexample)\n\(.reason)"' <<< "$ob")"
    done
```

A spec gap (a mutant `fastc mutate` could not kill) and a misleading-contract
lint from `fastc review`:

```bash
fastc mutate src/clamp.fc --json \
  | jq -c '.functions[] | .function as $f | .mutants[] | select(.outcome == "survived") | {f: $f, id, description, diff}' \
  | while read -r m; do
      grite issue create --json --label fastc --label spec-gap \
        --title "spec gap: $(jq -r '"\(.f) survives \(.description)"' <<< "$m")" \
        --body "$(jq -r .diff <<< "$m")"
    done
fastc review src/clamp.fc --json \
  | jq -c '.lints[]' \
  | while read -r l; do
      grite issue create --json --label fastc --label lint \
        --title "$(jq -r '"\(.code) in \(.function): \(.message)"' <<< "$l")"
    done
```

Read the survivors before filing them: some mutants behave exactly like the
original (`x < lo` to `x <= lo` when both branches return `lo`), and those
are not gaps.

When the spec itself is wrong, ask for the change instead of making it. A
person reviews it, edits `specs/` and runs `fastc spec approve`:

```bash
grite issue create --json --label spec-change --label needs-human \
  --title "spec change: clamp::clamp" \
  --body "Clause, counterexample, and the change I would make, and why."
```

Store what you learn for later sessions as an issue labelled `memory`.
