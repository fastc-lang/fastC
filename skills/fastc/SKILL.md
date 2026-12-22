---
name: fastc
description: Write, fix, test and prove fastC code (.fc files, fastc.toml, the `fastc` compiler). fastC is not C; load this before writing or editing any .fc file. Use for any task in a fastC project, including compile, parse or type errors from `fastc check`, `build`, `run`, `test` or `verify`; making `fastc prove` or `fastc build --level V3` pass (disproved obligations, counterexamples, call-site preconditions, @invariant, @panics(never), @example); capability parameters (CapFsRead, CapTimeRead, ...); @requires / @ensures contracts; `fastc mutate` and `fastc review`; implementing specs/*.fcs with @implements (never edit specs or run `fastc spec approve`); and working alongside other agents in an agentvfs fork or a git worktree.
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
   syntax`, has a complete, compiling example). Look stdlib names up,
   don't guess them: `fastc doc vec` (one line per function), `fastc doc
   vec::get`, `fastc doc from_cstr`.
2. Run `fastc verify` in the project (add `--level V3` when the task asks
   for V3). It checks, proves, builds, runs the tests and `main`, and prints
   one short summary; `--sanitize` adds AddressSanitizer and UBSan,
   `--output-format json` gives JSON. Fix the first item it lists, rerun.
3. A disproved obligation comes with a counterexample: fix the code, or add
   the suggested `@requires` to your own function. **Never** weaken an
   `@ensures`, delete a contract, edit `specs/`, `specs.lock` or
   `fastc.toml`, lower `@verify`, remove an `@implements`, `@example` or
   `@panics(never)`, add `extern` / `unsafe`, or run `fastc spec approve`
   to get a pass. If no honest change passes, stop and report the
   obligation ID and counterexample.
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

Topics: `fastc guide syntax`, `loop`, `stdlib`, `caps`, `contracts`,
`tests`, `specs`, `errors`.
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

<!-- guide:loop -->
## The proof loop

`fastc verify` runs all of it; the steps, one at a time:

1. `fastc prove --level V3` (`--output-format json` for JSON). Exit code 1 means something is
   disproved or blocks V3. `fastc obligations --unresolved` lists only what
   is not proven.
2. For each `disproved` obligation read the `counterexample` (inputs that
   break it) and the `suggestion` (a `@requires` Z3 checked). Fix the body,
   or add the suggestion to your own function when the counterexample is an
   input it should not accept. A `call_site` obligation is the caller's:
   guard the call (`if x > 0 { f(x); }`) or give the caller that `@requires`.
3. Repeat until nothing is `disproved` and the V3 `verdict` has `passes:
   true`.

`runtime` is not a failure below V3: the check stays in the C. At V3 every
obligation except a `@requires` must be `proven`, and (since 1.6) every
safety check too (`overflow`, `div_by_zero`, `bounds`, `shift`): no runtime
trap may remain, so `i % len` "meeting" `@ensures(result < len)` by
trapping on `len == 0` fails. A `call_site` left `runtime` blocks, stdlib
calls (`vec::get`) included; its `reason` says why (guard the call, or take
the vector as a `ref(Vec[T])` parameter). Exclude a blocking check's inputs
with a guard or a `@requires` you may add, or report its ID; a
`residual_trap` is an unmodelled body. Never set `allow_runtime_checks` or
`allow_unknown` to get a pass. Loops need
`@invariant` clauses for anything that relates variables across
iterations. `unknown` (Z3's resource limit, already retried at 16x): follow
its `expensive` hint; `"timed_out": true` means a
busy machine, run it again. Below V3 a safety check left `runtime`
never fails `fastc prove`.

Report outcomes, not "verified" alone (`fastc prove` / `verify` end
with them; `guarantees` in JSON): a proven `@ensures` holds at every
return; a removed safety check can't trap, a kept one may abort; V3 =
every goal and safety check proven; `@panics(never)` = no trap on inputs
meeting `@requires`; an entailed `@example` is pinned down by the spec.
Name the `assumptions` ("V3 passes, assuming `getpid` (extern)"), never
add one to pass. A proof says the code meets the contract, not that the
contract is right ([references/outcomes.md](references/outcomes.md)).
If `fastc assumptions --baseline FILE` fails in CI, report the new
assumption; refreshing it is the user's call. Worked examples:
[references/proof-loop.md](references/proof-loop.md); JSON fields:
[references/obligations-json.md](references/obligations-json.md).
<!-- /guide -->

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

## More

- Contracts, refinement types, `@invariant`, `ghost`, `@panics(never)`,
  `@example`, `fastc mutate`: [references/contracts.md](references/contracts.md)
  (`fastc guide contracts`).
- Tests (`fastc test`), `fastc review`, spec files, MCP, other commands:
  [references/workflow.md](references/workflow.md) (`fastc guide tests`,
  `fastc guide specs`).
- Symptom, cause and fix for the failures agents hit most:
  [references/errors.md](references/errors.md) (`fastc guide errors`).
- Several agents at once: one agentvfs fork or git worktree per task,
  checkpoints and roll back instead of weakening, the shared proof cache,
  grite for claims and spec-change requests:
  [references/parallel-agents.md](references/parallel-agents.md).
