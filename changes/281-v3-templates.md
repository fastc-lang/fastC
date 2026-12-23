### Added
- `fastc new --template parser|out-param|state-machine` (#281): starter
  programs that pass `fastc verify --level V3` as written, with tests, in
  the shapes agents write (a parser over `ref(Vec[u8])` with a cursor, an
  `mref(Vec)` out-parameter, a state struct with a transition function).
  `--print` prints one instead of creating a project; `--build` picks
  the build system. The skill points to them; copies are in
  `examples/templates/`.
