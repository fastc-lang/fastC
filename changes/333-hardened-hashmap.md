### Changed
- HashMap and HashSet use SipHash-1-3 with a distinct key per default construction. If OS entropy is unavailable, construction continues with a weaker seed. Custom keys with identical Hash digests still collide (#333).

### Added
- HashMap supports explicit CapRand and deterministic constructors, borrowed byte lookup, scoped mutation, entry updates, removal with ownership transfer and iteration with a mutable context. Entry and removal report post-operation membership (#333).
