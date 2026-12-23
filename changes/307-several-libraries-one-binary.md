### Changed (stricter)
- Only a library's interface has external linkage in the generated C
  (#307): `main`, and the `pub fn`s at the root of the compiled file
  (with the methods of a root `impl` and the instances of a root generic
  function). Every other function (private ones, those of modules,
  dependencies and the prelude, lifted closures, the constructors of
  enums with payloads) is `static`, emitted as `FC_INTERNAL`. C code that called a private or module function of a
  fastC library by its C name must call a root `pub fn` instead.
- `--emit-header` writes the interface only: the exported functions, the
  constants declared at the root of the file, and the types they need
  (an enum with payloads with its tag type and its payloads' types).
  It no longer declares private functions and prelude functions, nor
  defines types the interface doesn't use.

### Added
- Several fastC libraries in one program (#307). Compiled separately,
  they link into one C, C++ or Rust binary: the prelude's functions
  (`vec__push_i32`, `mem__alloc`) and the runtime's state (`fc_rand_state`)
  are private to each library's object, so they no longer collide. A
  header guards the prelude's and the generated types
  (`#ifndef FC_TYPE_Str`), so one C file can include several libraries'
  headers, and records the compiler version (`FC_PRELUDE_ABI`): headers
  of libraries built by two `fastc` versions don't compile together.
  `tests/multi_library.rs` links two libraries that both use `Vec`, `Str`
  and `rand`, and share private function names, into a C host and a Rust
  host, under AddressSanitizer.

### Documentation
- "Several fastC libraries in one program", and which functions a
  library exports, in the C interop guide (`exposing-api.md`).
