# Calling C from FastC

FastC can call C functions declared in an `extern "C"` block.

## External Declarations

Declare C functions inside an `extern "C"` block. Every function needs a
return type; use `-> void` for C functions that return nothing.

```fastc
extern "C" {
    unsafe fn malloc(size: usize) -> rawm(u8);
    unsafe fn free(ptr: rawm(u8)) -> void;
    unsafe fn strlen(s: raw(u8)) -> usize;
}
```

Every function declared in an `extern` block is unsafe to call, whether
it is written `fn` or `unsafe fn` (writing `unsafe fn` says so in the
declaration). A call to one must be inside an `unsafe` block, which keeps
every FFI call visible in the source. Before 1.4 a plain `fn` in an
`extern` block could be called from safe code
([#167](https://github.com/fastc-lang/fastC/issues/167)).

fastC does not emit C prototypes for `extern` functions. The generated C
calls them by name and relies on a declaration from a C header. The
runtime header `fastc_runtime.h` includes `<stdlib.h>`, `<stdio.h>`,
`<string.h>` and a few POSIX headers, so most libc functions work as is.
For anything else, make the header visible to the C compiler (see
[Math](#math) below and [Build Systems](build-systems.md)).

## Calling External Functions

```fastc
extern "C" {
    unsafe fn strlen(s: raw(u8)) -> usize;
    unsafe fn puts(s: raw(u8)) -> i32;
}

fn main() -> i32 {
    unsafe {
        let n: usize = strlen(cstr("hello"));
        discard(puts(cstr("hello from C")));
        if (n == cast(usize, 5)) {
            return 0;
        }
        return 1;
    }
}
```

Calling an `unsafe fn` outside an `unsafe` block is rejected:

<!-- doc-test: expect-error "call to unsafe function requires unsafe block" -->
```fastc
extern "C" {
    unsafe fn strlen(s: raw(u8)) -> usize;
}

fn main() -> i32 {
    let n: usize = strlen(cstr("hello"));
    return cast(i32, n);
}
```

## Type Conversions

### Pointers

C pointers map to FastC raw pointers: `const T*` is `raw(T)` and `T*` is
`rawm(T)`. `NULL` of either type is `null(raw(T))` / `null(rawm(T))`
(since 1.4, see [NULL](#null) below). `char*` strings are `raw(u8)` / `rawm(u8)`, and `void*` is
usually declared as `rawm(u8)`. A `char **` parameter (`strtol`'s
`endptr`, `getline`, `strsep`) is `mref(rawm(u8))`, or `rawm(rawm(u8))`
when C accepts NULL, and a `const char **` is `rawm(raw(u8))`. At a
call to a C library function, fastC passes these byte pointers as the
matching `char` pointers, one or two levels deep (two since 1.4,
[#175](https://github.com/fastc-lang/fastC/issues/175)).

```fastc
extern "C" {
    // C: void* malloc(size_t size);
    unsafe fn malloc(size: usize) -> rawm(u8);

    // C: int strcmp(const char* s1, const char* s2);
    unsafe fn strcmp(s1: raw(u8), s2: raw(u8)) -> i32;
}
```

### Structs

Use `@repr(C)` for C-compatible layout:

```fastc
@repr(C)
struct Point {
    x: f64,
    y: f64,
}

extern "C" {
    unsafe fn process_point(p: raw(Point)) -> void;
}
```

### Strings

C strings are `raw(u8)`. A string literal becomes one with `cstr("...")`.
To pass the bytes of a slice, take the address of its first element and
cast the reference to a raw pointer inside the `unsafe` block (since 1.5
only `unsafe` code may make a raw pointer from a reference; the slice
must not be empty, or the bounds check on `at` traps):

```fastc
extern "C" {
    unsafe fn memcmp(a: raw(u8), b: raw(u8), n: usize) -> i32;
}

@requires(n > cast(usize, 0))
fn same_prefix(a: slice(u8), b: slice(u8), n: usize) -> bool {
    unsafe {
        let pa: raw(u8) = cast(raw(u8), addr(at(a, cast(usize, 0))));
        let pb: raw(u8) = cast(raw(u8), addr(at(b, cast(usize, 0))));
        return (memcmp(pa, pb, n) == 0);
    }
}
```

`memcmp` reads `n` bytes from both pointers, and nothing in this code
checks that the slices are that long: a correct wrapper needs the slice
lengths, which the caller has to guarantee. See
[Safe wrappers](safe-wrappers.md) for how to state such preconditions.

## Opaque Types

For C types you don't need to know the layout:

```fastc
opaque FILE;

extern "C" {
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn fclose(file: rawm(FILE)) -> i32;
    unsafe fn fread(ptr: rawm(u8), size: usize, count: usize, file: rawm(FILE)) -> usize;
}
```

## Variadic Functions

Since 1.4 an `extern` prototype can end in `...`, after at least one
named parameter, to declare a variadic C function such as `printf` or
`snprintf` ([#181](https://github.com/fastc-lang/fastC/issues/181),
[RFC 0004](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0004-ffi-variadic-null.md)).
A call passes the named parameters and then any number of further
arguments:

<!-- doc-test: run-stdout -->
```fastc
extern "C" {
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
}

fn main() -> i32 {
    let small: u8 = cast(u8, 7);
    let big: i64 = cast(i64, 9007199254740993);
    let ratio: f32 = cast(f32, 0.5);
    let n: usize = cast(usize, 3);
    unsafe {
        discard(printf(cstr("%d %lld %.2f %zu %s\n"), small, big, ratio, n, cstr("ok")));
    }
    return 0;
}
```

```text
7 9007199254740993 0.50 3 ok
```

Each argument after the named parameters must be an integer, a float,
`bool` or a raw pointer. The generated C casts it to the type C passes
it as, so the format conversion to use is fixed on every target:

| fastC argument | Passed as | Conversion |
|---|---|---|
| `bool`, `i8`, `i16`, `i32`, `u8`, `u16` | `int` | `%d` (`%c` for a byte) |
| `u32` | `unsigned int` | `%u`, `%x` |
| `i64` / `u64` | `long long` / `unsigned long long` | `%lld` / `%llu` |
| `usize` / `isize` | `size_t` / `ptrdiff_t` | `%zu` / `%td` |
| `f32`, `f64` | `double` | `%f`, `%g` |
| `raw(u8)` / `rawm(u8)` | `const char *` / `char *` | `%s` |
| any other `raw(T)` / `rawm(T)` | `void *` | `%p` |

Byte pointers are passed as `char` pointers so that `%s` accepts them;
to print one's address with `%p`, cast it to another raw pointer type
first (`cast(raw(i32), p)`), which is passed as `void *`.

fastC does not check the format string against the arguments; for
libc functions the C compiler does (`-Wformat`, part of `-Wall`), since
it sees the call with the casts above. A wrong format is undefined
behaviour in C, outside fastC's guarantees like any FFI call.

The rules, each a compile error:

- Only `extern` prototypes can be variadic; a fastC function can't.
- A struct, slice, array, `opt`, `res`, `ref` / `mref` or enum can't be
  passed through `...`: pass a raw pointer to it, or a field.
- A variadic function can only be called, not used as a function value.

<!-- doc-test: expect-error "variadic parameters (`...`) are only allowed on C functions" -->
```fastc
fn sum(count: i32, ...) -> i32 {
    return count;
}
```

<!-- doc-test: expect-error "argument 2 has type `Point`, which can't be passed through" -->
```fastc
struct Point {
    x: i32,
    y: i32,
}

extern "C" {
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
}

fn main() -> i32 {
    let p: Point = Point { x: 1, y: 2 };
    unsafe {
        discard(printf(cstr("%d\n"), p));
    }
    return 0;
}
```

Before 1.4, `...` was a parse error, and the workaround was a
fixed-arity declaration per call shape. That still compiles for libc
functions, which fastC doesn't prototype, but a variadic declaration is
the correct one: for a function fastC does prototype (one no system
header declares), the fixed-arity form would be a mismatched
declaration.

## NULL

`null(raw(T))` and `null(rawm(T))` are null raw pointers of the
written type (since 1.4,
[#176](https://github.com/fastc-lang/fastC/issues/176)). Compare a
pointer C returned against one, or pass one where C accepts NULL. Both
are allowed outside `unsafe`: creating or comparing a pointer is
harmless, and dereferencing one already needs `unsafe`.

<!-- doc-test: run-stdout -->
```fastc
opaque FILE;

extern "C" {
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn fclose(f: rawm(FILE)) -> i32;
    unsafe fn strtol(s: raw(u8), endptr: rawm(rawm(u8)), base: i32) -> i64;
    unsafe fn puts(s: raw(u8)) -> i32;
}

fn main() -> i32 {
    let n: i64 = cast(i64, 0);
    unsafe {
        let f: rawm(FILE) = fopen(cstr("/nonexistent/file"), cstr("rb"));
        if (f == null(rawm(FILE))) {
            discard(puts(cstr("fopen failed")));
        } else {
            discard(fclose(f));
        }
        // NULL for an out-parameter C lets you skip.
        n = strtol(cstr("42"), null(rawm(rawm(u8))), 10);
    }
    if (n == cast(i64, 42)) {
        return 0;
    }
    return 1;
}
```

```text
fopen failed
```

`null` takes a raw pointer type; `ref` and `mref` are never null, and
"a value or nothing" in safe code is `opt(T)`:

<!-- doc-test: expect-error "`null` needs a raw pointer type, got `ref(i32)`" -->
```fastc
fn main() -> i32 {
    let r: ref(i32) = null(ref(i32));
    return 0;
}
```

`null` is not a keyword: `null(` followed by a type is this builtin,
and a variable or function named `null` still works. A contract may
mention it (`@requires(p != null(raw(u8)))`); the verifier does not
model pointers, so such a clause keeps its runtime check and is never
proven.

## Common libc Functions

### Memory

```fastc
extern "C" {
    unsafe fn malloc(size: usize) -> rawm(u8);
    unsafe fn calloc(count: usize, size: usize) -> rawm(u8);
    unsafe fn realloc(ptr: rawm(u8), size: usize) -> rawm(u8);
    unsafe fn free(ptr: rawm(u8)) -> void;
    unsafe fn memcpy(dest: rawm(u8), src: raw(u8), n: usize) -> rawm(u8);
    unsafe fn memset(s: rawm(u8), c: i32, n: usize) -> rawm(u8);
    unsafe fn memmove(dest: rawm(u8), src: raw(u8), n: usize) -> rawm(u8);
}
```

At the default safety level, calls to `malloc`, `calloc`, `realloc` and
`free` are rejected by Power of 10 rule 3 (`P10-003`, no dynamic
allocation); `--safety-level relaxed` turns the rule off. The prelude's
`mem::alloc`, `mem::resize` and `mem::free_bytes` and the `Vec` / `Str`
types are the supported ways to allocate.

<!-- doc-test: expect-error "P10-003" -->
```fastc
extern "C" {
    unsafe fn malloc(size: usize) -> rawm(u8);
    unsafe fn free(ptr: rawm(u8)) -> void;
}

fn main() -> i32 {
    unsafe {
        let p: rawm(u8) = malloc(cast(usize, 16));
        free(p);
    }
    return 0;
}
```

### Strings

```fastc
extern "C" {
    unsafe fn strlen(s: raw(u8)) -> usize;
    unsafe fn strcpy(dest: rawm(u8), src: raw(u8)) -> rawm(u8);
    unsafe fn strncpy(dest: rawm(u8), src: raw(u8), n: usize) -> rawm(u8);
    unsafe fn strcmp(s1: raw(u8), s2: raw(u8)) -> i32;
    unsafe fn strcat(dest: rawm(u8), src: raw(u8)) -> rawm(u8);
}
```

### I/O

```fastc
extern "C" {
    unsafe fn puts(s: raw(u8)) -> i32;
    unsafe fn putchar(c: i32) -> i32;
    unsafe fn getchar() -> i32;
}
```

### Math

```fastc
extern "C" {
    unsafe fn sin(x: f64) -> f64;
    unsafe fn cos(x: f64) -> f64;
    unsafe fn sqrt(x: f64) -> f64;
    unsafe fn pow(base: f64, exp: f64) -> f64;
}
```

`fastc_runtime.h` does not include `<math.h>`, so a call to one of these
fails to compile as an implicit declaration. Include the header from the
C compiler's command line and link `libm`; on Linux, define
`_DEFAULT_SOURCE` as well, or the forced include hides POSIX
declarations the runtime header needs:

```bash
fastc compile geometry.fc -o geometry.c
cc -std=c11 -D_DEFAULT_SOURCE -include math.h geometry.c -o geometry -lm
```

For absolute values, powers and similar helpers the prelude's `math`
module (`fastc doc math`) needs no FFI.

## Safe Wrappers

Put the `unsafe` call behind a function that states the C function's
preconditions as a contract, so callers don't need `unsafe`:

```fastc
extern "C" {
    unsafe fn abs(x: i32) -> i32;
}

// C's abs(INT_MIN) is undefined behaviour; rule it out.
@requires(x > -2147483647)
pub fn abs_i32(x: i32) -> i32 {
    unsafe {
        return abs(x);
    }
}

fn main() -> i32 {
    if (abs_i32(-3) == 3) {
        return 0;
    }
    return 1;
}
```

The contract is checked (or proven) on the fastC side only; fastC trusts
the C function to do what its declaration says. The
[Safe wrappers](safe-wrappers.md) guide covers the pattern in depth:
contracts, capability parameters and ownership.

## Error Handling

Many C functions report failure through their return value. Convert it
to a `res` in the wrapper:

```fastc
extern "C" {
    unsafe fn puts(s: raw(u8)) -> i32;
}

// puts returns a non-negative number on success and EOF (negative) on error.
fn put_line(s: raw(u8)) -> res(i32, i32) {
    let r: i32 = 0;
    unsafe {
        r = puts(s);
    }
    if (r < 0) {
        return err(r);
    }
    return ok(r);
}

fn main() -> i32 {
    if let err(code) = put_line(cstr("hello")) {
        return 1;
    }
    return 0;
}
```

`errno` is a C macro, not a function, so it can't be declared in an
`extern` block.

## Callbacks

A C function that takes a callback is declared with a function pointer
type:

```fastc
// C: void qsort(void* base, size_t nmemb, size_t size,
//               int (*compar)(const void*, const void*));
extern "C" {
    unsafe fn qsort(
        base: rawm(u8),
        nmemb: usize,
        size: usize,
        compar: fn(raw(u8), raw(u8)) -> i32
    ) -> void;
}
```

A fastC `fn(raw(u8), raw(u8)) -> i32` becomes a C pointer to a function
taking `const uint8_t*`, not `const void*`, so the C compiler reports an
incompatible pointer type when such a callback is passed to `qsort`.
Callbacks only work where the C signature uses the same types fastC
emits.

## Best Practices

1. **Wrap unsafe in safe APIs.** Put the `extern` block inside a `mod`:
   its functions are then private to that module (naming one from
   outside is an error, since 1.4), and expose a `pub fn` wrapper with
   contracts. See [Safe wrappers](safe-wrappers.md).
2. **Check return values.** C functions often signal errors through them.
3. **Handle NULL.** Compare pointers C returns against `null(rawm(T))`
   inside the wrapper, and return `opt(T)` or `res(T, E)` to callers.
4. **Use `@repr(C)`** so struct layout matches C.
5. **Document ownership.** Say who owns and who frees memory.

## See Also

- [Safe wrappers](safe-wrappers.md) - Contracts and capabilities for FFI wrappers
- [Unsafe Code](../language/unsafe.md) - Unsafe blocks and functions
- [Pointers](../language/pointers.md) - Raw pointer types
- [Exposing APIs](exposing-api.md) - Making FastC callable from C
