Keep refinement predicates distinct when an identifier contains double
underscores. For example, `a__Value` and `a::Value` now use their own
predicates in proofs and runtime checks.
