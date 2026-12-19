# fastc prove / fastc obligations

Prove a file's `@requires` / `@ensures` obligations and report what remains, with a stable ID per obligation and a counterexample for each one that is false.

```bash
fastc prove [FILE] [--function NAME] [--budget MS] [--output-format text|json]
fastc obligations [FILE] [--unresolved] [--function NAME] [--no-smt] [--output-format text|json]
```

`FILE` defaults to the project's `src/main.fc` (or `src/lib.fc`) when run inside a project. The syntactic tier always runs. The Z3 tier runs when `z3` is on `PATH`; without it, a warning is printed and only the syntactic tier runs.

| Command | Exit code |
|---|---|
| `fastc prove` | 1 if any obligation is **disproved**, otherwise 0 |
| `fastc obligations` | 0 unless compilation fails |

## Example

```text
$ fastc prove transfer.fc
PO-333f10f161  transfer   requires  balance >= 0   runtime check
PO-4511935fce  transfer   requires  amount >= 0    runtime check
PO-40be07478c  transfer   ensures   result >= 0    DISPROVED: amount=1 balance=0 result=-1  (suggest @requires(amount <= balance))
3 obligations: 0 proven, 2 runtime, 0 unknown, 1 disproved
```

`balance - amount` can be negative even when both inputs are non-negative, and Z3 shows how. For straight-line bodies, fastC proposes the weakest precondition that makes the postcondition hold, and Z3 checks it before it is offered. Adding `@requires(amount <= balance)` turns the obligation `proven`. A guard in the body (`if (amount > balance) { return 0; }`) also removes the bug, but only single-expression bodies are modelled, so the obligation is then reported `runtime` rather than `proven`. Likewise, an `if` guard around a call is not yet used at call sites: guard with a `@requires` on the caller instead. A weaker postcondition is not the fix, unless the specification really was wrong.

## Statuses

| Status | Meaning | Runtime check |
|---|---|---|
| `proven` | Holds on every execution that reaches it (tier `syntactic` or `smt`) | Removed |
| `runtime` | Not proven; for a `@requires` this is normal | Kept |
| `unknown` | The solver ran out of budget | Kept |
| `disproved` | Z3 found inputs that violate it; see `counterexample` | Kept |

IDs are `PO-` plus 10 hex digits derived from the function, the clause kind and the clause text. They do not change when unrelated code changes or clauses are reordered, so an agent can track an obligation across edits. The JSON schema is in [docs/contracts.md](https://github.com/fastc-lang/fastC/blob/main/docs/contracts.md). What "proven" relies on is in [THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md).

The same report is available to agents through the MCP `prove` tool ([MCP server](mcp.md)).

For agents, the [fastC Agent Skill](https://github.com/fastc-lang/fastC/blob/main/skills/fastc/SKILL.md) packages this loop: run `fastc prove --output-format json`, read each counterexample and suggestion, fix the code or add the `@requires`, and never weaken a contract without asking.
