# Quick start

Build a small fastC 1.6 project, test a boundary case and prove that a subtraction
cannot overflow. [Install fastC](installation.md) and a C compiler first.
Put Z3 on your `PATH` for the V3 step. The terminal excerpts below are trimmed.

## Create a project

```bash
fastc new hello_world
cd hello_world
```

```text
hello_world/
├── fastc.toml
├── src/
│   └── main.fc
├── Makefile
├── README.md
├── .gitignore
├── AGENTS.md
├── CLAUDE.md
├── .claude/skills/fastc/
└── .agents/skills/fastc/
```

The manifest is `fastc.toml`. The two skill directories contain the same
[agent guidance](../cli/agents.md). Open `src/main.fc` to see the entry point.

<!-- doc-test: run-stdout -->
```fastc
// hello_world - A FastC application

use io::println;

fn main() -> i32 {
    println(cstr("Hello from hello_world!"));
    return 0;
}
```

The program writes this greeting to standard output.

```text
Hello from hello_world!
```

## Check an edit and verify the project

Use `fastc check` for quick feedback on types. Run `fastc verify` to also
prove contracts, build the program, run tests and run `main`.

```text
$ fastc check
No errors found.
$ fastc verify
check: ok
prove: 0 proven, 0 runtime, 0 unknown, 0 disproved; V2 passes
build: ok
test: no tests
run: exit 0
  stdout:
    Hello from hello_world!
verify: ok
```

Keep `return 0;` for success. A nonzero return from `main` makes verification
fail. Print the answer you want to see. Arguments after `--` go to `main`
only: `fastc verify -- --input data.txt` (as with `fastc run -- ...`).

To start from a program that already passes V3, pick a template:
`fastc new parser_demo --template parser` (also `out-param` and
`state-machine`; `fastc new --print --template parser` only prints it).
Each template comes with tests, and `fastc verify --level V3` passes as
written. See [Project Management](../cli/project.md).

## Add a contract and a test

Replace `src/main.fc` with this program. The caller must supply a positive
integer. In exchange, `previous` promises a nonnegative result.

<!-- doc-test: level "V3" tests run-stdout -->
```fastc
use io::print_int;

@requires(n > 0)
@ensures(result >= 0)
fn previous(n: i32) -> i32 {
    return n - 1;
}

fn main() -> i32 {
    print_int(previous(8));
    return 0;
}

test "smallest input" {
    let got = previous(1);
    @assert(got == 0);
}
```

The program prints the predecessor of 8.

```text
7
```

The compiler infers the type of `got`. In a function body you can chain
an associative operator such as `a + b + c`. When mixing operators, write
the grouping explicitly, as in `a + (b * c)`. Subtraction does not chain.
Inside contracts, parenthesise each operation. See [Expressions](../language/expressions.md).

Format the file, check it and run just the tests. The test exercises the
smallest input allowed by `@requires`. Without a file, `fastc fmt`,
`fastc fmt --check` and `fastc fix` work on every `.fc` file under `src/`.

```text
$ fastc fmt src/main.fc
Formatted src/main.fc.
$ fastc fmt --check
File is already formatted.
$ fastc check
No errors found.
$ fastc test
running 1 test(s) (verification V2)
test smallest input ... ok (2 ms)

test result: ok. 1 passed; 0 failed; 0 filtered out
```

## Read the proof

Run `fastc prove` to see each obligation. Here are the three rows with
the IDs omitted and spacing shortened, and the summary line.

```text
previous              requires   n > 0        proven at every call site (entry check removed)
previous              ensures    result >= 0  proven (interval)
main::call0->previous call_site  8 > 0        proven (syntactic)
3 obligations: 2 proven (1 syntactic, 1 interval, 0 smt), 1 proven at call sites, 0 runtime, 0 unknown, 0 disproved
```

The `call_site` row shows that `main` satisfies the precondition. In
`previous`, the verifier can use `n > 0` to prove both that subtracting one
fits in `i32` and that the result is nonnegative for **every** allowed input.

The entry check can be removed when all callers are known. A separate
`fastc build` emits a header for external C callers, so it keeps that check.
The development build also writes [translation units](../cli/build-run.md#translation-units-and-the-object-cache)
so unchanged code can be reused.

```text
$ fastc build
  Contracts: 2 proven, 1 runtime, 0 unknown, 0 disproved
  Wrote: build/main.c
  Wrote: build/main.units (3 units)
  Wrote: build/main.h
FastC compilation complete.
```

## Require proofs at V3

At V3, unproven postconditions, call-site obligations and safety checks
fail the default policy. The precondition is not counted as runtime: its
only call site proved it, so this run removes the entry check.

```text
$ fastc verify --level V3
check: ok
prove: 2 proven, 0 runtime, 0 unknown, 0 disproved; V3 passes
build: ok (V3)
test: 1 passed, 0 failed
run: exit 0
  stdout:
    7
verify: ok
```

When a proof fails, read the first item `fastc verify` lists: a
counterexample, or for a safety check its location, the solver's values
and a `help:` line. Use `fastc guide` for the edit loop and
`fastc guide loop` for help with proofs. Preview clauses the compiler can
prove with `fastc fix --v3`. This example already passes.

```text
$ fastc fix --v3 src/main.fc
src/main.fc: would add 0 proven clause group(s); obligations blocking V3: 0 -> 0
```

Review suggestions before adding `--write`, especially any new restrictions
on callers. Then run `fastc verify --level V3` again. For a worked repair,
see [Getting to V3](../guides/getting-to-v3.md).

## Add a dependency

`fastc add` shows the capabilities a package uses, then writes it to
`fastc.toml` and `fastc.lock` with a commit and content hash. Standard
packages live in `fastc-lang/fastc-core`.

```bash
fastc add json
```

Since 1.6 a Git dependency needs a pin. A branch or tag written by hand in
`fastc.toml` fails the build until [`fastc lock`](../cli/lock.md) records
its commit:

```text
$ fastc build
Error:   × fetch error: dependency 'json_lib' has no valid Git pin in fastc.toml or
  │ fastc.lock. Run `fastc lock` to record pins or use `fastc add` to add a
  │ pinned dependency.
```

A dependency can't take the name of a standard module (`json`, `vec`,
`io`, ...): `fastc add` refuses it and suggests `--name my_json`.

## Next steps

- `fastc stack src/main.fc` reports a static stack bound in bytes for each
  function, or why there is none (a call into the C library, recursion),
  and `@stack(<= N)` makes a bound part of the build. See
  [Stack](../cli/stack.md).
- `fastc new my_project --specs` adds a spec file, its implementation and
  `specs.lock`; `fastc plan` then lists one work order per approved spec
  function. See [Plan](../cli/plan.md).
- Agents get the same loop over MCP: the `verify` and `guide` tools return
  what `fastc verify --output-format json` and `fastc guide` print. See
  [MCP server](../cli/mcp.md).
