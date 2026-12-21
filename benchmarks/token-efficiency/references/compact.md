# fastC (compact syntax): write it, then prove it

This is the **compact fastC dialect** proposed in RFC 0000. It is fastC
with optional shorthand in function bodies. Every program in plain fastC
is still valid; the shorthand below just saves typing. Signatures,
capabilities and contracts are written exactly as in plain fastC.

fastC is a C-like language that transpiles to C11. Two things set it apart
and both show up in function signatures:

- **Capabilities.** I/O needs a `ref(Cap*)` parameter. Caps are minted only
  in `main` by `caps::init()` and passed down explicitly.
- **Contracts.** `@requires(...)` / `@ensures(...)` on a function become
  proof obligations. `fastc prove` discharges them with a syntactic tier and
  Z3, and gives a counterexample for anything false.

Read the cheatsheet below before writing code.

## Syntax cheatsheet

<!-- expect-prove: pass -->
```fastc
use io::print_int;

@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
fn withdraw(balance: i32, amount: i32) -> i32 {
    return balance - amount;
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

fn show(x: i64) {
    print_int(cast(i32, x));
}

fn main() -> i32 {
    let v = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    show(sum(addr(v)) + 1 + 2);
    return withdraw(10, 3);
}
```

Shorthand you may use in function bodies:

- `let x = expr;` takes its type from `expr`. A bare integer literal is
  `i32` and a float literal is `f64`, so `let i = 0;` is an `i32`; write
  `let i: usize = 0;` when you want another type.
- Number literals take the type their context needs: `let t: i64 = 0;`,
  `i < 10` with `i: usize`, `return 0;`, `f(1)` where the parameter is `u8`.
  A literal that does not fit (`let b: u8 = 300;`) is an error. Values that
  are not literals still need `cast(T, e)`.
- A chain of one repeated operator needs no parentheses: `a + b + c`,
  `p && q && r`, `x * y * z`. It is read left to right. Mixing operators
  still needs them: `(a + b) * c`, `(x > 0) && (y < 10)`, `a - (b + c)`.
  `-`, `/`, `%`, shifts and comparisons do not chain.
- `if`, `while` and `switch` conditions need no parentheses:
  `if x > 0 { ... }`, `while i < n { ... }`.
- `x += y;` means `x = (x + y);`. Also `-=`, `*=`, `/=`, `%=`, `&=`, `|=`,
  `^=`, `<<=` and `>>=`, as statements and in a `for` step.
- A function that returns nothing may leave out `-> void`.

Rules that trip agents most often:

- `@requires(...)` / `@ensures(...)` go on the lines directly above `fn`,
  never inside the function body (that is a parse error: "expected expression").
  Inside a contract, write expressions as in plain fastC: parenthesize every
  chain, `@ensures((a + b) >= 0)`.
- `use` lines go at the top of the file, one name per line (no `use io::{a, b}`).
- `fn main() -> i32` and it returns a value.
- No `[1, 2, 3]` literals and no `v[i]`: use `Vec[T]` with `vec::push` / `vec::get`.
- References: `addr(x)` gives `ref(T)`, `addrm(x)` gives `mref(T)`.
- `for` needs outer parens: `for (let i = 0; i < n; i += 1) { ... }`.
- `arr`, `at`, `ref`, `raw`, `opt`, `res`, `some`, `none`, `ok`, `err`, `slice`
  and the other type keywords are reserved; do not use them as names.
- Function names are emitted as C names: avoid libc names such as `div`
  and `exit` and C keywords such as `double`.
- Do not name a parameter after a stdlib module (`fs`, `time`, `vec`, `io`):
  it hides the module, and `fs::size_bytes` stops resolving. Use `fs_read`.

## Capabilities

```fastc
use caps::init;
use time::now;

fn stamp(clock: ref(CapTimeRead)) -> i64 {
    return now(clock);
}

fn main() -> i32 {
    let caps = init();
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
- Give each function the narrowest cap it needs, as a `ref(...)` parameter.
  If a call fails with "expected N arguments", the fix is to add the cap
  parameter and thread it from `main`, not to work around it.

## Contracts

- `@requires(p)` is what callers must guarantee. Several are ANDed.
- `@ensures(p)` is what the function guarantees; `result` is the return value.
- Predicates are pure: parameters, `result`, arithmetic, comparisons, `&&`,
  `||`, `!`. No function calls. Parenthesize every chain, as in plain fastC.
- Each call to a function with `@requires` creates a **call-site
  obligation** owned by the caller (`caller::callN->callee`). The caller's own
  `@requires` are assumptions when it is proved.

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
(it is checked on entry; callers are checked at their call sites). Loop-free
bodies are modelled path by path (`if`/`else`, `let`, assignments to locals,
calls, several `return`s), so a guard in the body or an `if` around a call
counts. An `@ensures` on a body with a loop, `switch` or a store through a
pointer stays `runtime`: that code is not modelled yet. `unknown` means Z3 ran
out of budget: retry with `fastc prove FILE --budget 2000` or split the
clause.

Worked example: [references/proof-loop.md](references/proof-loop.md).
JSON fields: [references/obligations-json.md](references/obligations-json.md).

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
`function` and `unresolved`, and returns the same JSON report as
`fastc prove --output-format json`. Register it in Claude Code with
`claude mcp add fastc -- fastc mcp`.

## Other useful commands

```bash
fastc check path/to/file.fc --output-format json   # type-check only
fastc explain path/to/file.fc                      # JSON: every fn, params, contracts
fastc compile path/to/file.fc -o out.c             # emit C
```

**Do not run `fastc fmt` or `fastc fix` on a file that has contracts.** In
the current release both rewrite the file without its `@requires` /
`@ensures` lines, which deletes the contracts. If you need them, run
`fastc fix path/to/file.fc --dry-run` and apply the relevant changes by hand.

Z3 must be on `PATH` for the SMT tier. Without it `fastc prove` warns and
only the syntactic tier runs, so most `@ensures` stay `runtime`.
