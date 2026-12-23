---
name: fastc
description: Write, fix, test and prove fastC code (.fc files, fastc.toml, the `fastc` compiler). fastC is not C; load this before writing or editing any .fc file. Use for any task in a fastC project: errors from `fastc check`, `build`, `test` or `verify`; making `fastc build --level V3` pass (disproved obligations, call-site preconditions, @invariant, @alloc, @decreases / @terminates, safety checks); @requires / @ensures contracts; capability parameters; spec files (never edit specs or run `fastc spec approve`).
---

# fastC: write it, then prove it

fastC is a C-like language that compiles to C11. I/O needs a capability
parameter (`ref(CapFsRead)`, minted only in `main` by `caps::init()`), and
`@requires` / `@ensures` contracts become proof obligations that `fastc
prove` discharges with Z3. Follow the rules below, not C habits. Each
section between `guide:` markers is also printed by `fastc guide <topic>`
(no need to run it once you have read this file), and the compiler's
error messages carry the fix for the common mistakes.

<!-- guide:overview -->
## The loop

1. Write the code by the rules below (the syntax section, `fastc guide
   syntax`, has a complete, compiling example; `fastc new --print
   --template parser|out-param|state-machine` prints shapes that pass V3).
   Look stdlib names up, don't guess them: `fastc doc vec` (one line per
   function), `fastc doc vec::get`, `fastc doc from_cstr`.
2. Run `fastc verify` in the project (add `--level V3` when the task asks
   for V3). It checks, proves, builds, runs the tests and `main`, and prints
   one short summary; `--sanitize` adds ASan and UBSan,
   `--output-format json` gives JSON. Fix the first item it lists, rerun.
3. A disproved obligation comes with a counterexample: fix the code, or add
   the suggested `@requires` to your own function. **Never** weaken an
   `@ensures`, delete a contract, edit `specs/`, `specs.lock` or
   `fastc.toml`, lower `@verify`, remove an `@implements`, `@example`,
   `@panics(never)` or `@terminates`, add `extern` / `unsafe`, or run `fastc spec approve`
   to get a pass. If no honest change passes, stop and report the
   obligation ID and counterexample. At V3 every safety check (overflow,
   division, bounds, shift) must be proven too, and `fastc verify` lists
   the inputs that make one fire: add a guard, a loop `@invariant`
   bounding the index (`i <= v.len`) or a wider type (`fastc guide loop`).
4. One command per shell call: no `&&`, `;`, pipes, heredocs or `cd`.
   `fastc verify` already chains the steps. Edit files with your editor
   tool, not `sed` or `cat > file`.

## Rules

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
  Mutating calls take `addrm`: `vec::push(addrm(v), 1)`. An `mref` is
  exclusive: never `f(addr(v), addrm(v))`.
- No `[1, 2]` literals and no `v[i]`: `let v: Vec[i32] = vec::new(0);`
  (an empty seed fixes the element type: `vec::new(cast(u8, 0))`,
  `vec::new(str::make())`), `vec::push(addrm(v), x)`, `vec::get(addr(v), i)`,
  `vec::len(addr(v))`. A slice's length is `s.len`, an element `at(s, i)`.
- `opt` / `res`: `if let some(x) = o { }`, `if let ok(v) = r { } else
  err(e) { }`, `none(i32)`, `some(x)`, `ok(x)`, `err(e)`.
- Strings: `cstr("hi")` is a C string (`raw(u8)`), `str::from_cstr(p)`
  a `Str`, `bytes("hi")` a `slice(u8)`.
- `Vec`, `Str`, `HashMap` and structs holding one have one owner: `let
  w = v;`, passing by value or returning moves `v`. Lend with `addr(v)` /
  `addrm(v)`; never return `addr(local)`.
- I/O takes the narrowest cap as a parameter, `fs_read: ref(CapFsRead)`;
  `main` does `let caps: Caps = caps::init();` and passes
  `addr(caps.fs_read)`. Never name a variable after a module (`fs`, `vec`)
  or a reserved word (`ok`, `err`, `some`, `none`, `ref`, `at`, `slice`).
- Peer data (`net::recv_untrusted`) is `untrusted(T)`: only a
  `@validator` decides on it. Call the one the error names.
- A loop in a function with an `@ensures` needs `@invariant(...)` lines
  directly above the `while` / `for`, bounding the counter and relating
  every accumulator to it.
- Test in `test "name" { }` blocks with `@assert(x == 1);` (bind calls to
  locals first; `fastc guide tests`); `fastc verify` runs them. Keep
  `main` short: at V3 it is proven like every other function.

Topics: `fastc guide syntax`, `loop`, `stdlib`, `caps`, `enums`,
`contracts`, `tests`, `specs`, `errors`.
<!-- /guide -->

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

More (types, structs, `res`, refinement types, ghost code):
[references/syntax.md](references/syntax.md).
<!-- /guide -->

## More

`fastc guide loop` (proving, V3) and [references/proof-loop.md](references/proof-loop.md);
`fastc guide stdlib`, `caps` and [references/syntax.md](references/syntax.md);
`fastc guide contracts` (also `untrusted`, [references/contracts.md](references/contracts.md));
`fastc guide tests`, `specs` ([references/workflow.md](references/workflow.md));
`fastc guide errors` ([references/errors.md](references/errors.md)); several
agents at once: [references/parallel-agents.md](references/parallel-agents.md).
Report outcomes, never "verified" alone: what each proof gives is in
[references/outcomes.md](references/outcomes.md).
