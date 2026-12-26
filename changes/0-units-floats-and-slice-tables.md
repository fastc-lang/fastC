### Fixed
- `fastc build --cc` of a program that uses floats: the translation units of a dev build were cut at offsets shifted by the floating-point checks inserted at the top of the C, so every unit was garbled and the build failed. The units are now cut after the insertion.
- A constant table of slices (`const T: arr(slice(u8), N) = [bytes("a"), ...]`) is valid ISO C: each element is a brace initializer, where it was a compound literal that `-Wpedantic` and MSVC reject in a static initializer.
