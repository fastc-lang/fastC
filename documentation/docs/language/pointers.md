# Pointers

FastC has four pointer types with different safety guarantees.

## Pointer Types Overview

| Type | Mutable | Safe | Use Case |
|------|---------|------|----------|
| `ref(T)` | No | Yes | Read-only access |
| `mref(T)` | Yes | Yes | Read-write access |
| `raw(T)` | No | No | C interop (const) |
| `rawm(T)` | Yes | No | C interop (mutable) |

## Safe Pointers

### ref(T) - Immutable Reference

Read-only pointer that cannot be null. `addr(x)` creates one:

```fastc
fn print_value(r: ref(i32)) -> void {
    let value: i32 = deref(r);
    // Cannot modify through r
    io::print_int(value);
}

fn main() -> i32 {
    let x: i32 = 42;
    print_value(addr(x));
    return 0;
}
```

### mref(T) - Mutable Reference

Read-write pointer that cannot be null. `addrm(x)` creates one:

```fastc
fn increment(r: mref(i32)) -> void {
    deref(r) = deref(r) + 1;
}

fn main() -> i32 {
    let x: i32 = 10;
    increment(addrm(x));
    // x is now 11
    return x - 11;
}
```

## addr() and addrm() - Taking Addresses

`addr(x)` gives a `ref(T)` and `addrm(x)` a `mref(T)`:

<!-- doc-test: fragment -->
```fastc
let x: i32 = 42;
let r: ref(i32) = addr(x);
let m: mref(i32) = addrm(x);
```

`addr` never gives a mutable reference:

<!-- doc-test: expect-error "expected `mref(i32)`, got `ref(i32)`" fragment -->
```fastc
let x: i32 = 42;
let m: mref(i32) = addr(x);
```

The other way round is fine (*since 1.6*): an `mref(T)` is accepted where
a `ref(T)` is expected, as C converts a `T *` to a `const T *`. A function
that fills `out: mref(Vec[u8])` can read its length with
`vec::len(out)` and pass `out` to read-only helpers:

<!-- doc-test: fragment -->
```fastc
let v: Vec[u8] = vec::new(cast(u8, 0));
let m: mref(Vec[u8]) = addrm(v);
vec::push(m, 1);
let n: usize = vec::len(m);
```

This conversion applies to the reference you pass. The types inside a
writable slot or a callback must still match exactly. A callback that
expects `mref(T)` cannot stand in for one that accepts `ref(T)`.
The fields of a value behind a `ref` remain read-only, including when
you write `deref` explicitly. Use an `mref` parameter if the helper
needs to update a field or take its mutable address.

### A reference can't outlive its value

*Since 1.5.* A reference to a local may be passed down to
calls, stored in other locals of the same or an inner scope, and read,
but it can't leave the local's scope: returning it, storing it through a
parameter's `mref`, or keeping it in a local of an outer scope is an
error. A function may return a reference it was given, or one into
what it was given:

<!-- doc-test: expect-error "returns a reference to local `x`" -->
```fastc
fn first(p: ref(arr(i32, 4))) -> ref(i32) {
    return addr(at(deref(p), 0));   // fine: points into the caller's array
}

fn dangling() -> ref(i32) {
    let x: i32 = 1;
    return addr(x);                 // error: `x` ends with this function
}

fn main() -> i32 {
    return deref(dangling());
}
```

See [Safety](../reference/safety.md#how-long-references-live) for the
full rule.

### An `mref` is exclusive

*Since 1.6.* While an `mref` to a value is in use (passed to a call, or
held by a local that is used later), no other reference to that value or
to anything inside it may exist; `ref`s may be shared. Disjoint fields
may be borrowed separately:

<!-- doc-test: expect-error "exclusive" -->
```fastc
fn swap(a: mref(i32), b: mref(i32)) -> void {
    let t: i32 = deref(a);
    deref(a) = deref(b);
    deref(b) = t;
}

fn main() -> i32 {
    let x: i32 = 1;
    swap(addrm(x), addrm(x));   // error: both are `x`
    return x;
}
```

Copy first when a call needs to read what it changes:
`let c = vec::clone(addr(v)); vec::extend(addrm(v), addr(c));`. See
[Safety](../reference/safety.md#an-mref-is-exclusive) for the full rule.

## deref() - Dereferencing

Use `deref()` to access the pointed-to value:

<!-- doc-test: fragment -->
```fastc
let x: i32 = 42;
let r: ref(i32) = addr(x);

// Reading
let value: i32 = deref(r);

let y: i32 = 0;
let m: mref(i32) = addrm(y);

// Writing (mref only)
deref(m) = 100;
```

## Raw Pointers

Raw pointers are for C interoperability. Creating one is safe (with
`cast`); dereferencing or indexing one needs an `unsafe` block or an
`unsafe fn`.

### raw(T) - Raw Immutable Pointer

```fastc
unsafe fn read_raw(p: raw(i32)) -> i32 {
    return deref(p);
}
```

### rawm(T) - Raw Mutable Pointer

```fastc
unsafe fn write_raw(p: rawm(i32), value: i32) -> void {
    deref(p) = value;
}
```

### Using Raw Pointers

```fastc
fn main() -> i32 {
    let x: i32 = 42;

    unsafe {
        // Making a raw pointer from a reference needs `unsafe` (since 1.5).
        let p: rawm(i32) = cast(rawm(i32), addrm(x));
        deref(p) = 100;
    }

    return x - 100;  // x is now 100
}
```

Dereferencing it outside `unsafe` is rejected:

<!-- doc-test: expect-error "dereference of raw pointer requires unsafe block" fragment -->
```fastc
let p: raw(i32) = null(raw(i32));
let v: i32 = deref(p);
```

So is making one from a reference (since 1.5): a raw pointer has no
lifetime and no bounds, so only `unsafe` code may create one from a
`ref` or `mref`.

<!-- doc-test: expect-error "casting `ref(i32)` to `raw(i32)` requires an unsafe block" fragment -->
```fastc
let x: i32 = 1;
let p: raw(i32) = cast(raw(i32), addr(x));
```

### Null Raw Pointers

`null(raw(T))` and `null(rawm(T))` are null raw pointers of the written
type (since 1.4, [#176](https://github.com/fastc-lang/fastC/issues/176)).
Use them to check what C returns and to pass NULL to C. Creating and
comparing them needs no `unsafe`:

```fastc
fn is_set(p: raw(i32)) -> bool {
    return (p != null(raw(i32)));
}

fn main() -> i32 {
    let x: i32 = 7;
    let p: raw(i32) = null(raw(i32));
    unsafe {
        p = cast(raw(i32), addr(x));
    }
    if (is_set(p) && !is_set(null(raw(i32)))) {
        return 0;
    }
    return 1;
}
```

Only raw pointer types have a null: `null(ref(T))` and `null(i32)` are
type errors. `null` is not a keyword, so a variable named `null` still
works. The verifier doesn't model pointers, so a contract such as
`@requires(p != null(raw(i32)))` is always checked at runtime, never
proven. See [Calling C](../c-interop/calling-c.md#null).

## Pointer Arithmetic

There is no pointer arithmetic: `p + 1` on a raw pointer is a type
error. Index a raw pointer with `at(p, i)` inside `unsafe`; the index is
not bounds-checked:

```fastc
unsafe fn array_access(base: rawm(i32), index: usize) -> i32 {
    return at(base, index);
}
```

## Common Patterns

### Out Parameters

```fastc
fn get_dimensions(width: mref(i32), height: mref(i32)) -> void {
    deref(width) = 800;
    deref(height) = 600;
}

fn main() -> i32 {
    let w: i32 = 0;
    let h: i32 = 0;
    get_dimensions(addrm(w), addrm(h));
    if ((w == 800) && (h == 600)) {
        return 0;
    }
    return 1;
}
```

### Modifying Struct Fields

```fastc
struct Point {
    x: i32,
    y: i32,
}

fn move_point(p: mref(Point), dx: i32, dy: i32) -> void {
    deref(p).x = deref(p).x + dx;
    deref(p).y = deref(p).y + dy;
}
```

### Swapping Values

```fastc
fn swap(a: mref(i32), b: mref(i32)) -> void {
    let temp: i32 = deref(a);
    deref(a) = deref(b);
    deref(b) = temp;
}

fn main() -> i32 {
    let x: i32 = 1;
    let y: i32 = 2;
    swap(addrm(x), addrm(y));
    if ((x == 2) && (y == 1)) {
        return 0;
    }
    return 1;
}
```

### Optional Pointers

References are never null. For "a reference or nothing", wrap it in
`opt`:

```fastc
fn find_element(data: ref(arr(i32, 4)), target: i32) -> opt(ref(i32)) {
    for (let i: usize = cast(usize, 0); i < cast(usize, 4); i = i + cast(usize, 1)) {
        if (at(deref(data), i) == target) {
            return some(addr(at(deref(data), i)));
        }
    }
    return none(ref(i32));
}
```

## C Interoperability

### Passing Pointers to C, and Receiving Them

An `extern "C"` block declares C functions. Declare them `unsafe fn`
so that every call has to sit in an `unsafe` block, where a reviewer
can see it (a plain `fn` in an `extern` block can be called from safe
code):

```fastc
extern "C" {
    unsafe fn memset(dest: rawm(u8), value: i32, count: usize) -> rawm(u8);
    unsafe fn strlen(s: raw(u8)) -> usize;
}

fn zero_memory(buffer: rawm(u8), size: usize) -> void {
    unsafe {
        discard(memset(buffer, 0, size));
    }
}

fn main() -> i32 {
    let n: usize = cast(usize, 0);
    unsafe {
        n = strlen(cstr("hello"));
    }
    return cast(i32, n) - 5;
}
```

At the default safety level the Power of 10 checks reject calls to C
allocators such as `malloc` and `free` (rule P10-003); use the
prelude's `mem::alloc` / `mem::free_bytes`, or build with
`--safety-level relaxed`. See [Unsafe Code](unsafe.md) and
[Calling C](../c-interop/calling-c.md).

## Generated C Code

| FastC | C |
|-------|---|
| `ref(T)` | `const T*` |
| `mref(T)` | `T*` |
| `raw(T)` | `const T*` |
| `rawm(T)` | `T*` |

The difference between ref/raw is semantic - both compile to the same C type, but ref has safety guarantees enforced by FastC.

## Best Practices

1. **Prefer ref/mref** - Use safe pointers when possible
2. **Minimize unsafe** - Keep unsafe blocks small
3. **Document unsafe** - Explain why unsafe is needed
4. **Use opt for "maybe a pointer"** - `opt(ref(T))` instead of a null pointer
5. **Use `at()` for indexing** - Slices and arrays are bounds-checked; raw pointers are not

## See Also

- [Unsafe Code](unsafe.md) - Working with raw pointers
- [Arrays & Slices](arrays-slices.md) - Safe collection access
- [C Interoperability](../c-interop/calling-c.md) - FFI with pointers
