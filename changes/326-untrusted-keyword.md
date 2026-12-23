### Changed
- `untrusted` is a reserved keyword in 1.6 (unreleased, #326). This is
  breaking for identifiers named `untrusted`. Run `fastc fix FILE` to
  rename them to `untrusted_2` or the next unused suffix in that file.
  The type syntax `untrusted(T)` is unchanged.
