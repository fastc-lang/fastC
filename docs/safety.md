# Safety

FastC separates **safe** and **unsafe** code. Safe code is prevented from invoking common C undefined behavior by construction or by inserted runtime checks.

## Safe Code Guarantees

In safe code, the transpiler enforces or inserts checks for:

- Null dereference
- Out‑of‑bounds access
- Use‑after‑free and double free for `own(T)`
- Misaligned loads and stores
- Strict‑aliasing violations
- Unsequenced side effects
- Signed overflow (including `MIN / -1`), division by zero, and invalid
  shift counts; narrow (`u8` / `u16` / `i8` / `i16`) arithmetic is
  computed at its own width, so it never overflows C `int`

## Unsafe Code

Unsafe code is explicitly marked with `unsafe { ... }` and allows:

- Raw pointer dereference
- Pointer arithmetic
- Reinterpretation of bytes as another type
- FFI calls with unchecked invariants

Unsafe blocks must document the invariants they assume. The transpiler does not attempt to prove them.

## Unsafe Functions

- `unsafe fn` marks a function as unsafe to call.
- Calls to an `unsafe fn` require an `unsafe` block.

## Runtime Checks

- Bounds checks are inserted when the transpiler cannot prove safety.
- Null checks are inserted for `opt(T)` and for raw pointers when used under `unsafe` helper APIs.
- Failures call `fc_trap()`.

## Numeric Semantics

Every integer operation is at the width of its type, `i8` / `i16` /
`u8` / `u16` included. (C promotes narrow operands to `int`; the
generated C converts each narrow result straight back to its type, so
an intermediate result never exceeds its type, in a comparison or a
contract clause any more than in a stored value. Since 1.3, #149.)

- Unsigned overflow wraps modulo 2^N, for `+ - *`, unary `-`, `~` and
  `<<`: for `u8` `a = 200`, `b = 100`, `a + b` is 44 and `(a + b) < a` is
  true.
- Signed overflow in safe code traps: `+ - *`, unary `-`, and `/` and `%`
  of the minimum value by -1 (`cast(i8, -128) / cast(i8, -1)`).
- Division and remainder by zero trap.
- Shift counts outside `[0, width)` trap, and so does a signed `<<` whose
  value (`x * 2^n`) doesn't fit the type. `>>` of a negative value is
  arithmetic (it shifts in the sign bit).
- Bitwise `& | ^` never overflow.
- Inside `unsafe` blocks overflow, division and shift checks are left
  out; unsigned narrow results still wrap at their width.
- `const` initializers follow the same rules, evaluated at compile time
  (since 1.4 (unreleased), #163): where a body would trap, the constant
  is a compile-time error.

## Aliasing and Bitcasts

- Typed references must only access their declared type.
- Bitcasts are performed via `memcpy`‑style lowering to avoid strict‑aliasing UB.
- Unaligned accesses are supported only through explicit unaligned APIs.
