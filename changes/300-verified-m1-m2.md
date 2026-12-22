### Added
- `formal-hol4/` (milestone M1 of #234): the whole Rocq semantics of VIR
  is now in HOL4 too: the big-step semantics of statements, loops, calls
  and contracts, expression type safety, and an evaluator transcribed from
  `vir/eval.rs` with a proof that every answer it gives, other than
  "unknown", is a behaviour of the semantics (`xrun_sound`). There is no
  `cheat`. `formal-hol4/check.sh` also refuses any theorem whose tags name
  an oracle or an axiom.
  - `formal-hol4/vir_eval` answers each run by evaluation in the logic, so
    every answer is a HOL4 theorem. `hol4_evaluator_agrees_with_vir_eval`
    runs it against `fastc::vir::eval` on the soundness generator's
    programs, the Rocq test's corpus: 18,787 runs over 200 programs, 0
    disagreements. The `formal-hol4` workflow runs it.
