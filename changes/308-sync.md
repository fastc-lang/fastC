### Added
- `fs::write_bytes_sync` and `fs::append_bytes_sync` request file synchronization before closing under `CapFsWrite` (#308 A.4). The parent directory is not synced.
