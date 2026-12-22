# Changelog fragments

Every pull request adds **one file** here instead of editing `CHANGELOG.md`, so parallel PRs never conflict on the changelog.

- Name: `<issue-or-pr-number>-<short-slug>.md`, e.g. `245-v3-no-runtime-traps.md`.
- Content: one or more sections with the same headings `CHANGELOG.md` uses, each followed by its bullet points:

  ```markdown
  ### Added
  - `fastc verify` runs check, prove, build and test in one call (#255).

  ### Changed (stricter)
  - ...
  ```

  Allowed headings: `Added`, `Changed`, `Changed (stricter)`, `Fixed`, `Documentation`, `Security`, `Removed`.
- Wording: a verification claim names its outcome and its scope, not just "verified", "safe" or "proven". Say what a reader can now rely on and where it stops ("a proven `@ensures` holds on every return, so callers can rely on it", "no known use-after-free in safe code (`unsafe` and FFI excluded)"), and mark anything not yet in a release as unreleased or planned. The reference is [What proofs guarantee](../documentation/docs/language/what-proofs-guarantee.md); release notes are assembled from these fragments, so this is where the wording is set.
- At release, `python3 scripts/changelog.py assemble <version> <date>` folds every fragment into a new `## [<version>] - <date>` section of `CHANGELOG.md` (sections in the order above, fragments sorted by name) and deletes them. `python3 scripts/changelog.py check` validates fragments; CI runs it.
