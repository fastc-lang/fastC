### Added
- A formal semantics of VIR in the Rocq Prover (`formal/`, #234, RFC 0013,
  `docs/rfcs/0013-verified-compiler.md`): the integer model, expressions,
  statements, loops, calls and contracts, with machine-checked proofs that
  the integer model is closed, that well-typed expressions never get
  stuck, and that an extracted evaluator only gives behaviours the
  semantics allows. A new CI workflow (`formal.yml`, pinned Rocq 9.2.1)
  checks the proofs, fails on any axiom or unfinished proof, and runs the
  extracted evaluator against `fastc::vir::eval` on generated programs
  (`formal_evaluator_agrees_with_vir_eval`). It is the reference semantics
  for the verified compiler, which reaches machine code through Pancake
  and the CakeML backend in HOL4 (#234); nothing about the compiler's
  output is proven yet.

### Documentation
- RFC 0013, a verified fastC compiler: theorem statements, architecture,
  SMT certificates, trusted base and staging, with the project owner's
  decision for Pancake and the CakeML backend in HOL4 (#234).
  THREAT_MODEL has a "Verified compiler" section stating the target and
  that nothing about the compiler is proven yet.
