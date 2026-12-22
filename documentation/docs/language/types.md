# Types

FastC has a strong, static type system. All variables must have a known type at compile time.

## Primitive Types

### Integers

| Type | Size | Range |
|------|------|-------|
| `i8` | 8-bit | -128 to 127 |
| `i16` | 16-bit | -32,768 to 32,767 |
| `i32` | 32-bit | -2^31 to 2^31-1 |
| `i64` | 64-bit | -2^63 to 2^63-1 |
| `u8` | 8-bit | 0 to 255 |
| `u16` | 16-bit | 0 to 65,535 |
| `u32` | 32-bit | 0 to 2^32-1 |
| `u64` | 64-bit | 0 to 2^64-1 |

An integer literal on its own is an `i32`. fastC never converts numbers
implicitly, so a literal stored in any other integer type needs a
`cast`:

<!-- doc-test: fragment -->
```fastc
let a: i32 = 42;
let b: u8 = cast(u8, 255);
let c: i64 = cast(i64, 9223372036854775807);
```

Since 1.6 a literal takes the type its context fixes, so
`let b: u8 = 255;` is the same as `let b: u8 = cast(u8, 255);` (see
[Compact bodies](compact-bodies.md)). A literal that does not fit is
rejected, and a variable never converts:

<!-- doc-test: expect-error "integer literal `256` does not fit in `u8`" fragment -->
```fastc
let b: u8 = 256;
```

<!-- doc-test: expect-error "type mismatch: expected `u8`, got `i32`" fragment -->
```fastc
let a: i32 = 255;
let b: u8 = a;
```

### Size Types

| Type | Description |
|------|-------------|
| `usize` | Unsigned pointer-sized integer |
| `isize` | Signed pointer-sized integer |

These map to `size_t` and `ptrdiff_t` in C.

<!-- doc-test: fragment -->
```fastc
let len: usize = cast(usize, 100);
let offset: isize = cast(isize, -10);
```

### Floating Point

| Type | Size | Precision |
|------|------|-----------|
| `f32` | 32-bit | ~7 decimal digits |
| `f64` | 64-bit | ~15 decimal digits |

A float literal is an `f64`; an `f32` needs a `cast`:

<!-- doc-test: fragment -->
```fastc
let pi: f32 = cast(f32, 3.14159);
let e: f64 = 2.718281828459045;
```

### Boolean

<!-- doc-test: fragment -->
```fastc
let flag: bool = true;
let done: bool = false;
```

`bool` does not convert to or from integers: `cast(i32, flag)` is a type
error ("cannot cast `bool` to `i32`").

## Literals

### Integer Literals

Decimal, hexadecimal (`0x`), binary (`0b`) and octal (`0o`) literals
are accepted, with `_` separators:

<!-- doc-test: fragment -->
```fastc
let decimal: i32 = 42;
let hex: i32 = 0xFF;
let binary: i32 = 0b1010;
let octal: i32 = 0o17;
let with_underscores: i64 = cast(i64, 1_000_000);
```

### Float Literals

<!-- doc-test: fragment -->
```fastc
let f: f64 = 3.14;
let scientific: f64 = 1.5e10;
```

### String Literals

A string literal is not an expression on its own. Wrap it in `cstr`
for a NUL-terminated C string (`raw(u8)`) or in `bytes` for a byte
slice (`slice(u8)`, without the NUL):

<!-- doc-test: fragment -->
```fastc
let name: raw(u8) = cstr("Hello, world!");
let data: slice(u8) = bytes("Hello, world!");
io::println(name);
```

A bare `"..."` is rejected with a hint that suggests both forms:

<!-- doc-test: expect-error "a bare string literal is not an expression" fragment -->
```fastc
let s: raw(u8) = "Hello";
```

## Type Annotations

A `let` may leave out its type since 1.6: the binding gets the type of
its initializer, worked out from the initializer alone (see
[Compact bodies](compact-bodies.md)). A bare integer literal is `i32`:

<!-- doc-test: fragment -->
```fastc
let x: i32 = 10;        // explicit
let y = 10;             // i32, from the literal
let z = cast(u64, x);   // u64
```

Parameters, return types and struct fields always state their types.
Every `let` needs an initialiser; `let y: i32;` is a parse error.

## Type Casting

Use `cast()` to convert between types:

<!-- doc-test: fragment -->
```fastc
let a: i32 = 42;
let b: i64 = cast(i64, a);      // Widening (safe)
let c: i16 = cast(i16, a);      // Narrowing (may truncate)
let d: f64 = cast(f64, a);      // Int to float
let e: i32 = cast(i32, d);      // Float to int (truncates toward zero)
```

A narrowing cast keeps the low bits, as in C: `cast(u8, 300)` is `44`.

## Compound Types

### Arrays

`arr(T, N)` is a fixed-size array type. Since 1.6 it has a literal,
`[1, 2, 3]` or `[0; 16]`, and a `const` can hold a read-only table
(`const DIGITS: arr(u8, 4) = ['0', '1', '2', '3'];`):

<!-- doc-test: fragment -->
```fastc
let squares: arr(u32, 4) = [0, 1, 4, 9];
let buf: arr(u8, 64) = [0; 64];
let n = at(squares, 3) + cast(u32, at(buf, 0));
```

For a collection that grows, use `Vec[T]`:

<!-- doc-test: fragment -->
```fastc
let v: Vec[i32] = vec::new(0);
vec::push(addrm(v), 1);
vec::push(addrm(v), 2);
```

See [Arrays & Slices](arrays-slices.md) for details.

### Slices

Views into contiguous memory (a pointer and a length):

```fastc
fn first(data: slice(i32)) -> i32 {
    return at(data, cast(usize, 0));
}
```

See [Arrays & Slices](arrays-slices.md) for details.

### Optionals

Values that may or may not be present:

<!-- doc-test: fragment -->
```fastc
let maybe: opt(i32) = some(42);
let nothing: opt(i32) = none(i32);
```

See [Optionals](optionals.md) for details.

### Results

Values that may be a success or an error:

```fastc
enum Error {
    NotFound,
    Invalid,
}

fn main() -> i32 {
    let result: res(i32, Error) = ok(42);
    let failure: res(i32, Error) = err(Error_NotFound);
    discard(result);
    discard(failure);
    return 0;
}
```

An enum variant is written `Enum_Variant` (`Error_NotFound`), the name
it has in the generated C.

See [Results](results.md) for details.

### Pointers

References and raw pointers for memory access:

<!-- doc-test: fragment -->
```fastc
let x: i32 = 5;
let y: i32 = 6;
let r: ref(i32) = addr(x);          // Immutable reference
let m: mref(i32) = addrm(y);        // Mutable reference (exclusive: not to `x`)
unsafe {
    let p: raw(i32) = cast(raw(i32), r);    // Raw immutable pointer
    let q: rawm(i32) = cast(rawm(i32), m);  // Raw mutable pointer
    discard(p);
    discard(q);
}
```

See [Pointers](pointers.md) for details.

### Structs

User-defined composite types:

```fastc
struct Point {
    x: i32,
    y: i32,
}
```

See [Structs & Enums](structs-enums.md) for details.

### Enums

User-defined sum types:

```fastc
enum Color {
    Red,
    Green,
    Blue,
}
```

See [Structs & Enums](structs-enums.md) for details.

## Type Mappings to C

| FastC | C11 |
|-------|-----|
| `i8` | `int8_t` |
| `i16` | `int16_t` |
| `i32` | `int32_t` |
| `i64` | `int64_t` |
| `u8` | `uint8_t` |
| `u16` | `uint16_t` |
| `u32` | `uint32_t` |
| `u64` | `uint64_t` |
| `f32` | `float` |
| `f64` | `double` |
| `bool` | `bool` (`<stdbool.h>`) |
| `usize` | `size_t` |
| `isize` | `ptrdiff_t` |
| `ref(T)` | `const T*` |
| `mref(T)` | `T*` |
| `raw(T)` | `const T*` |
| `rawm(T)` | `T*` |
| `arr(T, N)` | `T[N]` |
| `slice(T)`, `opt(T)`, `res(T, E)` | generated structs (`fc_slice_uint8_t`, `fc_opt_int32_t`, ...) |
