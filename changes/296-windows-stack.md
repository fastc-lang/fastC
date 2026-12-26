### Added
- `fastc stack` and `@stack` support the Windows x64 Clang analysis profile.
  Unresolved calls, including Windows startup helpers in the `main` wrapper,
  keep their bounds unknown (#296).
