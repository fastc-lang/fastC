# Safe wrappers for C functions

fastC can call any C function (see [Calling C](calling-c.md)), but a
C function has none of fastC's guarantees: no contracts, no capability
checks, no bounds checks. The [threat model](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#escape-hatches)
lists FFI as an escape hatch for that reason. This page shows how to
keep that hatch small: declare the C function in one place, call it
from one short wrapper, and give the rest of the program a fastC
function with a capability parameter and contracts.

The four worked examples are complete programs in
[`examples/ffi_wrappers/`](https://github.com/fastc-lang/fastC/tree/main/examples/ffi_wrappers).
CI builds and runs them (`crates/fastc/tests/ffi_wrappers.rs`), checks
their output, and checks that every fastC block on this page is a
verbatim excerpt of one of them.

## What a wrapper does and does not guarantee

A wrapper moves the C function's rules from a comment into code that
fastC checks. It does **not** make the C code safe:

- **The C side is trusted.** fastC does not look inside the C
  function. If `fread` writes more bytes than it was asked to, or a
  library frees memory it shouldn't, no fastC check notices. The C
  compiler, the C library and any third-party library are part of the
  [trusted computing base](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#trusted-computing-base).
- **Contracts are checked on the fastC side only.** A `@requires` on
  the wrapper is checked (or proven) where fastC code calls the
  wrapper. It states what the C function needs, but nothing checks
  that it states *all* of it; that is a review question. A proven
  `@ensures` on the wrapper is a fact about the wrapper's fastC code,
  given whatever value C returned.
- **The capability parameter is enforced for callers, not for C.**
  `fopen` can open any file the process can reach. A wrapper that
  takes `ref(CapFsRead)` means fastC code can only reach that `fopen`
  through a function that holds the capability, which only `main` can
  mint. Any other fastC function that declares its own `extern` can
  call `fopen` with no capability at all; `fastc caps` lists every
  extern function so that a reviewer sees it (see
  [Reviewing wrappers](#reviewing-wrappers)).
- **What C does to memory you pass it is outside the model.** The
  verifier treats an extern call as returning any value of its type and
  does not model writes through the pointers it is given.

## The pattern

1. Declare the C functions in an `extern "C"` block **inside a `mod`**.
   Code outside the module cannot name them (calling one from outside
   is an error; see below). Declare each one `unsafe fn`: every call
   to an extern function needs an `unsafe` block (since 1.4 also for one
   written as plain `fn`, [#167](https://github.com/fastc-lang/fastC/issues/167)),
   and `unsafe fn` says so where the reader looks.
2. Keep the `unsafe` blocks in the module short, and write next to each
   the condition that makes the call safe (`// SAFETY: ...`).
3. Export a `pub fn` that takes plain fastC types (`ref(Str)`,
   `mref(Vec[u8])`, integers), never raw pointers, and returns `opt` or
   `res` where C can fail.
4. If the C function does I/O or touches the outside world, the wrapper
   takes the matching capability (`ref(CapFsRead)`, ...) even though the
   C call itself doesn't need it.
5. State the C function's preconditions that callers must meet as
   `@requires`, and what the wrapper promises as `@ensures`. Check the
   rest (NUL bytes, ranges) inside the wrapper and return `none`.

Calling an extern function from outside its module is rejected:

<!-- doc-test: expect-error "extern function 'strlen' is private to module 'm'" -->
```fastc
mod m {
    extern "C" {
        unsafe fn strlen(s: raw(u8)) -> usize;
    }
}

fn main() -> i32 {
    let n: usize = cast(usize, 0);
    unsafe {
        n = m::strlen(cstr("abc"));
    }
    return cast(i32, n);
}
```

```text
Resolution error: extern function 'strlen' is private to module 'm'
```

Functions of an `extern` block have no `pub`: they are private to the
module that declares the block, like a `fn` without `pub`, and visible
in the modules nested inside it (since 1.4; before, the error was a
confusing `cannot call non-function type void`,
[#177](https://github.com/fastc-lang/fastC/issues/177)). An `extern`
block outside any module declares functions the whole program can call.
The function is still a global symbol in the generated C, so this is a
fastC-level boundary, not a linker-level one.

## Example 1: a total parser over `strtoll`

C's `strtoll` converts text to a `long long`. It skips leading white
space, accepts a `+`, stops silently at the first byte that isn't a
digit, and on overflow returns `LLONG_MAX` or `LLONG_MIN` and sets
`errno`. The wrapper below is **total**: every input gives a defined
answer, `some(value)` or `none`. It hands C only text it has checked,
and reads `strtoll`'s `endptr` out-parameter to make sure C converted
every byte.

```fastc
mod cnum {
    // Private: code outside `mod cnum` cannot name `strtoll`.
    extern "C" {
        // C: long long strtoll(const char *s, char **endptr, int base).
        // A `char **` parameter is declared `mref(rawm(u8))` (since 1.4).
        unsafe fn strtoll(s: rawm(u8), endptr: mref(rawm(u8)), base: i32) -> i64;
    }

    // strtoll's results on overflow (LLONG_MAX / LLONG_MIN). Without
    // `errno` an exact maximum can't be told apart from an overflow, so
    // both are rejected.
    const I64_MAX: i64 = 9223372036854775807;
    const I64_MIN: i64 = ((0 - I64_MAX) - 1);

    /// Parse an optional `-` followed by ASCII digits, the whole text,
    /// into an i64. Anything else (empty, spaces, `+`, trailing bytes,
    /// a NUL byte, a value at or beyond the i64 range) gives `none`.
    pub fn parse_i64(text: ref(Str)) -> opt(i64) {
        let n: usize = str::byte_count(text);
        if (n == cast(usize, 0)) {
            return none(i64);
        }
        // strtoll would skip white space and accept `+`: only `-` or a
        // digit may come first.
        // Missing bytes follow the same rejection path as embedded NUL.
        let first: u8 = unwrap_or(str::get_byte(text, 0), cast(u8, 0));
        if ((first != cast(u8, 45)) && ((first < cast(u8, 48)) || (first > cast(u8, 57)))) {
            return none(i64);
        }
        // Copy into a NUL-terminated buffer for C. A NUL inside the text
        // would end C's string early, so reject it.
        let c: Str = str::make();
        defer {
            str::dispose(addrm(c));
        }
        let i: usize = cast(usize, 0);
        while (i < n) {
            let b: u8 = unwrap_or(str::get_byte(text, i), cast(u8, 0));
            if (b == cast(u8, 0)) {
                return none(i64);
            }
            str::push_byte(addrm(c), b);
            i = (i + cast(usize, 1));
        }
        str::push_byte(addrm(c), cast(u8, 0));
        let start: rawm(u8) = c.data.data;
        let end: rawm(u8) = start;
        let v: i64 = cast(i64, 0);
        let whole: bool = false;
        unsafe {
            // SAFETY: c holds n bytes and a NUL, so strtoll reads only
            // our bytes, and `end` is a char* it may overwrite.
            v = strtoll(start, addrm(end), 10);
            // Converted all n bytes: `end` points at our NUL.
            whole = (end == cast(rawm(u8), addrm(at(start, n))));
        }
        if ((!whole) || ((v == I64_MAX) || (v == I64_MIN))) {
            return none(i64);
        }
        return some(v);
    }
}
```

Notes:

- There is no `@requires`: the wrapper accepts any `Str`, so there is
  nothing for a caller to get wrong. When a C function's precondition
  can be checked cheaply, checking it and returning `none` is usually
  better than pushing it onto every caller.
- **`char **` parameters.** `endptr` is a `char **` in C. fastC passes
  byte pointers to C library functions as `char` pointers, one level
  deep and, since 1.4, two
  ([#175](https://github.com/fastc-lang/fastC/issues/175)): declare a
  `char **` parameter `mref(rawm(u8))` (a pointer that is never NULL)
  or `rawm(rawm(u8))`, and a `const char **` parameter `rawm(raw(u8))`.
  Pass the address of a local, as here, or `null(rawm(rawm(u8)))`
  (since 1.4) when C accepts NULL and you don't need the value.
- `errno` is a C macro and not reachable from fastC, so an overflow
  can't be told apart from a value that is exactly `i64::MAX` or
  `i64::MIN`; the wrapper rejects both. Every other 19-digit value that
  fits is accepted.
- `Str` is not NUL-terminated, so the wrapper copies the bytes into a
  new `Str` with a trailing 0 and frees it with `defer` on every return
  path. A 0 byte inside the text would end C's string early, so it is
  rejected.
- `strtoll` takes `const char *`; the extern declares `rawm(u8)` and
  fastC converts `u8` pointers to `char` pointers at the call.

The program's `main` prints:

```text
"42" 42
"-9007199254740993" -9007199254740993
"999999999999999999" 999999999999999999
"9223372036854775806" 9223372036854775806
"9999999999999999999" none
"12abc" none
" 7" none
"-" none
"" none
```

## Example 2: writing into a caller's buffer

Many C functions write into a buffer the caller provides and trust the
caller to pass its true size. `tf_format_i32` in
[`examples/ffi_wrappers/c/tinyfmt.c`](https://github.com/fastc-lang/fastC/blob/main/examples/ffi_wrappers/c/tinyfmt.c)
stands in for such a library; it has `snprintf`'s contract: it writes at
most `cap` bytes including the terminating NUL, and returns the length
the whole text needs. Since 1.4 fastC can call `snprintf` itself
([#181](https://github.com/fastc-lang/fastC/issues/181)); that is
[Example 4](#example-4-a-variadic-c-function-snprintf). This example
shows the pattern with a library fastC has to prototype.

<!-- doc-test: verdicts -->
```fastc
mod tinyfmt {
    extern "C" {
        // snprintf's contract: writes at most `cap` bytes (with the
        // NUL) and returns the length the whole text needs. `buf` must
        // have room for `cap` bytes; C does not check.
        unsafe fn tf_format_i32(buf: rawm(u8), cap: usize, v: i32) -> i32;
    }

    // The only call into C. Private to `mod tinyfmt`.
    fn raw_format(buf: rawm(u8), cap: usize, v: i32) -> i32 {
        unsafe {
            // SAFETY: format_i32's @requires: buf has at least cap bytes.
            return tf_format_i32(buf, cap, v);
        }
    }

    /// Write `v` in decimal into the first `cap` bytes of `out`,
    /// NUL-terminated, and return the number of bytes before the NUL.
    /// Text that needs more room is cut short, as with snprintf.
    @requires(cap > 0)
    @requires(cap <= out.len)
    @ensures(result < cap)
    pub fn format_i32(out: mref(Vec[u8]), cap: usize, v: i32) -> usize {
        let n: i32 = raw_format(out.data, cap, v);
        if (n < 0) {
            return cast(usize, 0);
        }
        let len: usize = cast(usize, n);
        if (len >= cap) {
            return (cap - cast(usize, 1));
        }
        return len;
    }
}
```

`fastc prove` reports:

```text
tinyfmt__format_i32 requires[0] runtime
tinyfmt__format_i32 requires[1] runtime
tinyfmt__format_i32 ensures[0] proven smt
```

- `@requires(cap <= out.len)` is the C function's length precondition,
  written where callers see it. It reads the `Vec`'s `len` field, which
  the verifier does not model, so it stays a runtime check on entry. It
  is a separate clause from `cap > 0` on purpose: a clause the verifier
  can't model is not assumed, so `@requires((cap > 0) && (cap <= out.len))`
  would leave the `@ensures` unproven (Z3 finds `cap = 0`).
- `@ensures(result < cap)` is **proven**, so at V2 and V3 its runtime
  check is removed from the C. The proof uses only the fastC code after the call:
  whatever `i32` C returns, the clamping makes the result fit. It does not
  depend on the C library keeping its promise; whether C wrote at most
  `cap` bytes is still trusted.
- The whole program passes `fastc prove --level V3`: V3 requires every
  `@ensures` to be proven, and `@requires` entry checks are allowed to
  stay.

`main` formats into a 16-byte buffer with `cap` 16, 4 and 1:

```text
"-2147483647"
"123"
""
```

A caller that passes a `cap` larger than the buffer is stopped before C
runs. Changing the first call to `cap` 32 gives:

```text
fastc: contract violated: PO-7f070a76a7: @requires(cap <= out.len) in tinyfmt::format_i32
```

and the process aborts. Without the wrapper, `snprintf` would have
written past the end of the buffer.

To build the example, compile the C library next to the generated C:

```bash
fastc compile examples/ffi_wrappers/format_int.fc -o format_int.c
cc -std=c11 format_int.c examples/ffi_wrappers/c/tinyfmt.c -o format_int
```

fastC emits its own prototype for `tf_format_i32` from the extern
declaration (system headers already declare libc functions; a
third-party library's header is not included). If that declaration and
the library disagree about a parameter type, neither compiler notices.
Check it by hand: the comment in `tinyfmt.c` names the fastC
declaration it matches.

## Example 3: file I/O behind capabilities

C's stdio can read and write any file. The wrapper module below is the
only code in the program that calls it, and each public function takes
the capability for what it does.

<!-- doc-test: verdicts -->
```fastc
opaque FILE;

mod cfile {
    extern "C" {
        unsafe fn fopen(path: rawm(u8), mode: raw(u8)) -> rawm(FILE);
        unsafe fn fread(buf: rawm(u8), size: usize, n: usize, f: rawm(FILE)) -> usize;
        unsafe fn fwrite(buf: rawm(u8), size: usize, n: usize, f: rawm(FILE)) -> usize;
        unsafe fn fclose(f: rawm(FILE)) -> i32;
    }

    /// `path` plus a NUL, for C. `none` if `path` contains a NUL byte:
    /// C would see a shorter path than the one the caller passed.
    fn c_path(path: ref(Str)) -> opt(Str) {
        let c: Str = str::make();
        let n: usize = str::byte_count(path);
        let i: usize = cast(usize, 0);
        while (i < n) {
            let b: u8 = str::byte_at(path, i);
            if (b == cast(u8, 0)) {
                str::dispose(addrm(c));
                return none(Str);
            }
            str::push_byte(addrm(c), b);
            i = (i + cast(usize, 1));
        }
        str::push_byte(addrm(c), cast(u8, 0));
        return some(c);
    }

    /// Create or truncate `path` and write all of `data`. True when
    /// every byte was written and the file closed cleanly.
    pub fn write_all(_c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool {
        if let some(p) = c_path(path) {
            defer {
                str::dispose(addrm(p));
            }
            let n: usize = str::byte_count(data);
            unsafe {
                let f: rawm(FILE) = fopen(p.data.data, cstr("wb"));
                if (f == null(rawm(FILE))) {
                    return false;
                }
                let written: usize = cast(usize, 0);
                if (n > cast(usize, 0)) {
                    written = fwrite(data.data.data, cast(usize, 1), n, f);
                }
                let closed: i32 = fclose(f);
                return ((written == n) && (closed == 0));
            }
        }
        return false;
    }

    /// Read up to `max` bytes of `path` into the start of `out` and
    /// return how many were read; `none` if the file can't be opened.
    @requires(max <= out.len)
    pub fn read_into(
        _c: ref(CapFsRead),
        path: ref(Str),
        out: mref(Vec[u8]),
        max: usize,
    ) -> opt(usize) {
        if let some(p) = c_path(path) {
            defer {
                str::dispose(addrm(p));
            }
            unsafe {
                let f: rawm(FILE) = fopen(p.data.data, cstr("rb"));
                if (f == null(rawm(FILE))) {
                    return none(usize);
                }
                defer {
                    discard(fclose(f));
                }
                // SAFETY: @requires(max <= out.len): out has max bytes.
                let got: usize = fread(out.data, cast(usize, 1), max, f);
                return some(got);
            }
        }
        return none(usize);
    }
}
```

`fastc prove` reports:

```text
cfile__read_into requires[0] runtime
```

This excerpt has no callers. In the complete `file_io.fc` example,
`read_back` takes `max` from the buffer's current length before each
call. V3 proves both calls satisfy `max <= out.len`. Before indexing,
`print_buffer` rejects any count larger than the buffer. The proof
still assumes `fread` respects the supplied write limit.

Things to notice:

- **NULL.** `fopen` returns NULL on failure, so each wrapper compares
  its result with `null(rawm(FILE))` (since 1.4,
  [#176](https://github.com/fastc-lang/fastC/issues/176); before, the
  guide declared the runtime's internal `fc_rawm_null` helper) and
  turns NULL into `false` or `none`. The comparison needs no `unsafe`;
  it is inside the `unsafe` block here only because `fopen` is.
- **NUL bytes in paths.** A fastC `Str` may contain a 0 byte; C would
  stop at it and open a different, shorter path. `c_path` rejects such
  paths instead of truncating them.
- **Fixed modes.** The mode strings are literals inside the wrapper.
  A wrapper that passed a caller's mode string through would let a
  holder of `CapFsRead` open a file for writing.
- **The capability is unused at runtime.** `_c` is never read. Its job
  is to make callers prove, by type, that they were given the
  capability by `main`.
- **Buffers.** `read_into` writes into the caller's `Vec[u8]`, and
  `@requires(max <= out.len)` keeps `fread` inside it.

`main` writes a file, reads it back, and tries a missing one:

```text
hello from fastC via stdio
26 bytes read back
missing file: none
```

## Example 4: a variadic C function, `snprintf`

Since 1.4 an `extern` block can declare a variadic C function by ending
its parameters with `...` ([Calling C](calling-c.md#variadic-functions)).
This wrapper calls libc's `snprintf` directly. The buffer is a
`slice(u8)`, whose length the verifier knows, so the precondition that
keeps `snprintf` inside the buffer, `cap <= out.len`, is **proven** at
every call rather than checked when the program runs.

<!-- doc-test: verdicts -->
```fastc
mod cfmt {
    extern "C" {
        // C: int snprintf(char *buf, size_t n, const char *fmt, ...).
        // A variadic extern (since 1.4): after `fmt`, an i64 is passed
        // as a C `long long`, which is what `%lld` reads.
        unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;
    }

    // The only call into C. Private to `mod cfmt`.
    @requires(cap > 0)
    @requires(cap <= out.len)
    fn raw_format(out: slice(u8), cap: usize, v: i64) -> i32 {
        unsafe {
            // A raw pointer made from a reference needs `unsafe` (1.5).
            let buf: rawm(u8) = cast(rawm(u8), addrm(at(out, cast(usize, 0))));
            // SAFETY: @requires(cap <= out.len): snprintf writes at
            // most cap bytes, all inside out. "%lld" reads one long long.
            return snprintf(buf, cap, cstr("%lld"), v);
        }
    }

    /// Write `v` in decimal into the first `cap` bytes of `out`,
    /// NUL-terminated, and return the number of bytes before the NUL.
    /// Text that needs more room is cut short.
    @requires(cap > 0)
    @requires(cap <= out.len)
    @ensures(result < cap)
    pub fn format_i64(out: slice(u8), cap: usize, v: i64) -> usize {
        let n: i32 = raw_format(out, cap, v);
        if (n < 0) {
            return cast(usize, 0);
        }
        let len: usize = cast(usize, n);
        if (len >= cap) {
            return (cap - cast(usize, 1));
        }
        return len;
    }
}
```

`fastc prove` reports, for the module on its own:

```text
cfmt__raw_format requires[0] runtime
cfmt__raw_format requires[1] runtime
cfmt__format_i64 requires[0] runtime
cfmt__format_i64 requires[1] runtime
cfmt__format_i64 ensures[0] proven smt
cfmt::format_i64::call0->cfmt::raw_format call_site[0] proven interval
cfmt::format_i64::call1->cfmt::raw_format call_site[1] proven smt
```

The `@requires` clauses are entry checks with no caller yet. In the
whole example (`examples/ffi_wrappers/snprintf.fc`), `main` calls
`format_i64` three times, and every call-site obligation is proven, so
`fastc prove` lists each `@requires` as "proven at every call site
(entry check removed)" and `fastc prove --level V3` passes:

```text
PO-08231c5856  cfmt::format_i64              requires  cap <= out.len              proven at every call site (entry check removed)
PO-c94c78ce0a  main::call1->cfmt::format_i64 call_site cast(usize, 16) <= buf.len  proven (interval)
PO-847bd2818f  cfmt::format_i64::call1->cfmt::raw_format call_site cap <= out.len  proven (smt)
```

- **The `...`.** `snprintf`'s fixed parameters are declared as usual;
  `v` goes through the `...`. fastC passes an `i64` as `long long` on
  every target (the generated C reads
  `snprintf(((char*)buf), cap, ..."%lld"..., ((long long)v))`), so
  `%lld` is the right conversion on Linux, macOS and Windows alike, and
  the C compiler checks the literal format against it.
- **The buffer is a slice.** `main` passes
  `let buf: slice(u8) = bytes("................");`, a writable 16-byte
  static buffer whose length the verifier knows, with `cap` 16, 4 and 1.
  Each call's `cap <= out.len` is proven, so is `raw_format`'s, and at
  V2 and V3 the entry checks of both functions are removed.
- **`raw_format` is separate** because the verifier doesn't model a
  function body that takes an address (`addrm`) or contains `unsafe`.
  Keeping that in a small private function lets it prove
  `format_i64`'s `@ensures(result < cap)` (Z3, from the clamping code)
  and the bounds check on `at(out, 0)`.
- **What stays trusted:** that libc's `snprintf` writes at most `cap`
  bytes and that the format matches the arguments. A wrong format is
  undefined behaviour in C, outside fastC's guarantees.

The program prints:

```text
"-90071992547409"
"123"
""
```

## Ownership: who frees what

Every pointer that crosses the boundary needs an owner, and the
wrapper is the place to decide it.

| Resource | Allocated by | Freed by | In the examples |
|---|---|---|---|
| NUL-terminated copy of a `Str` | the wrapper (`str::make`, `str::push_byte`) | the wrapper, `str::dispose` in a `defer` | `parse_i64`, `c_path` |
| A C handle (`FILE *`) | C (`fopen`) | the wrapper, with the library's own release function (`fclose`), on every path | `read_into` uses `defer`; `write_all` closes explicitly to check `fclose`'s result |
| The caller's buffer | the caller | the caller (`vec::release`; a `bytes(...)` buffer is static and never freed) | `format_i32`, `read_into`, `format_i64` |
| Memory a C function returns | C | with the function the library documents for it, never with a different allocator | none here |
| Static C data (`strerror`'s text) | C | never | none here |

Rules that keep this manageable:

- Don't let a C handle or a C-owned pointer escape the module. Return
  copies (`Str`, `Vec[u8]`) or plain values.
- Use `defer` right after acquiring something, so early returns release
  it. A `defer` runs when its enclosing block exits, including through
  `return`.
- When C's release function reports an error you care about (`fclose`
  flushes buffered writes), call it explicitly and check the result, as
  `write_all` does.

## Reviewing wrappers

### Checklist

- [ ] The extern block is inside a `mod`, and every function in it is
      `unsafe fn`.
- [ ] Each extern declaration matches the C prototype: argument and
      return types, `const`, and integer widths (`long` is 32 bits on
      some platforms; prefer `long long` / `int64_t` functions).
- [ ] No public function takes or returns a raw pointer.
- [ ] Every `unsafe` block is short and has a `// SAFETY:` comment
      naming the `@requires` or the check that makes it safe.
- [ ] Every precondition in the C function's documentation is either a
      `@requires` on the wrapper or checked in the wrapper.
- [ ] Every pointer C receives points to memory of at least the size C
      is told; every string C receives is NUL-terminated and contains no
      earlier NUL.
- [ ] Every failure C can report (NULL, negative return, short count)
      becomes `none` / `err` / `false`. NULL is tested with
      `p == null(rawm(T))`.
- [ ] Every call to a variadic function (`...`) passes arguments whose
      types match its format string (see the table in
      [Calling C](calling-c.md#variadic-functions)), and the format is
      a literal inside the wrapper, never a caller's string.
- [ ] Every resource is released on every path; the table above has a
      row for it.
- [ ] Each wrapper that lets C touch files, the network, processes,
      time, randomness or the environment takes the matching
      capability, and does not let a caller widen what it can do (modes,
      flags, paths outside what the function promises).
- [ ] `fastc caps` shows exactly the extern functions you expect.

### What the tools show

`fastc caps` lists, per package, the functions that take capabilities
and **every extern function declared**:

```bash
fastc caps examples/ffi_wrappers/file_io.fc --output-format markdown
```

```text
# Capability report

- package file_io (root): CapFsRead (1 fn), CapFsWrite (1 fn), FFI (4 extern)

## file_io

| Function | Public | Capabilities |
|---|---|---|
| `cfile::read_into` | yes | CapFsRead |
| `cfile::write_all` | yes | CapFsWrite |

Extern (FFI) functions: `cfile::fclose`, `cfile::fopen`, `cfile::fread`, `cfile::fwrite`
```

The JSON form (the default) has the same list under `"ffi"`. With a
baseline (`fastc caps -o caps.baseline.json`, see
[SBOM & capabilities](../cli/sbom-caps.md)), `--per-function` flags a
newly declared extern function. Adding
`unsafe fn remove(path: rawm(u8)) -> i32;` to the block above gives:

```text
New capability grants versus caps.baseline.json:
  package file_io: fn cfile::remove +FFI
Review them; if intended, update the baseline with `fastc caps -o caps.baseline.json`.
```

and exit status 1. Without `--per-function` the baseline records FFI
once per package, so a new extern function in a package that already
had one passes.

`fastc review` and `fastc explain` show each wrapper's capabilities and
contracts with their proof status. For `format_i32`, `fastc review`
prints:

```text
- Capabilities: none
- Verification level: V2; at V3: passes
- Requires:
  - `@requires(cap > 0)`: PO-209592c955, runtime
  - `@requires(cap <= out.len)`: PO-7f070a76a7, runtime
- Ensures:
  - `@ensures(result < cap)`: PO-c854b5e498, proven (smt)
```

Neither `fastc review`, `fastc explain` nor the per-build `caps.json`
(`fastc compile --caps-output`) lists extern functions or says which
functions contain `unsafe` blocks or call C. `cfile::read_into` appears
there as a function with `CapFsRead` and one `@requires`, and nothing
says it calls `fopen`
([#178](https://github.com/fastc-lang/fastC/issues/178)). Until that
changes, use `fastc caps` for the extern list, and search for `unsafe`
when reviewing.

## See also

- [Calling C](calling-c.md): extern blocks, type mappings
- [Unsafe code](../language/unsafe.md)
- [Capabilities](../language/capabilities.md)
- [Contracts](../language/contracts.md)
- [`THREAT_MODEL.md`](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md): escape hatches and the trusted computing base
