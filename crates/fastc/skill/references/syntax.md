# fastC syntax reference

Every `fastc` block in this file is compiled by `scripts/check_skill.py` in
CI, so the patterns below are known to compile. Blocks containing ❌ are
deliberately wrong and are skipped.

Bodies are written in the compact form of fastC 1.6 (RFC 0010). Each
shorthand is the long form it stands for, and both compile:

| Compact (write this) | Long form (also valid) |
|---|---|
| `let n = vec::len(v);` | `let n: usize = vec::len(v);` |
| `let t: i64 = 0;` | `let t: i64 = cast(i64, 0);` |
| `i += 1;` for a `usize` `i` | `i = (i + cast(usize, 1));` |
| `if i < n { }`, `while i < n { }`, `switch k { }` | `if (i < n) { }`, ... |
| `a + b + c` (one operator) | `(a + b) + c` |
| `fn log(x: i32) { }` | `fn log(x: i32) -> void { }` |

Signatures, struct fields and contract clauses stay explicit.

## A complete program

```fastc
use io::print_int;

fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = 0;
    let n = vec::len(v);
    let i: usize = 0;
    while i < n {
        total += cast(i64, vec::get(v, i));
        i += 1;
    }
    return total;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::push(addrm(v), 3);
    let result = sum(addr(v));
    print_int(cast(i32, result));
    return 0;
}
```

## Types

| Type | What it is | How to construct |
|---|---|---|
| `i8 i16 i32 i64` | Signed ints | A literal where the type is expected (`let x: i64 = 5;`), else `i32`; `cast(T, expr)` converts a value |
| `u8 u16 u32 u64` | Unsigned ints | A literal where the type is expected; `cast(T, expr)` |
| `usize isize` | Pointer-sized ints | A literal where the type is expected; `cast(usize, expr)` |
| `f32 f64` | Floats | `3.14` is `f64`, or `f32` where `f32` is expected; `cast(f32, x)` to narrow a value |
| `f32ieee f64ieee` | IEEE floats (1.6) | as `f32` / `f64`, but `/` by zero gives `inf` / NaN instead of trapping; `cast(f64ieee, x)` converts (free) |
| `bool` | Boolean | `true`, `false` |
| `ref(T)`, `mref(T)` | Safe references; an `mref` is exclusive (since 1.6) | `addr(x)`, `addrm(x)`; read through with `deref(r)` |
| `raw(T)`, `rawm(T)` | C pointers | FFI, `cstr("...")`; NULL is `null(raw(T))` / `null(rawm(T))` (since 1.4) |
| `Vec[T]` | Growable array | `vec::new(seed)`, `vec::push(addrm(v), x)` |
| `arr(T, N)` | Fixed-size array | `[1, 2, 3]`, `[0; 64]` (since 1.6); `const T: arr(u8, 2) = ['a', 'b'];` is a read-only table |
| `slice(T)` | View of `len` elements | `bytes("...")` (a `slice(u8)`), `at(a, lo..hi)` of an array or slice (since 1.6), a parameter, FFI; length `s.len`, element `at(s, i)` |
| `unicode::CodePoint` | Unicode scalar value (refined `u32`, since 1.6) | a literal, or a value guarded by `unicode::is_scalar(c)`; decode with `utf8::decode_at(s, i)` / `utf16::decode_at(s, i)` (and `len_at` for the step) |
| `unicode::Str16`, `unicode::Latin1` | UTF-16 (WTF-16) / one-byte strings (since 1.6) | `str16::from_str(addr(s))`, `latin1::from_str(addr(s))` (an `opt`); release with `str16::dispose` / `latin1::dispose` |
| `opt(T)` | Optional | `some(x)`, `none(T)` |
| `res(T, E)` | Result | `ok(x)`, `err(e)` (the other side comes from the declared type) |

Signed overflow traps at runtime. Use `i64` accumulators for sums.

Floats are IEEE 754 (since 1.6, RFC 0020): a NaN equals nothing (`x == x` is
false for one), `-0.0 == 0.0` but `signbit(-0.0)` is true, `0.1 + 0.2` is
`0.30000000000000004`. `is_nan(x)`, `is_finite(x)`, `signbit(x)` and
`bit_cast(u64, x)` / `bit_cast(f64, n)` work in code and contracts. An
`f32` / `f64` division by zero traps, and so does `cast(i32, x)` when `x`
doesn't fit (or is a NaN); `%` and bitwise operators don't take floats.

```fastc
@ensures(!signbit(result))
fn magnitude(x: f64ieee) -> f64ieee {
    if signbit(x) {
        return -x;
    }
    return x;
}

fn main() -> i32 {
    let inf: f64ieee = magnitude(-1.0) / 0.0;
    if is_finite(inf) {
        return 1;
    }
    return 0;
}
```

Since 1.6: `'a'`, `'\n'`, `'\u{E9}'` are character literals, integer
literals typed by their context (`c == 'a'` with `c: u8`). `at(s, lo..hi)`
is the slice of elements `lo` to `hi - 1` (`usize` bounds), checked
`lo <= hi <= len` like an index; a sub-slice of a local array can't be
returned. Every comma-separated list takes a trailing comma, `fastc fmt`
breaks lists past 100 columns, and `///` documents struct fields and enum
variants.

## Structs, optionals, loops

```fastc
struct Point {
    x: i32,
    y: i32,
}

fn manhattan(p: ref(Point)) -> i32 {
    return deref(p).x + deref(p).y;
}

fn first_positive(v: ref(Vec[i32])) -> opt(i32) {
    let i: usize = 0;
    while i < vec::len(v) {
        let x = vec::get(v, i);
        if x > 0 {
            return some(x);
        }
        i += 1;
    }
    return none(i32);
}

fn main() -> i32 {
    let p = Point { x: 3, y: 4 };
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 5);
    let o = first_positive(addr(v));
    discard(o);
    for (let i = 0; i < 3; i += 1) {
        discard(i);
    }
    return manhattan(addr(p));
}
```

`discard(x)` marks a value as intentionally unused.

Read the value out of an `opt(T)` with `if let some(NAME) = EXPR { }`
(since 1.3; the 1.0 form `if let NAME = unwrap_checked(EXPR)` still works).
`if let x = o {` without `some(...)` is a parse error. `str::from_cstr(p)`
turns a `raw(u8)` such as `cstr("...")` into the `Str` that `fs::read_*` take.
String literals take only the escapes `\n` `\r` `\t` `\0` `\\` `\"`; any other
(`"\xff"`, `"\."`) is a parse error since 1.6 (unreleased): push other bytes
as values (`vec::push(addrm(v), cast(u8, 255))`) and write a literal
backslash as `\\`.

```fastc
use io::print_i64;

fn doubled(o: opt(i32)) -> i32 {
    if let some(v) = o {
        return v * 2;
    }
    return 0;
}

fn file_len(fs_read: ref(CapFsRead), path: raw(u8)) -> i64 {
    let name = str::from_cstr(path);
    if let some(data) = fs::read_bytes(fs_read, addr(name)) {
        return cast(i64, vec::len(addr(data)));
    }
    return -1;
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    print_i64(file_len(addr(caps.fs_read), cstr("/dev/null")));
    return doubled(some(0));
}
```

## Reading `opt` and `res` (since 1.3)

```fastc
enum ParseError {
    Empty,
    TooLong,
}

@ensures(is_ok(result) == ((n > 0) && (n <= 8)))
fn check_len(n: i32) -> res(i32, ParseError) {
    if n <= 0 {
        return err(ParseError_Empty);
    }
    if n > 8 {
        return err(ParseError_TooLong);
    }
    return ok(n);
}

@requires(is_some(o))
fn get(o: opt(i32)) -> i32 {
    return unwrap_or(o, 0);
}

fn main() -> i32 {
    let total = 0;
    if let ok(n) = check_len(4) {
        total += n;
    } else err(e) {
        return 1;
    }
    if let err(why) = check_len(0) {
        if why != ParseError_Empty {
            return 2;
        }
    }
    let o = some(3);
    if let some(x) = o {
        total += x;
    }
    if is_err(check_len(9)) && is_some(o) {
        total += unwrap_or(check_len(9), 0);
    }
    return (total + get(some(1))) - 8;
}
```

- `if let some(x) = o { } else { }`, `if let ok(v) = r { } else err(e) { }`,
  `if let err(e) = r { } else ok(v) { }`. The else binding is optional.
- `is_some(o)`, `is_none(o)`, `is_ok(r)`, `is_err(r)` are `bool`s and are
  allowed in `@requires` / `@ensures`. The prover models the variant only,
  not the value inside.
- `unwrap_or(x, default)`: the value or the default; both are evaluated.
- Don't write `r.is_ok`, `r.ok`, `match`, `?`, `unwrap(r)` or `result is ok`.
- Each `if let` name must be unique in the function (as for `let`), or the
  prover leaves the body unmodelled.

<!-- guide:enums -->
## Sum types and `match` (since 1.6)

`use inventory::Event;` imports the enum and its variants (since 1.6): write
`Event_Added(4)`. Without importing the enum, name the variant by its path,
`inventory::Event_Added(4)`.

```fastc
enum Tok {
    Num(i64),
    Ident(usize, usize),
    Plus,
    Eof,
}

fn weight(t: Tok) -> i64 {
    match t {
        Tok_Num(n) => {
            if (n < 0) || (n > 100) {
                return 0;
            }
            return n;
        }
        Tok_Ident(_, len) => {
            return cast(i64, len % 100);
        }
        Tok_Plus => {
            return 1;
        }
        Tok_Eof => {
            return 0;
        }
    }
}

@ensures(is(result, Tok_Eof))
fn end() -> Tok {
    return Tok_Eof;
}

fn main() -> i32 {
    let t = Tok_Ident(0, 3);
    if is(end(), Tok_Num) {
        return 1;
    }
    if let Tok_Ident(start, _) = t {
        discard(start);
    }
    return cast(i32, weight(t) - 3);
}
```

- A variant with data is built by calling it (`Tok_Num(5)`); one without
  is the value `Tok_Eof`. A literal argument takes the payload's type.
- `match` is a statement and must handle every variant: an arm per
  variant, or a last `_ => { }` that covers something. A missing variant
  is `non-exhaustive match on Tok: no arm for ...`; paste the arms the hint
  lists. Prefer listing every variant to `_`.
- Patterns are one level deep: `Tok_Ident(start, _)` binds names or `_`;
  match a nested value inside the arm. No guards, no `A | B`, no literal
  patterns (integers use `switch`). Arms are blocks; assign or `return` in
  each to compute a value.
- Binders are copies. A payload that owns memory (`Str`, `Vec`) is moved
  out when bound: match a value you own; through a `ref` bind it as `_`.
- `is(e, Tok_Num)` is a `bool`, also in `@requires` / `@ensures`. Enums
  with data have no `==` and no `switch`.
- Recursive data (trees, ASTs): keep nodes in a `Vec[Node]` and use `usize`
  indices for children; `Add(Expr, Expr)` is rejected (no finite size),
  and so is a struct holding itself by value (`next: opt(List)`): link
  by `usize` / `opt(usize)` index, or hold a `Vec[List]` / `ref(List)`.
- Generic enums: `enum Maybe[T] { Nothing, Just(T), }`, used as `Maybe[i32]`.
  `Maybe_Just(5)` takes `T` from the expected type or from its value;
  `Maybe_Nothing` needs a typed context (`let m: Maybe[i32] = Maybe_Nothing;`).
  Every parameter must appear in a payload; recursion is `Vec[Tree[T]]`
  inside `Tree[T]`, with the same parameters.

| Write | Not |
|---|---|
| `enum E { V(i32, Str), W, }` | `enum E { V { x: i32 } }` (no named payload fields) |
| `E_V(1, s)`, `E_W` | `E::V(1, s)`, `E_W()` |
| `match e { E_V(x, _) => { ... } E_W => { ... } }` | `E_V(x, _) => expr,` (arms are blocks) |
| `if let E_V(x, y) = e { } else { }` | `if let E_V(x, y) = e { } else if ...` |
| `is(e, E_V)` | `e == E_V` (no `==` on enums with data) |
| `Vec[Node]` + `usize` child indices | `enum Expr { Add(Expr, Expr) }` (infinite size) |
| `enum Maybe[T] { Just(T), Nothing, }` | `enum Maybe<T>`, `Maybe::Just` |
| `let m: Maybe[i32] = Maybe_Nothing;` | `let m = Maybe_Nothing;` (no `T` to infer) |
<!-- /guide -->

## Capability-gated stdlib

```fastc
use caps::init;

fn file_size(fs_read: ref(CapFsRead), path: raw(u8)) -> i64 {
    return fs::size_bytes(fs_read, path);
}

fn main() -> i32 {
    let caps: Caps = init();
    let n = file_size(addr(caps.fs_read), cstr("/dev/null"));
    discard(n);
    return 0;
}
```

A few common signatures follow. For anything else, look it up instead of
guessing: `fastc doc` lists every prelude module and its functions,
`fastc doc fs` one module, `fastc doc fs::read_bytes` one function (signature,
`@requires` / `@ensures`, capabilities), and `fastc doc from_cstr` searches
every module for a name. Through MCP, the `stdlib` tool does the same.

- `time::now(c: ref(CapTimeRead)) -> i64`
- `env::get(c: ref(CapEnvRead), key: raw(u8)) -> raw(u8)`
- `fs::exists(c: ref(CapFsRead), path: raw(u8)) -> i32`
- `fs::size_bytes(c: ref(CapFsRead), path: raw(u8)) -> i64`
- `rand::next_u32(c: ref(CapRand)) -> u32`
- `fs::read_to_str(c: ref(CapFsRead), path: ref(Str)) -> opt(Str)`,
  `fs::read_bytes(...) -> opt(Vec[u8])`, `fs::list_dir(...) -> opt(Vec[Str])`,
  `fs::stat(...) -> opt(FileStat)`
- `fs::write_str(c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool`,
  `fs::append_str`, `fs::create_dir`, `fs::remove_dir`, `fs::remove_file`,
  `fs::rename`
- On `none` / `false`, `fs::last_error()` says why (`FsError_NotFound`, ...);
  `fs::error_message(e)` gives the `perror` text.
- Prefer the `res` forms where they exist (since 1.3): `fs::read_to_str_res`,
  `fs::read_bytes_res`, `fs::list_dir_res`, `fs::stat_res` return
  `res(T, FsError)`; `proc::run_res`, `proc::output_res` return
  `res(T, ProcError)`.
- `proc::run(c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> opt(ProcStatus)`;
  `proc::output(...) -> opt(ProcOutput)` also captures stdout. No shell.

Cap-free standard streams: `io::println(cstr("hi"))`, `io::print_int(n)`,
`io::put_char(65)`, `io::print_str(addr(s))`,
`io::read_line() -> opt(Str)`, `io::read_byte() -> i32` (-1 at EOF),
`io::read_all() -> opt(Str)`, `io::eprintln(cstr("error"))`,
`io::eprint_str(addr(s))`.

## Contracts

<!-- expect-prove: pass -->
```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return value / divisor;
}

@requires(((i >= 0) && (i < 100)))
fn bounded_index(i: i32) -> i32 {
    return i + 1;
}

@requires(n >= 0)
@requires(n <= 1000)
@ensures(result >= n)
fn twice(n: i32) -> i32 {
    return n * 2;
}

fn main() -> i32 {
    return safe_div(100, 4) + bounded_index(7) + twice(4);
}
```

`fastc prove` on this file reports nothing disproved: `twice`'s `@ensures` is
proven by Z3 (the two `@requires` rule out overflow), and the call sites in
`main` are proven syntactically.

A slice's length is `s.len` in a clause too: `@requires(i < s.len)` makes
every caller prove its index, and `at(s, i)` in the body is then proven in
bounds (its check is removed at V2).

## Refinement types, asserts, loop invariants, ghost code

<!-- expect-prove: pass -->
```fastc
type NonZero = i64 where self != 0;
type Percent = i32 where (self >= 0) && (self <= 100);

fn div(a: i64, b: NonZero) -> i64 {
    return a / b;
}

fn ratio(a: i64, b: i64) -> i64 {
    if b == 0 {
        return 0;
    }
    return div(a, b);
}

@requires((n >= 0) && (n <= 1000))
@ensures(result == n)
fn steps(n: i32) -> i32 {
    let left = n;
    let taken = 0;
    @invariant((left >= 0) && (taken >= 0))
    @invariant((left + taken) == n)
    while left > 0 {
        left -= 1;
        taken += 1;
    }
    return taken;
}

@requires((x >= 0) && (x <= 100))
fn half_percent(x: i32) -> Percent {
    ghost let before: i32 = x;
    let h = x / 2;
    @assert((h * 2) <= before);
    return h;
}

fn main() -> i32 {
    let r = ratio(10, 2);
    return cast(i32, r) + steps(4) + half_percent(40);
}
```

- `type Name = Base where pred;` over `self` and constants; `Base` is an
  integer or `bool` type. A plain `type Name = Base;` is just another name.
- A refined type can only be a parameter, return, local or struct field
  type: not `ref(NonZero)`, not `cast(NonZero, x)`, not in a `const`.
- Each `@invariant(...)` goes on its own line directly above `while` /
  `for`. `@assert(...);` is a statement. `ghost let` values (always with
  their type) can only be read by `@assert`, `@invariant` and other
  `ghost let`s.
- A `let` of a refined type keeps its annotation (`let p: Port = ...;`):
  `let p = ...;` would be the base type, without the refinement.

## Library boundaries (since 1.6 (unreleased), RFC 0024)

- `@export_checked` above a function a C or Rust host calls: every
  `@requires` stays checked on entry at every level, even where your own
  call sites prove it. Needs at least one `@requires`; not on generics.
- `mul_hi(a, b)`: high half of the full product of two unsigned values of
  one type (`math::mul_wrap_u64(a, b)` is the low half). `bit_cast(i32, x)` / `bit_cast(u32,
  y)`: same bits, other signedness, same width. Both work in contracts.
- `math::add_sat_u32(a, b)`, `math::sub_sat_i64(a, b)`,
  `math::mul_sat_u8(a, b)`, ...: clamp instead of trapping; their
  `@ensures` are exact, so your proofs can use them.
- `become f(args);` is a tail call that can't grow the stack (self calls
  are a jump; calls to another function need the same signature and
  Clang 13+/GCC 15+). No `defer` pending, no `addr(...)` or
  pointer-holding locals in the arguments, and every `@ensures` of the
  function must be proven.

## Common mistakes

```fastc
❌  let a: [i32; 5];                  // no array types like this
✓   let a: arr(i32, 5) = [1, 2, 3, 4, 5];  // since 1.6; a Vec[i32] to grow

❌  let w = s[2..4];                   // no brackets
✓   let w = at(s, 2..4);               // a slice(T) of a slice or an array

❌  v[i]
✓   vec::get(addr(v), i)

❌  if i < len(s) { return at(s, i); }    // no len() function
✓   if i < s.len { return at(s, i); }     // slice length, also in contracts

❌  let k = 0; while k < s.len { k += 1; } // `k` is i32, `s.len` is usize
✓   let k: usize = 0; while k < s.len { k += 1; }

❌  let b: u8 = 300;                      // a literal must fit its type
✓   let b: u8 = 255;

❌  let w: i64 = x;                       // x: i32; values never convert
✓   let w = cast(i64, x);

❌  for let i = 0; i < 10; i += 1 { }
✓   for (let i = 0; i < 10; i += 1) { }

❌  if x > 0 && y > 0 { }                 // mixed operators
✓   if (x > 0) && (y > 0) { }

❌  @ensures(result == a + b + c)          // contracts take no chains
✓   @ensures(result == ((a + b) + c))

❌  fn count(v: Vec[i32]) -> usize    // Vec by value
✓   fn count(v: ref(Vec[i32])) -> usize

❌  return a + b * c;
✓   return a + (b * c);

❌  fn main() { }                       // `-> void` may go, but main returns i32
✓   fn main() -> i32 { return 0; }

❌  fn sum(arr: ref(Vec[i32])) -> i64  // `arr` is reserved
✓   fn sum(nums: ref(Vec[i32])) -> i64

❌  let view = at(s, 0..4);             // reserved for 2.1, like `capture`, `dyn`, `frozen`
✓   let window = at(s, 0..4);           // (`fastc fix` renames them)

❌  vec::extend(addrm(v), addr(v))      // an `mref` is exclusive: not beside a `ref` to `v`
✓   let c = vec::clone(addr(v)); vec::extend(addrm(v), addr(c));

❌  add(addrm(p), addr(p.a))            // `p.a` is inside `p`
✓   add(addrm(p.b), addr(p.a))          // disjoint fields are fine

❌  fn div(a: i32, b: i32) -> i32       // clashes with libc `div` in the C output
✓   fn safe_div(a: i32, b: i32) -> i32

❌  fn read_cfg() -> i64 { return fs::size_bytes(cstr("x")); }  // no cap
✓   fn read_cfg(fs_read: ref(CapFsRead)) -> i64 { return fs::size_bytes(fs_read, cstr("x")); }
```

Not in fastC: `match`, exceptions, `let` without an
initialiser, implicit conversions between values (only a literal adapts to
its context), operator precedence, `++` / `--`, field access on `opt` /
`res` (use `if let`, `is_ok`, `unwrap_or`).

<!-- guide:stdlib -->
## Standard library

Do not guess names or grep generated C. `fastc doc` lists every module;
`fastc doc fs` one module; `fastc doc fs::read_bytes` one function
(signature, `@requires` / `@ensures`, the cap it takes); `fastc doc
from_cstr` finds a name in any module; `--json` for JSON.

Call functions qualified (`deque::len(addr(d))`): several modules share
names such as `len`. Text: `str::push_str`, `str::push_i64`,
`str::push_u64`, `str::push_hex_u64`; parse with `str::parse_i64` /
`str::parse_u64` (they return `res(T, ParseIntError)`); no format strings.
Collections: `Vec[T]`, `HashMap[K, V]`, `HashSet[T]`, `Deque[T]`;
`vec::from_slice(bytes("ab"))` copies a slice into a `Vec`. Integer
`+ - *` trap on overflow, unsigned too since 1.6 (`len - 1` on 0 traps):
guard them, or `math::checked_add_u64`, `checked_mul_u64`,
`checked_add_i64`, `checked_mul_i64` return an `opt`. Meant to wrap (a
hash)? `math::add_wrap_u32(a, b)` (`sub_wrap` / `mul_wrap`, every type)
or `@overflow(wrap)` above the function. Files and
processes: prefer `fs::read_bytes_res`, `fs::read_to_str_res`,
`fs::stat_res`, `proc::run_res`: the error comes back in the `res`. Free
an owner once, after its last use: `vec::release(addrm(v))`,
`str::dispose(addrm(s))`.
<!-- /guide -->

<!-- guide:caps -->
## Capabilities

```fastc
use time::now;

fn stamp(clock: ref(CapTimeRead)) -> i64 {
    return now(clock);
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    let t = stamp(addr(caps.time_read));
    discard(t);
    return 0;
}
```

- The caps are `CapFsRead`, `CapFsWrite`, `CapNetConnect`,
  `CapNetListen`, `CapProcSpawn`, `CapTimeRead`, `CapRand`, `CapEnvRead`;
  the `Caps` fields are `fs_read`, `fs_write`, `net_connect`,
  `net_listen`, `proc_spawn`, `time_read`, `rand`, `env_read`.
- `caps::init()` is legal only in `main` and tests. Never write
  `CapFsRead {}`.
- If a call fails with "expected N arguments", it needs a cap: add the
  `ref(Cap...)` parameter and pass it down from `main`. Never add an
  `extern` declaration or `unsafe` block to get around a capability.
- Sockets: `net::listen_tcp` (`CapNetListen`), `net::connect_tcp`
  (`CapNetConnect`) return a handle the other `net::` calls take.
- Peer data (`net::recv_untrusted`) is `untrusted(T)`: only a
  `@validator` decides on it. Call the one the error names.
<!-- /guide -->
