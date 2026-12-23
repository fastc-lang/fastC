### Added
- `math::floor`, `math::ceil`, `math::round`, `math::trunc` and
  `math::fmod` on `f64` (#308), through the C library, with IEEE
  semantics (a NaN argument gives NaN, no trap) and `@ensures` that allow
  for NaN. A program that uses them links with `-lm` (`fastc build --cc`
  and `fastc run` already pass it).
- `--cache-dir <dir>` on every command (#308): the proof caches go to
  `<dir>`, as with `FASTC_CACHE_DIR`, which it overrides. With
  `fastc build -o <out> --cache-dir <dir>` a build driven by another build
  system writes nothing into the project directory
  (`docs/cli/cache.md`).
- A warning from `fastc build` and `fastc run` for a spec file named after
  a prelude module (`specs/base64.fcs`, #308): `@implements(base64::f)`
  names the spec, but `base64::f` in code is the prelude's.

### Changed (stricter)
- A `case` with no statements is an error (#308). Cases do not fall
  through, so `case 2: case 3: { ... }` ran nothing for 2, silently. Write
  `case 2: {}` for a case that does nothing on purpose.

### Fixed
- A function with an `@ensures` and a `return` in more than one case of a
  `switch` emitted C that declared `__ensures_result` once per case in the
  switch's scope, which C compilers reject (#308). A case whose C declares
  anything (a `let` too, which C11 does not allow right after a label) is
  now a block of its own.
- `@ensures(result == result)` on an `f64`, and any other comparison of
  a float with itself, is no longer reported as a tautology (MC003), nor
  proven and its check removed: it is false for NaN (#308). The
  syntactic tier's shape rules (`x == x`, `(x + 0) == x`) now hold only
  for operands known to be integers or `bool`s.
- `extern "C"` declarations of libm functions (`fmod`, `floor`) compile:
  the runtime header includes `<math.h>` (#308).
- `///` doc comments are allowed inside an `extern "C"` block (#308).
- The hint for a reserved word used as a name (`err` as a field, `bytes`
  or `opaque` as a parameter) no longer suggests a `let`, and lists
  `bytes` and `opaque` (#308).

### Documentation
- Slices are writable views (#308): `at(s, i) = v;` stores through a
  `slice(T)` in safe code, with the bounds check, and a `const` slice or
  a `ref(slice(T))` fixes the slice, not its elements (`docs/language.md`).
- `case` labels do not fall through, and an empty case is an error
  (`docs/language.md`, the control-flow guide).
