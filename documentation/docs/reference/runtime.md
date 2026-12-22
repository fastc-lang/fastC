# Runtime Reference

The FastC runtime header (`fastc_runtime.h`) provides essential functions and types for generated C code.

## Overview

The runtime is a lightweight header-only library that provides:

- Trap handler for safety violations
- The allocator every allocation goes through (replaceable, see below)
- Unaligned memory access helpers
- Slice type definitions

## Including the Runtime

Generated C code includes the runtime:

```c
#include "fastc_runtime.h"
```

The header is built into the `fastc` binary. `fastc build`, `fastc run` and `fastc compile -o FILE` write it next to the generated C, so a plain `cc generated.c -o program` works. To use a customised runtime, set `FASTC_RUNTIME` to its directory and compile with `-I $FASTC_RUNTIME`.

## Contract failures

A `@requires` / `@ensures` clause that was not proven at compile time is checked at runtime. When it fails, the program calls `fc_contract_fail`, which prints the obligation and aborts:

```
fastc: contract violated: PO-ee7497a65d: @ensures(result >= 0) in account::withdraw
```

`PO-ee7497a65d` is the same stable obligation ID that `fastc prove` reports. Other runtime checks (integer overflow, out-of-bounds index, division by zero) call `fc_trap`, which prints a one-line message and aborts.

## Trap Handler

```c
static inline _Noreturn void fc_trap(void);
```

Called when a safety violation occurs:

- Array bounds check failure
- Null pointer dereference (in checked contexts)
- Arithmetic overflow, division by zero, a bad shift count (in `unsafe`
  code too, since 1.6)

Default behavior calls `abort()`. Replace for custom handling.

## Reproducible builds

By default, the `#line` directives emitted into the generated C carry the full source path. Under `fastc compile --reproducible`, the compiler normalizes these directives to the *basename* of the source file. The same FastC bytes compiled from different working directories therefore produce byte-identical C output — which is what downstream caches, content-addressed build systems, and certification toolchains need. See [`fastc compile`](../cli/compile.md) for the full flag surface.

## Memory Allocation

Every allocation of the runtime and the prelude (`Vec`, `Str`,
`HashMap`, `mem::alloc`, the buffers `fs` and `proc` return) goes through
three functions:

```c
static inline void* fc_malloc(size_t size);
static inline void* fc_realloc(void* ptr, size_t size);
static inline void fc_free(void* ptr);
```

By default they are `malloc`, `realloc` and `free`.

### A custom allocator: `FC_CUSTOM_ALLOC`

Since 1.6 (#336). Compile the generated C with `-DFC_CUSTOM_ALLOC` and link
definitions of these three functions, with the contracts of `malloc`,
`realloc` and `free` (NULL on failure; `realloc` of NULL allocates; `free`
of NULL does nothing):

```c
void* fc_custom_malloc(size_t size);
void* fc_custom_realloc(void* ptr, size_t size);
void fc_custom_free(void* ptr);
```

For example, counting live allocations:

```c
/* alloc.c, linked with the program */
#include <stdlib.h>

static long live;

void* fc_custom_malloc(size_t size) { live++; return malloc(size); }
void* fc_custom_realloc(void* ptr, size_t size) {
    if (ptr == NULL) live++;
    return realloc(ptr, size);
}
void fc_custom_free(void* ptr) { if (ptr != NULL) live--; free(ptr); }
```

```bash
fastc build -o build
cc -DFC_CUSTOM_ALLOC -I build build/main.c alloc.c -o app -lm
```

Memory from the C library itself (`getaddrinfo`, say) is released by the
C library, never through these functions. Every translation unit of one
program must be built the same way, with or without the macro.

## Memory Operations

```c
static inline void fc_memcpy(void* dst, const void* src, size_t n);
```

Byte-by-byte memory copy. Used internally for safe unaligned access.

## Unaligned Access Helpers

Safe unaligned memory reads and writes:

### Read Functions

```c
static inline uint16_t fc_read_u16_unaligned(const void* ptr);
static inline uint32_t fc_read_u32_unaligned(const void* ptr);
static inline uint64_t fc_read_u64_unaligned(const void* ptr);
```

### Write Functions

```c
static inline void fc_write_u16_unaligned(void* ptr, uint16_t val);
static inline void fc_write_u32_unaligned(void* ptr, uint32_t val);
static inline void fc_write_u64_unaligned(void* ptr, uint64_t val);
```

These avoid undefined behavior from unaligned pointer casts.

## Slice Types

The macro `FC_DEFINE_SLICE` creates slice types:

```c
#define FC_DEFINE_SLICE(T, name) \
    typedef struct { T* data; size_t len; } name
```

### Predefined Slice Types

| FastC Type | C Slice Type |
|------------|--------------|
| `slice(u8)` | `fc_slice_uint8_t` |
| `slice(i8)` | `fc_slice_int8_t` |
| `slice(u16)` | `fc_slice_uint16_t` |
| `slice(i16)` | `fc_slice_int16_t` |
| `slice(u32)` | `fc_slice_uint32_t` |
| `slice(i32)` | `fc_slice_int32_t` |
| `slice(u64)` | `fc_slice_uint64_t` |
| `slice(i64)` | `fc_slice_int64_t` |
| `slice(f32)` | `fc_slice_float` |
| `slice(f64)` | `fc_slice_double` |

### Custom Slice Types

For user-defined types:

```c
// In FastC
struct Point { x: f64, y: f64 }
// Slice would be generated as needed

// In C, manually:
FC_DEFINE_SLICE(Point, fc_slice_Point);
```

## Slice Structure

All slices have the same layout:

```c
struct {
    T* data;      // Pointer to first element
    size_t len;   // Number of elements
};
```

## Runtime Requirements

The runtime depends on standard C headers:

- `<stddef.h>` - `size_t`, `NULL`
- `<stdint.h>` - Fixed-width integers
- `<stdbool.h>` - `bool` type
- `<stdlib.h>` - `malloc`, `free`, `abort`

## Compiler Compatibility

The runtime is compatible with:

- GCC 4.6+
- Clang 3.0+
- MSVC 2015+

Uses C11 features:

- `_Noreturn` function specifier
- `<stdbool.h>` boolean type

## Full Header

The header is long (the I/O, file system, process and network helpers
of the prelude). `fastc build` writes it next to the generated C; read it
there, or in the repository at `runtime/fastc_runtime.h`.

## See Also

- [Installation](../getting-started/installation.md) - Finding runtime path
- [`fastc compile`](../cli/compile.md) - The `--reproducible` flag and other emitter options
- [Build Systems](../c-interop/build-systems.md) - Setting include paths
- [Unsafe Code](../language/unsafe.md) - When runtime functions are used

