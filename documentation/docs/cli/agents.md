# Coding agents: guide, verify and permissions

Since 1.6 the compiler itself carries what a coding agent (Claude Code,
Codex CLI, OpenCode, ...) needs to write fastC, so an agent that never
loads the fastC skill still finds it. The measurements behind these
features are in
[`benchmarks/agent-guidance/ANALYSIS.md`](https://github.com/fastc-lang/fastC/blob/main/benchmarks/agent-guidance/ANALYSIS.md).

## `fastc guide`

```bash
fastc guide              # one page: the loop and the rules that differ from C
fastc guide syntax       # a complete program that compiles, and the syntax rules
fastc guide --list       # every topic
```

The topics are `overview` (the default), `syntax`, `loop`, `stdlib`,
`caps`, `enums`, `contracts`, `tests`, `specs` and `errors`. Each is a section of
the [fastC Agent Skill](https://github.com/fastc-lang/fastC/blob/main/skills/fastc/SKILL.md),
cut out of the copy compiled into the binary, so the guide always matches
the installed compiler. `scripts/check_skill.py` checks that every
`fastc guide` topic prints exactly the skill's section.

After a compile error, `fastc check`, `build`, `run` and `test` print one
line pointing at `fastc guide`; with `--output-format json` the error
report has the same pointer in a top-level `hint` field. The errors agents
make most often (a reserved word such as `ok` as a name, `mut_addr(x)` or
`&x` for `addrm(x)`, `addr` where `addrm` is needed, `v[i]`, `i++`, a call
inside `@assert` or `@invariant`, `return none;`, `vec::new(0)` for a
`Vec[u8]`) carry the exact fix in their help text.

## `fastc verify`

```bash
fastc verify                    # check, prove, build, test, run main
fastc verify --level V3         # prove and build at V3
fastc verify --sanitize         # tests and main with ASan and UBSan
fastc verify -- --flag "two words"  # pass arguments only to main
fastc verify --no-run           # don't run main
fastc verify --output-format json
```

Since 1.6, the prove step warns when it skips SMT because Z3 is missing. At V3 a missing solver stops verification, even for a trivial program. Install Z3 on `PATH` or set `FASTC_Z3` to its executable. For modes using cvc5, use `FASTC_CVC5`.

Inside a project, `fastc verify` runs `fastc check`, `fastc prove`,
`fastc build` (with `--cc` for a program), `fastc test` and the program's
`main` (with a 60 s limit, `--run-timeout` to change it), stops at the
first step that cannot go on, and prints one line per step and only what
needs action:

```text
check: ok
prove: 5 proven, 2 runtime, 0 unknown, 1 disproved; V3 blocked by 1
  PO-08fd54d0c5 fn `payload_end` ensures `result >= offset`: disproved (counterexample buf_len=1 len=4294967295 offset=1 result=0)
    suggestion: @requires(((offset + len) > buf_len) || ((offset + len) >= offset))
verify: failed at prove; fix the first item above, then run `fastc verify` again
What this run guarantees (V2, verification fails):
  ...
```

The prove line counts everything that blocks the level. Since 1.6 that includes the `@panics(never)` claims, failing `@example`s, `@stub`s, `@alloc` and termination claims the verdict lists apart from obligations, and names them (``V3 blocked by 1: @panics(never) of `port::parse_port` ``); a claim that fails only on an obligation already listed is named, not counted again. A `@panics(never)` item is text, not JSON: the claim, one line per site that may trap (an obligation listed above only by its ID), and the help for the first new one:

```text
prove: 12 proven, 2 runtime, 0 unknown, 0 disproved; V3 blocked by 1: @panics(never) of `port::parse_port`
  @panics(never) of `port::parse_port` is not proven; what may trap:
    callee `str::byte_at`: it calls `str::byte_at`, which may trap: it calls `vec::get[u8]`, which checks its arguments on entry (library functions are not verified; they keep their checks)
    help: avoid the call: library functions keep their runtime checks, so they can trap. Read the data another way (a `slice(u8)` and `at(s, i)` under a bound the verifier proves, for example); @panics(never) comes from the spec: if no body avoids the trap, stop and report it to the spec's owner
```

Help in failure output is meant for whoever is fixing the code, often an agent, so since 1.6 it never suggests a shortcut the generated `AGENTS.md` forbids: no "lower this function's level", no "build at V2", no "drop @panics(never)" as a fix, and `allow_runtime_checks` / `allow_unknown` only as the project owner's decision. For a function that implements a spec (`@implements`), which can't add a `@requires` or change its contract, it suggests fixing the body (a guard, a wider type, a loop `@invariant`) or reporting the obligation to the spec's owner. The closing `hint:` names the guide topic for the failure: `fastc guide loop` when it is about a loop (a model through a loop, an invariant), else `fastc guide errors` for proof failures.

`fastc verify --only ID` (a [plan](plan.md) work order) names each failure by file and line, module and spec files included (`src/port.fc:5:`; before 1.6, `<input>:1:`), with its help. It is for the agent's own loop, not a merge gate: it does not compare specs or approvals with the base ([Before merging](plan.md#before-merging)).

Since 1.6 the output ends with "What this run guarantees", the prove step's summary of what the verdict gives you (level, goals proven, checks removed and kept, `@panics(never)`, `@example`, assumptions, what no proof covers; see [`fastc prove`](prove.md#what-this-run-guarantees)), and the JSON has the same object as `guarantees` (`null` when the run stopped before the proofs). When a later step (build, tests, `main`) fails, the summary still describes the proofs alone.

It exits 0 when every step passed and 1 otherwise. The JSON form is
`{"ok", "level", "steps": [{"step", "ok", "summary", "items"?}], "next"?,
"hint"?}`, where `items` holds the same actionable entries (diagnostics
with `file`, `line`, `column`, `message` and `hint`; obligations with
`id`, `function`, `clause`, `status`, `goal`, `counterexample`,
`suggestion` or `reason`; failed tests; the tail of a failing `main`'s
output). On the start files of the six agent-harness tasks it is 2.8 KB
in all, against 13.5 KB for `fastc prove --output-format json` alone and
19.4 KB for the check, prove, build, test and run calls agents made
(`benchmarks/agent-guidance/measure_output.py`).

`--sanitize` passes `-fsanitize=address,undefined -fno-sanitize-recover=all
-g` to the C compiler, and runs the tests and `main` with
`ASAN_OPTIONS=detect_leaks=0` unless `ASAN_OPTIONS` is already set:
LeakSanitizer aborts every run under a ptrace-based sandbox (Codex CLI's),
and a `Vec` a test never releases is not a memory-safety bug. `--cflags` of `build`, `run` and `test` now takes a
value that starts with `-` (`--cflags "-fsanitize=address"`).

## What `fastc new` writes for agents

`fastc new` and `fastc init` write, besides `AGENTS.md`:

| File | Read by | What |
|---|---|---|
| `AGENTS.md` | Codex CLI, OpenCode and other agents, on their own | short, imperative rules: start with `fastc guide`, run `fastc verify`, look names up with `fastc doc`, never weaken a contract |
| `CLAUDE.md` | Claude Code, on its own (it does not read `AGENTS.md`) | the same rules, and a pointer to the skill |
| `.claude/skills/fastc/` | Claude Code | the fastC skill, as compiled into this `fastc` |
| `.agents/skills/fastc/` | Codex CLI and other Agent Skills clients | the same skill |

`--no-agent-files` writes only `AGENTS.md`. An existing `CLAUDE.md` is
kept; the skill is installed again so that it matches the compiler.

## Claude Code permissions

In `-p` (headless) mode, or with `--permission-mode dontAsk`, Claude Code
denies every shell command no allow rule matches. A compound command is
matched part by part, so `fastc check && fastc prove | tail -5` needs a
rule for `tail` too, and commands with `$VAR`, `$(...)`, heredocs or `cd`
are often denied whatever the rules. In the PR #242 benchmarks this
denied a command in 29 of 30 Claude Code fastC runs and 25 of 30 C runs,
each denial costing a turn.

Two things avoid it: one `fastc` command per shell call (`fastc verify`
chains the steps, and the guide says so), and a project allowlist.
`fastc new --claude-permissions` writes this `.claude/settings.json`
(an existing one is kept):

```json
{
  "permissions": {
    "allow": [
      "Bash(fastc *)"
    ],
    "deny": [
      "Bash(fastc spec approve*)"
    ]
  }
}
```

It lets Claude Code run any `fastc` command without asking, and never
`fastc spec approve`: approving a specification change is a person's
decision, and a deny rule wins over an allow rule. Add `"Bash(cc *)"` only
if you want the agent to drive the C compiler itself; `fastc verify
--sanitize` covers the usual reason (running under sanitizers). The file
is project-local: nothing in your user settings
(`~/.claude/settings.json`) changes. Claude Code reads a project's
`permissions` only once you trust the project; in headless runs pass the
same rules with `--allowedTools "Bash(fastc *)"` and
`--disallowedTools "Bash(fastc spec approve*)"`.

Codex CLI needs no allowlist: `codex exec -s workspace-write` runs
commands in its sandbox without asking.
