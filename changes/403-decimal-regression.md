### Added
- Test the decimal accumulator from #403 on native C compilers: `4294967295` fits a `u32`, while `4294967296` traps on addition and `5000000000` traps on multiplication.
