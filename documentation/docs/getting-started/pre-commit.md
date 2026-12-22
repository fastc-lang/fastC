# pre-commit hooks

!!! note "Since 1.4"
    The hooks are on `main` and ship in 1.4. Until then, use `rev: main`.

fastC ships [pre-commit](https://pre-commit.com/) hooks that keep `.fc`
and spec (`.fcs`) files formatted, the project type-correct and spec
changes approved before anything is committed, which is handy when an
agent writes the changes.

The hooks run the `fastc` on your `PATH` (`language: system`), so install
fastC first ([Installation](installation.md)).

## Setup

Add to `.pre-commit-config.yaml` in your repository:

```yaml
repos:
  - repo: https://github.com/fastc-lang/fastC
    rev: v1.4
    hooks:
      - id: fastc-fmt
      - id: fastc-check
      - id: fastc-spec-check   # if the project has specs/
```

Then `pre-commit install`.

## Hooks

| Hook | Runs | Files |
|------|------|-------|
| `fastc-fmt` | `fastc fmt --check <files>`: fails and lists the staged `.fc` / `.fcs` files that are not formatted | each staged `.fc` / `.fcs` file |
| `fastc-fmt-write` | `fastc fmt <files>`: formats them in place (pre-commit then reports the modified files) | each staged `.fc` / `.fcs` file |
| `fastc-check` | `fastc check`: type-checks the project's `src/main.fc` (or `src/lib.fc`) | once, when a `.fc` / `.fcs` file, `fastc.toml` or `specs.lock` changed |
| `fastc-spec-check` | `fastc spec check`: every spec in `specs/` is implemented, met, and approved in `specs.lock` | same as `fastc-check` |
| `fastc-prove` | `fastc prove --level V2`: proves what it can of the project's contracts and fails on a disproved one (the rest stay runtime checks); needs `z3` | manual stage only |

Use `fastc-fmt` or `fastc-fmt-write`, not both. `fastc-spec-check` only
checks: approving a spec change stays a human step (`fastc spec approve`),
so an unapproved change fails the commit until a person reviews it. `fastc-prove` is slow, so
it only runs when asked:

```bash
pre-commit run --hook-stage manual fastc-prove
```

When the fastC project is in a subdirectory, point `fastc-check` at its
entry file:

```yaml
      - id: fastc-check
        args: [firmware/src/main.fc]
```

`fastc fmt --check` takes any number of files and names each unformatted
one:

```text
$ fastc fmt --check src/main.fc src/net.fc src/util.fc
2 file(s) not formatted:
  src/net.fc
  src/util.fc
Run `fastc fmt src/net.fc src/util.fc` to format.
```

## In CI

Run the same hooks in CI with `pre-commit run --all-files` after
installing fastC (see [Installation](installation.md#in-ci)).
