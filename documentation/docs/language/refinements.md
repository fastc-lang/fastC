# Refinement types and invariants

*Since 1.2 ([#22](https://github.com/fastc-lang/fastC/issues/22),
[#23](https://github.com/fastc-lang/fastC/issues/23)). The design is in
[docs/rfcs/0000-refinements-invariants.md](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0000-refinements-invariants.md).*

[Contracts](contracts.md) put a function's promises in its signature.
This page covers four smaller tools that work the same way, proven where
possible and checked at runtime otherwise:

- **refinement types**: `type Port = u16 where self > 0;`, a type whose
  values satisfy a predicate,
- **`@assert(e);`**: a checked fact at one point of a function,
- **`@invariant(e)`**: what stays true around a loop, which lets the
  verifier prove code that contains loops,
- **`ghost let`**: a value kept only for specifications.

Every block on this page is compiled in CI, and its verdicts and runtime
messages are checked against the compiler (see the
[contracts cookbook](contracts-cookbook.md#how-this-page-is-tested) for
the convention). The verdict listings come from `fastc compile --prove`.

## Type aliases

`type Name = Type;` gives a type a second name. It is the same type:
values pass between `Count` and `i32` freely.

Different modules can use the same type name. For example, a tokenizer
can declare its own `struct CodePoint` while a decoder imports
`use unicode::CodePoint;`. The decoder still checks the Unicode scalar
predicate. If two glob imports supply the same name, select the intended
type with an explicit `use`. A unique alias remains available by its
bare name for compatibility; importing it explicitly avoids depending
on that shorthand. A double underscore in an alias name is literal:
`net__Port` and `net::Port` can have different predicates.

```fastc
type Count = i32;
type Total = Count;

fn add(a: Count, b: Total) -> Count {
    return (a + b);
}

fn main() -> i32 {
    let c: Count = add(2, 3);
    return (c - 5);
}
```

Alias names must be unique within a module.
`type`, `where` and `ghost` are not reserved words: they only
mean something in these positions.

## Refinement types

A `where` clause restricts an alias to the values that satisfy a
predicate over `self`. The predicate is written like a `@requires`: a
side-effect-free condition over `self` and constants, with no calls. The
base type must be an integer or `bool` type.

```text
type NonZero = i64 where self != 0;
type Port = u16 where self > 0;
type Percent = i32 where (self >= 0) && (self <= 100);
type Small = Port where self < 100;      // a Port below 100
```

### Every flow into a refined type is checked

A value of the base type becomes a value of the refined type at a
*flow*: a `let`, an assignment, a `return`, a struct field, or a call
argument. Each flow is an obligation. If the verifier proves it, nothing
is emitted; otherwise the C checks the predicate there and stops the
program if it fails.

Here the branch in `average` guarantees the argument is positive, so the
flow is proven and costs nothing:

<!-- doc-test: verdicts -->
```fastc
type Positive = i64 where self > 0;

fn div(a: i64, b: Positive) -> i64 {
    return (a / b);
}

fn average(total: i64, count: i64) -> i64 {
    if (count <= cast(i64, 0)) {
        return cast(i64, 0);
    }
    return div(total, count);
}

fn main() -> i32 {
    return cast(i32, average(cast(i64, 84), cast(i64, 2)));
}
```

```text
average refinement[0] proven interval
```

`div` itself has no checks at all: not even C's division-by-zero check,
because `b` can't be zero, nor the overflow check of `i64::MIN / -1`,
because `b` can't be `-1`. (That is why the divisor is `Positive` rather
than `NonZero`: with `b: NonZero` the overflow check would stay, since
`i64::MIN / -1` is undefined too and any proof about `a / b` must show
it can't happen.)

A flow the verifier can show is wrong is reported as **disproved**, and
its check stays:

<!-- doc-test: verdicts run-stderr traps -->
```fastc
type NonZero = i64 where self != 0;

fn div(a: i64, b: NonZero) -> i64 {
    return (a / b);
}

fn reciprocal_of_zero() -> i64 {
    return div(cast(i64, 1), cast(i64, 0));
}

fn main() -> i32 {
    return cast(i32, reciprocal_of_zero());
}
```

```text
reciprocal_of_zero refinement[0] disproved
```

```text
fastc: contract violated: PO-f92fc0275e: refinement NonZero (self != 0) violated by `cast(i64, 0)` in reciprocal_of_zero
```

At verification level V3 a disproved (or unproven) flow fails the build.

### Reading a refined value

Because every flow is checked or proven, the verifier assumes the
predicate whenever a refined parameter, local or function result is
read. A function returning `Port` promises its callers a non-zero value
without an `@ensures`:

<!-- doc-test: verdicts -->
```fastc
type Port = u16 where self > 0;

fn parse_port(value: u16) -> Port {
    if (value == cast(u16, 0)) {
        return cast(u16, 8080);
    }
    return value;
}

fn main() -> i32 {
    let p: Port = parse_port(cast(u16, 0));
    if (p == cast(u16, 8080)) {
        return 0;
    }
    return 1;
}
```

```text
parse_port refinement[0] proven interval
parse_port refinement[1] proven interval
main refinement[0] proven interval
```

### Struct fields

A struct field may have a refined type. Struct literals and field
assignments are flows. Fields are not modelled by the verifier, so a
field assignment usually keeps its check:

<!-- doc-test: verdicts run-stderr traps -->
```fastc
type Percent = i32 where (self >= 0) && (self <= 100);

struct Progress {
    done: Percent,
    label: i32,
}

fn halfway() -> Progress {
    return Progress { done: 50, label: 1 };
}

fn advance(p: Progress, step: i32) -> Progress {
    let next: Progress = p;
    next.done = (p.done + step);
    return next;
}

fn main() -> i32 {
    let p: Progress = advance(halfway(), 70);
    return p.done;
}
```

```text
halfway refinement[0] proven syntactic
advance refinement[0] runtime
```

```text
fastc: contract violated: PO-b28a25cc38: refinement Percent ((self >= 0) && (self <= 100)) violated by `(p.done + step)` in advance
```

### Where a refined type may appear

A refined type may be the type of a parameter, a return value, a local
variable or a field of a non-generic struct. It may not appear inside
another type (`ref(Port)`, `opt(Port)`, `arr(Port, 4)`, `fn(Port) -> i32`),
in a `cast`, a `const`, an `extern` signature, a trait or a generic
function, and a refined variable can't be borrowed with `addrm`. Each of
those would let a value in without a check.

<!-- doc-test: expect-error "can only be the type of a parameter" -->
```fastc
type Port = u16 where self > 0;

fn first(ports: ref(Port)) -> u16 {
    return deref(ports);
}

fn main() -> i32 {
    return 0;
}
```

A refined parameter is checked by the caller, at the call. A function
that can be entered any other way also checks its refined parameters on
entry: when its name is used as a value (a function pointer), when it is
`main`, and when `fastc compile --emit-header` makes it callable from C.

## `@assert`

`@assert(e);` states a fact at one point. It is an obligation: proven, or
checked there at runtime. Later proofs in the function may rely on it.

Like a contract, `@assert` cannot call a function, even in a test.
For example, replace `@assert(f(x) == 3);` with `let got = f(x);` followed
by `@assert(got == 3);`. For simple calls in an assertion on its own line,
the compiler offers this edit as a fix-it. Preview it with
[`fastc fix src/main.fc --dry-run`](../cli/fix.md) and omit `--dry-run` to apply it.

<!-- doc-test: verdicts -->
```fastc
fn clamp_index(i: i32, len: i32) -> i32 {
    if ((i < 0) || (len <= 0)) {
        return 0;
    }
    if (i >= len) {
        @assert(len > 0);
        return (len - 1);
    }
    return i;
}

fn main() -> i32 {
    return clamp_index(7, 5);
}
```

```text
clamp_index assert[0] proven interval
```

A disproved assert comes with a counterexample and, when the condition
only reads parameters, a suggested `@requires` that Z3 checked.

## Loop invariants

The verifier does not model a loop by itself: a function with a plain
`while` loop has its `@ensures` checked at runtime. `@invariant(e)`
clauses, written right above a `while` or `for`, make the loop
verifiable. Each invariant is two obligations:

- `invariant_entry`: it holds when the loop is first reached;
- `invariant_preserved`: one iteration, starting from a state where every
  invariant and the loop condition hold, makes it hold again.

After the loop the verifier knows the invariants and that the condition
is false, which is usually what the postcondition needs:

<!-- doc-test: verdicts -->
```fastc
@requires((n >= 0) && (n <= 1000))
@ensures(result == n)
fn steps(n: i32) -> i32 {
    let left: i32 = n;
    let taken: i32 = 0;
    @invariant((left >= 0) && (taken >= 0))
    @invariant((left + taken) == n)
    while (left > 0) {
        left = (left - 1);
        taken = (taken + 1);
    }
    return taken;
}

fn main() -> i32 {
    return (steps(10) - 10);
}
```

```text
steps requires[0] runtime
steps ensures[0] proven smt
steps invariant_entry[0] proven smt
steps invariant_preserved[0] proven smt
steps invariant_entry[1] proven smt
steps invariant_preserved[1] proven smt
main::call0->steps call_site[0] proven syntactic
```

All of it is proven, so the compiled `steps` has no invariant or
postcondition checks left. Invariants that multiply two variables (such
as `total == ((i * (i + 1)) / 2)` for a running sum) are nonlinear: Z3
usually proves them, but may need a larger `--prove-rlimit`.

An invariant that is not proven is checked at the head of every
iteration, before the condition. This one is wrong (`steps` grows by 2):

<!-- doc-test: verdicts run-stderr traps -->
```fastc
fn count_up(n: i32) -> i32 {
    let i: i32 = 0;
    let steps: i32 = 0;
    @invariant((i >= 0) && (steps == i))
    while (i < n) {
        i = (i + 1);
        steps = (steps + 2);
    }
    return steps;
}

fn main() -> i32 {
    return count_up(3);
}
```

```text
count_up invariant_entry[0] proven smt
count_up invariant_preserved[0] runtime
```

```text
fastc: contract violated: PO-95970e94ad: @invariant((i >= 0) && (steps == i)) in count_up
```

When preservation fails, Z3's model is a state the invariants allow, not
necessarily one the program reaches, so it is reported as `runtime`, never
`disproved`. Add facts about every variable the loop changes until it is
proven.

Tips:

- Bound the loop variable: `(i >= 0) && (i <= n)`.
- Relate each accumulator to the loop variable: `total == ...`.
- `break` leaves the loop without the condition being false; `continue`
  must re-establish the invariants, like the end of the body.
- The proof is about partial correctness: it does not show the loop ends.

## Ghost code

`ghost let name: T = e;` records a value for specifications only.
`@assert`, `@invariant` and other ghost initializers may read it; nothing
else can, and it can't be reassigned. Its initializer may only use
literals, variables, operators and casts.

<!-- doc-test: verdicts -->
```fastc
@requires((x >= 0) && (x < 1000))
fn double(x: i32) -> i32 {
    ghost let before: i32 = x;
    let y: i32 = (x + x);
    @assert(y == (before * 2));
    return y;
}

fn main() -> i32 {
    return (double(21) - 42);
}
```

```text
double requires[0] runtime
double assert[0] proven smt
main::call0->double call_site[0] proven syntactic
```

Ghost code is erased from the C when every check that reads it is
proven. If one stays (it is not proven, or the build is at V1), the ghost
code is kept so the check can run.

## Verification levels

| | V0 | V1 | V2 (default) | V3 |
|---|---|---|---|---|
| refinement flows | checked | checked | checked unless proven | must be proven |
| `@assert`, `@invariant` | not checked | checked | checked unless proven | must be proven |

Refinement checks stay even at V0: other functions' proofs rely on every
value of a refined type satisfying its predicate.

## In `fastc prove` and `discharge.json`

The new obligations use the clause names `refinement`, `assert`,
`invariant_entry` and `invariant_preserved`, with stable `PO-` IDs like
every other obligation. `runtime_check` is `true` for an invariant unless
both of its obligations are proven. `fastc diff` reports
`refinement-weakened` when a type's new predicate admits a value the old
one ruled out.
