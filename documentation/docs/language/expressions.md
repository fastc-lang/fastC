# Expressions, operators and constants

This page covers what can appear inside a function body as a value:
literals, operators, casts, string helpers, struct literals, calls and
constants. The exact syntax is in the [grammar](../reference/grammar.md#expressions).

## Comments

```fastc
// A line comment.
/* A block comment. */

/// A doc comment: it attaches to the next item, and `fastc explain`,
/// `fastc context` and `fastc doc` show it.
fn answer() -> i32 {
    return 42;
}
```

`//!` lines at the top of a `mod { }` body are the module header (see
[Modules](modules.md)).

## Literals

| Literal | Example | Type |
|---|---|---|
| Decimal integer | `42`, `1_000_000` | `i32` |
| Hexadecimal | `0xFF`, `0xFF_FF` | `i32` |
| Binary | `0b1010` | `i32` |
| Octal | `0o17` | `i32` |
| Float | `2.5`, `2.5e1`, `1e-3` | `f64` |
| Character (since 1.6) | `'a'`, `'\n'`, `'\u{E9}'` | `i32`, the code point |
| Boolean | `true`, `false` | `bool` |

With nothing to say otherwise an integer literal is `i32` and a float
literal `f64`. Since 1.6 a literal takes the type its context fixes: an
annotated `let`, an assignment's target, a `return`, a parameter, a
struct field, or the other operand of a binary operator
(`let n: u64 = 0;`, `i + 1` for a `usize` `i`, `let h: f32 = 0.5;`). A
literal that does not fit is an error. Elsewhere use `cast`:
`cast(u64, 0)`. (Inside a contract clause, an integer literal takes the
type of the other operand, as it always has.) See
[Compact bodies](compact-bodies.md).

### Character literals

*Since 1.6* ([RFC 0022](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0022-syntax-for-self-hosting.md)).
A character literal is an integer literal spelled as a character: its
value is the character's code point (`'a'` is 97, `'€'` is 8364), and it
is typed like any integer literal, so `'a'` compared with a `u8` is a
`u8`:

<!-- doc-test: run-stdout -->
```fastc
fn is_space(c: u8) -> bool {
    return (c == ' ') || (c == '\t') || (c == '\n') || (c == '\r');
}

fn main() -> i32 {
    let s = bytes("a b");
    let spaces: i32 = 0;
    let i: usize = 0;
    while i < s.len {
        if is_space(at(s, i)) {
            spaces += 1;
        }
        i += 1;
    }
    let e: u32 = '\u{E9}';
    io::print_i64(cast(i64, spaces));
    io::put_char(' ');
    io::print_i64(cast(i64, e));
    io::put_char('\n');
    return 0;
}
```

```text
1 233
```

The escapes are `\n`, `\r`, `\t`, `\0`, `\\`, `\'`, `\"` and
`\u{...}` with 1 to 6 hex digits, which must name a Unicode scalar value
(a surrogate such as `\u{D800}` is an error: write `0xD800`). An empty
literal, two characters and any other escape are errors. A literal whose
code point does not fit the type is an error too (`'€'` as a `u8`).

`'é'` as a `u8` is 233: the byte a one-byte (Latin-1) string stores, not
the UTF-8 encoding of `é`, which is two bytes. Compare bytes of UTF-8 text
with ASCII literals only.

A string literal on its own is not an expression. Wrap it:

- `cstr("text")` is a NUL-terminated C string, of type `raw(u8)`, for
  `io::println` and C functions;
- `bytes("text")` is a `slice(u8)` over the bytes, without a NUL.

Both take the escapes `\n` (newline), `\r`, `\t`, `\0`, `\\` and `\"`. Any
other escape is a compile error (since 1.6; before, `"\xff"` was kept as
its four characters): there is no `\x`, so build other bytes as values
(`vec::push(addrm(v), cast(u8, 255))`), and a backslash meant literally,
as in a regex pattern, is written `\\` (`"a\\.b"`).

## Operators

| Kind | Operators | Operands |
|---|---|---|
| Arithmetic | `+ - * / %` | two numbers of the same type |
| Comparison | `== != < <= > >=` | two values of the same type; gives `bool` |
| Logical | `&& \|\|` | two `bool`s; short-circuit (the right side runs only if needed) |
| Bitwise | `& \| ^` | two integers of the same type |
| Shift | `<< >>` | two integers of the same type |
| Unary | `-x`, `!b`, `~x` | negation, logical not, bitwise not |

**No operator precedence.** An expression that mixes binary operators
must be parenthesised so the grouping is explicit. `(a + (b * c))` and
`((a + b) + c)` are fine; `a + b * c` is rejected. Since 1.6 a chain of
one associative operator (`+ * && || & | ^`) needs no parentheses and
groups left to right: `a + b + c` is `(a + b) + c`. `-`, `/`, `%`,
shifts and comparisons do not chain, and inside a contract every operator
keeps its parentheses:

<!-- doc-test: expect-error "chained binary operators require parentheses" -->
```fastc
fn f(a: i32, b: i32, c: i32) -> i32 {
    return a + b * c;
}
```

`fastc fix` inserts the parentheses when the C meaning is unambiguous
(see [Fix](../cli/fix.md)).

**No implicit conversions.** Both operands must have the same type, and so
must the shift count: `(x << cast(u32, k))` for a `u32` `x` and an `i32`
`k`. A literal operand takes the other operand's type: `x << 4`.

**Compound assignment** (since 1.6): `x += e;` is `x = (x + e);`, with the
same checks, and so are `-= *= /= %= &= |= ^= <<= >>=`. It is a statement.

**What is checked at runtime** (and can be proven away, see
[Safety](../reference/safety.md)):

- `+ - *` and negation trap on overflow, signed and, since 1.6
  (unreleased, RFC 0033), unsigned: an unsigned result above the type's
  maximum or below 0 traps (`cast(u8, 250) + cast(u8, 10)`,
  `cast(usize, 0) - cast(usize, 1)`, `-x` for any `x` but 0), at the
  type's own width (`usize` at the target's);
- `/` and `%` trap on a zero divisor, and on signed `MIN / -1` (since 1.3);
- a shift by a negative count or by at least the type's width traps, and
  so does a signed `<<` that overflows (since 1.3); an unsigned `<<` drops
  the bits shifted out.

Arithmetic that is meant to wrap modulo 2^N (a hash, a checksum, a
random-number generator) says so: `math::add_wrap_u32(a, b)`, and
`sub_wrap` / `mul_wrap`, for every integer type, or `@overflow(wrap)` on a
function, which makes its unsigned `+ - *` and `-x` wrap (signed
arithmetic still traps):

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

/// FNV-1a over the bytes of `s`: multiplication modulo 2^32 is the point.
@overflow(wrap)
fn fnv1a(s: slice(u8)) -> u32 {
    let h: u32 = cast(u32, 2166136261);
    let i: usize = cast(usize, 0);
    while (i < s.len) {
        h = ((h ^ cast(u32, at(s, i))) * cast(u32, 16777619));
        i = (i + cast(usize, 1));
    }
    return h;
}

fn main() -> i32 {
    print_int(cast(i32, (fnv1a(bytes("fastc")) % cast(u32, 1000))));
    put_char(10);
    print_int(cast(i32, math::sub_wrap_u8(cast(u8, 3), cast(u8, 5))));
    put_char(10);
    return 0;
}
```

```text
708
254
```

A trap aborts the program with a message on stderr:

<!-- doc-test: run-stderr traps -->
```fastc
fn shift(x: i32, n: i32) -> i32 {
    return (x << n);
}

fn main() -> i32 {
    return shift(1, 40);
}
```

```text
fastc: runtime safety check failed (integer overflow, out-of-bounds index, division by zero or failed unwrap); aborting
```

## A worked example

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

fn show(n: i32) -> void {
    print_int(n);
    put_char(10);
}

fn main() -> i32 {
    let hex: i32 = 0xFF;
    let bin: i32 = 0b1010;
    let mask: u32 = (cast(u32, hex) & cast(u32, 0x0F));
    let shifted: u32 = (mask << cast(u32, 4));
    let small: u8 = cast(u8, 250);
    let wrapped: u8 = math::add_wrap_u8(small, cast(u8, 10));
    let both: bool = ((hex > 0) && !(bin == 0));
    show(cast(i32, shifted));
    show(~bin);
    show(cast(i32, wrapped));
    show(cast(i32, 2.5e1));
    if (both) {
        show(1);
    }
    return 0;
}
```

```text
240
-11
4
25
1
```

## Casts and `sizeof`

`cast(T, e)` converts `e` to type `T`: between numeric types (as C does:
float to integer truncates, narrowing an integer keeps the low bits), and
between pointer types (for example `cast(raw(i32), addr(x))`; since 1.5
a raw pointer can only be made from a reference inside `unsafe`).
`sizeof(T)` is the size of `T` in bytes, as a `usize`.

<!-- doc-test: fragment -->
```fastc
let x: i32 = 7;
let n: usize = sizeof(i64);
let f: i32 = cast(i32, 3.9);
unsafe {
    let p: raw(i32) = cast(raw(i32), addr(x));
    discard(p);
}
discard(n);
discard(f);
```

## Integer building blocks

Since 1.6 (RFC 0024). Three things that are easy to get wrong
by hand:

- `mul_hi(a, b)`: the high half of the exact double-width product of two
  unsigned integers of one type (`u8` to `u64`). `math::mul_wrap_u64(a,
  b)` (`a * b` wrapped) is the low half, so the two give the full
  product: a 128-bit product of two `u64` values without a 128-bit type.
- `bit_cast(T, x)`: the bits of the integer `x` read as the integer type
  `T` of the same width (`i32` and `u32`, ...), in two's complement.
  `cast(i32, x)` of a `u32` above `i32`'s maximum is
  implementation-defined in C; `bit_cast` is exact. A literal `x` takes
  the type of `T`'s width and the other signedness. The same `bit_cast`
  reads a float's bits and back: `f64` / `f64ieee` and `u64`, `f32` /
  `f32ieee` and `u32` (RFC 0020); the types decide which it is.
- `math::add_sat_<T>(a, b)` and `math::sub_sat_<T>(a, b)` for every
  fixed-width integer type, and `math::mul_sat_<T>(a, b)` for the
  unsigned ones: the exact result when it fits, else the nearest bound.
  Their `@ensures` state the result exactly, so a caller's proofs can use
  them.
- `math::add_wrap_<T>(a, b)`, `math::sub_wrap_<T>(a, b)` and
  `math::mul_wrap_<T>(a, b)` for every integer type, `usize` included
  (since 1.6, RFC 0033): the result modulo 2^N (two's complement for the
  signed ones). Their `@ensures` state it exactly too.

All of them never trap, and `mul_hi` and `bit_cast` can be used in
contracts; the verifier models them exactly.

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;
use io::put_char;

fn show(n: i32) -> void {
    print_int(n);
    put_char(10);
}

fn main() -> i32 {
    let a: u64 = 18446744073709551615;
    let hi: u64 = mul_hi(a, 3);           // 2: (2^64 - 1) * 3 = 2 * 2^64 + (2^64 - 3)
    let lo: u64 = math::mul_wrap_u64(a, 3); // 2^64 - 3, wrapped
    let s: i32 = bit_cast(i32, 4294967295);
    let total: u32 = math::add_sat_u32(4000000000, 4000000000);
    show(cast(i32, hi));
    show(cast(i32, lo % 10));
    show(s);
    show(cast(i32, total / 1000000));
    return 0;
}
```

```text
2
3
-1
4294
```

## Structs, fields and calls

A struct literal names every field: `Point { x: 1, y: 2 }`. Fields are
read and assigned with `.`; through a `ref` or `mref` the same `.` works.
Calls use the function's name, or its module path (`math::abs_i32(x)`), or
a name brought in with `use`. `value.method()` calls a method (see
[Generics, traits and methods](traits-generics.md)).

<!-- doc-test: run-stdout -->
```fastc
use io::print_int;

struct Point {
    x: i32,
    y: i32,
}

fn move_right(p: mref(Point), dx: i32) -> void {
    p.x = (p.x + dx);
}

fn main() -> i32 {
    let p: Point = Point { x: -3, y: 4 };
    move_right(addrm(p), 1);
    print_int((math::abs_i32(p.x) + p.y));
    return 0;
}
```

```text
6
```

A call can be a statement on its own even when it returns a value;
`discard(f(x));` makes ignoring the result explicit, and reads better in
review.

## Constants

`const NAME: T = value;` declares a compile-time constant at the top
level. The value is a constant expression: literals, other constants,
one operator (parenthesised as above), `cast`, `cstr` and `bytes`.

<!-- doc-test: run-stdout -->
```fastc
const LIMIT: i32 = 100;
const HALF: i32 = (LIMIT / 2);
const GREETING: raw(u8) = cstr("hello");

fn main() -> i32 {
    io::println(GREETING);
    return (HALF - 50);
}
```

```text
hello
```

Constants can size arrays (`arr(u8, LIMIT)`, see
[Arrays and Slices](arrays-slices.md)) and appear in `switch` cases.

Since 1.4, fastC evaluates an integer or `bool` constant itself, with the
rules of a function body at the declared type's width, and the C gets
the value. One that would trap in a body is an error:
`const X: i32 = 1 << 31;` is rejected (signed overflow), while
`const Y: u64 = 1 << 40;` is `1099511627776`.

<!-- doc-test: expect-error "overflows" -->
```fastc
const BIG: i32 = 2147483647;
const NEXT: i32 = (BIG + 1);

fn main() -> i32 {
    return 0;
}
```

## See Also

- [Types](types.md) - the types these expressions have
- [Control Flow](control-flow.md) - statements
- [Grammar: expressions](../reference/grammar.md#expressions)
