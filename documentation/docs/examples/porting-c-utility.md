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

| C | fastC 1.0 | Notes |
|---|---|---|
| `long` counters | `i64` | Signed, so an overflow traps instead of wrapping |
| `struct counts *c` mutated in place | `Counts` passed and returned by value | `step` is a pure function of its inputs |
| `int ch` with `EOF` | `i32`, loop `while (ch >= 0)` | `step` has `@requires(ch >= 0)`: EOF must never reach it |
| `argc`, `argv[i]` | `cli::count()`, `cli::arg_at(i)` | `raw(u8)` C strings |
| `FILE *`, `fopen`, `getc`, `fclose` | `opaque FILE` and an `extern "C"` block | No prelude API reads a file in 1.0 |
| `f == NULL` check | `access(path, R_OK)` before `fopen`, returning `opt(Counts)` | fastC 1.0 cannot compare a foreign pointer with NULL |
| `perror(argv[i])` | `perror` through `extern "C"` | No prelude API writes to stderr in 1.0 |
| `printf("%7ld ...")` | `print_col`: padding plus `io::print_i64` | No formatted printing in the prelude |

## The fastC port

```fastc
// wc - count lines, words and bytes. The fastC port of ../wc.c,
// described in documentation/docs/examples/porting-c-utility.md.

use io::print_i64;
use io::put_char;
use io::println;
use caps::init;

opaque FILE;

extern "C" {
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn getc(f: rawm(FILE)) -> i32;
    unsafe fn getchar() -> i32;
    unsafe fn fclose(f: rawm(FILE)) -> i32;
    unsafe fn access(path: raw(u8), mode: i32) -> i32;
    unsafe fn perror(s: raw(u8)) -> void;
}

struct Counts {
    lines: i64,
    words: i64,
    nbytes: i64,
    in_word: bool,
}

fn zero() -> Counts {
    return Counts { lines: cast(i64, 0), words: cast(i64, 0), nbytes: cast(i64, 0), in_word: false };
}

// One input byte. `ch` must be a byte value, never EOF (-1).
@requires(ch >= 0)
@requires(ch <= 255)
fn step(c: Counts, ch: i32) -> Counts {
    let n: Counts = c;
    n.nbytes = (n.nbytes + cast(i64, 1));
    if (ch == 10) {
        n.lines = (n.lines + cast(i64, 1));
    }
    if (((ch == 32) || (ch == 10)) || (ch == 9)) {
        n.in_word = false;
    } else if (!n.in_word) {
        n.in_word = true;
        n.words = (n.words + cast(i64, 1));
    }
    return n;
}

fn count_stdin() -> Counts {
    let c: Counts = zero();
    unsafe {
        let ch: i32 = getchar();
        while (ch >= 0) {
            c = step(c, ch);
            ch = getchar();
        }
    }
    return c;
}

// Counts one named file; none if it cannot be read. The externs below
// would run without a capability, so the CapFsRead parameter is what
// makes "reads files" visible in the signature and in caps.json.
fn count_file(rd: ref(CapFsRead), path: raw(u8)) -> opt(Counts) {
    unsafe {
        // access(path, R_OK) first: fastC 1.0 cannot test the
        // `rawm(FILE)` that fopen returns for NULL, so the file is
        // checked for readability before it is opened.
        if (access(path, 4) != 0) {
            perror(path);
            return none(Counts);
        }
        let f: rawm(FILE) = fopen(path, cstr("rb"));
        let c: Counts = zero();
        let ch: i32 = getc(f);
        while (ch >= 0) {
            c = step(c, ch);
            ch = getc(f);
        }
        discard(fclose(f));
        return some(c);
    }
}

// Number of decimal digits in a non-negative count.
@requires(n >= 0)
@ensures(result >= 1)
@ensures(result <= 19)
fn digits(n: i64) -> i32 {
    let d: i32 = 1;
    let rest: i64 = (n / cast(i64, 10));
    while (rest > cast(i64, 0)) {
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

fn print_counts(c: Counts) -> void {
    print_col(c.lines);
    put_char(32);
    print_col(c.words);
    put_char(32);
    print_col(c.nbytes);
}

fn add(a: Counts, b: Counts) -> Counts {
    return Counts { lines: (a.lines + b.lines), words: (a.words + b.words), nbytes: (a.nbytes + b.nbytes), in_word: false };
}

fn main() -> i32 {
    let caps: Caps = init();
    let argc: i32 = cli::count();
    if (argc < 2) {
        print_counts(count_stdin());
        put_char(10);
        return 0;
    }
    let total: Counts = zero();
    let status: i32 = 0;
    let i: i32 = 1;
    while (i < argc) {
        let path: raw(u8) = cli::arg_at(i);
        if let c = unwrap_checked(count_file(addr(caps.fs_read), path)) {
            print_counts(c);
            put_char(32);
            println(path);
            total = add(total, c);
        } else {
            status = 1;
        }
        i = (i + 1);
    }
    if (argc > 2) {
        print_counts(total);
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
counting logic (`step`), the formatting (`digits`, `print_col`) and the
totals (`add`) take no capability. A reviewer can see that from the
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
    {"name": "count_file", "caps": ["CapFsRead"]},
    {"name": "digits", "caps": []},
    {"name": "print_col", "caps": []},
    {"name": "print_counts", "caps": []},
    {"name": "add", "caps": []},
    {"name": "main", "caps": []}
  ],
  "summary": {
    "total_functions": 9,
    "capability_using": 1,
    "capabilities_seen": ["CapFsRead"]
  }
}
```

Two honest caveats, both visible in the source:

- **The capability here is a convention the port keeps, not one the
  compiler forces.** `fopen` and `getc` are `extern "C"` functions, and
  extern code needs no capability. `count_file` takes `CapFsRead` so
  that its signature, `caps.json` and `fastc explain` say "reads files".
  Delete the parameter (and the argument in `main`) and the port still
  compiles. The prelude's own
  file functions (`fs::exists`, `fs::size_bytes`) do require the
  capability; whole-file reads in the prelude are planned in
  [#66](https://github.com/fastc-lang/fastC/issues/66).
- **Standard input is ambient.** `count_stdin` reads stdin with no
  capability, as the prelude's `io::read_int` does. Like stdout, stdin
  is not capability-gated in 1.0.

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

<!-- doc-test: run-stderr -->
```fastc
extern "C" {
    unsafe fn getchar() -> i32;
}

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
        unsafe {
            ch = getchar();
        }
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
`fastc prove` reports. The ID is in the message since 1.1, unreleased;
1.0 prints `fastc: contract violated: @requires(ch >= 0) in step`.)

The same mistake in C (`do { ch = getc(f); step(&c, ch); } while (ch != EOF);`)
compiles without a warning under `-Wall -Wextra` and prints a wrong
answer: for the input `hello\n` it reports `1 2 7` instead of
`1 1 6`, counting EOF as a byte and as the start of a word.

What `--prove` makes of the port's contracts:

```bash
fastc compile src/main.fc -o /tmp/wc.c --prove --discharge-output=discharge.json
jq -r '.obligations[] | [.function, "\(.clause)[\(.index)]", .status, .tier // empty] | join(" ")' discharge.json
```

```text
step requires[0] runtime
step requires[1] runtime
digits requires[0] runtime
digits ensures[0] runtime
digits ensures[1] runtime
print_col requires[0] runtime
count_stdin::call0->step call_site[0] runtime
count_stdin::call1->step call_site[1] runtime
count_file::call0->step call_site[0] runtime
count_file::call1->step call_site[1] runtime
print_col::call0->digits call_site[0] proven interval
```

One obligation is proven: the call `digits(n)` inside `print_col` is
safe because `print_col` itself requires `n >= 0`. (Since 1.1,
unreleased, the interval tier proves it without Z3; 1.0 reported
`proven smt`.) Everything else stays a runtime check, for reasons the
[contracts cookbook](../language/contracts-cookbook.md) covers: `digits`
has a loop, so its body is not modelled (recipe 14), and the `step`
calls sit in `unsafe` blocks (around `getchar` and `getc`), where the
verifier does not model arithmetic, so their call sites are not
encoded.
The checks cost little: `step` runs once per byte and the port is as
fast as the C version (see [Measurements](#measurements)).

### Errors

The C version tests `fopen`'s result for `NULL`. fastC 1.0 has no way
to compare a foreign `rawm(FILE)` with NULL (there is no pointer cast to
an integer, and `cli::is_null` only takes `raw(u8)`), so the port asks
`access(path, R_OK)` first and only opens a file it may read. The
failure path then matches the C version: `perror(path)` on stderr, the
file is skipped, and the exit status is 1. Inside fastC the failure is
a value, `opt(Counts)`, that `main` must unwrap with `if let` before it
can print anything.

This is weaker than the C original in one way, and the guide should say
so: if the file disappears or `fopen` fails for another reason (for
example, too many open files) between `access` and `fopen`, the port
passes NULL to `getc`. That code is inside `unsafe` and an `extern`
block, which is exactly where fastC's guarantees stop (see
[THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#escape-hatches)).
Safe wrappers for C APIs like this are the subject of
[#80](https://github.com/fastc-lang/fastC/issues/80).

### What stayed in `extern`, and why

| Function | Why it is not fastC |
|---|---|
| `fopen`, `getc`, `fclose` | The 1.0 prelude has no file-reading API ([#66](https://github.com/fastc-lang/fastC/issues/66)) |
| `getchar` | The prelude reads integers from stdin, not bytes or lines ([#73](https://github.com/fastc-lang/fastC/issues/73)) |
| `perror` | The prelude cannot write to stderr ([#73](https://github.com/fastc-lang/fastC/issues/73)) |
| `access` | Stands in for the NULL check fastC cannot express |

Everything else, including the counting state machine, number
formatting and argument handling, is safe fastC.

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
fixtures at once (which adds the `total` line), and a missing file:

```bash
./build/main fixtures/empty.txt fixtures/does-not-exist; echo "exit=$?"
```

```text
fixtures/does-not-exist: No such file or directory
      0       0       0 fixtures/empty.txt
      0       0       0 total
exit=1
```

The `perror` line goes to stderr, so a terminal may show it before or
after the stdout lines. The C original prints the same lines and exits
with the same status. To run the comparison yourself:

```bash
cargo test -p fastc --test porting_wc
```

## Measurements

Measured on Linux x86_64 with GCC 13.3, fastC 1.0. Line counts are
`wc -l`, including comments. Release builds: `cc -std=c11 -O2` for C,
`fastc build --release --cc` (which runs `cc -O2 -DNDEBUG`) for fastC.

| | C original | fastC port |
|---|---:|---:|
| Source lines | 83 | 151 |
| Binary size | 16,296 bytes | 48,664 bytes |
| Binary size, stripped | 14,472 bytes | 39,056 bytes |
| Time for a 54 MB file (best of 3) | 0.17 s | 0.17 s |

The port is longer mostly because of the `extern` declarations, the
hand-written column formatting that replaces `printf`, and comments.
The binary is larger because the generated C includes the whole prelude
(2,302 lines of C for this program), not only what the program uses;
that is tracked in [#43](https://github.com/fastc-lang/fastC/issues/43).
Speed is the same: both read one byte at a time through stdio, and the
port's contract and overflow checks do not show up at this size.

## What to take from this port

- Put the capability on the function that touches the outside world,
  and keep the logic capability-free. Here that split also made `step`
  a pure function that is easy to test and to contract.
- Contract the boundary that C leaves implicit. "`ch` is a byte, never
  EOF" is the assumption every C `wc` makes; writing it down turned a
  silent miscount into an immediate, named failure.
- Keep `extern` small and say why each entry is there. Each row in the
  table above is a prelude gap with an issue, and each one can be
  removed when the prelude covers it.
