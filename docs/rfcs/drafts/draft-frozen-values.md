# RFC: Sharing immutable snapshots with `frozen(T)`

- Discussion: [#332](https://github.com/fastc-lang/fastC/issues/332)
- Status: draft (2.1)

## Summary and motivation

A style engine may share a computed table among hundreds of nodes and
edit one node later. Copying the table for every node wastes space.
Sharing a writable owner would invalidate proofs about readers. Give
each node an owning handle to an immutable snapshot and make the point
where an edit may copy the table visible.

## Design

```fastc
fn edit(style: Vec[u32], word: u32) -> frozen(Vec[u32]) {
    let original = frozen(style);
    let sibling = frozen::share(addr(original));
    let work = frozen::thaw(sibling);
    vec::push(addrm(work), word);
    return frozen(work);
}
```

Here `original` stays live until scope exit. In a tree it would usually
move into another node. The push affects only the new version.

| Expression | Meaning |
|---|---|
| `frozen(x)` | Transfer T into a new cell with one strong handle. Copy a plain scalar. |
| `frozen::share(addr(h))` | Return another owning handle to the same cell. |
| `frozen::read(addr(h))` | Borrow the payload as `ref(T)` for at most the loan of h. |
| `frozen::thaw(h)` | Consume one handle and return an independent writable T. |

Use RFC 0008 moves for handles, including assignment, argument passing
and returns. No implicit retain. Each unmoved handle releases one count
on destruction, including early returns. Last release destroys the
payload and frees the cell. Thaw with count one moves out and frees only
the shell. Otherwise deep-copy first and release the consumed share.
This is copy-on-write at explicit acquisition of write access. No
mutation through a handle, observable count or address-based equality.

## Reservations for 2.0

- #332 immutable sharing — reserve keyword `frozen` for `frozen(T)`, `frozen(x)` and the intrinsic namespace `frozen::`. No new annotations or capabilities. Leave `share`, `read`, `thaw`, `freeze` and `shared` ordinary identifiers.
- Keep existing owner moves, `ref` semantics and container layouts. Making old assignments retain or old references transitively immutable later would break behavior. Rename conflicting `frozen` identifiers with `fastc fix` at 2.0.

## Ownership, escape and no-alias

Eligibility is a compiler check on the complete concrete graph. Begin
with integers, booleans, arrays and records of eligible fields. Extend
to trusted `Vec`, `Str` and `HashMap` specializations only when audited
deep copy, read and destruction routines exist for every component.
Require fully owned acyclic data. Exclude user drop or clone hooks,
references, slices, views, raw pointers outside trusted storage,
capabilities, opaque callables, interior mutability and nested handles.
Reject unknown generic instantiations at construction. A shallow copy of
a container header is never a clone.

Freezing requires an unborrowed owner. A read carries a shared loan of
the originating handle through calls, field projections and derived
views (RFC 0007). It cannot outlive that handle even if a sibling exists.
Disallow move, release, replacement or thaw of that handle during the
loan. Another handle may thaw because a live reader's handle contributes
a count and forces copying. RFC 0016 must treat payloads of distinct
handles as possibly identical and read-only. Even an `mref(frozen(T))`
can replace only a handle. Never infer payload disjointness from distinct
handle slots. Private count updates are outside the observable payload.

Reject #307 item 8 GC handles transitively. Reference counting neither
roots nor pins a managed object. For #345 these first handles are
thread-local. A scoped task may read eligible payload data only if the
parent retains a live loan until join and workers cannot touch the count.
Sending owning handles needs a separate synchronized representation and
transfer proof. Charge cell and deep-copy allocations to the caller's
account when available. Exclude allocation and potentially unbounded
destruction from real-time paths.

## Verification and soundness

VIR gives construction a logical immutable snapshot. Share preserves it.
Read and thaw project the same modelled values, with fresh writable
storage for the thaw result in the logical model. Track scalar equalities
and stable container lengths in SMT only when known. For instance,
sharing then thawing preserves a known vector length. Later writes
invalidate only facts about the writable copy. Opaque contents stay
unknown. Do not infer value inequality from different cells or assume
uniqueness from source use counts.

The compiler enforces moves and loans at every level. The trusted
runtime implements counts and deep copy. SMT does not establish allocator
success, leak freedom or correctness of those helpers. Generate an
explicit count-capacity safety obligation for share. Without a proven
upper bound it remains a runtime check at V1/V2 and blocks strict V3.
A straight-line analysis can bound a fresh cell by one plus all visible
shares, losing the bound on escape, unbounded loops or unknown calls.
Retain ordinary V1 checks, discharge only proven checks at V2 and require
all obligations at strict V3. Report allocation assumptions separately.

## C lowering and cost

For gcc, clang and MSVC emit a private pointer to a specialized C11
struct containing `size_t refs` and a naturally aligned T. Allocate with
the trusted allocator for supported alignments. Reject unsupported
over-alignment. Check against `SIZE_MAX` before increment, guard against
invalid zero counts before decrement, and never dereference after free.
Use checked allocation sizing and the existing allocation failure policy.
Generate typed field-wise copy and cleanup. No atomics, pointer tagging,
foreign handle ABI or mandatory collector. Share is constant time. Thaw
of a shared table costs time and space proportional to the deep copy.

## Compatibility, diagnostics and alternatives

Only the reserved forms introduce sharing. Existing `Vec` APIs and
layouts remain unchanged under VERSIONING.md. Eager cloning makes reads
expensive. Implicit copy on every potential mutation hides allocation
from agents and budget review. General reference cycles need a collection
policy beyond this proposal.

Use `E_TYPE` with the path to an ineligible field and the reason.
For a write through read, suggest consuming an owned handle with thaw.
For a conflicting thaw show the last reader and suggest sharing before
the borrow. Give count obligations stable IDs at the share site and
report the missing upper bound.

## Staging and acceptance

1. Reserve and migrate. Implement plain payloads. Reject a buried
   `mref`, a moved handle reused and a read returned from a local.
2. Instrument allocation and destruction on all three C targets. Require
   zero payload clones on unique thaw, one on shared thaw, unchanged
   sibling data and one final destruction per payload on normal and
   early exits. Exercise overflow with a reduced test count limit.
3. Admit audited containers one at a time. Compare randomized sequences
   against eager copies under sanitizers where available. Prove length
   preservation and bounded local sharing, retain a V2 check for an
   unknown count and reject it at strict V3.
