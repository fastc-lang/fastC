# fastc plan

Available since 1.6. From a project with [approved specs](../language/spec-files.md), list work that agents can claim independently.

```bash
cd examples/specs/frame
fastc plan
fastc plan --json
fastc plan --since HEAD --json
fastc verify --level V3 --only frame::payload_end
```

The frame example has one order. Its two implementations in `src/frame.fc` and `src/frame_wide.fc` must both pass. The refined type `BufLen` contributes a precondition to the estimate. Types have no bodies to assign.

## Reading a plan

`--json` emits an object with `schema` equal to `fastc.plan.v1` and an `orders` array sorted by ID. Paths are project-relative. Lists of names and files are sorted and deduplicated.

| Field | Meaning |
|---|---|
| `id` | Qualified spec function, stable across implementation edits |
| `spec_file`, `source`, `approved_hash` | Spec path, canonical declaration and its approved SHA-256 from `specs.lock` |
| `implementations` | Qualified functions with matching `@implements` reachable through the entry module graph |
| `dependencies` | Other spec IDs reached through named function references, including helpers and selected tests. A cycle may need a joint assignment. |
| `files` | Implementation files. For a missing body, suggested module file and entry point for wiring it in. |
| `shared_files` | Unreleased: paths shared with other unfinished orders, each mapped to the sorted IDs of those peers. `{}` for a finished order or no overlap. |
| `estimated_clauses` | Number of expanded preconditions, postconditions, examples and `@panics(never)` claims per implementation. Body safety checks and solver cost are unknown in advance. |
| `gate` | Command to run from the project |
| `claim` | Since 2.0: the lock resource to claim the order with, `order:<id>` (`grite lock acquire order:<id>`) |
| `status` | `unimplemented` for no binding, `stub` for any marked implementation, `failing` for a static gate failure, `done` for static success |

Planning never executes project tests or the application. **Run the gate before accepting an order**, even when the static status is `done`. The gate is for the agent's own loop, **not a merge gate**: see [Before merging](#before-merging). Use the same compiler, solver and budgets when comparing plans. The command fails on missing or stale approvals, including policy or signature failures. An unfinished implementation is a normal plan result.

`--since REF` compares approved versions with the lock at that Git revision. It includes changed or new functions and callers, and functions in files with changed type approvals. Implementation-only edits do not change this selection. When the base lists approvers, those keys check the approvals.

`--grite` prints shell commands to create [grite](https://github.com/tokenshore/grite) issues for unfinished orders. Each issue is labelled `fastc`, `fastc-order`, `order:<id>` and `spec:<hash>` (the first 12 hex digits of the approved hash), and its body names the claim, the gate and the merge gate.

`--grite --apply` (since 2.0) runs grite instead: it keeps one open issue per unfinished order, creates the missing ones, closes the issues of finished orders, and closes (with a comment) issues for a superseded spec version or a spec function that is no longer approved. It prints one line per issue: `created`, `kept`, `closed` or `superseded`, the issue ID and the order. Finished means the order passes its gate with its tests, so `--apply` runs project tests. It can't be combined with `--since`. Run it in the main checkout: grite keeps its state in the repository's git refs, and an agentvfs fork holds a copy of `.git`. fastC runs grite only for `--apply`; `FASTC_GRITE` names the executable (default `grite` on `PATH`). See [Parallel agents](../guides/parallel-agents.md) and [merge-gate](merge-gate.md).

## Planning parallel edits (unreleased)

If `port::read` and `port::write` both target `src/port.fc`, the text plan
flags both orders even if neither calls the other. In JSON and MCP,
`port::read` has `"shared_files": {"src/port.fc": ["port::write"]}`.
Suggested files count too. `--since` compares only the returned orders;
check the full plan before assigning forks alongside work already in progress.

New grite issues include the warning. `--grite --apply` reports current
overlaps on stderr even when it keeps an existing issue body. Its results
can differ from the static plan if tests fail. Claims lock individual
orders, so [coordinate shared edits](../guides/parallel-agents.md) before
starting parallel work.

## Scope of verification

`verify --only` defaults to V3 and rejects lower levels. It checks signatures and inherited contracts, applies the project's V3 policy including residual trap checks, then runs executable examples and tests that directly reference an implementation. It follows named callees transitively. A missing implementation, a selected stub or a failed test exits nonzero. It skips the application entry point.

All spec files and the entry module tree must parse. Shared declarations and imports still participate in resolution. The graph uses static name references, so it can include a function taken as a value and cannot infer arbitrary indirect calls. Run the full project gate after integration to cover application startup, indirect uses and other tests.

## Before merging

`verify --only` checks one order in the agent's copy. It does not compare the specs or `specs.lock` with the base, so an agent that weakened its own spec and re-approved it with a key it holds passes it. Before merging an agent's work, from a trusted checkout:

```bash
fastc spec check --since main   # specs.lock unchanged, or changed only with a listed human approver's signature
git show main:specs/frame.fcs > /tmp/base.fcs   # each changed spec file
fastc diff /tmp/base.fcs specs/frame.fcs --deny-weakening
fastc verify --level V3         # the whole project
```

`fastc plan` prints this reminder after the orders (on stderr). A `fastc merge-gate` command that runs these checks in one step is planned for 2.0.
