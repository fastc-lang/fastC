# Exposing FastC APIs to C

FastC compiles to C11, and its functions keep their names in the
generated C, so C code can call them directly.

## Public Functions

Mark the functions that form your API with `pub`:

```fastc
pub fn calculate(x: i32, y: i32) -> i32 {
    return (x + y);
}

fn internal_helper() -> i32 {
    return 42;
}
```

`pub` controls visibility between fastC modules. It does not change C
linkage: every function in the file, `pub` or not, is an external C
symbol and gets a prototype in the generated header.

## Generating Headers

Use `--emit-header` to generate a C header next to the C file:

```bash
fastc compile src/lib.fc -o build/lib.c --emit-header
```

This creates `build/lib.h` (and `build/fastc_runtime.h`). For the code
above it ends with:

```c
int32_t calculate(int32_t x, int32_t y);
int32_t internal_helper(void);

#endif /* LIB_H */
```

The header is self-contained: it includes `fastc_runtime.h` and defines
every struct and enum the C file uses, including the prelude's types
(`Caps`, `Str`, `Vec_u8`, ...), and it declares any prelude functions the
file calls (as `mem__alloc`, `cli__is_null`, ...). A header guard
derived from the file name wraps it all.

A function with `@requires` keeps its runtime entry check when a header
is emitted, because C callers are not checked by the prover. See
[the threat model](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md).

## Struct Compatibility

Use `@repr(C)` for C-compatible struct layout:

```fastc
@repr(C)
pub struct Point {
    x: f64,
    y: f64,
}

pub fn create_point(x: f64, y: f64) -> Point {
    return Point { x: x, y: y };
}

pub fn point_norm2(p: ref(Point)) -> f64 {
    return ((p.x * p.x) + (p.y * p.y));
}
```

Generated header (excerpt):

```c
typedef struct Point {
    double x;
    double y;
} Point;

Point create_point(double x, double y);
double point_norm2(const Point* p);
```

`ref(T)` becomes `const T*` and `mref(T)` becomes `T*`.

## Enum Compatibility

Simple enums map directly to C enums. A variant is written
`Enum_Variant`, in fastC and in C:

```fastc
pub enum Status {
    Pending,
    Running,
    Complete,
    Failed,
}

pub fn get_status() -> Status {
    return Status_Running;
}
```

Generated (excerpt):

```c
typedef enum Status {
    Status_Pending,
    Status_Running,
    Status_Complete,
    Status_Failed
} Status;

Status get_status(void);
```

## Returning Optional Values

`opt` and `res` types have no stable C representation, so functions
meant for C use sentinel values or out parameters. A C caller passes
arrays as a pointer and a length:

```fastc
// Return -1 for "not found" (C idiom)
pub fn find_index(data: raw(i32), n: usize, target: i32) -> i64 {
    for (let i: usize = cast(usize, 0); (i < n); i = (i + cast(usize, 1))) {
        unsafe {
            if (at(data, i) == target) {
                return cast(i64, i);
            }
        }
    }
    return cast(i64, -1);
}
```

Indexing a raw pointer needs `unsafe` and has no bounds check: the
function trusts the C caller's `n`.

Or use out parameters:

```fastc
// Return success/failure, value via out parameter
pub fn try_digit(c: u8, out: mref(i32)) -> bool {
    if ((c >= cast(u8, 48)) && (c <= cast(u8, 57))) {
        deref(out) = (cast(i32, c) - 48);
        return true;
    }
    return false;
}
```

The header declares it as `bool try_digit(uint8_t c, int32_t* out);`.

## Error Handling for C

Use integer error codes. Constants appear in the header as
`static const` values:

```fastc
pub const ERROR_NONE: i32 = 0;
pub const ERROR_INVALID: i32 = -1;

pub fn first_byte(input: raw(u8), output: mref(i32)) -> i32 {
    if (cli::is_null(input)) {
        return ERROR_INVALID;
    }
    unsafe {
        deref(output) = cast(i32, deref(input));
    }
    return ERROR_NONE;
}
```

## Memory Management

### Allocation Functions

The prelude's `mem` module allocates without FFI (direct calls to
`malloc` and `free` are rejected by Power of 10 rule 3 at the default
safety level). Its functions are `unsafe fn`s (since 1.5): freeing a
pointer something else still uses is a use-after-free, so a function
that frees what its caller passes is itself `unsafe`:

```fastc
pub fn create_buffer(size: usize) -> rawm(u8) {
    unsafe {
        return mem::alloc(size);
    }
}

pub unsafe fn destroy_buffer(buf: rawm(u8)) -> void {
    mem::free_bytes(buf);
}
```

### Opaque Handle Pattern

```fastc
pub struct Context {
    calls: i32,
    total: i64,
}

pub fn context_create() -> rawm(Context) {
    unsafe {
        let p: rawm(Context) = cast(rawm(Context), mem::alloc(sizeof(Context)));
        deref(p).calls = 0;
        deref(p).total = cast(i64, 0);
        return p;
    }
}

pub fn context_add(ctx: rawm(Context), value: i32) -> i64 {
    unsafe {
        deref(ctx).calls = (deref(ctx).calls + 1);
        deref(ctx).total = (deref(ctx).total + cast(i64, value));
        return deref(ctx).total;
    }
}

pub unsafe fn context_destroy(ctx: rawm(Context)) -> void {
    mem::free_bytes(cast(rawm(u8), ctx));
}
```

fastC cannot compare a `rawm(T)` with NULL, so this sketch does not
handle an allocation failure; production code needs a check on the C
side or a different allocation strategy.

## Callback Support

Accept function pointers from C with a function type parameter:

```fastc
pub fn apply(cb: fn(i32) -> i32, value: i32) -> i32 {
    return cb(value);
}
```

The header declares the parameter with a typedef the generated code
defines: `int32_t apply(fc_fn_int32_t_to_int32_t cb, int32_t value);`.

## Using from C

### Compiling Together

```bash
# Generate C and a header from FastC (writes build/ctx.c, build/ctx.h
# and build/fastc_runtime.h)
fastc compile src/ctx.fc -o build/ctx.c --emit-header

# Compile everything
cc -std=c11 -c build/ctx.c -o build/ctx.o
cc -std=c11 -Ibuild -c src/main.c -o build/main.o
cc build/ctx.o build/main.o -o myprogram
```

### C Usage Example

With the opaque handle functions above in `src/ctx.fc`:

```c
// main.c
#include "ctx.h"
#include <stdio.h>

int main(void) {
    Context* ctx = context_create();
    context_add(ctx, 10);
    printf("total: %lld\n", (long long)context_add(ctx, 32));
    context_destroy(ctx);
    return 0;
}
```

This prints `total: 42`.

## Best Practices

1. **Use `@repr(C)`** for structs passed to and from C.
2. **Keep the public API simple.** Avoid exposing `opt` / `res` types.
3. **Document ownership.** Say who allocates and who frees memory.
4. **Use integer error codes.** It is the C idiom for error handling.
5. **Provide cleanup functions** for any allocated resources.
6. **Keep the C surface small.** Every function in the file is an
   exported C symbol, whether or not it is `pub`.

## Library Project Structure

```text
mylib/
├── fastc.toml
├── src/
│   ├── lib.fc          # Public API
│   └── internal.fc     # Private helpers
├── include/
│   └── mylib.h         # Generated header
└── build/
    └── mylib.c         # Generated source
```

## See Also

- [Calling C](calling-c.md) - Using C from FastC
- [Build Systems](build-systems.md) - Integration with build tools
- [Structs & Enums](../language/structs-enums.md) - Type definitions
