### Added
- Specs over runtime data (RFC 0017, #270): spec signatures may name `Vec[T]` and `Str`, and a spec file may declare an opaque type (`type Store;`) that every implementation binds to the same struct of `src/` (a spec can't read its fields). Contract clauses read a vector's or string's length (`v.len`, `s.len`, also usable in code) and, for integer and `bool` elements, the elements (`at(v, i)` / `at(s, i)`) with a bounds check that stays; bounded quantifiers range over them.
- The verifier models a `ref(Vec[T])` / `ref(Str)` parameter's length and integer elements as a read-only view, along with `vec::len`, `vec::get`, `str::byte_count` and `str::byte_at` of it and the `@requires` of monomorphized prelude functions over a vector's length (`vec::get`, `copy_range`, `swap`, ...). Their call sites are proven or disproved, with counterexamples that name the elements. On entry the view always holds. Past the `@requires` it is kept only when nothing in the function can write the vector:
  - no `unsafe` code;
  - no reassigned or shadowed parameter;
  - no writable parameter other than an `mref` of a primitive, an integer vector or a `Str`, which count as disjoint under the no-alias rule;
  - no `rawm` value, including one carried in a struct field or enum payload.

  Otherwise an `@ensures` over the view stays a runtime check. This trusts `unsafe` code in a callee not to write through memory it reached from a `ref`.
- `vec::as_bytes(addrm(v))` and `str::as_bytes(addrm(s))` give a `slice(u8)` over the vector's buffer. It is accepted only when passed straight to a call that can't change the vector and whose result can't hold the view, so a byte-level spec runs on data read at run time.

### Fixed
- A `ref(Vec)` parameter the body reassigns (`v = w;`) no longer keeps its entry length past the `@requires`. Before, `@ensures(v.len == 1)` was proven although `v` then named another vector. It was a gap in #245's container lengths, found by adversarial case 133.
- A `match` binder named like a local `Vec` whose length the verifier tracks no longer reads that local's length in its arm. A call site such as `vec::get(addr(v), 3)` there was reported proven from the outer vector's length. It was found while rebasing #270 onto sum types (RFC 0011) and never released (#383).
