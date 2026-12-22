### Changed
- HashMap and HashSet use per-map OS-seeded SipHash-1-3 by default. Construction traps when OS entropy is unavailable. Custom keys with identical Hash digests still collide (#333).

### Added
- HashMap supports explicit CapRand and deterministic constructors, borrowed byte lookup, scoped mutation, entry updates, removal with ownership transfer and iteration with a mutable context. Entry and removal report post-operation membership (#333).
