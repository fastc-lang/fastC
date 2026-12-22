### Added
- Fix-its and hints for the first errors agents hit most in the #281
  transcripts: a call in `@assert` has a fix-it (`fastc fix` binds it to
  a local, `let got = f(x);`, and asserts over that); a value passed where
  `ref(T)` / `mref(T)` is expected says `addr(x)` / `addrm(x)`; a function
  over the 60-line limit says how many lines to move into a helper (a
  `test "name"` block is named as such and told to split); `fastc verify`
  says when the check errors have fix-its (`fastc fix src/main.fc`
  applies them); `fastc prove` accepts `--unresolved`, like `fastc
  obligations`.
