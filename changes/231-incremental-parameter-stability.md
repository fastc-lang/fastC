### Fixed

- Incremental verification could incorrectly prove a caller's postcondition
  after an edit when a cached callee reassigned a parameter. Rebuilding
  verification IR for inlined predicates lost the recorded assignment.
  The verifier now restores that information before deciding which
  postconditions callers may assume. Module and function proof caches
  from earlier builds are invalidated. Re-run affected proofs with the
  updated compiler. On older builds, use `FASTC_INCREMENTAL=0` and a
  fresh `--cache-dir` for a clean comparison.
