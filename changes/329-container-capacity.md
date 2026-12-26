### Added

- Verification tracks the capacity of concrete prelude vectors and
  deques behind references, including the backing vector of a string.
  `str::push_byte_within` now replays at V3 during prelude verification.
  Callers still have to establish spare capacity or keep the entry check.
  An intervening mutable loan can invalidate the capacity fact.
