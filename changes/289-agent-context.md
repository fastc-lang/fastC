### Added
- `vec::dispose` (as `str::dispose`), `vec::from_slice` (a slice such as `bytes("..")` copied into a `Vec`), and `math::checked_add_u64`, `checked_mul_u64`, `checked_add_i64`, `checked_mul_i64` returning an `opt` (#289).
- `fastc doc` answers names agents look for that fastC spells differently (`wrapping`, `checked_mul`, `file`, `as_slice`, `u64_max`, ...) with the fastC way (#289).

### Changed
- After a failed compile or `fastc verify`, the hint names the `fastc guide` topic for that failure (`loop` for proofs, `caps`, `stdlib`, `syntax`, `errors`, `tests`) instead of always the overview (#289).

### Fixed
- A generic call takes its type from a `bytes("..")` or `cstr("..")` argument (`vec::from_slice(bytes("abc"))` no longer leaves `T` unbound in the C); `result` outside `@ensures` gets a hint (#289).
