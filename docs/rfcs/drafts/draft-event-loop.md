# RFC: A bounded event loop behind capabilities (#309)

- Discussion: [#309](https://github.com/fastc-lang/fastC/issues/309)
- Status: draft (2.1)

## Summary and motivation

A network service must wait for many sockets, timers and local peers
without lending stack buffers to the OS. Specify one language interface
for submitting work and taking back its result. A [machine](draft-machines.md)
can consume the events. The interface uses [#310](draft-memory-model.md)
for publication and ownership even when the program creates no threads.
Backend algorithms and an async language extension are outside this RFC.

## Reservations for 2.0

- #309 keywords and annotations — none. Keep `async`, `await`, `poll`, `io` and `Loop` available as identifiers.
- #309 capabilities — reserve `CapLocalIpc` (`ipc.local`) for local endpoints, `CapHandleTransfer` (`ipc.transfer`) for passing handles and `CapSignalWatch` (`signal.watch`) for signal subscriptions.
- #309 reuse — `CapNetConnect`, `CapNetListen`, `CapTimeRead` and `CapProcSpawn` retain their meanings. Protect only the three new capability type names. Keep existing blocking socket signatures, ownership and behaviour.

## Design

```text
let limits = io::limits(128, 256, 1048576, 32);
let lp = io::loop_new(limits)?;
let first = first_accept(addrm(lp), addr(listen_cap));
// The driver handles first and drains lp on either path.

fn first_accept(lp: mref(Loop), cap: ref(CapNetListen)) -> res(Event, IoError) {
    let srv = io::listen_tcp(lp, cap, bytes("127.0.0.1:9222"))?;
    let op = io::accept(lp, srv)?;
    return io::next(lp);
}
```

The four limits count sources, outstanding operations, in-flight payload
bytes and timer entries. Creation reserves bounded bookkeeping or
returns an error. An empty loop has no authority to open a source.
`next` waits for one terminal event, returning `Idle` when nothing is
pending. `try_next` returns immediately with an optional event.
Waiting is explicit. Submission never waits for peer progress. Use
numeric addresses or pre-resolved owned addresses. Do not hide blocking
name resolution in connect.

A source key is a copyable index with loop identity and generation.
It names a registration only in that loop. Keys cannot construct,
export or access raw OS handles. Each submission returns an operation
key scoped to the source generation. Accept completion supplies a new
source key. Registering interest delegates authority over the registered
object to code holding the loop and key. Keep the loop private and
forward events to less trusted handlers.

| Operation on the loop | Authority required at creation or registration |
|---|---|
| `listen_tcp`, `bind_udp` for inbound traffic | `ref(CapNetListen)` |
| `connect_tcp`, `connect_udp`, `send_to` to a new destination | `ref(CapNetConnect)` |
| `accept`, stream read/write, connected UDP send/receive | appropriate registered key, including inherited accepted connection |
| `local_listen`, `local_connect`, `socketpair` | `ref(CapLocalIpc)` for Unix-domain or Windows named-pipe endpoints |
| `send_handle`, `recv_handle` | local peer key and `ref(CapHandleTransfer)` on each side |
| `timer`, `next_until` | `ref(CapTimeRead)` for monotonic deadlines |
| `watch_child` | moved child handle issued under `CapProcSpawn`, never a bare PID |
| `watch_signal` | `ref(CapSignalWatch)` and a supported signal |

Use #310 main-only authority projections. Report each capability use
in `fastc caps`. A wildcard UDP bind grants receipt only. A connected
UDP key fixes the peer. Local IPC does not grant filesystem operations
such as unlinking arbitrary paths. Restrict handle passing initially to
owned connected streams. Validate peer policy, kind and rights before
adoption. Require matching destination authority on import
(`CapNetConnect` for network streams, `CapLocalIpc` for local ones).
Never accept capabilities, arbitrary file descriptors or pointer bytes
as typed handles. Return `Unsupported` for unavailable features.

### Submission and cancellation

```text
let pending = io::read(addrm(lp), conn, buf);
if let ok(operation) = pending {
    let stop = io::cancel(addrm(lp), operation);
}
```

A read takes an owned fixed-capacity `IoBuf`. A write moves an
initialized buffer plus checked offset and length. Submission failure
returns the unsubmitted owner with the error. Success transfers it to
the loop until one terminal event is taken. No borrowing a local,
slice, vector interior or closure environment across a pending operation.
A caller can match the event by operation key and recover the owner.

- Stream events distinguish progress, EOF, cancellation and error.
  Report transferred bytes even on partial failure. Only the returned
  initialized prefix is readable. Retry a short write from its reported
  offset. A zero-size datagram is data. Preserve datagram boundaries,
  peer identity and explicit truncation status.
- Allow one pending read and one write per stream. Return `Busy` for
  a conflicting submission. Readiness followed by would-block leaves
  the operation pending. No spurious zero-byte success. Deliver
  independent completions in observed order without a global FIFO promise.
- A successful `cancel` requests cancellation. Completion can win.
  Keep storage pinned until the backend has relinquished it. Return one
  terminal result, never both. Repeated cancellation reports pending
  or finished. Closing rejects new submissions and drains outstanding
  events before reclaiming the slot. Ignore stale backend notifications.
  Never wrap a generation into a live or previously issued identity.
- An accepted handle send consumes the local owner even on ambiguous
  delivery failure. Retire the local copy after backend release and
  report delivery uncertainty. Never retry automatically. Close rejected
  incoming handles before exposing an event. A watch returns its child
  handle or final exit status. Cancelling a watch does not kill a child.
- `io::shutdown(addrm(lp))` stops admission and requests cancellation.
  Drain with `next` until Idle. `io::finish(lp)` consumes a drained loop
  or returns it with `Busy`. Require linear finish or explicit forwarding
  on every normal exit. Error propagation after creation must carry
  the live loop or run cleanup before returning.

Timers take an absolute u64 tick in monotonic nanoseconds and a slack
interval. Check addition for overflow. Coalesce target wakeups within
the interval, never fire early, and report actual delivery time. A slow
driver can deliver late. Equal targets use registration order. Deliver
signals as queued, possibly coalesced events outside interrupt context.

### Bounds and adapters

Reserve an operation slot through delivery, including a terminal event
slot, before submission. Charge buffer capacity until handback. Reserve
a future source slot for accept or handle import. A timer consumes a
timer entry and operation slot. Check all additions and layout products.
Return `Limit` before touching the backend on excess. Control events
must use reserved space too. The limits exclude kernel queues, application
buffers after delivery and separately charged adapter state.

`io::dispatch(addrm(lp), addrm(state), handle)` takes one event and
ends the internal queue loan before calling the handler with exclusive
state and the owned event. The handler returns commands for the driver
to submit after return. Forbid recursive dispatch and stored borrowed
captures. A named handler can forward the event to a machine. A byte
stream adapter uses `stream::step(addrm(codec), event)` to return
owned output and a need-read, need-write, done or error decision.
A third-party TLS adapter must account for its own buffers and request
any additional authority explicitly. Foreign assumptions remain visible.

## Verification and soundness

A loop is a thread-affine owner. Neither it nor a live interior loan
crosses spawn. Other threads send owned commands over #310 channels.
Backend completion publishes initialized data before the driver takes
it. Synchronize cancellation with final release. These are trusted
backend obligations. No user `mref` points into outstanding storage.

Represent source and operation phases in VIR as finite tags and model
counts as bounded integers with checked updates. For example, successful
submission adds one outstanding operation, cancellation alone leaves
that count unchanged and delivery subtracts one. SMT can use the
postcondition `n <= capacity` after validated read completion. Bytes,
peer actions, timing and success are otherwise fresh observations.
Do not assume two polls agree or that a pending operation eventually
completes. Forget modified state across an unknown handler.

Keep ownership, escape and [0016](../0016-no-alias-mref.md) checks at
every level. Validate identity, rights, lengths, initialization, limits
and OS status at runtime even under V3. Malformed completions fail
closed before indexing. Runtime errors are explicit results. V1 retains
contract checks, V2 keeps unresolved ones and strict V3 rejects remaining
proof obligations. Include adapter and backend assumptions in review.

## C lowering, diagnostics and cost

Lower events to C11 tagged unions and use opaque stable operation
records with typed dispatch functions. GCC/Clang POSIX builds can use
epoll, kqueue or poll readiness to advance submitted operations.
MSVC and Clang Windows builds can use IOCP completions. Normalize both
to the same terminal events and ownership rules. Link only selected
adapters. Bookkeeping scales with configured capacities. This interface
requires no scheduler in programs that do not import it.

For a moved buffer report the submission span, owner and suggestion
`take the buffer from the completion event`. For missing authority
name the required parameter and registration site. Stable diagnostic
fields include operation kind and failed limit with requested and
available counts. Avoid raw handles and payloads in diagnostics.

## Compatibility, alternatives and staging

Rename capability type collisions in 2.0. An explicitly imported 2.1
module leaves `mod net`, ordinary names, CLI defaults and JSON meanings
intact. Raw readiness callbacks would require different buffer lifetime
rules on completion backends. A thread per source loses the loop's
resource bounds. Async syntax can later consume this same interface.

1. Check signatures and capability reports. Reject forged keys, absent
   authority, borrowed buffers, double submission of an owner and early
   return losing a loop. Compile old blocking clients unchanged.
2. Drive a fake backend through full quotas, short writes, EOF, empty
   datagrams, would-block, stale keys and both cancellation orders.
   Assert one handback per accepted operation and zero outstanding at drain.
3. Run identical event fixtures on GCC, Clang and MSVC. Exercise timer
   coalescing, child exit, unsupported signals, rejected handle transfer
   and a fragmented stream adapter. Compare recorded machine inputs
   across readiness and completion simulations.
