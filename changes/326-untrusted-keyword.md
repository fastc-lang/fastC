### Changed (stricter)
- **Breaking:** `untrusted` is a hard keyword since 1.6 (unreleased;
  owner decision, #326, RFC 0025), so it can no longer be a name. A
  name spelled `untrusted` is a parse error whose hint says to rename
  it; `fastc fix FILE` renames it to `untrusted_2` (or the next unused
  suffix) in that file, leaving `untrusted(T)` types alone. The rename
  is per file: a module, function or field named `untrusted` that other
  files use must be renamed there too.
