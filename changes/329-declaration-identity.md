### Fixed
- Keep refinement predicates for `a__Value` and `a::Value` separate in
  proofs and runtime checks. A collision could prove the wrong predicate
  and remove a required check (#511).
- Reject distinct function paths such as `a__f` and `a::f` before they
  share a verification key or emit duplicate C definitions (#512).
