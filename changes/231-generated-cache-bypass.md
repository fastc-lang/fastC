### Added

- `FASTC_USER_CACHE_HOME` selects an absolute parent directory for
  `fastc/` user caches on every platform. It covers build artifacts,
  standalone proofs, dependencies and `fastc cache` administration.
  Relative paths disable these caches. Project-local and shared proof
  caches have separate locations.
- `FASTC_BUILD_CACHE=0` skips reading and writing generated C artifacts
  for `fastc compile` and `fastc build`, including project headers and
  assumptions. For a clean verification comparison, also disable the
  daemon and incremental module reuse (`FASTC_DAEMON=0`,
  `FASTC_INCREMENTAL=0`), set `FASTC_CACHE_READONLY=0` and use a new
  empty `--cache-dir` for proofs.
