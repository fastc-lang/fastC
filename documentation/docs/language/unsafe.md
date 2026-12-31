# Unsafe Code

FastC is safe by default, but provides `unsafe` for low-level operations.

## What Unsafe Enables

Inside an `unsafe` block or an `unsafe fn`, you can:

- Dereference raw pointers (`raw(T)`, `rawm(T)`) and index them with `at()`
- Call `unsafe fn`s, including C functions declared `unsafe fn` in an
  `extern "C"` block (a plain `fn` there can be called from safe code,
  so declare foreign functions `unsafe fn`)

Code inside `unsafe` loses one runtime safety check: `at()` on a slice
or array is not bounds-checked, so an index out of range is undefined
behaviour in C. Keep that in mind when deciding what goes inside the
block. Arithmetic keeps its checks (since 1.6, #336; before, signed
overflow, division by zero and shifts were unchecked there, which is
undefined behaviour in C): a signed overflow, a division by zero or a
bad shift count traps, as in safe code.

## Unsafe Blocks

```fastc
fn example() -> i32 {
    let x: i32 = 42;

    unsafe {
        // Can make a raw pointer from a reference, and dereference it
        let ptr: rawm(i32) = cast(rawm(i32), addrm(x));
        deref(ptr) = 100;
    }

    // Outside unsafe: safe code only
    return x;
}
```

`unsafe { ... }` is a statement, not an expression: it has no value.
Assign to a variable declared before it to get a result out.

## Unsafe Functions

Declare functions that require unsafe context:

```fastc
unsafe fn dangerous_read(ptr: raw(i32)) -> i32 {
    return deref(ptr);
}

unsafe fn dangerous_write(ptr: rawm(i32), value: i32) -> void {
    deref(ptr) = value;
}
```

### Calling Unsafe Functions

```fastc
unsafe fn dangerous_read(ptr: raw(i32)) -> i32 {
    return deref(ptr);
}

unsafe fn dangerous_write(ptr: rawm(i32), value: i32) -> void {
    deref(ptr) = value;
}

fn main() -> i32 {
    let x: i32 = 42;

    unsafe {
        let value: i32 = dangerous_read(cast(raw(i32), addr(x)));
        if (value != 42) {
            return 1;
        }
        dangerous_write(cast(rawm(i32), addrm(x)), 43);
    }

    if (x == 43) {
        return 0;
    }
    return 1;
}
```

Calling one outside `unsafe` is rejected:

<!-- doc-test: expect-error "call to unsafe function requires unsafe block" -->
```fastc
unsafe fn dangerous_read(ptr: raw(i32)) -> i32 {
    return deref(ptr);
}

fn main() -> i32 {
    let x: i32 = 42;
    return dangerous_read(cast(raw(i32), addr(x)));
}
```

## Safe Wrappers

Wrap unsafe operations in safe APIs that check what the unsafe code
assumes:

```fastc
// Unsafe low-level function: no bounds check on a raw pointer.
unsafe fn raw_get(ptr: raw(i32), index: usize) -> i32 {
    return at(ptr, index);
}

// Safe wrapper: the caller states the length, and the wrapper checks it.
fn safe_get(ptr: raw(i32), len: usize, index: usize) -> opt(i32) {
    if (index >= len) {
        return none(i32);
    }
    let v: i32 = 0;
    unsafe {
        v = raw_get(ptr, index);
    }
    return some(v);
}
```

The wrapper is only as good as the `len` its caller passes. For C
libraries, [Calling C](../c-interop/calling-c.md) shows how to state
such assumptions as contracts.

## Common Use Cases

### Memory Allocation

The prelude's `mem` module allocates and frees bytes. Its functions are
`unsafe fn`s (since 1.5, #217): the result is a raw pointer, and freeing
one something else still uses is a use-after-free:

```fastc
fn main() -> i32 {
    unsafe {
        let p: rawm(u8) = mem::alloc(cast(usize, 16));
        at(p, cast(usize, 0)) = cast(u8, 7);
        mem::free_bytes(p);
    }
    return 0;
}
```

At the default safety level, calls to C allocators declared in an
`extern` block (`malloc`, `free`, ...) are rejected by the Power of 10
check P10-003; `--safety-level relaxed` turns it off.

### Type Punning

`cast` converts between raw pointer types:

```fastc
unsafe fn reinterpret_as_bytes(value: raw(i32)) -> raw(u8) {
    return cast(raw(u8), value);
}

fn low_byte(x: i32) -> u8 {
    let b: u8 = cast(u8, 0);
    unsafe {
        let src: raw(u8) = reinterpret_as_bytes(cast(raw(i32), addr(x)));
        b = at(src, cast(usize, 0));
    }
    return b;
}
```

The result depends on the target's byte order. Casting an integer to a
pointer is rejected ("cannot cast `usize` to `raw(u8)`"), so
memory-mapped I/O at a fixed address has to be done in C.

### FFI Calls

```fastc
extern "C" {
    unsafe fn strlen(s: raw(u8)) -> usize;
    unsafe fn memcpy(dest: rawm(u8), src: raw(u8), n: usize) -> rawm(u8);
}

fn string_length(s: raw(u8)) -> usize {
    let n: usize = cast(usize, 0);
    unsafe {
        n = strlen(s);
    }
    return n;
}

fn copy_memory(dest: rawm(u8), src: raw(u8), len: usize) -> void {
    unsafe {
        discard(memcpy(dest, src, len));
    }
}
```

## What Remains Checked

Even in unsafe blocks:

- Type checking is still enforced
- Syntax errors are still caught
- Function signatures must match
- Capabilities are still required for prelude I/O

What `unsafe` gives up is the bounds check listed above and the
guarantees about raw pointers.

## Unsafe Guidelines

### Keep Unsafe Blocks Small

Put only the operation that needs `unsafe` inside the block, so the
arithmetic and indexing around it stay checked:

```fastc
fn read(ptr: raw(i32)) -> i32 {
    let result: i32 = 0;
    unsafe {
        result = deref(ptr);
    }
    // Rest of function is safe, and checked
    return result + 1;
}
```

### Document Unsafe Invariants

```fastc
// SAFETY: ptr must be non-null and point to a valid i32
// for the duration of this call.
unsafe fn read_value(ptr: raw(i32)) -> i32 {
    return deref(ptr);
}
```

### Encapsulate Unsafe

```fastc
// Internal unsafe implementation
unsafe fn raw_swap(a: rawm(i32), b: rawm(i32)) -> void {
    let temp: i32 = deref(a);
    deref(a) = deref(b);
    deref(b) = temp;
}

// Safe public API
fn swap(a: mref(i32), b: mref(i32)) -> void {
    unsafe {
        raw_swap(cast(rawm(i32), a), cast(rawm(i32), b));
    }
}
```

## Unsafe vs Safe

| Operation | Safe | Unsafe |
|-----------|------|--------|
| `ref(T)` / `mref(T)` dereference | Yes | Yes |
| `raw(T)` / `rawm(T)` dereference and `at()` | No | Yes |
| Pointer arithmetic (`p + 1`) | No | No (index with `at()`) |
| Integer to pointer cast | No | No |
| Call an `unsafe fn` (including `extern` ones declared `unsafe fn`) | No | Yes |
| Bounds check on `at()` | Yes | No |
| Signed overflow, division-by-zero and shift checks | Yes | Yes (since 1.6) |

## Release Builds

`--release` does not turn checks off. Outside `unsafe`, a runtime check
is removed only when the verifier proves it can't fire, at verification
levels V2 and V3 (see [Contracts](contracts.md)); inside `unsafe` the
bounds check is never emitted, and the arithmetic checks are always
emitted.

## Best Practices

1. **Minimize unsafe surface area** - Keep unsafe blocks as small as possible
2. **Create safe abstractions** - Wrap unsafe in safe APIs
3. **Document safety requirements** - Explain what callers must guarantee
4. **Review unsafe carefully** - Unsafe code needs extra scrutiny
5. **Test unsafe code thoroughly** - Bugs in unsafe are harder to catch

## See Also

- [Pointers](pointers.md) - Pointer types and operations
- [C Interoperability](../c-interop/calling-c.md) - FFI with C
- [Safety Guarantees](../reference/safety.md) - What safe code prevents
