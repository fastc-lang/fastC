# Tutorial Examples

Work through these tutorials in order to learn FastC fundamentals.

## 01: Hello World

The minimal FastC program:

```fastc
// Every FastC program needs main() returning i32
fn main() -> i32 {
    return 0;  // Exit code 0 = success
}
```

**Key concepts:**

- `fn` declares a function
- `main` is the entry point
- `-> i32` specifies return type
- `return` exits with a value

## 02: Variables and Types

Variables are declared with `let` and require type annotations:

```fastc
fn main() -> i32 {
    // Integer types
    let integer: i32 = 42;
    let negative: i32 = -100;

    // Floating point
    let precise: f64 = 2.718281828459045;

    // Boolean
    let flag: bool = true;

    // Arithmetic
    let sum: i32 = (integer + 10);
    let product: i32 = (integer * 2);
    let quotient: i32 = (integer / 2);
    let remainder: i32 = (integer % 5);

    // Comparison returns bool
    let is_greater: bool = (integer > 10);

    return sum;
}
```

**Key concepts:**

- `let` declares variables
- Explicit type annotations: `name: type`
- Primitive types: `i32`, `f64`, `bool`
- Arithmetic and comparison operators

## 03: Functions

Functions with parameters and return values:

```fastc
// Function with parameters. `@requires` states what callers must pass:
// here, numbers small enough that the sum fits an `i32`.
@requires((a >= -1000000) && (a <= 1000000))
@requires((b >= -1000000) && (b <= 1000000))
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

// Function without return value
fn greet() -> void {
    // Do something
}

// Multiple statements
@requires((x >= -1000000) && (x <= 1000000))
fn calculate(x: i32) -> i32 {
    let doubled: i32 = (x * 2);
    let result: i32 = (doubled + 10);
    return result;
}

fn main() -> i32 {
    let sum: i32 = add(10, 20);
    greet();
    discard(calculate(sum));
    return sum;
}
```

**Key concepts:**

- Parameters with types: `name: type`
- Return type after `->`
- Functions without a return value declare `-> void`
- Call functions with `name(args)`
- `@requires(...)` before a function is a precondition: every call is
  checked against it, so the arithmetic inside can't overflow (see
  [Contracts](../language/contracts.md))

## 04: Control Flow

Conditionals and loops:

```fastc
fn main() -> i32 {
    let x: i32 = 10;

    // if-else
    if (x > 5) {
        x = (x + 1);
    } else {
        x = (x - 1);
    }

    // while loop
    let i: i32 = 0;
    while (i < 10) {
        i = (i + 1);
    }

    // for loop
    for (let j: i32 = 0; (j < 5); j = (j + 1)) {
        discard(j);
    }

    // switch statement
    return day_value(3);
}

fn day_value(day: i32) -> i32 {
    let x: i32 = 0;
    switch (day) {
        case 1: { x = 10; }
        case 2: { x = 20; }
        case 3: { x = 30; }
        default: { x = 0; }
    }

    return x;
}
```

**Key concepts:**

- `if`/`else`, `while` and `switch` conditions are parenthesized (since
  1.6 they may be left bare: `if j < n { }`)
- Each binary operation is parenthesized: `(j + 1)`. Since 1.6 a single
  operation needs none, and neither does a chain of one operator
  (`a + b + c`); see [Compact bodies](../language/compact-bodies.md)
- `while` loops
- `for (init; cond; update)` loops, with the parentheses
- `switch` with `case` and `default`

## 05: Arrays and Slices

Slices, fixed-size arrays and growable vectors:

```fastc
// Fixed-size array parameter, passed by reference. Four i32 values can
// add up to more than an i32 holds, so the sum is an i64.
fn sum4(a: ref(arr(i32, 4))) -> i64 {
    let total: i64 = 0;
    for (let i: usize = cast(usize, 0); (i < cast(usize, 4)); i = (i + cast(usize, 1))) {
        total = (total + cast(i64, at(deref(a), i)));
    }
    return total;
}

fn main() -> i32 {
    // A byte-string literal gives a slice(u8)
    let s: slice(u8) = bytes("hello");

    // Access elements with at(); the index is a usize and is bounds-checked
    let first: u8 = at(s, cast(usize, 0));

    // Growable arrays are Vec[T]
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 10);
    vec::push(addrm(v), 20);
    let n: usize = vec::len(addr(v));
    let second: i32 = vec::get(addr(v), cast(usize, 1));

    discard(first);
    discard(n);
    discard(second);
    return 0;
}
```

**Key concepts:**

- `arr(T, N)` for fixed-size arrays (as parameter and struct field types;
  there are no array literals)
- `slice(T)` for views; `bytes("...")` makes a `slice(u8)`
- `at(container, index)` for bounds-checked element access
- a sum of several `i32` values computed in an `i64`, so it can't
  overflow (`fastc fix --v3` proves it with loop invariants)
- `Vec[T]` with `vec::new`, `vec::push`, `vec::get` and `vec::len` for
  growable arrays

## 06: Pointers

References and raw pointers:

```fastc
fn increment(x: mref(i32)) -> void {
    if (deref(x) == 2147483647) {
        return;
    }
    deref(x) = (deref(x) + 1);
}

fn read_value(x: ref(i32)) -> i32 {
    return deref(x);
}

fn main() -> i32 {
    let value: i32 = 10;

    // Create mutable reference
    let ptr: mref(i32) = addrm(value);

    // Modify through reference
    increment(ptr);  // value is now 11

    // Read-only reference
    let rptr: ref(i32) = addr(value);
    let result: i32 = read_value(rptr);

    return result;
}
```

**Key concepts:**

- `ref(T)` - read-only reference
- `mref(T)` - mutable reference
- `addr(x)` / `addrm(x)` - take a `ref` / `mref` to `x`
- `deref(p)` - dereference pointer
- `raw(T)` and `rawm(T)` for unsafe pointers

## 07: Optionals

Safe handling of optional values:

```fastc
fn find_positive(value: i32) -> opt(i32) {
    if (value > 0) {
        return some(value);
    } else {
        return none(i32);
    }
}

fn safe_divide(a: i32, b: i32) -> opt(i32) {
    if (b == 0) {
        return none(i32);
    }
    return some((a / b));
}

fn main() -> i32 {
    let result: opt(i32) = find_positive(42);

    // Use if-let to safely unwrap
    if let some(value) = result {
        return value;  // 42
    } else {
        return -1;  // Handle none case
    }
}
```

**Key concepts:**

- `opt(T)` for optional values
- `some(value)` creates present optional
- `none(T)` creates absent optional
- `if let some(x) = o { ... } else { ... }` safely unwraps optionals
  (since 1.3; the 1.0 form `if let x = unwrap_checked(o)` still works)
- `is_some(o)`, `is_none(o)` and `unwrap_or(o, default)` test and default

## 08: Results

Error handling with result types:

```fastc
enum MathError {
    DivisionByZero,
    Overflow,
    InvalidInput,
}

fn safe_divide(a: i32, b: i32) -> res(i32, MathError) {
    if (b == 0) {
        return err(MathError_DivisionByZero);
    }
    return ok((a / b));
}

fn main() -> i32 {
    let result: res(i32, MathError) = safe_divide(10, 2);

    if let ok(value) = result {
        return value;  // 5
    } else err(e) {
        return -1;  // Handle error
    }
}
```

**Key concepts:**

- `res(T, E)` for result types
- `ok(value)` creates success result
- `err(error)` creates error result
- `if let ok(v) = r { ... } else err(e) { ... }` reads either side
  (since 1.3)
- `is_ok(r)`, `is_err(r)` and `unwrap_or(r, default)` test and default

## 09: Structs

User-defined data types:

```fastc
struct Point {
    x: f64,
    y: f64,
}

fn create_point(x: f64, y: f64) -> Point {
    return Point { x: x, y: y };
}

fn distance_squared(p: ref(Point)) -> f64 {
    let dx: f64 = p.x;
    let dy: f64 = p.y;
    return ((dx * dx) + (dy * dy));
}

fn main() -> i32 {
    let p: Point = create_point(3.0, 4.0);

    // Access fields
    let x_val: f64 = p.x;
    let y_val: f64 = p.y;

    discard(x_val);
    discard(y_val);
    discard(distance_squared(addr(p)));

    return 0;
}
```

**Key concepts:**

- `struct Name { fields }` defines types
- `Name { field: value }` creates instances
- `instance.field` accesses fields, also through a `ref` / `mref`
- `@repr(C)` for C-compatible layout

## 10: Enums

Enumerated types:

```fastc
enum Color {
    Red,
    Green,
    Blue,
}

enum Status {
    Pending,
    Running,
    Complete,
    Failed,
}

fn get_priority(status: Status) -> i32 {
    switch (status) {
        case Status_Running: { return 1; }
        case Status_Pending: { return 2; }
        case Status_Complete: { return 3; }
        case Status_Failed: { return 0; }
        default: { return 0; }
    }
}

fn main() -> i32 {
    let color: Color = Color_Red;
    let status: Status = Status_Running;

    let priority: i32 = get_priority(status);

    discard(color);

    return priority;
}
```

**Key concepts:**

- `enum Name { Variant1, Variant2 }` defines enums
- `EnumName_Variant` accesses variants
- `switch` for enum matching
- All cases should be handled

## Running Tutorials

```bash
# Compile and run a tutorial
fastc compile examples/tutorials/01_hello_world.fc -o /tmp/hello.c
cc /tmp/hello.c -o /tmp/hello
/tmp/hello
echo $?  # Check exit code
```

## Demo programs (used by the v1.0 test harness smoke test)

The five demo programs below double as canonical "this is a working fastC program" references and as the regression suite invoked by `bash scripts/test.sh full`. Each compiles through `fastc compile` + `cc` cleanly and exercises a different facet of the v1.0 surface.

| Program | What it shows |
|---|---|
| [`contracts_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/contracts_demo.fc) | `@requires` / `@ensures` runtime-tier contracts |
| [`closure_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/closure_demo.fc) | Anonymous closures lifted to `__lambda_N` free fns |
| [`enum_example.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/enum_example.fc) | Enum declarations + `switch` exhaustiveness checking |
| [`annotations_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/annotations_demo.fc) | `@purity` / `@complexity` / `@panics` annotations (since 1.0) |
| [`capabilities_demo.fc`](https://github.com/fastc-lang/fastC/blob/main/examples/capabilities_demo.fc) | `caps::init()` minted in `main`, cap tokens threaded through function arguments |

Run the same smoke test locally:

```bash
bash scripts/test.sh full
```

See [Testing](../getting-started/testing.md) for the harness modes.

## Next Steps

- [Advanced Examples](advanced.md) - Real-world patterns
- [Language Guide](../language/index.md) - Complete reference
- [Testing](../getting-started/testing.md) - The harness that compiles these

