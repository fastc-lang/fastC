### Changed
- An `mref(T)` is accepted where a `ref(T)` is expected, as in C (`T *` to `const T *`): a function that fills `out: mref(Vec[u8])` can call `vec::len(out)` and pass `out` to read-only helpers (#275).
