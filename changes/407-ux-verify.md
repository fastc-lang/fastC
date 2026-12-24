### Added
- `fastc verify -- ARGS...` passes arguments to main. `fastc run --level` selects the verification level for the build.
- The MCP server exposes `verify` for project reports and `guide` for topic text.

### Changed
- Without a file argument, `fastc fix`, `fastc fmt` and `fastc fmt --check` select the project's `.fc` files recursively under `src/`.

### Fixed
- `fastc verify` runs the correct executable when a comment edit or level change leaves the generated C unchanged.
