### Fixed
- Vector length proofs require a direct call to a prelude declaration.
  User functions with names resembling specialized constructors, readers or
  mutations could lead to false proofs and removal of runtime checks (#329, #544).
