# fastc review

Print a reviewer manifest: everything a human has to read to approve a change, without reading the bodies.

```bash
fastc review [FILE] [--since GIT_REF] [--json | --markdown] [--no-smt] [--level LEVEL] [--prove-rlimit N] [--prove-timeout-ms MS]
```

When an agent writes the code, review the specifications, not the implementation: what each function may do (its capabilities), what it assumes (`@requires`), what it promises (`@ensures`), and how much of that the verifier has proved. `fastc review` puts all of it on one page.

A proved clause is a statement about the body against the contract, not about whether the contract says what was meant: that is the reviewer's part. What each kind of proof gives you, and does not, is in [What proofs guarantee](../language/what-proofs-guarantee.md).

`FILE` defaults to the project's `src/main.fc` (or `src/lib.fc`) when run inside a project. The obligations are proved as by [`fastc prove`](prove.md), so Z3 should be on `PATH`; `--no-smt` uses the syntactic tier only.

## Options

| Option | Description |
|---|---|
| `--since GIT_REF` | Only what changed since this git ref (branch, tag or commit) |
| `--json` | Print JSON (schema `fastc.review.v1`) |
| `--markdown` | Print markdown (the default) |
| `--no-smt` | Skip the Z3 tier |
| `--level LEVEL` | Verification level, as for `fastc prove` |
| `--prove-rlimit N`, `--prove-timeout-ms MS` | Solver bounds, as for [`fastc prove`](prove.md#solver-budget) |

## What is listed

Since 1.6 (#183), the manifest opens with an **Assumptions** section, before any contract: the components every verdict trusts, and every [assumption](assumptions.md) the verdicts below rest on (extern functions reached, `unsafe` code, obligations left to runtime checks, callee clauses only checked at runtime, callees below V2, `allow_unknown`, `@panics(never)` assumptions), or "None". It covers the whole file, also with `--since`.

For every function in the file, sorted by name:

- its **signature**, as canonical source;
- the **capabilities** it takes (`ref(Cap*)` parameters), plus `caps::init` when `main` calls it to obtain the capability bundle;
- its **`@requires` and `@ensures`**, as canonical source, each with its obligation ID, status (`proven`, `runtime`, `unknown`, `disproved`) and, when proven, the tier;
- the **call-site obligations** in its body: other functions' `@requires`, as this function's calls must satisfy them;
- the obligations **in its body**: each `@assert`, each loop `@invariant` (on entry and preserved) and each value flowing into a refined type, with ID and status;
- the **verification level** it is checked at, its `@verify(..)` if it has one, and whether it would pass at V3 (or which of its obligations stop it);
- since 1.4, what it does **outside the guarantees**: its `unsafe` blocks, the `extern` (FFI) functions it calls, and those it reaches through other functions of the file (see below);
- since 1.5, for a `@panics(never)` function, a **Panics** line: `Panics: never (proven: no reachable trap)`, with the assumptions it relies on, or the trap sites that block the claim;
- since 1.5, its **Examples**: each `@example` with its status (`entailed`, `underdetermined` with the alternative result, `contradicted`, `violates_requires`, `malformed`, `unknown`).

## Spec strength

The **Specs** section labels a predicate definition as `pred`. Only `spec fn` declarations list implementations.

In the strength line, `2 entry checks (callers proven)` means both `@requires` checks stay in place and every direct program call proved both preconditions. Review lists removed checks separately. The JSON `strength.runtime` count retains both subsets, identified by `entry_checks_proven` and `entry_checks_removed`. These counts describe the review run; builds that expose a C header keep entry checks for external callers.

*Since 1.4.* Each function has a **Spec strength** line: how its own obligations and call sites ended (proven, runtime, unknown, disproved), the last [`fastc mutate`](mutate.md) result on exactly this source ("mutation: 7 killed, 8 survived", or "not run on this source"), the [misleading-contract lints](../language/contracts.md#contracts-that-mislead) on it, and the outputs no `@ensures` mentions:

```text
- Spec strength: 1 proven, 0 runtime, 0 unknown, 0 disproved; mutation: not run on this source; lints: MC005 unconstrained-output; unconstrained: `result.total`
```

Before the functions, a **Contracts that mislead** section lists every lint in the file, refined types included. In JSON, each function has `strength` (`proven`, `runtime`, `unknown`, `disproved`, `lints`, `unconstrained_outputs`, `mutation: {killed, survived}` or `null`), and the top level has `lints`. The MCP `review` tool returns the same. Survivors and lints are for the reviewer and the contract's owner: a strong-looking manifest with "mutation: 7 killed, 8 survived" has a weak contract.

With `--since`, the base revision is proved too, and each changed function lists the guarantees the change gained and lost: "Newly proven: `ensures result >= 0`" and "**No longer proven**: `ensures result >= x`" (a clause that was proven and is now unproven or gone). In JSON these are `gained` and `lost` in `strength`, each `kind goal`. If the old version no longer compiles, nothing is listed.

## FFI and unsafe code

*Since 1.4.* Foreign functions have no contracts and no capability checks, and the verifier does not reason about `unsafe` code, so what they do is trusted, not proven ([THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#escape-hatches)). A function that takes no capability but calls `fopen` through a helper can still read files. When the file declares `extern` functions or has `unsafe` code, the manifest has an **FFI and unsafe code** section before the functions: every extern function with its signature, then every function that uses one, directly or through its callees, or contains (or calls a function with) `unsafe` code. Each such function's entry has an **Outside the guarantees** line:

```text
## FFI and unsafe code

Extern functions have no contracts and no capability checks, and `unsafe` code is outside what the verifier checks: what they do is trusted, not proven.

Extern functions:

- `cfile::fclose`: `extern "C" unsafe fn fclose(f: rawm(FILE)) -> i32`
- `cfile::fopen`: `extern "C" unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE)`

Functions that use them:

- `cfile::sneaky`: 1 `unsafe` block(s); calls extern `cfile::fclose`, `cfile::fopen`
- `main`: reaches extern `cfile::fclose`, `cfile::fopen` through its callees; calls functions with `unsafe` code: `cfile::sneaky`
```

With `--since`, the section lists only the extern functions declared since the ref, and a function that now reaches an extern function it did not reach before is listed as changed ("now reaches extern ..."), like a new capability grant. The same data is in [`fastc explain`](explain.md) and, per function, in `caps.json`. `fastc caps --baseline` fails on every new extern function (see [capability audit](../language/capability-audit.md)).

At the top, before the functions, the manifest says which level the file was checked at and where that came from: `--level`, the project's `[verification] default` in fastc.toml, or the built-in default (V2) outside a project. When the project's `release` level differs, it says that too. Then it says whether `fastc build` would pass at that level and at V3, listing the blocking obligations (since 1.3). The V3 line needs the Z3 tier, so `--no-smt` leaves it out. In JSON this is the `verification` object (`level`, `level_source`, `release_level`, `allow_unknown`, `checks: [{level, passes, blocking}]`) and each function's `v3_blocking`.

The file's **refined types** (`type T = base where predicate`) come first: they are specifications every value of the type obeys.

A function's `pub` is accepted but not recorded, so every free function counts, including those in modules.

The output is deterministic: no timestamps or absolute paths, functions sorted by name. The same source gives the same bytes, so the manifest can be committed or diffed.

## Example

````text
$ fastc review frame.fc
# Review manifest: `frame.fc`

2 functions, 8 obligations: 6 proven, 2 runtime, 0 unknown, 0 disproved.

Checked at V2 (built-in default, no fastc.toml).

- `--level V2`: passes
- `--level V3`: passes

## `main`

```fastc
fn main() -> i32
```

- Capabilities: none
- Verification level: V2; at V3: passes
- Spec strength: 4 proven, 0 runtime, 0 unknown, 0 disproved; mutation: not run on this source
- Requires: none
- Ensures: none
- Call sites:
  - `buf_len <= 65535` for `payload_end`: PO-9f8cd243ca, proven (interval)
  - `offset <= buf_len` for `payload_end`: PO-7a818ef86b, proven (interval)
  - `buf_len <= 65535` for `payload_end`: PO-dbc1a0c070, proven (interval)
  - `late <= buf_len` for `payload_end`: PO-49fccf3f04, proven (interval)

## `payload_end`

```fastc
fn payload_end(buf_len: u32, offset: u32, len: u32) -> u32
```

- Capabilities: none
- Verification level: V2; at V3: passes
- Spec strength: 2 proven, 2 runtime, 0 unknown, 0 disproved; mutation: not run on this source
- Requires:
  - `@requires(buf_len <= 65535)`: PO-341458c5e4, runtime
  - `@requires(offset <= buf_len)`: PO-167c6c7e44, runtime
- Ensures:
  - `@ensures(result >= offset)`: PO-08fd54d0c5, proven (smt)
  - `@ensures(result <= buf_len)`: PO-9b260baab2, proven (smt)
````

(This is `after.fc` from the [agent-bug showcase](https://github.com/fastc-lang/fastC/tree/main/examples/showcase/agent-bug).)

## Changes since a revision

With `--since`, the manifest compares the file with its version at a git ref and lists only the functions whose signature, contract, capabilities or `@verify` level changed (new functions included), plus the functions (and refined types, as `type T`) that were removed and the **new capability grants**: a function that gained a capability, or a new function that takes one. A refined type whose definition changed is listed with its old definition.

Each changed contract is checked clause by clause in both directions, with the same comparison as [`fastc diff`](diff.md) (Z3 when it is on `PATH`, a syntactic rule otherwise):

| Flag | Meaning | Breaks callers |
|---|---|---|
| `ensures-weakened` | The new `@ensures` no longer imply an old one (with a counterexample from Z3) | Yes |
| `requires-strengthened` | The old `@requires` no longer imply a new one | Yes |
| `ensures-strengthened` | A new `@ensures` the old contract did not imply | No |
| `requires-weakened` | The new `@requires` accept inputs an old clause rejected | No |
| `refinement-weakened` | A refined type admits a value it used to rule out: code reading it can no longer rely on the old predicate | Yes |
| `refinement-strengthened` | A refined type rules out a value it used to admit: every value flowing into it must satisfy more | Yes |

Here `payload_end` lost `@ensures(result >= offset)` and a function that reads the clock was added:

````text
$ fastc review frame.fc --since HEAD
# Review manifest: `frame.fc`

3 functions, 7 obligations: 5 proven, 2 runtime, 0 unknown, 0 disproved.

Checked at V2 (built-in default, no fastc.toml).

- `--level V2`: passes
- `--level V3`: passes

Changes since `HEAD`: 2 function(s) with a new or changed signature, contract, capabilities or `@verify` level; 0 removed.

## New capability grants

- `stamp` takes `CapTimeRead`

## `payload_end`

```fastc
fn payload_end(buf_len: u32, offset: u32, len: u32) -> u32
```

- **Change:** contract changed
- **ensures-weakened**, breaking (smt): `result >= offset`: the new contract allows a result this clause ruled out (counterexample buf_len=65535 len=0 offset=1 result=0)
- Was: `@requires(buf_len <= 65535)`, `@requires(offset <= buf_len)`, `@ensures(result >= offset)`, `@ensures(result <= buf_len)`
- Capabilities: none
- Verification level: V2; at V3: passes
- Spec strength: 1 proven, 2 runtime, 0 unknown, 0 disproved; mutation: not run on this source
- Requires:
  - `@requires(buf_len <= 65535)`: PO-341458c5e4, runtime
  - `@requires(offset <= buf_len)`: PO-167c6c7e44, runtime
- Ensures:
  - `@ensures(result <= buf_len)`: PO-9b260baab2, proven (smt)

## `stamp`

```fastc
fn stamp(clock: ref(CapTimeRead)) -> i64
```

- **Change:** new function; gained CapTimeRead
- Capabilities: `CapTimeRead`
- Verification level: V2; at V3: passes
- Spec strength: 0 proven, 0 runtime, 0 unknown, 0 disproved; mutation: not run on this source
- Requires: none
- Ensures: none
````

The counterexample comes from Z3 and may differ between Z3 versions. An unknown ref is an error. A file that did not exist at the ref makes every function new.

## Spec files

*Since 1.4.* In a project with [spec files](../language/spec-files.md), the manifest has a **Specs** section before the functions: every spec item (`spec fn` and spec `type`) with its canonical source, the functions implementing it, and its approval state in `specs.lock` (`approved`, `new`, `changed`, `weakened` or `unlocked`). A function that implements a spec says so (`Implements spec `math::clamp``); its `@requires` and `@ensures` include the spec's.

With `--since`, the section lists only the spec items added or changed since the ref, with the old source and the same flags as for functions (`ensures-weakened`, `requires-strengthened`, `refinement-weakened`, and since 1.5 `example-removed` and `panics-removed`, are breaking), followed by the spec items removed since the ref. A function whose `@implements` was added, removed or changed is listed with "`@implements` changed".

## JSON

`--json` prints the same content. Every function has `name`, `signature`, `capabilities`, `verify`, `level`, `requires`, `ensures` `call_sites` and `body_obligations`; each obligation has `kind` (`requires`, `ensures`, `call_site`, `assert`, `invariant_entry`, `invariant_preserved` or `refinement`), `id`, `goal`, `status`, and `tier`, `callee` or `counterexample` where they apply. With `--since`, each function also has a `change` object (`added`, `signature`, `contracts`, `verify`, `capabilities_added`, `capabilities_removed`, `old_requires`, `old_ensures`, and `spec`: the flags above, each with `kind`, `breaking`, `method`, `clause`, `detail` and, for a breaking Z3 finding, `counterexample`), and the top level has `since`, `removed` and `capability_grants`. Since 1.4 each function also has `implements` (the spec, or `null`), its `change` has `implements`, and the top level has `specs` (each `{name, kind, file, source, implementations, approval}`, with `change: {added, was, spec}` under `--since`) and, with `--since`, `specs_removed`. `refined_types` lists each refined type's `name` and `definition` (with `--since`, only new and changed ones, with `added`, `was` and `spec`):

```json
{
  "schema": "fastc.review.v1",
  "file": "frame.fc",
  "since": "HEAD",
  "summary": {"functions": 3, "obligations": 7, "proven": 5, "runtime": 2, "unknown": 0, "disproved": 0},
  "capability_grants": [{"function": "stamp", "capability": "CapTimeRead"}],
  "removed": [],
  "functions": ["..."]
}
```

Since 1.4, each function also has `trust` (`unsafe_blocks`, `calls_extern`, `reaches_extern`, `reaches_unsafe`), its `change` has `externs_added`, and the top level has `externs` (each `{name, abi, signature}`; with `--since`, only the new ones).

Since 1.5, a function with examples has `examples` (as in [`fastc prove`](prove.md#panicsnever-and-example)), and a `@panics(never)` function has `panics` (`{function, status, blocking, assumes}`). A change flag can also be `example-removed`, `panics-removed` (breaking) or `example-added`, `panics-added`. The verdict lines count an unproven `@panics(never)` or a failing example at every level.

Since 1.6, the top level has `assumptions` (each `{kind, function, subject, detail, via?}`, as in [`fastc assumptions`](assumptions.md)) and `trusted` (each `{component, detail}`).

Keys are printed in alphabetical order.

## For agents

Run `fastc review` (or the MCP `review` tool: `path`, `since`, `format`) before asking a human to approve a change, and hand them the manifest. With `--since` set to the branch point, it is exactly what the change does to the specification: which promises got weaker, which functions gained capabilities, and which obligations are still only checked at runtime.

```bash
fastc review src/main.fc --since origin/main > REVIEW.md
```

## Limitations


- One file at a time: with `--since`, functions in other module files are taken from the working tree for both versions, so their changes do not show. Review each module file on its own.
- `impl` methods are not listed; free functions and functions in modules are.
- With `--since`, the old version of each function is bound to the *current* spec files, so a spec change does not show as a change to the implementing functions; it shows in the Specs section.
