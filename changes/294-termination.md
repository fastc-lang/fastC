### Added
- Termination (#294, RFC 0018). `@decreases(e, ...)` on a `while` / `for` loop
  or a recursive function states a measure (integers, compared
  lexicographically) that the verifier proves non-negative where it is
  compared and smaller on every iteration or recursive call; it never
  reaches the C. A loop without one gets the measure its condition gives
  (`i < n`), and counted loops are proven without a solver. Recursion,
  mutual recursion included, is found from the call graph. `@terminates`
  on a function claims it always returns: its loops and recursion are
  proven, it makes no call through a function pointer, and its callees
  terminate (C functions are assumed to return and listed); an unproven
  claim fails the build at every level. `[verification]
  require_termination = true` makes V3 require every function to be proven
  to terminate (part of the approved gate policy). A wrong measure is
  disproved with inputs a run of the reference evaluator confirms. Reported
  in `fastc prove` (text and JSON `termination`), `discharge.json`, the
  verdict (`termination_blocking`), `fastc review`, the LSP hover and the
  assumptions ledger (`termination: assumed` for every function not proven
  to terminate). Twelve prelude functions whose loops are beyond the rules
  (C-string scans, digit loops) carry a trusted `@terminates`, listed as
  `prelude: name` wherever it is relied on.

### Changed
- P10-002 (loop bounds) accepts a loop with a `@decreases` measure.
- A `@panics(never)` function proven to terminate no longer lists
  `termination` among its assumptions.

### Documentation
- RFC 0018; `docs/vir.md` (termination measures); the annotations page;
  THREAT_MODEL.md; the skill's contracts reference. The recursive and
  Euclid examples carry `@decreases`.
