### Added
- Specs over runtime data (RFC 0017, #270): spec signatures may name `Vec[T]` and `Str`, and a spec file may declare an opaque type (`type Store;`) that every implementation binds to the same struct of `src/` (a spec can't read its fields). Contract clauses read a `Str`'s length, `s.len` (also usable in code), and the elements of vectors and strings, `at(v, i)` / `at(s, i)`, with a bounds check that stays; bounded quantifiers range over them.
- The verifier models a `ref(Vec[T])` / `ref(Str)` parameter's length and integer elements (on entry always; in the body only when nothing in the function can write the vector), `vec::len`, `vec::get`, `str::byte_count` and `str::byte_at` of it, and the `@requires` of monomorphized prelude functions over a vector's length (`vec::get`, `copy_range`, `swap`, ...), so their call sites are proven or disproved with counterexamples that name the elements.
- `vec::as_bytes(addrm(v))` and `str::as_bytes(addrm(s))`: a `slice(u8)` over a vector's buffer, which may only be passed straight to a call that can't change the vector, so a byte-level spec runs on data read at run time.

### Fixed
- A `ref(Vec)` parameter the body reassigns (`v = w;`) no longer keeps its entry length past the `@requires`: `@ensures(v.len == 1)` was proven although `v` then named another vector (#245's container lengths; found by adversarial case 133).
