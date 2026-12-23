### Changed (stricter)
- Signed `+ - *`, negation, `/`, `%` and shifts in an `unsafe` block are
  checked as in safe code (#336). Before, they were emitted unchecked
  without `-fwrapv`, so an overflow there was undefined behaviour in C.
  `unsafe` still turns off the bounds check of `at()`.

### Added
- `FC_CUSTOM_ALLOC` (#336): compiled with `-DFC_CUSTOM_ALLOC`, the
  generated C sends every allocation of the runtime and the prelude
  through the program's `fc_custom_malloc`, `fc_custom_realloc` and
  `fc_custom_free`. `docs/reference/runtime.md` documented the macro, but
  nothing implemented it, and the prelude called `malloc` directly; now
  the runtime and the prelude allocate only through `fc_malloc`,
  `fc_realloc` and `fc_free`.

### Documentation
- The runtime reference describes the allocator hook as implemented, and
  no longer reproduces an outdated copy of the header. The `unsafe` guide
  says which checks `unsafe` keeps. A soundness-record entry.
