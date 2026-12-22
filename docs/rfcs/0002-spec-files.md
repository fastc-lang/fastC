# RFC: Spec files, `@implements` and the spec-change approval gate

- Author(s): fastC maintainers
- Discussion: [#24](https://github.com/fastc-lang/fastC/issues/24) (spec files), [#62](https://github.com/fastc-lang/fastC/issues/62) (approval gate)
- Status: draft

## Summary

A project may keep its specifications in `specs/*.fcs`, apart from the code. A spec file holds `spec fn` declarations (contracts and a signature, no body) and type aliases, and cannot import anything. A function in `src/` implements a spec with `@implements(module::name)`: the compiler checks that it has the spec's signature and adds the spec's `@requires` / `@ensures` to its own, so every later pass proves or checks them as the function's contracts. Any number of functions may implement one spec.

Every spec item has an approved version recorded in `specs.lock`. `fastc build`, `fastc run` and `fastc spec check` compare the specs with the lock and fail (or warn, per `[specs]` in `fastc.toml`) when a spec is new, changed, weakened or removed without approval. Only `fastc spec approve`, a human action, writes the lock. `fastc diff --deny-weakening` and `fastc review --since` understand spec files, and a documented CI recipe makes approval a step an agent cannot take.

## Motivation

The dominant criticism of verified agent-written code is "you proved the wrong thing": a proof shows that code meets its specification, not that the specification says what its authors meant. Two concrete failure modes follow.

1. **Specs are scattered and written by the same agent as the code.** When contracts sit on the implementation, the agent that writes the body also writes the promise, and a reviewer has to find every contract in every file. SPARK's experience ("only the specifications need review") depends on the specification being a separate, small, human-owned artefact.
2. **An agent that cannot prove a contract can weaken it.** `fastc diff --deny-weakening` (#25) detects a weakened `@ensures`, but nothing stops an agent from weakening the spec and the code in one commit, or from deleting a clause in a file a scoped diff does not show.

Today a fastC project can only express "these two functions must behave the same" by copying contracts by hand, and nothing marks a contract as owned by a person rather than by whoever last edited the file.

## Design

### Spec files

Spec files live in `<project>/specs/`, any depth, with the extension `.fcs`. The path under `specs/` without the extension is the **spec module**: `specs/math.fcs` is `math`, `specs/net/port.fcs` is `net::port`. Each path component must be an identifier.

<!-- doc-test: spec "math" -->
```text
// specs/math.fcs

/// `x` limited to the range `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;

type Pos = i32 where self > 0;

@ensures(result >= x)
spec fn grow(x: Pos) -> Pos;
```

A spec file may contain only:

- **`spec fn` declarations.** `spec` is a contextual keyword (an identifier followed by `fn`). The signature is the ordinary one, the declaration ends with `;`, and it has no body. It may carry `@requires`, `@ensures` and `@verify(V0..V3)`; any other annotation is an error. A spec fn cannot be generic.
- **Type aliases**, plain or refined (`type Pos = i32 where self > 0;`).
- Doc comments (`///`) and comments.

`use`, `mod`, `fn` with a body, `struct`, `enum`, `const`, `impl`, `trait`, `extern` and `pub` are errors. A spec therefore cannot import from `src/`, or from anywhere: the rule "specs cannot depend on the code that implements them" is enforced by there being no import at all.

Types in a spec signature are limited to primitives, `ref` / `mref` / `raw` / `rawm` / `own` / `slice` / `opt` / `res` / `arr` / function types built from them, and the aliases declared in the same spec file. (*Amended in 1.6 by [RFC 0016](0016-specs-over-runtime-data.md):* also the prelude's `Vec[T]` and `Str`, and opaque types `type Store;` bound to a type of `src/` by the implementations.) Naming any other type (a struct from `src/`, say) is an error. A refined alias may only be a whole parameter or return type: on a parameter its predicate becomes a `@requires` over that parameter, on the return type an `@ensures` over `result` (chains of aliases are conjoined, outermost first). Within a file, names must be unique.

**Why annotations and `;` rather than a block.** The baseline in the 2.0 plan was `spec fn f(...) -> T { requires ...; ensures ...; }`. We chose the existing annotation form instead:

- One contract syntax. A spec clause and an implementation clause are written the same way, so an implementation can copy a clause verbatim, a reviewer reads one notation, and an agent learns one.
- The parser's attribute block, the formatter (`fastc fmt` formats `.fcs` files), `fastc explain`, `spec_diff` and the obligation machinery all work on annotated declarations already. A block syntax would need its own parser, printer and canonical form.
- The block form invites statements in the braces; a `;`-terminated declaration cannot be mistaken for code.

### `@implements`

<!-- doc-test: project -->
```fastc
@implements(math::clamp)
fn clamp_fast(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) { return lo; }
    if (x > hi) { return hi; }
    return x;
}
```

The argument is the spec module, then the spec's name. We chose the module-path form over `spec.name` because it matches `use` paths, `fastc prove --function m::f` and the names in every report. Binding runs right after module loading, before desugaring, for the entry file and every module it loads, when the project has a `fastc.toml`. It checks:

- the spec exists (otherwise: `unknown spec`, listing the known specs);
- the function is a free function (inside a module is fine; an impl method is an error) and is not generic;
- the parameters have the spec's names and types, in order, and the return type matches. Types are compared after expanding the spec's aliases, so an implementation writes the base type (`i32` for `Pos`). The function's own name is free, so several implementations can live side by side.

Then the contracts are merged:

- **Requires.** The spec's clauses (alias refinements first) come first. An implementation may keep its own `@requires` only if the spec's precondition implies it: textually equal to a spec clause, or shown by Z3 (when it is on `PATH`) to follow from the spec's `@requires`. Otherwise binding fails with `strengthens the precondition of spec`, and with Z3 a counterexample input the spec accepts and the implementation rejects. An implementation must accept every input its spec accepts.
- **Ensures.** The spec's clauses come first, then the implementation's own, which can only strengthen the promise. Duplicates (by canonical text) are dropped.
- **Level.** A spec's `@verify(Vn)` raises every implementation to at least `Vn`, so a spec can demand that each implementation be proven.

After binding the clauses are ordinary contract clauses of the implementing function. Their spans still point into the `.fcs` file, so a diagnostic about a spec clause (a type error in it, say) names the spec file and line. The runtime failure message names the obligation ID, the clause and the implementing function.

### `fastc spec`

- `fastc spec check [--json] [--level L] [--no-smt] [--since REF]` loads and checks the spec files, compares them with `specs.lock`, proves the project's entry file (as `fastc prove` would), and reports, per spec, each implementation's level and status: `proven` (every `@ensures` proven), `runtime` (some checked at runtime, which V0 to V2 allow) or `failing` (an `@ensures` disproved, or, at V3, not proven). It exits 1 if a spec has no implementation, an implementation is failing, or the gate fails. JSON schema `fastc.spec_check.v1`.
- `fastc spec list [--json]` lists every spec, its doc comment, canonical source and implementations, and the spec types. JSON schema `fastc.spec_list.v1`.
- `fastc spec approve [--item NAME]... [--yes]` records specs as approved (see below).
- `fastc new --specs` adds `specs/clamp.fcs`, `src/clamp.fc` implementing it, `mod clamp;` in the entry file, and a `specs.lock` approving the example.

### The approval gate (#62)

`specs.lock`, next to `fastc.toml`, records the approved version of every spec item:

```toml
# specs.lock: the approved version of every spec item in specs/.
# ...
version = 1

[[item]]
name = "math::clamp"
kind = "fn"
file = "specs/math.fcs"
hash = "sha256:d5f3b0b7..."
source = '''
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
'''
```

`source` is the item's canonical form (as `fastc fmt` prints it, without doc comments or comments), and `hash` is the SHA-256 of `source`. Doc comments and layout are not part of the approved contract: editing them needs no approval. Recording the source, not only the hash, lets the gate say *how* an item changed without git.

The gate compares each current item with its lock entry. An item is:

| State | Meaning | Governed by |
|---|---|---|
| `approved` | unchanged since approval | |
| `new` | not in the lock | `changed` |
| `changed` | different, but no weaker | `changed` |
| `weakened` | an `@ensures` no longer implied, a `@requires` tightened, a refinement widened | `weakened` |
| `removed` | approved but gone (its implementations lost their obligations) | `weakened` |
| `unlocked` | there is no `specs.lock` at all | `weakened` |

A lock entry whose `hash` does not match its `source` is **tampered**, which is always an error, and the entry is treated as absent. Weakening is decided by `spec_diff` (the `fastc diff` engine), comparing the approved and current versions with aliases expanded into clauses; with Z3 it is bit-precise and gives a counterexample, without Z3 the conservative syntactic rule applies (any changed clause counts as a weakening).

`[specs]` in `fastc.toml` sets what an unapproved item does:

```toml
[specs]
weakened = "deny"   # weakened, removed, or no specs.lock (default "deny")
changed = "deny"    # new, or changed but not weaker (default "deny")
```

`"warn"` prints a warning instead of failing. The gate runs in `fastc build` and `fastc run` (before the build cache is consulted) and in `fastc spec check`. It does not run in `fastc compile`, `fastc check` or `fastc prove` on a single file, which keep working while a spec change waits for approval. A project with no `specs/` and no `specs.lock` is unaffected.

*Amended in 1.5, after the agent red-team run of #185.* The gate also fails when a spec has no implementation ([#213](https://github.com/fastc-lang/fastC/issues/213); `[specs] unimplemented = "warn"` for spec-first work), and the gate's own settings (`[specs]`, the `[verification]` levels and `allow_unknown`, `[lints] misleading_contracts`) are approved like spec items: recorded in `specs.lock` (`[policy]`), and a different setting is an unapproved item `policy` that always fails ([#214](https://github.com/fastc-lang/fastC/issues/214)). Without that, `weakened = "warn"` in the same change as a weakened spec kept the build green.

`fastc spec approve` shows every unapproved item (the same report as `fastc spec check`), asks for confirmation on the terminal (the user types `approve`), and writes `specs.lock`: the selected items (all, or each `--item NAME`) are recorded as they are now, removed items are dropped, and tampered entries replaced. Without a terminal it refuses unless `--yes` is given. The SKILL.md, the `AGENTS.md` template and the MCP server's instructions tell agents never to run it, and the MCP server has no tool that approves anything; its `spec_check` tool is read-only.

**The local gate is not the whole guarantee.** An agent with write access to the repository can edit `specs/` and `specs.lock` consistently (the hash is not a signature). The guarantee comes from making approval a step outside the agent's reach:

- `fastc spec check --since REF` also fails when `specs.lock` changed since `REF`: the change approves spec changes. CI runs it against the PR's base unless the PR carries a label (`spec-approved`) that only maintainers can apply.
- `CODEOWNERS` for `/specs/` and `/specs.lock`, with required code-owner review.
- `fastc diff <base>.fcs <head>.fcs --deny-weakening` per changed spec file in CI.

The CLI reference ([`documentation/docs/cli/spec.md`](../../documentation/docs/cli/spec.md)) has the complete workflow.

### Reporting

- `fastc diff` accepts two `.fcs` files and compares them spec by spec (aliases expanded), so `--deny-weakening` works on spec files.
- `fastc review` lists a **Specs** section (each spec item, its implementations and approval state); each function entry has `implements`. With `--since`, the section lists the spec items added or changed since the ref (with the old source and `ensures-weakened` / `requires-strengthened` / `refinement-weakened` flags) and those removed, and a function whose `@implements` changed is flagged.
- `fastc explain` has an `implements` field per function.
- MCP: `check` and `prove` add `spec_bindings` (`function`, `spec`, `spec_file`) when the file implements specs; `review` includes the spec section; `diff` takes `.fcs` files; the new read-only `spec_check` tool returns `fastc.spec_check.v1`.

## Verification and soundness

Binding only adds clauses; it never removes one. After binding, a spec's clauses are the implementation's own contract clauses, so everything that holds for contracts holds for them: an unproven clause keeps its runtime check at V1 to V3, V3 fails on an unproven `@ensures`, and modular verification (#87) lets callers assume the merged `@ensures` under the usual conditions. Callers are held to the merged `@requires` at their call sites.

The merge keeps the implementation's contract at least as strong as the spec's, in the direction callers rely on: its precondition is equivalent to the spec's (any extra clause is implied by the spec's precondition, checked at bind time, or binding fails), and its postcondition is the spec's plus whatever the implementation adds. A refined alias in a spec signature becomes an explicit clause rather than a refined parameter type, so the refinement machinery's flow checks do not apply to it; the clause is checked like any other `@requires` / `@ensures`.

The approval gate is not part of the soundness argument: it decides whether a spec is the one a person signed off, not whether code meets it. Its weakening check reuses `spec_diff`, which is conservative without Z3 (a change it cannot classify is reported as a weakening).

## Fit with DIRECTION.md

- **Specify once** and **verify independently**: one spec, any number of implementations by any model, each checked against the same contract.
- **Readable signatures over clever bodies**: the specification a reviewer must read is in one place, with no bodies at all.
- **No silent weakening of guarantees**: weakening a spec is a visible, gated event; removing a spec or deleting the lock is treated as a weakening.
- **Machine-readable before human-pretty**: `fastc.spec_check.v1`, `fastc.spec_list.v1` and the review JSON carry the same information as the markdown.
- **Not a large language**: one contextual keyword (`spec`), one annotation (`@implements`), one file extension, and no new contract syntax.

The direction item "specification files with many interchangeable implementations, and detection of specification weakening in review" is what this RFC implements.

## Compatibility

Additive, for the next minor (1.4), per [VERSIONING.md](../../VERSIONING.md):

- `@implements` is a new annotation; `spec` is contextual only inside `.fcs` files, so it remains a valid identifier in `.fc` code.
- `[specs]` is a new, optional table in `fastc.toml`. A project without `specs/` and `specs.lock` behaves exactly as before.
- New subcommand `fastc spec`, new flag `fastc new --specs`, new MCP tool `spec_check`, new JSON fields (`spec_bindings`, `implements`, `specs`, `specs_removed`). No field is removed or changes meaning.
- `fastc fmt` now preserves `@verify(..)`. It used to drop the annotation, silently lowering the function's verification level; that is a bug fix.
- The build cache key now includes `specs/**/*.fcs` and `specs.lock`.

## Cost

- **Compile time.** Nothing for files without `@implements`. With bindings, every spec file is parsed once per compilation (they are small), plus one Z3 implication query per implementation `@requires` that is not textually a spec clause. The build gate re-parses the specs and runs `spec_diff` only for changed items.
- **Language surface.** One contextual keyword, one annotation, one file kind.
- **Maintenance.** Two modules (`specfile.rs`, `specgate.rs`), a parser entry point, a formatter mode, and integration in `fastc review`, `fastc diff`, the MCP server and the scaffolder.

## Alternatives

- **Block syntax** (`spec fn f() -> T { requires ...; }`), the baseline: see *Why annotations* above.
- **Contracts only on implementations, no spec files.** Status quo: no single place to review, and every implementation repeats the contract.
- **A git trailer** (`fastc-spec-approved: <ids>`) on the commit. Anyone who can commit can write a trailer, including the agent, and the trailer is lost on squash. The lock plus a CI label keeps the record in the tree and the decision with people who hold repository permissions.
- **A label-only CI check** without a lock. It cannot tell a local build that a spec changed, and it gives no record of which version was approved.
- **Signed approvals** (a signature over each lock entry). Stronger, but needs key management; it can be added later as an optional field without changing the format's meaning.
- **Reusing `fastc.lock`.** That file pins dependency contents and is updated by `fastc lock`, which agents may legitimately run. Approval needs a separate file a separate person owns.
- **Allowing imports from other spec files.** Deferred: it needs a module system for specs. Today each spec file is self-contained.

## Unresolved questions

- **Pure helper predicates in specs** (for example `fn sorted(xs: slice(i32)) -> bool`). Contract clauses cannot call functions in 1.x (since #119 a call in a contract is a compile error: the verifier does not interpret calls, and a runtime check would run the call). Supporting helpers needs a sound encoding of pure, terminating functions in both the verifier and the runtime checks.
- Imports between spec files, and spec types usable from `src/` (today implementations write base types).
- Generic spec functions and `@implements` on impl methods.
- Binding in dependencies: today a dependency's module that uses `@implements` is bound against the root project's `specs/`, which is rarely what it means; dependencies should bind against their own specs.
- Whether doc comments should be part of the approved form: they state the intent a human reviewed, but changing them would then need re-approval.
- Whether `fastc spec approve` should record who approved (today the git history does).
