# RFC: Where data may go, and what a secret may control

- Discussion: [#337](https://github.com/fastc-lang/fastC/issues/337)
- Status: draft (2.1)

## Summary and motivation

A network capability can authorise two requests. It says nothing about which
one may carry a cookie. Even a validated cookie (#314) can go to the wrong
renderer. Put an upper bound on dependencies in the signature, give data a
destination policy that survives calls, and separately constrain observable
operations on secret integers.

## Reservations for 2.0

- #337 — Reserve the contextual type heads `labelled(T, L)` and `secret(T)` only in type position. No hard keywords.
- #337 — Reserve function annotations `@depends`, `@globals`, `@declassify`. No new capability names.
- #337 — Keep `read`, `write`, label names and path roots contextual inside clauses. Keep ordinary calls named `secret` legal. Fix the opt-in boundary now. Requiring summaries on existing APIs or changing existing crypto or I/O signatures later would break callers.

## Design

Proposed fragments use an explicitly imported library called `flow`.

```text
@globals()
@depends(result: req.origin, jar)
fn cookies_for(req: ref(Request), jar: ref(CookieJar)) -> CookieList { ... }

@globals()
@depends(result: x)
fn forward(x: labelled(u32, SiteA)) -> labelled(u32, SiteA) {
    return x;
}

@globals()
@depends(result: a, b)
fn equal_byte(a: secret(u8), b: secret(u8)) -> secret(bool) {
    return a == b;
}
```

### What an output may depend on

One `@depends(output: input, ...)` per output, an empty list for a constant.
Paths start at a parameter or named state and select fields through implicit
dereference. A prefix covers all descendants. Indexing reads the whole
collection and the index. Inputs denote entry values, including lengths and
reachable contents. For example, reading `req.path` in `cookies_for` would
exceed the declared bound even if the request came from a validator. Outputs denote `result`, caller-visible writes through
parameters and written state. A retained field depends on its old value.
Reject unknown paths and overlapping output clauses. Missing outputs depend
on everything. The bound allows ignoring an input.

`@globals(read: clock)` permits reading the clock. Add a second clause
`@globals(write: stdout)` to allow output. Each mode takes a comma-separated
list, both modes may name the same state, and `@globals()` allows neither.
These are abstract resources in trusted library summaries (including standard
streams and socket effects), since fastC has no mutable globals. A read
supplies the entire external input stream. A write denotes the ordered trace
of events including destination, occurrence and payload, so printing a
constant conditionally depends on the condition. Require the usual capability
or handle independently. Missing `@globals` permits all effects. Unannotated
callees have both worst-case defaults even when their bodies look harmless.

### Origin policy

`L` resolves to the identity of a declared marker struct, including its module.
Start with scalar payloads and separately labelled fields. Public values can
acquire a label on assignment. Operations carry the union of their inputs'
labels. An output must admit every contributing label, so a combination of
two distinct origins cannot be stored in either. Check this at each write,
argument and return, including generic instantiations. A network adapter for
SiteA accepts only public or SiteA data and must bind its endpoint to SiteA.
Ordinary streams are public. Treat HttpOnly and script-visible data as
distinct labels even within a site.

Static labels suit fixed partitions. For dynamic sites a trusted dispatcher
must check the canonical origin and bind source and endpoint within one
isolated instance before applying a static policy. Reusing one marker across
arbitrary concurrent sites proves no separation between them. Report the
adapter and that assumption. Validation alone cannot change a label.

```text
@declassify
@globals()
@depends(result: matched)
fn publish_match(matched: secret(bool)) -> bool {
    return flow::release(matched);
}
```

Allow release only as the sole return expression of a named, single-input,
side-effect-free function with these clauses. It removes one outer qualifier
for the declared destination. Keep the dependency edge. Require an exact
approved .fcs binding for project builds using release, and reject standalone
code generation without that policy. List each release, caller and type pair
in review. Approval trusts the decision to expose that value, including how
often callers may ask. A boolean oracle can still disclose data. Review
changes to callers as well as the approved signature.

### Secrets

Allow `secret(u8)`, `secret(u16)`, `secret(u32)`, `secret(u64)` and
`secret(bool)`. A secret is an additional qualifier independent of origin.
Public operands can lift to secret.
Use `labelled(secret(u8), SiteA)` for a byte with both restrictions.
Apply the word rules through the label and preserve it on the result. Equality yields a secret boolean.
Initially allow copies, bitwise operations on words, unsigned wrapping
addition and subtraction, equality, and `flow::select(mask, x, y)` on words
with a secret boolean mask. Evaluate both values eagerly. The result stays
secret. A public-length `slice(secret(u8))` has public base and length.

Reject secret conditions (including short circuit, loops and pattern
selection), indexes, addresses, allocation sizes, dispatch, division or
remainder with either operand secret, variable shifts and every operation
outside the list on secrets. Reject secret-dependent traps and executable
contracts even in debug builds. No implicit formatting, raw casts or FFI.
Check all reachable code handling secrets, including generic specialisations
and generated helpers. Reject unresolved targets. Release ends the trace
restriction for the disclosed value only.

## Verification and soundness

Extend [VIR](../../vir.md) with source sets on values and memory places.
Initialise each input leaf with its path. Union the operands and controlling
predicates at assignments, calls, stores and returns. Include predicates
controlling whether execution continues after an early exit. Iterate loops
to a finite fixed point, including zero iterations. Substitute actual paths
into callee summaries and include the caller's control dependencies on
effects. Check recursive summaries simultaneously against every body.
Reject unmodelled effects in restricted code. Include implicit checks, drops
and deferred actions. Reject origin-dependent control in the first labelled
subset to avoid leaks through skipped actions or traps.

For two normally returning executions agreeing on the listed inputs and
external streams, each covered output must agree. This is a conservative
structural check, so even `x ^ x` can fail a constant-output clause.
It excludes termination, resource exhaustion and timing. The separate
secret rule requires identical branch decisions, memory addresses and
operation classes for equal public inputs up to explicit releases, comparing
runs with equal prior disclosures. Assume identical public memory layout.
Neither property can be checked by observing one run. Enforce them as type
checks at V0 through V3, regardless of solver settings.

Represent secret words by ordinary width-accurate SMT bitvectors for value
proofs. For each allowed primitive check paired VIR executions with shared
public inputs and independent secret bits for unequal observations. Require
unsatisfiability before admitting the primitive. Compose by the structural
rule above. No SMT simplification licenses a forbidden use. Ordinary public
checks retain the existing V1 runtime, V2 discharge and V3 proof rules.

### Ownership, escape and aliases

Qualifiers preserve moves and loans ([0007](../0007-escape-analysis.md),
[0008](../0008-heap-ownership.md), [0016](../0016-no-alias-mref.md)).
No relabelling through a reference, including a shared view of writable
storage. Track a write through an exclusive reference on its covered place.
Union influences across all possible aliases for slices, retain old contents
on partial writes and require identical storage qualifiers on overlapping
views. Reject uncertain cross-label aliases. Do not admit raw pointers,
unsafe blocks or opaque external calls into a checked region except for
explicit trusted adapters with reviewed summaries.

### C11 and the claim on a binary

Erase labels. Lower words to fixed-width unsigned C with unsigned
intermediates at least 32 bits wide and conversion back at each operation.
Represent booleans canonically as 0 or 1. Select with an all-bits mask
from unsigned zero minus that bit and combine both words with bitwise
operators. No conditional expression or secret-indexed table.

As [threat model hole 7](../../../THREAT_MODEL.md) explains, gcc, clang
and MSVC can introduce branches. Require a post-link check for executable
builds using secrets. Propagate secret inputs through registers, flags,
spills and calls from the final ABI map. Reject secret-dependent control,
addresses or operands of variable-latency instructions, unknown instructions,
missing mappings or unsupported target profiles. Bind the verdict to the
exact image and CPU profile, including linked helpers and LTO output.
A C-only export carries a source verdict only. Until a profile is supported
fail the secret executable build. The checker, ABI mapping and instruction
latency model are trusted. No claim about elapsed cycles, speculation,
power, zeroisation or existing crypto APIs.

## Agent feedback, compatibility and cost

Add stable rule IDs, source and sink spans and a shortest dependency path to
JSON. For example, `FLOW001 jar.token -> early return -> result` suggests
separating the lookup from the decision. `CT001 secret index at at(t, i)`
suggests a fixed public traversal with selection. Never suggest a release
or print secret values. Show inferred bounds beside declared ones. Treat
wider bounds, new releases and dropped labels as spec weakenings.

Following [VERSIONING.md](../../../VERSIONING.md), migrate conflicting type
heads or annotations at 2.0. In 2.1 add only opt-in syntax, explicit imports
and optional report fields. Keep existing behaviour and defaults. Cache
bitsets by body, policy and transitive summaries. Budget the binary pass
separately. Labels add no storage. Selection evaluates both arms.

## Alternatives and fit with direction

[SPARK](https://docs.adacore.com/live/wave/spark2014/pdf/spark2014_rm/spark2014_rm.pdf)
separates global effects from dependencies. Keep that distinction so a
reviewer can see a read even when its value is discarded.
[HACL*](https://github.com/hacl-star/hacl-star) demonstrates secret
independence alongside functional proof. Borrow the secret abstraction
while keeping proofs automatic.
[Jasmin](https://github.com/jasmin-lang/jasmin/blob/main/docs/source/tools/ct.md)
checks control and memory access patterns, a useful diagnostic vocabulary.
[ct-verif](https://crocs-muni.github.io/ct-tools/tools/ct-verif) checks
optimised LLVM IR relationally. Paired primitive checks keep queries small
and inspecting the final image also covers non-LLVM toolchains. Testing
alone misses paths. Process isolation remains useful where the source and
sink bindings cannot be trusted.

## Staging and acceptance tests

1. Parse clauses and check summaries. Accept the field example, reject a
   read of a sibling field, conditional print, aliased slice write and
   hidden transitive effect. Snapshot paths and invalidate cached callers
   after widening a dependency.
2. Check labels across modules. Accept same-site forwarding. Reject a
   cross-site store, generic laundering, script access to HttpOnly data and
   an unapproved release. Check all four levels and spec diffs.
3. Add secret primitives and VIR tests. Compare all byte pairs with a
   reference evaluator. Reject secret loops, table reads, divisors,
   dividends, assertion guards and calls through unknown functions.
4. Compare C and VIR results under gcc/clang at O0/O2 and MSVC at Od/O2.
   Inject a branch, a secret spill address and a missing helper summary into
   checker fixtures. Require rejection even with a warm cache. Publish
   supported profiles and measured costs before enabling binary claims.

## Unresolved question

Which dynamic origin policies need instance identities within one process?
Keep them outside the static guarantee until the dispatcher can express them.
