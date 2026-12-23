### Fixed
- `toml::find_int` reads TOML base-10 integers with underscores and a leading `+`, and returns `fallback` for `0x` / `0o` / `0b` prefixes or malformed underscores instead of returning the leading digits (#391).
