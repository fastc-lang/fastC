### Added
- `fastc test --exhaustive` runs the Cartesian product of bounded integer domains on named tests. `fastc prove --brittleness N` reports SMT answers that change across N seeded replays (#340).

### Fixed
- `fastc verify` surfaces missing Z3 warnings. V3 requires the configured solver even when simpler checks settle every obligation (#340).
