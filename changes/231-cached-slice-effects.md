### Fixed

- A helper that changed from reading a slice to writing it could leave
  a cached caller's proof valid in error, including in a V3 build.
  Module records now preserve the local memory effects and call edges
  needed to recompute transitive writes. A changed effect invalidates
  dependent proofs and generated C. Rebuild affected projects with
  the updated compiler before relying on prior verification results.
