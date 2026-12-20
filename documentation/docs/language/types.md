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

```fastc
let a: i32 = 42;
let b: u8 = 255;
let c: i64 = 9223372036854775807;
```

### Size Types

| Type | Description |
|------|-------------|
| `usize` | Unsigned pointer-sized integer |
| `isize` | Signed pointer-sized integer |

These map to `size_t` and `ptrdiff_t` in C.

```fastc
let len: usize = 100;
let offset: isize = -10;
```

### Floating Point

| Type | Size | Precision |
|------|------|-----------|
| `f32` | 32-bit | ~7 decimal digits |
| `f64` | 64-bit | ~15 decimal digits |

```fastc
let pi: f32 = 3.14159;
let e: f64 = 2.718281828459045;
```

### Boolean

```fastc
let flag: bool = true;
let done: bool = false;
```

## Literals

### Integer Literals

```fastc
let decimal: i32 = 42;
let hex: i32 = 0xFF;
let binary: i32 = 0b1010;
let with_underscores: i64 = 1_000_000;
```

### Float Literals

```fastc
let f: f64 = 3.14;
let scientific: f64 = 1.5e10;
```

### String Literals

```fastc
let s: slice(u8) = c"Hello, world!";
```

The `c"..."` syntax creates a C-compatible string (null-terminated).

## Type Annotations

Variables require explicit type annotations:

```fastc
let x: i32 = 10;        // Required
let y = 10;             // Error: missing type
```

## Type Casting

Use `cast()` to convert between types:

```fastc
let a: i32 = 42;
let b: i64 = cast(i64, a);      // Widening (safe)
let c: i16 = cast(i16, a);      // Narrowing (may truncate)
let d: f64 = cast(f64, a);      // Int to float
```

## Compound Types

### Arrays

`arr(T, N)` is a fixed-size array type. **fastC v1 does not have an array literal syntax** — `[1, 2, 3, 4, 5]` does not parse. Construct `arr(T, N)` values via FFI (e.g. a C function that returns one) or via `unsafe` element-wise assignment. For inline collections, prefer `Vec[T]`:

```fastc
let v: Vec[i32] = vec::new(0);
vec::push(addrm(v), 1);
vec::push(addrm(v), 2);
// ...
```

See [Arrays & Slices](arrays-slices.md) for details.

### Slices

Dynamic views into contiguous memory:

```fastc
let data: slice(i32) = get_data();
```

See [Arrays & Slices](arrays-slices.md) for details.

### Optionals

Values that may or may not be present:

```fastc
let maybe: opt(i32) = some(42);
let nothing: opt(i32) = none(i32);
```

See [Optionals](optionals.md) for details.

### Results

Values that may be a success or an error:

```fastc
let result: res(i32, Error) = ok(42);
let failure: res(i32, Error) = err(Error::NotFound);
```

See [Results](results.md) for details.

### Pointers

References and raw pointers for memory access:

```fastc
let r: ref(i32) = addr(x);      // Immutable reference
let m: mref(i32) = addr(x);     // Mutable reference
let p: raw(i32) = addr(x);      // Raw immutable pointer
let q: rawm(i32) = addr(x);     // Raw mutable pointer
```

See [Pointers](pointers.md) for details.

### Structs

User-defined composite types:

```c
struct Point {
    x: i32,
    y: i32,
}
```

See [Structs & Enums](structs-enums.md) for details.

### Enums

User-defined sum types:

```c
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
| `bool` | `_Bool` |
| `usize` | `size_t` |
| `isize` | `ptrdiff_t` |
| `ref(T)` | `const T*` |
| `mref(T)` | `T*` |
| `raw(T)` | `const T*` |
| `rawm(T)` | `T*` |
