# Arrays and Slices

fastC has two built-in sequence types: fixed-size arrays, `arr(T, N)`,
and slices, `slice(T)`, a pointer plus a length. Since 1.6 an array has a
literal, `[1, 2, 3]` or `[0; 64]`, a `const` can hold a read-only table,
and `at(s, lo..hi)` is a slice of part of a slice or an array
([RFC 0022](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0022-syntax-for-self-hosting.md)).
For a collection that grows, use `Vec[T]` from the prelude:

<!-- doc-test: fragment -->
```fastc
let v: Vec[i32] = vec::new(0);
vec::push(addrm(v), 1);
vec::push(addrm(v), 2);
let total: i32 = (vec::get(addr(v), cast(usize, 0)) + vec::get(addr(v), cast(usize, 1)));
let n: usize = vec::len(addr(v));
```

`fastc doc vec` lists the `Vec` functions. A `Vec`'s fields (`data`,
`len`, `cap`) can be read, but since 1.5 only the prelude
can change them: `v.len = n`, `addrm(v.len)` and a `Vec { ... }` literal
are errors outside `unsafe` code, because every `vec::` function trusts
them to describe its buffer. The same holds for `HashMap` and
`regex::Regex`. Change a `Vec` through `vec::push`, `vec::pop`,
`vec::clear` and the other `vec::` functions.

## Arrays - arr(T, N)

Arrays have a fixed size known at compile time. The type is `arr(T, N)`.

### Array literals

*Since 1.6.* `[a, b, c]` is an array of three elements, and `[v; N]` an
array of `N` copies of `v` (evaluated once; `N` is a constant, at least
1). A local buffer is declared with one:

<!-- doc-test: run-stdout -->
```fastc
fn total(a: arr(i32, 4)) -> i64 {
    return cast(i64, at(a, 0)) + cast(i64, at(a, 1)) + cast(i64, at(a, 2)) + cast(i64, at(a, 3));
}

fn main() -> i32 {
    let primes: arr(i32, 4) = [2, 3, 5, 7];
    let buf: arr(u8, 256) = [0; 256];
    let grid = [[1, 2], [3, 4]];
    at(buf, 0) = 'h';
    io::print_i64(total(primes));
    io::put_char(' ');
    io::print_i64(total([1, 1, 1, 1]));
    io::put_char(' ');
    let row = at(grid, 1);
    io::print_i64(cast(i64, at(row, 0)));
    io::put_char('\n');
    return cast(i32, at(buf, 1));
}
```

```text
17 4 3
```

When the context fixes an array type (an annotated `let`, an assignment,
a parameter, a struct field), each element is checked against its element
type, so literals take it, and the literal must have exactly as many
elements as the type says:

<!-- doc-test: expect-error "this array literal has 3 elements" -->
```fastc
fn main() -> i32 {
    let row: arr(u8, 4) = [1, 2, 3];
    return cast(i32, at(row, 0));
}
```

Otherwise the element type is the first element's (`let a = [1, 2, 3];`
is an `arr(i32, 3)`). Elements are evaluated left to right. `[v; N]`
copies `v`, so `v` can't own memory (a `Vec`, a `Str`, a struct holding
one): list the elements instead. There is no empty array (`[]`), and an
array literal can't appear in a contract.

### Constant tables

*Since 1.6.* A `const` of an array type holds a table, written as an
array literal of constants:

<!-- doc-test: run-stdout -->
```fastc
const HEX: arr(u8, 16) = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f'];

fn main() -> i32 {
    let n: u8 = 0xC4;
    io::put_char(cast(i32, at(HEX, cast(usize, n >> 4))));
    io::put_char(cast(i32, at(HEX, cast(usize, n & 15))));
    io::put_char('\n');
    return 0;
}
```

```text
c4
```

A table is read-only, like every constant: assigning an element,
`addrm` of it or of an element, and a sub-slice of it (a slice can be
written through) are errors. Copy it into a local to change the copy
(`let t = HEX;`). Reading `at(HEX, i)` is bounds-checked against its
length like any array index, and a proven index loses its check.

<!-- doc-test: expect-error "cannot assign to part of the constant `HEX`" -->
```fastc
const HEX: arr(u8, 2) = ['0', '1'];

fn main() -> i32 {
    at(HEX, 0) = 'x';
    return 0;
}
```

Other array values come from parameters, struct fields and copies of
other arrays; memory for them can also come from C or from
`mem::alloc` in `unsafe` code.

### Size in Type

The size is part of the type:

```fastc
fn process_five(data: arr(i32, 5)) -> i32 {
    // Only accepts arrays of exactly 5 elements
    return at(data, cast(usize, 4));
}

fn process_ten(data: arr(i32, 10)) -> i32 {
    // Only accepts arrays of exactly 10 elements
    return at(data, cast(usize, 9));
}
```

### Constant Size Expressions

Array sizes can be constants and constant expressions:

```fastc
const SIZE: i32 = 100;

struct Buffers {
    buffer: arr(u8, SIZE),
    matrix: arr(i32, (4 * 4)),
}
```

### Copies and References

Arrays are values: `let`, assignment and passing an array as an
argument copy it (since 1.6 the two lengths must agree: an `arr(u8, 2)`
is not an `arr(u8, 8)`), so a function that writes to its array parameter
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

```fastc
struct Block {
    data: arr(u8, 16),
}
```

## Slices - slice(T)

A slice is a view of contiguous memory: a pointer and a length. In C it
is a struct:

```c
typedef struct { int32_t* data; size_t len; } fc_slice_int32_t;
```

### Creating Slices

`bytes("...")` gives a `slice(u8)` over a string literal's bytes
(without the trailing NUL):

<!-- doc-test: fragment -->
```fastc
let message: slice(u8) = bytes("Hello, world!");
let h: u8 = at(message, cast(usize, 0));
```

Other slices come from C (a parameter or an `extern` function's result),
and since 1.6 from arrays and other slices and from vectors and strings,
below.

### Sub-slices

*Since 1.6.* `at(s, lo..hi)` is the slice of the elements `lo`, `lo + 1`,
..., `hi - 1` of `s`, a slice or an array. `lo` and `hi` are `usize`
(both are always written: `at(s, 0..n)`, `at(s, i..s.len)`), and the
length of the result is `hi - lo`. It is how an array becomes a slice:

<!-- doc-test: run-stdout -->
```fastc
// 16843009 bytes of value 255 fit exactly in u32.
@requires(s.len <= 16843009)
fn sum(s: slice(u8)) -> u32 {
    let total: u32 = 0;
    let i: usize = 0;
    @invariant(i <= s.len)
    @invariant(total <= (cast(u32, i) * 255))
    while i < s.len {
        total += cast(u32, at(s, i));
        i += 1;
    }
    return total;
}

fn main() -> i32 {
    let buf: arr(u8, 6) = [1, 2, 3, 4, 5, 6];
    let all = at(buf, 0..6);
    io::print_i64(cast(i64, sum(all)));
    io::put_char(' ');
    io::print_i64(cast(i64, sum(at(all, 2..4))));
    io::put_char('\n');
    return 0;
}
```

```text
21 7
```

A sub-slice traps unless `lo <= hi <= len`, like an index past the end.
The verifier states the check as a bounds obligation: proven (from a
guard, a `@requires` or a loop `@invariant`), it leaves the generated C at
V2 and V3, and it knows the result's length, so a callee's
`@requires(i < s.len)` is proven from it:

<!-- doc-test: level "V3" -->
```fastc
@requires(i < s.len)
fn get(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}

fn last_of_window(s: slice(u8), lo: usize, n: usize) -> u8 {
    if (lo > s.len) || (n > (s.len - lo)) || (n == 0) {
        return 0;
    }
    let w = at(s, lo..(lo + n));
    return get(w, n - 1);
}
```

The slice points into the array, so the array must be a place that can be
written: a local, a by-value parameter (the function's own copy), a field
or element of one, or an array behind an `mref`; not a constant table,
and not an array behind a `ref`. And like `addr` of a local, a sub-slice
of a local array can't outlive it:

<!-- doc-test: expect-error "returns a reference to local `buf`" -->
```fastc
fn window() -> slice(u8) {
    let buf: arr(u8, 16) = [0; 16];
    return at(buf, 2..6);
}
```

### Slice views of vectors and strings

*Since 1.6* ([RFC 0017](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0017-specs-over-runtime-data.md)).
`vec::as_bytes(addrm(v))` (for a `Vec[u8]`) and `str::as_bytes(addrm(s))`
are a `slice(u8)` over the buffer, so a function over a slice (a spec,
say) runs on data read at run time:

<!-- doc-test: run-stdout -->
```fastc
fn count_a(s: slice(u8)) -> usize {
    let n: usize = 0;
    let i: usize = 0;
    while (i < s.len) {
        if (at(s, i) == 97) {
            n = n + 1;
        }
        i = i + 1;
    }
    return n;
}

fn main() -> i32 {
    let line: Str = str::from_cstr(cstr("banana"));
    let a = count_a(str::as_bytes(addrm(line)));
    io::print_i64(cast(i64, a));
    io::put_char(10);
    str::dispose(addrm(line));
    return 0;
}
```

```text
3
```

The view points into the vector's buffer, which moves when the vector
grows and is freed when it is released. So a view may only be passed
straight to a call, never stored; no other argument of that call may be
able to change the vector (an `mref`, a slice other than another view, a
pointer, a function pointer, or a struct or vector by value); and the
call's result may hold no reference, pointer or slice. They take an
`mref` because a slice can be written through.

<!-- doc-test: expect-error "can only be passed straight to a call" -->
```fastc
fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    let s = vec::as_bytes(addrm(v));
    vec::push(addrm(v), 1);
    let n = s.len;
    vec::release(addrm(v));
    return cast(i32, n);
}
```

### Length

`s.len` is a slice's length, a `usize` (since 1.4). Through a
`ref(slice(T))` or `mref(slice(T))`, `p.len` reads it the same way. It
is read-only: `s.len = n` and `addrm(s.len)` are errors (assign a whole
slice instead), and a slice has no other field. It works in contracts
too, and there is no `len(s)` function.

```fastc
@requires(i < s.len)
fn byte_at(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}

@requires(s.len > 0)
@ensures(result < s.len)
fn last_index(s: slice(u8)) -> usize {
    return s.len - cast(usize, 1);
}
```

`at()` checks every index against the length. When the verifier proves
an index below `s.len` (a guard, a loop bound or a `@requires`), the
check is removed at V2 and V3 (see *Generated C Code* below).

## Element Access - at()

Use `at()` for bounds-checked element access, on slices and arrays:

```fastc
fn sum(data: slice(i32)) -> i64 {
    let total: i64 = cast(i64, 0);
    for (let i: usize = cast(usize, 0); i < data.len; i = i + cast(usize, 1)) {
        total = total + cast(i64, at(data, i));
    }
    return total;
}
```

### Bounds Checking

`at()` checks the index at runtime in safe code. An index past the
end stops the program:

<!-- doc-test: traps -->
```fastc
fn get(data: slice(u8), i: usize) -> u8 {
    return at(data, i);
}

fn main() -> i32 {
    let data: slice(u8) = bytes("abc");
    return cast(i32, get(data, cast(usize, 100)));  // traps: 100 >= 3
}
```

The program aborts with `fastc: runtime safety check failed (integer
overflow, out-of-bounds index, division by zero or failed unwrap);
aborting`. The index may be any integer type; a signed index is also
checked against zero.

### Mutable Access

`at(...)` can be assigned to:

```fastc
fn zero_slice(data: slice(i32)) -> void {
    for (let i: usize = cast(usize, 0); i < data.len; i = i + cast(usize, 1)) {
        at(data, i) = 0;  // Write to element
    }
}
```

A slice made by `bytes("...")` points to its own static buffer, so it
can be written too; the write lasts for the rest of the run.

## Common Operations

### Iteration

```fastc
@requires(data.len > 0)
fn find_max(data: slice(i32)) -> i32 {
    let max: i32 = at(data, cast(usize, 0));
    for (let i: usize = cast(usize, 1); i < data.len; i = i + cast(usize, 1)) {
        if (at(data, i) > max) {
            max = at(data, i);
        }
    }
    return max;
}
```

### Search

```fastc
fn contains(data: slice(i32), target: i32) -> bool {
    for (let i: usize = cast(usize, 0); i < data.len; i = i + cast(usize, 1)) {
        if (at(data, i) == target) {
            return true;
        }
    }
    return false;
}

fn find_index(data: slice(i32), target: i32) -> opt(usize) {
    for (let i: usize = cast(usize, 0); i < data.len; i = i + cast(usize, 1)) {
        if (at(data, i) == target) {
            return some(i);
        }
    }
    return none(usize);
}
```

### Copy

```fastc
fn copy_slice(dest: slice(i32), src: slice(i32)) -> void {
    let count: usize = dest.len;
    if (src.len < count) {
        count = src.len;
    }
    for (let i: usize = cast(usize, 0); i < count; i = i + cast(usize, 1)) {
        at(dest, i) = at(src, i);
    }
}
```

### Reverse

```fastc
fn reverse(data: slice(i32)) -> void {
    if (data.len < cast(usize, 2)) {
        return;
    }
    let left: usize = cast(usize, 0);
    let right: usize = data.len - cast(usize, 1);
    @invariant(right < data.len)
    while (left < right) {
        let temp: i32 = at(data, left);
        at(data, left) = at(data, right);
        at(data, right) = temp;
        left = left + cast(usize, 1);
        right = right - cast(usize, 1);
    }
}
```

## Generated C Code

### Slice Structure

A `slice(i32)` compiles to:

```c
typedef struct { int32_t* data; size_t len; } fc_slice_int32_t;
```

### Bounds Checking

`at(data, i)` with a `usize` index compiles to:

```c
if (i >= data.len) {
    fc_trap();
}
return data.data[i];
```

An index of a signed type is also checked against zero (`(i < 0) ||
((uint64_t)i >= data.len)`). Arrays get the same check against their
length `N`; before 1.3 they had none.

Since 1.3, at verification levels V2 and V3, a bounds check
the verifier proves can't fire is left out, and the C reads the element
directly. That needs a known length: an array's `N`, or since 1.4 a
slice's `s.len`. Every example above that guards or loops up to
`data.len` (`sum`, `zero_slice`, `find_max`, `contains`, `find_index`,
`copy_slice`, `reverse`, `byte_at`) has no bounds check in its C at V2;
`get` in *Bounds Checking* keeps its check. See
[recipe 21 of the contracts cookbook](contracts-cookbook.md#21-plain-arithmetic-for-proven-operations).

## C Interoperability

A slice can be passed to and returned from C functions declared in an
`extern "C"` block; the C side sees the `fc_slice_*` struct above:

```fastc
extern "C" {
    unsafe fn process_buffer(data: slice(u8)) -> void;
}

fn send_data(data: slice(u8)) -> void {
    unsafe {
        process_buffer(data);
    }
}
```

For C functions that take a pointer and a length, pass a `raw(u8)` and
a `usize` instead; see [Calling C](../c-interop/calling-c.md). A slice
that C returns has the length C gave it: fastC checks indexes against
that length and assumes nothing else about it, so a C function that
reports a length longer than its buffer is outside fastC's guarantees,
like any foreign code.

## Best Practices

1. **Use `Vec[T]` for collections you build** - Arrays and slices have no literals
2. **Use slices for parameters** - They carry their length (`s.len`), so `at()` is checked, and a guarded index is proven
3. **Prefer `at()` over raw pointers** - Raw pointer indexing is unchecked and needs `unsafe`
4. **Use arrays for fixed-size data** - Struct fields and C buffers with a known layout
5. **Document slice ownership** - Who frees the underlying memory?

## See Also

- [Types](types.md) - Type system overview
- [Pointers](pointers.md) - Raw pointer access
- [C Interoperability](../c-interop/calling-c.md) - Passing slices to C
