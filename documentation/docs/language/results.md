# Results

A `res(T, E)` is the outcome of an operation that can fail: either `ok(value)` with a `T`, or `err(error)` with an `E`. The error is usually an enum.

Reading a `res` (`if let ok(v)`, `if let err(e)`, `is_ok`, `is_err`, `unwrap_or`) and typing `ok(x)` / `err(e)` from the context are new **since 1.3**. Before 1.3 a `res` could be built but not inspected. [Optionals](optionals.md) have the same tools for `opt(T)`.

## Creating results

`ok(x)` and `err(e)` take the other side of the `res` from the type the context expects: a `let` annotation, the target of an assignment, the function's return type, or a parameter.

```fastc
enum ParseError {
    Empty,
    NotADigit,
}

fn digit(c: u8) -> res(i32, ParseError) {
    if ((c < cast(u8, 48)) || (c > cast(u8, 57))) {
        return err(ParseError_NotADigit);
    }
    return ok(cast(i32, (c - cast(u8, 48))));
}

fn main() -> i32 {
    let a: res(i32, ParseError) = ok(42);
    let b: res(i32, ParseError) = err(ParseError_Empty);
    a = digit(cast(u8, 55));
    return 0;
}
```

There are no implicit numeric conversions: for a `res(i64, E)`, write `ok(cast(i64, 1))`.

## Reading results

### `if let ok(v)` / `if let err(e)`

`if let ok(v) = r { ... }` runs the block only when `r` is `ok`, with `v` bound to the value. The else branch may bind the error with `else err(e)`. `if let err(e) = r { ... } else ok(v) { ... }` is the mirror image. `r` is evaluated once.

```fastc
enum ParseError {
    Empty,
    NotADigit,
}

fn digit(c: u8) -> res(i32, ParseError) {
    if ((c < cast(u8, 48)) || (c > cast(u8, 57))) {
        return err(ParseError_NotADigit);
    }
    return ok(cast(i32, (c - cast(u8, 48))));
}

fn message(e: ParseError) -> raw(u8) {
    if (e == ParseError_Empty) {
        return cstr("empty");
    }
    return cstr("not a digit");
}

fn main() -> i32 {
    if let ok(d) = digit(cast(u8, 55)) {
        io::print_int(d);
        io::put_char(10);
    } else err(e) {
        io::println(message(e));
        return 1;
    }

    // An error-first check, the common shape for a fallible step:
    if let err(why) = digit(cast(u8, 120)) {
        io::println(message(why));
    }
    return 0;
}
```

The bindings are scoped to their branch. A struct literal can't follow `=` directly (its `{` would open the block): write `(P { ... })`.

### `is_ok`, `is_err` and `unwrap_or`

`is_ok(r)` and `is_err(r)` are `bool`s. `unwrap_or(r, d)` is the value of an `ok`, or `d`; both operands are evaluated, left to right, like a function call's arguments.

```fastc
enum E {
    Bad,
}

fn half(x: i32) -> res(i32, E) {
    if ((x % 2) != 0) {
        return err(E_Bad);
    }
    return ok(x / 2);
}

fn main() -> i32 {
    let r: res(i32, E) = half(10);
    if (is_ok(r) && !is_err(r)) {
        return unwrap_or(r, -1) - 5;
    }
    return 1;
}
```

## Results in contracts

`is_ok` / `is_err` (and `is_some` / `is_none` for `opt`) are allowed in `@requires`, `@ensures`, `@assert` and `@invariant`. The verifier models which variant a value holds, so these clauses are proven or disproved like any other; whatever is not proven stays a runtime check.

<!-- doc-test: verdicts traps -->
```fastc
enum E {
    Bad,
}

@ensures(is_ok(result) == (x >= 0))
fn checked(x: i32) -> res(i32, E) {
    if (x < 0) {
        return err(E_Bad);
    }
    return ok(x);
}

@ensures(is_ok(result))
fn wrong(x: i32) -> res(i32, E) {
    if (x > 9) {
        return err(E_Bad);
    }
    return ok(x);
}

fn main() -> i32 {
    return unwrap_or(checked(3), 0) - 3;
}
```

```text
checked ensures[0] proven interval
wrong ensures[0] disproved
```

`fastc prove` reports the second with a counterexample (`result is some/ok=false` and an `x` above 9) and suggests `@requires(x <= 9)`.

Since 2.0 the payload is modelled too when it is an integer or `bool` ([#285](https://github.com/fastc-lang/fastC/issues/285)): `@ensures(unwrap_or(result, 0) >= 0)` is proven from the body, and a caller assumes it. After `return other();`, the result is whatever `other`'s own `@ensures` promise (since 1.3 a caller assumes them); without one it is unknown, unless `other` is a short helper the verifier sees through (no loop, no `@ensures`, only reads its arguments; see [Getting to V3](../guides/getting-to-v3.md)), whose value is its body's.

## Results in the prelude

Since 1.3, `fs` and `proc` have `res` variants of their value-returning calls: `fs::read_bytes_res`, `fs::read_to_str_res`, `fs::stat_res`, `fs::list_dir_res` (errors are `FsError`), `proc::run_res` and `proc::output_res` (`ProcError`). The `opt` plus `last_error()` forms remain; see [fastc-core](fastc-core.md).

```fastc
fn main() -> i32 {
    let caps: Caps = caps::init();
    let path: Str = str::from_cstr(cstr("config.txt"));
    if let ok(text) = fs::read_to_str_res(addr(caps.fs_read), addr(path)) {
        io::print_str(addr(text));
        str::dispose(addrm(text));
    } else err(e) {
        io::eprintln(fs::error_message(e));
        return 1;
    }
    return 0;
}
```

## Generated C

A `res(i32, Error)` compiles to a struct, and the forms above read its fields:

```c
typedef struct fc_res_int32_t_Error {
    bool is_ok;
    int32_t ok;
    Error err;
} fc_res_int32_t_Error;

// if let ok(v) = r { ... } else err(e) { ... }
fc_res_int32_t_Error __tmp0 = r;
if (__tmp0.is_ok) { int32_t v = __tmp0.ok; ... } else { Error e = __tmp0.err; ... }
```

## Result vs optional

| Use case | Type |
|----------|------|
| A value might not exist | `opt(T)` |
| An operation can fail, and the reason matters | `res(T, E)` |
| A lookup might fail | `opt(T)` |
| Parsing might fail | `res(T, ParseError)` |

## See also

- [Optionals](optionals.md): values that may be absent
- [Contracts](contracts.md): `@requires` / `@ensures`
