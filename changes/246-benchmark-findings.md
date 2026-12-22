### Added
- `vec::set(v, i, x)` and `vec::replace(v, i, x) -> T` (#250; since 1.6
  (unreleased)), both with `@requires(i < (deref(v)).len)`. `set`
  overwrites an element; for an element type that owns memory it is
  rejected (the old element would leak) with a hint to use `replace`,
  which moves the new element in and returns the old one to be released.

### Fixed
- An unknown escape in a string literal (`"\xff"`) is a parse error
  naming it and listing the supported escapes (`\n`, `\r`, `\t`, `\0`,
  `\\`, `\"`), instead of being kept as its two characters, so
  `bytes("\xff")` was four bytes (#246; since 1.6 (unreleased)). A
  backslash meant literally, as in a regex pattern, is written `\\`.
- The Power of 10 rules run on every function of the program, including
  those in module files loaded with `mod name;` and in inline `mod`
  bodies, named by their path (`util::parse`); `fastc build` and
  `fastc check` checked only the entry file's top-level functions (#249;
  since 1.6 (unreleased)). A project whose module files break a rule
  (a function over 60 lines, say) now fails to build.
