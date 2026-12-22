### Added
- The verifier models more of the code agents write, so honest programs reach V3 (#273): a call or a safety check on the right of `&&` / `||` runs only where C runs it (`(i < n) && (vec::get(v, i) == c)` proves its bound, `(d != 0) && ((x / d) > k)` its division); a loop condition that calls a function; a name declared again at the same type in another scope; struct field reads (an unknown value each) and struct literals; and the length of a local `Vec` that is only lent to calls, followed through `vec::push`, `vec::pop`, `vec::clear` and the other `vec::` calls that change it.
- Every `Vec` and `Deque` length is known to be at most `isize::MAX`, so `cast(i64, vec::len(v))` keeps its value, and a `ref(Vec[T])` parameter keeps its length next to an `mref` that can't reach it (a `Vec` of another primitive element type) (#273).

### Changed
- A call site whose precondition needs a vector length the function doesn't track names the `mref` parameter that could change it and suggests reading the vector in a helper (#273).
