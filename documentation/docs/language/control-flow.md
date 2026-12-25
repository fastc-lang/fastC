# Control Flow

FastC provides familiar control flow constructs for conditionals and loops.

## If Statements

The condition of `if`, `while`, `for` and `switch` is always in
parentheses, and the body is always a block in braces.

### Basic If

```text
if (condition) {
    // executed if condition is true
}
```

### If-Else

```text
if (condition) {
    // executed if true
} else {
    // executed if false
}
```

### If-Else If-Else

```text
if (condition1) {
    // ...
} else if (condition2) {
    // ...
} else {
    // ...
}
```

### Example

```fastc
fn classify(n: i32) -> i32 {
    if (n < 0) {
        return -1;
    } else if (n == 0) {
        return 0;
    } else {
        return 1;
    }
}
```

Since 1.6 the parentheses around a condition may be left out, for `if`,
`while` and `switch` (see [Compact bodies](compact-bodies.md)). The braces
stay mandatory:

```fastc
fn classify(n: i32) -> i32 {
    if n < 0 {
        return -1;
    }
    return 1;
}
```

A struct literal cannot appear at the top level of a bare condition: its
`{` would open the block. Parenthesise the condition then.

## If-Let: unwrapping `opt` and `res`

`if let` runs its block only when the value holds the variant the
pattern names, with the payload bound to a name:

```fastc
enum E {
    Bad,
}

fn double(maybe: opt(i32)) -> i32 {
    if let some(value) = maybe {
        // value is i32 here, not opt(i32)
        return (value * 2);
    } else {
        return 0;
    }
}

fn describe(r: res(i32, E)) -> i32 {
    if let ok(v) = r {
        return v;
    } else err(e) {
        // since 1.3: the else branch may bind the error
        return -1;
    }
}

fn main() -> i32 {
    return double(some(2)) + describe(err(E_Bad));
}
```

`if let err(e) = r { } else ok(v) { }` is the mirror image. The 1.0
form `if let value = unwrap_checked(maybe) { }` still works. The value
is evaluated once. A struct literal can't follow `=` directly (the `{`
opens the block); wrap it in parentheses.

See [Optionals](optionals.md) and [Results](results.md) for more details.

## Match

Since 1.6, `match` picks an arm by the variant of an enum,
an `opt` or a `res`, and binds the payload. It is **exhaustive**: every
variant has an arm, or a final `_` arm covers the rest.

```fastc
enum Cmd {
    Move(i32, i32),
    Say(i32),
    Quit,
}

fn run(c: Cmd) -> i32 {
    match c {
        Cmd_Move(dx, dy) => {
            if ((dx < -100) || (dx > 100) || (dy < -100) || (dy > 100)) {
                return 0;
            }
            return (dx + dy);
        }
        Cmd_Say(_) => {
            return 1;
        }
        Cmd_Quit => {
            return -1;
        }
    }
}

fn first(r: res(i32, Cmd)) -> i32 {
    match r {
        ok(v) => {
            return v;
        }
        err(_) => {
            return 0;
        }
    }
}

fn main() -> i32 {
    if ((run(Cmd_Move(1, 2)) == 3) && (first(ok(4)) == 4)) {
        return 0;
    }
    return 1;
}
```

Arms are blocks; `break` and `continue` in an arm apply to the enclosing
loop. See [Enums with data](structs-enums.md#enums-with-data) for the
patterns, `if let E_V(x) = e`, `is(e, E_V)` and how payloads are bound.

## While Loops

```text
while (condition) {
    // loop body
}
```

### Example

```fastc
fn countdown(start: i32) -> i32 {
    let n: i32 = start;
    let steps: i32 = 0;
    while (n > 0) {
        steps = steps + 1;
        n = n - 1;
    }
    return steps;
}
```

## For Loops

fastC uses C-style for loops, with the three clauses in parentheses:

```text
for (init; condition; update) {
    // loop body
}
```

### Example

```fastc
fn sum_to_n(n: i32) -> i32 {
    let total: i32 = 0;
    for (let i: i32 = 1; i <= n; i = i + 1) {
        total = total + i;
    }
    return total;
}
```

### Iterating Over a Range

<!-- doc-test: fragment -->
```fastc
for (let i: i32 = 0; i < 10; i = i + 1) {
    // i goes from 0 to 9
}
```

### Countdown

<!-- doc-test: fragment -->
```fastc
for (let i: i32 = 10; i > 0; i = i - 1) {
    // i goes from 10 to 1
}
```

## Break and Continue

### Break

Exit a loop early. A slice's length can't be read in fastC, so the
functions below take it as a parameter:

```fastc
fn find_first_negative(data: slice(i32), n: usize) -> i32 {
    let result: i32 = -1;
    for (let i: usize = cast(usize, 0); i < n; i = i + cast(usize, 1)) {
        if (at(data, i) < 0) {
            result = at(data, i);
            break;
        }
    }
    return result;
}
```

### Continue

Skip to the next iteration:

```fastc
fn sum_positive(data: slice(i32), n: usize) -> i32 {
    let total: i32 = 0;
    for (let i: usize = cast(usize, 0); i < n; i = i + cast(usize, 1)) {
        if (at(data, i) < 0) {
            continue;
        }
        total = total + at(data, i);
    }
    return total;
}
```

## Switch Statements

Match a value against constant cases:

```text
switch (expression) {
    case value1:
        // ...
    case value2:
        // ...
    default:
        // ...
}
```

Cases do not fall through: after a case's statements run, control
leaves the `switch`, as if each case ended in `break`.

So a case cannot share the next case's body. Since 1.6 a `case` with no
statements is an error, because in C `case 2: case 3: { ... }` runs the
body for 2 and in fastC it would run nothing. Give each value its own body
(call a function for shared code), or write `case 2: {}` for a value that
should do nothing.

### Example

```fastc
fn day_name(day: i32) -> i32 {
    switch (day) {
        case 1:
            return 1;  // Monday
        case 2:
            return 2;  // Tuesday
        case 3:
            return 3;  // Wednesday
        default:
            return 0;  // Unknown
    }
}
```

### With Enums

A `switch` works on an enum whose variants carry no data. For one with
data, and to have every variant checked without a `default`, use
[`match`](#match).

```fastc
enum Status {
    Pending,
    Running,
    Complete,
    Failed,
}

fn handle_status(status: Status) -> i32 {
    switch (status) {
        case Status_Pending:
            return 0;
        case Status_Running:
            return 1;
        case Status_Complete:
            return 2;
        case Status_Failed:
            return -1;
        default:
            return -2;
    }
}
```

## Defer

`defer { ... }` schedules a block to run when the enclosing block is left:
at its closing brace, or at a `return`, `break` or `continue` that leaves
it. Several `defer`s run in reverse order (last registered, first run). Use
it to keep a release next to the acquisition it pairs with.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

fn show(n: i32) -> void {
    print_int(n);
    put_char(10);
}

fn work(fail: bool) -> i32 {
    show(1);
    defer {
        show(9);
    }
    defer {
        show(8);
    }
    if (fail) {
        return -1;
    }
    show(2);
    return 0;
}

fn main() -> i32 {
    discard(work(false));
    discard(work(true));
    return 0;
}
```

```text
1
2
8
9
1
8
9
```

A deferred block runs after the `return` value is computed. `defer` blocks
are not modelled by the verifier: a function that uses `defer` gets no
static proofs of its `@ensures` (they stay runtime checks; see
[THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md)).

## Return Statements

Exit a function and optionally return a value:

```fastc
fn early_return(x: i32) -> i32 {
    if (x < 0) {
        return -1;  // Early return
    }

    // Normal processing
    return x * 2;
}
```

### Void Functions

Use `return;` without a value:

```fastc
fn maybe_log(should_log: bool) -> void {
    if (!should_log) {
        return;  // Early exit
    }
    io::println(cstr("logging"));
}
```

## Conditions Must Be Boolean

Unlike C, conditions must be explicitly boolean. This is rejected:

<!-- doc-test: expect-error "condition must be bool, got `i32`" fragment -->
```fastc
let x: i32 = 5;

// Error: i32 is not bool
if (x) {
    x = 0;
}
```

Compare explicitly instead:

<!-- doc-test: fragment -->
```fastc
let x: i32 = 5;

// Correct: explicit comparison
if (x != 0) {
    x = 0;
}
```

## Short-Circuit Evaluation

Logical operators `&&` and `||` short-circuit:

```fastc
fn a() -> bool {
    return false;
}

fn b() -> bool {
    io::println(cstr("b called"));
    return true;
}

fn main() -> i32 {
    // b() is only called if a() returns true
    if (a() && b()) {
        return 1;
    }
    // b() is only called if a() returns false
    if (a() || b()) {
        return 0;
    }
    return 2;
}
```

This prints `b called` once. Mixing `&&` and `||` needs parentheses,
like every other chain of binary operators: `(p && q) || r`, never
`p && q || r`.
