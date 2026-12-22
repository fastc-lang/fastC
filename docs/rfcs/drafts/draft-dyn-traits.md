# RFC: Borrowed `dyn Trait` with checked dispatch

- Discussion: [#332](https://github.com/fastc-lang/fastC/issues/332)
- Status: draft (2.1)

## Summary and motivation

A renderer can choose a backend at runtime. Downstream packages should
be able to add implementations without editing a central enum. Reviewers
still need a finite set of possible callees and one contract per call.

## Design

```fastc
trait Renderer {
    fn width(self: ref(Self)) -> u32;
}

fn measure(r: dyn Renderer) -> u32 {
    return r.width();
}
```

Given `impl Renderer for Canvas` and a local canvas `c`, write
`let r: dyn Renderer = dyn Renderer(addr(c));`. Construction requires
a shared reference to a concrete type with one visible, coherent impl.
No implicit erasure. The object is a copyable shared borrow. Dot calls
resolve against that trait alone. Implementations are open across source
packages and closed at final link. No plugin registration, nullable
objects, downcasts, writable receivers or C ABI for objects.

Check eligibility only when using `dyn`. Every method must be safe,
non-generic, take `self: ref(Self)` first and have no other `Self`
occurrence. Initially exclude generic traits, reference-bearing results
and receiver-dependent contracts requiring concrete fields. Permit
contract clauses over explicit arguments and result, using the existing
function clause syntax on trait methods. Missing clauses mean true.
Require the same normalized clauses on every eligible implementation
(after parameter renaming), identical argument and result types and
explicit capability parameters. Reject erasure of a receiver containing
authority, interior write paths, opaque callbacks or untracked pointers.
Apply these restrictions recursively after specialization.

## Reservations for 2.0

- #332 dispatch — reserve keyword `dyn` for `dyn Trait` and `dyn Trait(refExpr)`. No new annotations or capabilities. Existing `trait`, `impl` and `Self` conventions stay.
- Keep static trait eligibility and resolution unchanged. Imposing object restrictions on every existing trait later would break source. Use `fastc fix` to rename conflicting `dyn` identifiers at 2.0.

## Verification and soundness

Track the receiver loan through erasure, copies, wrappers and calls
(RFC 0007). Reject returning a view of a local backend. Check the hidden
receiver against every other argument under RFC 0016, even when a
writable argument has another static type. The receiver cannot move or
be released during use. If the erased set cannot establish alias coverage,
forget affected length facts. Reject GC-backed receivers that can relocate
during a call (#307 item 8). Rooting alone does not stabilize an address.
For #345 exclude task transfer until every target and receiver satisfies
the task's sharing and effect constraints.

VIR records a trait-specific finite tag domain, with construction setting
one tag and joins taking the union. Require proof of membership at each
dispatch. Use a disjunction of allowed tags in SMT and generate ordinary
call-site obligations for trait preconditions. Check each implementation
independently. After return forget facts reachable through writable
arguments. Assume only common postconditions enforced by all possible
targets. Even one V0 target blocks reliance on its unchecked promises.
Report runtime assumptions, unsafe reach and capabilities over the union.
Include dispatch edges when deciding whether all calls justify removing
an entry check. Key proofs and generated tables on the linked target set,
signatures, clauses and verification levels.

At V1 keep checks. At V2 retain unresolved checks and the checked dispatch
path. Strict V3 requires proven membership and call obligations. Keep a
defensive default even for a proven unreachable invalid tag. An incomplete
link manifest is a build error at every level. A no-trap claim additionally
requires evidence for all reachable targets.

## C lowering and cost

Generate one immutable dispatch table per trait, represented as a C11
switch per method with identical row numbering. Assign dense positive
IDs in sorted fully qualified impl order from the final manifest.
Reject overflow of the chosen unsigned ID type. A private pair holds ID
and object pointer. Evaluate once, switch on ID, reject zero, unassigned
IDs and null data before conversion, then call the corresponding typed
wrapper directly. The wrapper restores the precise concrete object type.
No writable vtable, unchecked indexing or function pointer casts. Use
the same generated declarations across translation units on gcc, clang
and MSVC. IDs are build-local and never serialized.

Safe construction couples ID and pointee type. Dispatch confines calls
to the selected trait and method. It cannot authenticate a forged pointer
or detect arbitrary memory corruption substituting another valid row.
Unsafe and foreign code retain the THREAT_MODEL.md trust boundary.
Cost is a pair per object and one case per method per linked impl.

## Compatibility, diagnostics and alternatives

The reservation makes the new type and expression additive under
VERSIONING.md. Static generics keep direct calls. An enum requires editing
every consumer for new backends. Raw function pointers lose target
enumeration. Full contract implication could admit more impls but adds
solver-dependent eligibility.

Emit `E_TYPE` at erasure with the first ineligible method or nested field,
the conflicting impl clause and a suggestion to use a bounded generic.
Attach stable call obligation IDs to the trait method and call span.
List concrete candidates by source name in review output so an agent can
find the impl preventing discharge.

## Staging and acceptance

1. Reserve and migrate. Parse and format objects. Reject generic methods,
   mismatched contracts and hidden authority while static fixtures pass.
2. Link two packages with distinct backends. Exercise both through one
   call on all three C compilers. Inject null, zero and out-of-range
   rows and require a trap before a wrapper runs.
3. Test local escape and alias rejection, an unmet trait precondition,
   V2 runtime fallback and strict V3 proof. Add a V0 backend and verify
   cache invalidation and loss of the assumed postcondition.
