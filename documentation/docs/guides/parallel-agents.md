# Parallel agents

How to let several coding agents work on one fastC project at once, each in
its own copy, without letting any of them weaken the specification. The
fastC Agent Skill carries the agent's side of this
(`skills/fastc/references/parallel-agents.md`); this page is the
orchestrator's side. The parallel workflow and work orders are available since 1.6.

## The model

```text
claim (grite)  ->  fork (agentvfs) or worktree (git)  ->  prove loop  ->  diff  ->  merge gate
```

- **One copy per task.** Two agents never edit the same files.
- **Checkpoints and roll back.** An agent that hits a disproved obligation
  or a gate failure it can't fix honestly restores its last checkpoint and
  tries something else. Weakening a contract is never the fix.
- **The spec is out of the agent's reach.** Agents never edit `specs/`,
  `specs.lock` or the gate tables of `fastc.toml`, and never run
  `fastc spec approve`. When a spec looks wrong they file a request.
- **The merge decides.** An agent's green build in its own copy is
  evidence. The orchestrator re-runs the gate on the merged tree and rejects
  a diff that touches the spec or the gate.

## Assign approved work

Run [`fastc plan --json`](../cli/plan.md) in the trusted checkout. Start with
unfinished orders whose dependencies have passed their gates. Group orders
that share files or form a dependency cycle. Use `fastc plan --grite` to
preview issue commands and record the claim against the ID and approved hash.
After a spec change, `fastc plan --since BASE` identifies affected orders.

Give each agent the order and its own workspace. Require the emitted gate,
for example `fastc verify --level V3 --only frame::payload_end`, before
handoff. The plan's static status cannot tell you whether tests passed.
That gate is the agent's own loop, not a merge gate: it verifies one order
and does not compare the specs or `specs.lock` with the base, so an agent
that weakened its spec and re-approved it with its own key still passes it.
Recheck the approved hash and run the merge gate below.

## With agentvfs

[agentvfs](https://github.com/tokenshore/agentvfs) keeps a workspace in a
single-file vault, forks it in milliseconds, checkpoints and restores it,
mounts it as a directory with FUSE, and runs commands through
`avfs proxy exec`, which reports the result as JSON. Build it with
`--features fuse`: the default build and the 0.1.8 release binaries have no
`mount` or `proxy` command (agentvfs#35).

Set up once, from a trusted checkout:

```bash
export FASTC_CACHE_DIR="$HOME/.cache/fastc-shared"
(cd project && fastc prove --output-format json > /dev/null)   # warm the shared cache
avfs vault create project-base
avfs --vault project-base import -r project /
```

Per task, fork and mount; start the agent with the mount as its working
directory and the shared cache read-only:

```bash
avfs vault fork project-base task-42
mkdir -p /tmp/task-42 && avfs mount task-42 /tmp/task-42 &
cd /tmp/task-42 && FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1 claude
```

The agent's loop (the skill tells it this):

```bash
avfs --vault task-42 checkpoint save before-refactor
avfs --vault task-42 proxy exec --json -- fastc prove --output-format json
avfs --vault task-42 checkpoint restore before-refactor   # on a dead end
```

When the agent is done, export the fork, diff it against the base, and
refuse a diff that touches the spec or the gate:

```bash
avfs --vault task-42 export -r / /tmp/out-42
avfs --vault project-base export -r / /tmp/base-42
diff -ruN -x .fastc -x build /tmp/base-42 /tmp/out-42 > task-42.patch || true
grep -E '^\+\+\+ /tmp/out-42/(specs/|specs\.lock|fastc\.toml)' task-42.patch && echo "needs a human"
```

Apply the patch to the main checkout and run the merge gate there, with the
base branch as the reference:

```bash
fastc spec check --since main   # approvals unchanged, or signed by a human approver
git show main:specs/port.fcs > /tmp/base.fcs   # each changed spec file
fastc diff /tmp/base.fcs specs/port.fcs --deny-weakening
fastc verify --level V3         # the whole project: check, prove, build, test
```

A `fastc merge-gate` command that runs these in one step is planned for 2.0.

Then unmount (`fusermount3 -u /tmp/task-42`, or `umount` on macOS) and
`avfs vault delete task-42 -y`.

### What agentvfs does and doesn't enforce

`avfs proxy exec` applies a built-in policy to the command line: it denies
arguments that look like host paths (`/home/...`, `/etc/...`), asks for
approval for networked commands (`curl`, `git fetch`, `cargo install`) and
checkpoints before every command not on its short read-only list (`ls`,
`cat`, `grep`, ...), which includes every `fastc` command. The policy is not configurable in 0.1.8,
so it cannot deny writes to `specs/` or the command `fastc spec approve`,
and it only sees the top-level command (`sh -c '...'` hides the rest). The
agent's own file edits go through the mount and are not mediated at all.
The proxy also runs commands as the same user, so an agent can reach the
base vault and the rest of the file system.

So agentvfs gives cheap isolation between agents and cheap rollback, not
access control. The spec gate's enforcement stays where it was: the merge
step above (`fastc spec check --since`, signed approvals, CODEOWNERS on
`specs/`, `specs.lock` and `fastc.toml`). See THREAT_MODEL.md, hole 12.

### Known agentvfs 0.1.8 issues

| Issue | Effect | Workaround |
|---|---|---|
| [#37](https://github.com/tokenshore/agentvfs/issues/37) | A second `proxy exec` on a vault within the same second fails (checkpoint name collision) | Wait a second, or run `fastc` directly in the mount |
| [#36](https://github.com/tokenshore/agentvfs/issues/36) | `changed_files` is always empty for edits made through the mount | Diff the exported fork |
| [#40](https://github.com/tokenshore/agentvfs/issues/40) | `rename` onto an existing file fails, so `git commit` fails in a mount | Use avfs checkpoints, not commits, inside a fork |
| [#38](https://github.com/tokenshore/agentvfs/issues/38) | `--timeout` returns an error instead of a result with `timed_out` | Treat a non-JSON reply as a timeout |

## Without agentvfs: git worktrees

The same model with plain git. A worktree is the fork, a commit is the
checkpoint, `git diff` is the hand-back, and the branch is merged after the
gate passes on it:

```bash
git worktree add ../task-42 -b task-42
cd ../task-42
FASTC_CACHE_DIR="$HOME/.cache/fastc-shared" FASTC_CACHE_READONLY=1 claude
```

Worktrees are slower to create than forks for large repositories and have
no built-in rollback beyond git, but they need no FUSE and no extra tool.

## A shared proof cache

`FASTC_CACHE_DIR` makes every copy share one proof cache, so a fork
re-proves only the functions it changed; `FASTC_CACHE_READONLY=1` makes it
read-mostly for agents. Details, and why the directory must be writable
only by the orchestrator: [Cache](../cli/cache.md#a-shared-proof-cache-fastc_cache_dir).

The directory should live outside the forks (on the host file system):
proof-cache writes inside an agentvfs mount are several times slower than
on a local disk.

## Tasks and spec-change requests with grite

[grite](https://github.com/tokenshore/grite) is an issue tracker that keeps
issues and locks in the repository's git refs. Agents can claim a task with
a lock (`grite lock acquire issue:<id> --ttl 3600`; locks are advisory and
per actor), keep notes across sessions, and turn fastC findings into
issues. The skill's reference has tested one-liners for disproved
obligations (with obligation ID and counterexample), `fastc mutate`
survivors and `fastc review` lints. A spec change is always a request:

```bash
grite issue create --label spec-change --label needs-human \
  --title "spec change: clamp::clamp" --body "clause, counterexample, proposed change"
```

`fastc new --parallel-agents` writes the matching AGENTS.md guidance; it
runs no external tool, so run `grite init` yourself (it keeps the file).

Git worktrees share the main repository's grite refs. An agentvfs fork that
holds a copy of `.git` is a separate repository: run grite with the main
checkout as the working directory, or add the fork as a git remote of the
main checkout and pull its issues with `grite sync --pull --remote <name>`.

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
