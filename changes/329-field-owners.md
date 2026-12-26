### Fixed
- Use the declaring struct's field refinements for literals and writes,
  including writes through references. Same-named structs in other modules
  could supply the wrong predicate and cause a required check to be removed.
  Qualified literals now resolve the nearest module, including when it
  shadows an outer module (#513, #518).
