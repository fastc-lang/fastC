# Arrays and Slices

FastC provides two collection types: fixed-size arrays and dynamic slices. For inline collections written from scratch, prefer `Vec[T]` — fastC v1 does not yet expose an array literal syntax.

## Arrays - arr(T, N)

Arrays have a fixed size known at compile time. The type is `arr(T, N)`.

### Declaration

> **v1 limitation:** fastC has no array literal syntax. `let a: arr(i32, 5) = [1, 2, 3, 4, 5];` does not parse. `arr(T, N)` values come from FFI calls, `unsafe` element-wise stores, or are stack-allocated and zero-initialized by the runtime. The fragments below describe the **type system** for completeness, not idiomatic v1 construction. For collections written from scratch in user code, use `Vec[T]`:

```fastc
// Idiomatic v1 — Vec[T] for inline collections:
let v: Vec[i32] = vec::new(0);
vec::push(addrm(v), 1);
vec::push(addrm(v), 2);
let total: i32 = vec::get(addr(v), 0);
```

### Size in Type

The size is part of the type:

```fastc
fn process_five(data: arr(i32, 5)) {
    // Only accepts arrays of exactly 5 elements
}

fn process_ten(data: arr(i32, 10)) {
    // Only accepts arrays of exactly 10 elements
}
```

### Constant Size Expressions

Array sizes can use constant expressions:

```fastc
const SIZE: i32 = 100;
let buffer: arr(u8, SIZE) = /* ... */;
let matrix: arr(i32, 4 * 4) = /* ... */;
```

### Copies and References

Arrays are values: `let`, assignment and passing an array as an
argument copy it, so a function that writes to its array parameter
changes its own copy. To share an array, pass `ref(arr(T, N))` or
`mref(arr(T, N))` and index through it with `at(deref(a), i)`:

```fastc
fn first(a: ref(arr(i32, 4))) -> i32 {
    return at(deref(a), cast(usize, 0));
}

fn clear(a: mref(arr(i32, 4)), i: usize) -> void {
    at(deref(a), i) = 0;
}
```

C can't return an array, so a function can't return `arr(T, N)`, and an
array can't be the payload of `opt` / `res` or a generic type argument
(`Vec[arr(u8, 4)]`). Wrap the array in a struct instead:
`struct Block { bytes: arr(u8, 16), }`.

## Slices - slice(T)

Slices are views into contiguous memory with a runtime-known length.

### Structure

A slice contains:

- A pointer to the data
- A length

```c
struct Slice {
    data: rawm(T),
    len: usize,
}
```

### Creating Slices

From string literals:

```fastc
let message: slice(u8) = c"Hello, world!";
```

From arrays (future feature):

```fastc
// Convert array to slice
let arr: arr(i32, 5) = [1, 2, 3, 4, 5];
let s: slice(i32) = slice_from_array(addr(arr), 5);
```

### Getting Length

```fastc
fn print_length(data: slice(i32)) {
    let length: usize = len(data);
    // Use length...
}
```

## Element Access - at()

Use `at()` for bounds-checked element access:

```fastc
fn sum(data: slice(i32)) -> i32 {
    let total: i32 = 0;
    for let i: i32 = 0; i < len(data); i = i + 1 {
        total = total + at(data, i);
    }
    return total;
}
```

### Bounds Checking

`at()` performs runtime bounds checking in safe code:

```fastc
let data: slice(i32) = get_data();
let value: i32 = at(data, 100);  // Traps if len(data) <= 100
```

### Mutable Access

```fastc
fn zero_slice(data: slice(i32)) {
    for let i: i32 = 0; i < len(data); i = i + 1 {
        at(data, i) = 0;  // Write to element
    }
}
```

## Common Operations

### Iteration

```fastc
fn find_max(data: slice(i32)) -> i32 {
    let max: i32 = at(data, 0);
    for let i: i32 = 1; i < len(data); i = i + 1 {
        if at(data, i) > max {
            max = at(data, i);
        }
    }
    return max;
}
```

### Search

```fastc
fn contains(data: slice(i32), target: i32) -> bool {
    for let i: i32 = 0; i < len(data); i = i + 1 {
        if at(data, i) == target {
            return true;
        }
    }
    return false;
}

fn find_index(data: slice(i32), target: i32) -> opt(i32) {
    for let i: i32 = 0; i < len(data); i = i + 1 {
        if at(data, i) == target {
            return some(i);
        }
    }
    return none(i32);
}
```

### Copy

```fastc
fn copy_slice(dest: slice(i32), src: slice(i32)) {
    let count: i32 = min(len(dest), len(src));
    for let i: i32 = 0; i < count; i = i + 1 {
        at(dest, i) = at(src, i);
    }
}
```

### Reverse

```fastc
fn reverse(data: slice(i32)) {
    let left: i32 = 0;
    let right: i32 = len(data) - 1;
    while left < right {
        let temp: i32 = at(data, left);
        at(data, left) = at(data, right);
        at(data, right) = temp;
        left = left + 1;
        right = right - 1;
    }
}
```

## Generated C Code

### Slice Structure

A `slice(i32)` compiles to:

```c
typedef struct fc_slice_int32_t {
    int32_t* data;
    size_t len;
} fc_slice_int32_t;
```

### Bounds Checking

`at(data, i)` compiles to:

```c
// With bounds check (safe code)
if ((size_t)i >= data.len) {
    fc_trap();
}
data.data[i]
```

An index of a signed type is also checked against zero (`i < 0 || i >=
data.len`). Arrays get the same check against their length `N`; before
1.3 they had none.

Since 1.3, at verification levels V2 and V3, a bounds check
the verifier proves can't fire is left out, and the C reads the element
directly. That needs a known length: an array's `N`, or a local slice
bound to `bytes("...")`. A slice parameter keeps its check. See
[recipe 21 of the contracts cookbook](contracts-cookbook.md#21-plain-arithmetic-for-proven-operations).

## C Interoperability

### Receiving Slices from C

```fastc
extern "C" {
    fn get_buffer(out_ptr: mref(rawm(u8)), out_len: mref(usize));
}

fn get_data() -> slice(u8) {
    let ptr: rawm(u8) = null;
    let length: usize = 0;

    unsafe {
        get_buffer(addr(ptr), addr(length));
    }

    // Construct slice
    return make_slice(ptr, length);
}
```

### Passing Slices to C

```fastc
extern "C" {
    fn process_buffer(data: rawm(u8), len: usize);
}

fn send_data(data: slice(u8)) {
    unsafe {
        process_buffer(data.data, data.len);
    }
}
```

## Best Practices

1. **Use slices for parameters** - More flexible than arrays
2. **Check length before access** - Avoid bounds check overhead in loops
3. **Prefer at() over raw pointers** - Automatic bounds checking
4. **Use arrays for fixed-size data** - Stack allocated, no indirection
5. **Document slice ownership** - Who frees the underlying memory?

## See Also

- [Types](types.md) - Type system overview
- [Pointers](pointers.md) - Raw pointer access
- [C Interoperability](../c-interop/calling-c.md) - Passing slices to C
