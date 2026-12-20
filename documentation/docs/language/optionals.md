# Optionals

Optionals represent values that may or may not be present. They eliminate null pointer errors by making absence explicit.

## The opt(T) Type

An `opt(T)` can be either:

- `some(value)` - Contains a value of type T
- `none(T)` - Contains no value

The examples on this page are compiled by the test suite, so they show
syntax the parser accepts.

## Creating Optionals

`some(value)` wraps a value; `none(T)` is the empty optional of type `T`:

```fastc
fn main() -> i32 {
    let present: opt(i32) = some(42);
    let absent: opt(i32) = none(i32);
    let ratio: opt(f64) = some(3.14);
    discard(present);
    discard(absent);
    discard(ratio);
    return 0;
}
```

## Checking for Values

### Using if-let

`if let` with `unwrap_checked` is the way to get the value out. The
binding exists only in the first block, and the `else` block runs for
`none`:

```fastc
fn process(maybe_value: opt(i32)) -> i32 {
    if let value = unwrap_checked(maybe_value) {
        // `value` is an i32 here, not an opt(i32)
        return (value * 2);
    } else {
        // the none case
        return 0;
    }
}

fn main() -> i32 {
    return process(some(21));
}
```

The right-hand side must be `unwrap_checked(...)`. `if let value = maybe_value`
and `if let some(value) = maybe_value` are parse errors ("expected
'unwrap_checked' in if-let"). There is no `match` on optionals.

### Example: Safe Division

```fastc
fn safe_divide(a: i32, b: i32) -> opt(i32) {
    if (b == 0) {
        return none(i32);
    }
    return some((a / b));
}

fn main() -> i32 {
    let result: opt(i32) = safe_divide(10, 2);
    if let value = unwrap_checked(result) {
        return value; // 5
    }
    return -1; // division failed
}
```

Binary operators need parentheses wherever they appear in a larger
expression, including inside `some(...)` and conditions: `some((a / b))`,
`if (b == 0)`.

## Patterns with Optionals

### Early Return Pattern

```fastc
struct User {
    id: i32,
    age: i32,
}

fn find_user(id: i32) -> opt(User) {
    if (id != 7) {
        return none(User);
    }
    return some(User { id: id, age: 30 });
}

fn user_age(id: i32) -> opt(i32) {
    if let user = unwrap_checked(find_user(id)) {
        return some(user.age);
    }
    return none(i32);
}

fn main() -> i32 {
    if let age = unwrap_checked(user_age(7)) {
        return age;
    }
    return -1;
}
```

### Default Value Pattern

```fastc
fn get_or_default(maybe: opt(i32), fallback: i32) -> i32 {
    if let value = unwrap_checked(maybe) {
        return value;
    }
    return fallback;
}

fn main() -> i32 {
    let x: opt(i32) = none(i32);
    return get_or_default(x, 42); // 42
}
```

### Transform Pattern

```fastc
fn double_if_present(maybe: opt(i32)) -> opt(i32) {
    if let value = unwrap_checked(maybe) {
        return some((value * 2));
    }
    return none(i32);
}

fn main() -> i32 {
    let doubled: opt(i32) = double_if_present(some(4));
    if let v = unwrap_checked(doubled) {
        return v; // 8
    }
    return 0;
}
```

## Common Use Cases

### Optional Struct Fields

```fastc
struct Config {
    port: i32,
    timeout: opt(i32),
}

fn timeout_or(cfg: Config, fallback: i32) -> i32 {
    if let t = unwrap_checked(cfg.timeout) {
        return t;
    }
    return fallback;
}

fn main() -> i32 {
    let cfg: Config = Config { port: 8080, timeout: none(i32) };
    discard(cfg.port);
    return timeout_or(cfg, 30);
}
```

### Lookup Functions

```fastc
fn find_index(v: ref(Vec[i32]), target: i32) -> opt(usize) {
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        if (vec::get(v, i) == target) {
            return some(i);
        }
        i = (i + cast(usize, 1));
    }
    return none(usize);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 4);
    vec::push(addrm(v), 6);
    if let i = unwrap_checked(find_index(addr(v), 6)) {
        return cast(i32, i); // 1
    }
    return -1;
}
```

## Generated C Code

An `opt(i32)` compiles to a struct:

```c
typedef struct fc_opt_int32_t {
    bool has_value;
    int32_t value;
} fc_opt_int32_t;
```

Creating values:

```c
// some(42) becomes:
(fc_opt_int32_t){ .has_value = true, .value = 42 }

// none(i32) becomes:
(fc_opt_int32_t){ .has_value = false }
```

## Best Practices

1. **Prefer optionals over sentinel values** - Use `opt(i32)` instead of `-1` for "not found"
2. **Always use if-let** - `if let v = unwrap_checked(o) { ... }`; there is no other way to read the value
3. **Return early with none** - Makes error paths clear
4. **Document when functions return none** - Explain the conditions

## Comparison with C

| C Pattern | FastC Pattern |
|-----------|---------------|
| `return NULL` | `return none(T)` |
| `if (ptr != NULL)` | `if let value = unwrap_checked(opt)` |
| `-1` for "not found" | `none(i32)` |
| Out parameters | Return `opt(T)` |

## See Also

- [Results](results.md) - For operations that can fail with error info
- [Pointers](pointers.md) - For nullable pointers
