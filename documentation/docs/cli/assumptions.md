# fastc assumptions

*Since 1.6 (unreleased), [#183](https://github.com/fastc-lang/fastC/issues/183).* List what a verdict rests on, per package, and fail CI when that list grows.

```bash
fastc assumptions [FILE] [--level V0|V1|V2|V3] [--prove-rlimit N] [--prove-timeout-ms MS] [--output-format json|text] [-o PATH] [--baseline PATH]
```

A V3 build can pass while a function calls an `extern` function, runs `unsafe` code, or relies on a callee whose `@ensures` is only checked at runtime. Each of these is a documented escape hatch ([THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#escape-hatches)), and "V3 passed" is only true on condition that they behave. The assumptions ledger names every one of them, so the condition is part of the verdict rather than something a reviewer has to find in the bodies.

Without `FILE`, `fastc assumptions` proves the project's `src/main.fc` (or `src/lib.fc`) together with the dependencies it imports, at the project's `[verification] default` (or `--level`). It never fails on an unproven obligation; it reports. Run it with Z3 on `PATH`: without Z3, obligations only Z3 can prove are listed as runtime checks, so the ledger differs from one made with Z3.

## Kinds

| Kind | Subject | Meaning |
|---|---|---|
| `extern_call` | the extern function | The function calls it, directly or (with `"via": "indirect"`) through other functions. `detail` is its declaration. Its behaviour is an axiom. |
| `unsafe_block` | `block 1`, `block 2`, ... | The function's own `unsafe` blocks, one entry each, so a second block is a new assumption. |
| `unsafe_fn` | the function | It is declared `unsafe fn`. |
| `reaches_unsafe` | the callee | It calls a function with `unsafe` code, directly or not. |
| `assumed_valid` | `call 1`, `call 2`, ... | Since 1.6 (unreleased, [RFC 0025](../language/untrusted.md)): the function's own calls to `peer::assume_valid`, one entry each: untrusted data used as trusted without a validator. |
| `callee_runtime_check` | `callee@ensures[i]` | One of its proofs assumes a callee's `@ensures` that is checked at the callee's `return`, not proven. |
| `runtime_check` | the obligation ID | An obligation that is not proven (`runtime`, `unknown` or `disproved`): its runtime check stays, so the program aborts instead of continuing. At V3 this is a call into the prelude, or an `unknown` accepted by `allow_unknown`. |
| `unchecked` | the obligation ID | An obligation neither proven nor checked: the function runs at V0. |
| `callee_level_v0`, `callee_level_v1` | the callee | It calls a function built at V0 (contracts not checked) or V1 (checked, never proven) from a function at a higher level. |
| `panics_assumes` | what is assumed | What a `@panics(never)` claim takes on trust: `allocation`, `ffi: f`, `runtime: fc_...`, `unsafe: f`, `stack` unless this run computed a [stack bound](stack.md) for the function, and `termination` (nothing is claimed about it). Since 1.6, `stub: f` when the claim is deferred because `f` is a [`@stub`](../language/annotations.md#stub). |
| `allow_unknown` | `allow_unknown = true` | Package-level: `[verification] allow_unknown` lets V3 accept obligations Z3 could not decide. |
| `allow_runtime_checks` | `allow_runtime_checks = true` | Package-level (since 1.6 (unreleased), RFC 0014): `[verification] allow_runtime_checks` lets V3 accept runtime traps, the 1.5 rule. |
| `allowed_runtime_check` | the check's ID, or `residual_trap` | A safety check (overflow, division, shift, bounds) or a trap left in a function's generated C that V3 accepts only because of `allow_runtime_checks`: the function's postconditions hold only on runs that don't trap there. |
| `dependency_level` | the dependency | Package-level: a dependency whose own `[verification] default` is below the project's level. |

Below V3, safety checks that stay in (overflow, division, bounds, shifts) are not assumptions: a failing one aborts. At V3 they must be proven (RFC 0014), so one that `allow_runtime_checks` lets through is an `allowed_runtime_check`. Neither is a `@requires` entry check: it is the function's interface, checked on every entry.

Separately, `trusted` lists the components every verdict relies on: `compiler`, `prelude`, `runtime` (`fastc_runtime.h`), `c_compiler`, and `solver` when Z3 proved something. These are the [trusted computing base](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#trusted-computing-base); `fastc recheck` ([Proof bundles](recheck.md)) re-runs the solver's answers.

## Output

The document (`"schema": "fastc.assumptions.v1"`) has the level, `allow_unknown`, `allow_runtime_checks` (since 1.6 (unreleased); present only when `true`), `trusted`, and one entry per package, root first, then by name. A function's assumptions go to the package whose module it is in; a dependency `wire` is loaded as `mod wire`, so `wire::ping` belongs to `wire`. A function of the root that reaches a dependency's extern function lists it too.

```json
{
  "allow_unknown": false,
  "level": "V2",
  "packages": [
    {
      "assumptions": [
        {"detail": "extern \"C\" fn getpid() -> i32", "function": "main", "kind": "extern_call", "subject": "wire::getpid", "via": "indirect"}
      ],
      "counts": {"extern_call": 1},
      "name": "app",
      "root": true
    },
    {
      "assumptions": [
        {"detail": "extern \"C\" fn getpid() -> i32", "function": "wire::ping", "kind": "extern_call", "subject": "wire::getpid"},
        {"detail": "reasoning about `unsafe` code is the author's job", "function": "wire::ping", "kind": "unsafe_block", "subject": "block 1"}
      ],
      "counts": {"extern_call": 1, "unsafe_block": 1},
      "name": "wire",
      "root": false
    }
  ],
  "schema": "fastc.assumptions.v1",
  "trusted": [{"component": "compiler", "detail": "..."}, "..."]
}
```

Entries are sorted (package-level first, then by function, kind and subject) and hold no paths, timestamps or machine details: the same program, compiler, Z3 and resource limit give the same bytes, whether its bodies use the compact syntax of RFC 0010 or the long form. `--output-format text` prints one line per entry.

## Where else it appears

The same ledger is part of every verdict:

| Where | What |
|---|---|
| `fastc prove --output-format json` | `verdict.assumptions` and `verdict.trusted` ([Prove](prove.md#will-v3-pass)); the text report ends with an `Assumptions (N): ...` section |
| `fastc compile --discharge-output` | top-level `assumptions` and `trusted` in `discharge.json` |
| `fastc build` | `build/assumptions.json` (this document), and a summary per package on stderr ([Build & Run](build-run.md)) |
| `fastc review` | an **Assumptions** section first, before any contract; `assumptions` and `trusted` in `--json` ([Review](review.md)) |
| MCP `prove` and `review` | the same fields as the CLI ([MCP server](mcp.md)) |
| `fastc-lsp` hover | an **assumes:** line on a function with any |
| `fastc sbom` | per-package counts of extern functions, `unsafe` blocks and `unsafe fn`s from the source (`fastc:assumptions:*` properties; [SBOM](sbom-caps.md)) |

## Baseline check

Commit a baseline, then compare every change against it, as with [`fastc caps --baseline`](sbom-caps.md#baseline-check):

```bash
fastc assumptions -o assumptions.baseline.json          # write (or refresh) the baseline
fastc assumptions --baseline assumptions.baseline.json  # exit 1 on a new assumption
```

An entry is identified by its package, kind, function and subject; `detail` and `via` are for people. A dependency update that adds an extern call in an `unsafe` block fails:

```text
New assumptions versus assumptions.baseline.json:
  package wire: fn wire::ping: extern_call wire::getpid: extern "C" fn getpid() -> i32
  package wire: fn wire::ping: unsafe_block block 1: reasoning about `unsafe` code is the author's job
  package app: fn main: extern_call wire::getpid (indirect): extern "C" fn getpid() -> i32
Review them; if intended, update the baseline with `fastc assumptions -o assumptions.baseline.json`.
```

So does a new obligation left to a runtime check, a callee clause that stops being proven, `allow_unknown` or `allow_runtime_checks` switched on, a safety check newly accepted by it, or a dependency that lowers its level. Assumptions that go away are printed as notes and never fail. Accepting one is a reviewed change to `assumptions.baseline.json`, so it shows up in the pull request diff.

## CI recipe

Add the check next to the capability baseline ([SBOM & capabilities](sbom-caps.md#ci-recipe)):

```yaml
      - name: Install Z3 (the ledger depends on what Z3 proves)
        run: pip install z3-solver==4.13.0.0   # pin the version the baseline was written with
      - name: Assumptions baseline
        run: |
          fastc assumptions --output-format text >> "$GITHUB_STEP_SUMMARY"
          fastc assumptions --baseline assumptions.baseline.json
```

Use the same Z3 version and `prove_rlimit` as the developer who wrote the baseline: a different Z3 can prove a little more or less, which adds or removes `runtime_check` entries.
