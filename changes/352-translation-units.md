### Added
- A dev build (`fastc build`, `fastc run`, without `--release`) is split
  into translation units (RFC 0015 phase 3, #231): `build/main.units/`
  holds a shared header, one unit per source file and `fc_data.c`, next to
  the single `build/main.c`, which is still written as before. With `--cc`
  each unit whose object is not cached in `.fastc/cache/obj/` is compiled,
  in parallel (`FASTC_CC_JOBS`), and the link is skipped when nothing
  changed. At 100K lines a no-op `fastc build --cc` takes 0.13 s of CPU
  instead of 8.3 s, and a build after a body edit recompiles one of 202
  units. Functions the single file makes `static` (#307) are
  `FC_UNIT_INTERNAL` in the units: external linkage, hidden visibility.
  `--release`, a cross build (`--target`) and a library (`src/lib.fc`)
  still compile the single file. `fastc cache info` lists the new
  `objects` cache.
- `fastc build --timing`, and warn-only budgets `incremental_build_100k`
  and `noop_build_100k`.

### Changed
- The runtime header's process-wide state (program arguments, the random
  generator, the HashMap seed, the fs and proc error codes, Windows'
  environment and Winsock state) is declared through
  `FC_STATE`: `static` in a program compiled as one unit, as before, and
  defined once and shared when `FC_SPLIT_UNITS` is set.
