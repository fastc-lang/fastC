# RFC: A length expression for slices, `s.len`

- Author(s): fastC maintainers
- Discussion: [#155](https://github.com/fastc-lang/fastC/issues/155) (follow-up to [#88](https://github.com/fastc-lang/fastC/issues/88) and #150)
- Status: draft (implemented for 1.4 on the `feat/slice-len-shifts` branch for review)

## Summary

A slice's length is written `s.len`. It is a read-only `usize`, usable in code and in contracts (`@requires(i < s.len)`), also through a `ref` / `mref` to a slice (`p.len`). The verifier models a slice by its length, so a bounds check on a slice can be proven and, at V2 and V3, removed, like an array's since 1.3:

```fastc
@requires(i < s.len)
fn byte_at(s: slice(u8), i: usize) -> u8 {
    return at(s, i);                // no bounds check in the C at V2
}

fn sum(s: slice(i32)) -> i64 {
    let acc: i64 = cast(i64, 0);
    for (let k: usize = cast(usize, 0); k < s.len; k = k + cast(usize, 1)) {
        acc = acc + cast(i64, at(s, k));   // proven in bounds
    }
    return acc;
}
```

## Motivation

fastC 1.3 removes proven bounds checks for arrays and for local slices bound to `bytes("...")`, but there is no way to name a slice's length, so:

- `if (i < len(s)) { return at(s, i); }` can't be written, and an index into a slice parameter keeps its check forever;
- a function can't state the precondition its body relies on (`@requires(i < s.len)`), so callers can't be checked against it, and the docs told users to pass the length as a separate parameter, which nothing ties to the slice;
- a function that returns a slice can't promise anything about it (`@ensures(result.len == s.len)`).

Slices are fastC's view type for buffers that come from C, from `bytes("...")` and from library code. Parsers, codecs and checksums index them in loops; those are exactly the loops where an unremovable check costs, and where an agent wants to state "the index is in range" in the signature.

## Design

### Syntax: `s.len`, not `len(s)`

```
s.len           // s: slice(T)          -> usize
p.len           // p: ref(slice(T)) or mref(slice(T)), auto-deref (#126)
deref(p).len    // the same
```

`len` is a field. Nothing else is: `s.data` and any other field are type errors (`no field 'data' on a slice`, with a hint to use `at(s, i)`).

The field form was chosen over `len(s)` because:

- **It is what fastC already does for lengths.** `Vec` exposes `.len` (`v.len`, `deref(v).len`), and the contract cookbook and the resolver's own diagnostic tell users to write `.len`. One spelling for "the length of a sequence" is easier to generate and to review than two.
- **Contracts forbid calls.** The predicate sublanguage rejects every call, including `len(v)`, with a diagnostic pointing at `.len`. A `len(s)` builtin would be the only call allowed in a clause, an exception agents would have to learn; a field read is already allowed.
- **It is what the C is.** A slice lowers to `{ T* data; size_t len; }` and `s.len` lowers to exactly `s.len` (`(*p).len` through a reference). There is no hidden computation to trust.
- **No new keyword or reserved name.** `len` stays an ordinary identifier (the prelude has `vec::len`), and no program that compiles today changes meaning: `s.len` on a slice was a type error (`field access on non-struct type`).

### Typing and mutability

`s.len` has type `usize`. It is **read-only**: `s.len = n` and `addrm(s.len)` are type errors (`a slice's length is read-only`, hint: assign a whole slice). A length that disagreed with the data would make every bounds check meaningless. `addr(s.len)` (a `ref(usize)`) is allowed. Assigning a whole slice (`s = t;`) changes its length with it, as before.

### Spec files

A `spec fn` in a spec file (RFC 0002) may take and return slices, so its contracts may use `s.len` too; they are added to each implementing function's contracts and checked like its own. `fastc diff` and the spec gate compare such clauses with the same SMT encoding, and name the length `s.len` in a counterexample.

### Lowering

`s.len` lowers to the C field `s.len` (`size_t`). Lowering types it `size_t`, so arithmetic on it (`s.len - cast(usize, 1)`) is `usize` arithmetic, which wraps, as everywhere else.

### FFI and `bytes(...)`

- A slice passed to or returned from an `extern "C"` function keeps the same `{ data, len }` ABI. Its length is whatever C put there: the verifier assumes nothing about it (any `usize`), and a bounds check compares against it, so a check is exactly as good as the length C supplied. A C function that returns a `len` larger than its buffer is outside the guarantees, as any FFI is (THREAT_MODEL, *Escape hatches*); that is unchanged.
- `bytes("...")` has the literal's length, in code and in a `const` (`const GREETING: slice(u8) = bytes("hello");` gives `GREETING.len` the value 5).

## Verification and soundness

VIR models a slice **by its length only**: a `usize` per slice parameter, local and `result` (its SMT symbol is `p.s/len`; counterexamples name it `s.len`). Elements are not modelled (an element read is any value of its type, as for arrays).

- A slice parameter's length is any `usize` (below `2^32` in the 32-bit world, like every `usize` input, #94).
- `let t: slice(T) = e` and `t = e` set `t`'s length to `e`'s: a variable's, a constant's, a byte literal's (a constant), a call's result (unknown, constrained only by the callee's `@ensures`, #87), or for any other slice expression an unknown value. A call argument binds the callee's parameter's length, so `@requires(i < s.len)` is checked at every call site.
- `at(s, i)` on a slice VIR tracks has the bounds obligation `0 <= i < s.len`, compared exactly as the C does (a signed index is tested for `< 0`, then compared unsigned at 64 bits). It is removed at V2 and V3 when proven; lowering removes it only when it sees an index into the same named slice, and keeps it otherwise.
- Stores through an index (`at(s, i) = v`), a pointer or a field are modelled since 1.4: they change no modelled variable (VIR's variables are scalars and lengths whose address a modelled body never takes), and an index store has the same bounds obligation as a read.
- The interval tier remembers `x < y` between two variables a branch or `@requires` established, until either is assigned, so `if (i < s.len) { at(s, i) }` and `for (k = 0; k < s.len; ...)` are proven without Z3.

**Why nothing unproven loses its check.** A slice's length can change only by assigning the slice: the type checker rejects writes to `.len`, and a modelled body never takes an address (`addr` / `addrm` leave it unmodelled), so no store or call can change a local slice behind VIR's back. Every slice whose length VIR can't determine gets an unconstrained length, which can only cost proofs. Lowering removes a bounds check only for the same named slice whose length was proven to bound the index.

What is assumed is what the runtime check already assumed: that a slice's `len` describes its data. fastC code can't break that (slices are made by `bytes`, by FFI or by passing slices on); FFI can, as before.

## Fit with DIRECTION.md

- **Soundness over completeness:** only the length is modelled; elements stay unknown.
- **Readable signatures:** `@requires(i < s.len)` states in the signature what the body relies on; callers are checked against it.
- **Not a large language:** no new keyword, no new expression kind for users; one field on one type, spelled like `Vec`'s.
- **Cheap feedback:** guarded indexes and counted loops over a slice are proven by the interval tier, without Z3.

## Compatibility

Additive, for the next minor (1.4), under [VERSIONING.md](../../VERSIONING.md). `s.len` on a slice was a type error; nothing that compiles today changes meaning. `discharge.json` gains bounds checks on slices, and call-site obligations whose substituted clause contains `cast(...)` or `.len` (they were skipped before). Proof caches are keyed by a new format version.

## Cost

- Language surface: one read-only field on slices.
- Compile time: one extra VIR variable per slice; no new solver theory.
- Maintenance: the slice cases in VIR lowering (bindings, calls, returns, stores), one relational fact in the interval tier.

## Alternatives

- **`len(s)` as a builtin.** Reads like other languages, but would be the one call allowed in a contract, would differ from `Vec`'s `.len`, and would reserve or shadow a common name.
- **A length parameter next to each slice** (the 1.3 advice). Nothing ties the parameter to the slice, so it proves nothing about the slice's real length, and every signature grows.
- **Model elements too.** Useful for proving properties of contents (`at(s, 0) == 'a'`), but it needs arrays in SMT and alias reasoning for stores; out of scope for bounds checks.
- **Do nothing.** Slice indexes keep their checks, and the docs keep recommending a pattern that can't be verified.

## Unresolved questions

- Should `Vec` get the same treatment (model `v.len` through `ref(Vec[T])`)? It needs struct fields in VIR and an account of `vec::push` / `vec::pop`.
- Should a sub-slice operation (`slice_from(s, i, n)`, with `@requires(i + n <= s.len)` and `@ensures(result.len == n)`) be added to the prelude? The contracts it needs are now expressible.
