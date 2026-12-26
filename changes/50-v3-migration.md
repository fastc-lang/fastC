### Added
- Preview proven V3 annotations with `fastc migrate`, compare both verdicts, and apply them with `--write`. The command checks the project entry file by default (#50).

### Fixed
- Report failures outside the clause search, including unfinished stubs, in the `passes` field of `fastc fix --v3` (#285).
