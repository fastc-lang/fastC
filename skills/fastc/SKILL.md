---
name: fastc
description: Write, fix, test and prove fastC code (.fc files, fastc.toml, the `fastc` compiler). fastC is not C; load this before writing or editing any .fc file. Use for any task in a fastC project: errors from `fastc check`, `build`, `test` or `verify`; making `fastc build --level V3` pass (disproved obligations, call-site preconditions, @invariant, safety checks); @requires / @ensures contracts; capability parameters; spec files (never edit specs or run `fastc spec approve`).
---

# fastC: write it, then prove it

fastC is a C-like language that compiles to C11; `@requires` / `@ensures`
are proved with Z3. It is not C: follow these rules, and when a command
fails, read the `fastc guide <topic>` its last line names.

<!-- guide:overview -->
## The loop

1. Write the code by the rules below (`fastc guide syntax`: a complete,
   compiling example and every rule). Look names up, don't guess:
   `fastc doc vec` (one line per function), `fastc doc vec::get`.
2. Run `fastc verify` (`--level V3` when asked). Fix the first item it
   lists, rerun. A failure ends with the guide topic that explains it.
3. **Never** weaken an `@ensures`, delete a contract, edit `specs/`,
   `specs.lock` or `fastc.toml`, lower `@verify`, add `extern` / `unsafe`
   or run `fastc spec approve` to pass. If no honest change passes, stop
   and report the obligation ID and counterexample.
4. One command per shell call (no `&&`, pipes, heredocs); edit files with
   your editor tool.

## Rules most often missed

- Contracts go on the lines above `fn`; inside one, parenthesise every
  operator (`@ensures(result == ((a + b) + c))`) and call nothing.
- `let t: i64 = 0;` (`let k = 0;` is an `i32`). No `mut`, `++`, implicit
  return or precedence: `(a * b) + c`, `(x > 0) && (y > 0)`. Values never
  convert: `cast(i64, x)`.
- No `&`, `v[i]` or `[1, 2]`: `let v: Vec[u8] = vec::new(cast(u8, 0));`,
  `vec::push(addrm(v), x)`, `vec::get(addr(v), i)`, `vec::len(addr(v))`.
  A slice: `s.len`, `at(s, i)`.
- `if let some(x) = o { }`, `none(i32)`, `ok(x)`, `err(e)`; no `match`.
- I/O takes a `ref(CapFsRead)`-style parameter; `main` gets the caps from
  `caps::init()` (`fastc guide caps`).
- A loop in a function with an `@ensures` needs `@invariant(...)` lines
  above it. At V3 every overflow, bounds and division check must be
  proven too (`fastc guide loop`).
- Tests: `test "name" { let r = f(2); @assert(r == 4); }`.
<!-- /guide -->

## More

`fastc guide loop` (proving, V3) and [references/proof-loop.md](references/proof-loop.md);
`fastc guide stdlib`, `caps` and [references/syntax.md](references/syntax.md);
`fastc guide contracts` ([references/contracts.md](references/contracts.md));
`fastc guide tests`, `specs` ([references/workflow.md](references/workflow.md));
`fastc guide errors` ([references/errors.md](references/errors.md)); several
agents at once: [references/parallel-agents.md](references/parallel-agents.md).
