### Added
- The Pancake backend's signed division routine `fc_sdivmod` is proven in
  HOL4 (M2 of #234). With a nonzero divisor it returns HOL4's signed
  truncating quotient and remainder (`sdivmod_body_correct`), and the
  `pancake` compiler's parser reads the emitted text as it
  (`sdivmod_parses`). A call of `fc_udivmod` is proven too
  (`udivmod_deccall`).
