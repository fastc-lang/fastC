### Changed (stricter)
- **Breaking (1.6):** `become` is a hard keyword for guaranteed tail
  calls. Run `fastc fix FILE` to rename old identifiers to `become_2`
  or the next unused suffix. Review cross-file references and compound
  enum names separately (#326, RFC 0024).
