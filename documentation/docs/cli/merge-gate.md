# fastc merge-gate

Available since 2.0 (unreleased). Decides whether a change may be merged:
the check a merge queue, CI or an orchestrator runs before it merges an
agent's branch, and that the agent runs before it hands its work back. It is
the gate of the [parallel agents](../guides/parallel-agents.md) workflow.

```bash
fastc merge-gate --base main                          # may this tree be merged into main?
fastc merge-gate --base main --order mathx::dist      # ... and does it finish this order?
fastc merge-gate --base main --json                   # fastc.merge_gate.v1
fastc merge-gate --base v1-specs --full --sanitize    # the last merge: the whole project at V3
```

The gate compares the working tree (a branch checkout, or the merge result
in CI) with the merge base of `--base` and `HEAD`. Uncommitted and untracked
files count. It needs `git`, and Z3 for the proofs. It runs project tests.
It exits 1 when the change must not be merged.

## Checks

| Check | Fails when |
|---|---|
| `approvals` | an approval in `specs.lock` was added or changed without a sign-off, `[specs] approvers` or the gate's settings changed, a spec item is not approved, or a lock entry was edited by hand. The same rules as `fastc spec check --since <merge base>`; with signed approvals ([spec](spec.md)) a signed, non-weakening approval by a listed approver is the sign-off. |
| `protected-files` | anything under `specs/`, or `specs.lock` or `fastc.toml`, changed. Specs and the gate's settings belong to people. `--allow-spec-changes` lets a person's spec change through this check; it still has to pass `approvals`. |
| `contracts` | in a changed `.fc` file: a contract got weaker (as [`fastc diff --deny-weakening`](diff.md): an `@ensures` no longer implied, a `@requires` strengthened, an `@example` or `@panics(never)` removed), a `@verify(..)` went below the level the function had (the project's default for a function without one), `@stub` was added to a finished function, `unsafe` was added, an `@implements` was removed or retargeted, or an `extern` block was added. |
| `orders` | a finished [work order](plan.md) (a spec function with an implementation that is not `@stub`) fails its gate, `fastc verify --level V3 --only ID`, tests included. Every finished order is checked, not only the changed ones, so a change can't break another order. An order named with `--order` must be finished and pass. |
| `tests` | a test fails that reaches no `@stub` function. Tests that reach a stub wait for it (they are counted, not run). While a stub is left the tests build at V2 at most, because a V3 build fails on every stub; each order's V3 proof is the `orders` check. |
| `verify` | with `--full`: `fastc verify --level V3 --no-run` on the whole project fails. Use it for the last merge, once no order is unfinished. |

Unfinished orders (`stub`, `unimplemented`) are listed under `remaining`,
not failed: parallel work merges one order at a time. Mark unfinished
functions `@stub` so the gate can tell them from failing ones.

## Options

| Option | Meaning |
|---|---|
| `--base REF` | The branch or commit the change will be merged into. Required. |
| `--order ID` | A work order the change finishes; it must pass. Repeatable. |
| `--allow-spec-changes` | Let `specs/`, `specs.lock` and `fastc.toml` change (a person's spec change); `approvals` still applies. |
| `--full` | Also run the whole-project `fastc verify --level V3 --no-run`. |
| `--sanitize` | Build the tests (and, with `--full`, the project's) with ASan and UBSan. |
| `--json` | Print `fastc.merge_gate.v1`. |

## Output

```text
merge-gate: base main (merge base 392a0676c391), 3 changed file(s)
approvals: FAIL (1 problem(s) with spec approvals)
  - `clamp::clamp` re-approved with a new version that is weaker (specs/clamp.fcs): needs a human sign-off
protected-files: FAIL (2 protected file(s) changed: specs and gate settings belong to people; ask for a spec change instead)
  - specs.lock
  - specs/clamp.fcs
contracts: ok (1 changed source file(s), no contract weakened and no check switched off)
orders: ok (3 finished order(s) verified at V3 with their tests; 1 unfinished)
tests: ok (3 passed, 0 failed at V2; 1 wait for unfinished functions)
unfinished: bucket::refill
merge-gate: fail; do not merge: fix the items above (never by weakening a contract or editing a spec)
```

The JSON report has `schema` (`fastc.merge_gate.v1`), `base`, `merge_base`,
`passes`, `changed` (paths relative to the project), `checks` (each with
`name`, `ok`, `summary` and `items`), `orders` (each with `id`, `status`,
`requested` and, when it fails, `failure`), `remaining` and `next`. The MCP
tool `merge_gate` returns the same report ([MCP server](mcp.md)).

## In CI

Run it on every pull request against the target branch. On GitHub the
checkout of a pull request is the merge result, so the base is the target
branch:

```bash
git fetch origin main
fastc merge-gate --base origin/main --sanitize
```

A person's spec change needs `--allow-spec-changes` and a sign-off that
satisfies `approvals` (signed approvals, or the `spec-approved` label recipe
in [spec](spec.md)). Run `--full` on the merge that finishes the last order,
or on a schedule.

## What it does not do

- It does not stop an agent from editing anything in its own copy. It
  decides what gets merged. Confinement needs an OS-level sandbox
  (THREAT_MODEL.md, hole 14).
- It compares contracts only in changed source files, and the specs through
  `specs.lock`. A new helper with a weak contract is a new function, not a
  weakening; review it.
- Its tests are the project's tests. Behaviour no test and no contract
  pins down passes, as in any language
  (`benchmarks/parallel-dev/RESULTS-native.md`).
