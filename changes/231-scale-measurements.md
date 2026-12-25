### Fixed
- Scale benchmarks report failures even when both builds fail on the unedited fixture. Windows can measure wall time for `check` and `prove` edits, and `equiv.py` now leaves existing files under `--work` alone (#231).
