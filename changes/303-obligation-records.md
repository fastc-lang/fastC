### Added
- `fastc prove` proves a project module by module (RFC 0015 phase 2,
  #231): a module file whose text, and whose dependencies' signatures and
  contracts, are unchanged since a proof is read with its function bodies
  left out, and its obligations come from the record that proof made under
  `.fastc/cache/queries/`. A body edit re-proves one module, a contract
  edit the modules that call into it; when an edit changes whether a
  function's `@ensures` may be assumed by its callers (#87), the proof runs
  again without records. The report is byte-for-byte that of a proof
  without caches. A proof at V3, or of a program with `@verify(V3)`,
  `@panics(never)` or `@example`, reads the generated C and is proven
  whole (with the function records). `fastc prove --timing` lists each module as a `prove(<module>)`
  hit or miss.
- The function-level proof cache also stores each function's obligations,
  so an unchanged function's are not rebuilt on a warm proof; a moved or
  reformatted function is re-proven from its statuses as before.

### Fixed
- The assumptions ledger every `fastc prove` prints (#183), and the
  planning of entry checks proven at every call site (#87), looked the
  report up once per obligation, quadratic in program size: 6 s and 0.3 s
  of a warm `fastc prove` at 100K lines. A warm `fastc prove` of the 100K
  fixture after a body edit now takes about 2.5 s on a loaded machine
  instead of 11 s.
