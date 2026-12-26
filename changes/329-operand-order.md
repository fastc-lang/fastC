### Fixed

Fixed a false proof when a later call mutated a variable read by an
earlier operand. For example, `x + reset(addrm(x))` uses the original
value of `x`, as do earlier by-value arguments to a function call.
The C backend also captures the lower bound of a sub-slice before an
upper-bound call can change it.
