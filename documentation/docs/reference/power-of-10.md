# NASA/JPL Power of 10: Safety-Critical Code

This page maps NASA/JPL's "Power of 10" rules for safety-critical code to what fastC checks. fastC is not certified for any safety standard; the checks below are a subset of the rules, implemented as simple static passes.

## Introduction

The Power of 10 rules were published in 2006 by Gerard J. Holzmann of NASA's Jet Propulsion Laboratory. These rules are designed to make critical software more analyzable and verifiable.

fastC checks five of the rules (1, 2, 3, 4 and 9) with a static pass
over the source, at the level chosen with `--safety-level`. The other
five are met by the language's design, partly met, or not checked;
the table below says which. The checks are syntactic and deliberately
simple, so read each rule's section for exactly what is and is not
caught.

## Safety Levels

`fastc compile` and `fastc check` take `--safety-level`:

| Level | Checked rules | Use case |
|-------|---------------|----------|
| **standard** | 2, 3, 4, 9 | General development (default) |
| **critical** | 1, 2, 3, 4, 9 | Safety-critical code |
| **relaxed** | none | Prototyping only |

```bash
# Standard (default)
fastc check src/main.fc

# Critical: adds the recursion check (Rule 1)
fastc check --safety-level=critical src/main.fc

# Relaxed: no P10 checks
fastc check --safety-level=relaxed src/main.fc

# List the rules a level checks
fastc p10-rules --safety-level=critical
```

`fastc build` and `fastc run` always use the standard level, and there
is no `fastc.toml` setting for it. A violation is always an error,
reported as `Power of 10 violation [P10-00N]`.

## Rule Enforcement Summary

| Rule | Description | Standard | Critical |
|------|-------------|:--------:|:--------:|
| 1 | No recursion | - | Checked |
| 2 | Bounded loops | Checked (literal `while (true)`, `for` without a condition) | Same |
| 3 | No dynamic allocation | Checked (direct calls to C allocator names only) | Same |
| 4 | Function size | Checked (60 lines) | Same |
| 5 | Assertion density | Not checked | Not checked |
| 6 | Minimal scope | By design | By design |
| 7 | Check return values | Partly, by design | Partly, by design |
| 8 | Limited preprocessor | By design (there is none) | By design |
| 9 | Restricted pointers | Checked (`deref` depth 1) | Same |
| 10 | Zero warnings | See Rule 10 | See Rule 10 |

---

## The 10 Rules

### Rule 1: Simple Control Flow

> "Restrict all code to very simple control flow constructs—do not use goto statements, setjmp or longjmp constructs, or direct or indirect recursion."

**Rationale**: Simpler control flow enables stronger static analysis and often results in clearer code. An acyclic call graph allows analyzers to prove bounds on stack use and execution time.

**fastC**:

- There is no `goto`, and no `setjmp`/`longjmp` in safe code.
- At the `critical` level, a call-graph pass rejects every function on a
  direct or indirect recursive cycle. The standard level allows recursion.

This recursive factorial compiles at the standard level. Both versions
return `0` outside `0..=12`: `13!` exceeds the range of `i32`. Before
multiplying, check the partial result against `11!` (39916800).

```fastc
fn factorial(n: i32) -> i32 {
    if ((n < 0) || (n > 12)) {
        return 0;
    }
    if (n <= 1) {
        return 1;
    }
    let partial: i32 = factorial(n - 1);
    if ((partial < 1) || (partial > 39916800)) {
        return 0;
    }
    return (n * partial);
}

fn main() -> i32 {
    if ((factorial(3) == 6) && (factorial(12) == 479001600) && (factorial(13) == 0)) {
        return 0;
    }
    return 1;
}
```

With `--safety-level=critical` it is rejected:

```text
  × Power of 10 violation [P10-001]: function 'factorial' is part of a
  │ recursive call cycle
  help: Power of 10 Rule 1 forbids recursion; use iteration instead
```

The iterative version passes at every level:

```fastc
fn factorial(n: i32) -> i32 {
    if ((n < 0) || (n > 12)) {
        return 0;
    }
    let result: i32 = 1;
    for (let i: i32 = 2; (i <= n); i = (i + 1)) {
        if ((i < 2) || (result < 1) || (result > 39916800)) {
            return 0;
        }
        result = (result * i);
    }
    return result;
}

fn main() -> i32 {
    if ((factorial(3) == 6) && (factorial(12) == 479001600) && (factorial(13) == 0)) {
        return 0;
    }
    return 1;
}
```

---

### Rule 2: Bounded Loops

> "Give all loops a fixed upper bound. It must be trivially possible for a checking tool to prove statically that the loop cannot exceed a preset upper bound."

**Rationale**: Combined with no recursion, bounded loops prevent runaway code and enable termination proofs.

**fastC**: the check rejects a `while` whose condition is the literal
`true` (or a non-zero integer literal), and a `for` with no condition.
It does not prove that other loops terminate: any other condition is
accepted.

<!-- doc-test: expect-error "while loop has no provable upper bound" -->
```fastc
fn bad_loop() -> void {
    while (true) {
    }
}

fn main() -> i32 {
    bad_loop();
    return 0;
}
```

A loop with an explicit iteration limit passes:

```fastc
fn process_with_limit() -> i32 {
    let iterations: i32 = 0;
    let max_iterations: i32 = 1000;
    while (iterations < max_iterations) {
        iterations = (iterations + 1);
    }
    return iterations;
}

fn main() -> i32 {
    if (process_with_limit() == 1000) {
        return 0;
    }
    return 1;
}
```

---

### Rule 3: No Dynamic Memory After Initialization

> "Do not use dynamic memory allocation after initialization."

**Rationale**: Memory allocators have unpredictable behavior affecting real-time performance. Many bugs stem from mishandling allocation: leaks, use-after-free, double-free, and buffer overruns.

**fastC**: the P10 pass rejects direct calls to C allocator names
(`malloc`, `calloc`, `realloc`, `free`, ...) declared through `extern`:

<!-- doc-test: expect-error "call to memory allocator 'malloc'" -->
```fastc
extern "C" {
    fn malloc(size: usize) -> rawm(u8);
}

unsafe fn bad_alloc() -> rawm(u8) {
    return malloc(cast(usize, 100));
}

fn main() -> i32 {
    return 0;
}
```

It does not flag the prelude's own allocation: `Vec`, `Str` and
`mem::alloc` allocate on the heap at every safety level. For a
function that must not allocate, use the
[`@noalloc`](../language/annotations.md) annotation, which rejects any
function that reaches the allocator through its calls:

<!-- doc-test: expect-error "@noalloc function 'make_buffer' reaches 'mem::alloc'" -->
```fastc
@noalloc
fn make_buffer() -> rawm(u8) {
    unsafe {
        return mem::alloc(cast(usize, 100));
    }
}

fn main() -> i32 {
    return 0;
}
```

A `@noalloc` function can work on memory its caller allocated during
initialisation:

```fastc
@noalloc
fn sum_into(total: mref(i64), values: ref(Vec[i64])) -> void {
    let i: usize = cast(usize, 0);
    while (i < vec::len(values)) {
        deref(total) = math::add_sat_i64(deref(total), vec::get(values, i));
        i = (i + cast(usize, 1));
    }
}

fn main() -> i32 {
    let v: Vec[i64] = vec::new(cast(i64, 0));
    vec::push(addrm(v), cast(i64, 2));
    let t: i64 = cast(i64, 0);
    sum_into(addrm(t), addr(v));
    if (t != 2) { return 1; }
    return 0;
}
```

---

### Rule 4: Function Size Limit

> "No function should be longer than what can be printed on a single sheet of paper—about 60 lines of code."

**Rationale**: Each function should be a logical unit that is understandable and verifiable. Long functions often indicate poor structure.

**fastC**: a function longer than 60 lines is rejected at the standard
and critical levels (200 at relaxed, where the P10 pass does not run).
The diagnostic names the function and its length:

```text
  × Power of 10 violation [P10-004]: function 'long_fn' has 67 lines, exceeds
  │ 60 line limit
```

Split long functions into smaller ones with their own contracts.

---

### Rule 5: Assertion Density

> "The code's assertion density should average minimally two assertions per function."

**Rationale**: Assertions verify pre/postconditions, parameter values, and invariants. Higher assertion density increases defect detection.

**fastC**: not checked. The tools that serve the rule's purpose are
[contracts](../language/contracts.md) (`@requires`, `@ensures`) and
`@assert` / `@invariant` ([refinements and invariants](../language/refinements.md)),
which are proven where possible and otherwise checked at runtime.

```fastc
@requires(b != 0)
@requires(a >= 0)
@ensures(result >= 0)
fn divide(a: i32, b: i32) -> i32 {
    if (b < 0) {
        return 0;
    }
    return (a / b);
}

fn main() -> i32 {
    return divide(0, 3);
}
```

---

### Rule 6: Minimal Scope

> "Declare all data objects at the smallest possible level of scope."

**Rationale**: Limited scope prevents accidental corruption, simplifies debugging, and discourages variable reuse for incompatible purposes.

**fastC**: by design, `let` is block-scoped and every variable is
initialised where it is declared. There are no mutable globals in safe
code.

<!-- doc-test: expect-error "undefined name 'item'" -->
```fastc
fn total(values: ref(Vec[i32])) -> i32 {
    let sum: i32 = 0;
    for (let i: usize = cast(usize, 0); (i < vec::len(values)); i = (i + cast(usize, 1))) {
        let item: i32 = vec::get(values, i);  // scoped to the loop body
        sum = (sum + item);
    }
    return item;  // rejected: `item` is out of scope here
}

fn main() -> i32 {
    return 0;
}
```

---

### Rule 7: Check Return Values

> "Each calling function must check the return value of nonvoid functions, and each called function must check the validity of all parameters."

**Rationale**: Ignoring return values is a frequent source of bugs, especially for error conditions.

**fastC**: partly met by design. A value inside `opt(T)` or `res(T, E)`
can only be reached by inspecting it (`if let`, `unwrap_or`), so a
failure can't be mistaken for a value; and `@requires` states what a
function expects of its parameters. A call whose result is not used at
all is **not** rejected: `f();` compiles even when `f` returns a value.
`discard(x)` documents that a value is ignored on purpose.

```fastc
fn parse_digit(c: u8) -> opt(i32) {
    if ((c < cast(u8, 48)) || (c > cast(u8, 57))) {
        return none(i32);
    }
    return some((cast(i32, c) - 48));
}

fn main() -> i32 {
    // let v: i32 = parse_digit(cast(u8, 55));  // type error: opt(i32) is not i32
    if let some(v) = parse_digit(cast(u8, 55)) {
        return (v - 7);
    }
    discard(parse_digit(cast(u8, 0)));
    return 1;
}
```

---

### Rule 8: Limited Preprocessor

> "The use of the preprocessor must be limited to file inclusion and simple macro definitions. Token pasting, variable argument lists, and recursive macros are not allowed."

**Rationale**: The C preprocessor can destroy code clarity and confuse static analyzers. Complex macros are notoriously hard to debug.

**fastC**: there is no preprocessor. `use` and modules replace
`#include`, `const` replaces object-like macros, and functions (including
generic functions) replace function-like macros.

```fastc
use math::min;

const MAX_SIZE: i32 = 1024;

fn square(x: i32) -> i32 {
    return (x * x);
}

fn main() -> i32 {
    return (min(square(4), MAX_SIZE) - 16);
}
```

---

### Rule 9: Restricted Pointers

> "No more than one level of dereferencing should be used. Pointer dereference operations may not be hidden in macro definitions. Function pointers are not permitted."

**Rationale**: Pointers are easily misused and make data flow analysis difficult. Multi-level dereferencing compounds the complexity.

**fastC**: an expression that dereferences more than once
(`deref(deref(p))`) is rejected. Function pointers are allowed (fastC
has function types), so that part of the rule is not followed.

<!-- doc-test: expect-error "pointer dereference depth 2 exceeds" -->
```fastc
fn main() -> i32 {
    let x: i32 = 42;
    unsafe {
        let p: raw(i32) = cast(raw(i32), addr(x));
        let pp: raw(raw(i32)) = cast(raw(raw(i32)), addr(p));
        let value: i32 = deref(deref(pp));
        return (value - 42);
    }
}
```

Single dereferences, preferably through the safe `ref` / `mref` types,
pass:

```fastc
// A contract can read through a `ref`: this one keeps `* 2` in range.
@requires((deref(data) >= -1073741824) && (deref(data) <= 1073741823))
fn double(data: ref(i32)) -> i32 {
    return (deref(data) * 2);
}

fn main() -> i32 {
    let x: i32 = 21;
    return (double(addr(x)) - 42);
}
```

---

### Related: `@panics(never)`

`@panics(never)` (see [Annotations](../language/annotations.md)) rejects a
function that can reach an explicit trap call (`abort`, `exit`, `panic`,
`fc_trap`) through its call graph. Since 1.5 it also covers
the traps fastC inserts itself: every overflow, division, shift and bounds
check it can reach, its contract checks and the preconditions of its
calls must be proven, so it means "cannot stop the program on any input
its `@requires` allow". `@panics(no_explicit)` keeps the 1.3 meaning,
"does not intentionally stop the program".

<!-- doc-test: expect-error "@panics(never) function 'checked' reaches 'abort'" -->
```fastc
extern "C" {
    fn abort() -> void;
}

fn give_up() -> void {
    unsafe {
        abort();
    }
}

@panics(never)
fn checked(a: i32) -> i32 {
    if (a < 0) {
        give_up();
    }
    return a;
}

fn main() -> i32 {
    return checked(0);
}
```

---

### Rule 10: Zero Warnings

> "All code must be compiled with all compiler warnings enabled at the most pedantic setting. All code must compile without warnings and pass all static analyzers with zero warnings."

**Rationale**: Modern static analyzers are fast and accurate. There is no excuse for ignoring their output.

**fastC**: every P10 violation is already an error. `--strict` is
accepted by `fastc compile` and `fastc check` and recorded in
`fastc cert-report` as Rule 10, but adds no further checks today. The
generated C is meant to build cleanly with `-Wall -Werror`; the
documentation examples are checked that way.

---

## Complete Example

A function that passes the critical level: no recursion, a bounded
loop, no allocation, single dereferences, and contracts in place of
assertions.

```fastc
const MAX_ALTITUDE: i32 = 35000;
const MIN_ALTITUDE: i32 = 0;

@ensures((result >= MIN_ALTITUDE) && (result <= MAX_ALTITUDE))
fn clamp_target(target: i32) -> i32 {
    if (target < MIN_ALTITUDE) {
        return MIN_ALTITUDE;
    }
    if (target > MAX_ALTITUDE) {
        return MAX_ALTITUDE;
    }
    return target;
}

fn step_towards(current: i32, target: i32) -> i32 {
    let goal: i32 = clamp_target(target);
    let steps: i32 = 0;
    let altitude: i32 = current;
    while ((steps < 100) && (altitude != goal)) {
        if (altitude < goal) {
            altitude = (altitude + 1);
        } else {
            altitude = (altitude - 1);
        }
        steps = (steps + 1);
    }
    return altitude;
}

@requires((current_alt >= MIN_ALTITUDE) && (current_alt <= MAX_ALTITUDE))
@requires((target_alt >= MIN_ALTITUDE) && (target_alt <= MAX_ALTITUDE))
fn descent_rate(current_alt: i32, target_alt: i32, time_remaining: i32) -> opt(i32) {
    if (time_remaining <= 0) {
        return none(i32);
    }
    return some(((current_alt - target_alt) / time_remaining));
}

fn main() -> i32 {
    if let some(rate) = descent_rate(30000, 10000, 20) {
        if ((rate == 1000) && (step_towards(30000, 29950) == 29950)) {
            return 0;
        }
    }
    return 1;
}
```

---

## See Also

- [Safety Guarantees](safety.md) - Memory safety features
- [Certification & AI](certification.md) - Compliance reports for CI/CD and AI agents
- [Unsafe Code](../language/unsafe.md) - When and how to use unsafe
- [C Interoperability](../c-interop/index.md) - FFI safety considerations
