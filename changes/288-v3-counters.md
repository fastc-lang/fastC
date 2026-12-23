### Added
- A narrowing cast to a signed type is allowed in a contract clause, defined only when the value fits (a proof must show it), so a counter can be bounded by what was consumed (`@invariant(count <= cast(i64, pos))`) and a caller may assume such a callee clause (#288).
- The length of an `mref(Vec[T])` parameter that no other parameter can reach is tracked through the calls that get it, and preconditions of `vec::set`, `vec::swap` and `vec::remove_at` over it are proven like `vec::get`'s; `addrm(deref(s).items)` no longer leaves a body unmodelled (#288).

### Changed
- "expression kind not modelled" names the expression kind and what to write instead; the message for a `usize` literal above 2^32 - 1 gives the `u64` rewrite (#288).

### Fixed
- The `isize::MAX` bound on vector lengths holds in the 32-bit tier too (2^31 - 1), so `vec::push` then `vec::set(v, 0, ..)` is no longer refuted there (#288).
