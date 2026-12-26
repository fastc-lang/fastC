# Porting a C utility: `wc`

This guide ports a small, classic C program to fastC end to end: the
`wc` word counter. It covers where capabilities enter, which contracts
are worth writing (and one that caught a real bug during the port), how
errors map, how to build it with `fastc build`, and how the port's
output compares with the C original.

The complete sources are in
[`examples/porting/wc/`](https://github.com/fastc-lang/fastC/tree/main/examples/porting/wc):
`wc.c` (the C original), `src/main.fc` with `fastc.toml` (the port) and
`fixtures/` (the test inputs). The integration test
`crates/fastc/tests/porting_wc.rs` builds both, runs them on every
fixture and fails if stdout, stderr or the exit status differ.

## The C original

`wc` counts lines, words and bytes, in the style of Unix `wc` and the
word-counting program in section 1.5.4 of Kernighan and Ritchie. With no
arguments it reads standard input; with file arguments it prints one
line per file and a `total` line when there is more than one. A file
that cannot be opened is reported with `perror` and makes the exit
status 1.

```c
/*
 * wc.c - count lines, words and bytes, in the style of the classic
 * Unix wc and the K&R "word counting" program (section 1.5.4).
 *
 * Usage: wc [FILE...]
 *   With no FILE, reads standard input. Prints "lines words bytes"
 *   in 7-wide columns, followed by the file name. With more than one
 *   FILE, also prints a "total" line. A file that cannot be opened is
 *   reported on stderr with perror() and makes the exit status 1.
 *
 * A word is a maximal run of bytes that are not space, tab or newline.
 *
 * This is the reference implementation for the fastC port in
 * src/main.fc. SPDX-License-Identifier: MIT
 */
#include <stdio.h>

struct counts {
    long lines;
    long words;
    long bytes;
    int in_word;
};

static void step(struct counts *c, int ch)
{
    c->bytes++;
    if (ch == '\n')
        c->lines++;
    if (ch == ' ' || ch == '\n' || ch == '\t') {
        c->in_word = 0;
    } else if (!c->in_word) {
        c->in_word = 1;
        c->words++;
    }
}

static struct counts count_stream(FILE *f)
{
    struct counts c = {0, 0, 0, 0};
    int ch;
    while ((ch = getc(f)) != EOF)
        step(&c, ch);
    return c;
}

static void report(struct counts c, const char *name)
{
    if (name)
        printf("%7ld %7ld %7ld %s\n", c.lines, c.words, c.bytes, name);
    else
        printf("%7ld %7ld %7ld\n", c.lines, c.words, c.bytes);
}

int main(int argc, char **argv)
{
    struct counts total = {0, 0, 0, 0};
    int status = 0;
    int i;

    if (argc < 2) {
        report(count_stream(stdin), NULL);
        return 0;
    }
    for (i = 1; i < argc; i++) {
        FILE *f = fopen(argv[i], "rb");
        struct counts c;
        if (f == NULL) {
            perror(argv[i]);
            status = 1;
            continue;
        }
        c = count_stream(f);
        fclose(f);
        report(c, argv[i]);
        total.lines += c.lines;
        total.words += c.words;
        total.bytes += c.bytes;
    }
    if (argc > 2)
        report(total, "total");
    return status;
}
```

## How the C maps to fastC

| C | fastC | Notes |
|---|---|---|
| `long` counters | `i64` | Saturating addition and an explicit size check for stdin |
| `struct counts *c` mutated in place | `Counts` passed and returned by value | `step` is a pure function of its inputs |
| `int ch` with `EOF` | `i32`, loop `while (ch >= 0)` | `step` has `@requires(ch >= 0)`: EOF must never reach it |
| `argc`, `argv[i]` | `cli::count()`, `cli::arg_at(i)` | `raw(u8)` C strings |
| `getc(stdin)` | `io::read_byte()` | Returns -1 at end of input, like `getchar`; no capability |
| `fopen`, `getc`, `fclose` on a named file | `fs::read_bytes_max(rd, path, limit)` | Needs `CapFsRead`; returns `opt(Vec[u8])` |
| `f == NULL` check | `if let data = unwrap_checked(...)` | The failure is a value `main` must handle |
| `perror(argv[i])` | `io::eprint` and `fs::error_message(fs::last_error())` | Same wording as `perror` for the common errors |
| `printf("%7ld ...")` | `print_col`: padding plus `io::print_i64` | No formatted printing in the prelude |

Up to 1.1 the prelude could not read a file, read bytes from stdin or
write to stderr, so the 1.0 version of this port declared `fopen`,
`getc`, `getchar`, `fclose`, `access` and `perror` in an `extern "C"`
block. The prelude has since gained `fs::read_bytes`, `io::read_byte`
and `io::eprint` ([#66](https://github.com/fastc-lang/fastC/issues/66),
[#73](https://github.com/fastc-lang/fastC/issues/73)), and the port now
has no `extern` and no `unsafe`.

## The fastC port

```fastc
// wc - count lines, words and bytes. The fastC port of ../wc.c,
// described in documentation/docs/examples/porting-c-utility.md.

use io::print_i64;
use io::put_char;
use io::println;
use caps::init;

struct Counts {
    lines: i64,
    words: i64,
    nbytes: i64,
    in_word: bool,
}

fn zero() -> Counts {
    return Counts {
        lines: cast(i64, 0),
        words: cast(i64, 0),
        nbytes: cast(i64, 0),
        in_word: false,
    };
}

// One input byte. `ch` must be a byte value, never EOF (-1).
@requires(ch >= 0)
@requires(ch <= 255)
fn step(c: Counts, ch: i32) -> Counts {
    let n: Counts = c;
    n.nbytes = math::add_sat_i64(n.nbytes, 1);
    if (ch == 10) {
        n.lines = math::add_sat_i64(n.lines, 1);
    }
    if (((ch == 32) || (ch == 10)) || (ch == 9)) {
        n.in_word = false;
    } else if (!n.in_word) {
        n.in_word = true;
        n.words = math::add_sat_i64(n.words, 1);
    }
    return n;
}

fn count_stdin() -> opt(Counts) {
    let c: Counts = zero();
    let ch: i32 = io::read_byte();
    while (ch >= 0) {
        if (c.nbytes == 9223372036854775807) {
            return none(Counts);
        }
        c = step(c, ch);
        ch = io::read_byte();
    }
    return some(c);
}

fn count_bytes(data: ref(Vec[u8])) -> Counts {
    let c: Counts = zero();
    let i: usize = cast(usize, 0);
    while (i < vec::len(data)) {
        c = step(c, cast(i32, vec::get(data, i)));
        i = (i + cast(usize, 1));
    }
    return c;
}

// Counts one named file; none if it cannot be read, after reporting
// why on stderr the way perror does. fs::read_bytes needs the
// CapFsRead capability, so "reads files" is part of the signature.
fn count_file(rd: ref(CapFsRead), path: raw(u8)) -> opt(Counts) {
    let name: Str = str::from_cstr(path);
    // Up to 1 GiB; the C original streams, the port reads whole files.
    let read: opt(Vec[u8]) = fs::read_bytes_max(rd, addr(name), cast(usize, 1073741824));
    str::dispose(addrm(name));
    if let some(data) = read {
        let c: Counts = count_bytes(addr(data));
        vec::release(addrm(data));
        return some(c);
    }
    io::eprint(path);
    io::eprint(cstr(": "));
    io::eprintln(fs::error_message(fs::last_error()));
    return none(Counts);
}

// Number of decimal digits in a non-negative count.
@requires(n >= 0)
@ensures(result >= 1)
@ensures(result <= 19)
fn digits(n: i64) -> i32 {
    let d: i32 = 1;
    let rest: i64 = (n / cast(i64, 10));
    @invariant((d >= 1) && (d <= 19))
    while ((rest > 0) && (d < 19)) {
        d = (d + 1);
        rest = (rest / cast(i64, 10));
    }
    return d;
}

// printf("%7ld", n) for a non-negative n.
@requires(n >= 0)
fn print_col(n: i64) -> void {
    let pad: i32 = (7 - digits(n));
    while (pad > 0) {
        put_char(32);
        pad = (pad - 1);
    }
    print_i64(n);
}

fn print_counts(c: Counts) -> bool {
    let lines = c.lines;
    let words = c.words;
    let size = c.nbytes;
    if ((lines < 0) || (words < 0) || (size < 0)) {
        return false;
    }
    print_col(lines);
    put_char(32);
    print_col(words);
    put_char(32);
    print_col(size);
    return true;
}

fn add(a: Counts, b: Counts) -> Counts {
    return Counts {
        lines: math::add_sat_i64(a.lines, b.lines),
        words: math::add_sat_i64(a.words, b.words),
        nbytes: math::add_sat_i64(a.nbytes, b.nbytes),
        in_word: false,
    };
}

fn main() -> i32 {
    let caps: Caps = init();
    let argc: i32 = cli::count();
    if (argc < 2) {
        if let some(input) = count_stdin() {
            if (print_counts(input)) {
                put_char(10);
                return 0;
            }
        }
        io::eprintln(cstr("wc: count out of range"));
        return 1;
    }
    let total: Counts = zero();
    let status: i32 = 0;
    let i: i32 = 1;
    while (i < argc) {
        let path: raw(u8) = cli::arg_at(i);
        if let some(c) = count_file(addr(caps.fs_read), path) {
            if (!print_counts(c)) {
                io::eprintln(cstr("wc: count out of range"));
                return 1;
            }
            put_char(32);
            println(path);
            total = add(total, c);
        } else {
            status = 1;
        }
        i = (i + 1);
    }
    if (argc > 2) {
        if (!print_counts(total)) {
            io::eprintln(cstr("wc: count out of range"));
            return 1;
        }
        put_char(32);
        println(cstr("total"));
    }
    return status;
}
```

### Capabilities, threaded from `main`

`main` is the only function that can mint capabilities
(`caps::init()`), and it hands `CapFsRead` to the one function that
opens files: `count_file(rd: ref(CapFsRead), path: raw(u8))`. The
counting logic (`step`, `count_bytes`), the formatting (`digits`,
`print_col`) and the totals (`add`) take no capability. A reviewer can see that from the
signatures alone, or ask the compiler:

```bash
fastc compile src/main.fc -o /tmp/wc.c --caps-output=caps.json
```

```json
{
  "schema": "fastc.caps.v1",
  "functions": [
    {"name": "zero", "caps": []},
    {"name": "step", "caps": []},
    {"name": "count_stdin", "caps": []},
    {"name": "count_bytes", "caps": []},
    {"name": "count_file", "caps": ["CapFsRead"]},
    {"name": "digits", "caps": []},
    {"name": "print_col", "caps": []},
    {"name": "print_counts", "caps": []},
    {"name": "add", "caps": []},
    {"name": "main", "caps": []}
  ],
  "summary": {
    "total_functions": 10,
    "capability_using": 1,
    "capabilities_seen": ["CapFsRead"]
  }
}
```

The capability is enforced, not a convention: `count_file` reads the
file with `fs::read_bytes_max`, which takes a `ref(CapFsRead)`. Delete
the parameter and the call no longer type-checks, and no function
without the capability can obtain one (only `main` may call
`caps::init()`). In the 1.0 port, which read files through `extern`
`fopen`, the parameter was only a label that the compiler did not check.

**Standard input and output are ambient.** `count_stdin` reads stdin
with `io::read_byte()` and errors go to stderr through `io::eprint`,
neither with a capability, as `io::println` and `io::read_int` never
needed one. The standard streams are connected by whoever starts the
program, so using them reaches nothing the caller did not hand over;
files, directories, the network and child processes are what the
capabilities gate (see
[Capabilities](../language/capabilities.md#standard-streams)).

`main` itself lists no capabilities in `caps.json`: the report lists
capability *parameters*, and `main` creates its capabilities instead of
receiving them.

### Contracts, and the one that caught a bug

The port has six contract clauses on three functions:

```bash
fastc explain src/main.fc | jq -c '.functions[] | select(.requires != [] or .ensures != []) | {name, requires, ensures}'
```

```json
{"name":"step","requires":["(ch >= 0)","(ch <= 255)"],"ensures":[]}
{"name":"digits","requires":["(n >= 0)"],"ensures":["(result >= 1)","(result <= 19)"]}
{"name":"print_col","requires":["(n >= 0)"],"ensures":[]}
```

`step` accepts only byte values. The first draft of the stdin loop read
the next character and then counted it, testing for EOF only at the top
of the next iteration, so EOF (`-1`) was counted as one more byte. This
is the minimal form of that draft:

<!-- doc-test: run-stderr traps -->
```fastc
struct Counts {
    lines: i64,
    nbytes: i64,
}

@requires(ch >= 0)
@requires(ch <= 255)
fn step(c: Counts, ch: i32) -> Counts {
    let n: Counts = c;
    n.nbytes = (n.nbytes + cast(i64, 1));
    if (ch == 10) {
        n.lines = (n.lines + cast(i64, 1));
    }
    return n;
}

fn main() -> i32 {
    let c: Counts = Counts { lines: cast(i64, 0), nbytes: cast(i64, 0) };
    let ch: i32 = 0;
    while (ch >= 0) {
        ch = io::read_byte();
        c = step(c, ch);
    }
    return cast(i32, c.lines);
}
```

On any input, including empty input, it stops at the first EOF:

```text
fastc: contract violated: PO-4b4f1257de: @requires(ch >= 0) in step
```

(`PO-4b4f1257de` is the clause's stable obligation ID, the one
`fastc prove` reports. The ID is in the message since 1.1;
1.0 prints `fastc: contract violated: @requires(ch >= 0) in step`.)

The same mistake in C (`do { ch = getc(f); step(&c, ch); } while (ch != EOF);`)
compiles without a warning under `-Wall -Wextra` and prints a wrong
answer: for the input `hello\n` it reports `1 2 7` instead of
`1 1 6`, counting EOF as a byte and as the start of a word.

Check the port at V3 with Z3 installed:

```bash
fastc prove --level V3 src/main.fc
```

The loop invariant in `digits` keeps the width between 1 and 19.
`print_counts` checks all three values before writing the first column.
The stdin proof relies on the runtime check of `io::read_byte`'s result.
It also assumes the stream eventually ends and allocation succeeds.

Each byte can add at most one word and one line. The port rejects a byte
beyond the largest `i64` count on stdin. For named files, even the largest
`i32` argument count times the 1 GiB file limit fits in `i64`. These size
arguments explain why saturating addition preserves ordinary counts;
the contracts do not prove the counts equal the C implementation's.

### Errors

The C version tests `fopen`'s result for `NULL` and calls `perror`. In
the port, `fs::read_bytes_max` returns `opt(Vec[u8])`: `none` when the
file cannot be read, and `fs::last_error()` then says why
(`FsError_NotFound`, `FsError_PermissionDenied`, `FsError_IsDirectory`,
...). `fs::error_message` turns that into the same text `perror` prints
for those errors, so the stderr line is identical. The failure is a
value, `opt(Counts)`, that `main` must unwrap with `if let` before it
can print anything.

`res(T, E)` would carry the error in the return value, but a `res` cannot
be inspected in fastC 1.x, so the prelude's fs functions return `opt`
and keep the reason in `fs::last_error()`, errno-style. Read it straight
after the call that failed.

Two behaviours differ from the C original, and the guide should say so:

- **Whole files, not a stream.** The port reads each file into memory
  (up to the 1 GiB limit it passes to `read_bytes_max`; a bigger file is
  reported as `File too large`), where the C version reads one byte at a
  time through stdio. For `wc` on ordinary inputs this is faster (see
  [Measurements](#measurements)) but uses memory proportional to the
  file. Standard input is still read a byte at a time.
- **Directories.** On Linux, C `fopen` opens a directory and the first
  `getc` fails, so the C version prints `0 0 0` for it. The port
  reports `dir: Is a directory` and exits 1.

The 1.0 port called `access(path, R_OK)` before `fopen`, because fastC
could not compare the `rawm(FILE)` that `fopen` returns with NULL; a file
that disappeared between the two calls reached `getc` as NULL inside
`unsafe`. With `fs::read_bytes_max` there is no separate check and no
window.

### No `extern` left

The 1.0 port kept six C functions in an `extern "C"` block:

| Function | Replaced by |
|---|---|
| `fopen`, `getc`, `fclose` | `fs::read_bytes_max` ([#66](https://github.com/fastc-lang/fastC/issues/66)) |
| `getchar` | `io::read_byte` ([#73](https://github.com/fastc-lang/fastC/issues/73)) |
| `perror` | `io::eprint` and `fs::error_message` ([#73](https://github.com/fastc-lang/fastC/issues/73)) |
| `access` | Not needed: a failed read is a `none` |

The whole port, including file and stdin reading, is now safe fastC:
there is no `unsafe` block, so the safe-code checks (bounds, overflow,
no dangling references or use after free) cover all of it, and
`caps.json` is the complete list of the capabilities (file, network,
process access) it can use.

## Building

From `examples/porting/wc/`:

```bash
fastc build --cc            # debug: build/main.c, build/main
fastc build --release --cc  # -O2 -DNDEBUG; contract checks stay in
./build/main fixtures/poem.txt
```

```text
      6      34     183 fixtures/poem.txt
```

`fastc build` reads `fastc.toml`, compiles `src/main.fc` to
`build/main.c` (plus `main.h` and `fastc_runtime.h`), and with `--cc`
runs the C compiler. The C original builds with
`cc -std=c11 -O2 wc.c -o wc`.

## Comparing the two

The fixtures in `fixtures/` cover the cases a `wc` port usually gets
wrong. Both programs print the same output for each:

| Fixture | What it tests | lines | words | bytes |
|---|---|---:|---:|---:|
| `empty.txt` | empty file | 0 | 0 | 0 |
| `no-newline.txt` | last line without a trailing newline | 0 | 3 | 19 |
| `blank-lines.txt` | only newlines | 3 | 0 | 3 |
| `whitespace.txt` | leading, trailing and repeated spaces and tabs | 3 | 8 | 56 |
| `utf8.txt` | multi-byte UTF-8 (counts bytes, not characters) | 2 | 4 | 32 |
| `all-bytes.bin` | every byte value 0 to 255, three times | 3 | 7 | 768 |
| `poem.txt` | ordinary text | 6 | 34 | 183 |

The test also compares standard input (the poem and empty input), all
fixtures at once (which adds the `total` line), a file without read
permission (`Permission denied`; skipped when the tests run as root) and
a missing file:

```bash
./build/main fixtures/empty.txt fixtures/does-not-exist; echo "exit=$?"
```

```text
fixtures/does-not-exist: No such file or directory
      0       0       0 fixtures/empty.txt
      0       0       0 total
exit=1
```

The error line goes to stderr (`perror` in C, `io::eprint` in the port),
so a terminal may show it before or after the stdout lines. The C
original prints the same lines and exits with the same status. To run the comparison yourself:

```bash
cargo test -p fastc --test porting_wc
```

## Measurements

Measured on Linux x86_64 with GCC 13.3, fastC 1.2. Line counts are
`wc -l`, including comments. Release builds: `cc -std=c11 -O2` for C,
`fastc build --release --cc` (which runs `cc -O2 -DNDEBUG`) for fastC.

| | C original | fastC port |
|---|---:|---:|
| Source lines | 83 | 143 |
| Binary size | 16,296 bytes | 86,848 bytes |
| Binary size, stripped | 14,472 bytes | 71,824 bytes |
| Time for a 54 MB file (best of 3) | 0.23 s | 0.10 s |
| Peak memory for that file | 1.2 MB | 56 MB |

The port is longer mostly because of the hand-written column formatting
that replaces `printf`, and comments.
The binary is larger because the generated C includes the whole prelude
(4,278 lines of C for this program), not only what the program uses;
that is tracked in [#43](https://github.com/fastc-lang/fastC/issues/43).
The port is faster here because it reads each file with one bulk read
instead of one `getc` per byte; the price is memory proportional to the
file (see [Errors](#errors)). The 1.0 port, which used `getc` like the
C version, measured 0.17 s for both. The port's contract and overflow
checks do not show up at this size.

## What to take from this port

- Put the capability on the function that touches the outside world,
  and keep the logic capability-free. Here that split also made `step`
  a pure function that is easy to test and to contract.
- Contract the boundary that C leaves implicit. "`ch` is a byte, never
  EOF" is the assumption every C `wc` makes; writing it down turned a
  silent miscount into an immediate, named failure.
- Keep `extern` small and say why each entry is there. The 1.0 port's
  `extern` block listed six prelude gaps, each with an issue; once the
  prelude covered them, the block went away and the capability became
  one the compiler checks.
