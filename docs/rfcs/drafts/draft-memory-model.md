# RFC: What a fastC proof means when two threads run (#310)

- Discussion: [#310](https://github.com/fastc-lang/fastC/issues/310), [#326](https://github.com/fastc-lang/fastC/issues/326)
- Status: draft (2.1)

## Summary

A proof holds on every permitted execution that reaches the check, including
executions where another thread runs between any two operations. Keep the
proof local by controlling what can be shared. A worker takes an owner, a
channel passes one on, and shared mutable storage lives behind a small set
of opaque handles. This is the foundation for [parallel calls](draft-parallel.md),
[machines](draft-machines.md) and [I/O](draft-event-loop.md).

## Motivation

A recorder needs to publish buffers while a consumer drains them. A C
worker given `addrm(buf)` could still be writing after the caller resizes
or frees it. A contract on the wrapper alone cannot establish when the
worker stopped. Give the worker the buffer and make the return path explicit.

## Reservations for 2.0

- #310 keywords and annotations — none. Keep `spawn`, `join`, `atomic` and `thread_local` valid identifiers. Use qualified calls and imported types.
- #310 capability — reserve the built-in type name `CapThread` and authority `thread` for creation of threads, pools and synchronization objects, including atomics.
- #310 compatibility — protect that type from user definitions at the major boundary. Keep the existing `caps::init()` result layout, ordinary slice semantics and sequential proof rules. Apply transfer checks only at new concurrency boundaries.

## Design

Examples here and in the companion drafts are proposed fragments. Module
names denote explicit imports. New capability types follow the existing
main-only minting rule. A new projection such as
`thread::authority(addr(caps))` accepts only the authentic root from
`caps::init()`, with origin checked in `main`. Record it in `fastc caps`.
No worker can mint a root, including by calling back into `main` (reject
that reachability). A handle delegates only the operations on that object.
Apply this origin rule to every new capability in the companion RFCs.
The 2.0 migration must check capability type collisions across all four
lists and suggest renames, including in specs. Mark reserved annotations
as unavailable until 2.1. Keep parser, formatter and tree-sitter fixtures
for ordinary uses of all contextual names.

```text
fn fill(buf: Vec[u8]) -> Vec[u8] {
    vec::push(addrm(buf), cast(u8, 1));
    return buf;
}

let t = thread::spawn(addr(ct), fill, buf)?;
let hint = thread::set_qos(addr(t), Qos_Background, 0);
let filled = thread::join(t);
```

`spawn` takes a `ref(CapThread)`, a worker from T to U and a T by
value. It returns `res(Thread[U], SpawnError[T])`. Failure returns the
input without starting work. Use `?` only where the enclosing error path
can carry that owner. The first version accepts named functions without
captures. A later captured environment must pass the same transfer test
and be recoverable on failure. A join token is local and linear. Every
normal exit including `?` must consume it exactly once. Join waits through
thread cleanup and returns U. No detach, asynchronous kill or unwinding.
A trap terminates the program. An internal join failure must fail closed,
never resume a caller on the assumption the worker stopped.

### Which values may cross?

Extend [moves](../0008-heap-ownership.md), [escape](../0007-escape-analysis.md)
and [exclusive loans](../0016-no-alias-mref.md) at spawn, worker return,
enqueue and receive. Check concrete generic arguments, enum arms,
container elements, destructors and environments recursively.

- Permit plain data by value, audited transferable owners such as a
  `Vec[u8]`, and explicitly transferable endpoints. Scalars can be copied.
  A move invalidates the whole source path, including through a wrapper.
  Reject transfer while any overlapping loan can still be used, even
  through another argument, a stored alias or a later loop iteration.
- Reject references, existing slices (including writable static views),
  raw pointers, thread-affine resources, capabilities without explicit
  delegation and unknown provenance. Owning a raw field alone proves
  nothing about other aliases. Opaque library types need audited summaries.
- Check the reachable code too. A worker can obtain writable static data
  without receiving an argument. Reject access to potentially shared
  ordinary mutable statics, writable literal storage and unsummarised
  indirect calls in concurrent code. Check both sides while work can be
  live, conservatively including all concurrently reachable helpers.
  Audit runtime globals such as random state, allocator hooks and caches
  for isolation or synchronization before enabling them. Foreign entry
  must uphold the same restrictions. List unsafe and foreign assumptions
  in review. Reject unknown effects at safe boundaries.

An opaque shared object has separate owning handles, explicitly duplicated
with a checked lifetime count. Retire storage only after the last handle
and pending operation. No projection, literal construction, byte copy or
mixed atomic/ordinary access to its internals. Exclusivity of an `mref`
to a handle says nothing about the pointee shared by other handles.

### Channels, synchronization and scheduling

```text
let q: Spsc[Job, 64] = chan::spsc(addr(ct))?;
let ends = chan::split(q);
let sent = chan::try_send(addrm(ends.tx), job);
let next = chan::try_recv(addrm(ends.rx));
```

A positive integer literal in the second type slot of the imported
`Spsc` or `Mpsc` fixes the number of slots. Extend type arguments only
where a number was previously invalid. Check layout multiplication before
allocation. The bound excludes separately owned payload allocations.
Split consumes the channel. Only MPSC senders may be cloned. Successful
sends move into a FIFO in enqueue order. A receive takes one item.
`Full(job)` and `Closed(job)` return ownership. Empty and drained after
last sender are distinct. Blocking `send` and `recv` wait for progress
or close. Closing the receiver wakes senders and retires queued owners
once using their cleanup policy. Require explicit cleanup for owning
payloads without automatic destruction.

- `sync::with_lock(addr(lock), edit)` lends an exclusive protected T to a
  nonescaping function until return. No result or side effect may retain
  the loan. `sync::wait_until(addr(lock), addr(cv), ready, edit)` checks
  the predicate under the associated mutex, releases and parks atomically,
  reacquires and retests even on spurious wakeups, then calls edit locked.
  Reject mismatched bindings before waiting. Notify one or all conveys
  no predicate fact. `sync::once(addr(cell), init)` runs one initializer
  and publishes its successful immutable result to all returning calls.
- `thread::slot(addr(ct), init)` creates a transferable key.
  `thread::with_slot(addr(key), edit)` initializes one value per OS
  thread on first use and lends it exclusively for the call. Reject
  reentry on the same slot at runtime with `Busy`. Clean up at thread
  exit, retaining the key until cleanup. Pool jobs reuse thread slots.
- `thread::pool(addr(ct), workers, slots)` fixes positive worker and
  pending-job limits. `try_submit` returns a result ticket or returns
  the job on saturation or shutdown. Shutdown rejects new jobs, drains
  accepted jobs and joins all workers. Tickets follow the join rule.
- QoS classes background, utility, normal and interactive plus a relative
  priority from -2 through 2 are hints on a live thread. Return applied,
  adjusted, denied, unsupported or exited. Map to macOS QoS, Windows
  priority/EcoQoS or Linux nice/idle policy where available. No fairness
  or deadline assumption follows from success.

### Memory model

Conflicting accesses touch overlapping storage in distinct threads and
at least one writes or ends a lifetime. A data race is a conflicting
pair unordered by happens-before with at least one non-atomic access.
Happens-before is the transitive closure of sequenced-before and
synchronizes-with in this model. Evaluate concurrency calls once in
source order, materializing temporaries before C calls.

Publication before spawn or submission synchronizes with worker entry,
completion with successful join, enqueue with receipt of that item,
mutex unlock with the next acquisition and once publication with readers.
The same edges apply to internal queues and scoped joins. A failed try
operation gives no publication guarantee. In safe code ordinary writable
storage is private, transferred across such an edge, or exclusively lent
under synchronization. Induction over these transfers excludes unordered
ordinary conflicts, including reuse after free. This depends on the
runtime, compiler and foreign callers respecting the rules in the
[threat model](../../../THREAT_MODEL.md). A data race introduced by C or
unsafe code invalidates the guarantee and can be C undefined behaviour.

```text
let a: Atomic[u32] = atomic::new(addr(ct), 0)?;
atomic::store(addr(a), 1, Order_Release);
let seen = atomic::load(addr(a), Order_Acquire);
let attempt = atomic::compare_exchange(addr(a), seen, 2, Order_AcqRel, Order_Acquire);
```

Start with u32 and u64. Use explicit constant C11 orders, spelling
`Order_Consume` as acquire on every target. Each object has one total
modification order consistent with happens-before. Apply C11 coherence,
read-from and release sequence rules. An acquire reading from a release
or its release sequence synchronizes with that release. Relaxed gives
atomicity without publication. SeqCst operations additionally participate
in the C11 single total SC order. Mixed orders do not imply a single
interleaving of all operations.

| Operation | Allowed order suffixes |
|---|---|
| load | Relaxed, Consume, Acquire, SeqCst |
| store | Relaxed, Release, SeqCst |
| exchange, fetch_add, successful compare_exchange | all six including AcqRel |
| failed compare_exchange | load orders no stronger than success |

Validate both orders before strengthening consume. For success Relaxed
or Release allow only Relaxed failure, for Consume add Consume, for
Acquire or AcqRel also allow Acquire, for SeqCst allow all load orders.
Strong compare-exchange returns success and the observed old value.
Read-modify-write reads the immediately preceding modification and
returns the old value. Unsigned fetch-add wraps at the declared width.
No pointer atomics, fences or promise of lock freedom in this slice.

## Verification and soundness

VIR gives every load and observed old value a fresh SMT bit-vector,
even for two SeqCst loads. Model strong success by equality with expected.
Never infer the current value from an earlier store or cache a shared
read as pure. Contracts may mention the saved scalar, never perform an
atomic operation or inspect live shared state. Thus `seen == seen` holds,
but equality with a second observation generally cannot be discharged.

Forget protected data across unlock or wait. On entry assume only
invariants established on every publication, otherwise arbitrary valid
data. Preserve private facts across interference. Transfer a worker's
eligible postcondition to its joined result with the original input
snapshot only when the call and return are modelled. Keep indirect entry
checks. Forget moved places and model unknown results conservatively.
Invalidate cached proofs when transfer or effect summaries change.

Type and lifetime errors fail at every level. V0 keeps safety checks,
V1 checks contracts at runtime, V2 retains unresolved checks, strict V3
rejects residual obligations per [0014](../0014-v3-no-runtime-traps.md).
Resource and OS failures remain ordinary results. Record trusted
synchronization summaries and opt-outs in the assumptions ledger.
No proof of progress, absence of deadlock, or protocol correctness.

## Lowering, cost and diagnostics

Emit typed C11 trampolines and owned argument records only on use.
Use pthreads with GCC/Clang on POSIX and Windows thread and synchronization
wrappers with MSVC. Use native TLS keys with exit cleanup. Use
`<stdatomic.h>` explicit operations where supported. For MSVC without
them, use a consistent Interlocked implementation or serialize all
atomic operations under one runtime lock, strengthening to SC. Never mix
incompatible fallback domains across modules or use volatile for atomicity.
Report unsupported thread targets explicitly. Cost includes retained
handles and bounded queues, with no scheduler linked for sequential code.

Use stable JSON type diagnostics with both spans and a field path, e.g.
`job.data holds a slice into x across spawn, pass an owned Vec[u8]`.
For invalid CAS pairs list legal failure orders. For unresolved proofs
attach the PO ID and both load sites, suggesting one saved observation
when that is the intended contract.

## Compatibility and alternatives

Under [VERSIONING](../../../VERSIONING.md), migrate collisions with the
reserved capability by symbol-aware rename in 2.0. In 2.1 use opt-in
modules, compiler-known by identity, and new calls only. Message passing
alone leaves lock-free recorder designs in C. Treating all loads as
stable would remove valid runtime checks. A global scheduler model
would put interleaving search on every proof path, against
[DIRECTION](../../../DIRECTION.md)'s cheap feedback goal.

## Staging and acceptance tests

1. Freeze names and test a 2.0 corpus using `spawn` and `atomic` as names.
   Implement transfer and worker summaries. Reject nested loans, live
   aliases, hidden static writes and double join. Accept a moved vector.
2. Exercise spawn failure, FIFO saturation, competing producers, receiver
   close, pool drain, spurious wake, once contention and TLS destruction
   on GCC, Clang and MSVC. Simulate denied QoS. Run race detection where available.
3. Exhaust the order matrix. Test release/acquire publication and forbid
   both-zero SC store-buffering outcomes. Allow weaker outcomes in the
   model without requiring hardware to exhibit them. Inject a reused SMT
   load and require the two-read regression to catch the false proof.
