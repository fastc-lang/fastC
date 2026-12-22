# RFC: Closures with explicit value captures

- Discussion: [#332](https://github.com/fastc-lang/fastC/issues/332)
- Status: draft (2.1)

## Summary and motivation

A visitor needs a threshold computed at runtime. A listener may need it
after registration returns. Today an agent must thread state through
helpers or rely on literal substitution. Give both uses an owned snapshot
with a visible capture list.

## Design

```fastc
fn above(limit: i32) -> capture(i32) -> bool {
    return capture[limit] |x: i32| -> bool { return x > limit; };
}

fn probe(pred: ref(capture(i32) -> bool), n: i32) -> bool {
    return deref(pred)(n);
}
```

`capture(A, B) -> R` is an owning callable type. A literal names distinct
local bindings between brackets, in evaluation order. Resolve names at
construction, copy plain values and move owners. Later assignment to a
copied source cannot change the snapshot. Parameters cannot duplicate a
capture name. Reject unlisted free locals even when literal-initialized.
Module functions and constants resolve normally.

First admit scalars and plain records. Then admit self-contained owners
with compiler-known safe destruction, including frozen handles. Reject
transitive references, views, legacy slices, user raw pointers, function
pointers and authority tokens even inside generic wrappers. Check the
instantiated layout. A capture is read-only inside the body. Reject
moving out, writing through it or returning a loan into it. A call borrows
the callable for its duration and can repeat. Pass mutable state or
capabilities as ordinary parameters. Use a separate visitor API accepting
this type where an existing API requires a thin `fn`.

## Reservations for 2.0

- #332 closures — reserve keyword `capture` for `capture[names] |...|` and `capture(args) -> R`. No new annotation or capability names. No `move` or `mut` reservation.
- Keep existing `fn` representation, literal substitution and bare closure binding rules fixed. Changing those defaults later could change old programs or FFI. Rename conflicting `capture` identifiers with `fastc fix` at 2.0.

## Ownership, escape and verification

Apply RFC 0008 to the package. Assignment and return move it. Destroy
initialized fields in reverse capture order exactly once at destruction.
No implicit cloning. The owned environment can escape. RFCs 0007 and
0016 check the hidden shared receiver alongside arguments, including
aliases that could drop the package during invocation. Conservatively
propagate explicit argument loans to reference results. Reject any
result whose origin could include environment storage. For #307 item 8
exclude scoped GC handles, including nested ones. A stored callback
cannot extend a root scope. For #345 keep packages thread-local until
both captures and reachable operations satisfy transfer rules. Construction
allocates and is excluded from allocation-free profiles.

Lift each body to a checked function. VIR adds immutable environment
parameters. At a known construction site bind modelled scalar snapshots
to their construction-time SSA values. Check the body for all legal
inputs, including unknown snapshots, and prove arithmetic with ordinary
bitvector SMT. At erased calls use fresh results, forget writable facts
and assume no body-specific postconditions. The first callable type
carries no extra preconditions. Reject a literal requiring one unless
encoded in argument types or guarded in its body. Check refinement flows
at every call. Include possible bodies in capability and assumption
reports. Unknown targets cannot justify a no-trap claim.

V1 checks contracts and safety at runtime. V2 keeps unresolved checks.
Strict V3 rejects unresolved obligations, including indirect target
validity. Allocation and trusted destruction retain their documented
runtime assumptions. Ownership and escape failures are unconditional.

## C lowering and cost

For gcc, clang and MSVC emit a typed C11 environment struct per literal,
one allocation at creation, and an opaque owner containing a signature-local
tag and object pointer. Generate exhaustive typed switches for invocation
and destruction. Each case converts the object pointer back to its exact
allocated type and calls a named helper. No executable stack, nested C
functions or conversion between function and data pointers. Check the
tag before use, trap on invalid values and prove valid dispatch by closed
construction for strict V3. Keep the tag and environment inseparable in
safe code. Forbid FFI construction. A corrupt foreign pointer is outside
the guarantee. Code size grows with literal sites. No cost for old `fn`.

## Compatibility, diagnostics and alternatives

The explicit prefix selects new semantics. Under VERSIONING.md this leaves
old call sites and thin pointers intact. Implicit capture could silently
retain a large owner. Borrowing captures would require callback lifetime
contracts. Manual context pointers lose the checked pairing.

Report `E_TYPE` at a missing free variable with a suggested capture list
only for copyable values. For moves show the creation and later use.
For forbidden captures print the nested field path and suggest an explicit
parameter. Map lifted obligations to the original closure and body spans
with stable IDs independent of generated C names.

## Staging and acceptance

1. Reserve the name and parse both forms. Test formatting, shadowing,
   duplicate entries and unchanged literal-only `fn` fixtures.
2. Implement copy snapshots, lifting and checked calls. Return two
   predicates of one signature, change the original threshold and compare
   repeated results on all three compilers. Reject an unguarded signed
   overflow at strict V3 and exercise the V2 trap.
3. Enable owned fields after testing moves, scope exit, early `?`,
   exactly-once destruction and rejection of a hidden capability, a local
   loan and a callback freed through an argument. Inject an invalid tag
   in the C harness and require a trap before invocation.
