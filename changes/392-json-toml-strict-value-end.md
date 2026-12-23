### Fixed
- `json::find_int`, `toml::find_int` and `toml::find_bool` return the fallback for values such as `1.5`, `1e3` or `trueish` instead of their leading digits or word (#392).
