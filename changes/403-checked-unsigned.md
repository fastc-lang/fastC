### Changed (stricter)
- **Breaking:** unsigned `+`, `-` and `*` (and unary `-`) are checked
  operations since 1.6 (unreleased; #403, RFC 0033), like signed ones:
  a result above the type's maximum, or below 0, traps at run time
  (`cast(usize, 0) - cast(usize, 1)`, `cast(u8, 200) + cast(u8, 100)`),
  at the type's own width (`usize` at the target's). Each is an
  `overflow` obligation: discharge proves it with the syntactic, interval
  and SMT tiers, a proven one loses its check at V2 and V3, and at V3 an
  unproven one fails the build with a counterexample and a suggestion
  (guard it, prove a bound, use a wider type, or wrap on purpose). Before
  1.6 unsigned arithmetic wrapped silently and generated no obligation,
  so V3 passed code that wrapped: a `u32` parser without its overflow
  guard returned `some(0)` for `"4294967296"`. `const` initializers
  follow the same rule: an unsigned constant that overflows is a
  compile-time error. Code that means to wrap says so (below); the
  prelude's SHA-256 rounds and `vec::try_reserve` were migrated.
- A `Vec` or `Deque` holds at most `isize::MAX` elements (RFC 0033):
  `vec::push` and `vec::reserve` past that, or a `Deque` growing past
  it, stop the program with an allocation failure
  (`mem::capacity_overflow`), which `@panics(never)` lists under
  `allocation`; `vec::try_push` and `try_reserve` return
  `err(AllocError_CapacityOverflow)`. Before, `reserve`'s size could
  wrap and leave the vec smaller than asked.
- A `@panics(never)` function that calls a prelude function proven when
  fastC is built is now held to that function's callees too: a
  specialisation of `vec::binary_search` calls the program's `less_than`,
  and one that can trap makes the call one that can trap.
- The step of a counted loop (`while (i < n) { ...; i = i + 1; }`, the
  termination rule of RFC 0018) has no overflow check when the counter
  is unsigned: it can't overflow, at any level.

### Added
- **`@overflow(wrap)`** (RFC 0033): unsigned `+ - *` and `-x` in the
  function's body and contract clauses wrap modulo 2^N, never trap and
  carry no obligation; the verifier models the wrapped value exactly.
  For hashes, checksums, random-number generators and sequence numbers.
- **`math::add_wrap_<T>`, `math::sub_wrap_<T>`, `math::mul_wrap_<T>`**
  for `u8` .. `u64`, `usize` and `i8` .. `i64` (RFC 0033): the result
  modulo 2^N (two's complement for the signed ones), never a trap, with
  an `@ensures` that states it exactly; proven when fastC is built.
- The formal semantics of VIR (Rocq, `formal/`, and HOL4,
  `formal-hol4/`) has the wrapping operations (`EWrap`), so the formal
  differential tests run `@overflow(wrap)` functions too. The HOL4 proof
  of the Pancake translation of pure expressions (#234, M2b) covers
  wrapping unsigned `+ - *`; a checked one traps, so it is translated
  with statements, like a signed one.

- The prelude functions documented as trap-free (`str::push_u64`,
  `push_i64`, `push_hex_u64`, `push_str`, `push_padded`, `from_i64`; the
  `deque` pushes, pops, `front` and `back`; `vec::push`, `reserve`,
  `dedup`, `binary_search`, `try_push`, `try_reserve`) are proven when
  fastC is built (`@verify(V3)`, `@panics(never)`; RFC 0033), so their C
  keeps no overflow check and `@panics(never)` code can still call them.

### Fixed
- The operations of a loop condition (`while (i + 1) < n`) are checked
  where the C checks them, at the head of every iteration: each check is
  an obligation that must hold on entry and at every back edge, and a
  proven one is removed. Before, they were never obligations, so their
  checks stayed and a V3 function with one failed as a residual trap.
