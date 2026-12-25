# Functions

Functions are the basic building blocks of FastC programs.

## Function Declaration

```text
fn function_name(param1: Type1, param2: Type2) -> ReturnType {
    // body
    return value;
}
```

Every parameter has a type and every function states its return type,
`void` included.

### Example

```fastc
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn multiply(x: i32, y: i32) -> i32 {
    return x * y;
}
```

## Void Functions

Functions that don't return a value declare `-> void`:

```fastc
fn greet(name: raw(u8)) -> void {
    io::println(name);
}

fn log_error(code: i32) -> void {
    io::eprint_i64(cast(i64, code));
}
```

Since 1.6 a function that returns nothing may leave out `-> void`
(see [Compact bodies](compact-bodies.md)):

```fastc
fn greet(name: raw(u8)) {
    io::println(name);
}
```

`fn main` must still return `i32`, the exit status:

<!-- doc-test: expect-error "`fn main` must return `i32`" -->
```fastc
fn main() {
}
```

## Calling Functions

```fastc
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn greet(name: raw(u8)) -> void {
    io::println(name);
}

fn main() -> i32 {
    let result: i32 = add(10, 20);
    greet(cstr("Alice"));
    return (result - 30);
}
```

## The main Function

Every executable needs a `main` function:

```fastc
fn main() -> i32 {
    // Program entry point
    return 0;  // Exit code
}
```

The return value becomes the process exit code.

## Parameters

### Pass by Value

By default, parameters are passed by value (copied):

```fastc
fn double(x: i32) -> i32 {
    return x * 2;
}
```

### Pass by Reference

Use reference types to pass by reference:

```fastc
fn increment(x: mref(i32)) -> void {
    deref(x) = deref(x) + 1;
}

fn main() -> i32 {
    let value: i32 = 10;
    increment(addrm(value));
    // value is now 11
    return (value - 11);
}
```

`addr(x)` gives a `ref(T)` (read-only); a `mref(T)` parameter needs
`addrm(x)`.

## Recursion

Functions can call themselves:

```fastc
fn factorial(n: i32) -> i32 {
    if (n <= 1) {
        return 1;
    }
    return n * factorial(n - 1);
}

fn fibonacci(n: i32) -> i32 {
    if (n <= 1) {
        return n;
    }
    return fibonacci(n - 1) + fibonacci(n - 2);
}
```

## Guaranteed Tail Calls: `become`

Since 1.6 (RFC 0024). `become f(args);` returns `f(args)`
like `return f(args);`, but the caller's frame is gone before `f` runs,
so a chain of tail calls (a loop written as recursion, a state machine,
an interpreter whose handlers jump to each other) runs in constant stack
space at every optimisation level.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;

@requires(n <= 100000000)
@requires(acc <= (cast(u64, 18446744073709551615) - (cast(u64, n) * cast(u64, 3))))
fn count(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become count(n - 1, acc + 3);
}

fn main() -> i32 {
    // Fifty million frames would overflow the stack; this is a loop.
    print_int(cast(i32, count(50000000, 0) / 1000000));
    return 0;
}
```

```text
150
```

- `f(args)` must be a direct call by name to a fastC function: not a
  function pointer, a method call, an `extern` C function or a generic
  function.
- A call to the function itself becomes a jump back to its start, before
  its `@requires` checks (which run again, as on a call). Every C
  compiler builds it.
- A call to another function needs exactly the same parameter and return
  types, and is a C `return` marked `__attribute__((musttail))`: Clang 13
  and later and GCC 15 and later make it a tail call or refuse to
  compile. Other C compilers (MSVC, older GCC) stop at an `#error` in
  the generated C, so a tail call never silently becomes an ordinary
  call.
- The frame is gone, so `become` refuses a pending `defer`, `addr` /
  `addrm` in an argument, and a local that may hold a pointer (a
  reference, slice, raw pointer, struct or array) in an argument. Pass
  scalars, parameters and constants.
- For proofs it is `return f(args)`: the callee's `@requires` is a
  call-site obligation, and its `@ensures` are assumed. The caller's
  `@ensures` can't be checked at a `become` (the check would run after
  the callee returns), so in a function that uses `become` every
  `@ensures` must be proven (at V1 and above), or the build fails.

## Forward References

Functions can be called before they're defined:

```fastc
fn main() -> i32 {
    return helper();  // OK: forward reference
}

fn helper() -> i32 {
    return 42;
}
```

## Unsafe Functions

Functions that require unsafe context to call:

```fastc
unsafe fn dangerous_operation(ptr: rawm(i32)) -> void {
    deref(ptr) = 42;
}

fn main() -> i32 {
    let x: i32 = 0;
    unsafe {
        dangerous_operation(cast(rawm(i32), addrm(x)));
    }
    if (x == 42) {
        return 0;
    }
    return 1;
}
```

Calling an `unsafe fn` outside an `unsafe` block is a type error ("call
to unsafe function requires unsafe block").

See [Unsafe Code](unsafe.md) for details.

## Public Functions

In a library, mark functions as public with `pub`:

```fastc
pub fn public_api() -> i32 {
    return internal_helper();
}

fn internal_helper() -> i32 {
    return 42;
}
```

## Generated C Code

A FastC function:

```fastc
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}
```

Compiles to (the `#line` directives that map C back to the `.fc` source
are left out, and temporary numbers vary):

```c
int32_t add(int32_t a, int32_t b) {
    int32_t __tmp186;
    if (__builtin_add_overflow(a, b, (&__tmp186))) {
        fc_trap();
    }
    return __tmp186;
}
```

Note the automatic overflow checking for safe arithmetic.

## Best Practices

1. **Keep functions small** - Each function should do one thing
2. **Use descriptive names** - `calculate_total` not `calc`
3. **Document parameters** - Comment what each parameter means
4. **Return early** - Use early returns for error cases
5. **Prefer references for large types** - Avoid copying large structs
