# Advanced Examples

Real-world patterns and techniques for FastC programs.

## FFI with libc

Calling C library functions from FastC:

```fastc
// Declare libc functions. `unsafe fn` makes every call need `unsafe`.
extern "C" {
    unsafe fn memset(ptr: rawm(u8), value: i32, size: usize) -> rawm(u8);
    unsafe fn strlen(s: raw(u8)) -> usize;
    unsafe fn puts(s: raw(u8)) -> i32;
}

// Allocation goes through the prelude's `mem` module: direct malloc/free
// calls are rejected by Power of 10 rule 3 at the default safety level.
fn alloc_zeroed(size: usize) -> rawm(u8) {
    unsafe {
        let ptr: rawm(u8) = mem::alloc(size);   // an `unsafe fn` since 1.5
        discard(memset(ptr, 0, size));
        return ptr;
    }
}

fn main() -> i32 {
    let buffer: rawm(u8) = alloc_zeroed(cast(usize, 100));
    unsafe {
        discard(puts(cstr("hello from libc")));
        mem::free_bytes(buffer);
    }
    return 0;
}
```

The full version is
[`examples/advanced/ffi_libc.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/advanced/ffi_libc.fc).

**Pattern:** Wrap unsafe FFI calls in safe functions with proper error
handling. [Safe wrappers](../c-interop/safe-wrappers.md) adds contracts
and capability parameters to the wrapper.

## State Machine

Using enums for state machines:

```fastc
enum LightState {
    Red,
    Yellow,
    Green,
}

enum LightEvent {
    Timer,
    Emergency,
    Reset,
}

fn transition(current: LightState, event: LightEvent) -> LightState {
    switch (event) {
        case LightEvent_Emergency: {
            return LightState_Red;
        }
        case LightEvent_Reset: {
            return LightState_Red;
        }
        case LightEvent_Timer: {
            switch (current) {
                case LightState_Red: { return LightState_Green; }
                case LightState_Green: { return LightState_Yellow; }
                case LightState_Yellow: { return LightState_Red; }
            }
        }
    }
}

fn get_duration(state: LightState) -> i32 {
    switch (state) {
        case LightState_Red: { return 30; }
        case LightState_Yellow: { return 5; }
        case LightState_Green: { return 25; }
    }
}
```

**Pattern:** Use nested switch statements for state/event combinations.

## Error Handling Patterns

Multiple error handling approaches:

### Pattern 1: Optional Return

```fastc
fn find_char(s: slice(u8), target: u8, length: i32) -> opt(i32) {
    let i: i32 = 0;
    while (i < length) {
        if (at(s, cast(usize, i)) == target) {
            return some(i);
        }
        i = (i + 1);
    }
    return none(i32);
}
```

### Pattern 2: Error Code via Out Parameter

```fastc
fn divide_safe(a: i32, b: i32, result: mref(i32)) -> i32 {
    if (b == 0) {
        return -1;  // Error
    }
    deref(result) = (a / b);
    return 0;  // Success
}
```

### Pattern 3: Chained Operations

```fastc
// Returns a negative number on failure.
fn process_input(x: i32) -> i32 {
    if ((x < 0) || (x > 1000)) {
        return -1;
    }
    return (x * 2);
}

fn chain_operations(input: i32) -> opt(i32) {
    let step1: i32 = process_input(input);
    if (step1 < 0) {
        return none(i32);
    }

    let step2: i32 = process_input(step1);
    if (step2 < 0) {
        return none(i32);
    }

    return some(step2);
}
```

## Algorithms

Common algorithm implementations:

### Binary Search

Search a sorted slice in the half-open interval `[low, high)`. Start with
`low = 0` and `high = s.len`. The length itself signals a missing value.

```fastc
@requires(low <= high)
@requires(high <= s.len)
@decreases(high - low)
fn binary_search(s: slice(i32), target: i32, low: usize, high: usize) -> usize {
    if (low >= high) {
        return s.len;
    }

    let mid = low + ((high - low) / 2);
    let mid_val = at(s, mid);

    if (mid_val == target) {
        return mid;
    } else if (mid_val > target) {
        return binary_search(s, target, low, mid);
    } else {
        return binary_search(s, target, (mid + 1), high);
    }
}
```

### GCD (Euclidean Algorithm)

Use unsigned inputs so the remainder is nonnegative. Both functions
return zero for `(0, 0)`. Widen the product to accommodate any two `u32`
operands. The executable example also demonstrates a subtraction variant
with explicit termination measures.

```fastc
fn gcd(a: u32, b: u32) -> u32 {
    while (b != 0) {
        let temp = b;
        b = (a % b);
        a = temp;
    }
    return a;
}

fn lcm(a: u32, b: u32) -> u64 {
    let d = gcd(a, b);
    if (d == 0) {
        return 0;
    }
    return cast(u64, a / d) * cast(u64, b);
}
```

### Fast Power (Exponentiation by Squaring)

Here `none` signals overflow. After consuming the last exponent bit,
skip the final square: `pow(9223372036854775807, 1)` fits even though
the square would overflow.

```fastc
fn pow(base: i64, exp: u32) -> opt(i64) {
    let result: i64 = 1;
    let b = base;
    let e = exp;

    while (e > 0) {
        if ((e % 2) == 1) {
            if let some(product) = math::checked_mul_i64(result, b) {
                result = product;
            } else {
                return none(i64);
            }
        }
        e = (e / 2);
        if (e > 0) {
            if let some(square) = math::checked_mul_i64(b, b) {
                b = square;
            } else {
                return none(i64);
            }
        }
    }
    return some(result);
}
```

## Recursion Patterns

### Factorial

```fastc
fn factorial(n: i32) -> i32 {
    if (n <= 1) {
        return 1;
    }
    return (n * factorial(n - 1));
}
```

### Fibonacci

```fastc
fn fibonacci(n: i32) -> i32 {
    if (n <= 0) { return 0; }
    if (n == 1) { return 1; }
    return (fibonacci(n - 1) + fibonacci(n - 2));
}
```

### Tail-Recursive Sum

```fastc
fn sum_to_n(n: i32, acc: i32) -> i32 {
    if (n <= 0) {
        return acc;
    }
    return sum_to_n((n - 1), (acc + n));
}
```

## Bitwise Operations

Working with flags and bit manipulation:

```fastc
const FLAG_READ: u32 = cast(u32, 1);      // 0001
const FLAG_WRITE: u32 = cast(u32, 2);     // 0010
const FLAG_EXEC: u32 = cast(u32, 4);      // 0100

fn has_flag(flags: u32, flag: u32) -> bool {
    return ((flags & flag) != cast(u32, 0));
}

fn set_flag(flags: u32, flag: u32) -> u32 {
    return (flags | flag);
}

fn clear_flag(flags: u32, flag: u32) -> u32 {
    return (flags & (~flag));
}

fn toggle_flag(flags: u32, flag: u32) -> u32 {
    return (flags ^ flag);
}
```

## Type Patterns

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

C callers see `Context*` and never touch the fields directly; see
[Exposing APIs](../c-interop/exposing-api.md#opaque-handle-pattern).

### Builder Pattern

```fastc
struct Config {
    timeout: i32,
    retries: i32,
    debug: bool,
}

fn config_new() -> Config {
    return Config { timeout: 30, retries: 3, debug: false };
}

fn config_with_timeout(cfg: Config, timeout: i32) -> Config {
    return Config { timeout: timeout, retries: cfg.retries, debug: cfg.debug };
}

fn config_with_debug(cfg: Config, debug: bool) -> Config {
    return Config { timeout: cfg.timeout, retries: cfg.retries, debug: debug };
}
```

## Unsafe Patterns

Safe wrappers for unsafe operations:

```fastc
// Safe read through a raw pointer: the caller passes the length, and
// the wrapper checks the index before the unsafe access.
fn read_at(p: raw(i32), n: usize, i: usize) -> opt(i32) {
    if (i >= n) {
        return none(i32);
    }
    unsafe {
        return some(at(p, i));
    }
}

// Safe write, with the same check
fn write_at(p: rawm(i32), n: usize, i: usize, value: i32) -> bool {
    if (i >= n) {
        return false;
    }
    unsafe {
        at(p, i) = value;
    }
    return true;
}
```

The check is only as good as `n`: nothing ties it to the memory `p`
points to, so the wrapper trusts its caller for that.

## Best Practices

1. **Wrap unsafe code** - Expose safe APIs that hide unsafe internals
2. **Use enums for states** - Makes invalid states unrepresentable
3. **Return optionals** - Instead of sentinel values like -1 or NULL
4. **Document ownership** - Who allocates, who frees?
5. **Check all errors** - Don't ignore return codes
6. **Keep functions small** - Single responsibility principle

## End-to-end demos (use multiple fastc-core packages)

These programs each compose two or more fastc-core packages into a small but realistic application. Each is in the canonical [`examples/`](https://github.com/fastc-lang/fastC/tree/main/examples) directory.

| Demo | Packages exercised | What it does |
|---|---|---|
| [`launch_set_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/launch_set_demo.fc) | `cli` + `log` + `json` + `toml` + `http` | The integrated v1.0 demo — argv parsing, structured logging, a config-driven HTTP fetch, JSON field extraction |
| [`http_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/http_demo.fc) | `http` + `caps` | An HTTP-status fetch through `http::get_status(c: ref(CapNetConnect), ...)` |
| [`cli_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/cli_demo.fc) | `cli` | `mod cli` argv + flag parsing (`flag_value`, `flag_int`, `has_flag`) |
| [`fs_cap_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/fs_cap_demo.fc) | `fs` + `caps` | Copy a file with `fs::read_bytes` (`CapFsRead`) and `fs::write_bytes` (`CapFsWrite`), reporting errors on stderr |
| [`dir_walk_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/dir_walk_demo.fc) | `fs` + `caps` | Walk a directory tree with `fs::list_dir` and `fs::stat`, without following symlinks |
| [`grep_lite.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/grep_lite.fc) | `io` + `cli` + `str` | Print the stdin lines that contain a pattern, using `io::read_line`; needs no capability |
| [`proc_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/proc_demo.fc) | `proc` + `caps` | Run `echo` with an argv array through `proc::output` (`CapProcSpawn`, no shell) |

Each one is a complete, runnable fastC program. Read them as templates for combining cap-typed I/O with the fastc-core package APIs.

See [fastc-core](../language/fastc-core.md) for the full package catalog.

## See Also

- [Tutorials](tutorials.md) - Basic concepts
- [Unsafe Code](../language/unsafe.md) - Unsafe patterns
- [C Interop](../c-interop/index.md) - FFI details
- [fastc-core](../language/fastc-core.md) - Standard library modules and their status

