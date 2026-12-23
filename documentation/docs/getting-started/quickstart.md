# Quick Start

Create, run, check and prove your first fastC project. You need `fastc` and a C compiler ([Installation](installation.md)); Z3 is optional and only used by `fastc prove`.

## Create a project

On GitHub, you can use [fastc-lang/fastc-template](https://github.com/fastc-lang/fastc-template)
to start a repository. To follow this walkthrough locally, create a project with `fastc new` instead.

```bash
fastc new hello_world
cd hello_world
```

This creates:

```
hello_world/
├── fastc.toml      # Project manifest
├── AGENTS.md       # Notes for AI coding agents working in this project
├── README.md
├── Makefile        # Optional: the same build through make
├── .gitignore
└── src/
    └── main.fc     # Entry point
```

`src/main.fc`:

```fastc
// hello_world - A FastC application

use io::println;

fn main() -> i32 {
    println(cstr("Hello from hello_world!"));
    return 0;
}
```

## Build and run

```bash
fastc run
```

```
No dependencies to fetch.
Compiling: /path/to/hello_world/src/main.fc
  Wrote: build/main.c
  Wrote: build/main.h
FastC compilation complete.
Compiling C code with cc...
  cc build/main.c -o build/main -g -O0 -ffp-contract=off -lm
  Wrote: build/main
C compilation complete.
Running: build/main
---
Hello from hello_world!
---
```

`fastc run` exits with the program's exit code, so it works in scripts. `fastc build` only produces the C in `build/`; `fastc build --cc` also compiles it to `build/main`.

## Add some code

Replace `src/main.fc` with:

```fastc
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() -> i32 {
    let x: i32 = 10;
    let y: i32 = 20;
    let sum: i32 = add(x, y);
    return sum;
}
```

```bash
fastc run
```

The program prints nothing and `fastc run` reports `Program exited with code: 30`.

A few rules that differ from C:

- Every `let` has a type, and there is no `mut`: any binding can be reassigned.
- Operators do not have precedence: `a + b + c` is an error, write `(a + b) + c`. `fastc fix` adds the parentheses for you.
- Numbers are never converted implicitly: `cast(i64, x)`.
- A string literal is not a value on its own: `cstr("text")` is a C string.

## Type-check only

```bash
fastc check src/main.fc
```

prints `No errors found.` Add `--output-format json` for machine-readable diagnostics.

## Contracts

Functions can state what they require and what they guarantee. Make a module `src/account.fc`:

<!-- doc-test: file "src/account.fc" -->
```fastc
@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
pub fn withdraw(balance: i64, amount: i64) -> i64 {
    return (balance - amount);
}
```

and use it from `src/main.fc`:

<!-- doc-test: project -->
```fastc
mod account;

fn main() -> i32 {
    let left: i64 = account::withdraw(cast(i64, 100), cast(i64, 30));
    return cast(i32, left);
}
```

`fastc run` builds and runs it. A clause that is not proven at compile time is checked at runtime; with `cast(i64, 130)` instead of `30` the postcondition fails and the program stops with a message that names the obligation:

```
fastc: contract violated: PO-ee7497a65d: @ensures(result >= 0) in account::withdraw
---
Program terminated by signal 6 (SIGABRT: a runtime check or contract failed; see the message above)
```

and `fastc run` exits with code 134. `PO-ee7497a65d` is the clause's stable obligation ID.

`fastc prove` (with Z3 on `PATH`) checks every clause before the program runs, with the same IDs. It shows a counterexample for the postcondition, because `amount` can be larger than `balance`:

```
$ fastc prove
PO-36ad9aab38  account::withdraw            requires  balance >= 0                     runtime check
PO-b33cdbd215  account::withdraw            requires  amount >= 0                      runtime check
PO-ee7497a65d  account::withdraw            ensures   result >= 0                      DISPROVED: amount=1 balance=0 result=-1  (suggest @requires(amount <= balance))
3 obligations: 0 proven (0 syntactic, 0 interval, 0 smt), 2 runtime, 0 unknown, 1 disproved
1 safety checks (overflow, division, bounds): 1 removed as proven, 0 kept
```

The `fastc prove` exit code is 1 because an obligation is disproved.

Add `@requires(amount <= balance)` to `withdraw` and run `fastc prove` again: the postcondition is now `proven (smt)`: `result >= 0` holds on every return for any arguments that meet the `@requires`, so callers may rely on it, and its runtime check is removed from the generated C. The `@requires` clauses are still checked on entry. What each kind of proof establishes, and what none does, is in [What proofs guarantee](../language/what-proofs-guarantee.md). `fastc obligations --unresolved` lists only what still needs work, and `--hide-entry-checks` (since 1.3) also leaves out the `@requires` clauses checked on function entry (their callers' call-site obligations stay listed). See [prove](../cli/prove.md) and [Contracts](../language/contracts.md).

## View the generated C

```bash
fastc compile src/main.fc -o main.c
```

`main.c` is plain C11. It contains your code and the prelude (standard library) functions it uses; your functions keep their names, with `#line` directives pointing back to the `.fc` source (and `<prelude>` for prelude code):

```c
int32_t add(int32_t a, int32_t b) {
#line 2 "src/main.fc"
    int32_t __tmp16;
    if (__builtin_add_overflow(a, b, (&__tmp16))) {
        fc_trap();
    }
    return __tmp16;
}
```

Signed arithmetic is overflow-checked. `fastc compile` also writes `fastc_runtime.h` next to `main.c`, so `cc main.c -o main` works directly.

## Project configuration

```toml
[package]
name = "hello_world"
version = "0.1.0"
type = "binary"

[build]
# include_dirs = ["include"]
# link_libs = []

[dependencies]
```

Since 1.4, `fastc build --cc` and `fastc run` pass each
`link_libs` entry (a plain library name, such as `"sqlite3"`) to the C
compiler as `-l<name>`, and each `include_dirs` entry as `-I <dir>`
(relative to the project directory), for the project and for every
dependency.

## Release builds and other compilers

```bash
fastc run --release            # -O2, no debug info
fastc run --compiler clang     # a different C compiler
fastc run --cflags "-Wall"     # extra C flags
```

## What's next?

- Learn the [type system](../language/types.md) and [capabilities](../language/capabilities.md)
- Write [contracts](../language/contracts.md)
- Connect a coding agent with the [MCP server](../cli/mcp.md)
- Set up your [editor](editor-setup.md)
