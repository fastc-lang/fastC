### Fixed
- Compiler diagnostics suggest corrections for module imports, shadowed modules, declarations, return types, arrays and raw pointers. Single-file checks report missing module paths. A misspelt module, module function or variant gets a did-you-mean over the 1.6 prelude modules too (`utf61` -> `utf16`, `pritnln` -> `io::println`), and a type passed to an unknown call names the builtins that take a type (`bitcast(i32, x)` -> `bit_cast(T, x)`).
- `fastc fix` groups mixed operators using C precedence and rechecks edits before formatting.
- `fastc add` and project builds reject dependency names that conflict with prelude modules.
