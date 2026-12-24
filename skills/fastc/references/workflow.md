# Tests, review, spec files and the other commands

<!-- guide:tests -->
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
<!-- /guide -->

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
the lines a reviewer must approve explicitly. Also report the "Assumptions"
section, which comes first (since 1.6), and the "FFI and unsafe code"
section: every extern function, and every function that calls one directly
or through its callees, is trusted rather than proven.

A proof bundle (`fastc prove FILE --bundle DIR`, `fastc build --bundle DIR`)
records every SMT query and answer, and `fastc recheck DIR` re-runs them with
no cache. If a recheck reports `DIFFERS` or `TAMPERED`, stop and report the
obligation IDs: the verdict did not reproduce.

<!-- guide:specs -->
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

The spec's contracts become the function's; do not copy them. A spec file's
`const`s and `pred`s (since 1.6) are expanded into those contracts, so the
implementation never names them. You may add `@ensures`, never a `@requires`
the spec does not already have. Then run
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
  never change `[specs]`, `[verification]` (levels, `allow_unknown`,
  `allow_runtime_checks`) or `[lints]` to get a green build.
- If you cannot meet a spec, or it looks wrong, stop and tell the user which
  clause, why, and what you would change. Let them change and approve it.
- Spec types (since 1.6) include `Vec[T]`, `Str` and opaque types
  (`type Store;`): implement those with one struct of your own, the same in
  every implementation, at the same positions.
- A spec's `@example`s and `@panics(never)` apply to your implementation
  too. `fastc spec check` with `--run-examples` runs each implementation on the
  examples. Propose new examples to the user; never write them yourself.
<!-- /guide -->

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
learn whether a V3 build would pass, and read `verdict.assumptions` to say
what that rests on. The `mutate` tool (`path`, `function`,
`max`) and the `review` tool (`path`, `level`, `since`, `format`) return the
same reports as `fastc mutate --json` and `fastc review`. `stdlib` (`query`)
is `fastc doc`. `spec_check` is `fastc spec check` (read-only). `fix_v3` (`path`,
`write`) is `fastc fix --v3`: the clauses Z3 proved unblock V3. `test` (`path`,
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

## Embedded data tables

A table of binary data (Unicode properties, a suffix list) is a constant
`const T: slice(u16) = embed("name");` whose file `fastc.toml` declares
under `[embed]` (`name = "data/name.bin"`). Elements are fixed-width
integers or structs of them, little-endian, no padding; `T.len` is known
to the verifier, so guard each index with `i < T.len` (or a `@requires`)
and it is proven. The table is read-only. Its hash is in `fastc.lock`: if
a build fails with "embedded data ... changed", the file differs from the
reviewed one. Report it; never run `fastc lock --force` or edit
`fastc.lock` or `fastc.toml` yourself to get a pass.
