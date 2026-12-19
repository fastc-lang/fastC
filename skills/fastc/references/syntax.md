# fastC syntax reference

Every `fastc` block in this file is compiled by `scripts/check_skill.py` in
CI, so the patterns below are known to compile. Blocks containing ❌ are
deliberately wrong and are skipped.

## A complete program

```fastc
use io::print_int;

fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = cast(i64, 0);
    let n: usize = vec::len(v);
    let i: usize = cast(usize, 0);
    while (i < n) {
        total = (total + cast(i64, vec::get(v, i)));
        i = (i + cast(usize, 1));
    }
    return total;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::push(addrm(v), 3);
    let result: i64 = sum(addr(v));
    print_int(cast(i32, result));
    return 0;
}
```

## Types

| Type | What it is | How to construct |
|---|---|---|
| `i8 i16 i32 i64` | Signed ints | Literal (always `i32`) or `cast(T, expr)` |
| `u8 u16 u32 u64` | Unsigned ints | `cast(T, expr)` |
| `usize isize` | Pointer-sized ints | `cast(usize, expr)` |
| `f32 f64` | Floats | `3.14` is `f64`; `cast(f32, x)` to narrow |
| `bool` | Boolean | `true`, `false` |
| `ref(T)`, `mref(T)` | Safe references | `addr(x)`, `addrm(x)`; read through with `deref(r)` |
| `raw(T)`, `rawm(T)` | C pointers | FFI, `cstr("...")` |
| `Vec[T]` | Growable array | `vec::new(seed)`, `vec::push(addrm(v), x)` |
| `opt(T)` | Optional | `some(x)`, `none(T)` |
| `res(T, E)` | Result | `ok(x)`, `err(e)` |

Signed overflow traps at runtime. Use `i64` accumulators for sums.

## Structs, optionals, loops

```fastc
struct Point {
    x: i32,
    y: i32,
}

fn manhattan(p: ref(Point)) -> i32 {
    return (deref(p).x + deref(p).y);
}

fn first_positive(v: ref(Vec[i32])) -> opt(i32) {
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        let x: i32 = vec::get(v, i);
        if (x > 0) {
            return some(x);
        }
        i = (i + cast(usize, 1));
    }
    return none(i32);
}

fn main() -> i32 {
    let p: Point = Point { x: 3, y: 4 };
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 5);
    let o: opt(i32) = first_positive(addr(v));
    discard(o);
    for (let i: i32 = 0; (i < 3); i = (i + 1)) {
        discard(i);
    }
    return manhattan(addr(p));
}
```

`discard(x)` marks a value as intentionally unused.

## Capability-gated stdlib

```fastc
use caps::init;

fn file_size(fs_read: ref(CapFsRead), path: raw(u8)) -> i64 {
    return fs::size_bytes(fs_read, path);
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = file_size(addr(caps.fs_read), cstr("/dev/null"));
    discard(n);
    return 0;
}
```

- `time::now(c: ref(CapTimeRead)) -> i64`
- `env::get(c: ref(CapEnvRead), key: raw(u8)) -> raw(u8)`
- `fs::exists(c: ref(CapFsRead), path: raw(u8)) -> i32`
- `fs::size_bytes(c: ref(CapFsRead), path: raw(u8)) -> i64`
- `rand::next_u32(c: ref(CapRand)) -> u32`

Cap-free output: `io::println(cstr("hi"))`, `io::print_int(n)`,
`io::put_char(cast(i32, 65))`.

## Contracts

<!-- expect-prove: pass -->
```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return (value / divisor);
}

@requires(((i >= 0) && (i < 100)))
fn bounded_index(i: i32) -> i32 {
    return (i + 1);
}

@requires(n >= 0)
@requires(n <= 1000)
@ensures(result >= n)
fn twice(n: i32) -> i32 {
    return (n * 2);
}

fn main() -> i32 {
    return ((safe_div(100, 4) + bounded_index(7)) + twice(4));
}
```

`fastc prove` on this file reports nothing disproved: `twice`'s `@ensures` is
proven by Z3 (the two `@requires` rule out overflow), and the call sites in
`main` are proven syntactically.

## Refinement types, asserts, loop invariants, ghost code

<!-- expect-prove: pass -->
```fastc
type NonZero = i64 where self != 0;
type Percent = i32 where (self >= 0) && (self <= 100);

fn div(a: i64, b: NonZero) -> i64 {
    return (a / b);
}

fn ratio(a: i64, b: i64) -> i64 {
    if (b == cast(i64, 0)) {
        return cast(i64, 0);
    }
    return div(a, b);
}

@requires((n >= 0) && (n <= 1000))
@ensures(result == ((n * (n + 1)) / 2))
fn sum_to(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    @invariant((i >= 0) && (i <= n))
    @invariant(total == ((i * (i + 1)) / 2))
    while (i < n) {
        i = (i + 1);
        total = (total + i);
    }
    return total;
}

@requires((x >= 0) && (x <= 100))
fn half_percent(x: i32) -> Percent {
    ghost let before: i32 = x;
    let h: i32 = (x / 2);
    @assert((h * 2) <= before);
    return h;
}

fn main() -> i32 {
    let r: i64 = ratio(cast(i64, 10), cast(i64, 2));
    return ((cast(i32, r) + sum_to(4)) + half_percent(40));
}
```

- `type Name = Base where pred;` over `self` and constants; `Base` is an
  integer or `bool` type. A plain `type Name = Base;` is just another name.
- A refined type can only be a parameter, return, local or struct field
  type: not `ref(NonZero)`, not `cast(NonZero, x)`, not in a `const`.
- Each `@invariant(...)` goes on its own line directly above `while` /
  `for`. `@assert(...);` is a statement. `ghost let` values can only be
  read by `@assert`, `@invariant` and other `ghost let`s.

## Common mistakes

```fastc
❌  let a: [i32; 5];                  // no array types like this
❌  let a: arr(i32, 5) = [1,2,3,4,5]; // no array literals
✓   let v: Vec[i32] = vec::new(0);

❌  v[i]
✓   vec::get(addr(v), i)

❌  let total: i64 = 0;
✓   let total: i64 = cast(i64, 0);

❌  for let i: i32 = 0; (i < 10); i = (i + 1) { }
✓   for (let i: i32 = 0; (i < 10); i = (i + 1)) { }

❌  fn count(v: Vec[i32]) -> usize    // Vec by value
✓   fn count(v: ref(Vec[i32])) -> usize

❌  return a + b * c;
✓   return (a + (b * c));

❌  fn main() { }
✓   fn main() -> i32 { return 0; }

❌  use io::{print_int, put_char};
✓   use io::print_int;
    use io::put_char;

❌  fn sum(arr: ref(Vec[i32])) -> i64  // `arr` is reserved
✓   fn sum(nums: ref(Vec[i32])) -> i64

❌  fn div(a: i32, b: i32) -> i32       // clashes with libc `div` in the C output
✓   fn safe_div(a: i32, b: i32) -> i32

❌  fn read_cfg() -> i64 { return fs::size_bytes(cstr("x")); }  // no cap
✓   fn read_cfg(fs_read: ref(CapFsRead)) -> i64 { return fs::size_bytes(fs_read, cstr("x")); }
```

Not in fastC: array literals, `match`, exceptions, `let` without a type,
implicit integer widening, stdin readers in the stdlib.
