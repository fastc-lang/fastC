# RFC: The fastC 2.0 stability promise

- Author(s): fastC maintainers
- Discussion: [#244](https://github.com/fastc-lang/fastC/issues/244), [#326](https://github.com/fastc-lang/fastC/issues/326)
- Status: accepted. The 2.0 reservations are implemented on `feat/2.0-reservations` (for 2.0, after the v1.6 tag); the owner decisions are listed under [Decided](#decided) and the rest under [Open decisions for the owner](#open-decisions-for-the-owner).

## Summary

Freeze the meaning of valid programs at 2.0. Make compact bodies canonical.
Require V3 for release builds by default. Reserve the few names that a
later minor could otherwise take from a program. Keep room for new syntax
in 2.x wherever it cannot change an existing parse or binding.

## Motivation

An agent can name a local `view` today. A library can export a type called
`Handle`. A contract can call a user function called `old`. Each could
silently change meaning if a minor captured the name. Do the conflicting
renames once, with the old compiler's resolver and a reviewable diff.
Apply the same rule to build inputs and the evidence that reviewers see.

## Design

### Normative grammar

At the release tag, the [reference grammar](../../documentation/docs/reference/grammar.md)
is normative for both `.fc` and `.fcs`. Tag the grammar with each minor.
It defines token boundaries, contextual lookahead, grouping and the two
file entry points. The language reference defines static rules. A parsed
program can still fail type checking.

Close these gaps before tagging. This checkout includes RFC 0010 and the
bounded quantifiers of RFC 0012. Some other 1.6 work is on separate branches.

- Complete the payload enum production. Specify construction, contextual
  statement `match`, `=>`, arm blocks, binders, wildcard and trailing commas
  (RFC 0011). Record exhaustiveness as a static rule. Include type
  parameters on `enum` (RFC 0011's 1.6 amendment) and record its static
  rules: parameters used and unbounded, regular recursion, and variants
  imported with their enum.
- Add predicate items, tail calls, untrusted types, `@validator` and the
  constant initializer `embed("name")` (RFCs 0023 through 0026).
- Reconcile the broad binary expression production with the actual chain
  restrictions in bodies and specs. Test literal escapes against the lexer.
  Spell out when a brace starts a block instead of a struct literal.
- Apply the removals and name rules below. Mark future productions as
  reserved. Keep them out of the accepted grammar until their minor ships.

CI must run one corpus through the compiler parser and tree-sitter.
The [parser agreement probes](../../scripts/README.md#parser-agreement)
cover the first set of `.fc` cases, including grouping and binding spans.
Include positive and negative fixtures for every production and ambiguous
prefix. Require complete consumption without recovery, missing nodes or
error nodes for positives. Compare normalized trees, including grouping
and binding sites. Require both parsers to reject syntax negatives.
Test static errors separately. Diff the token and annotation inventories
against this reference. Block a release on drift. Replay every earlier
2.x positive fixture on each minor.

### Canonical output

In 1.6, [the formatter](../../crates/fastc/src/fmt/mod.rs) preserves the
choice of long or short form by default. In 2.0, `fastc fmt` uses the
[RFC 0010 compact pass](../../crates/fastc/src/fmt/compact.rs).
Keep `--compact` as a compatible alias. Use the same output for
`--check`, `fastc fix` and generated examples. Preserve comments and
the file's LF or CRLF convention.

```text
fn bump() -> void { let n: i32 = 1; if (n > 0) { n = (n + 1); } }
```

becomes

```text
fn bump() {
    let n = 1;
    if n > 0 {
        n += 1;
    }
}
```

Drop redundant literal casts only with a known target type. Flatten
left chains of one of `+ * && || & | ^`. Never reassociate. Keep grouping
that disambiguates a struct literal. Only shorten assignments to stable
places. Keep explicit types if inference could lose a refinement.
Keep signatures explicit except for redundant `-> void`. Leave contract
expressions explicit. When in doubt, print the long form. Both forms stay
legal. A second pass must be byte-identical. A minor must keep previously
canonical files passing `fmt --check`.

### Reserved inventory

These are all hard words in this checkout's
[lexer](../../crates/fastc/src/lexer/token.rs), including reserved spellings
without a production. `scripts/check_parser_parity.py` compares these
three lists with the Rust lexer, self-hosted token table and generated
editor grammar. The editor permits reserved names as identifiers or
generic attributes during editing.

```text
fn let const return if else while for switch case default break continue
defer unsafe struct enum opaque extern use mod pub impl trait
void bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 f32ieee f64ieee usize isize
ref mref raw rawm own untrusted slice arr opt res
addr addrm deref at cast sizeof cstr bytes discard
none some ok err is_some is_none is_ok is_err unwrap unwrap_or unwrap_err
unwrap_checked to_raw to_rawm from_raw from_rawm from_raw_unchecked from_rawm_unchecked
true false is_nan is_finite signbit bit_cast mul_hi become capture dyn frozen view
```

Annotation tokens, including the reserved final two lines:

```text
@repr @noalloc @nodiverg @pure @stub @requires @ensures @mem @panics
@purity @complexity @test @verify @implements @example @assert @invariant
@stack @validator @export_checked @alloc @decreases @terminates @overflow
@private @packed @align @bits @depends @globals @declassify
@always @eventually @realtime @draft @step @steps
```

Fixed punctuation and operators:

```text
+ - * / % == != < <= > >= && || ! & | ^ ~ << >> =
+= -= *= /= %= &= |= ^= <<= >>= ( ) { } [ ] , : ; . ... .. -> => ::
```

The [prelude](../../crates/fastc/src/prelude.rs) defines `Caps` and
`CapFsRead`, `CapFsWrite`, `CapNetConnect`, `CapNetListen`, `CapProcSpawn`,
`CapTimeRead`, `CapRand` and `CapEnvRead`. A capability name reserves a
type binding only. It gives no authority to a program.

## Reservations for 2.0

- Hard in 1.6: `become` (#362) and `untrusted` (#363), both decided by the owner. Add `capture`, `dyn`, `frozen` and `view` at 2.0. Include the `frozen::` and `view::` namespaces. Keep `unwrap_checked` reserved after removal.
- Preserve contextual `type`, `where`, `ghost`, `test`, `spec`, `self`, `Self`, `null`, `forall`, `exists` and `in`. Keep `match` contextual. Keep `pred` special only at item start and `embed("name")` only in its initializer context. Include `@validator` from RFC 0025.
- Reserve type heads `labelled(T, L)`, `secret(T)`, `perm(T, p)`, `caged(T)`. Reserve item heads `machine Name {` and `session Name {`. Reserve `ascii "…"` in patterns.
- Reserve `spec pred`, `spec const`, `spec type`, `use spec path::{…}` and `use spec(pkg) path::{…}`. Reserve unqualified `old(expr)` in postconditions. Reserve `in`, `..=` and `==>` in contracts and `in` after the binder in `for x in`. Reserve postfix `?` and `?[path]`. Keep names legal elsewhere.
- Reserve `@private`, `@packed`, `@align`, `@bits`, `@depends`, `@globals`, `@declassify`, `@always`, `@eventually`, `@realtime`, `@draft`, `@step`, `@steps`. These are 13 distinct additions (#326 counted 12). Reject unknown and unimplemented annotations. The module header key `//! @depends = "..."` is a comment and keeps its meaning.
- Reserve `CapThread` (`thread`), `CapAlloc` (`alloc`), `CapMemoryPressure` (`memory.pressure`), `CapLocalIpc` (`ipc.local`), `CapHandleTransfer` (`ipc.transfer`), `CapSignalWatch` (`signal.watch`) and `CapExecMemory` (`Caps.exec_memory`). Reserve one prelude type `Handle[T]` shared by #330 and #338.
- Reserve manifest `manifest_version`, Git `version` and `subdir`, `[trust]`, `[package.assurance]`, root `link_dirs` and `[isolation]`. Reserve contextual `extern "C" isolated(policy = name)`. Reserve bare package names for verified index expansion only. Freeze `[embed]` and embedded hashes in lock v1.
- Leave `async`, `await`, `spawn`, `join`, `atomic`, `par_for`, `try`, `share`, `freeze`, `next` and `priv` ordinary. Use qualified library names for arenas and vector types. No global `Arena` or SIMD names. Defer `@stack_map` under the unknown-annotation rule. These choices follow the consolidated #366 list.

## What the reservations allow

These are proposed shapes for 2.1. A reservation by itself accepts no
new program. New contextual rules must match the full prefix. In
particular, keep calls like `match(x)` and imports like `use spec::x;`
working. Require a different spelling if a new production still overlaps.

| Area | Intended surface and meaning |
|---|---|
| Data (#330) | Fields stay public. `struct Url { @private text: Str }` limits access and construction to the module. Keep current layouts. Add opt-in `@repr(C) @packed`, `@align(8)` and `@bits(3)`. Permit struct and enum declarations in spec files. |
| Sums (#330) | Give `opt` and `res` ordinary generic enum operations. Keep their existing type syntax, constructors, tags and ABI. Add exhaustive expression arms such as `some(Node_Name(ref s)) => s.len` and byte patterns such as `ascii "GET"`. Evaluate the subject once. Value bindings never borrow implicitly. |
| Specs (#331) | `use spec(codec) utf8::{lead};` imports a package predicate. Allow shared constants, types and predicates in spec modules. In `@ensures(lead(b) ==> result in 0..=3)` the range includes 3. `old(x)` reads entry state. Mark unfinished specs `@draft`. Use `@step` and `@steps` for source links to numbered steps, with no proof effect. Drafts confer no verified guarantee. Preserve existing spec locks and approvals. |
| Control (#332) | `read()?` propagates absence or failure. `read()?[map_err]` converts an error once. `for x in it` takes successive copies until `next(self: mref(Self)) -> opt(T)` returns none. Keep C-style loops. |
| Functions (#332) | `capture[n] \|x: i32\| -> i32 { return x + n; }` has an explicit environment. Keep ordinary `fn` a thin function pointer. Preserve lexical binding and existing function value rules. Only `dyn Renderer` opts into a dispatch table. Existing trait resolution stays static. |
| Sharing (#332, #342) | `frozen(v)` consumes an owner. `frozen::share(addr(f))` shares immutable data. `struct Window { data: view(u8) }` carries the inferred region of `view(addr(buf))`. No new lifetime word. The window cannot outlive the buffer. Keep `slice(T)` writable with its existing ABI. |
| Flow (#337) | `labelled(u32, Site)` records origin. `secret(T)` restricts disclosure. Check `@depends(result: x)` and `@globals()` against flows. Report explicit `@declassify` exceptions. |
| Permissions (#338) | `ghost k: perm(u8, p)` authorizes access to a region. Track consumption only for permission tokens. Ordinary ghost locals remain nonlinear. `caged(T)` is an offset checked against a cage. Keep raw pointer ABI. |
| Protocols (#343) | `machine Fetch { ... }` declares states and transitions. Check `@always` invariants and `@eventually` progress under stated assumptions. `session Chat { ... }` restricts channel operations by endpoint state. |
| Parallelism (#345) | `par::fork_join(...)` joins before borrowed storage expires. `par::par_for(...)` splits disjoint ranges. `@realtime` restricts blocking and allocation. Charge `account::try_alloc(...)` against a delegated budget. |

Use `thread::spawn`, `thread::join` and library atomic operations with
explicit ordering. Pass thread authority at creation. Move owners into
workers or lend disjoint places until join. Use `io::next` for events.
Gate local IPC, handle transfer, signals and pressure notifications
separately. No operation gains authority by importing a name.

For #307 choose handles. A host can move objects behind a table.
`Handle[T]` is an opaque copyable identity. Lookup checks the table,
slot and generation. A stale identity returns an error. Keep the object
stationary during a loan. An optional host can supply arenas, tracing
and root maps. fastC needs no collector or mandatory runtime.
Require `jit::check` and `exec::seal` with executable memory authority.
There is no safe unchecked conversion from bytes to a function.

## Migration to 2.0

Ship a preview of `fastc fix` with a 1.x parser before enforcing the
changes. Report a stable diagnostic code, source span, reason, proposed
edits and any manual action in JSON. Apply edits by resolved symbol
across modules, imports, fields, specs and uses. Never edit strings or
comments by substitution. Recheck the result. A second run must do nothing.

| Change | Migration |
|---|---|
| #362 makes `become f(args);` a guaranteed tail call | Ship the identifier rename with 1.6 and call out the early break in its release notes. Lower self calls to loops. Require guaranteed tail calls for other targets or diagnose lack of support. |
| Hard words and reserved type bindings | Rename each conflict, including `become`, to a fresh spelling such as `view_2` or `Handle_2`. Increment the suffix until it is free in every affected scope. Report public API changes and stop for external symbol names or unavailable clients. |
| Contextual overlaps | Qualify a user call such as `old(x)` in a postcondition when possible. Otherwise use the same fresh rename. Leave unrelated identifiers alone. Annotation names need no rename. |
| Remove `if let x = unwrap_checked(e)` | Preview `fastc fix --unwrap-checked --dry-run FILE`. It selects `some(x)` for `opt` and `ok(x)` for `res`, preserves both blocks and evaluates once. Resolve type errors before applying the edits. The 1.x parser still accepts the old form. |
| Deprecate `@panics(no_explicit)` but keep it valid through 2.x | Offer `@panics(never)` only after proving the stronger claim including all callees. Otherwise keep the explicit trap ban and report the remaining obligations. Never delete the annotation. |
| Canonical formatting | Run the compact pass after semantic edits. Keep long declarations, parentheses, explicit casts, assignments and `-> void` legal. No other long form is removed. |
| Release builds default to V3 | Run discharge and list failures by obligation ID. Offer reviewed project or function level changes such as `@verify(V2)` where permitted. Never silently add an exception or approve a spec diff. Implemented on the 2.0 branch ([#50](https://github.com/fastc-lang/fastC/issues/50)): `[verification] release` defaults to `"V3"`; a failing release build lists every unproven obligation by ID, then how many remain and the migration path (`fastc fix --v3`, which adds only proven clauses and never weakens a contract; or the explicit project opt-outs `release = "V2"` and `allow_runtime_checks = true`). There is no per-function downgrade yet (see the open decisions). |
| Manifest collisions and missing pins | Rename conflicting import keys and their uses together. Show the exact graph and hashes for review via `fastc lock --migrate`. Never choose a new revision or trust local bytes automatically. |

`untrusted` is a hard keyword (owner decision). Keep the current return types of `net::recv`,
`fs::read_bytes`, `io::read_line` and `proc::output` throughout 2.x.
Offer the corresponding `*_untrusted` readers for callers that require
validation. A default flip would force every caller to choose a validation
policy. A fixer cannot infer that policy. Never insert an assumption to
make a migration pass.

## Packages and build inputs

Adopt the #367 schema at 2.0. Reject unknown dependency keys and mixed
sources. Accept a local `path` alone or `git` with at most one of `rev`,
`tag`, `branch` and optional `sha256`, `sigstore` and `subdir`.
Reject reserved future keys until supported. Fold hyphens in import keys
to underscores. Diagnose both spans on collisions, including explicit
imports. Preserve prelude imports and type identity, core names and Git
URLs, and URL-based `fastc add`. A verified index may later expand a
bare name to an exact Git source.

`fastc = ">=X.Y"` has no implicit ceiling. Each core package has its own
MAJOR.MINOR. Resolve one version per package per program. Record package
name, source, selected subdirectory, commit, tree digest and dependency
edges with aliases. Unify identical identities. Reject conflicting pins.
Only explicit updates can advance them.

Freeze `lock_version = 1` in `fastc.lock`. Hash the selected tree in
sorted relative UTF-8 slash-path byte order. Feed SHA-256 each path,
NUL, big-endian u64 byte length and file bytes. Use unfiltered Git blobs.
Exclude directories named `.git`, `target` and `build` at every depth.
Forbid excluded inputs, symlinks, submodules, special files and case
collisions. Record SHA-256 for each declared `[embed]` file too.
Reject mismatches. Report dirty local paths in development. Require
matching snapshots for release and locked builds.

Builds read locks without writing. An absent Git pin is an error at 2.0
(owner decision). Read complete verifiable v0 pins throughout 2.x. Verify under v0
rules before conversion. Show digest and graph changes before writing v1.
The root controls evidence, verification exceptions and baseline updates.
Dependencies cannot relax them. Keep valid `specs.lock` approvals intact.
Changes to signed content still require review.

Keep native inputs declarative and contained in reviewed trees. Process
the root first, then dependencies by first lexical key path. Preserve
declaration order and take the first occurrence of duplicates. Reject
path traversal and flag injection. A future isolated extern block selects
a root policy. It cannot grant itself access.

## Verification and soundness

Keep the [threat model](../../THREAT_MODEL.md) explicit. V0 skips user
contracts but keeps safety checks. V1 checks every clause at runtime.
V2 stays the development default. V3 becomes the release default per
[DIRECTION.md](../../DIRECTION.md) and [RFC 0014](0014-v3-no-runtime-traps.md)
(implemented on the 2.0 branch, #50; adoption on the repository's own
programs is measured by `benchmarks/v3-adoption`, #285, and is still
below the 90% target there).

Elaborate equivalent spellings to the same typed operations. Generate the
same VIR paths and obligations. Model integers at target width in SMT.
Check branch assumptions, variant tags, bounds and arithmetic guards
before using facts. An unsupported operation or solver timeout supplies
no proof. Keep residual checks at V2. Fail strict V3 on unproved required
clauses, safety checks, call obligations or unmodelled traps. Retain entry
checks for unproved callers. Expose approved exceptions in review.
Neither termination nor the behavior of foreign code follows from V3.

Preserve [escape analysis](0007-escape-analysis.md), [owner moves](0008-heap-ownership.md)
and [exclusive loans](0016-no-alias-mref.md). Track provenance through
fields, captures and joins. Reject escaping locals, uses after moves
and overlapping live mutable loans. Keep shared `ref` semantics.
VIR may preserve a length across a write only where exclusion is established.
Raw pointers, legacy slices and unsafe code confer no new no-alias facts.
Erase proof-only tokens after checking. Keep dynamic generation, cage
bounds and allocation checks wherever static guarantees are insufficient.

## Compatibility in 2.x

Apply [VERSIONING.md](../../VERSIONING.md) to each minor. A breaking
change waits for 3.0. Correcting a documented bug can ship in a minor.
Fix unsound proofs in the next minor even if builds fail. Publish the
affected versions, obligations and migration in the soundness record.

| Boundary | Breaking change | Allowed in a minor |
|---|---|---|
| Language | Reject valid code, change a parse, lookup, evaluation order, move, layout, trap or observable result | Accept previously invalid syntax without capturing valid uses |
| Prelude | Change a public signature, type identity, authority, contract or behavior | Add opt-in modules and nonconflicting APIs |
| CLI and JSON | Remove or reinterpret a documented flag, exit status, diagnostic code, obligation ID scheme, field, type or verdict | Add flags, commands and optional fields that readers can ignore. Version incompatible schemas alongside the old one |
| Manifest and lock | Change defaults, resolution, digest rules, accepted pins, approvals or build inputs for an existing project | Add opt-in keys with unchanged old behavior |
| Generated C ABI | Change public symbol names, calling conventions, widths, alignment, offsets, tags or payload layout on the same target ABI | Change private helpers, temporary names, C formatting and internal IR |
| Verification | Weaken a guarantee, silently drop a check, or regress a valid strict build under the same inputs, target, settings and proof budget | Prove more and remove the corresponding checks. Improve diagnostics and counterexamples |

Freeze documented JSON for diagnostics, `discharge.json`, `caps.json`,
`explain`, `context`, `diff` and review. Test old consumers. Human prose,
solver traces, timings and cache layouts may vary. Invalidate stale proofs
when semantics change. A timeout is never a successful proof.

Lower to portable C11 on GCC, Clang and MSVC. Compare ABI within each
target and calling convention. Keep public headers usable by existing C
clients. Use byte storage and explicit masks for packed bits. Avoid
implementation-defined C bit-field order and unaligned typed loads.
Reject unsupported layout or tail-call guarantees at the source span.

## Cost and alternatives

The main cost is maintaining two parser test suites, migration fixtures
and ABI probes. Reservations add no runtime work. Keeping both formatter
outputs canonical saves one diff but gives agents two targets. Removing
all long forms would discard useful type information. Reserving every
library verb would force avoidable renames. Default-private fields would
break existing constructors. Explicit privacy leaves those intact.

## Staging and acceptance tests

1. Before the freeze, land the missing 1.6 productions and publish the
   inventory diff. Test quantifier versus function calls, `match(x)`,
   nested payloads, spec files and malformed arms in both parsers.
2. Ship the migration preview. Test name shadowing, suffix collisions,
   exported types, contextual calls and both `unwrap_checked` variants
   with a side effect. Compare program output, typed trees and obligations
   for equivalent rewrites. Test comments, CRLF and formatter idempotence.
3. Gate the release candidate on old JSON readers and C clients compiled
   against frozen headers on all three compilers. Check sizes, offsets,
   calls and round trips. Test dirty paths, edited embedded bytes,
   conflicting pins, v0 conversion and a read-only offline rebuild.
4. Replay passing and failing V3 fixtures and V2 runtime traps. Inject
   timeout, stale-cache and alias cases. Require visible failures or
   retained checks as appropriate. Repeat the full suite on each minor.
   Admit a 2.1 feature only with tests for old identifiers and new syntax.

## Decided

- `become` and `untrusted` are hard keywords from 1.6, with `fastc fix`
  renames and release notes (owner decision, 2026-12-23, #326).
- An absent Git pin is an error at 2.0. The migration is `fastc lock`
  (owner decision, 2026-12-23, #326; implemented in #385).
- The 2.0 reservations above. `capture`, `dyn`, `frozen` and `view` are
  hard keywords with no production: any use is the error "`view` is
  reserved for 2.1 (views and iteration); rename it — `fastc fix` can",
  and `fastc fix` renames an identifier to `view_2` (the first free
  suffix) one file at a time, like `untrusted`. Each of the 13 reserved
  annotations is the error "`@packed` is reserved for a later release
  (engine data types)". A struct, enum, opaque type, alias, trait or
  type parameter named after one of the 7 reserved capabilities or
  `Handle` is an error with a rename hint; such names have no automatic
  fix, because the rename must follow the symbol across files. Every
  contextual form is rejected by the 1.6 parser and stays rejected; its
  words stay names elsewhere. The [grammar](../../documentation/docs/reference/grammar.md#reserved-for-later-releases)
  lists them all.

## Open decisions for the owner

- Approve compact output after reviewing the RFC 0010 trial and repository
  diff. Confirm the one removal and the retained weak panic annotation.
- Decide whether the four existing readers keep their signatures (this
  draft's recommendation) or return `untrusted(T)` at 2.0.
- Decide which root approvals a per-function release downgrade requires.
- Confirm the public C export and target matrix for the ABI fixtures.
  Name the tree-sitter revision that must pass the release corpus.
