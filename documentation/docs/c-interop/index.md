# C Interoperability

FastC compiles to C11, so it can call C functions and C code can call FastC functions.

## Overview

FastC provides:

- **extern "C"** - Declare external C functions
- **@repr(C)** - C-compatible struct layout
- **Opaque types** - Handle incomplete C types
- **Raw pointers** - Direct memory manipulation

## Type Mappings

| FastC | C |
|-------|---|
| `i8` / `u8` | `int8_t` / `uint8_t` |
| `i16` / `u16` | `int16_t` / `uint16_t` |
| `i32` / `u32` | `int32_t` / `uint32_t` |
| `i64` / `u64` | `int64_t` / `uint64_t` |
| `f32` / `f64` | `float` / `double` |
| `bool` | `bool` (`<stdbool.h>`) |
| `usize` / `isize` | `size_t` / `ptrdiff_t` |
| `ref(T)` / `raw(T)` | `const T*` |
| `mref(T)` / `rawm(T)` | `T*` |

## Quick Examples

### Calling C

```fastc
extern "C" {
    unsafe fn puts(s: raw(u8)) -> i32;
}

fn main() -> i32 {
    unsafe {
        discard(puts(cstr("Hello from FastC!")));
    }
    return 0;
}
```

### Exposing to C

```fastc
// In FastC
pub fn calculate(x: i32, y: i32) -> i32 {
    return (x + y);
}
```

Generated header:

```c
// In generated .h file
int32_t calculate(int32_t x, int32_t y);
```

## Topics

- [Calling C](calling-c.md) - Using C libraries from FastC
- [Exposing APIs](exposing-api.md) - Making FastC functions callable from C
- [Build Systems](build-systems.md) - Integrating with Make, CMake, Meson
- [Safe wrappers](safe-wrappers.md) - Wrapping C functions with contracts and capabilities
