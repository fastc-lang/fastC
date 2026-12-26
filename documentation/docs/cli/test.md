# fastc test

*Since 1.5.* Build a program's tests and run each one in its own process. Design: [RFC 0006](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0006-fastc-test.md).

```
fastc test [INPUT] [--exhaustive] [--filter TEXT]... [--exact] [--list] [--level LEVEL]
           [--ignore-claims] [--timeout-ms MS] [--jobs N] [--compiler CC] [--cflags FLAGS]
           [--prove-rlimit N] [--prove-timeout-ms MS] [--output-format text|json]
```

`INPUT` is a `.fc` file or a project directory. Without it, `fastc test` uses the project around the current directory (`src/main.fc`, else `src/lib.fc`), and every module it loads.

## Reproducing a suspected trap

Use `fastc test --ignore-claims` to run a regression test while an
`@panics(never)` claim is unproven. The runner lists each affected function
and its blocking sites (`unproven_claims` in JSON). Runtime checks stay
active. A passing test only covers the inputs you exercised. Run again
without the flag to check the claim. This option leaves V3 obligations,
other verification gates and ordinary builds unchanged.

## Writing tests

A test is any of:

- a `test "name" { ... }` block at the top level (since 1.5): a block of statements with a name;
- a function marked `@test`;
- a function inside a top-level `test { ... }` block.

**An ordinary test returns `void` and takes no parameters. It passes when it returns, and fails when it traps**: a failed `@assert`, a violated `@requires` / `@ensures` of a function it calls, a runtime safety check (overflow, bounds, division by zero, a failed unwrap), a crash or a non-zero exit. Check results with [`@assert`](../language/refinements.md#assert). A contract or `@assert` can't contain a function call, so bind the result first. For simple calls, `fastc fix` can insert the binding for you.

`div`'s precondition excludes the two divisions that trap: by zero, and `-2147483648 / -1` (the quotient doesn't fit an `i32`).

<!-- doc-test: tests -->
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

test {
    fn negative_divisor() -> void {
        let q: i32 = div(12, -4);
        @assert(q == -3);
    }
}

fn main() -> i32 {
    return 0;
}
```

```console
$ fastc test
running 3 test(s) (verification V2)
test divides evenly ... ok (2 ms)
test rounds_toward_zero ... ok (2 ms)
test negative_divisor ... ok (2 ms)

test result: ok. 3 passed; 0 failed; 0 filtered out
```

A test's name is its `test "..."` string, or its function's path (`geometry::unit_square` for a test in `src/geometry.fc`). Names must be unique.

Every [`@example`](../language/contracts.md) with values is a test too, named `example: <the example>` (`example: inc(41) == 42`): it calls the function with the example's arguments and fails unless it returns the expected value. An implementation's examples include those it inherits from its spec through `@implements`, so `fastc test` runs what `fastc spec check --run-examples` runs, with the same per-test isolation and report.

`fastc test` rejects, with a diagnostic, a test that returns a value, takes parameters, is generic, is a method or is `main`, or has a `@requires` (only the runner calls a test, so nothing could establish one). `fastc check` and `fastc build` type-check tests and then leave them out of the program; they do not apply these rules, so programs written for 1.4 keep building.

A test is an entry point, like `main`, so it may call `caps::init()` to get the capabilities it exercises:

<!-- doc-test: tests -->
```fastc
use io::println;

test "prints a greeting" {
    let caps: Caps = caps::init();
    discard(caps);
    println(cstr("hello from a test"));
}

fn main() -> i32 {
    return 0;
}
```

## Exhaustive tests

*Since 1.6.* Run `fastc test --exhaustive` to include named blocks with bounded inputs. For example, the following block checks 12 pairs, including negative dividends.

```fastc
test "remainder"(x in -2..2, d in 1..4) {
    let r: i32 = x % d;
    @assert((r > -d) && (r < d));
}
```

Each range includes its lower bound and excludes its upper bound. Use up to 16 distinct names and decimal `i32` literal bounds. Empty ranges and products above 65,536 combinations per block are errors.

The last parameter varies fastest. Each call starts with fresh locals. A return moves to the next tuple. A trap or timeout fails the block and stops its enumeration. Each block shares one process and one timeout and appears once in the report. Ordinary tests still run. Without the flag, domain blocks count as filtered out, including under `--list`.

## How tests run

`fastc test` compiles the program once in test mode: the tests are kept, the program's `main` is replaced by a runner, and the C is compiled without optimisation and with debug information. In a project the test program is `build/test/main_test` (`build/test/lib_test` for a library), so a failing test can be run on its own or under a debugger: `build/test/main_test N` runs test `N` (its position in `--list`, counting from 0). A file outside a project is built in a temporary directory that is removed afterwards.

Each test then runs in its own process, several at a time (`--jobs`), with stdin closed and its stdout and stderr captured. A trap ends one process, so it fails that test and the others still run. A test that runs longer than `--timeout-ms` is killed and reported as timed out.

## Options

| Option | Description |
|---|---|
| `--exhaustive` | Include tests with bounded inputs |
| `--filter TEXT` | Run only tests whose name contains `TEXT`. Repeat it to run tests matching any of several |
| `--exact` | A filter must match the whole name |
| `--list` | Compile and list the tests (name, file and line) without building or running them |
| `--level LEVEL` | Verification level, as for `fastc build` (default: the project's `[verification] default`, V2 outside a project). V0 is refused: it checks no assertion, so no test could fail |
| `--timeout-ms MS` | Wall-clock limit per test. Default 60000 |
| `--jobs N` | Tests run at the same time. Default: the number of CPUs |
| `--compiler CC`, `--cflags FLAGS` | The C compiler (default `cc`) and extra flags |
| `--prove-rlimit N`, `--prove-timeout-ms MS` | Solver bounds, as for `fastc prove` |
| `--output-format json` | Print a JSON report on stdout (below); progress still goes to stderr |

## Exit status

| Code | Meaning |
|---|---|
| 0 | Every selected test passed, or no test was selected |
| 1 | At least one test failed or timed out |
| 2 | The tests could not be built: a compile or verification error, a test the runner can't call, the C compiler failing, or a bad input or level |

## Verification levels

The program is verified at the level `fastc build` would use, and held to it the same way: `fastc test --level V3` exits 2 when an obligation outside the tests is not proven.

A test's own checks (its `@assert`s and the preconditions of the calls it makes) stay at V2 or below, because running the test is what checks them: a proven check is removed (it cannot fail), and an unproven one fails the test when it runs. To require that a test's assertions are proven statically, mark it `@verify(V3)`:

<!-- doc-test: tests -->
```fastc
@ensures(result == (x + 1))
@requires(x < 1000)
fn inc(x: i32) -> i32 {
    return x + 1;
}

@verify(V3)
@test
fn inc_is_proven() -> void {
    let a: i32 = inc(41);
    @assert(a == 42);
}

fn main() -> i32 {
    return 0;
}
```

## JSON output

With `--output-format json`, `fastc test` prints one object (key order is not significant):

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
    },
    {
      "name": "rounds_toward_zero",
      "function": "rounds_toward_zero",
      "file": "src/main.fc",
      "line": 12,
      "outcome": "passed",
      "duration_ms": 2,
      "exit_code": 0,
      "signal": null,
      "message": null,
      "stdout": "",
      "stderr": ""
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `status` | `passed`, `failed`, or `listed` with `--list` |
| `level` | The verification level the tests were built at |
| `summary` | Counts. `total` is every test in the program; `filtered_out` those the filters left out |
| `obligations` | Contract obligations of the test build: `proven` (checks removed) and `runtime` (checks kept) |
| `tests[].name`, `function`, `file`, `line` | The test, its function (`__fc_test_N` for a `test "..."` block) and where it is |
| `tests[].outcome` | `passed`, `failed` or `timed_out` |
| `tests[].exit_code`, `signal` | How the process ended: an exit code, or the signal that killed it (Unix; a trap is signal 6, SIGABRT). On Windows a trap exits with code 3 |
| `tests[].message` | One line saying why it failed: the runtime's `fastc: ...` message (with the obligation ID of a failed `@assert` or contract), else how the process ended. `null` when it passed |
| `tests[].stdout`, `stderr` | Captured output, up to 64 KiB each |

With `--list`, each entry has `name`, `function`, `file` and `line`. Exhaustive tests also report `combinations` in both modes. This is the declared product size even if a trap stops the test early. When the tests do not build, the output is the `{"status": "error", "file", "diagnostics": [...]}` envelope of `fastc check --output-format json`, and the exit code is 2.

The [MCP server](mcp.md) has a `test` tool that returns the same report.

## In CI

```yaml
- run: fastc test
```

`fastc test` exits non-zero on any failure, so no extra step is needed. Use `--output-format json` and upload the report as an artefact if you want the per-test details.
