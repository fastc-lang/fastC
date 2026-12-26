### Added
- Builds take unchanged modules from their records (#231, RFC 0015 phase 4): `fastc build`, at every level, V3 included, now checks, proves and lowers only the modules an edit touched; an unchanged module's obligations and its C come from its record, and the C, report and program are the same as a clean build's after every edit. At 100K lines a `fastc build --level V3 --cc` after a one-function body edit takes 1.7 s instead of 3.7 s (the C compiler and the link included), after a signature edit or a new function 1.7 to 1.9 s instead of about 6 s (2.2 to 2.3 s of CPU instead of 32 to 36 s); at 1M lines 23 s instead of 59 s. Measured on one shared machine at load 5 to 26; numbers and method in `benchmarks/scale/RESULTS.md`.
- `fastc daemon` (experimental, hidden, Unix): serves `fastc build` for one project from a long-lived process that keeps the module records decoded and the unchanged module files parsed between builds. Opt in with `FASTC_DAEMON=1`; the build, its output and its exit code are the same as without it. 1.5 s for the 100K-line edit above.
- `fastc build --timing` (and every `--timing`) reports each pass's CPU time (`cpu_ms`) next to its wall time, and times the trust surface, the residual-trap check, the gates, the assumptions ledger and provenance.
- `fastc bench --write-fixture`: a 1M-line fixture (`scale_1000k`) and two more edits, `signature` and `newfn`. `benchmarks/scale/matrix.py` measures check, prove and V2/V3 builds after each kind of edit for several compilers (and through the daemon), interleaved; `equiv.py` compares V3 builds and every translation unit too, after signature edits and new functions, and can build through the daemon.

### Changed
- In a split dev build each translation unit declares the buffers, constants and functions it uses, and the shared header holds the types: a signature edit compiles again the units that define or call the function (2 of 202 at 100K lines instead of all), a new function only its module's unit.
- Temporaries, labels and `bytes("...")` buffers in the generated C are numbered per function (`fc_bytes_<function>_<k>`), so one function's C no longer depends on the functions emitted before it.
- The scale fixtures are proven at V3 throughout (they failed a V3 build before, so CI skipped the `incremental_build_100k` and `noop_build_100k` budgets), and have five function groups per module instead of six.

### Fixed
- RFC 0014's residual-trap check scanned every obligation of the program for each function with a trap left in its C: quadratic, 20 s of a 26 s build after an edit at 100K lines on a program with many traps.
- The no-alias analysis copied the set of covered type names once per struct: quadratic, 6 s of every proof or build at 1M lines.
