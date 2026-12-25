# Safety

FastC separates **safe** and **unsafe** code. Safe code is prevented from invoking common C undefined behavior by construction or by inserted runtime checks.

## Safe Code Guarantees

In safe code, the transpiler enforces or inserts checks for:

- Null dereference
- Out‑of‑bounds access
- References to locals that would outlive them (escape analysis, since
  1.5; see *Reference lifetimes* below)
- Aliased mutable references: an `mref` is exclusive (since 1.6; see
  *Exclusive `mref`* below)
- Writes to the fields of prelude containers (`Vec`, `HashMap`,
  `regex::Regex`, `crypto::Sha256`) outside the prelude, which every
  prelude function trusts (since 1.5)
- Heap use‑after‑free and double free: a value that owns heap memory has
  one owner (move semantics, since 1.5; see *Ownership* below), and raw
  memory (`mem::*`, raw pointers made from references) needs `unsafe`
- Misaligned loads and stores
- Strict‑aliasing violations
- Unsequenced side effects
- Signed overflow (including `MIN / -1`), division by zero, and invalid
  shift counts; narrow (`u8` / `u16` / `i8` / `i16`) arithmetic is
  computed at its own width, so it never overflows C `int`

Not covered: `unsafe` code and FFI, and leaks (an owner that is never
released). The prelude and runtime are trusted (THREAT_MODEL.md hole
11). `own(T)` is reserved and not implemented. An inserted check aborts
the program when it fails; at V2 and V3 a check proven unreachable is
removed, and the rest stay, even at V3. See
[What proofs guarantee](https://docs.fastc-lang.com/language/what-proofs-guarantee/).

## Ownership

Since 1.5 ( #217, [RFC 0008](rfcs/0008-heap-ownership.md)) a
value that owns heap memory has exactly one owner. Owning types are the
structs with a `rawm` field (`Vec`, `HashMap`, `Deque`, FFI handles), the
socket handles `TcpListener` and `TcpConn`, the types with `impl Drop`,
and everything that holds one of those by value (`Str`, `HashSet`,
`regex::Regex`, `crypto::Sha256`, `CsvReader`, a struct with a `Str`
field, `opt(Vec[i32])`, an array of them). Other values are copied
as before.

- Assigning an owning value, passing it by value, returning it, or putting
  it in a struct, `opt` or `res` **moves** it. The old place can't be used
  (read, borrowed, moved, its fields assigned) until it is assigned a new
  value. A field of a local can be moved on its own (`let items: Vec[i32]
  = bag.items;`); the rest of the struct stays usable, but not the whole.
- An owning value can't be moved out of memory behind a reference
  (`deref(p)`, `p.name` with `p: ref(Person)`), a raw pointer or an array
  element. Use it through the reference, or copy it explicitly.
- `vec::release(addrm(v))`, `str::dispose(addrm(s))` and the other
  release functions consume the local they are given: using it again, or
  releasing it twice, is an error until it is assigned a new value.
  Through a reference a release leaves the value empty, so a later use
  is safe.
- A `let` of a type that implements `Drop` can't be moved (it is dropped
  at the end of its scope), and a `Drop` type can't be a generic type
  argument.
- A generic function that copies values of its type parameter
  (`vec::get`, `hashmap::lookup`, `vec::clone`, `vec::for_each`, or user
  code that does) can't be called with an owning type argument. For
  containers of owning values: `vec::get_clone` / `hashmap::lookup_clone`
  (a copy made by `Clone`; `Str` implements it), `vec::pop` /
  `vec::remove_at` to take an element out, and `vec::release_with(addrm(v),
  str::dispose)` (also `hashset::release_with`, `deque::release_with`,
  `hashmap::release_map_with`) to release the elements with the
  container.
- `mem::alloc`, `mem::resize`, `mem::free_bytes` and `rand::fill_bytes`
  are `unsafe fn`s, and making a raw pointer from a reference
  (`cast(raw(T), addr(x))`) needs `unsafe`. The prelude's C‑string readers
  (`io::println`, `str::from_cstr`, ...) trap on a null pointer.

The check is flow‑sensitive (a value moved on one branch can't be used
after the `if`; a move in a loop body is seen by the next iteration;
`defer` bodies are checked where they run) and applies inside `unsafe`
too, except that `unsafe` code may copy an owning value out of memory
behind a pointer.

Diagnostics:

- `uses `v` after `v` was moved on line N` (also `... was released`)
- `cannot move a `Str` value out of memory behind a reference, which keeps its copy: ...`
- `cannot move `a`: `R` implements `Drop`, so `a` is dropped when its scope ends`
- `` `vec::get` copies values of its type argument `T`, but `T = Str` owns heap memory ``
- `type argument `T = R` of `f` implements `Drop``
- `casting `ref(i32)` to `raw(i32)` requires an unsafe block`

## Reference Lifetimes

Since 1.5 ( #207, [RFC 0007](rfcs/0007-escape-analysis.md)) every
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

## Exclusive `mref`

Since 1.6 (#286, [RFC 0016](rfcs/0016-no-alias-mref.md)) an `mref` is
exclusive. While a call or a local that is still in use holds an `mref`
to a place `x` (or anything derived from it), no other `ref` / `mref` to
`x`, or to anything reachable from `x`, may exist; `ref`s may be shared.
Places are paths (`p`, `p.a`): disjoint fields are separate, an array
index is the whole array. The check reuses the escape analysis's
provenance (what each reference may reach, flow-insensitively, with no
annotations) and is lexical:

- **Calls.** No two arguments of one call (the method receiver
  included), and no two fields of one struct literal, may reach
  overlapping places when either can write through them. Which can write
  is decided by type: a value whose type contains an `mref` can; an
  `mref` passed where the callee expects a `ref` only reads. A
  parameter's references are one region, so `f(p.r, p.w)` with `p:
  ref(H)` is rejected even when `r` and `w` point at different vectors.
- **Bindings.** A new `addr` / `addrm` of a local's storage may not
  conflict with a reference held by another local that is used after
  the statement (later in its scope, in a `defer`, or anywhere in an
  enclosing loop).

Generic bodies can't write through a value of a type parameter, closures
capture only literals (so a lifted closure is an ordinary function), and
calls through function values are checked like direct ones. `unsafe`
blocks and `unsafe fn`s are exempt, and C code is outside the check; both
must keep the rule for the references they create, because the verifier
assumes it (THREAT_MODEL.md). Slices (which view only static data or
memory from `unsafe` code) and raw pointers are outside the rule.

Diagnostics:

- `this call to `f` gets an `mref` to `v` (argument 2 `addrm(v)`) and another reference to it (argument 1 `addr(v)`): an `mref` is exclusive`
- `this struct literal gets an `mref` to `v` (field `out` ...) and another reference to it (...)`
- ``addrm(x)` while `r` still holds a reference to `x` (used again at line N): an `mref` is exclusive`
- ``addr(x)` while `m` holds an `mref` to `x` (used again at line N): an `mref` is exclusive`

## Prelude Container Fields

Since 1.5 (#208) the fields of prelude structs that hold a raw pointer
(`Vec`, `HashMap`, `Deque`, the regex engine's internals), of `regex::Regex`
and of `crypto::Sha256` can be read but not written outside the prelude: assignment, `addrm` and
struct literals are errors (`cannot assign to field `len` of `Vec`: its
fields are read-only outside the prelude`), except in `unsafe` code.
`vec::release` leaves the vec empty (null buffer, `len` and `cap` 0), and
so do `hashmap::release_map`, `hashset::release` and `deque::release`.

## Unsafe Code

Unsafe code is explicitly marked with `unsafe { ... }` and allows:

- Raw pointer dereference
- Pointer arithmetic
- Reinterpretation of bytes as another type
- FFI calls with unchecked invariants
- Making a raw pointer from a reference, and the raw‑memory prelude
  functions (`mem::alloc`, `mem::resize`, `mem::free_bytes`,
  `rand::fill_bytes`), since 1.5
- Copying a value that owns heap memory out of memory behind a pointer
  (a second owner, which the code then answers for)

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

- Integer overflow traps, signed and, since 1.6 (RFC 0033), unsigned: `+ -
  *` whose exact result doesn't fit the type (an unsigned one also below
  0: for `u8` `a = 200`, `b = 100`, `a + b` traps, and so does `b - a`),
  unary `-` (signed at the minimum, unsigned for anything but 0), and `/`
  and `%` of the signed minimum by -1 (`cast(i8, -128) / cast(i8, -1)`).
- Wrapping is explicit: `math::add_wrap_u8(a, b)` is 44 (and `sub_wrap`
  / `mul_wrap` for every integer type), and in a function marked
  `@overflow(wrap)` unsigned `+ - *` and `-x` wrap modulo 2^N. `~` and
  unsigned `<<` (the bits shifted out are dropped) never trap.
- Division and remainder by zero trap.
- Shift counts outside `[0, width)` trap, and so does a signed `<<` whose
  value (`x * 2^n`) doesn't fit the type. `>>` of a negative value is
  arithmetic (it shifts in the sign bit).
- Bitwise `& | ^` never overflow.
- The same checks run inside `unsafe` blocks (#336), where no proof
  removes them; a wrapping narrow result wraps at its width.
- `const` initializers follow the same rules, evaluated at compile time
  (since 1.4, #163): where a body would trap, the constant
  is a compile-time error.

## Aliasing and Bitcasts

- Typed references must only access their declared type.
- Bitcasts are performed via `memcpy`‑style lowering to avoid strict‑aliasing UB.
- Unaligned accesses are supported only through explicit unaligned APIs.
