### Added
- **`@export_checked`** (#325, RFC 0024, since 1.6 (unreleased)): a
  library entry point a host calls from C or Rust keeps the runtime
  check of every `@requires` on entry at every verification level, V0
  included, even where every call in the program proves it, so a host
  can't violate a precondition silently: the call aborts before the body
  runs, naming the clause. The generated header lists the preconditions
  above the prototype; `fastc explain` and the LSP hover show the
  annotation. It is an error on a function with no `@requires`, a
  generic function, a function that is not `pub` (it is `static`, #307)
  or a test.
- **Integer building blocks** (#325, RFC 0024): `mul_hi(a, b)`, the high
  half of the exact double-width product of two unsigned integers (`a *
  b` is the low half), and `bit_cast(T, x)` between integer types of one
  width (`i32` / `u32`, ...), both usable in contracts and modelled
  exactly by the verifier, so a proof about them holds of the value the
  C computes (`unsigned __int128`, MSVC's `__umulh` or 32-bit halves for
  a 64-bit `mul_hi`; `memcpy` for a signed `bit_cast`). Saturating
  `math::add_sat_<T>` and `math::sub_sat_<T>` for every fixed-width
  integer type and `math::mul_sat_<T>` for the unsigned ones, whose
  `@ensures` state the result exactly so callers' proofs can rely on
  them; fastC's tests prove every body against them at V3.
- **Guaranteed tail calls, `become f(args);`** (#325, RFC 0024): returns
  `f(args)` reusing the caller's frame, so a chain of tail calls runs in
  constant stack space at every optimisation level. A self tail call is a
  jump (every C compiler); a tail call to another function with the same
  signature is `__attribute__((musttail))` (Clang 13+, GCC 15+), and the
  generated C stops with an `#error` on a compiler without it, never an
  ordinary call. `become` refuses a pending `defer`, an address or a
  pointer-holding local in an argument, and a callee that is not a fastC
  function. Because no `@ensures` check can run after a tail call, a
  function that uses `become` must have every `@ensures` proven (at V1
  and above), or the build fails. The Pancake backend refuses `become`.
- `become`, `bit_cast` and `mul_hi` are keywords (`bit_cast` also in
  RFC 0020); nothing in the repository used them as names.
- Adversarial cases 195-199 and faults `export-checked-entry-removed`,
  `vir-mul-hi-no-carry` and `tail-ensures-unchecked`; tests in
  `tests/library_boundaries.rs`.

### Documentation
- RFC 0024 (`docs/rfcs/0024-library-boundaries.md`); `@export_checked`
  in Annotations, `become` in Functions, the integer building blocks in
  Expressions, the grammar reference, `docs/vir.md`, and three rows in
  "What proofs guarantee".
