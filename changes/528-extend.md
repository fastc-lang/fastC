`vec::extend` now reserves once and updates the length after copying.
`str::push_str` shares this implementation. The prelude V3 suite checks
the arithmetic for byte, integer and struct elements.
