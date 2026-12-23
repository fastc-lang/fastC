# RFC: Reusable specs, proposals and algorithm steps

- Discussion: [#331](https://github.com/fastc-lang/fastC/issues/331)
- Status: draft (2.1)

## Summary and motivation

In rbrowse, eight files repeat one layout bound 135 times. Three specs describe UTF-8 decoding at different strengths. Give reviewers one definition to approve and show them every promise affected by changing it. Let an agent propose the next contract alongside working code and link implementations to numbered algorithm steps.

## Reservations for 2.0

- #331 adds no hard keywords, prelude names or capabilities. Keep `spec`, `pred` and `in` contextual. Reserve `spec pred`, `spec const`, `spec type`, `use spec path::{…}` and `use spec(pkg) path::{…}` in declaration/import positions only. Reuse `spec fn` and ordinary `use` in spec files.
- Earmark exactly `@draft`, `@step` and `@steps` as annotations. Reserve unqualified `old(expr)` only in postconditions and infix `in`, `..=` and `==>` only in contract expressions. Preserve quantifier `in` and `..`. No global token or identifier ban.
- Freeze the separation of bodyless signatures from executable definitions and keep existing locks and approval defaults valid. Reinterpreting an existing call, forcing reapproval of untouched specs or silently exempting an approved item from the gate would be breaking. No such change is required.

## Design

### Modules and names

```text
// specs/common/layout.fcs
spec const LIMIT: i32 = 536870912;
spec type LayoutUnit = i32 where self >= -LIMIT && self <= LIMIT;
spec fn is_separator(b: u8) -> bool = b in {9, 10, 12, 13};
spec pred is_space(b: u8) = is_separator(b) || b == 32;

// specs/flex.fcs
use common::layout::{LayoutUnit, is_space};
use spec(codec) utf8::{lead};

@ensures(is_space(b) ==> result == 0)
@ensures(lead(b) ==> result in 0..=3)
spec fn classify(b: u8, width: LayoutUnit) -> i32;
```

Module names are paths below `specs/` as in [RFC 0002](../0002-spec-files.md). A plain import in a spec resolves from that package's spec root. `use spec(codec)` selects the direct dependency named `codec` in the manifest, using its pinned, hash-checked sources. From source files write `use spec common::layout::{LayoutUnit, is_space};` or the explicit package form. No implicit search through dependencies, globs, re-exports, imports from implementation code or new fetch during checking. Reject duplicate local names and cycles with the entire path. Load only explicitly reached dependency modules. Each module exports its active declarations, including existing bare aliases and [spec data types](draft-engine-data-types.md).

Resolve names at definition sites. Preserve nominal type identity and expand aliases with their refinements under existing placement rules. Source imports expose types and contract names, with predicates, constants and expression functions confined to specifications. A bodyless signature can be imported into another spec and referenced from source via `@implements` using its local imported name. Keep existing fully qualified bindings. Imported obligations follow the definition, including verification level and parameter names. Count implementations in the declaring package for its existing gate. A consumer need not implement every signature in a library it imports.

A `spec const` binds a typed literal or closed combination of literals and earlier constants using total built-in operations. Reject overflow outside the declared literal range and ill-defined expressions. A `spec pred` abbreviates a boolean expression function. A `spec fn` ending in `= expression;` is a typed contract definition, callable by other spec functions and predicates. Permit only pure contract expressions over explicit arguments and spec definitions. No recursion, allocation, mutation, ambient state, capability use, FFI, implementation calls or build-time execution. Definitions have no independent preconditions in 2.1. Check definedness at each use under the caller's path conditions.

A `spec fn` ending in `;` still describes potentially many implementations. Its clauses may call definitions. Calling the signature itself is an error with a suggestion to extract a predicate. Picking an implementation or assuming a result satisfying an arbitrary postcondition could introduce effects or make a contradictory spec prove anything.

### Contract expressions

```text
@requires(deref(p) in 0..100)
@ensures(deref(p) == old(deref(p)) + 1)
@ensures(old(deref(p)) in {0, 9} ==> deref(p) in {1, 10})
spec fn advance(p: mref(i32)) -> void;
```

- `x in {a, b, …}` evaluates the subject once and tests equality left to right, stopping at the first match. Require a nonempty list of the subject's equality-comparable scalar type. Context-type literals and reject implicit narrowing.
- `x in lo..hi` means `lo <= x && x < hi`. `x in lo..=hi` includes the upper endpoint. Use one integer type and its signedness. Evaluate x and lo once, hi once only if needed. Reversed intervals are empty. Never increment hi. Membership has comparison precedence and cannot chain. Ranges are syntax within membership, with arithmetic endpoints or parenthesised expressions. Existing bounded quantifiers retain their grammar.
- `a ==> b` is right-associative below `||`, with exactly the evaluation of `!a || b`. Generate obligations for b only on paths where a holds. Parse contiguous punctuation in the contract parser without retokenising ordinary code.
- `old(e)` reads e after entry requirements and before any body effects. It is legal only in an ensures clause. Initially allow scalar parameters, scalar field paths, scalar dereferences of parameter references and slice lengths. Require total, initialised reads valid at entry even when the postcondition short-circuits. Reject indexing, calls, nested snapshots, result, locals, raw access and snapshots of references, owners or buffers. Snapshot the scalar value once per distinct projection. Ordinary reads in the postcondition see exit state.

### Approval and drafts

Record one canonical definition per item. For an importing item, hash the typed definition and a sorted list of resolved dependency identities and digests, recursively. Include module export digests for explicit imports so even a sibling export edit is reported to all importing specs. Include dependency pins, refinements, layouts and step inventories. Keep legacy canonical bytes and lock records for unchanged old items. Version only new records. Use the same closure for proof and incremental cache invalidation.

Review the common definition once by digest. Record each consumer's binding to that digest in its approved closure. A change produces one review group listing every affected spec, import chain and old/new effective clauses. Re-run weakening checks on expanded contracts. Report undecidable comparisons as unknown and require review under the existing gate. Approval can acknowledge the group together. A dependency's signature cannot approve a new binding on behalf of the consuming project. Preserve [RFC 0009](../0009-attributable-spec-approvals.md) signer checks, baseline comparisons and policy locks.

```text
@draft
@ensures(result in 0..=3)
spec fn next_class(b: u8) -> i32;
```

An item prefixed with `@draft` lives in a separate proposal table. Drafts can reference active items or other drafts. Parse all files, but resolve and check proposals separately. List them with diagnostics in `fastc spec check` and review. A well-formed proposal, even with unresolved names or no implementation, has no build obligation, lock entry, generated code, assumption or proof. Syntax errors that prevent item separation remain file errors. Active imports, calls and implementations targeting a draft fail. Never allow a draft to shadow an active item.

Marking an approved item draft counts as removing the active item, including in cached builds and review against the baseline. Propose a replacement under a fresh name. Promotion removes the marker and submits the ordinary new or changed item for human `fastc spec approve`. Approval skips drafts. Editing a marker cannot confer approval. Draft-only files must not activate a new policy-lock requirement in a previously spec-free project.

### Algorithm steps

```text
// specs/scan.fcs
@steps("https://example.org/scan#consume", 1, 2, 4)
spec fn consume(b: u8) -> u8;

// src/scan.fc
@implements(scan::consume)
@step("https://example.org/scan#consume", 1)
fn consume(b: u8) -> u8 {
    @step("https://example.org/scan#consume", 4)
    return b;
}
```

A locked `@steps` inventory names a literal URL with fragment and distinct positive integer steps. It may repeat for different URLs. Repeatable `@step(url, number)` attaches to the next function or statement. Match URL bytes exactly. Never fetch a page. For each implementation, `fastc review` compares the function and its own statements with the spec inventory. Here it reports 1 and 4 linked, 2 missing. List all spans for duplicates, flag unexpected numbers and report citations without an inventory as untracked. Never infer completeness from the largest number. These are source links only. Dead code may carry a link. Neither execution nor correctness follows.

## Verification, ownership and C lowering

Resolve and typecheck once, then lower to shared VIR expressions with fresh bindings for arguments evaluated once in order. Preserve short-circuit paths through expansion. Encode membership as equality disjunctions or signed/unsigned bitvector comparisons, implication as logical implication with guarded definedness conditions. Use distinct entry and exit SSA values. At calls bind entry symbols to actuals before havoc of writable regions, then relate fresh exit values only through justified callee guarantees. Preserve existing assumptions for runtime-checked callees. Forget unsupported facts instead of equating old and new memory.

Apply [RFC 0016](../0016-no-alias-mref.md) to actuals before expansion. A snapshot reads through the existing loan and stores no address. It neither moves an owner nor extends a borrow. Allow no escape, second writable alias or hidden duplication of an exclusive reference through substitution. Keep reachable-region invalidation conservative across calls. Imported definitions grant no authority.

For GCC, Clang and MSVC emit portable C11 typed locals, guarded branches and existing checked arithmetic helpers. Capture required snapshots before mutation and check ensures at every normal exit against the same return value and final state as VIR, including deferred effects. No macros with repeated arguments. Erase unused snapshots and all review metadata. V1 runs checks, V2 retains every unproved check including predicate safety checks, strict V3 rejects unresolved obligations. Bound expansion and solver work. On solver exhaustion keep executable checks, and reject with an expansion trace if even runtime lowering exceeds compiler limits.

## Compatibility, diagnostics and alternatives

Under [VERSIONING.md](../../../VERSIONING.md) these forms extend rejected syntax. Contract calls to `old` are already rejected. Ordinary identifiers and functions named `old`, `in` and `pred` remain legal where legal today. Preserve CLI exit conventions and JSON fields. Add `drafts`, `affected_specs` and `step_coverage` arrays to relevant reports. Give agents stable diagnostic codes, definition and use spans, the import path, a concrete fix and counterexamples labelled with entry and exit values. Derive obligation IDs from the invoking clause and expansion path so two uses remain distinguishable.

Copying predicates saves resolver work but permits silent divergence. Text macros lose hygiene and duplicate checks. Inferring missing steps from the network makes builds depend on mutable input. Hashing complete imported modules costs extra review on unrelated edits. Shared definition graphs and grouped review keep that cost visible and bounded, consistent with [DIRECTION.md](../../../DIRECTION.md).

## Staging and acceptance tests

1. Add module resolution and lock closures. Import a refinement and predicate through two files and a pinned package. Change one bound and require both consumers in review after a warm build. Reject cycles, pin drift and source imports. Compare untouched legacy locks byte for byte.
2. Add definitions, sugar and snapshots to VIR and C together. Prove advance, then mutate the increment and require a counterexample. Test inclusive maximum, reversed bounds, skipped division by zero, forbidden owner snapshots and aliased arguments. Compare V1 and V2 on GCC, Clang and MSVC. Force unknown and require strict V3 failure.
3. Isolate drafts. Build with an unimplemented proposal, reject active use and detect demotion against a signed baseline. Promote with a human approval fixture and verify normal enforcement resumes.
4. Round-trip annotations through formatting. Snapshot JSON for two implementations with different missing steps, repeated citations and an unknown URL. Run offline and verify that changing a statement anchor changes review without changing proof results.
