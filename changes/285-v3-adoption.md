### Added
- Proven suggestions for V3 (#285): when a file fails V3, `fastc prove`
  (`suggestions` in JSON, a line per suggestion in text; `--no-suggest`
  turns them off), `fastc verify`, the MCP `prove` tool and the language
  server's code actions list clauses that remove blocking obligations:
  loop `@invariant`s (the index's bounds, counters bounded by it), the
  exact `@ensures` of loop-free, call-free helpers, and `@requires` on
  functions with no contract that are exactly the condition under which
  the body does not trap. Each is offered only after the program was
  proven with it and fewer obligations blocked V3, none new.
- `fastc fix --v3` (and the MCP `fix_v3` tool) adds those clauses one at
  a time, proving the program again after each; dry run unless
  `--write`. It never changes or removes a clause, never adds a
  `@requires` to a function that has a contract or implements a spec,
  and never touches `main` or tests. The agent harness checks it can't
  be used to cheat (`test_fix_v3_cannot_cheat`).
- `benchmarks/v3-adoption`: how many `examples/` programs and
  documentation blocks pass V3 before and after `fastc fix --v3`, run in
  CI against a recorded baseline.
- A "Getting to V3" guide.
