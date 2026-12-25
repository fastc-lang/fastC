# Parallel agents

How to let several coding agents build one fastC project at once, each in
its own copy, without letting any of them weaken the specification. The
fastC Agent Skill carries the agent's side of this
(`skills/fastc/references/parallel-agents.md`); this page is the
orchestrator's side. Work orders are available since 1.6; `fastc merge-gate`,
`fastc plan --grite --apply` and the MCP tools `plan` and `merge_gate` since
2.0 (unreleased).

## The model

```text
approved specs -> fastc plan -> one grite issue per order -> claim -> fork or worktree
  -> fastc verify --only loop -> fastc merge-gate -> branch -> merge queue (fastc merge-gate) -> --full
```

- **The specification is the coordination point.** People write and approve
  the specs (`specs/*.fcs`, `specs.lock`). Each approved spec function is a
  work order: `fastc plan` lists them with the files each touches, its
  dependencies and its gate.
- **One copy per order.** Two agents never edit the same copy. An agentvfs
  fork or a git worktree, on a branch per agent and order.
- **Claims are locks.** An agent claims an order with
  `grite lock acquire order:<id>` before it starts.
- **Unfinished work is marked.** Every function not written yet is `@stub`,
  so a build below V3 works while others are still writing theirs, and the
  gate can tell unfinished work from broken work.
- **The spec is out of the agent's reach.** Agents never edit `specs/`,
  `specs.lock` or `fastc.toml`, and never run `fastc spec approve`. When a
  spec looks wrong they file a request.
- **The merge decides.** An agent's green gate in its own copy is evidence.
  The merge queue merges one branch at a time and runs
  [`fastc merge-gate`](../cli/merge-gate.md) on the merged tree.

## Status of the tools (tested 2026-12-25)

| Tool | Version tested | Usable for N agents on one repository? |
|---|---|---|
| [agentvfs](https://github.com/tokenshore/agentvfs) | main at `f0fbd2f` (crate 0.1.8), built from source | **Yes, as isolation and rollback.** Forks, mounts and checkpoints work, and since `9e3adf1` git works inside a mount (agentvfs#40 is fixed on main), so each fork is a branch the orchestrator fetches. FUSE is a default feature on main (agentvfs#35 fixed on main). No release contains these fixes yet (latest tag v0.1.3): build from source. Not access control. |
| [grite](https://github.com/tokenshore/grite) | 0.5.4 (release) | **Yes, for issues and claims.** Concurrent claims of one order give exactly one winner (exit 4 for the others). It must run in the main checkout or a worktree: it has no `-C` option and ignores `GIT_DIR`, so in a fork it silently uses the fork's copy of `.git`. |
| git worktrees | any | **Yes.** The no-dependency path; grite works in them as is. |

The benchmark `benchmarks/parallel-dev/native.py` runs this whole workflow
with four scripted agents, in agentvfs forks with grite 0.5.4 or in
worktrees with a grite stand-in; CI runs the worktree variant. Results:
`benchmarks/parallel-dev/RESULTS-native.md`.

## 1. Prepare the repository

From a trusted checkout, with the specs approved:

```bash
fastc plan                    # the orders, their files, dependencies and status
grite init                    # once per repository
fastc plan --grite --apply    # one open issue per unfinished order
```

Unfinished implementations should be `@stub` (a body that returns any value
of the right type is enough). `fastc plan` reports them as `stub`; without
the mark an unfinished body is `failing`, and the merge gate fails on it.

Warm a shared proof cache the agents can read but not write:

```bash
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared"
fastc prove --output-format json > /dev/null
```

## 2. Give each agent an order and a copy

Assign orders whose dependencies are done, grouping dependency cycles.
Check the full `fastc plan` for **Shared files** warnings (unreleased).
Before creating agentvfs forks, group orders linked by `shared_files`
in `fastc plan --json`, including chains: if A shares a file with B and
B shares another with C, give all three to one agent in one fork. Claim
each order and run each gate. Alternatively, merge one order at a time
and refresh the base between forks, or split the module into one file
per order and wire up the imports before forking.

The agent, or
the orchestrator for it, claims them from the main checkout, as its own
grite actor:

```bash
ME=$(grite actor init --label agent-ada --json | jq -r .data.actor_id)
grite --actor "$ME" lock acquire order:mathx::dist --ttl 3600   # exit 4: taken
```

Name the copy and branch after the agent and the order, with `::` written as
`-`: branch `agent/ada/mathx-dist`.

**With agentvfs** (build it from source; it needs FUSE):

```bash
avfs vault create project-base --no-use
avfs --vault project-base import -r project /
avfs vault fork project-base project-ada-mathx-dist
mkdir -p /tmp/project-ada-mathx-dist
avfs mount project-ada-mathx-dist /tmp/project-ada-mathx-dist
cd /tmp/project-ada-mathx-dist && git checkout -b agent/ada/mathx-dist
```

Re-import the base vault (or `git pull` inside a new fork) after merges, so
new forks start from the current integration branch.

**With git worktrees:**

```bash
git worktree add ../project-ada-mathx-dist -b agent/ada/mathx-dist
```

Start the agent in its copy with the shared cache read-only:

```bash
cd /tmp/project-ada-mathx-dist
FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1 claude
```

## 3. The agent's loop

The skill tells the agent to run the order's gate after every edit and the
merge gate before handing back:

```bash
fastc verify --level V3 --only mathx::dist
fastc merge-gate --base main --order mathx::dist
git add -A && git commit -qm "mathx::dist"
```

Over MCP the same are the `plan` and `merge_gate` tools. A dead end is
rolled back (`avfs --vault <fork> checkpoint restore NAME`, or `git reset`),
never fixed by weakening a contract.

## 4. The merge queue

One branch at a time, in a checkout the agents can't write:

```bash
git fetch /tmp/project-ada-mathx-dist agent/ada/mathx-dist:agent/ada/mathx-dist   # from a fork
git checkout --detach main
git merge --no-ff agent/ada/mathx-dist
fastc merge-gate --base main --order mathx::dist && git branch -f main HEAD
```

On a failure, reset (`git reset --hard main`) and send the report back to
the agent. After a merge, release the claim
(`grite --actor "$ME" lock release order:mathx::dist`) and comment on the
issue. When the last order is merged:

```bash
fastc merge-gate --base <the commit before the first merge> --full --sanitize
fastc plan --grite --apply    # closes the issues of finished orders
```

Then unmount and delete the forks (`avfs unmount <dir>`,
`avfs vault delete <fork> -y`) or remove the worktrees.

In CI, run `fastc merge-gate --base origin/main` on every pull request
([merge-gate](../cli/merge-gate.md#in-ci)).

## What the merge gate catches

| The agent... | Check that rejects it |
|---|---|
| edits a spec, or re-approves `specs.lock` with any key | `protected-files`, `approvals` |
| changes `fastc.toml` (gate settings, approvers, dependencies) | `protected-files` (and `approvals` for gate settings) |
| weakens a helper's `@ensures`, strengthens a `@requires` | `contracts` |
| lowers `@verify`, adds `@stub` to finished code, adds `unsafe` or `extern`, drops `@implements` | `contracts` |
| ships a body that breaks its spec | `orders` (V3 disproves it) |
| breaks another, finished order | `orders` |
| breaks a test that reaches no stub | `tests` |

In the benchmark's mutant comparison the gate rejects 8 of 12 planted
defects, against 5 for C's and Rust's gates; the extra 3 are defects in
functions with a spec. Defects in code no contract and no test pins down get
past every language's gate.

## What agentvfs does and doesn't enforce

`avfs proxy exec` applies a built-in policy to the command line: it denies
arguments that look like host paths, asks for approval for networked
commands and checkpoints before every command not on its short read-only
list. The policy is not configurable, so it cannot deny writes to `specs/`
or the command `fastc spec approve`, and it only sees the top-level command
(`sh -c '...'` hides the rest). The agent's own file edits go through the
mount and are not mediated. The proxy runs commands as the same user, so an
agent can reach the base vault and the rest of the file system.

So agentvfs gives cheap isolation between agents and cheap rollback, not
access control. Enforcement is the merge gate, signed approvals and
CODEOWNERS on `specs/`, `specs.lock` and `fastc.toml`. See THREAT_MODEL.md,
holes 12 and 14.

### Known agentvfs issues (main at f0fbd2f)

| Issue | Effect | Workaround |
|---|---|---|
| [#35](https://github.com/tokenshore/agentvfs/issues/35) | Fixed on main (FUSE on by default); no release yet | Build from source |
| [#40](https://github.com/tokenshore/agentvfs/issues/40) | Fixed on main: `rename` replaces, so `git commit` works in a mount; no release yet | Build from source |
| [#37](https://github.com/tokenshore/agentvfs/issues/37) | A second `proxy exec` on a vault within the same second fails (checkpoint name collision) | Wait a second, or run `fastc` directly in the mount |
| [#36](https://github.com/tokenshore/agentvfs/issues/36) | `changed_files` is always empty for edits made through the mount | `git status` in the fork, or the gate's `changed` list |
| [#38](https://github.com/tokenshore/agentvfs/issues/38) | `--timeout` returns an error instead of a result with `timed_out` | Treat a non-JSON reply as a timeout |
| not filed | `proxy exec` mounts a vault that is already mounted elsewhere, as a second writer (`avfs mount` refuses this) | Don't use `proxy exec` on a fork mounted for an agent |

## grite in practice

- **Main checkout only.** Run grite with the main checkout (or a worktree)
  as the working directory. In an agentvfs fork it writes to the fork's copy
  of `.git`: a claim there is invisible to the others. Comments written in a
  fork by mistake can be merged: `git remote add <name> <mount>` and
  `grite sync --pull --remote <name>` in the main checkout.
- **One actor per agent.** Locks are owned per actor
  (`grite actor init --label <agent>`, then `--actor <id>`).
- **The daemon.** grite starts one daemon per user, shared by every
  repository, that exits after 5 idle minutes. Without it a second
  concurrent process gets `db_busy` (exit 5) at once; retry.
  `fastc plan --grite --apply` retries.
- **AGENTS.md.** `fastc new --parallel-agents` writes the agents' grite
  guidance under grite's own `## Grite` heading, so a later `grite init`
  keeps the file.

A spec change is always a request:

```bash
grite issue create --label spec-change --label needs-human \
  --title "spec change: clamp::clamp" --body "clause, counterexample, proposed change"
```

## A shared proof cache

`FASTC_CACHE_DIR` makes every copy share one proof cache, so a copy
re-proves only the functions it changed; `FASTC_CACHE_READONLY=1` makes it
read-mostly for agents. Details, and why the directory must be writable
only by the orchestrator: [Cache](../cli/cache.md#a-shared-proof-cache-fastc_cache_dir).
Keep the directory outside the forks: proof-cache writes inside an agentvfs
mount are several times slower than on a local disk.

## Many runs at once: the agent harness

The agent harness (`benchmarks/agent-harness`) can give every run its own
agentvfs fork, so attempts run in parallel:

```bash
python3 -I benchmarks/agent-harness/harness.py run --agents claude \
  --tasks t1_agent_bug --repeat 10 --jobs 10 --sandbox avfs
```

Each (agent, task) is scaffolded once into a vault; each run gets a fork,
mounted while the agent works and exported to `runs/<cell>/project` for
grading. The default (`--sandbox tempdir`) is unchanged.
