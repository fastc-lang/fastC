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


<!-- guide:syntax -->
## Syntax cheatsheet

<!-- expect-prove: pass -->
```fastc
use io::print_int;

@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
fn withdraw(balance: i32, amount: i32) -> i32 {
    return (balance - amount);
}

fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = 0;
    let i: usize = 0;
    while i < vec::len(v) {
        total += cast(i64, vec::get(v, i));
        i += 1;
    }
    return total;
}

@requires(i < s.len)
fn byte_at(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}

fn first_positive(v: ref(Vec[i32])) -> opt(i32) {
    for (let i: usize = 0; i < vec::len(v); i += 1) {
        let x = vec::get(v, i);
        if x > 0 {
            return some(x);
        }
    }
    return none(i32);
}

fn report(n: i64) {
    print_int(cast(i32, n));
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    let s = sum(addr(v));
    report(s);
    if let some(x) = first_positive(addr(v)) {
        discard(x);
    }
    let b = bytes("hello");
    if b.len > 4 {
        discard(byte_at(b, 4));
    }
    if (s > 0) && (s < 100) {
        return withdraw(10, 3);
    }
    return 1;
}
```

- `use` lines go at the top: `use io::print_int;` or
  `use io::{print_int, put_char};`. Otherwise call `module::name(...)`.
- `for` keeps its parentheses: `for (let i: usize = 0; i < n; i += 1) { }`.
- `x += 1;` (also `-= *= /= %= &= |= ^= <<= >>=`) is `x = (x + 1);`.
- A function returning nothing may leave out `-> void`.
- `discard(x)` marks a value as intentionally unused.
- `Vec` / `HashMap` / `Deque` fields are read-only (`v.len` reads; change a
  `Vec` only with `vec::` functions). `vec::get` can't copy an element that
  owns memory: use `vec::get_clone`.
- C calls go in `unsafe { }`; a null pointer is `null(rawm(T))`. Avoid libc
  names (`div`, `exit`) and C keywords (`double`) as function names.

More (types, structs, `res`, refinement types, ghost code): the sections
below in this file.

## All the rules

- `@requires(...)` / `@ensures(...)` go on the lines directly above `fn`.
  Inside a contract, `@assert` or `@invariant`, parenthesise every
  operator (`@ensures(result == ((a + b) + c))`) and call nothing: bind
  the call first (`let n = vec::len(v);`, then `@invariant(i <= n)`).
- Signatures are explicit: every parameter and return type.
  `fn main() -> i32` returns a value.
- Bodies are compact: `let n = vec::len(v);`, `let t: i64 = 0;`, `i += 1;`,
  `if x > 0 { }`, `while i < n { }`. `let k = 0;` is an `i32`; write the
  type for anything else. There is no `mut`, `++` or implicit return.
- Values never convert implicitly: `cast(i64, x)`. A literal takes its
  context's type. A `bool` is not a number.
- No precedence: mixed operators need parentheses, `(a * b) + c`,
  `(x > 0) && (y > 0)`. A chain of one operator (`a + b + c`) is fine.
- `addr(x)` is a `ref(T)`, `addrm(x)` an `mref(T)`; there is no `&`.
  Mutating calls take `addrm`: `vec::push(addrm(v), 1)`.
- No `[1, 2]` literals and no `v[i]`: `let v: Vec[i32] = vec::new(0);`
  (the seed fixes the element type: `vec::new(cast(u8, 0))` for a
  `Vec[u8]`), `vec::push(addrm(v), x)`, `vec::get(addr(v), i)`,
  `vec::len(addr(v))`. A slice's length is `s.len`, an element `at(s, i)`.
- `opt` / `res`: `if let some(x) = o { }`, `if let ok(v) = r { } else
  err(e) { }`, `none(i32)`, `some(x)`, `ok(x)`, `err(e)`. No `match`.
- Strings: `cstr("hi")` is a C string (`raw(u8)`), `str::from_cstr(p)`
  a `Str`, `bytes("hi")` a `slice(u8)`.
- `Vec`, `Str`, `HashMap` and structs holding one have one owner: `let
  w = v;`, passing by value or returning moves `v`. Lend with `addr(v)` /
  `addrm(v)`; never return `addr(local)`.
- I/O takes the narrowest cap as a parameter, `fs_read: ref(CapFsRead)`;
  `main` does `let caps: Caps = caps::init();` and passes
  `addr(caps.fs_read)`. Never name a variable after a module (`fs`, `vec`)
  or a reserved word (`ok`, `err`, `some`, `none`, `ref`, `at`, `slice`).
- A loop in a function with an `@ensures` needs `@invariant(...)` lines
  directly above the `while` / `for`, bounding the counter and relating
  every accumulator to it.
- Test in `test "name" { }` blocks with `@assert(x == 1);` (bind calls to
  locals first; `fastc guide tests`); `fastc verify` runs them. Keep
  `main` short: at V3 it is proven like every other function.
<!-- /guide -->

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
| `bool` | Boolean | `true`, `false` |
| `ref(T)`, `mref(T)` | Safe references; an `mref` is exclusive (since 1.6) | `addr(x)`, `addrm(x)`; read through with `deref(r)` |
| `raw(T)`, `rawm(T)` | C pointers | FFI, `cstr("...")`; NULL is `null(raw(T))` / `null(rawm(T))` (since 1.4) |
| `Vec[T]` | Growable array | `vec::new(seed)`, `vec::push(addrm(v), x)` |
| `slice(T)` | View of `len` elements | `bytes("...")` (a `slice(u8)`), a parameter, FFI; length `s.len`, element `at(s, i)` |
| `opt(T)` | Optional | `some(x)`, `none(T)` |
| `res(T, E)` | Result | `ok(x)`, `err(e)` (the other side comes from the declared type) |

Signed overflow traps at runtime. Use `i64` accumulators for sums.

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

## Common mistakes

```fastc
❌  let a: [i32; 5];                  // no array types like this
❌  let a: arr(i32, 5) = [1,2,3,4,5]; // no array literals
✓   let v: Vec[i32] = vec::new(0);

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

❌  vec::extend(addrm(v), addr(v))      // an `mref` is exclusive: not beside a `ref` to `v`
✓   let c = vec::clone(addr(v)); vec::extend(addrm(v), addr(c));

❌  add(addrm(p), addr(p.a))            // `p.a` is inside `p`
✓   add(addrm(p.b), addr(p.a))          // disjoint fields are fine

❌  fn div(a: i32, b: i32) -> i32       // clashes with libc `div` in the C output
✓   fn safe_div(a: i32, b: i32) -> i32

❌  fn read_cfg() -> i64 { return fs::size_bytes(cstr("x")); }  // no cap
✓   fn read_cfg(fs_read: ref(CapFsRead)) -> i64 { return fs::size_bytes(fs_read, cstr("x")); }
```

Not in fastC: array literals, `match`, exceptions, `let` without an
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
Collections: `Vec[T]`, `HashMap[K, V]`, `HashSet[T]`, `Deque[T]`. Files and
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
<!-- /guide -->
