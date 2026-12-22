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
- At release, `python3 scripts/changelog.py assemble <version> <date>` folds every fragment into a new `## [<version>] - <date>` section of `CHANGELOG.md` (sections in the order above, fragments sorted by name) and deletes them. `python3 scripts/changelog.py check` validates fragments; CI runs it.
