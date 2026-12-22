# RFC: Permissioned raw memory, caged offsets and external handles

- Discussion: [#338](https://github.com/fastc-lang/fastC/issues/338)
- Status: draft (2.1)

## Summary and motivation

An allocator needs to split a raw block without handing both clients the
same bytes. A moving collector needs to retire the old location after a
copy. Today a call to `mem::free_bytes` in unsafe code leaves neither
obligation visible to a caller. Give verified routines a move-only proof
of access. For a different threat, a corrupted object in a JS heap, keep
every dereference inside a cage and mediate external access through a table.

## Reservations for 2.0

- #338 — Reserve contextual type heads `perm(T, p)` and `caged(T)`. Keep existing `ghost` for proof bindings and extend it to parameter and argument position. No new hard keywords, annotations or capability names.
- #338 — Coordinate the single prelude type reservation `Handle[T]` with #326/#307. Freeze an opaque copyable identity with checked lookup and explicit owner, no dereference or promised pointer layout. A publicly constructible or owning handle would conflict with this use.
- #338 — Keep existing raw operations unsafe and existing ghost locals unchanged. Applying linearity to ordinary ghost values, changing raw pointer ABI or retrofitting permissions into existing allocator signatures would be breaking.

## Design

Examples use explicitly imported modules. Their helper names and local type
aliases have ordinary library scope. The two mechanisms can be used separately.
The imported `Cage` and `Table[T]` types are opaque. Enforce their
construction and field restrictions in the compiler, including for generic
instantiations, so safe code cannot manufacture descriptors or slot tags.

### A cage even when every byte is hostile

```text
fn word(heap: ref(Cage), bits: u32) -> res(u32, CageError) {
    let p: caged(u32) = cage::offset[u32](bits);
    return cage::load(heap, p);
}

fn put(heap: mref(Cage), p: caged(u32), n: u32) -> res(bool, CageError) {
    return cage::store(heap, p, n);
}
```

`cage::new(size)` returns `res(Cage, CageError)`. The owner holds one
zeroed byte allocation of power-of-two length N, 1 through 2^32 inclusive,
representable in the host allocation and pointer arithmetic limits.
Reject unsupported sizes and allocation failure. Keep base, length and all
authority outside the allocation. For the [JIT](draft-jit-heap-cage.md)
also require a suitably aligned pinned mapping with no executable pages.

A `caged(T)` is just 32 bits relative to the supplied heap. Any bits are
legal, including zero. Passing the same bits to a second heap selects
that heap. Only the explicit heap argument authorises access. Start with
unsigned 8/16/32/64-bit words and encoded offsets, little endian. No
native references, owners, capabilities, padding or invalid bit patterns.

For **every** access, snapshot the bits once, compute
`i = zero_extend(bits) & (N - 1)`, check `w <= N` then `i <= N - w`
and `i % w == 0` for byte width w. Only then form the address. An invalid
access returns an error without touching data. Masking the first byte alone
would let a multi-byte store straddle the end. This API intentionally
wraps high bits. Object bounds and type correctness inside the cage remain
client obligations.

### Crossing the boundary

```text
fn size(t: ref(Table[Buffer]), h: Handle[Buffer]) -> res(usize, HandleError) {
    return handles::length(t, h);
}
```

An out-of-cage table owns its entries. `handles::insert` takes an exclusive
table loan and moves in an owner, returning a handle on success or the
owner on failure. `handles::remove` takes the same loan and returns the
owner after invalidating its slot. Handle copies are weak identities.
A GC root is a separate owning registration. Moving a live object updates
the table under exclusivity, keeping its identity. Collection invalidates it.

Use a checked external representation of table ID, slot index and generation
(three u32 words in the first codec). Snapshot hostile fields before use.
On every operation compare the table ID, check index before indexing, then
check live bit, generation and the trusted slot tag against the requested
concrete type. Never accept an expected tag supplied by heap bytes. Allocate
distinct table IDs without reuse during the process, retire slots on generation
exhaustion and report exhaustion. The runtime must serialise ID issuance.
A forged but live same-type handle can select another entry. Scope tables by
principal and expose only operations safe on **any** such entry. Require
separate authority for privileged operations.

Use specialised operations like `length` that return plain values. Never
return an interior pointer. A mutable operation holds an exclusive table
loan for lookup and use together. No re-entry, callbacks or concurrent
mutation during that interval. Destruction releases remaining owners.

### Raw access with a proof

```text
fn first(p: rawm(u8), ghost k: perm(u8, p)) -> u8 {
    let b: u8 = region::read(p, ghost k, 0);
    region::free(p, ghost k);
    return b;
}
```

Here a by-value parameter transfers the whole nonempty allocation. The read
borrows k and free consumes it. A caller supplies the pair as follows.

```text
let p: rawm(u8) = region::alloc_zeroed[u8](16);
ghost let k: perm(u8, p) = region::claim(p);
let b: u8 = first(p, ghost k);
```

Only a successful fresh allocation creates a pending claim, tied to the
immutable result binding. Allocation uses the existing trusted abort-on-OOM
assumption and guards positive count and byte-size multiplication. Claim
consumes the pending state exactly once. A raw copy carries no claim.
The second type argument names an earlier immutable local or parameter,
never an arbitrary expression. The checker binds it to allocation identity
and allocation base, even if a future allocator reuses a numeric address. This is a
built-in association with a finite set of operations, with no general
dependent types or proof scripts.

Start with the same unsigned word types as above. Tokens carry a ghost
half-open interval in elements. `region::read(p, ghost k, i)` and
`region::write(p, ghost k, i, x)` use allocation-relative indices and
borrow the token shared or exclusively for the operation. Zero initialisation
means every permitted element has a value. No uninitialised mode in 2.1.

```text
ghost let (left, right) = region::split(ghost k, 8);
region::write(p, ghost right, 8, cast(u8, 1));
ghost let whole = region::join(ghost left, ghost right);
region::free(p, ghost whole);
```

Here `k` is the claim on 16 bytes above, used instead of the call to `first`.
Split consumes one interval [a,b) and produces [a,m), [m,b) for a strictly
interior m. Join consumes adjacent ordered intervals of one identity and type.
The pair binding is restricted to this intrinsic. Free consumes full coverage
with no outstanding loans. A subrange cannot satisfy the whole-block parameter
above. Keep subranges local initially. To relocate, allocate and claim a fresh
block, copy through checked reads and writes, redirect handles under the table
loan, then free the old block. Proving graph reachability is separate work.

### Ownership, escape and no-alias

Apply [0008](../0008-heap-ownership.md) moves plus exact consumption of
tokens and pending claims on each normal exit. Reject a second use, discard,
storage in aggregates, capture, taking the address of a token or conditional
consumption that disagrees at a join. Require the same partition at loop
back edges. Ghost expressions have no runtime effects. Track raw copies as
derived places under [0007](../0007-escape-analysis.md). Reject their
escape, casts, arbitrary pointer arithmetic, raw dereference or transfer
to unknown, unsafe or FFI operations in this subset. Only paired direct
calls may transfer access. No C exports of token-bearing functions.

Extend [0016](../0016-no-alias-mref.md) to these intrinsic loans. Proved
disjoint subranges may be used independently. Otherwise a writer excludes
all other loans to the range. No conversion to slices or ordinary references.
Cage and table owners move, their offsets and handles copy, and borrowing
an owner prevents release or relocation until last use. Treat the whole
cage as one place. Never infer disjointness from different offsets or
handle bits. A hostile cage cannot back a stable token value proof.

## Verification and soundness

VIR tracks a linear environment and a fresh allocation ID per successful
allocation event. Scope fresh names per iteration and forget dead identities.
Record length, liveness and an SMT element array per ID, initially constant
zero. Read is select, write is store. Split preserves the backing array and
join recombines authority only. Drop facts on free. Forget writable contents
across calls lacking content summaries. Model token transfer independently
of the existing untracked semantics for raw pointers.

Generate bitvector obligations for positive count, allocation size without
wrap, range containment, split and adjacency, for both usize widths. Check
linearity syntactically. Erased permissions cannot support fallback checks.
Require static discharge of all permission facts at every level, without
using unchecked V0 contracts or relaxed unknowns. Reject unsupported paths.
Offer ordinary checked cage operations when proof is unavailable. Ordinary
executable safety checks retain the existing V1/V2/V3 rules.

Model cage inputs as arbitrary bytes and handle validation as a guarded
transition on trusted metadata. Prove the success arm accesses only
[i,i+w) within N and the failure arm performs no data access. Keep mask,
bounds, alignment and handle validation at every level including V3.
These are fallible operations returning `err`, never removable contract
traps. Forget heap contents after JIT execution. The allocator, metadata,
table operations, OS mappings and isolation from unsafe code remain trusted.
Report those assumptions under [THREAT_MODEL.md](../../../THREAT_MODEL.md).

## C11 lowering and cost

Erase token parameters, arguments, claims, splits and joins before C ABI
generation. Keep ordinary pointers and real allocation, access and free.
For gcc, clang and MSVC use unsigned char storage, checked size_t arithmetic,
fixed-width unsigned temporaries and memcpy with explicit endian conversion
for cage words. Never derive a pointer from a hostile integer alone or
emit restrict for an untracked raw alias. Use an opaque runtime descriptor
and checked table helper. Keep the ordinary allocation pointer for free.

Each cage access pays for a mask and guards, each external access for a
lookup, and each live slot for protected metadata. Measure these separately
from solver time and peak array terms. Cap queries by the project budget.

## Diagnostics and compatibility

Emit stable PO IDs for range proofs, with allocation, last move, interval,
index and conflicting loan spans. `PERM001 free needs [0,16), have [8,16)`
suggests joining the adjacent token. Return distinct runtime errors for
bad range, stale identity and wrong tag to trusted callers. Avoid exposing
host addresses to the heap. Include an ownership trace in agent context.

At 2.0 rename conflicts with the reserved prelude type using fastc-migrate.
Afterwards the new type forms, ghost parameter and pair syntax occupy
previously invalid productions. Use explicit library imports and optional
JSON fields. Existing allocators, generic owners and defaults retain their
[versioned behaviour](../../../VERSIONING.md).

## Alternatives and fit with direction

[Verus permissioned pointers](https://verus-lang.github.io/verus/verusdoc/vstd/simple_pptr/struct.PPtr.html)
separate pointer copies from tracked authority. Restricting transfers and
zeroing storage keeps the fastC proof automatic.
[The V8 sandbox](https://github.com/v8/v8/blob/main/docs/sandbox/architecture.md)
motivates compact offsets and external indirection. Pure ghost reasoning
assumes well-behaved writes and cannot constrain corrupted bits. Checking
every raw access dynamically would require live allocation metadata even
in verified code. Keeping everything unsafe leaves the whole collector
trusted. Neither facility requires a language GC.

## Staging and acceptance tests

1. Ship cages first. Exhaust small heaps and all word widths against a byte
   model. Exercise zero, high bits, last valid start, straddles, misalignment
   and size overflow on 32/64-bit hosts. Confirm failed stores leave bytes
   unchanged and guards survive V3.
2. Test relocation with two handle copies, removal, stale reuse, wrong table
   and type, exhausted counters and attempted mutation during lookup.
3. Add the linear pass. Accept the split/write/join example. Reject duplicate
   claim, mismatched pointer, overlapping loan, partial free, branch leak,
   loop reuse, escaped raw copy and a second free at V0 through V3.
4. Prove a two-block relocation fixture. Force solver exhaustion and require
   rejection. Compare VIR with gcc/clang O0/O2 and MSVC Od/O2 builds, check
   erased signatures, run sanitizers where available and plant missing
   generation and end-bound checks in the differential harness.

## Unresolved question

Can a later borrowing convention expose subranges across calls without
requiring users to describe logical allocation identities in signatures?
