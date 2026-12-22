# Embedded data tables

*Since 1.6 (unreleased) ([#319](https://github.com/fastc-lang/fastC/issues/319)).
The design is in
[docs/rfcs/0026-embedded-tables.md](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0026-embedded-tables.md).*

A program can include binary data at compile time: a Unicode property
table, the Public Suffix List, an encoding index. The data file is
declared in `fastc.toml`, its hash is recorded in `fastc.lock`, and the
program sees it as a `slice(T)` constant whose length the verifier knows.
What you can rely on: the build uses exactly the bytes `fastc.lock`
records (any other file fails the build until the change is accepted),
the data is decoded the same way on every target, and an index checked
against the table's `.len` is a proven access. What it does not give: a
proof about the values in the table (the verifier knows its length and
element type, not its contents).

## Declare the file

<!-- doc-test: file "fastc.toml" -->
```toml
[package]
name = "doc"
version = "0.1.0"

[embed]
blocks = "data/blocks.bin"
classes = { path = "data/classes.bin", max_bytes = 65536 }
```

The path is relative to `fastc.toml` and must stay inside the project.
Each file may be at most 16 MiB, or `max_bytes` (at most 256 MiB).

<!-- doc-test: file "data/blocks.bin" -->
```text
ABCDEFGHIJKLMNOP
```

<!-- doc-test: file "data/classes.bin" -->
```text
0123456789abcdefghijklmnopqrstuvwxyz
```

(Here the files are text, so the examples on this page can be compiled;
real tables are generated, see below.)

## Use it

<!-- doc-test: project level "V3" -->
```fastc
const BLOCKS: slice(u8) = embed("blocks");
const CLASSES: slice(u8) = embed("classes");

/// The class of byte `b`: a two-level lookup. BLOCKS maps the high four
/// bits to a block of 16 entries in CLASSES; out-of-table entries are 0.
fn class_of(b: u8) -> u8 {
    let block: usize = cast(usize, b >> 4);
    if block >= BLOCKS.len {
        return 0;
    }
    let base: usize = cast(usize, at(BLOCKS, block)) * 16;
    let i: usize = base + cast(usize, b & 15);
    if i < CLASSES.len {
        return at(CLASSES, i);
    }
    return 0;
}

fn main() -> i32 {
    return cast(i32, class_of(3));
}
```

This builds at V3: both indexes are proven in bounds, because each is
compared with a length the verifier knows (`BLOCKS.len` is 17 here, the 16
letters and a newline). The verifier does not know what `at(BLOCKS,
block)` holds, so the second index needs its own guard: one comparison per
lookup, written once in the lookup function, and its callers need none.

- The constant's type is `slice(T)`, where `T` is `u8`, `i8`, `u16`,
  `i16`, `u32`, `i32`, `u64`, `i64`, or a struct whose fields are all of
  these. Not `usize` / `isize`: their width depends on the target.
- The file holds the elements one after the other: each field
  little-endian, in declaration order, no padding. Its size must be a
  whole number of elements.
- `T.len` is the number of elements. `at(T, i)` under `i < T.len` (a guard
  or a `@requires`) is a proven access.
- The constant is read-only: `at(T, i) = v` is an error.

A record table:

```text
struct Range {
    lo: u32,
    hi: u32,
    width: u8,
}

const WIDTHS: slice(Range) = embed("widths");   // 9 bytes per record
```

## The lock file

The first `fastc build` that uses a file records it:

```toml
[[embed]]
name = "classes"
path = "data/classes.bin"
size = 37
sha256 = "..."
```

After that, a build, check or proof whose file has a different hash
fails:

```text
embedded data `classes` (data/classes.bin) changed: its sha256 is 1f0e..., fastc.lock records 9a3b...
help: the data is not what was reviewed. Check the new file, then accept it with `fastc lock --force`: the change to fastc.lock is what review sees
```

`fastc lock` records new files and refuses changed ones; `fastc lock
--force` accepts the change. `fastc sbom` lists every embedded file with
its SHA-256 ([SBOM & caps](../cli/sbom-caps.md)).

## Generating the data

fastC runs no code at build time. Generate tables with a script you run
yourself, check the output in (or fetch it and pin its hash), and review
the `fastc.lock` change with it. For the record table above:

```python
import struct

ranges = [(0x1100, 0x115F, 2), (0x2E80, 0x303E, 2)]   # from EastAsianWidth.txt
with open("data/widths.bin", "wb") as f:
    for lo, hi, width in ranges:
        f.write(struct.pack("<IIB", lo, hi, width))      # little-endian, no padding
```
