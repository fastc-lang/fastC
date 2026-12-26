# Safety Guarantees

This page lists what safe fastC code checks, and where those checks stop.
The precise statement of every guarantee, and of the known holes, is the
[threat model](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md);
when this page and the threat model disagree, the threat model is right.
What each kind of proof adds on top of these checks (which checks it
removes, what a V3 build or `@panics(never)` establishes) is in
[What proofs guarantee](../language/what-proofs-guarantee.md).
For safety-critical style rules, see [Power of 10](power-of-10.md).

## Overview

| Error type | What fastC does |
|------------|-----------------|
| Null pointer dereference | `ref(T)` / `mref(T)` come from `addr` / `addrm` of a value; "maybe absent" is `opt(T)`; raw pointers need `unsafe` to dereference |
| Buffer overflow | `at()` on slices and arrays is bounds-checked; a failed check traps |
| Integer overflow (signed, and unsigned since 1.6), division by zero | Checked; a failed check traps. Wrapping is explicit: `math::add_wrap_u32`, `@overflow(wrap)` |
| Uninitialized locals | Every `let` needs an initialiser |
| Type confusion | Static typing; numeric conversions are explicit with `cast` |
| Dangling references to locals | Rejected at compile time since 1.5: a reference to a local can't outlive it (see [How long references live](#how-long-references-live)) |
| Aliased mutable references | Rejected at compile time since 1.6: an `mref` is exclusive, so no call gets an `mref` beside another reference to the same value (see [An `mref` is exclusive](#an-mref-is-exclusive)) |
| Use after free, double free of heap memory | Rejected at compile time since 1.5 in safe code: a value that owns heap memory has one owner (moves), a release consumes it, and raw memory needs `unsafe` (see [Ownership](#ownership)). The prelude and runtime are trusted |

A failed check calls `fc_trap()`, which prints a message and aborts. At
verification levels V2 and V3 a check the compiler has proven can never
fail is removed from the C; see [`fastc prove`](../cli/prove.md). Since
1.6 a V3 build fails while any such check in V3 code is not proven, so
V3 code keeps no runtime trap (except calls into C, allocation and stack
depth; `allow_runtime_checks = true` relaxes this, visibly).

## Safe vs Unsafe Code

### Safe Code

By default, fastC code is safe. Indexing is bounds-checked at runtime:

```fastc
fn first(values: slice(i32)) -> i32 {
    return at(values, cast(usize, 0));  // traps if `values` is empty
}
```

Safe code cannot:

- dereference a raw pointer (`raw(T)`, `rawm(T)`)
- call a function declared `unsafe fn`, or any foreign function declared
  in an `extern` block (written `fn` or `unsafe fn`)
- cast an integer to a pointer, or (since 1.5) a reference to a raw
  pointer

Before 1.4 a plain `fn` in an `extern` block could be called from safe
code ([#167](https://github.com/fastc-lang/fastC/issues/167)). Casts between raw pointer types (`cast(raw(u8), p)`)
are allowed in safe code; dereferencing the result is not. Since 1.5
(#217) making a raw pointer from a reference (`cast(raw(i32), addr(x))`)
needs `unsafe` too: safe prelude functions read the C strings they are
given, and a raw pointer made from a reference has no bounds.

### Unsafe Code

Unsafe code is explicitly marked, as a function or a block:

```fastc
unsafe fn read_raw(p: raw(i32)) -> i32 {
    return deref(p);  // allowed: inside an unsafe fn
}

fn read_twice(p: raw(i32)) -> bool {
    unsafe {
        let first: i32 = read_raw(p);
        let second: i32 = deref(p);
        return ((first == 21) && (second == first));
    }
}

fn main() -> i32 {
    let x: i32 = 21;
    let p: raw(i32) = null(raw(i32));
    unsafe {
        p = cast(raw(i32), addr(x));
    }
    if (read_twice(p)) {
        return 0;
    }
    return 1;
}
```

Without the `unsafe` block, the dereference is rejected:

<!-- doc-test: expect-error "dereference of raw pointer requires unsafe block" -->
```fastc
fn use_raw(p: raw(i32)) -> i32 {
    return deref(p);
}

fn main() -> i32 {
    return 0;
}
```

## References

### Read-only references (`ref(T)`)

```fastc
fn read_value(r: ref(i32)) -> i32 {
    return deref(r);
}

fn main() -> i32 {
    let x: i32 = 42;
    return (read_value(addr(x)) - 42);
}
```

A `ref` can't be null in safe code (it is made with `addr`), and writing
through it is a type error ("cannot assign through a `ref`: it is
read-only").

### Mutable references (`mref(T)`)

```fastc
fn set_answer(m: mref(i32)) -> void {
    deref(m) = 42;
}

fn main() -> i32 {
    let x: i32 = 0;
    set_answer(addrm(x));
    return (x - 42);
}
```

### An `mref` is exclusive

*Since 1.6, [#286](https://github.com/fastc-lang/fastC/issues/286).*
While a call or a local that is still in use holds an `mref` to a value,
no other reference to that value, or to anything inside it, may exist.
`ref`s may be shared. The compiler rejects:

- one call that gets an `mref` and another reference to the same place:
  `f(addr(v), addrm(v))`, `swap(addrm(x), addrm(x))`, `f(m, m)` with an
  `mref` `m`, `vec::extend(addrm(v), addr(v))`, an `mref` to a struct
  beside a reference to one of its fields, or a reference that reaches
  the place through a local, a struct field or a call's result;
- the same in the fields of one struct literal;
- a new `addr` / `addrm` that conflicts with a reference a local still
  holds, when that local is used later (or in a later iteration of an
  enclosing loop).

<!-- doc-test: expect-error "exclusive" -->
```fastc
fn add_twice(dst: mref(i32), src: ref(i32)) -> void {
    deref(dst) = deref(dst) + deref(src);
    deref(dst) = deref(dst) + deref(src);
}

fn main() -> i32 {
    let x: i32 = 1;
    add_twice(addrm(x), addr(x));   // error: `dst` and `src` are both `x`
    return x;
}
```

Disjoint fields may be borrowed separately, two `ref`s to one value are
fine, and so is passing an `mref` on, or a value read from a container
while it is changed:

```fastc
struct P {
    a: i32,
    b: i32,
}

fn add(dst: mref(i32), src: ref(i32)) -> void {
    deref(dst) = math::add_sat_i32(deref(dst), deref(src));
}

fn main() -> i32 {
    let p: P = P { a: 1, b: 2 };
    add(addrm(p.a), addr(p.b));            // disjoint fields
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 5);
    vec::push(addrm(v), vec::get(addr(v), 0));   // the value is read first
    let n: i32 = cast(i32, vec::len(addr(v)));
    vec::release(addrm(v));
    if (p.a != 3) || (n != 2) { return 1; }
    return 0;
}
```

To fix a rejection, pass only the `mref` (the callee can read through it
too), copy what the other argument needs first (`let n =
vec::len(addr(v));`, `let c = vec::clone(addr(v));`), or finish using a
reference before taking an `mref` to the same value. `unsafe` blocks and
`unsafe fn`s are exempt, and must keep the rule themselves: the verifier
assumes it everywhere. Raw pointers and slices are outside the rule.

What the rule buys: two parameters of a function, one of them an `mref`,
never reach the same memory, so the verifier tracks a `ref(Vec[T])`
parameter's length across writes to `mref` parameters (see
[`fastc prove`](../cli/prove.md)). The design is
[RFC 0016](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0016-no-alias-mref.md).

### How long references live

*Since 1.5, [#207](https://github.com/fastc-lang/fastC/issues/207).*
A reference to a local can't outlive the local. The compiler rejects a
reference to a local (or to a by-value parameter, which is a local of
the callee) that is returned, also inside a struct, `opt` or `res`:

<!-- doc-test: expect-error "returns a reference to local `x`" -->
```fastc
fn broken() -> ref(i32) {
    let x: i32 = 7;
    return addr(x);
}

fn main() -> i32 {
    return deref(broken());
}
```

It also rejects one stored where it would outlive the local: through a
parameter's `mref` (`h.r = addr(x)` with `h: mref(H)`), into a local
declared in an enclosing scope, or into a `Vec` that outlives it:

<!-- doc-test: expect-error "stores a reference to local `y` in `r`, which outlives it" -->
```fastc
fn main() -> i32 {
    let a: i32 = 1;
    let r: ref(i32) = addr(a);
    if (a == 1) {
        let y: i32 = 9;
        r = addr(y);      // `y` ends with the `if` block
    }
    return deref(r);
}
```

Returning a reference that came from a parameter is fine, and needs no
annotation. A caller treats the result of a call as pointing into
whatever it passed, so it can't return that result if it passed a
reference to one of its own locals:

```fastc
struct Pair {
    a: i32,
    b: i32,
}

fn larger(p: ref(Pair)) -> ref(i32) {
    if (p.a > p.b) {
        return addr(p.a);
    }
    return addr(p.b);
}

fn main() -> i32 {
    let p: Pair = Pair { a: 3, b: 5 };
    if (deref(larger(addr(p))) == 5) {
        return 0;
    }
    return 1;
}
```

The rule is conservative: the analysis doesn't know which argument a
result came from, or which branch ran. When it rejects correct code,
return the value instead of a reference, take the storage from the
caller as an `mref` parameter, or declare the local in the outer scope.
`unsafe` code is checked the same way; a raw pointer made from a
reference (`cast(raw(T), addr(x))`) is not tracked, but dereferencing it
needs `unsafe`. The design is
[RFC 0007](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0007-escape-analysis.md).

### Raw pointers (`raw(T)`, `rawm(T)`)

Raw pointers may be null or dangling. Dereferencing one requires
`unsafe`, as above. A null raw pointer is written `null(raw(T))` /
`null(rawm(T))` (since 1.4); compare against it before dereferencing a
pointer C returned.

## Optional Type Safety

`opt(T)` makes absence explicit; the value is only reachable through
`if let some(...)`, `unwrap_or` and similar:

```fastc
fn find_positive(a: i32, b: i32) -> opt(i32) {
    if (a > 0) {
        return some(a);
    }
    if (b > 0) {
        return some(b);
    }
    return none(i32);
}

fn main() -> i32 {
    if let some(v) = find_positive(-1, 5) {
        return (v - 5);
    }
    return 1;
}
```

## Type Safety

All variables have explicit types, and there are no implicit numeric
conversions:

<!-- doc-test: expect-error "type mismatch: expected `i32`, got `f64`" -->
```fastc
fn main() -> i32 {
    let y: f64 = 3.14;
    let z: i32 = y;  // rejected: type mismatch
    return z;
}
```

`cast(T, x)` converts explicitly, with C's conversion rules (a negative
`i32` cast to `u32` wraps):

<!-- doc-test: fragment -->
```fastc
let i: i32 = 42;
let u: u32 = cast(u32, i);
```

## Initialization

Every `let` needs an initialiser; `let y: i32;` is a parse error. A struct
literal must give every field exactly once: leaving one out is an error
(before 1.4 the field was silently zero-filled,
[#191](https://github.com/fastc-lang/fastC/issues/191)).

<!-- doc-test: expect-error "missing field `y` in struct literal of `Point`" -->
```fastc
struct Point { x: f64, y: f64 }

fn main() -> i32 {
    let p: Point = Point { x: 1.0 };
    return cast(i32, p.y);
}
```

<!-- doc-test: fragment -->
```fastc
let x: i32 = 0;
```

## Error Handling

`res(T, E)` carries either a value or an error, and the value is only
reachable after checking which:

```fastc
enum ParseError {
    Empty,
    Negative,
}

fn check_count(n: i32) -> res(i32, ParseError) {
    if (n < 0) {
        return err(ParseError_Negative);
    }
    return ok(n);
}

fn main() -> i32 {
    if let ok(v) = check_count(3) {
        return (v - 3);
    } else err(e) {
        return 1;
    }
}
```

See [Results](../language/results.md).

## Memory

Locals live on the stack and are freed when their function returns. Heap
memory comes from the prelude (`Vec`, `Str`, `HashMap`, and `mem::alloc`
in `unsafe` code) or from C through FFI, and is freed explicitly
(`vec::release`, `str::dispose`, `defer`). Since 1.5:

- the fields of `Vec`, `HashMap`, `Deque`, `regex::Regex` and
  `crypto::Sha256` are read-only outside the prelude: `v.len = n`,
  `addrm(v.len)` and a `Vec { ... }` literal are errors (except in
  `unsafe` code), because every `vec::` function trusts them to describe
  the buffer ([#208](https://github.com/fastc-lang/fastC/issues/208)).
  Reading them (`v.len`) is fine;
- a value that owns heap memory has one owner
  ([#217](https://github.com/fastc-lang/fastC/issues/217),
  [RFC 0008](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0008-heap-ownership.md)):
  see *Ownership* below;
- `mem::alloc`, `mem::resize`, `mem::free_bytes` and `rand::fill_bytes`
  are `unsafe fn`s, and making a raw pointer from a reference needs
  `unsafe`.

<!-- doc-test: expect-error "cannot assign to field `len` of `Vec`" -->
```fastc
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    v.len = cast(usize, 100);
    return 0;
}
```

### Ownership

A value of an **owning** type has exactly one owner. Owning types are the
structs with a `rawm` field (`Vec`, `HashMap`, `Deque`, an FFI handle),
the types with `impl Drop`, and anything holding one of those by value:
`Str`, `HashSet`, `regex::Regex`, `crypto::Sha256`, a struct with a `Str`
field, `opt(Vec[i32])`. Integers, enums, references, raw pointers and
structs made of them are copied as before.

Assigning an owning value, passing it by value, returning it, or putting
it in a struct, `opt` or `res` moves it, and the old place can't be used
until it is assigned again:

<!-- doc-test: expect-error "uses `v` after `v` was moved" -->
```fastc
fn total(v: Vec[i32]) -> i32 {
    let t: i32 = 0;
    let i: usize = cast(usize, 0);
    while (i < vec::len(addr(v))) {
        t = (t + vec::get(addr(v), i));
        i = (i + cast(usize, 1));
    }
    vec::release(addrm(v));
    return t;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    let t: i32 = total(v);              // moves `v` into `total`
    return cast(i32, vec::len(addr(v)));  // error
}
```

Lend a value instead of moving it: `total(addr(v))` with a `ref(Vec[i32])`
parameter. Copy it explicitly with `vec::clone(addr(v))` or
`str::clone_str(addr(s))`. A release consumes a local, so a use after
`vec::release(addrm(v))` (or a second release) is an error too; assign
`v` a new value to reuse the name. Through a reference the compiler can't
see the owner, and a release leaves the value empty instead, so a later
use reads an empty value, never freed memory.

An owning value can't be moved out of memory behind a reference (`deref(p)`,
`p.name` for `p: ref(Person)`) or out of an array element: that memory
keeps its copy. Generic functions that copy their elements (`vec::get`,
`hashmap::lookup`, `vec::for_each`, `vec::clone`) can't be used with an
owning element type; for a `Vec[Str]` read an element with
`vec::get_clone` (a copy you own), take it out with `vec::pop`, and free
the vec with `vec::release_with(addrm(v), str::dispose)`:

<!-- doc-test: run-stdout -->
```fastc
fn main() -> i32 {
    let s: Str = str::from_cstr(cstr("alpha beta"));
    let words: Vec[Str] = str::split(addr(s), cast(u8, 32));
    print_second(addr(words));
    vec::release_with(addrm(words), str::dispose);
    str::dispose(addrm(s));
    return 0;
}

fn print_second(words: ref(Vec[Str])) -> void {
    if (deref(words).len > cast(usize, 1)) {
        let second: Str = vec::get_clone(words, cast(usize, 1));
        str::write_line(addr(second));
        str::dispose(addrm(second));
    }
}
```

```text
beta
```

fastC does not check leaks: an owner that is never released leaks its
memory, which is not a safety violation. The prelude itself does not
leak: an empty `Vec`, `Str` or `Deque` owns no buffer (since 1.6,
[#269](https://github.com/fastc-lang/fastC/issues/269)), so the seed of
`vec::new(str::make())` costs nothing, and `fs::list_dir` and
`str::split` return only memory the caller releases.
Direct calls to C allocators (`malloc`, `free`, ...) are also rejected by
the [Power of 10](power-of-10.md) Rule 3 check at the default safety level,
wherever the call appears in an expression (since 1.4 also inside
`cast(...)`, call arguments and operands,
[#173](https://github.com/fastc-lang/fastC/issues/173)).

## Safety Boundaries

### Extern functions

Foreign functions have no contracts and no capability checks, and the
compiler trusts their declared signatures. Declare them `unsafe fn` so
every call sits in a visible `unsafe` block:

```fastc
extern "C" {
    unsafe fn abs(x: i32) -> i32;
}

fn magnitude(x: i32) -> i32 {
    unsafe {
        return abs(x);
    }
}

fn main() -> i32 {
    if (magnitude(-3) == 3) {
        return 0;
    }
    return 1;
}
```

Since 1.4 variadic C functions such as `printf` can be declared with
`...`; what C does with the arguments (whether the format string
matches them) is not checked by fastC. See
[Calling C](../c-interop/calling-c.md#variadic-functions).

## What fastC Does Not Guarantee

- **In `unsafe` code and FFI:** raw pointers may be null or dangling, and
  pointer arithmetic is unchecked.
- **Anywhere:** aliasing and leaks are not checked, a copy of a `Vec`
  (or `HashMap`, `Str`) can outlive a release of the original, and there
  is no thread-safety analysis. References to locals can't escape since
  1.5.
- **`@overflow(wrap)` functions and `math::*_wrap_*`** wrap unsigned arithmetic modulo 2^N on purpose (since 1.6, RFC 0033); everywhere else unsigned overflow traps.

## Best Practices

1. **Minimize unsafe code** - Keep unsafe blocks small
2. **Wrap unsafe in safe APIs** - Hide unsafe details
3. **Use opt(T) for nullable values** - Not raw pointers
4. **Use res(T, E) for errors** - Not sentinel values
5. **Prefer slices over raw pointers** - Bounds checking
6. **Keep one owner per `Vec`** - Pass it by `ref` / `mref`, don't copy it

## Runtime Traps

`fc_trap()` is called when a runtime check fails:

- an out-of-bounds `at()`
- integer overflow (signed, and since 1.6 unsigned, outside
  `@overflow(wrap)` functions), division or remainder by zero, `MIN / -1`,
  and out-of-range shift counts
- a contract (`@requires`, `@ensures`), `@assert`, `@invariant` or
  refinement check that was not proven

It prints a one-line message and aborts; see [Runtime](runtime.md).

## Function annotations

Three annotations add call-graph checks (see
[Annotations](../language/annotations.md)):

| Annotation | Rejects a function that reaches (through its calls) |
|------------|------------|
| `@panics(never)` | any trap that may be reachable: an explicit trap call, an unproven safety check (overflow, bounds, division, shift), an unproven contract or call-site check, a callee that is not `@panics(never)`, or a library function that may trap. Since 1.5; see [Annotations](../language/annotations.md) |
| `@panics(no_explicit)` | an explicit trap call (`abort`, `exit`, `panic`, `fc_trap`): the 1.4 meaning of `@panics(never)`. Implicit traps are not covered |
| `@purity(pure)` | the allocator, any function in the prelude's `mod io` (the standard streams), or any function that takes a capability (`Cap*` or `Caps`) parameter. The last two are derived from the program, so every prelude I/O function is covered (since 1.4; before, a fixed list missed most of them, [#195](https://github.com/fastc-lang/fastC/issues/195)) |
| `@noalloc` | the heap allocator (`mem::alloc`, `malloc`, ...) |

The checks follow calls transitively: except under `@panics(never)`,
calling an unannotated helper is fine as long as the helper doesn't
reach one of those functions. Other annotations (`@mem`, `@complexity`, the other
`@panics` and `@purity` forms) are recorded for tools and reviewers but
not enforced.

## Module headers

Modules may declare `//!` headers (`@owns`, `@arch`, `@depends`, ...).
When they do, the compiler checks that each `@owns` namespace has one
owner, that every `use` names a module listed in `@depends`, and that
`@arch` layering is respected. See [Modules](../language/modules.md).

## Comparison with C

| C problem | fastC |
|-----------|-------|
| `NULL` dereference | `ref` / `opt(T)` in safe code; raw pointers only in `unsafe` |
| Buffer overflow | `at()` with a bounds check |
| Uninitialized variables | Mandatory initialisers |
| Signed overflow UB, silent unsigned wraparound | Traps (at V2/V3, a check proven unreachable is removed); wrapping only where asked for (`@overflow(wrap)`, `math::*_wrap_*`) |
| Dangling pointers to locals | Rejected at compile time (since 1.5) |
| Use after free of heap memory | Rejected in safe code (since 1.5): one owner per buffer, releases consume |
| Memory leaks | Not checked; explicit `release` / `dispose` / `defer` |

## See Also

- [Power of 10 Rules](power-of-10.md) - NASA/JPL safety-critical coding rules
- [Certification & AI](certification.md) - Compliance reports for CI/CD and AI agents
- [Annotations](../language/annotations.md) - `@panics` / `@purity` / `@mem` / `@complexity`
- [Modules](../language/modules.md) - Module graph and headers
- [Unsafe Code](../language/unsafe.md) - Using unsafe blocks
- [Optionals](../language/optionals.md) - Safe null handling
- [Results](../language/results.md) - Safe error handling
- [Runtime](runtime.md) - Trap handler details
- [What proofs guarantee](../language/what-proofs-guarantee.md) - What each proof establishes, and its limits

