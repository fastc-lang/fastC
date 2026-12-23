### Added
- Embedded data tables (since 1.6 (unreleased), RFC 0026, #319):
  `const T: slice(E) = embed("name");` includes the file `fastc.toml`
  declares under `[embed]`, decoded at compile time into a C array (no
  generator runs during the build). `E` is a fixed-width integer or a
  struct of them, stored little-endian without padding; `T.len` is a
  length the verifier knows, so an index checked against it is a proven
  access (at V3 the bounds check is removed), and the constant is
  read-only. The file must be inside the project and within its size
  limit (16 MiB by default, `max_bytes` up to 256 MiB). Its SHA-256 is
  recorded in `fastc.lock` (`[[embed]]`) by the first build or by
  `fastc lock`; afterwards `fastc build`, `check`, `compile`, `prove` and
  `lock` fail on a file whose hash changed until `fastc lock --force`
  accepts it, and `fastc sbom` lists every embedded file with its hash
  (CycloneDX `data` component, SPDX `FILE` package). The generated C is
  the same on every run and host and builds warning-free with gcc, clang,
  clang-cl and MSVC. The verifier knows a table's length, not its
  values. Tests: `tests/embedded_tables.rs` (run on the Windows runners
  with `cl`, `clang-cl` and `gcc`).

### Documentation
- New page "Embedded data tables" (`language/embedded-data.md`), RFC 0026,
  the `[[embed]]` lock entries (`cli/lock.md`), the SBOM's data components
  and the supply-chain page.
