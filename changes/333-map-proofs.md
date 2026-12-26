### Added
- V3 can prove size changes, membership after insertion and absence after removal for local `HashMap`s with integer keys. It tracks the most recently updated key and distinguishes success from allocation failure in `try_insert` (#333).
