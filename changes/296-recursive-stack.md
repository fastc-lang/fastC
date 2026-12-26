`fastc stack` and `@stack` can bound direct recursion when termination
is proven with a decreasing `u8`, `u16` or `u32` parameter. The bound
reserves one frame for every possible value, including zero (#296).
