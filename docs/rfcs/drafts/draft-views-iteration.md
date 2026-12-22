# RFC: Borrowed typed slices and sequential iteration

- Discussion: [#332](https://github.com/fastc-lang/fastC/issues/332), [#292](https://github.com/fastc-lang/fastC/issues/292)
- Status: draft (2.1)

## Summary and motivation

A tokenizer should keep a window into a buffer without copying or decoding
its prefix again. [RFC 0016](../0016-no-alias-mref.md) excludes writable
`slice(T)` from loan tracking. Introduce its read-only borrowed counterpart
`view(T)` and give both a counted loop.

## Design

```fastc
@requires(lo <= hi && hi <= v.len)
fn contains(v: ref(Vec[u32]), lo: usize, hi: usize, key: u32) -> bool {
    let s: view(u32) = view(v);
    for x in view::subslice(s, lo, hi) {
        if (x == key) { return true; }
    }
    return false;
}
```

- `view(addr(a))` for `arr(T,N)` has length N. `view(v)` for
  `ref(Vec[T])` uses initialized length, never capacity. `view(addr(text))`
  for `Str` yields bytes excluding any terminator. Byte offsets carry no
  UTF-8 boundary guarantee. Require stable addressable storage.
- `view::subslice(s, lo, hi)` takes a view and two `usize` offsets.
  It shares storage over [lo, hi), including empty windows at the end.
  Use [RFC 0003](../0003-slice-length.md) `.len` and `at(s,i)` by
  value. Initially allow scalars and recursively copyable data without
  references, raw pointers, capabilities, callbacks, owners or drop glue.
  No element writes, mutable addresses or conversion to legacy slices.
- Parse `for IDENT in expression { body }` using condition-expression
  rules for the brace. Evaluate the source once. A view or eligible
  `slice(T)` visits indices in increasing order, reading each element at
  its turn. Legacy contents can change. Bind a fresh local copy each time.
  `continue` advances once, `break` and return do no further reads.
- The general protocol is structural. For a named mutable local `it`,
  `for x in it` resolves one inherent
  `fn next(self: mref(Self)) -> opt(T)` with the same item restrictions.
  Borrow the cursor exclusively for the loop. Call before each iteration,
  stop at first absence, leave the cursor advanced on exit. No implicit
  reset, allocation, capability argument or termination guarantee.
  A slice uses a compiler cursor implementing these same steps.
  A protocol method must be safe and unambiguous after specialization.

## Reservations for 2.0

- #332 views — reserve keyword `view` (type, constructor and intrinsic namespace). Reserve contextual `in` only after the binder in `for IDENT in`, coordinated with #331. Existing `for` stays. No annotations or capabilities. Neither `next` nor `subslice` is globally reserved.
- Keep legacy `slice(T)` writable and ABI-compatible. Retrofitting lifetime restrictions on existing slice signatures after 2.0 would break programs. Migrate conflicting `view` identifiers with `fastc fix` at 2.0.

## Ownership and escape

Give every view a read loan of the entire source place, even an empty
window. Propagate the union through copies, subslices, generic calls,
wrappers and returns (RFC 0007). Initially reject storage in escaping
aggregates pending #342. A returned view may derive from a caller loan or
static storage only. Reject moving, replacing, releasing, growing or writing
the owner while any derived view remains live, including via an existing
`mref` of the same family. Suspend such writable access for the loan.
Check aliases at calls and through deferred uses and loop back edges.
The hidden cursor holds the loan until loop exit. Unknown provenance fails
closed. Never pass a borrowed view to an unchecked legacy slice consumer.

For #307 item 8 a root alone need not pin a moving buffer. Reject movable
backing across safepoints until pinning is specified. #345 may share
stable read loans until join. Two windows confer no disjoint write rights.
Custom cursors have sequential semantics only.

## Verification and lowering

VIR binds source length once from a stable container fact, array size or
fresh `usize`. Generate unsigned SMT obligations `lo <= hi` and
`hi <= len` before subtraction or pointer formation. On that path record
`result.len = hi - lo`. Keep lengths opaque when alias coverage is lost.
The built-in cursor starts at zero with invariant `i <= len`. Under
`i < len`, the read is in bounds and increment cannot wrap, even at
maximum length. Prove preservation on every continue edge. Element values
remain unconstrained. For custom cursors lower an ordinary loop and
`if let some`, check each next precondition, forget mutated facts and use
only eligible postconditions. Never assume progress. V1 retains checks,
V2 removes only proven ones and strict V3 rejects unknown bounds, invariants
or calls. Loan errors always fail statically.

On gcc, clang and MSVC use a private C11 struct with `const T *` and
`size_t`, passed by value. For an empty result use null and zero without
pointer arithmetic. Otherwise offset within the original initialized array.
Use a counted C loop or direct specialized next call with a tagged local.
No VLA, boxing or function pointer. Preserve legacy FFI layout and trust
boundary. Cost is two words per view and a provenance pass over new loans.

## Compatibility, diagnostics and alternatives

Only new syntax triggers the protocol. Old C-style loops, identifiers
named `in`, and ordinary methods keep their meaning. Reusing writable
slices could expose a vector through a mutating helper. Copying every
window defeats look-ahead. A mandatory iterator trait would require an
item type mechanism for this single operation.

Report `E_TYPE` with the origin, conflicting operation and last use
(“finish reading s before growing v”), or print the expected next
signature. Give each bound a stable obligation ID at its argument and
show lo, hi and source length in counterexamples.

## Staging and acceptance

1. Reserve and migrate names. Round-trip both loop forms and quantifiers.
2. Implement loans and windows. Reject return of a local view, nested
   mutation through an alias and growth before a deferred read. Accept
   growth after last use. Test empty, reversed, nested and end windows.
3. Prove the example at both pointer widths. Check V2 traps and strict
   V3 rejection without its precondition. Compare all three C targets
   against indexed loops and a cursor counting calls on exhaustion,
   continue, break and early return.
