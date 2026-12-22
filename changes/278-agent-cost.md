### Changed
- `fastc doc <module>` lists one line per function (signature, its `@requires`, the first sentence of its documentation): `fastc doc vec` is 4.6 KB instead of 13.8 KB; `fastc doc vec::get` still shows one function in full (#278).
- `fastc verify --sanitize` runs the tests and `main` without LeakSanitizer unless `ASAN_OPTIONS` is set; it aborted every run under ptrace-based sandboxes such as Codex CLI's (#278).
- The fastC skill's `SKILL.md` is 7.5 KB instead of 11.2 KB: the proof loop, standard library and capability sections moved to its references (`fastc guide loop`, `stdlib` and `caps` print them as before); AGENTS.md and CLAUDE.md say to read the skill or `fastc guide`, not both (#278).

### Fixed
- An undefined `assert` gets the `@assert(...);` statement as its hint instead of "did you mean 'hashset'?", and `printf`, `puts` and `print` point at the `io::` print functions (#278).
