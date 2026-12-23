### Added
- `fastc check` checks a project module by module (RFC 0015 phase 1,
  #231): after a successful check it records what each module file
  contributed (call edges and lints) under `.fastc/cache/queries/`, and
  the next check reads every module file whose text, and whose
  dependencies' function signatures and contracts, are unchanged with its
  function bodies left out. A body edit re-checks one module, a contract
  edit the modules that may call it, a type edit every module; the prelude
  is cached the same way. Results are identical to a check without the
  cache. At 100K lines a check after an edit takes 0.31 s instead of
  1.5 s, with 172 MB instead of 556 MB of memory. `FASTC_INCREMENTAL=0`
  turns it off; `--timing` lists each module as a `check(<module>)` hit or
  miss; `fastc cache info` lists the new `modules` and `units` caches.
- `benchmarks/scale/equiv.py` and a CI job compare `fastc check` and
  `fastc prove` with warm caches against a clean run after each edit of a
  scripted sequence on the 10K fixture; `ab.py` measures `check` after
  body and contract edits.

### Changed
- Monomorphization keeps only the signatures of the functions it looks
  up: `fastc obligations` on the 100K fixture peaks at 553 MB instead of
  655 MB, and the in-process 10K check budget takes 56 ms instead of
  174 ms.

### Fixed
- The language server checked a module file on its own, so every
  reference to another module was reported as an undefined name and the
  file was never proven (#253). A module file is now checked and proven
  through its project's entry file, with the open documents' unsaved text,
  and its errors and obligations are shown at their place in it.
