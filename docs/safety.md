# Safety

FastC separates **safe** and **unsafe** code. Safe code is prevented from invoking common C undefined behavior by construction or by inserted runtime checks.

## Safe Code Guarantees

In safe code, the transpiler enforces or inserts checks for:

- Null dereference
- Out‑of‑bounds access
- References to locals that would outlive them (escape analysis, since
  1.5; see *Reference lifetimes* below)
- Writes to the fields of prelude containers (`Vec`, `HashMap`,
  `regex::Regex`) outside the prelude, which every prelude function
  trusts (since 1.5)
- Misaligned loads and stores
- Strict‑aliasing violations
- Unsequenced side effects
- Signed overflow (including `MIN / -1`), division by zero, and invalid
  shift counts; narrow (`u8` / `u16` / `i8` / `i16`) arithmetic is
  computed at its own width, so it never overflows C `int`

Not covered: heap use‑after‑free through copies of a container (a `Vec`
copied before `vec::release`), the `mem::` raw‑pointer functions, and
aliasing (#217, THREAT_MODEL.md hole 11). `own(T)` is reserved and not
implemented.

## Reference Lifetimes

Since 1.5 (unreleased, #207, [RFC 0007](rfcs/0007-escape-analysis.md)) every
`ref`, `mref` and slice value has a provenance: the locals of the current
function it may point to, memory the caller owns (reached from a
parameter), or static / raw‑pointer memory. A reference that may point to
a local is rejected when it would outlive that local:

- returned, also inside a struct, `opt` or `res`;
- stored through a parameter's reference, or through a raw pointer;
- stored in a local declared in an enclosing scope;
- passed to a call that could store it in one of those places through
  an `mref` (or slice) argument whose pointee can hold references.

A call's result may point to anything its arguments reach, so functions
need no lifetime annotations: a function may return references derived
from its parameters, and its callers account for that. Generic functions
are checked once with opaque type parameters; a type argument may not
hold an `mref` to memory that holds references. The check is
conservative and applies inside `unsafe` too; raw pointers are not
tracked (dereferencing one needs `unsafe`).

Diagnostics:

- `returns a reference to local `x`, which does not outlive this function`
- `stores a reference to local `x` into memory the caller owns (reachable from a parameter)`
- `stores a reference to local `x` into memory that outlives this function`
- `stores a reference to local `x` in `r`, which outlives it`
- `this call to `f` may store a reference to local `x` ...`
- `type argument `T = ...` holds a writable reference to memory that holds references`

## Prelude Container Fields

Since 1.5 (#208) the fields of prelude structs that hold a raw pointer
(`Vec`, `HashMap`, `Deque`, the regex engine's internals) and of `regex::Regex`
can be read but not written outside the prelude: assignment, `addrm` and
struct literals are errors (`cannot assign to field `len` of `Vec`: its
fields are read-only outside the prelude`), except in `unsafe` code.
`vec::release` leaves the vec empty (null buffer, `len` and `cap` 0).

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
  (since 1.4, #163): where a body would trap, the constant
  is a compile-time error.

## Aliasing and Bitcasts

- Typed references must only access their declared type.
- Bitcasts are performed via `memcpy`‑style lowering to avoid strict‑aliasing UB.
- Unaligned accesses are supported only through explicit unaligned APIs.
