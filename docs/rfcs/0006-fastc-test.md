# RFC: `fastc test`, a test runner with one pass/fail convention

- Author(s): fastC maintainers
- Discussion: [#190](https://github.com/fastc-lang/fastC/issues/190)
- Status: draft (implemented for 1.5 on the `feat/fastc-test` branch for review)

## Summary

`fastc test` builds a program's tests into one executable and runs each test in its own process. A test is a function marked `@test`, a function inside a `test { }` block, or (new) a `test "name" { statements }` block. **A test returns `void`. It passes by returning, and fails by trapping:** a failed `@assert`, a violated contract, a runtime safety check, a crash or a non-zero exit. The runner has filters, a JSON report for agents, an MCP `test` tool, and fixed exit codes (0 passed, 1 a test failed, 2 the tests did not build).

```fastc
@requires((d != 0) && ((n != -2147483648) || (d != -1)))
fn div(n: i32, d: i32) -> i32 {
    return n / d;
}

test "divides evenly" {
    let q: i32 = div(12, 4);
    @assert(q == 3);
}

@test
fn rounds_toward_zero() -> void {
    let q: i32 = div(-7, 2);
    @assert(q == -3);
}

fn main() -> i32 {
    return 0;
}
```

```console
$ fastc test
running 2 test(s) (verification V2)
test divides evenly ... ok (2 ms)
test rounds_toward_zero ... ok (2 ms)

test result: ok. 2 passed; 0 failed; 0 filtered out
```

## Motivation

`@test` and `test { }` have parsed since 1.0, and since 1.4 their bodies are type-checked, but nothing has ever run them (#190). An agent that writes a test gets no signal that it holds, and a person reading one cannot tell whether it ever executed. The documentation also disagreed on what a passing test returns: one page used `-> i32` with "0 = pass", another `-> bool` with `return isqrt(9) == 3;`.

Contracts say what every call must satisfy; tests pin down specific behaviour (`div(-7, 2)` is `-3`, not `-4`) that a contract may not state. A practical correctness story needs both, with the same feedback loop as `fastc check` and `fastc prove`: one command, a stable JSON form, and an exit code a script can rely on.

## Design

### Discovery

A **test** is any of:

1. A free function marked `@test`, at the top level or in a module.
2. A function inside a top-level `test { ... }` block (unchanged since 1.0: every function in the block is a test).
3. **New:** a top-level `test "name" { statements }` block. The string is the test's name; the body is a block of statements, as a function body. It is a test function with no parameters returning `void`. `test` stays a contextual keyword: only `test {` and `test "..." {` at the top level start a block, so `test` is still usable as a name.

```text
test_block      ::= "test" "{" { fn_decl } "}"
                  | "test" STRING_LIT block                 (* since 1.5 *)
```

Every `@example(f(args) == value)` with values (RFC 0005, #180), including those an implementation inherits from its spec, is also a test, named `example: f(args) == value`: it calls `f(args)` and fails unless the result equals `value` (or a check inside `f` traps first). Tests in modules loaded with `mod name;` are found too. A test's **name** is its `test "..."` string, or its function's path (`geometry::unit_square`). Runtime-check messages name a `test "..."` block as `test "name"`. Names must be unique within a program.

### The pass/fail convention

A test **returns `void` and takes no parameters**. It passes when it returns. It fails when its process ends any other way:

- a failed `@assert(cond)`, which is how a test checks a result;
- a violated `@requires` / `@ensures` of anything it calls, or a failed refinement or invariant;
- a runtime safety check (overflow, bounds, division by zero, failed unwrap);
- a crash (a signal), or an explicit non-zero exit;
- running longer than the per-test time limit (`--timeout-ms`, default 60 s): reported as `timed_out`.

`fastc test` rejects, with a diagnostic and exit 2, a test that returns a value, takes parameters, is generic, is a method, is `main`, has a `@requires` (nothing but the runner calls a test, so nothing could establish one), or shares its name with another test. `@ensures`, `@verify`, `@panics` and the other annotations are allowed.

`bool`-returning tests were considered and rejected (see Alternatives). The documentation now uses `-> void` and `@assert` everywhere.

### Process isolation

The program is compiled once in **test mode**: tests are kept (a normal build removes them), the program's own `main` is removed, and a generated C `main` runs the test whose index is its only argument and returns 0. `fastc test` then starts the executable once per test, in parallel (`--jobs`, default the number of CPUs), with stdin closed and stdout/stderr captured. A trap aborts one process, so it fails one test and the others still run. Isolation costs one process start per test (about a millisecond), which is small next to compiling the C.

Inside a project the test program is written to `build/test/<entry>_test.c` and compiled with the project's include directories and libraries, after fetching its dependencies. A single file outside a project is built in a temporary directory that is removed afterwards. The C is compiled unoptimised with debug info (`-g -O0`), so a failing test can be run under a debugger: `build/test/main_test 3` runs test 3.

A test is an entry point, like `main`: it may call `caps::init()` to mint the capabilities it exercises. The capability lint continues to forbid that everywhere else.

### Command line

```text
fastc test [INPUT] [--filter TEXT]... [--exact] [--list]
           [--level V1|V2|V3] [--timeout-ms MS] [--jobs N]
           [--compiler CC] [--cflags FLAGS]
           [--prove-rlimit N] [--prove-timeout-ms MS]
           [--output-format text|json]
```

- `INPUT`: a `.fc` file or a project directory; by default the project around the current directory (`src/main.fc`, else `src/lib.fc`).
- `--filter TEXT`: run only tests whose name contains `TEXT`. Repeatable; a test runs if it matches any filter. `--exact` makes a filter match whole names only.
- `--list`: compile and list the tests, without building or running them.

Exit codes: **0** when every selected test passed (or none was selected), **1** when at least one failed or timed out, **2** when the tests could not be built (a compile or verification error, an invalid test, the C compiler failing, a bad `INPUT` or level). Command-line usage errors also exit 2, as for every command.

### JSON output

`--output-format json` prints one object on stdout (progress goes to stderr). Here the first test of the Summary example has been changed to `@assert(q == 4)`:

```json
{
  "status": "failed",
  "file": "src/main.fc",
  "level": "V2",
  "summary": { "total": 2, "selected": 2, "passed": 1, "failed": 1, "timed_out": 0, "filtered_out": 0 },
  "obligations": { "proven": 2, "runtime": 3 },
  "tests": [
    {
      "name": "divides evenly",
      "function": "__fc_test_0",
      "file": "src/main.fc",
      "line": 6,
      "outcome": "failed",
      "duration_ms": 2,
      "exit_code": null,
      "signal": 6,
      "message": "fastc: contract violated: PO-1c508c5d3a: @assert(q == 4) in test \"divides evenly\"",
      "stdout": "",
      "stderr": "fastc: contract violated: PO-1c508c5d3a: @assert(q == 4) in test \"divides evenly\"\n"
    }
  ]
}
```

The second test's entry is omitted. Key order is not significant. `status` is `passed`, `failed` or (with `--list`) `listed`; `outcome` is `passed`, `failed` or `timed_out`. `message` is the runtime's one-line `fastc: ...` reason when there is one, otherwise how the process ended. With `--list`, `tests` holds the selected tests' `name`, `function`, `file` and `line` only. A program that does not build prints the same `{"status": "error", "file", "diagnostics": [...]}` envelope as `fastc check --output-format json`, and exits 2. Captured output is limited to 64 KiB per stream.

### MCP

`fastc mcp` gains a `test` tool with arguments `path`, `filter` (array), `exact`, `list` and `level`, returning the JSON report. A failing run is returned with `isError: true`, so an agent cannot mistake it for success.

### `fastc check`, `explain` and the build

- `fastc check` and `fastc build` keep type-checking tests (as since 1.4) and now also run the policy passes (capabilities, `@panics(never)`, Power of 10) over them before removing them. They do not apply the runner's signature rules, so 1.4 programs with `-> bool` tests still build; `fastc test` reports them.
- `fastc explain` reports `"test_name"` (the `test "..."` string, or `null`) next to `"is_test"`.
- `fastc fmt` keeps `test "name" { }` blocks as written.

## Verification and soundness

`fastc test` builds at the same level as `fastc build`: `--level`, else `[verification] default` (V2 outside a project). The program outside the tests is held to that level exactly as a build is, so `fastc test --level V3` fails (exit 2) if a non-test obligation is unproven.

**A test's own obligations stay at V2 or below** unless the test says `@verify(V3)`. The checks inside a test, its `@assert`s and the call-site obligations of the calls it makes, are what running it exercises: at V2 a proven check is removed (it cannot fail), and an unproven one stays at runtime, so a wrong expectation fails the test when it runs rather than failing the build with a proof error. A test that should be proven statically says `@verify(V3)`.

`fastc test` refuses V0 (exit 2): at V0 `@assert` and contracts are not checked, so no test could fail.

Nothing here removes a runtime check that is not proven: test mode only keeps more code (the tests) and changes which `main` the C has. The discharge pipeline, entry checks and the V3 gate are the same code a build runs. A normal build still contains no test code.

## Fit with DIRECTION.md

- **Machine-readable before human-pretty:** the JSON report, fixed exit codes and the MCP tool are the primary interface; the text report renders the same data.
- **Cheap feedback:** one C compile per run; tests run in parallel; filters narrow the loop.
- **Honesty in claims:** a test that cannot fail (V0) is refused rather than reported as passing, and a run with no tests says so.
- **No ambient authority:** a test mints capabilities exactly as `main` does, visibly, with `caps::init()`.
- **Not a large language:** one new form (`test "name" { }`), whose body is an ordinary block.

## Compatibility

Additive, for 1.5. `test "name" { ... }` was a parse error before. `fastc test` is a new command and `test` a new MCP tool; `"test_name"` is a new field in `fastc explain`. Running the policy passes over test functions in `fastc check`/`build` can report a problem in a test that 1.4 accepted (for example a Power of 10 violation in a test body); since such tests never ran, this is treated as the bug fix #190 asks for. The runner's signature rules apply only to `fastc test`; 2.0 may make `fastc check` enforce them too.

## Cost

About 700 lines in the compiler (a test mode in the driver, a runner module, the CLI and MCP glue) plus tests and docs. No new dependencies. Compile time for builds is unchanged; test builds cost one extra C compile and one process per test.

## Alternatives

- **Tests return `bool` (`false` fails).** Rejected: a test that checks several things reports only "false", not which check failed, and contract violations and traps would still fail differently. `@assert` names the failing condition and its obligation ID, and trapping is how every other fastC check fails.
- **Tests return `i32`, 0 passes.** Same problem, and easy to get backwards.
- **Run every test in one process.** Faster to start, but the first trap ends the run and hides every later result; catching traps would need `setjmp`/`longjmp` or signal handlers in the runtime, which do not compose with C code under test.
- **`fastc compile --test` generating a runner, run by the user.** Leaves isolation, timeouts and reporting to every user; the annotations page promised this flag but it never existed.
- **Reject `@test` until a runner exists** (the other option in #190). Strictly less useful.

## Unresolved questions

- Should `fastc check` enforce the test signature rules (a 2.0 change)?
- Expected-failure tests (`@test(should_trap)`), for testing that a contract does fire.
- Per-test timeouts in source, and a `[test]` table in `fastc.toml` (default filters, jobs, timeout).
- Workspace roots: `fastc test` runs one package; iterating workspace members is a follow-up.
