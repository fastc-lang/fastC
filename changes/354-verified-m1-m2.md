### Added
- The translation from VIR to Pancake is started in HOL4 (M2 of #234,
  `formal-hol4/pancake/vir_to_panScript.sml`). Pure expressions are
  proven: comparisons, boolean operators, unsigned wrapping `+ - *` and
  the casts that keep or mask the bits (`compile_pure_correct`).
