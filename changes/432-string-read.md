### Fixed
- Prove `str::byte_at` against its index bound when building the prelude. A caller that proves `i < s.len` can now meet `@panics(never)`; V3 reports an unproven index at the call site (#432).

### Added
- `str::get_byte(s, i)` returns `none` for an out-of-range index and `some(byte)` otherwise.
