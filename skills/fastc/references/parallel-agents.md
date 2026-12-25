# Parallel agents: one workspace per task

Use this when several agents work on one fastC project at once, or one agent
tries several approaches. Each task gets its own copy of the project: an
[agentvfs](https://github.com/tokenshore/agentvfs) fork when `avfs` is
installed, a git worktree otherwise. The rules are the same either way.

## Work orders (1.7, unreleased)

For an assigned `fastc plan --json` order, match the ID and approved hash
before editing. Claim the task, check its dependencies and coordinate edits
to shared files. Run the order's gate, for example
`fastc verify --level V3 --only frame::payload_end`, before handing back
the diff. A static `done` status alone cannot confirm test results.
That gate is for your own loop: it checks one order in your copy, not the
specs or approvals against the base, so it is not a merge gate (a weakened,
re-approved spec passes it). The coordinator runs the merge gate below.

## The rules

1. **One workspace per task.** Never let two tasks edit the same copy.
2. **Claim before you start** (when the project uses grite): take a lock on
   the task so another agent picks something else.
3. **Checkpoint before a risky edit** (a refactor, a change to a function
   other functions call, anything you may want to undo).
4. **The loop is `fastc prove --output-format json`**, run after every edit,
   through the workspace boundary (`avfs proxy exec -- ...`) when you have one.
5. **Disproved, weakened or a gate failure: roll back, don't weaken.** Restore
   the checkpoint and try a different fix. Never make a check pass by
   weakening an `@ensures`, loosening a callee's `@requires`, lowering
   `@verify`, or removing an `@implements`, `@example` or `@panics(never)`.
6. **Never touch `specs/`, `specs.lock` or the gate keys of `fastc.toml`**
   (`[specs]`, `[verification]`, `[lints]`), and never run
   `fastc spec approve`. If the spec looks wrong, file a spec-change request
   (below) and stop work on that task.
7. **Done means the gate passes in your workspace**: `fastc build --level V3`,
   `fastc spec check` and `fastc test`. Other tasks' unfinished functions are
   marked `@stub` (since 1.6): their `@panics(never)` is deferred, so you can
   build and test below V3, and V3 fails only on those stubs (check that it
   names nothing of yours, or `fastc prove --level V3 --function m::f` your
   functions). Never add `@stub` to your own task's functions to pass. Then hand back a diff. Whoever merges
   re-runs the gate on the merged tree; your copy's green build is evidence,
   not the decision.

## With agentvfs

The person or script orchestrating the agents sets up one vault for the
project, warms a shared proof cache from it, and forks it per task.
`avfs` must be built with `--features fuse` for `mount` and `proxy`.

```bash
# Orchestrator, once: the project as a vault, and a trusted proof cache.
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared"
(cd project && fastc prove --output-format json > /dev/null)
avfs vault create project-base
avfs --vault project-base import -r project /

# Orchestrator, per task: a fork, mounted where the agent will work.
avfs vault fork project-base task-42
mkdir -p "/tmp/task-42" && avfs mount task-42 /tmp/task-42 &
```

The agent then works in `/tmp/task-42` with its own file tools, and runs
commands through the proxy with the shared cache read-only, so a fork can
read the trusted proofs but never write a verdict another fork will read:

```bash
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1
avfs --vault task-42 checkpoint save before-refactor
avfs --vault task-42 proxy exec --json -- fastc prove --output-format json
# disproved, a weakened spec, or the gate fails: undo everything since then
avfs --vault task-42 checkpoint restore before-refactor
```

Read `result.exit_code` and `result.stdout` (the `fastc` report) from the
proxy's JSON. Known limits of agentvfs 0.1.8, so they don't surprise you:

- Two `proxy exec` calls on one vault within the same second fail with
  `UNIQUE constraint failed: snapshots.name` (agentvfs#37). Wait a second,
  or run `fastc` directly in the mounted directory.
- `changed_files` is always empty for edits made through the mount
  (agentvfs#36). Use `diff` (below) to see what changed.
- The proxy's policy is built in: it cannot deny writes to `specs/` or deny
  `fastc spec approve`. It doesn't protect the spec gate; the merge step does.

Hand the work back as a diff against the base, and refuse it if it touches
the spec or the gate:

```bash
avfs --vault task-42 export -r / /tmp/out-42
avfs --vault project-base export -r / /tmp/base-42
diff -ruN -x .fastc -x build /tmp/base-42 /tmp/out-42 > task-42.patch || true
if grep -E '^\+\+\+ /tmp/out-42/(specs/|specs\.lock|fastc\.toml)' task-42.patch; then
  echo "task-42 changes the spec or the gate: needs a human" >&2
fi
```

The orchestrator applies the patch to the main checkout and runs the gate
there, then deletes the fork: `fusermount3 -u /tmp/task-42` (`umount` on
macOS) and `avfs vault delete task-42 -y`.

## Without agentvfs: git worktrees

Everything above works with plain git. The worktree is the fork, a commit is
the checkpoint, and `git diff` is the hand-back:

```bash
git worktree add ../task-42 -b task-42
cd ../task-42
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1
git add -A && git commit -qm "checkpoint: before refactor"
fastc prove --output-format json
git reset --hard HEAD   # roll back to the checkpoint
```

Before merging, the orchestrator runs the merge gate on the branch, with the
base branch as the reference (`verify --only` is not enough; a single
merge-gate command that runs these is planned for 2.0):

```bash
fastc spec check --since main   # approvals unchanged, or signed by a human approver
git show main:specs/port.fcs > /tmp/base.fcs   # each changed spec file
fastc diff /tmp/base.fcs specs/port.fcs --deny-weakening
fastc verify --level V3         # the whole project: check, prove, build, test
```

## A shared proof cache

`FASTC_CACHE_DIR=<dir>` keeps the proof caches of every copy in one
directory, so a fork re-proves only the functions it changed. The keys are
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

## Tasks, claims and spec-change requests with grite

[grite](https://github.com/tokenshore/grite) keeps issues and locks in the
repository's git refs (`refs/grite/*`), so they work offline and survive
sessions. The commands below are grite 0.5.4's. Git worktrees share the main
repository's refs, so grite works in them as is; an agentvfs fork holding a
copy of `.git` is a separate repository, so run grite with the main checkout
as the working directory. Locks are advisory and per actor: give each agent
its own actor (`grite actor init --label agent-42`, then `--actor <id>`).

```bash
grite lock acquire issue:"$ISSUE" --ttl 3600   # exit 4: someone else has it
grite issue label add "$ISSUE" --label agent:in-progress
# ... work, prove, hand back ...
grite issue comment "$ISSUE" --body "V3 passes in task-42; patch handed back"
grite lock release issue:"$ISSUE"
```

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
