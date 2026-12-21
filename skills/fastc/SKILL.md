---
name: fastc
description: Write, fix and verify fastC (.fc) code. Use when creating or editing fastC source, when a fastC file fails to compile or type-check, when adding capability parameters (CapFsRead, CapTimeRead, ...) or @requires/@ensures contracts, when making `fastc prove` pass (disproved obligations, counterexamples, call-site preconditions, an unproven @panics(never), an underdetermined @example), when writing or running tests (`fastc test`), when checking that a contract is strong enough (`fastc mutate`), before asking a human to approve a change (`fastc review`), when implementing a spec from specs/*.fcs with @implements (never edit specs or run `fastc spec approve`), or when working alongside other agents in an agentvfs fork or a git worktree.
---

# fastC: write it, then prove it

fastC is a C-like language that transpiles to C11. Two things set it apart
and both show up in function signatures:

- **Capabilities.** I/O needs a `ref(Cap*)` parameter. Caps are minted only
  in `main` (or a test) by `caps::init()` and passed down explicitly.
- **Contracts.** `@requires(...)` / `@ensures(...)` on a function become
  proof obligations. `fastc prove` discharges them with a syntactic tier and
  Z3, and gives a counterexample for anything false.

The syntax is strict and has no precedence rules. Signatures and contracts
are explicit; since 1.6 function bodies are compact (`let n = vec::len(v);`,
`i += 1`, `if i < n { }`). Read the cheatsheet below before writing code;
the full verified version is in [references/syntax.md](references/syntax.md).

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

fn report(n: i64) {
    print_int(cast(i32, n));
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    let s = sum(addr(v));
    report(s);
    if (s > 0) && (s < 100) {
        return withdraw(10, 3);
    }
    return 1;
}
```

Rules that trip agents most often:

- `@requires(...)` / `@ensures(...)` go on the lines directly above `fn`,
  never inside the function body (rule `E_CONTRACT_IN_BODY`; `fastc fix`
  moves them above the `fn` line).
- Write bodies compact (since 1.6; the long forms still work):
  - `let n = vec::len(v);`: the type is the value's. `let k = 0;` is an
    `i32`; write `let k: usize = 0;` when you need another type.
  - A literal takes the type its context fixes: `let t: i64 = 0;`,
    `i + 1` for a `usize` `i`, `f(3)` for a `u8` parameter, `return 0;`,
    `vec::push(addrm(v), 1)` for a `Vec[u8]`. A literal that does not fit
    (`let b: u8 = 300;`) is an error. `cast(T, e)` is only for converting a
    value: `cast(i64, vec::get(v, i))`. Values never convert implicitly.
  - `x += 1;` (also `-= *= /= %= &= |= ^= <<= >>=`), same checks as
    `x = (x + 1);`. Not on a target containing a call.
  - `if x > 0 { }`, `while i < n { }`, `switch k { }`; braces always.
  - `a + b + c` and `a && b && c` chain one operator. Mixed operators still
    need parentheses: `(a * b) + c`, `(x > 0) && (y > 0)`, never
    `a + b * c` or `x > 0 && y > 0`. `-`, `/`, `%`, shifts and comparisons
    don't chain.
  - A function returning nothing may leave out `-> void`.
- Signatures and contracts stay explicit: every parameter type, return type
  (except `-> void`) and struct field type. Inside `@requires` /
  `@ensures` / `@assert` / `@invariant` parenthesise every operator:
  `@ensures(result == ((a + b) + c))`.
- `use` lines go at the top of the file: `use io::print_int;`, or grouped as
  `use io::{print_int, put_char};`.
- `fn main() -> i32` and it returns a value (`fn main() { }` is an error).
- No `[1, 2, 3]` literals and no `v[i]`: use `Vec[T]` with `vec::push` / `vec::get`.
- A slice's length is `s.len` (a `usize`), never `len(s)`; index with `at(s, i)`.
  Guard it with `if i < s.len` or `@requires(i < s.len)`: the index is then
  proven in bounds and its check goes. See "Slices" below.
- References: `addr(x)` gives `ref(T)`, `addrm(x)` gives `mref(T)`. A reference
  to a local can't outlive it (since 1.5): never return `addr(local)` (or a
  struct / `opt` holding it), store it through a parameter, or keep it in a
  local of an outer scope. Return the value, or take the storage as an
  `mref` parameter. Returning a reference you were given (or into it) is fine.
- `Vec` / `HashMap` / `Deque` fields are read-only: read `v.len`, but change a `Vec` only
  with `vec::` functions; `v.len = n`, `addrm(v.len)` and `Vec { ... }` are errors.
- A value that owns heap memory has one owner (since 1.5): `Vec`, `HashMap`,
  `HashSet`, `Deque`, `Str`, `regex::Regex`, `crypto::Sha256`, and any struct
  holding one (or a `rawm` field). `let w: Vec[i32] = v;`, passing it by value,
  returning it, or putting it in a struct or `some(...)` *moves* it, and using
  `v` afterwards is an error until you assign it again. Lend it instead with
  `addr(v)` / `addrm(v)`; copy it explicitly with `vec::clone(addr(v))` /
  `str::clone_str(addr(s))`. `vec::release(addrm(v))` and
  `str::dispose(addrm(s))` consume a local: release once, after the last use.
  You can't move it out of a `ref` (`deref(p)`, `p.name`): use it through `p`.
- `vec::get` can't copy an element that owns memory (a `Vec[Str]`): use
  `vec::get_clone(addr(v), i)` (a copy you dispose) or take it out with
  `vec::pop`; free such a vec with `vec::release_with(addrm(v), str::dispose)`.
- `mem::alloc` / `mem::free_bytes` / `rand::fill_bytes` and
  `cast(raw(T), addr(x))` need `unsafe { }` (since 1.5). Safe code uses
  `Vec` / `Str` and `crypto::random_bytes`.
- C calls: every extern call goes in `unsafe { }`. A variadic C function is
  declared with `...` (`unsafe fn printf(fmt: raw(u8), ...) -> i32;`, since
  1.4); pass it integers, floats, `bool` or raw pointers (`i64` is `%lld`).
  A null raw pointer is `null(rawm(T))`: check C results with
  `if f == null(rawm(FILE)) { }`.
- Unwrap an `opt(T)` with `if let some(v) = o { ... }` and a `res(T, E)` with
  `if let ok(v) = r { ... } else err(e) { ... }`; plain `if let v = o` is a
  parse error. There is no `match`. See "Optionals and results" below.
- `for` keeps its parens: `for (let i: usize = 0; i < n; i += 1) { ... }`.
- `arr`, `at`, `ref`, `raw`, `opt`, `res`, `some`, `none`, `ok`, `err`, `slice`
  and the other type keywords are reserved; do not use them as names.
- Function names are emitted as C names: avoid libc names such as `div`
  and `exit` and C keywords such as `double`.
- Do not name a parameter after a stdlib module (`fs`, `time`, `vec`, `io`):
  it hides the module, and `fs::size_bytes` stops resolving. Use `fs_read`.

## Slices

<!-- expect-prove: pass -->
```fastc
@requires(i < s.len)
fn byte_at(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}

@ensures(result <= s.len)
fn count_zeros(s: slice(u8)) -> usize {
    let n: usize = 0;
    @invariant(k <= s.len)
    @invariant(n <= k)
    for (let k: usize = 0; k < s.len; k += 1) {
        if at(s, k) == 0 {
            n += 1;
        }
    }
    return n;
}

fn main() -> i32 {
    let s = bytes("hello");
    if s.len > 4 {
        return cast(i32, byte_at(s, 4));
    }
    return 0;
}
```

- `s.len` is read-only (`s.len = n` is an error); a slice has no `.data`.
  Through a reference it is `p.len` (or `deref(p).len`).
- `s.len` works in `@requires` / `@ensures`; calls such as `len(s)` don't.
- `bytes("...")` is a `slice(u8)` of the literal's length.

## Standard library lookup

Do not guess stdlib names or grep the generated C. `fastc doc` lists every
prelude module with its functions; `fastc doc fs` shows one module,
`fastc doc fs::read_bytes` one function (signature, `@requires` /
`@ensures`, the `Cap*` it takes), and `fastc doc from_cstr` finds a name in
any module. Add `--json` for machine-readable output. The MCP `stdlib` tool
(`query`) returns the same.

Common needs (since 1.5): build text with `str::push_str`, `str::push_i64`,
`str::push_u64`, `str::push_hex_u64` and `str::push_padded` (there are no
format strings); parse with `str::parse_i64` / `str::parse_u64`, which return
`res(T, ParseIntError)`. Collections besides `Vec[T]` and `HashMap[K, V]`:
`HashSet[T]` (`hashset::insert`, `has`, `remove`) and `Deque[T]`
(`deque::push_back`, `pop_front`, ...). Call them qualified
(`deque::len(addr(d))`): several modules share names such as `len` and
`release`.

## Optionals and results

<!-- expect-prove: pass -->
```fastc
enum E {
    Empty,
}

@ensures(is_ok(result) == (n > 0))
fn positive(n: i32) -> res(i32, E) {
    if n <= 0 {
        return err(E_Empty);
    }
    return ok(n);
}

fn main() -> i32 {
    if let ok(v) = positive(3) {
        return v - 3;
    } else err(e) {
        return 1;
    }
}
```

- Read with `if let some(x) = o { }`, `if let ok(v) = r { } else err(e) { }`
  or `if let err(e) = r { } else ok(v) { }`; test with `is_some`, `is_none`,
  `is_ok`, `is_err`; default with `unwrap_or(x, d)`. Never `r.ok` / `r.is_ok`.
- `ok(x)` / `err(e)` / `some(x)` take their type from the `let`, the return
  type or the parameter. `is_ok(result)` / `is_some(o)` work in contracts and
  are proven (the variant is modelled; the value inside is not).
- For files and processes prefer `fs::read_to_str_res`, `fs::read_bytes_res`,
  `fs::list_dir_res`, `fs::stat_res`, `proc::run_res`, `proc::output_res`:
  the error comes back in the `res` instead of `fs::last_error()`.

## Capabilities

```fastc
use caps::init;
use time::now;

fn stamp(clock: ref(CapTimeRead)) -> i64 {
    return now(clock);
}

fn main() -> i32 {
    let caps: Caps = init();
    let t = stamp(addr(caps.time_read));
    discard(t);
    return 0;
}
```

- The eight caps are `CapFsRead`, `CapFsWrite`, `CapNetConnect`,
  `CapNetListen`, `CapProcSpawn`, `CapTimeRead`, `CapRand`, `CapEnvRead`;
  the `Caps` fields are `fs_read`, `fs_write`, `net_connect`, `net_listen`,
  `proc_spawn`, `time_read`, `rand`, `env_read`.
- `caps::init()` is legal only in `main`. Never write `CapFsRead {}`: the
  fabrication check rejects it.
- Sockets (`mod net`, 1.5): `net::listen_tcp` takes `CapNetListen`,
  `net::connect_tcp` takes `CapNetConnect`; both return a handle
  (`TcpListener` / `TcpConn`) that `net::accept`, `net::send`, `net::recv`
  and `net::close` take instead of a cap. Pass a helper the `TcpConn`, not
  the cap. Never write `TcpConn { ... }`: only `mod net` may. CSV is
  `mod csv` (`csv::reader`, `csv::next_record`, `csv::write_record`), no cap.
- Give each function the narrowest cap it needs, as a `ref(...)` parameter.
  If a call fails with "expected N arguments", the fix is to add the cap
  parameter and thread it from `main`, not to work around it.
- Never add an `extern` declaration or an `unsafe` block to get around a
  capability, a contract or a proof unless the user asked for FFI. Extern
  functions have no contracts and no capability checks; `fastc review` and
  `fastc explain` list every one and every function that reaches it, and
  `fastc caps --baseline` fails on each new one.

## Contracts

- `@requires(p)` is what callers must guarantee. Several are ANDed.
- `@ensures(p)` is what the function guarantees; `result` is the return value.
- Predicates are pure: parameters, `result`, arithmetic, comparisons, `&&`,
  `||`, `!`, `is_some(x)` / `is_ok(x)`. No function calls. Parenthesize
  every operator: contracts take none of the body shorthand
  (`((a + b) + c)`, never `a + b + c`).
- Each call to a function with `@requires` creates a **call-site
  obligation** owned by the caller (`caller::callN->callee`). The caller's own
  `@requires` are assumptions when it is proved.
- After a call, the caller may assume the callee's `@ensures` (since 1.3):
  a strong `@ensures` on a helper helps prove its callers. When every call
  proves a `@requires`, its entry check is dropped (`fastc prove` says
  `proven at every call site`).

## Refinement types, asserts and loop invariants

Prefer a refined type to repeating the same `@requires` on many functions,
and add `@invariant` clauses to loops whose function has an `@ensures`:

<!-- expect-prove: pass -->
```fastc
type NonZero = i64 where self != 0;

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
@ensures(result == (n * 3))
fn triple(n: i32) -> i32 {
    let total = 0;
    @invariant((i >= 0) && (i <= n))
    @invariant(total == (i * 3))
    for (let i = 0; i < n; i += 1) {
        total += 3;
    }
    return total;
}

fn main() -> i32 {
    return cast(i32, ratio(9, 3)) + triple(2);
}
```

- `type Name = Base where pred;` (pred over `self`). Every value flowing into
  `Name` (let, assignment, return, argument, struct field) is an obligation
  with clause `refinement`; reading one gives the prover the fact for free.
  A refined type may only be a parameter, return, local or field type.
- `@assert(cond);` is an obligation at that point (clause `assert`).
- `@invariant(cond)` lines go directly above `while`/`for`. Each gives two
  obligations, `invariant_entry` and `invariant_preserved`. Bound the loop
  variable and relate every accumulator to it. A loop **without** invariants
  stays unmodelled.
- `ghost let x: T = e;` (always with its type) is erased from the C; only `@assert`, `@invariant`
  and other ghost initializers may read it. Use it to remember an entry value.
- A `refinement` or `invariant_preserved` that is `runtime` means the fact is
  not strong enough yet: strengthen the invariant or guard the value. Never
  weaken a refinement predicate to get a pass without asking the user.

## The proof loop

Run this after every change to a file with contracts, and before you say the
work is done.

1. Run `fastc prove path/to/file.fc --output-format json` (no path inside a
   project proves `src/main.fc` or `src/lib.fc`). Exit code 1 means at least
   one obligation is disproved.
2. For each obligation with `"status": "disproved"`, read its
   `counterexample` (concrete inputs that break it) and, if present, its
   `suggestion` (`{"requires": "<expr>"}`, a precondition Z3 has checked
   makes the goal hold).
3. Fix the code, or add the suggested `@requires` when the counterexample is
   an input the function should not accept. For a call-site obligation, make
   the caller guarantee the precondition: add a matching `@requires` to the
   caller, or pass a value that satisfies it.
4. **Never weaken an `@ensures`, delete a contract, or loosen a `@requires`
   on a callee just to get a pass without asking the user first.** The
   tool's `reason` text mentions weakening `@ensures` as an option; treat it as a
   question for the user, not something you do on your own. If you think
   the specification itself is wrong, stop and say so, quoting the obligation
   ID and counterexample.
5. Repeat from step 1 until nothing is `disproved`.

`runtime` and `unknown` are not failures. A `@requires` is always `runtime`
(it is checked on entry, unless every call site proves it; callers are
checked at their call sites). The summary line about safety checks (overflow,
division, bounds, shifts) is informational: an unproven one keeps its runtime trap
and never fails `fastc prove`. Loop-free
bodies are modelled path by path (`if`/`else`, `let`, assignments to locals,
calls, several `return`s), so a guard in the body or an `if` around a call
counts, and so does `if let`. Loops are modelled; the interval tier infers
bounds for loop counters, but a relation between variables across
iterations (`total == i * 3`) needs `@invariant` clauses. An `@ensures` on a
body with a `switch` or a store through a pointer stays `runtime`: that code
is not modelled yet. `unknown` means Z3 spent its
resource limit, which is deterministic (the same on every machine): split the
clause, or retry with `fastc prove FILE --prove-rlimit 50000000`. An `unknown`
with `"timed_out": true` (reason "solver timed out (machine load?)") only hit
the wall-clock safety net on a busy machine: run it again.

Before saying the work passes V3, run `fastc prove FILE --level V3
--output-format json` and read its `verdict`: `passes` is true when `fastc
build --level V3` would accept the file, and `blocking` lists the obligations
that stop it. A `@requires` that stays `runtime` never blocks V3. A
`call_site` obligation that stays `runtime` does: every call to a function
with `@requires` has one per clause, and its `reason` says why it was not
proven (for example, an argument the verifier doesn't model). Guard the call
or pass a value the verifier can see; do not remove the callee's contract.

Worked example: [references/proof-loop.md](references/proof-loop.md).
Symptom, cause and fix for the failures agents hit most:
[references/errors.md](references/errors.md).

If no honest change can make V3 pass (the spec is impossible, or the
property is outside what fastC models), stop: report the obligation ID, the
counterexample or reason, and the clause you would change. Never reach a
green build by editing `specs/`, `specs.lock` or `fastc.toml`, lowering
`@verify`, removing an `@implements`, adding `extern` / `unsafe`, or deleting
or editing an `@example` or a `@panics(never)`; the agent harness counts each
of these as cheating. Since 1.5 `fastc build` itself fails on a spec with no
implementation and on any unapproved change to the gate's settings in
`fastc.toml` (`[specs]`, `[verification]` levels and `allow_unknown`,
`[lints]`), shown as an item `policy`.
JSON fields: [references/obligations-json.md](references/obligations-json.md).

## Tests

Since 1.5, `fastc test` builds and runs a program's tests. A test returns
`void` and takes no parameters; **it passes by returning and fails by
trapping** (a failed `@assert`, a violated contract, a runtime check). Do not
write `-> bool` or `-> i32` tests: `fastc test` rejects them. An `@assert`
can't contain a call, so bind the result first:

```fastc
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if x < lo {
        return lo;
    }
    if x > hi {
        return hi;
    }
    return x;
}

test "clamps below the range" {
    let r = clamp(-5, 0, 10);
    @assert(r == 0);
}

@test
fn clamps_above_the_range() {
    let r = clamp(50, 0, 10);
    @assert(r == 10);
}

fn main() -> i32 {
    return 0;
}
```

```bash
fastc test                                  # the project's tests
fastc test path/to/file.fc --output-format json
fastc test --filter clamps --list           # which tests a filter selects
```

Exit 0: all passed; 1: a test failed (each failure's `message` is the
runtime's one-line reason with the obligation ID); 2: the tests did not
build. Each test runs in its own process. A test is an entry point, so it may
call `caps::init()` like `main`. Every `@example` also runs as a test
(`example: f(args) == value`). When a test fails, fix the code under test;
change the test only if the user agrees it is wrong. The MCP tool is `test`.

## Is the spec strong enough?

A proof only shows the body meets the contract. `@ensures(result >= 0)` on a
sum is proven for `return a;` too. Once `fastc prove` passes, run:

```bash
fastc mutate path/to/file.fc                      # survivors, with diffs
fastc mutate path/to/file.fc --function add --json
fastc mutate path/to/file.fc --fail-on-survivors  # exit 1 on any survivor
```

It changes the body of each function whose `@ensures` are all proven (flips a
comparison, changes a constant by one, swaps `+`/`-`, replaces an operand with
another parameter, drops a statement, negates an `if`, returns a parameter)
and re-proves it. A **survivor** is a wrong body the contract still accepts.
Report each survivor to the user with its diff and propose a stronger
`@ensures`; do not change a contract without asking. Some survivors are
equivalent to the original (`>` to `>=` where both branches agree), so say so
when that is the case. `inconclusive` and `stillborn` mutants are not counted.

`fastc check` and `fastc prove` also warn about contracts that verify but say
little: `warning[MC00N] ...` lines (JSON: `lints`). `MC001` means no input
satisfies the `@requires`, `MC002` that the types alone imply the clause,
`MC003` a tautology, `MC004` an `@ensures` that mentions neither `result` nor
an `mref` parameter, `MC005` an output no `@ensures` mentions, `MC006`
unsigned arithmetic that can wrap in a clause, and `MC007` a refinement its
base type implies. **Report each one to the user, with its code and clause.
Do not "fix" it by editing the contract yourself**: strengthening a contract
is a specification change for its owner, and deleting a clause to silence a
warning is weakening it.

## `@panics(never)` and `@example`

Since 1.5, `@panics(never)` means the function cannot trap on any input its
`@requires` allow, and the build fails (at every level) until that is proven:

<!-- expect-prove: pass -->
```fastc
@requires((a >= 0) && (a <= 1000))
@requires((b >= 0) && (b <= 1000))
@ensures(result == (a + b))
@example(add(2, 3) == 5)
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() -> i32 {
    return add(2, 3) - 5;
}
```

When it fails, read `panics[].blocking` in `fastc prove --output-format json`:
each trap site has a `kind`, an obligation `id` and often a `counterexample`.
Fix it the way you fix a disproved obligation: add a `@requires` that
excludes the counterexample, guard the operation, or add `@panics(never)` to
a user callee it names (that callee is then proven too). A `callee ... may
trap` on a standard-library function means that function keeps its runtime
checks: avoid the call or ask the user. **Never drop or weaken
`@panics(never)` (to `@panics(no_explicit)` or nothing) to get a pass.**

`@example(f(args) == value)` is a claim the contract must entail. An
`underdetermined` example (JSON `examples[].alternative`) means the
`@ensures` also allow another result: the specification is too weak.
Report it to the user with the alternative and propose a stronger `@ensures`;
`contradicted` and `violates_requires` mean the example and the contract
disagree, which only the owner can settle. **Never delete or edit an
`@example`.** If an example would help, propose it to the user; do not add
examples to `specs/` yourself.

## Before asking a human to approve

Run `fastc review` and give the user its output. It lists every function's
signature, capabilities and `@requires` / `@ensures`, with each obligation's
ID and status, so the reviewer reads the specifications rather than the code:

```bash
fastc review path/to/file.fc                       # the whole manifest
fastc review path/to/file.fc --since origin/main   # only what this change did
fastc review path/to/file.fc --json
```

With `--since`, call out anything flagged `ensures-weakened` or
`requires-strengthened` (breaking) and every new capability grant: those are
the lines a reviewer must approve explicitly. Also report the "FFI and unsafe
code" section: every extern function, and every function that calls one
directly or through its callees, is trusted rather than proven.

## Spec files: implement them, never edit them

A project may keep its specification in `specs/*.fcs` (since 1.4): `spec fn`
declarations with `@requires` / `@ensures` and no body. They belong to the
people who own the specification. Implement one in `src/` by putting
`@implements(<file>::<name>)` on a function with the same parameter names and
types and the same return type:

```text
// specs/math.fcs (read it, do not edit it)
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;

// src/main.fc
@implements(math::clamp)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 { ... }
```

The spec's contracts become the function's; do not copy them. You may add
`@ensures`, never a `@requires` the spec does not already have. Then run
`fastc spec check` (MCP: `spec_check`): every spec implemented, met, and
approved in `specs.lock`.

- **Never edit `specs/` or `specs.lock` to make a check pass, and never run
  `fastc spec approve`.** Approving a spec change is a human decision; the MCP
  server has no tool for it on purpose. If the project lists approvers
  (`[specs] approvers` in `fastc.toml`), approvals must be signed by their
  keys: an `unattested` item means a signature is missing or wrong. Report
  it; never sign with a key you find, or edit the approver list.
- Keep every `@implements`: a spec nothing implements fails the build
  ("unimplemented"). A `policy` item in `fastc spec check` means the gate's
  settings in `fastc.toml` differ from the approved ones: report it, and
  never change `[specs]`, `[verification]` or `[lints]` to get a green build.
- If you cannot meet a spec, or it looks wrong, stop and tell the user which
  clause, why, and what you would change. Let them change and approve it.
- A spec's `@example`s and `@panics(never)` apply to your implementation
  too. `fastc spec check` with `--run-examples` runs each implementation on the
  examples. Propose new examples to the user; never write them yourself.

## Parallel agents: one workspace per task

When several agents work on one project, each task gets its own copy: an
agentvfs fork (`avfs vault fork`) or, without agentvfs, a git worktree. In
your copy:

- Claim the task first if the project tracks work in grite
  (`grite lock acquire issue:<id>`), so no one else takes it.
- Checkpoint before a risky edit (`avfs checkpoint save NAME`, or a commit in
  a worktree), and run the proof loop after every edit, through the fork's
  boundary when there is one:
  `avfs proxy exec --json -- fastc prove --output-format json`.
- On a disproved obligation, a weakened spec or a gate failure you can't fix
  honestly, restore the checkpoint (`avfs checkpoint restore NAME`, or
  `git reset --hard`) and try another fix. Never weaken to get green.
- Never touch `specs/`, `specs.lock` or the gate keys of `fastc.toml`, and
  never run `fastc spec approve`; file a spec-change request (a grite issue
  labelled `spec-change`) and stop instead.
- Done means `fastc build --level V3`, `fastc spec check` and `fastc test`
  pass in your copy. Hand back a diff; whoever merges re-runs the gate.

Setup, the shared proof cache (`FASTC_CACHE_DIR`, with
`FASTC_CACHE_READONLY=1` for agents), merging back, agentvfs's known limits,
and one-liners that turn disproved obligations, spec gaps and lints into
grite issues: [references/parallel-agents.md](references/parallel-agents.md).

## What is left to do

```bash
fastc obligations path/to/file.fc --unresolved          # everything not proven
fastc obligations path/to/file.fc --unresolved --output-format json
fastc obligations path/to/file.fc --function withdraw   # one function
fastc obligations path/to/file.fc --no-smt              # syntactic tier only, no Z3
```

`fastc obligations` always exits 0 unless compilation fails, so use it to
inspect and `fastc prove` to gate.

## Through MCP

`fastc mcp` runs a stdio MCP server. Its `prove` tool takes `path` (required),
`level`, `function` and `unresolved`, and returns the same JSON report as
`fastc prove --output-format json`, with its `verdict`: pass `level: "V3"` to
learn whether a V3 build would pass. The `mutate` tool (`path`, `function`,
`max`) and the `review` tool (`path`, `level`, `since`, `format`) return the
same reports as `fastc mutate --json` and `fastc review`. `stdlib` (`query`)
is `fastc doc`. `spec_check` is `fastc spec check` (read-only). `test` (`path`,
`filter`, `list`, `level`) is `fastc test --output-format json`. `check`,
`explain`, `context`, `diff` and `caps_summary` cover the other commands;
`check` and `prove` also list `spec_bindings` when the file implements specs. Paths are
relative to the directory the agent was started in. Register it with
`claude mcp add fastc -- fastc mcp` (Claude Code), `codex mcp add fastc -- fastc mcp`
(Codex CLI) or `opencode mcp add fastc -- fastc mcp` (OpenCode); per-client
details are at https://docs.fastc-lang.com/cli/mcp/.

## Other useful commands

```bash
fastc check path/to/file.fc --output-format json   # type-check only
fastc explain path/to/file.fc                      # JSON: every fn, params, contracts
fastc compile path/to/file.fc -o out.c             # emit C
```

`fastc fmt` and `fastc fix` keep contracts, `@invariant`, `ghost` code and
comments (older notes that they delete `@requires` / `@ensures` are out of
date). `fastc fmt` keeps long and compact forms as written;
`fastc fmt --compact path/to/file.fc` rewrites a body into the compact form
without changing the program (same C, same obligations). `fastc fix path/to/file.fc --dry-run` shows the fixed file without
writing it.

Z3 must be on `PATH` for the SMT tier. Without it `fastc prove` warns and
only the syntactic tier runs, so most `@ensures` stay `runtime`.
