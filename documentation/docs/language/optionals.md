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

`if let some(value) = maybe { ... }` is the way to get the value out
(since 1.3). The binding exists only in the first block, and
the `else` block runs for `none`. `maybe` is evaluated once:

```fastc
fn process(maybe_value: opt(i32)) -> i32 {
    if let some(value) = maybe_value {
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

The older spelling `if let value = unwrap_checked(maybe_value) { ... }`
means the same and still works (it was the only form before 1.3).
`if let value = maybe_value` without `some(...)` is a parse error. Since
1.6 `match` reads an optional too, and must handle both
cases: `match o { some(v) => { ... } none => { ... } }` (see
[Match](structs-enums.md#match)). A struct literal can't follow `=`
directly (its `{` would open the block): write `(P { ... })`.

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
    if let some(value) = result {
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
    if let some(user) = find_user(id) {
        return some(user.age);
    }
    return none(i32);
}

fn main() -> i32 {
    if let some(age) = user_age(7) {
        return age;
    }
    return -1;
}
```

### Default Value Pattern

```fastc
fn get_or_default(maybe: opt(i32), fallback: i32) -> i32 {
    if let some(value) = maybe {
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
    if let some(value) = maybe {
        return some((value * 2));
    }
    return none(i32);
}

fn main() -> i32 {
    let doubled: opt(i32) = double_if_present(some(4));
    if let some(v) = doubled {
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
    if let some(t) = cfg.timeout {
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
    if let some(i) = find_index(addr(v), 6) {
        return cast(i32, i); // 1
    }
    return -1;
}
```

## Testing and defaulting: `is_some`, `is_none` and `unwrap_or` (since 1.3)

`is_some(o)` and `is_none(o)` are `bool`s. `unwrap_or(o, d)` is the value, or `d` when there is none; both operands are evaluated, left to right.

```fastc
fn find_index(data: ref(Vec[i32]), target: i32) -> opt(usize) {
    let i: usize = cast(usize, 0);
    while (i < (deref(data)).len) {
        if (vec::get(data, i) == target) {
            return some(i);
        }
        i = i + cast(usize, 1);
    }
    return none(usize);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 7);
    let where_7: opt(usize) = find_index(addr(v), 7);
    let missing: opt(usize) = find_index(addr(v), 8);
    if (is_some(where_7) && is_none(missing)) {
        let at_or_end: usize = unwrap_or(missing, (deref(addr(v))).len);
        vec::release(addrm(v));
        if (at_or_end == cast(usize, 1)) {
            return 0;
        }
        return 1;
    }
    vec::release(addrm(v));
    return 1;
}
```

## Optionals in contracts

`is_some` / `is_none` are allowed in `@requires`, `@ensures`, `@assert` and `@invariant` (since 1.3). The verifier models whether a value is present, so `@requires(is_some(o))` is checked at each call site and `@ensures(is_some(result))` is proven from the body when every `return` gives `some`; see [Results](results.md#results-in-contracts) for what is and is not modelled.

<!-- doc-test: verdicts -->
```fastc
@requires(is_some(o))
fn get(o: opt(i32)) -> i32 {
    return unwrap_or(o, 0);
}

@ensures(is_some(result) == (b != cast(u32, 0)))
fn safe_divide(a: u32, b: u32) -> opt(u32) {
    if (b == cast(u32, 0)) {
        return none(u32);
    }
    return some(a / b);
}

fn main() -> i32 {
    return get(some(7)) - 7;
}
```

```text
get requires[0] runtime
safe_divide ensures[0] proven interval
main::call0->get call_site[0] proven interval
```

The `@requires` itself stays a check on entry (a caller outside the proof could pass `none`); the call `get(some(7))` is proven.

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
2. **Read with if-let or unwrap_or** - `if let some(v) = o { ... }` binds the value; `unwrap_or(o, d)` supplies a default
3. **Return early with none** - Makes error paths clear
4. **Document when functions return none** - Explain the conditions

## Comparison with C

| C Pattern | FastC Pattern |
|-----------|---------------|
| `return NULL` | `return none(T)` |
| `if (ptr != NULL)` | `if let some(value) = opt` or `is_some(opt)` |
| `p ? *p : dflt` | `unwrap_or(opt, dflt)` |
| `-1` for "not found" | `none(i32)` |
| Out parameters | Return `opt(T)` |

## See Also

- [Results](results.md) - For operations that can fail with error info
- [Pointers](pointers.md) - For nullable pointers
