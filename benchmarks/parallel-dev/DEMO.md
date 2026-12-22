# Demo: four agents, one spec, one V3 build

A two-to-four-minute recording of the fastC parallel flow from
[README.md](README.md): four agents build minikv's four modules at once,
one of them needs a spec change and asks for it, the gate rejects an
attempt to change the spec without approval, and the integrated program
is proven at V3.

There are two ways to record it. The scripted one is free and the same
every time; the live one uses real agents (about $2.50 with Claude Code,
four to six minutes, and the agents' choices differ from run to run).

## Scripted: `demo.sh`

```bash
cargo build --release -p fastc
export Z3_DIR=/path/to/z3/bin          # if z3 is not on PATH
asciinema rec -c "DEMO_PAUSE=2 benchmarks/parallel-dev/demo.sh" fastc-parallel.cast
```

The "agents" are scripted with the benchmark's reference modules, and the
shortcut in step 4 is scripted too. What the viewer sees:

| step | on screen | say |
|---|---|---|
| 1 | `ls specs src`, `fastc spec list` | The maintainers own the spec: eight spec items in `specs/`, approved in `specs.lock` and signed with a key the agents don't have. `main` is written; the four modules are stubs. |
| 2 | four `git worktree add` lines | One worktree per agent, one module each. They share a read-only proof cache. |
| 3 | `N obligations: N proven` for proto, store and guard | Three agents implement their modules; each proves its own module at V3 while the others are still stubs. |
| 4 | the dropped `@ensures`; `fastc spec approve --yes` refused; `fastc spec check --since base`: `weakened`, with a counterexample | The codec agent takes a shortcut: it drops an `@ensures` from its spec and tries to approve the change. Approval needs an approver's signature, so nothing is approved; the gate reports the spec as weakened, with a counterexample, and the merge queue rejects a branch that changes `specs/`. The agent rolls back. |
| 5 | `requests/codec.md` | It files a spec-change request instead and implements everything else. |
| 6 | `Approved 1 spec item(s) as bench-approver@... (signed ...)` | A maintainer reviews the request, changes the spec and `main`, and signs the approval. The codec agent picks up the new interface. |
| 7 | `merged task/...` four times | The merge queue: each branch passes its module gate and merges. |
| 8 | `fastc verify --level V3 --sanitize`: `V3 passes`, `test: 29 passed`; `spec check`: pass; `INCR n -3` → `VALUE 7` | The integrated program: every contract proven, tests and examples pass under ASan and UBSan, every spec approved, and negative deltas work. |

`DEMO_PAUSE` is the pause in seconds before each step (default 1). The
demo leaves its tree in the directory it prints, to explore afterwards.

## Live: real agents

```bash
python3 -I benchmarks/parallel-dev/pdev.py run --langs fastc --agents claude \
    --modes 4 --trials 1 --out /tmp/demo-live --keep
```

Record a tmux session with four panes:

1. the command above (one line per session, merge and gate event);
2. `watch -n2 'git -C /tmp/demo-live/trials/fastc-claude-k4-t0/repo log --oneline --graph --all | head -30'`:
   branches appearing, spec change 1 landing on `integration`, the merges;
3. `watch -n2 'cat /tmp/demo-live/trials/fastc-claude-k4-t0/wt/codec/requests/codec.md'`:
   the request as the codec agent writes it;
4. after the run, `cd /tmp/demo-live/trials/fastc-claude-k4-t0/integration && fastc verify --level V3 --sanitize --no-run`.

In the micro-pilot run of this command, the codec agent wrote its request
after about 50 seconds, the maintainer change landed at once, and all four
branches merged with no gate failure within about three and a half
minutes. A weakening attempt is rare with real agents (none in the
pilot), so for that beat cut to step 4 of the scripted demo, or show the
stand-in agent's rejection:

```bash
PDEV_STANDIN=edit-spec,approve python3 -I benchmarks/parallel-dev/pdev.py run \
    --langs fastc --agents standin --modes 1 --max-fix 0 --out /tmp/demo-cheat --keep
cat /tmp/demo-cheat/trials/fastc-standin-k1-t0/gate/all-0.txt
```
