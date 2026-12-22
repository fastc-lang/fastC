### Added
- A second SMT solver, cvc5, and solver modes (#90, since 1.6,
  unreleased): `[verification] solver = "z3" | "cvc5" | "portfolio" |
  "cross-check"` in `fastc.toml`, `--solver` on every command that proves,
  and `FASTC_SOLVER` when neither is set. cvc5 is found through
  `FASTC_CVC5`, else as `cvc5` (`cvc5.exe`) on `PATH`, and runs the same
  `QF_BV` query with its own deterministic budget (`prove_rlimit` cvc5
  units, `--rlimit-per`); its models are decoded into counterexamples
  like Z3's. `cross-check` proves an obligation only when both solvers
  answer `unsat`; a disagreement (one `unsat`, the other `sat`) fails the
  build at every level with an error naming the obligation ID, and saves
  the query under `.fastc/disagreements/`. `portfolio` asks Z3 first and
  cvc5 only when Z3 gives no verdict, a fixed rule, so verdicts stay
  reproducible. Outside the default, `discharge.json` and `fastc prove`
  JSON name the mode and both solvers' versions and budgets (`solver`), and
  each obligation and safety check records what each solver answered
  (`solvers`). The proof caches key each solver's answers on that solver's
  version; combined verdicts and disagreements are never cached; the function
  proof cache records each obligation's answers (format
  `fastc-fn-proof-v9`, so v8 records are ignored). A mode
  that needs a missing solver is an error. In a project with specs,
  `[verification] solver` is one of the gate's approved settings (#214):
  leaving `cross-check` is a weakening, any other change of solver a
  change. `fastc recheck --solver cvc5` (#184) finds cvc5 the same way
  (`FASTC_CVC5`, else `PATH`) and gives it the same deterministic budget,
  and a proof bundle names the mode that made it (`solver.name`, with
  `solver.cvc5_version`). CI installs the official cvc5
  release (checked against its published sha256 digest) and cross-checks
  every obligation of `examples/` and the showcase
  (`scripts/solver_cross_check.py`). THREAT_MODEL.md: *Two solvers*.
