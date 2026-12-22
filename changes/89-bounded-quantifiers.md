### Added
- Bounded quantifiers in contracts, since 1.6 (#89, RFC 0012,
  `docs/rfcs/0012-bounded-quantifiers.md`): `forall(i in lo..hi, p)` and
  `exists(i in lo..hi, p)` over the half-open range `lo <= i < hi`, in
  `@requires`, `@ensures`, `@assert`, `@invariant` and spec files. The
  variable has the bounds' type (`usize` for two literals) and must be a
  new name; `forall`, `exists` and `in` are not keywords, and `..` is a
  new token. At runtime a quantifier is a loop that keeps every check of
  its body (O(hi - lo) per check). The verifier now models a slice's
  elements (an SMT array) besides its length: `at(s, i)` reads them,
  `at(s, i) = v` writes them, a write through any other slice, pointer or
  field, and a call to a function that may write memory, forget them.
  Quantifiers are encoded without SMT quantifiers where their polarity
  allows (witnesses for goals, skolem constants for assumptions,
  instances at candidate indexes otherwise), with an exact quantified
  query as the fallback; an `@ensures` with a quantifier is checked one
  exit at a time. `fill`, `contains`, `is_sorted` and `max` prove at V3
  (`examples/quantifiers.fc`, cookbook recipe 22). A counterexample names
  the failing index (`k (witness)`) and the slices' first elements
  (`s[0]`, ...). The VIR evaluator runs quantifiers and slice elements;
  the differential harness generates quantified contracts and fill loops
  over slices with known elements and replays counterexamples with their
  elements; 12 new planted faults, adversarial corpus cases 113-118.
- Lint `MC008 empty-range`: a quantifier whose range is empty whenever
  the `@requires` hold. `MC004` and `MC005` count a slice parameter's
  elements as an output.

### Changed (stricter)
- Since 1.6 (RFC 0012) the verifier models the elements of slices, so a
  model that reads an element is a run of the program: some obligations
  that were `runtime` (an inconclusive model) are `disproved` now, and
  `fastc mutate` kills more mutants. Nothing proven before stops being
  proven.
