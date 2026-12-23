### Documentation
- DIRECTION.md and docs/roadmap.md describe the agreed path to 2.0 (#251):
  everything listed ships before 2.0, then the roadmap broadens. 1.6
  settles the syntax (compact bodies, bounded quantifiers, sum types and
  `match`, the 2.0 stability RFC) and adds the assumptions ledger, proof
  bundles and a cvc5 portfolio; 1.7 is trust (V4 certificates, Frama-C,
  effects, attenuated capabilities, verifier mutants, spec quality,
  `fastc optimise`, the RL environment); 1.8 is a self-hosted compiler with
  a reproducible bootstrap, plus the ecosystem; 2.0 is a fully verified
  compiler (#234), the grammar freeze, V3 by default for release builds,
  incremental builds at scale and parallel agentic development. Both
  documents state what "verified compiler" will mean and that it is a goal
  in progress, not a property of any release.
