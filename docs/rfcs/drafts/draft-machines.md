# RFC: A transition table as the contract (#343)

- Discussion: [#343](https://github.com/fastc-lang/fastC/issues/343), [#241](https://github.com/fastc-lang/fastC/issues/241)
- Status: draft (2.1)

## Summary and motivation

A navigation controller can receive a stale timer after closing. A
handwritten switch with a default arm hides whether that case was ever
considered. Declare the table once. Type-check it, draw it, execute it
and search the same transitions for a short failing trace. Use the
[thread memory model](draft-memory-model.md) for communication.

## Reservations for 2.0

- #343 hard keywords — none. Document contextual item heads `machine Name {` and `session Name {` in the frozen grammar. Leave both identifiers legal elsewhere.
- #343 annotations — reserve `@always` and `@eventually` on machine declarations. No new capability names. Reuse `CapTimeRead`, `CapFsRead`, `CapFsWrite` and #310 `CapThread`.
- #343 compatibility — keep `initial`, `states`, `events`, `on`, `reject`, `request`, `reply`, `end` and temporal operators local to the new productions. Do not reinterpret existing enum, match or channel syntax.

## Design

```text
@always(Closed => next(Closed))
@always(Pending => eventually(Idle || Closed))
machine Fetch {
    states { Idle, Pending(u64), Closed }
    events { Start(u64), Done, Timeout, Close }
    initial Idle;
    on Idle + Start(id) => Pending(id);
    reject Idle + Done;
    reject Idle + Timeout;
    on Idle + Close => Closed;
    reject Pending(_) + Start(_);
    on Pending(_) + Done => Idle;
    on Pending(_) + Timeout => Idle;
    on Pending(_) + Close => Closed;
    reject Closed + _;
}
```

States and events are machine-local sum types. Start at the unique
closed initial value. Each row matches a pair of variant tags, binds
payload fields once and constructs the next state. A wildcard covers
the entire corresponding axis. Rows have no priority. Expand to a
matrix and require exactly one row per cell, including rejects. Reject
overlapping wildcards, unbound variables, invalid payloads and unreachable
states by graph traversal from the initial tag. With no guards and
explicit target tags this is structural reachability. It says nothing
about which events the environment will deliver.

```text
let f = Fetch::new();
let outcome = Fetch::step(addrm(f), Fetch::Start(42));
```

Step takes one exclusive loan, consumes an event and commits one
transition. Rejection preserves state and returns the event in
`Rejected(event)`. An accepted step returns `Accepted`. A row may
append `emit Command(id)` before its terminating semicolon, returning
that value with acceptance. Declare the command sum in a `commands`
block like events. An external driver performs effects and supplies
their results as later events. Row expressions are pure, deterministic
constructors and scalar expressions. No callbacks into the machine.
Start with copyable scalar payloads and stable IDs. Store owned snapshots
in the driver. This keeps rejection, replay and diagram edges precise.

`fastc machine diagram Fetch --format mermaid` and `--format dot` render
the checked matrix, initial arrow, event labels, commands and explicit
rejections in declaration order. Escape labels. Include the canonical
table digest in the output and the approved spec. A changed target,
rejection or temporal clause changes the digest and requires review.

### Time and replay

`clock::live(addr(time_cap))` reads monotonic ticks through
`CapTimeRead`. `clock::virtual(0)` creates an isolated counter with
a sole driver, without host time access. `clock::advance(addrm(c), t)`
rejects backwards time. Use checked absolute u64 nanoseconds. A driver
queues due timeout events in (deadline, registration sequence) order.
Cancel by generation. Once delivered a timeout is an ordinary input.
A live driver can use the [event loop](draft-event-loop.md).

`trace::record(addrm(log), event, tick)` records before dispatch.
Use a bounded in-memory log with explicit `Full` before consuming input.
Include schema version, machine digest, initial snapshot, sequence,
logical destination, complete event payload and external decisions
including channel delivery order. Append outcome and command for
comparison. Mark incomplete tails. File export and import require
`CapFsWrite` and `CapFsRead`. Treat traces as sensitive input.

`trace::replay(addrm(driver), log)` validates schema, digest, lengths,
monotonicity and sequence, uses virtual time and feeds exactly the
recorded deliveries. Disable live timers, sends and other effects.
Compare outcomes and commands at every step. Fail at the first divergent
index or truncated record. Replay reproduces machine decisions given
those inputs. It does not reconstruct unrestricted thread execution.

### Sessions

```text
session Lookup {
    initial Ready;
    request Ready + Get(u64) => Waiting;
    reply Waiting + Found(u64) => End;
    reply Waiting + Missing => End;
    end End;
}
```

Generate dual endpoints over bounded [#310](draft-memory-model.md)
channels. `Lookup::open(addr(ct), 1)` creates client and server owners.
`Lookup::get(client, id)` consumes Ready and returns a waiting client
on successful enqueue. `Lookup::accept(server)` delivers the ID and
a fresh linear `Lookup::Reply` tied to this request. Either
`Lookup::found(token, value)` or `Lookup::missing(token)` consumes
it and ends the server side. `Lookup::recv(waiting)` consumes the
waiting client and returns the reply or peer loss. Generate operations
only for valid phases. Terminal endpoints may be closed.

Check linear use on every normal path, including early return, `?`,
branch joins and loop back edges. A token may be forwarded to a checked
consuming parameter or returned explicitly with its obligation. Forbid
discard, overwrite, hidden storage, generic copying and escape through
closures or foreign calls. Retryable failure returns the original phase,
token and unsent payload. Permanent disconnect consumes the obligation
with a visible terminal error. A successful send discharges it once.
Enforce duality, unique request identity and single-use at the typed
boundary. Validate tags, IDs and phase again for external peers. A
type check cannot force a blocked server to run or a peer to survive.

## Verification and soundness

VIR lowers the matrix to tag tests and simultaneous payload updates
from the entry snapshot. Check tag validity before reading payloads.
SMT uses finite tags and bit-precise fields, with a frame for reject.
Discharge each row's arithmetic and contracts independently. Preserve
V1 checks and unresolved V2 checks. Strict V3 rejects residual obligations.
Coverage, reachability and linearity are mandatory even at V0. A machine
is an owner. No reference into a variant survives step. A driver may
move it between workers under #310 or serialize access under a lock.
A step is atomic in the model only while that exclusivity holds.

`fastc machine check Fetch --steps 32 --json` runs a separate bounded
query. `@always(p)` quantifies over reachable positions and
`@eventually(p)` starts at the initial position. Inside a clause,
`next` observes the next delivery and `eventually` includes the current
position. Tags test state. Boolean implication uses `=>`. Rejections
stutter. For a network, pass `--network pair.json` listing named
instances, wired commands to events, capacities, initial queues and
allowed external events. One step chooses one enabled delivery. A full
output queue disables that accepted transition. Include timer, FIFO and
session phase state in the relation. Deadlock stutters indefinitely.
No fairness by default.

Unroll through the bound with symbolic inputs. Search bad safety prefixes
and reachable repeating cycles violating liveness, requiring equality of
the complete model state at the loop boundary and the temporal condition
on the cycle. A pending request at the horizon alone is inconclusive.
Return `counterexample` with replayable prefix and loop index,
`no_witness_within_bound` with bounds and assumptions, or `unknown`
on unsupported effects or solver exhaustion. Never promote bounded
success into discharge, remove checks or claim unbounded progress.

## Lowering, diagnostics and cost

Emit C11 tagged unions and switch dispatch with temporaries before
overwriting a union, plus typed endpoint wrappers for GCC, Clang and
MSVC. Encode traces field by field in fixed little-endian widths, never
dump padded structs. Only the driver links timers or channels. Matrix
checking costs states times events. Model search grows with steps and
queue bounds and runs only on request.

Report the missing pair and ready-to-insert reject row, or both
overlapping spans, in stable JSON diagnostics. A lost reply names the
accept site and first exit without consumption. Clause IDs, digest and
ordered event values let agents turn counterexamples into replay tests.

## Compatibility and alternatives

Use previously invalid item positions and declaration-local generated
names. Preserve programs with functions named `machine` or `session`.
Resolve conflicting reserved annotations at 2.0 migration. All commands
are opt-in additions in 2.1. An external model duplicates the table.
Arbitrary action code prevents faithful bounded execution. Suspendable
functions (#334) can later target this representation without introducing
another control-flow syntax here.

## Staging and acceptance tests

Run the payload-free reference model from the repository root (Python 3):

```sh
python scripts/test_machine.py
python scripts/machine.py scripts/fetch.machine --dot
python scripts/machine.py scripts/fetch.machine --replay Start Close Timeout
python scripts/machine.py scripts/fetch.machine --absorbing Closed --steps 4
```

The last command checks `always(Closed => next(Closed))`. Replace `Closed`
with `Pending` to get a shortest counterexample (`Start Done`, exit 1).
Since tags are the complete state, a shortest path to the selected tag
and one outgoing edge suffice. Rejection preserves the tag. The digest
covers the name, initial tag and expanded matrix in declaration order.
This standalone prototype accepts one declaration in the format of
`scripts/fetch.machine`. It excludes comments, payloads, commands, sessions,
annotations and general temporal queries. `--replay` takes event names only.
It supplies no evidence to the compiler or verifier.

Record three inputs in virtual time and check the saved trace:

```sh
python scripts/machine.py scripts/fetch.machine --timers 5:Start 10:Close 10:Timeout > fetch.json
python scripts/machine.py scripts/fetch.machine --trace fetch.json
```

Ticks are absolute u64 nanoseconds. At tick 10, registration order delivers
`Close` first, so `Timeout` is rejected. The Python `VirtualDriver` also
supports cancellation by registration number and stepping to an intermediate
tick. A full log leaves the next timer queued. The CLI reserves one record
per timer. Schema 1 stores a single destination in the header. Replay
checks the header, record count, sequence, time and each transition outcome
without scheduling timers again. The trace records deliveries only; it
cannot resume a pending timer queue or authenticate an edited log.

`python scripts/machine.py scripts/fetch.machine --emit-fastc` emits two
enums, `machine_initial()` and `machine_step(addrm(state), input)` for one
machine. `none(MachineEvent)` means accepted. On rejection, `some(input)`
returns the event and the state stays unchanged. The output includes the
digest and uses ordinary fastC syntax. It has no live driver or `main`.

`python scripts/check_machine.py scripts/fetch.machine --cc gcc` adds a test
driver. For each cell it reaches the source state via a shortest path,
dispatches the event and checks the state and returned event against
the interpreter at every step. Use `--cc cl` or `--cc clang-cl` in a
Windows developer shell. The driver compiles at V3. The generator splits
both axes into switches of up to 16 cases and shares the shortest-path
prefixes across tests. Each test starts from a fresh initial state. The
generated code grows with the number of cells, while stack depth still
depends on the longest shortest path and the number of switch chunks.
V3 checks the generated program's obligations; agreement with the table
is tested by running it.

`python scripts/machine.py scripts/fetch.machine --at-most-once Done --steps 4`
finds `Start Done Start Done`. This counts accepted deliveries over the whole
run, including accepted self-loops. Rejections leave the count unchanged.
Fetch allows multiple requests, so the trace is legal even though it violates
this particular property. A per-request property would need request identity.
For `Close`, the absorbing state rejects subsequent deliveries. Search visits
each state at most twice, once before and once after the first acceptance.

`python scripts/machine.py scripts/fetch.machine --response Pending Idle Closed --steps 2`
checks `always(Pending => eventually(Idle || Closed))` without fairness.
The first `Start` enters `Pending`; another `Start` is rejected, so repeating
it can keep the machine pending forever. `loop` is the zero-based index of
the first event to repeat. A bound of one only reaches the pending state
and returns `no_witness_within_bound`. The search considers paths and
cycles through tags outside the goal set after reaching the trigger.

1. Parse and format the example. Delete one reject, overlap one wildcard
   and orphan a state. Check exact diagnostics and golden diagrams.
2. Compare emitted steps on all three compilers with an interpreter.
   Replay equal-deadline timers and reject a changed digest or truncated log.
3. Reject missing, duplicate and out-of-phase replies including a hidden
   early return. Exercise backpressure retry and disconnect.
4. Mutate Closed to reopen. Require a short safety trace. Find a stuttering
   Pending cycle, distinguish a finite pending prefix, and force solver
   exhaustion. Check that none of these searches changes discharge.
