# Safe wrappers for C functions

Worked examples for the guide at
[docs.fastc-lang.com/c-interop/safe-wrappers](https://docs.fastc-lang.com/c-interop/safe-wrappers/)
(`documentation/docs/c-interop/safe-wrappers.md`). `crates/fastc/tests/ffi_wrappers.rs`
builds and runs each one in CI.

| File | Wraps | Shows |
|---|---|---|
| `parse_int.fc` | libc `strtoll` | a total wrapper returning `opt(i64)`; input checked before C sees it, a `char **` out-parameter (`endptr`) read back |
| `format_int.fc` + `c/tinyfmt.c` | a small C library with `snprintf` semantics | a caller-supplied buffer, `@requires` on its length, a proven `@ensures` on the returned length |
| `file_io.fc` | libc `fopen` / `fread` / `fwrite` / `fclose` | I/O behind `CapFsRead` / `CapFsWrite`, NULL checks with `null(rawm(FILE))`, `defer` |
| `snprintf.fc` | libc `snprintf` (variadic) | a variadic extern (`...`, since 1.4), a slice buffer whose length precondition is proven at every call; passes V3 |

```bash
fastc compile parse_int.fc -o parse_int.c && cc -std=c11 parse_int.c -o parse_int && ./parse_int
fastc compile format_int.fc -o format_int.c && cc -std=c11 format_int.c c/tinyfmt.c -o format_int && ./format_int
fastc compile file_io.fc -o file_io.c && cc -std=c11 file_io.c -o file_io && ./file_io
fastc compile snprintf.fc -o snprintf.c && cc -std=c11 snprintf.c -o snprintf && ./snprintf
```

`file_io` writes `ffi_wrappers_demo.txt` in the current directory.
