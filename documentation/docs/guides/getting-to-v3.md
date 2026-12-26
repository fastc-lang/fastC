# Getting to V3

V3 means no runtime trap is left in the program ([RFC 0014](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0014-v3-no-runtime-traps.md)):
every contract obligation and every safety check (overflow, division,
shift, bounds, calls into the standard library) is proven. This page is
the loop for getting an existing program there, from the cheapest step
to the most work.

Since 2.0 (unreleased, [#50](https://github.com/fastc-lang/fastC/issues/50))
V3 is what `fastc build --release` requires by default. A release build
that does not reach it fails with the number of checks that remain and
this page's loop as the way forward. Until a program gets there, opt out
in `fastc.toml`, visibly:

```toml
[verification]
release = "V2"                 # unproven checks stay in as runtime checks
# or keep V3 for contracts and accept the kept safety checks, each listed
# in the verdict and the assumptions ledger:
# allow_runtime_checks = true
```

`fastc build --release --level V2` does the same for one build.

## Preview a migration

From the project root, run the following commands with Z3 on `PATH`:

```bash
fastc migrate --trials 0              # report current blockers only
fastc migrate --output-format json    # preview proven edits
fastc migrate --write                 # apply them to the entry file
fastc build --release                 # check the actual release configuration
```

`fastc migrate` checks `src/main.fc`, falling back to `src/lib.fc`.
Pass an explicit filename to select another entry point. The command
checks V3 even when the project defaults to V2. It keeps the project's
`allow_unknown`, `allow_runtime_checks` and termination settings. Review
those settings before relying on the result.

The JSON `before` and `after` objects contain the two verification
verdicts. `added` lists proposed annotations; `written` says whether
the file changed. Exit status follows the **file on disk**: a dry run
can exit 1 even when the proposed source passes. `--write` may make
partial progress and still exit 1. Inspect the diff and rerun the
project's tests, especially when a new precondition narrows an API.
The command never edits the manifest or imported modules.

## 1. See what blocks it

```bash
fastc prove --level V3 src/main.fc
```

Each blocking line names an obligation (`PO-...`), its function, what
must hold and why it is not proven. With `--output-format json` they are
`verdict.blocking`.

## 2. Let the compiler add what it can prove (`fastc fix --v3`)

Since 1.6 ([#285](https://github.com/fastc-lang/fastC/issues/285)),
`fastc prove` at V3 also lists **proven suggestions**: clauses that,
added to the program, remove blocking obligations. Each one was checked
by proving the program with it before it is shown. `fastc fix --v3`
adds them for you, one at a time, proving the program again after each:

```bash
fastc fix --v3 src/main.fc           # dry run: what it would add
fastc fix --v3 --write src/main.fc   # add them
```

It adds three kinds of clause:

| Clause | Where | When |
|---|---|---|
| `@invariant(i <= n)`, `@invariant(i >= 0)`, `@invariant(count <= i)` | above a loop | the loop counts `i` up to `n`, and `count` only grows by one per step (`cast(usize, count) <= i` when `count` is an `i32` and `i` a `usize`, since 2.0) |
| `@invariant(total <= (cast(i64, i) * 2147483647))` and its lower bound | above a loop | `total` only grows by a literal or by a value of a narrower type (`cast(i64, x)` for an `i32` `x`), so it is bounded by the steps taken times the term's range (since 2.0; useful when the loop's count is bounded) |
| `@ensures(result == (value * 2))` | above a function whose result a check reads | its body is loop-free and calls nothing: the clause is its exact result, one implication per `return` (for an `opt` / `res`, since 2.0: `is_some(result) && (unwrap_or(result, 0) == v)` or `is_none(result)`) |
| `@requires(...)` | above a function **with no contract** | exactly the condition under which its body does not trap, over its parameters (and, since 2.0, the payload of an `opt` / `res` parameter an `if let` binds, `unwrap_or(o, 0)`, and the places behind reference parameters, `deref(x) <= 2147483646`, each read where the body has not yet written it) |

What it never does:

- change or remove an existing clause;
- add a `@requires` to a function that has a contract (`@requires`,
  `@ensures`) or implements a spec: that would weaken it, since callers
  could no longer pass what they used to (`fastc diff --deny-weakening`
  flags exactly that);
- touch `main` or tests, or add anything Z3 did not prove helps.

A `@requires` added to a function without a contract is behaviour
preserving: the inputs it rejects are exactly the ones the body would
trap on, and each caller is then held to it at its call site (which must
be proven too, or the clause is not added). For example

```text
fn add(a: i32, b: i32) -> i32 {        @requires(((cast(i64, a) + cast(i64, b)) >= -2147483648)
    return a + b;                  ->      && ((cast(i64, a) + cast(i64, b)) <= 2147483647))
}                                      fn add(a: i32, b: i32) -> i32 { ... }
```

The same suggestions are in `fastc verify`, the MCP `prove` tool
(`suggestions`) and the `fix_v3` tool, and the language server offers
each as a code action on the obligation it unblocks.

## What the verifier knows without annotations

Since 2.0 (unreleased, [#285](https://github.com/fastc-lang/fastC/issues/285))
some values that used to be unknown to the verifier are modelled exactly,
so the checks that read them need no clause at all:

- **Results of small helpers.** A direct call to a *transparent*
  function returns the value of its body: a short, loop-free,
  non-recursive, non-generic function with no `@ensures` (a function with
  a postcondition is known to its callers by it alone) that returns an
  integer or `bool` (or an `opt` / `res` of one), only reads its
  arguments (no `mref`, raw pointer, `own` or function pointer parameter;
  an `opt`, a `res` or an enum of plain data is fine) and calls only
  other such functions. `let x: i32 = smaller(3, 7); return x - 3;` is proven
  without an `@ensures` on `smaller`. The helper's own checks are still
  proven in the helper. A caller sees through helpers in its own source
  file and the standard library's, not through another module file's,
  so a proof never depends on whether per-module checking skipped that
  file's bodies.
- **The elements of a local `Vec`** of integers created with `vec::new`
  or `vec::with_capacity` and changed only through the prelude's value
  operations (`vec::push`, `vec::set`, `vec::pop`, `vec::clear`, ...):
  `vec::get(addr(v), 1)` after three `vec::push` calls is the second
  value pushed. A vector passed by `addrm` to anything else (a user
  function, `vec::as_bytes`) is not tracked.
- **Out-parameters of small procedures.** A direct call to a function
  that returns nothing, has the same shape as a transparent helper and
  writes only through `mref` parameters to an integer, a `bool` or a
  struct of them (`deref(x) = deref(x) + 1`, `p.x = p.x + dx`) gives the
  caller's variables what its body leaves there:
  `increment(addrm(value)); return value - 11;` is proven. A procedure
  with two `mref` parameters that may point to the same memory (two
  `mref(i32)`) is not seen through, and a struct local passed whole by
  `addrm` to anything else gets unknown fields.
- **The payload of an `opt` / `res`** whose payload type is an integer
  or `bool`: `some(v)` holds `v`, `if let some(x) = o`, `match` and
  `unwrap_or(o, d)` read it under the variant that has it, it follows
  variables and transparent helpers that take or return one, and a
  clause can state it (`@ensures(unwrap_or(result, 0) < 8)`), so a
  caller assumes what a callee's `@ensures` say of it. A parameter's
  payload is any value, as a parameter is: `fastc fix --v3` adds the
  exact precondition (`@requires((unwrap_or(o, 0) >= -1073741824) &&
  (unwrap_or(o, 0) <= 1073741823))` for a `value * 2` under `if let
  some(value) = o`), and the exact result of a helper that returns one
  (`is_some(result) && (unwrap_or(result, 0) == (c - 48))`).
- **`math::min`, `math::max` and `math::clamp`** on integers: exactly the
  value their code computes.
- **The fields of a local struct** of integers and `bool`s initialised by
  a struct literal (without calls) and never lent by `addrm`: `let p:
  Point = Point { x: 10, y: 20 }; return p.x - 10;` is proven, through
  assignments to `p.x` and to `p` too, and `addr(p)` passes the fields to
  a callee's `@requires` over `deref(q).x`.

## 3. Write what only you know

What is left needs a fact the compiler can't guess:

- **A bound on an input.** A function with a contract that may overflow
  for some inputs: decide whether those inputs are valid. If not, add
  the `@requires` yourself (it is a contract change, so ask first when
  the contract is given); if they are, guard the operation or compute in
  a wider type.
- **An accumulator over data.** `total = total + vec::get(xs, i)` can
  overflow whatever the loop does: bound the elements (`@requires` on
  the input), check before adding (`if x > (MAX - total)`), or use a
  wider or unsigned type.
- **A loop invariant relating several variables.** State each fact the
  next iteration relies on as its own `@invariant`, against values the
  body changes in the same step (`count <= pos`, not
  `count <= pos - start`).
- **A body the verifier does not model** (`residual_trap`: an address
  taken of a local, `unsafe`, `switch`, a pointer): move the arithmetic
  into a helper that takes plain values or a `ref(Vec)`, and prove the
  helper.

## Measured

`benchmarks/v3-adoption/run.py` proves every program of `examples/` and
every documentation block with a `main` at V3, before and after
`fastc fix --v3`. CI checks the baseline counts with a solver tolerance
and requires at least 90% after fixes in **each** corpus. The percentage
uses exact counts: 111 of 124 fails even though it rounds to 90%.
Intentional traps must have a V3 blocker and are listed separately.
See `benchmarks/v3-adoption/RESULTS.md` for the measurements.
