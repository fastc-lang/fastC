### Added
- Adaptive solver effort: an obligation Z3 answers `unknown` at the
  resource limit is retried at 4 times the limit, then 16 times, up to
  `[verification] prove_rlimit_max` (`--prove-rlimit-max`, default 16 x
  `prove_rlimit`). Every step is a deterministic, separately cached query,
  so the same inputs give the same verdict at the same effort. An
  obligation that needed more than the limit reports `"effort": {"rlimit",
  "base"}` and an `expensive` hint naming it and what makes it cheaper;
  `fastc prove` prints `[effort 16x: ...]`, and `fastc verify` shows the
  hint for one still `unknown` at the ceiling. Natural counter invariants
  (`count <= pos - start` across a recursive call, #281's h2) that were
  `unknown` at the default limit are now decided.

### Changed
- `prove_rlimit_max` is a gate setting, approved with the specs like
  `allow_unknown` (#214); it is written into `specs.lock`'s policy only
  when set, so existing records keep their hash. It is part of the build,
  proof and mutation cache keys.
- The `unknown` reason and the skill no longer advise raising
  `--prove-rlimit`: the limit was already escalated; split the clause or
  add the facts it needs.
