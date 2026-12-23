# RFC: Scoped parallel calls over disjoint data (#345)

- Discussion: [#345](https://github.com/fastc-lang/fastC/issues/345), [#335](https://github.com/fastc-lang/fastC/issues/335)
- Status: draft (2.1)

## Summary and motivation

A raster pass should be able to lend rows to workers and use the image
again on the next line. Sending two ordinary slices to
[`thread::spawn`](draft-memory-model.md) would lose both the proof of
exclusivity and the point at which the parent can reuse the image.
Introduce a synchronous parallel call. Its return is the join.

## Reservations for 2.0

- #345 keywords — none. Keep `par_for`, `fork_join` and `yield` ordinary names.
- #345 annotation — reserve `@realtime` on functions, without arguments.
- #345 capabilities — reserve `CapAlloc` (`alloc`) for creating charged accounts and `CapMemoryPressure` (`memory.pressure`) for subscribing to OS pressure. Reuse #310 `CapThread` and existing `CapTimeRead`.
- #345 compatibility — keep ordinary slices and allocator defaults unchanged. Reserve the two type names and annotation meaning before 2.0. Disjoint range loans exist only in new scoped calls.

## Design

```text
fn clear(i: usize, pixel: mref(u32)) -> void {
    deref(pixel) = 0;
}

let view = par::view(addrm(pixels));
par::par_for(addr(pool), view, 8, Mode_Deterministic, clear)?;
```

`view` borrows a uniquely owned vector or array as an opaque linear
`View[T]`. `par::arena_view` accepts an exclusive range of initialized
equal-sized arena slots with a stable allocation identity. A slice
overload accepts a slice only with tracked exclusive provenance and
extent. Untracked existing slices cannot supply this evidence. No
resize, reset, free or access through an overlapping alias from view
creation until consumption and return. A view cannot be stored in a
container, returned, sent or copied.

`par_for` visits each index in [0, len) once on success. The callback
receives the original index and a fresh, nonescaping exclusive loan of
one element. T must be transferable under [#310](draft-memory-model.md).
No captures in the initial API. The positive task limit bounds concurrent
chunks including caller participation. Use at most min(limit, len)
tasks on the fixed pool. Empty input succeeds without submitting.
Reserve queue capacity before starting or return `Busy` unchanged.
A started call drains every task before returning, including on an
error from a fallible callback. In that overload all indices run, writes
remain visible and the lowest failing index supplies the error. A trap
retains process-wide semantics.

```text
par::fork_join(addr(pool), par::view(addrm(rows)),
               0, mid, mid, n, paint_left, paint_right)?;
```

Each pair of bounds selects a half-open subview of the same parent.
Callbacks take one `View[T]` each and consume it through scoped element
operations or a nested parallel call. `par::at_mut(view_ref, i, edit)`
lends one checked element to edit for that call. The parent recovers
the entire range after both children join. Gaps remain unchanged.
Nested calls draw from the same task budget and can run inline when
workers are occupied. No worker must wait for a queued child while
holding the last execution slot.

### Determinism and scheduling

In `Mode_Deterministic` require a transitive effect summary over the
actual callbacks, including cleanup. Permit total computations over
the index, element and immutable constants with fixed target arithmetic.
Require bounded loops, proven safety and contract obligations and
deterministic scalar errors. Exclude address observations, unspecified
floating results, clocks, random input, TLS, allocation, shared atomics,
locks, I/O, foreign code and unknown calls. Reject execution-dependent
chunk identifiers. Each successful admission computes the same indexed
outputs and errors for the same initial values on the same target,
regardless of steals or worker count. Admission itself can fail.
A future reduction must specify a fixed combination tree. Ordinary
`Mode_Parallel` still checks disjointness but may observe thread state.

`par::sequence(addr(pool), Priority_Interactive, slots)` creates a bounded
FIFO whose jobs run one at a time. Completion publishes to the next
start even on a different worker. `par::submit` takes a transferable job,
returning it on refusal. Workers steal ready jobs across queues, never
two jobs of one sequence at once. Choose interactive, normal then
background among ready queues with aging to promote waiting work.
`par::should_yield(addr(clock), deadline)` lets a job return a moved
continuation at a budget boundary. Resume it ahead of later jobs in its
sequence. No preemption or deadline proof.

### Real-time callbacks

```text
@realtime
fn silence(sample: mref(i32)) -> void {
    deref(sample) = 0;
}
```

Check the whole call graph, including implicit releases and generated
helpers. Reject allocation or free, locks, blocking, syscalls, pool
submission, TLS initialization, recursion, unbounded retries, unknown
dispatch, unsafe escapes and possible traps. Require a static upper
bound on every loop's iterations (constant trip count or proved variant
with finite maximum and strict decrease). Reject atomics unless the
selected lowering has a certified bounded, nonblocking implementation.
Require strict V3 and inspect residual generated checks. A build that
keeps a potentially trapping helper fails this profile. This establishes
a resource restriction. Scheduling latency and worst-case execution
time remain platform measurements.

### Accounting and pressure

```text
let tab = account::new(addr(alloc_cap), tab_id, limit)?;
let cache = account::bucket(addr(tab), bucket_id, cache_limit)?;
let buf = account::try_alloc(addr(cache), bytes_needed)?;
let used = account::snapshot(addr(tab));
```

Use #310's main-only projection rule. An account handle delegates
allocation up to its remaining budget. Reserve checked requested bytes
against bucket and ancestors in one synchronized transaction. Include
outstanding reservations in usage, roll back on allocator failure and
return `Limit`, `Overflow` or `OutOfMemory` without aborting. A moved
buffer retains its original charge and keeps its account alive. Free
credits it once. For allocate-copy-free growth charge both buffers until
commit, preserving the old one on failure. Report current and peak
charged bytes separately from allocator overhead and physical residency.

Charged containers, arenas and task records take an explicit account
at creation. Charge arena backing once. An accounted job may allocate
only through the supplied account or its children, checked transitively
including helpers. Reject unaccounted allocating paths in this mode.
Existing trapping allocators keep their existing assumptions.

`pressure::subscribe(addr(cp), addr(queue), trim)` posts coalesced
moderate or critical events to a sequence. Deliver outside allocator
locks. Pass owned state or an audited synchronized handle, never an
escaping cache loan. Unsubscribe drains pending callbacks before release.
Map Linux PSI, macOS pressure sources and Windows notifications where
available, otherwise return `Unsupported`. No assumption that trim runs
before the next allocation.

## Verification and soundness

Extend [0016](../0016-no-alias-mref.md) with root, offset and length
for these calls only. Normalize nested views to their backing allocation.
Disallow overlapping existing loans, unknown roots and conflicting
reachable storage inside elements. Distinct arena handles alone prove
nothing. For a common root, VIR asks SMT to prove
`0 <= a <= b <= len`, `0 <= c <= d <= len` and
`a == b || c == d || b <= c || d <= a`. Check offset addition and
byte scaling without wrap before forming pointers. For `par_for` prove
the partition lemma once and check each emitted chunk obeys it.
No proof means no parallel loan at any level. Branch on validated
bounds first or use a sequential loop.

Model each task against its entry snapshot. Use region-local SMT array
updates and the frame outside its range. At join combine disjoint
writes using #310 completion edges. Given a verified
`@ensures(deref(pixel) == 0)` on `clear`, establish zero at each visited
index on success. Without a summary
forget the modified elements. Never assume a success postcondition on
error. Model account snapshots as fresh bounded observations. Concurrent
spending prevents proving the next allocation succeeds. Enforce quotas
at runtime even at V3. Keep normal unresolved contract checks at V1/V2
and reject them at strict V3. Profile and transfer errors always fail.

## Lowering, diagnostics and cost

Lower to C11 pointer/count records and typed callbacks using #310's
GCC/Clang and MSVC pool wrappers. Allocate descriptors before publication.
Keep parent storage live through the join barrier on every exit. Avoid
`restrict` on shared backing handles. No pool in unused programs.
Solver work depends on range pairs and callback bodies, independent of
element count. Threading overhead can exceed small loop costs.

Report stable JSON obligation IDs with both range spans, root and a
witness index when available. For example, `rows[7] belongs to both
tasks, end the first range at 7`. A profile diagnostic prints the
shortest call path to the allocator or unbounded loop. Expose capability
and trusted backend summaries in review.

## Compatibility, alternatives and staging

Rename capability collisions in the 2.0 migration and diagnose prior
annotation conflicts. Explicit imports, new call sites and an opt-in
profile leave 2.0 programs unchanged in 2.1. A global allocator switch
would change old failure behaviour. A preflight runtime overlap check could be safe but would add a failure
path to every unproved split.
Explicit scoped calls keep the signature small and the proof automatic.

1. Check view provenance and ranges. Accept adjacent and empty ranges,
   reject overlap by one, wrapped offsets, arena reset and escaped loans.
2. Implement scoped calls. Compare indexed output and first error with
   sequential runs at 1, 2 and 8 workers under forced steals on all three
   C compilers. Exercise full queues, nested joins and sequence migration.
3. Reject hidden allocation, lock fallback, clock-dependent deterministic
   output and a nondecreasing loop. Accept a bounded audio fill.
4. Race two reservations for the last byte. Exactly one succeeds.
   Inject failed growth, transfer and free on another worker, then check
   zero usage. Simulate pressure during shutdown and verify no late calls.
