Build-time V3 replay proves that `vec::copy_range`, `vec::clone` and
`vec::concat` return the specified number of elements. Range callers
still have to satisfy `start <= end` and `end <= v.len`.
