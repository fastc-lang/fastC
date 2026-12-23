### Added
- Calls in contracts (since 1.6 (unreleased), #324, RFC 0023): a
  `@requires`, `@ensures`, `@assert` or `@invariant` may call a named
  predicate or a `@purity(pure)` function that returns a value, only reads
  its arguments, has no loop, no `unsafe` and no recursion, and calls only
  such functions, by name (not through a local, a parameter or a `match`
  binder). Its body may use `match`, `if let`, `is` and enum constructors
  (RFC 0011); the rules see every arm. Any other call is a compile error
  naming the rule it breaks. At runtime the call runs as written, and the callee keeps its
  `@requires` entry check. The verifier inlines the callee (VIR gains
  `let`, `ite` and `guard`), so a clause that calls a predicate is proven
  exactly as if its body were written out, and a call that could trap (its
  callee's `@requires`, an argument that overflows, a division in its
  body) is never proven not to. Floats in a callee (RFC 0020) are
  inlined as IEEE 754: `pred eq(x: f64ieee) = x == x` is not proven for
  every `x`, and an `f64` division in a callee is a trap of the call. A body that reads an enum payload is not
  inlined, so a clause calling it stays a runtime check. A call in code to such a function lets
  the caller use its exact result. Tests in `tests/spec_calls.rs`,
  adversarial cases 190 to 194, and 9 planted faults (`spec-calls`).
- Named predicates, `pred name(params) = e;` (`pred` is contextual, so
  existing programs are unchanged): a pure `bool` function whose body is a
  specification expression (quantifiers allowed). `fastc fmt` keeps it; the
  LSP hover shows it. As a function it gets one `assert` obligation, that
  its expression never traps; once proven at V2 or V3 its C keeps no
  check, so a predicate with a quantifier passes V3.
- Spec files may declare `const NAME: T = v;` and `pred`s for their
  clauses. They are expanded where a spec uses them (a constant as
  `cast(T, v)`, a predicate with its quantifier variables renamed apart),
  type-checked with the file first, and approved like spec items:
  `specs.lock` kinds `const` and `pred`, and `fastc spec list` lists them
  (`definitions` in JSON). A change to one is `weakened` when any spec of
  the file gets weaker with it, so the gate can't be passed by weakening a
  predicate every spec uses.

### Changed
- The function proof cache keys a function on the definitions it inlines
  into its contracts (format v10), so editing a predicate re-proves its
  users; existing caches miss once.

### Documentation
- RFC 0023 (calls in contracts, predicates, spec-file constants and
  predicates; why inlining rather than uninterpreted functions), `docs/vir.md`
  (*Calls in specifications*), the contracts and spec-files pages, the
  grammar, "What proofs guarantee" and the skill.
