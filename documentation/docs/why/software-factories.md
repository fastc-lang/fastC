# fastC for software factories

A **software factory**, on this page, is a way of building software in which
many coding agents implement specifications that people own, in parallel, and
every part is checked by a machine before it is accepted. It is not a "dark
factory": people stay in charge of what the software must do. They stop
having to read every line of how it does it.

fastC is designed to be native to that way of working. The pieces a factory
needs (work orders, interchangeable workers, independent stations, parallel
lines, quality control, paperwork for every part) are part of the language and
its toolchain rather than conventions bolted on around it.

This page says which of those pieces exist today and which are planned. Every
row names the release it shipped in, or the milestone and issue it is planned
for. The guarantees and known limits of the current release are in
[THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md).

## The line

```text
people write and approve specs  ->  work orders  ->  agents claim them
    ->  one fork or worktree per agent  ->  check / prove / test loop
    ->  merge gate on the merged tree  ->  build with its evidence
```

The rule that holds the line together: **an agent's green build is evidence,
not a verdict.** The verdict comes from the gate on the merged tree, which
re-runs the proofs, the spec check and the tests, and rejects any change to
the specification itself.

## The mapping

| A factory needs | fastC provides | Status |
|---|---|---|
| Work orders people own | Spec files (`specs/*.fcs`) bound with `@implements`; `specs.lock` makes a weakened or changed spec fail the build until a person approves it | 1.4 |
| | Approvals signed with listed SSH keys; the gate's own settings need approval; an unimplemented spec fails the build | 1.5 |
| | `fastc plan`: approved specs become claimable work orders, each with its own acceptance gate | planned 1.7 ([#263](https://github.com/fastc-lang/fastC/issues/263)) |
| | Spec-change impact: re-issue only the work orders a spec change invalidates | planned 1.8 ([#266](https://github.com/fastc-lang/fastC/issues/266)) |
| Interchangeable workers | Any agent, through the MCP server and the Agent Skill; obligations as JSON with stable `PO-` IDs, counterexamples and Z3-checked repairs | 1.0, 1.1 |
| | `fastc guide` and `fastc verify` (check, prove, build, test and run in one step), fix hints, agent files from `fastc new` | 1.6 (unreleased) |
| Independent stations | Contracts at function boundaries; modular verification, where a caller's proof uses its callees' `@ensures` | 1.3 |
| Parallel lines | One agentvfs fork or git worktree per task, a shared proof cache, grite task claims, and a merge step that re-runs the gate ([guide](../guides/parallel-agents.md)) | 1.6 (unreleased) |
| | The spec gate enforced by policy inside agent forks | planned 2.0 ([#232](https://github.com/fastc-lang/fastC/issues/232)) |
| Quality control workers can't sign off themselves | The spec approval gate; no MCP tool can approve | 1.4, 1.5 |
| | Lints for contracts that mislead (MC001 to MC007); `fastc mutate` and `fastc review` for weak specs | 1.2, 1.4 |
| | V3 means no runtime trap is left in a proven function | planned 1.6 ([#245](https://github.com/fastc-lang/fastC/issues/245)) |
| | Published agent cheat rates on honesty tasks | planned 1.8 ([#188](https://github.com/fastc-lang/fastC/issues/188)) |
| Paperwork for every part | `discharge.json` verdicts, `fastc sbom`, `fastc caps --baseline` | 1.0, 1.4 |
| | An assumptions ledger in every verdict; proof bundles and `fastc recheck` | planned 1.6 ([#183](https://github.com/fastc-lang/fastC/issues/183), [#184](https://github.com/fastc-lang/fastC/issues/184)) |
| | Independently checkable proof certificates (V4) | planned 1.7 ([#34](https://github.com/fastc-lang/fastC/issues/34)) |
| | Provenance per function: spec version, author or agent, proof bundle | planned 1.8 ([#264](https://github.com/fastc-lang/fastC/issues/264)) |
| A line you can trust | A verified compiler: a machine-checked proof that compilation preserves meaning, down to machine code through the CakeML/Pancake backend | goal for 2.0 ([#234](https://github.com/fastc-lang/fastC/issues/234)); nothing is proven yet |
| Line speed | Function-level proof cache; `fastc build --dev` | 1.1 |
| | Incremental builds at scale, so V3 by default stays fast on large projects | planned 2.0 ([#231](https://github.com/fastc-lang/fastC/issues/231), [#50](https://github.com/fastc-lang/fastC/issues/50)) |
| Worker safety | Capabilities as typed arguments; no code runs at build time; dependencies pinned by hash | 1.0 |
| | Escape analysis and move semantics in safe code | 1.5 |
| Throughput figures | Factory telemetry per work order: gate failures, rework, time to green, cost | planned 1.8 ([#265](https://github.com/fastc-lang/fastC/issues/265)) |

## A work order in code

A person writes the specification and approves it. `specs/limits.fcs`:

<!-- doc-test: spec "limits" -->
```text
/// `x` limited to the range `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
```

Two workers, which could be two different agents, implement it. Neither
repeats the contract, and neither can change it: a weaker spec fails the build
until a person approves it.

<!-- doc-test: project -->
```fastc
@implements(limits::clamp)
fn clamp_by_agent_a(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

@implements(limits::clamp)
fn clamp_by_agent_b(x: i32, lo: i32, hi: i32) -> i32 {
    if (x > hi) {
        return hi;
    }
    if (x < lo) {
        return lo;
    }
    return x;
}

fn main() -> i32 {
    return (clamp_by_agent_a(5, 0, 10) - clamp_by_agent_b(5, 0, 10));
}
```

`fastc prove` checks both against the same specification, and
`fastc spec check` reports whether every spec is implemented, met and
approved. See [Spec files](../language/spec-files.md) and
[`fastc spec`](../cli/spec.md).

## What the factory does not promise

- **A proof is only as good as the spec.** "Proven" means the code meets its
  contract (partial correctness, under the trusted base in the threat model).
  A weak contract can be proven; `fastc mutate`, the lints and spec examples
  find many weak contracts, not all of them.
- **Approval is as strong as the approver's key.** Anything that can use an
  approver's key can approve. Keep the CI gate (`fastc spec check --since`,
  CODEOWNERS on `specs/`, `specs.lock` and `fastc.toml`) as the backstop.
- **Forks isolate agents; they don't confine them.** Until the policy work in
  [#232](https://github.com/fastc-lang/fastC/issues/232) ships, confining an
  agent needs an OS-level sandbox under the merge gate.
- **The verified compiler is a goal, not a property of any release.** Until
  its end-to-end theorem is checked, fastC does not call its compiler verified.
  The gcc, clang and MSVC path stays supported and is not verified.
- **Memory safety is partial.** The prelude and runtime are trusted, `unsafe`
  and FFI are outside the checks, and leaks are possible.

## Measured so far

- In the agent harness, Claude Code and Codex CLI each passed 6 of 6 fastC
  tasks (N = 1 per cell, 2026-12-20;
  [results](https://github.com/fastc-lang/fastC/blob/main/benchmarks/agent-harness/RESULTS.md)).
- On fastc 1.4, a passing fastC task cost agents 2.4 to 3.3 times as much as
  the same task in C or Rust, with the same pass rates. The 1.6 guidance
  (`fastc guide`, `fastc verify`) cut Claude Code's cost per passing task from
  $0.58 to $0.26 in a small rerun (N = 3;
  [analysis](https://github.com/fastc-lang/fastC/blob/main/benchmarks/agent-guidance/ANALYSIS.md)).
- Fault injection catches 67 of 72 planted verifier bugs, and every soundness
  bug found so far is listed in the
  [soundness record](https://github.com/fastc-lang/fastC/blob/main/docs/soundness-record.md).

Benchmarks of many agents building one project in parallel, and of hard
correctness tasks against C and Rust, are in progress and will be published
with their results, whatever they show.

## Next

- [Parallel agents](../guides/parallel-agents.md): the orchestrator's guide
- [Coding agents](../cli/agents.md): agent files and permissions
- [Shared proof cache](../cli/cache.md)
- [Milestones](https://github.com/fastc-lang/fastC/tree/main/docs/milestones)
  and [DIRECTION.md](https://github.com/fastc-lang/fastC/blob/main/DIRECTION.md)
