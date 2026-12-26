# Compact bodies

Since 1.6, function bodies have a shorter form
([RFC 0010](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0010-token-efficient-bodies.md)).
Most fastC is now written and read by coding agents, and every token of a
body is paid for again on each repair turn. The parts a reviewer reads, the
**spec layer**, stay explicit: function signatures, capability parameters,
`@requires` / `@ensures`, `@assert`, `@invariant`, refinement types and
struct fields.

Each shorthand is the long form it stands for. The compiler rewrites it
into exactly the tree the long form produces before verification and
lowering, so a compact function compiles to the same C, with the same proof
obligations, IDs and verdicts. Both forms are accepted in 1.x, and they can
be mixed.

| Shorthand | Long form | Since |
|---|---|---|
| `let n = vec::len(v);` | `let n: usize = vec::len(v);` | 1.6 |
| `let t: i64 = 0;`, `i + 1` for a `usize` `i` | `cast(i64, 0)`, `i + cast(usize, 1)` | 1.6 |
| `i += 1;` (and `-= *= /= %= &= \|= ^= <<= >>=`) | `i = (i + 1);` | 1.6 |
| `fn log(x: i32) { ... }` | `fn log(x: i32) -> void { ... }` | 1.6 |
| `a + b + c`, `a && b && c` | `(a + b) + c`, `(a && b) && c` | 1.6 |
| `if x > 0 { }`, `while i < n { }`, `switch k { }` | `if (x > 0) { }`, ... | 1.6 |

```fastc
@requires(v.len <= 1000000)
fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = 0;
    let i: usize = 0;
    @invariant(i <= v.len)
    @invariant(total >= (cast(i64, i) * (-2147483648)))
    @invariant(total <= (cast(i64, i) * 2147483648))
    while i < vec::len(v) {
        total += cast(i64, vec::get(v, i));
        i += 1;
    }
    return total;
}

fn report(n: i64) {
    io::print_i64(n);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 4);
    vec::push(addrm(v), 5);
    let s = sum(addr(v));
    vec::release(addrm(v));
    report(s);
    if (s > 8) && (s < 10) {
        return 0;
    }
    return 1;
}
```

Each `i32` has magnitude at most 2³¹. After `i` additions the sum is
between `-i * 2³¹` and `i * 2³¹`. The length limit keeps both bounds
within `i64`.

The `cast(i64, vec::get(v, i))` stays: it converts a value, and that is a
width decision a reader should see. The `cast(usize, 1)` of the long form
said nothing a reader could not see from `i`.

## `let` without a type

`let x = e;` gives `x` the type of `e`, worked out from `e` alone. There is
no inference from later uses: `let k = 0;` is an `i32`, and comparing it
with a `usize` afterwards is a type error whose hint says to write
`let k: usize = 0;`.

<!-- doc-test: expect-error "`let k: usize = ...;`" -->
```fastc
fn count(n: usize) -> usize {
    let k = 0;
    while k < n {
        k += 1;
    }
    return n;
}
```

The value must have a complete type: `let x = f();` for a function that
returns nothing, or `let r = ok(1);` with no `res(T, E)` in sight, is
rejected with a hint to write the type. `ghost let` always needs its type;
ghost code is verification code. LSP hover shows an inferred type.

## Literals typed by their context

An integer literal takes the integer type its context fixes, and a float
literal takes `f32` where an `f32` is expected. The context is an annotated
`let`, an assignment's target, a `return`, a parameter, a struct field, an
`opt` / `res` payload, or the other operand of a binary operator. With no context a literal is `i32` / `f64`, as before.

<!-- doc-test: fragment -->
```fastc
let small: u8 = 250;
let big: u64 = 0xFFFF_FFFF_FFFF;
let half: f32 = 0.5;
let i: usize = 0;
let next = i + 1;
let neg: i64 = -1;
```

Only literals adapt. A variable never converts, a literal never becomes a
float, and a literal that does not fit is an error rather than a silent
wrap:

<!-- doc-test: expect-error "integer literal `300` does not fit in `u8`" fragment -->
```fastc
let b: u8 = 300;
```

For a generic function, a literal argument takes its parameter's type when
the other arguments fix it: `vec::push(addrm(v), 1)` pushes a `u8` onto a
`Vec[u8]`. When only the literal decides it keeps its own type, so
`vec::new(0)` is a `Vec[i32]`; write `vec::new(cast(u8, 0))` for a
`Vec[u8]`. Contract clauses keep their own rule, unchanged since 1.0: a
literal takes the type of the operand it is compared with.

## Compound assignment

`x op= e;` is `x = (x op e);` with the same overflow, division and shift
checks. It is a statement, as assignment is. The target is evaluated twice
in the long form, so it may not contain a call:

<!-- doc-test: expect-error "contains a call" -->
```fastc
fn pick() -> usize {
    return 0;
}

fn bump(s: slice(i32)) {
    at(s, pick()) += 1;
}
```

## `-> void` left out

A function, closure, trait method or extern prototype with no return type
returns `void`. `fn main` still returns `i32`:

<!-- doc-test: expect-error "`fn main` must return `i32`" -->
```fastc
fn main() {
}
```

## Operator chains

A chain of one associative operator groups left to right:
`a + b + c` is `(a + b) + c`, the order evaluation and the overflow checks
follow. Only `+ * && || & | ^` chain. Mixed operators, and `-`, `/`, `%`,
shifts and comparisons, keep their parentheses, so fastC still has no
precedence rules to remember:

<!-- doc-test: expect-error "chained binary operators require parentheses" -->
```fastc
fn f(a: i32, b: i32, c: i32) -> i32 {
    return a + b * c;
}
```

Inside a contract each operator keeps its own parentheses:
`@ensures(result == ((a + b) + c))`.

## Conditions without parentheses

`if`, `while` and `switch` take a bare condition before the mandatory `{`.
As in Rust, a struct literal cannot appear at the top level of a bare
condition, because its `{` would open the block; parenthesise the
condition, or the literal, instead.

<!-- doc-test: fragment -->
```fastc
let k: i32 = 3;
let n: i32 = 0;
while n < k {
    n += 1;
}
switch n {
    case 3:
        n = 0;
    default:
        n = 1;
}
```

`for` keeps its parentheses: `for (let i: usize = 0; i < n; i += 1) { }`.

## Formatting

`fastc fmt` keeps whichever form each line is written in. `fastc fmt
--compact` rewrites bodies into the compact form wherever it means the same
program, using what the file itself says about types (its own declarations,
the prelude's signatures and its locals). It never touches contracts, and
it leaves a `let` of a refinement type annotated, since inferring it would
drop the refinement's obligation. Every example in the repository compiles
to identical C after `fastc fmt --compact`; a test checks this.

```bash
fastc fmt --compact src/main.fc          # rewrite in place
fastc fmt --compact --check src/*.fc     # fail if a file is not compact
```

Whether 2.0 makes the compact form the only canonical one is an open
question for the 2.0 stability RFC.
