### Fixed

Vector length proofs now require a direct call to a prelude declaration.
User functions with names resembling specialized constructors or mutations
could previously lead to false proofs and the removal of runtime checks.
