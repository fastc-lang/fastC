### Added
- Scale fixtures and measurements for incremental builds (#231, #99):
  `fastc bench` fixtures `scale_10k`, `scale_50k`, `scale_100k` and
  `scale_250k`, multi-module projects with structs, generics, `Vec` and
  `HashMap`, Z3-only contracts, loop invariants, refinements and a spec
  file (`_nospec` variants for `fastc build`). `fastc bench --write-fixture`
  writes and edits them; `benchmarks/scale/` measures `check`, `prove`,
  `build`, the C compiler and the LSP at each size, with results in
  `benchmarks/scale/RESULTS.md`. Warn-only 100K budgets
  (`incremental_check_100k`, `incremental_prove_100k`, `peak_rss_100k`)
  join `compile-time-budget.toml`.
- RFC 0015, incremental builds at scale (draft): a per-module query front
  end, obligation fingerprints, per-module C with an object cache, and a
  compiler service, with the 2.0 targets revised from the measurements.
- `FASTC_PROVE_JOBS` sets how many threads prove functions (default: the
  available parallelism, at most 16).

### Changed
- Functions are proven in parallel, and the results merged in program
  order, so reports are identical for any number of threads. A warm
  `fastc prove` of the 100K-line fixture takes 2.3 s instead of 16.6 s,
  a cold one 3.6 s instead of 20.9 s; peak memory grows somewhat (113 MB
  rather than 97 MB on the 10K budget fixture, with 16 threads). While a
  proof bundle is recorded (#184) they are proven on one thread, so the
  bundle holds every query, with its first answer.
- `fastc check` runs the front end once: the misleading-contract lints
  come from the same run, without generating obligations, instead of a
  second pass that also discharged every obligation and generated C.
  With `--safety-level relaxed`, the lints of a program that only the
  standard Power of 10 rules reject are now reported rather than dropped.
- `fastc prove` no longer generates C it throws away (it still lowers a
  program with `@panics(never)` or `@example`, whose proofs need it).
- `fastc bench` runs the `peak_rss` budgets first: a child's peak RSS
  includes the memory of the process it was forked from, so after an
  in-process 100K measurement it reported the bench process's size.

### Fixed
- A warm `fastc prove` grew quadratically with the number of modules
  (#231): each function's proof-cache key carried the contracts of every
  same-named function in every module, its own name included. A qualified
  callee now resolves to the function verification looks up, and the name
  a `fn` declares is not a reference; a bare name still matches every
  function with that name, so the key still over-approximates its callees.
  The cache format is now `fastc-fn-proof-v7`; old records are ignored.
- Lowering, `fastc prove --output-format json` and the text report looked
  up the discharge report with a linear scan per check site or obligation,
  quadratic in program size; they now use an index by function
  (`ReportIndex`). At 100K lines the JSON report took 4.5 s of a 7 s run.
