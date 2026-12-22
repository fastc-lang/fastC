### Added
- `fastc build --keep-checks` and `[build] kept_checks = true` retain proven guards in generated C without changing verification verdicts (#335).

### Changed
- Release builds request target-specific C compiler and linker hardening by default. Set `hardening = false` under `[build]` to opt out (#335).
