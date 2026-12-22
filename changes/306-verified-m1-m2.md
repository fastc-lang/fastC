### Added
- The Pancake backend's unsigned division routine `fc_udivmod` is now
  proven in HOL4 (milestone M2 of #234, `formal-hol4/pancake/`). For every
  64-bit dividend and nonzero divisor it returns the quotient and the
  remainder in Pancake's semantics (`udivmod_body_correct`). The `pancake`
  compiler's own parser reads the emitted text as exactly that function
  (`udivmod_parses`). A new job of the `formal-hol4` workflow checks it.
### Changed
- The Pancake backend's `fc_udivmod` is now a restoring division with a
  fixed 64 iterations (the proven one). Division by a variable with small
  quotients is slower than with the M0 routine.
