### Added

- **The verifier models more values without annotations** ([#285](https://github.com/fastc-lang/fastC/issues/285), unreleased, 2.0), so more honest programs reach V3 with no clause added:
  - a direct call to a *transparent* function returns the value of its body: a short, loop-free, non-recursive, non-generic function with no `@ensures` that returns an integer or `bool`, only reads its arguments and calls only other such functions, defined in the caller's own source file or the standard library;
  - the elements of a local integer `Vec` created by `vec::new` or `vec::with_capacity` and changed only through the prelude's value operations (`vec::push`, `vec::set`, `vec::pop`, `vec::clear`, ...) are known exactly; `vec::sort` and the like forget them, and a vector passed by `addrm` to anything else is not tracked;
  - `math::min`, `math::max` and `math::clamp` on integers are their exact values;
  - the integer and `bool` fields of a local struct initialised by a struct literal and never lent by `addrm` are tracked through field and whole assignments.

  Measured with `benchmarks/v3-adoption` (Z3 5.5.0): programs passing V3 after `fastc fix --v3` went from 161 of 330 (49%) to 173 of 330 (52%) on `main`'s corpus (143 to 154 before the fix); the #285 target of 90% is not met, and `benchmarks/v3-adoption/RESULTS.md` lists what still blocks.
