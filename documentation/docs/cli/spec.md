# fastc spec

*Since 1.4.* Check spec files (`specs/*.fcs`) against their implementations and against `specs.lock`, list them, and approve spec changes. The language side is in [Spec files](../language/spec-files.md).

```
fastc spec check [--json] [--level LEVEL] [--no-smt] [--since GIT_REF] [--prove-rlimit N] [--prove-timeout-ms MS]
fastc spec list [--json]
fastc spec approve [--item NAME]... [--yes]
```

All three work on the project around the current directory (the nearest `fastc.toml`).

## fastc spec check

Checks every spec in `specs/`:

1. The spec files parse and only name types they declare.
2. Every spec has at least one implementation: a function with `@implements(module::name)` in the entry file (`src/main.fc`, else `src/lib.fc`) or a module it loads.
3. Every implementation meets its spec at its level: the entry file is proven as `fastc prove` would, and an implementation is `failing` when one of its `@ensures` is disproved, or, at V3 (the package's level, `--level`, or a `@verify` on the spec or the function), not proven. An `unknown` at V3 fails unless `[verification] allow_unknown = true`. Otherwise it is `proven` (every `@ensures` proven) or `runtime` (some checked at runtime, which V0 to V2 allow).
4. Since 1.5 (unreleased), every `@example` of a spec is entailed by the spec's own contract ([Contracts](../language/contracts.md#spec-examples-example)). `underdetermined`, `contradicted`, `violates_requires` and `malformed` fail the check; `unknown` does not.
5. The approval gate: every spec item is approved in `specs.lock` (see below).

| Option | Description |
|---|---|
| `--json` | Print JSON (schema `fastc.spec_check.v1`) |
| `--level LEVEL` | Verification level, as for `fastc prove`. Default: the project's `[verification] default` |
| `--no-smt` | Skip the Z3 tier (syntactic tier only). Changes are then classified by the syntactic rule, which counts any changed clause as a weakening |
| `--since GIT_REF` | Also fail if `specs.lock` changed since this git ref (the change approves spec changes); see [CI recipe](#ci-recipe) |
| `--run-examples` | Since 1.5. Also compile the entry file with a generated `main` that calls every implementation on its `@example` inputs, run it in `build/examples/`, and fail if one returns another value or traps. Needs a C compiler |
| `--prove-rlimit N`, `--prove-timeout-ms MS` | Solver bounds, as for `fastc prove` |

Exit status: 0 when everything passes; 1 when a spec has no implementation, an implementation is failing, an example is not entailed, an example run does not pass (`--run-examples`), the gate fails (an unapproved item whose `[specs]` mode is `deny`, or a tampered lock entry), with `--since` when `specs.lock` changed since the ref, or when the project does not compile.

The markdown report lists each spec with its canonical source and implementations, then the approval section. For a changed or weakened item it shows the approved and the current version, and for a weakening each clause that got weaker (with a counterexample when Z3 decided it):

```text
## Approval (specs.lock)

- **weakened** `math::clamp` (specs/math.fcs, error): weakened since it was approved
  - **clamp**: `ensures-weakened` (smt) `@ensures((result >= lo) && (result <= hi))`: the new contract allows a result this clause ruled out
    - counterexample: `hi = 2147483644, lo = -2147483648, result = 2147483646, x = 0`
  - approved:
    ...
  - now:
    ...
```

### JSON: `fastc.spec_check.v1`

```json
{
  "schema": "fastc.spec_check.v1",
  "passes": true,
  "level": "V2",
  "entry": "src/main.fc",
  "specs": [
    {
      "name": "math::clamp",
      "file": "specs/math.fcs",
      "source": "@requires(lo <= hi)\n@ensures((result >= lo) && (result <= hi))\nspec fn clamp(x: i32, lo: i32, hi: i32) -> i32;\n",
      "implemented": true,
      "examples": [],
      "implementations": [
        { "function": "clamp_a", "level": "V2", "status": "proven", "blocking": [] }
      ]
    }
  ],
  "gate": {
    "lock": "specs.lock",
    "method": "smt",
    "weakened": "deny",
    "changed": "deny",
    "passes": true,
    "tampered": [],
    "items": [
      { "name": "math::clamp", "kind": "fn", "file": "specs/math.fcs", "state": "approved" }
    ]
  }
}
```

- `entry` is `null` when there is no `src/main.fc` or `src/lib.fc` (then every spec is unimplemented).
- `implementations[].blocking` lists the failing `@ensures` as `{id, goal, status}`.
- `examples` (since 1.5) lists each `@example` of the spec as `{function, example, status, alternative?, reason?}`, as in [`fastc prove`](prove.md#panics-never-and-example); `function` is the spec's `module::name`.
- With `--run-examples`: `example_runs`, one `{function, example, outcome, got?}` per example run, where `outcome` is `pass`, `fail` (it returned `got`) or `trap` (a runtime check stopped it); `passes` is false unless every run passed.
- Weakening findings can also be `example-removed` (an example removed or edited) and `panics-removed` (`@panics(never)` dropped), since 1.5.
- `gate.lock` is `null` without a `specs.lock`; `gate.method` is `smt` when Z3 classified changes, else `syntactic`.
- An item that is not `approved` also has `severity` (`error` or `warning`), `approved` (the approved source, or `null`), `current` (the current source, or `null` when removed) and, when weakened, `findings` (each as in `fastc diff --format json`: `name`, `kind`, `method`, `clause`, `old`, `new`, `detail`, `counterexample`).
- With `--since`: `since` and `approved_in_change` (one line per lock entry added, changed or dropped since the ref); `passes` is false when it is not empty.

On a compile error, `--json` prints the usual diagnostic envelope (`status: "error"`, `diagnostics`).

## fastc spec list

Lists every spec with its doc comment, canonical source and the functions implementing it (found from the entry file; none if it does not compile), then the spec types. `--json` prints schema `fastc.spec_list.v1`:

```json
{
  "schema": "fastc.spec_list.v1",
  "specs": [
    {
      "name": "math::clamp",
      "file": "specs/math.fcs",
      "doc": ["`x` limited to the range `[lo, hi]`."],
      "source": "@requires(lo <= hi)\n...",
      "implementations": ["clamp_a", "clamp_b"]
    }
  ],
  "types": [
    { "name": "math::Pos", "file": "specs/math.fcs", "source": "type Pos = i32 where self > 0;\n" }
  ]
}
```

## fastc spec approve

Records the current specs as approved in `specs.lock`. **This is a human action: coding agents must never run it.** It prints every unapproved item (the approval section of `fastc spec check`), asks you to type `approve` on the terminal, and writes the lock: the selected items as they are now, removed items dropped, tampered entries replaced. Commit `specs.lock` together with the spec change.

| Option | Description |
|---|---|
| `--item NAME` | Approve only this item (`module::name`). Repeatable. Default: every unapproved item |
| `--yes` | Don't ask for confirmation. Without a terminal, `approve` refuses unless this is given; use it only in a script a person runs. Because anything that can run commands can pass `--yes`, the gate is enforced in CI, not by this prompt (THREAT_MODEL known hole 12) |

It prints `Nothing to approve` when every item is approved.

## specs.lock

`specs.lock` lives next to `fastc.toml`. One `[[item]]` per spec item (each `spec fn` and spec `type`), sorted by name:

```toml
# specs.lock: the approved version of every spec item in specs/.
# Written by `fastc spec approve`, which a person runs after reviewing the
# change (`fastc spec check` shows it). Coding agents must never run
# `fastc spec approve` or edit this file.
version = 1

[[item]]
name = "math::clamp"
kind = "fn"
file = "specs/math.fcs"
hash = "sha256:d5f3b0b79941a16a6f9eeba4bf1b498f3588371d733f45ea2453429aafd1dc0b"
source = '''
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
'''
```

`source` is the item's canonical form (as `fastc fmt` prints it, without doc comments or comments) and `hash` is the SHA-256 of `source`. Each current item is compared with its entry:

| State | Meaning | Mode |
|---|---|---|
| `approved` | unchanged | |
| `new` | not in the lock | `changed` |
| `changed` | different, but not weaker | `changed` |
| `weakened` | an `@ensures` no longer implied, a `@requires` tightened, a refinement widened | `weakened` |
| `removed` | in the lock but no longer in `specs/` | `weakened` |
| `unlocked` | there is no `specs.lock` | `weakened` |

An entry whose `hash` does not match its `source` is reported as tampered: always an error, and the entry counts as absent. Whether a change is a weakening is decided as in [`fastc diff`](diff.md#spec-weakening), with Z3 when it is on `PATH`.

## [specs] in fastc.toml

```toml
[specs]
weakened = "deny"   # weakened, removed, or no specs.lock
changed = "deny"    # new, or changed but not weaker
```

Each is `"deny"` (default: the build fails) or `"warn"` (a warning on stderr). Tampered lock entries always fail.

The gate runs in `fastc build`, `fastc run` and `fastc spec check`. It does not run in `fastc compile`, `fastc check` or `fastc prove` on a single file, which keep working while a change waits for approval. A project with neither `specs/` nor `specs.lock` is unaffected.

## fastc new --specs

`fastc new NAME --specs` adds `specs/clamp.fcs` (one spec), `src/clamp.fc` (its implementation), `mod clamp;` in the entry file and a `specs.lock` approving the example.

## CI recipe

The local gate stops an agent from building an unapproved spec change, but an agent that can write to the repository can also edit `specs.lock`. Approval has to be a step the agent cannot take. On GitHub:

1. **CODEOWNERS** for the specification, with "Require review from Code Owners" on the protected branch:

    ```text
    # .github/CODEOWNERS
    /specs/      @your-org/spec-owners
    /specs.lock  @your-org/spec-owners
    ```

2. **A required check** that runs the workflow below. A pull request that changes `specs.lock` (that is, approves a spec change) fails unless it carries the `spec-approved` label, and every changed spec file is compared with its base version by `fastc diff --deny-weakening`. Only people with triage, write or admin access to the repository can add labels, so the agent must not run with such credentials.

```yaml
# .github/workflows/specs.yml
name: specs
on:
  pull_request:
    types: [opened, synchronize, reopened, labeled, unlabeled]

jobs:
  specs:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - name: Install z3 and fastc
        run: |
          sudo apt-get update && sudo apt-get install -y z3
          cargo install --locked --git https://github.com/fastc-lang/fastC --tag v1.4 fastc

      - name: Specs implemented, met and approved
        run: fastc spec check

      - name: No spec approvals without the spec-approved label
        if: ${{ !contains(github.event.pull_request.labels.*.name, 'spec-approved') }}
        run: fastc spec check --since "origin/${{ github.base_ref }}"

      - name: No weakened spec files without the spec-approved label
        if: ${{ !contains(github.event.pull_request.labels.*.name, 'spec-approved') }}
        run: |
          base="origin/${{ github.base_ref }}"
          status=0
          for f in $(git diff --name-only "$base"...HEAD -- specs | grep '\.fcs$' || true); do
            if ! git cat-file -e "$base:$f" 2>/dev/null; then
              continue  # a new spec file: nothing to weaken
            fi
            git show "$base:$f" > /tmp/base.fcs
            if [ -f "$f" ]; then
              fastc diff /tmp/base.fcs "$f" --deny-weakening || status=1
            else
              echo "spec file $f was removed"; status=1
            fi
          done
          exit $status
```

With the label, the PR still has to pass `fastc spec check`, which needs the new `specs.lock` to match the specs: a maintainer reviews the change, runs `fastc spec approve`, commits the lock, and applies the label.

Other CI systems: run `fastc spec check` always, and `fastc spec check --since <base>` unless an approval that only maintainers can give is present.

## For agents

Use `fastc spec check` (or the MCP `spec_check` tool) to see whether every spec is implemented, met and approved. Never edit `specs/` or `specs.lock` to make it pass, and never run `fastc spec approve`; if a spec looks wrong, stop and tell the user what you would change and why. The MCP server deliberately has no tool that approves spec changes.
