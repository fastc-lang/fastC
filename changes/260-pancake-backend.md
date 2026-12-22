### Added
- Pancake backend (since 1.6, milestone M0 of #234; `docs/backends.md`).
  `fastc compile --emit pancake`, `fastc build --backend pancake` and
  `fastc run --backend pancake` compile programs in the verified core:
  every integer width with fastC's trap and wrap rules, `bool`, control
  flow, calls and recursion, and contracts checked at runtime as at V1.
  The output goes to
  [Pancake](https://github.com/CakeML/cakeml/tree/master/pancake), whose
  compiler (the CakeML backend) is proven correct in HOL4 down to machine
  code. For such programs gcc and
  clang no longer compile the program's own code. The step from fastC to
  Pancake lowers from VIR, so the formal semantics and the backend share
  one IR. It is tested, not yet proven. A program outside the core is an
  error naming the construct.
  - Division, remainder and checked 64-bit multiplication are Pancake
    routines, since Pancake has no `Div` or `Mod`. 16-bit loads and stores
    are routines too, kept for the memory stage.
  - Traps, contract failures and I/O (`io::print_int`, `io::print_i64`,
    `io::put_char`, `io::read_int`, `io::read_i64`) cross a small FFI
    boundary, whose C stubs call the same runtime functions as the C
    backend.
  - `scripts/install-pancake.sh` installs the pinned CakeML release
    (v3757) after checking its SHA-256.
  - `tests/pancake_backend.rs` and the soundness generator compare both
    backends on stdout, exit code, and trap or not, over the 22 examples
    in the core and every operation at every width; a CI job runs them.
  - `benchmarks/pancake/` measures runtime against gcc `-O2`.
  - The new diagnostic is `fastc::backend` (`E_BACKEND` in JSON).
- `formal-hol4/` (since 1.6, milestone M1 of #234): VIR's syntax and
  integer model in HOL4, ported from the Rocq development of #240, with
  the closure theorems (every operation on in-range values gives an
  in-range result, at both widths of `usize`) and `eval.rs`'s unit tests
  by evaluation. It is built against the Poly/ML and HOL4 versions of the
  pinned CakeML release, by `formal-hol4/check.sh` and the `formal-hol4`
  workflow, with no `cheat`.
