# RFC: Embedded data tables (`embed("name")`)

- Author(s): fastC maintainers
- Discussion: [#319](https://github.com/fastc-lang/fastC/issues/319) (from rbrowse's attack-surface review); related: [#307](https://github.com/fastc-lang/fastC/issues/307) item 1 (Unicode tables as data), [#292](https://github.com/fastc-lang/fastC/issues/292) (table literals), [#86](https://github.com/fastc-lang/fastC/issues/86) (SBOM), the supply-chain docs (fastc.lock content hashes)
- Status: draft (implemented for 1.6 on the `feat/embedded-tables` branch for review)

## Summary

A constant can be initialized with `embed("name")`: the compiler includes the data file that `fastc.toml` declares as `[embed] name = "..."`, decodes it at compile time and emits it as a C array. The constant is a `slice(T)` whose length the verifier knows, so an access below `T.len` is proven once and callers need not repeat the check. `T` is a fixed-width integer or a struct of them (a record table), stored little-endian with no padding. The file's SHA-256 is recorded in `fastc.lock`, like a dependency's content hash: a build whose file no longer matches fails until `fastc lock --force` accepts the change, so new data shows up in review. `fastc sbom` lists each file with its hash. Nothing runs at build time.

## Motivation

Security decisions in a browser depend on large tables of external data: the Public Suffix List decides what a "site" is (cookie scoping, process isolation), IDNA tables decide how a domain is displayed (lookalike defence), Unicode properties drive identifier parsing and segmentation, encoding indexes decode legacy text. Today such data is either generated into huge source files (slow to compile, hard to review, and megabyte-scale literals strain the compiler and the verifier) or loaded at run time (a parser for the data is attack surface, and the data can drift from what was reviewed).

## Design

### Declaring the data

```toml
# fastc.toml
[embed]
psl = "data/psl.bin"
widths = { path = "data/east_asian_width.bin", max_bytes = 33554432 }
```

- The key names the data; the path is relative to `fastc.toml` and must stay inside the project (no absolute paths, no `..`, no symbolic link out).
- `max_bytes` is the size limit, 16 MiB by default and at most 256 MiB. A file over its limit is an error before it is read whole.
- A source file can only name a key, never a path: the set of files a build reads is the manifest's, and every one is hashed.

### Using it

<!-- doc-test: expect-error "widths" -->
```fastc
/// East Asian width classes, one byte per code point block.
const WIDTHS: slice(u8) = embed("widths");

@requires(i < WIDTHS.len)
fn width_class(i: usize) -> u8 {
    return at(WIDTHS, i);
}

fn main() -> i32 {
    return 0;
}
```

(This page is not a project with a `widths` entry, so the block above is refused; in a project it compiles.)

- The constant's type is `slice(T)`. `T` is `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, `u64`, `i64`, or a non-generic struct whose fields are all of these (`usize` / `isize` are refused: their width differs between targets). The file holds the elements one after the other, each field little-endian in declaration order, with no padding; its length must be a whole number of elements.
- `T.len` is a `usize` constant the verifier knows, so `at(T, i)` under `i < T.len` (a guard or a `@requires`) is a proven access: at V3 the bounds check is removed from the C, and a lookup function with `@requires(i < T.len)` proves each caller's index once.
- The constant is read-only: `at(T, i) = v` and `addrm(at(T, i))` are errors. (A slice passed to a function is a view like any other; fastC slices are writable views today, #308, so the C array is writable static storage rather than `const`, which keeps such a write defined.)
- Typed views beyond flat arrays (compact tries, two-level lookups) are ordinary fastC functions over one or more tables; each lookup states its bounds once in a `@requires` or a guard. The [docs page](../../documentation/docs/language/embedded-data.md) has a two-level example that proves at V3.

### The lock file and review

The first `fastc build` that uses an `[embed]` file records it in `fastc.lock`:

```toml
[[embed]]
name = "widths"
path = "data/east_asian_width.bin"
size = 4096
sha256 = "6a1e..."
```

From then on `fastc build`, `fastc check`, `fastc compile`, `fastc prove` and `fastc lock` compare the file's hash with the recorded one; a difference is an error ("embedded data `widths` (data/east_asian_width.bin) changed: its sha256 is ..., fastc.lock records ...") until `fastc lock --force` records the new hash. Updating the data is therefore a reviewed change to `fastc.lock`, next to the change to the file. A fastC older than 1.6 ignores the `[[embed]]` entries. The build cache keys on the files' contents, so a cached build is never reused for different data.

### The SBOM

`fastc sbom` adds one component per embedded file: CycloneDX `"type": "data"` with its SHA-256 and the properties `fastc:embed` (the key), `fastc:size` and `fastc:locked` (whether `fastc.lock` records that hash); SPDX a `FILE` package with a `SHA256` checksum that the root `CONTAINS`.

### The C

Each table is a `static T fc_embed_N[count] = { ... };` with one C constant per field (`UINT64_C(...)` / `INT64_C(...)` for 64-bit values, the minimum of each signed width spelled so no literal overflows), eight values or four records per line, and the constant a `{ fc_embed_N, count }` slice. The output is the same bytes on every run and every host (no paths, no timestamps, no host byte order), and builds warning-free with gcc, clang, clang-cl and MSVC (`/W4 /WX`), which `tests/embedded_tables.rs` checks for a 1 MiB table on the Windows runners. An empty file is a zeroed one-element array with length 0.

### Generating the data

fastC runs no code at build time (DIRECTION.md: no executable build steps; `deny_unknown_fields` on the manifest keeps it that way). Turning upstream data (the UCD, the PSL, the WHATWG encoding indexes, IANA tzdb) into the embedded form is a generator that runs outside the build, whose output is checked in (or fetched and pinned by hash), and whose change is reviewed through `fastc.lock`. The documentation shows the format and a short Python generator (`struct.pack("<HI", ...)`).

## Verification and soundness

VIR gets the table's length as a constant, exactly as it already gets the length of a `bytes("...")` constant; the elements are unconstrained values of their type (the verifier does not load megabytes into the solver), so a proof can rely on the length and the element type's range, never on a value. No new obligation kind, no VIR node: the Pancake backend is unaffected. The lowering decodes the bytes the type checker validated (same element size, same count).

What it trusts: the file the hash pins. A compromised generator produces a file that hashes correctly; review of the `fastc.lock` change is the control, and the SBOM records what was built.

## Fit with DIRECTION.md

No executable build steps: inclusion is declarative and hashed. Proofs at scale: the verifier sees a length, not a megabyte literal. Supply chain: data is pinned and listed like dependencies.

## Compatibility

Additive (1.6). `embed(` in a constant initializer and `[embed]` in `fastc.toml` were errors before. `fastc.lock` gains `[[embed]]` entries, which older compilers ignore.

## Cost

A `ConstExpr` variant, a module (`embed.rs`, loading, hashing and layout), a C array emitter, lock and SBOM entries. Compile time grows with the table (decoding and C text are linear); the C compiler's time dominates for large tables, which is the reason for the size limit.

## Alternatives

- **Generated fastC source with array literals (#292)**: works for small tables; megabyte-scale literals strain the parser, the type checker and the verifier, and are hard to review.
- **Run-time loading**: a data parser is attack surface, and the data can drift from what was reviewed.
- **A path in the source (`@embed("psl.bin")`)**: simpler, but then any source file can pull any file into the build; declaring files in the manifest keeps the set reviewable and hashed in one place.
- **`#embed` (C23)**: not in C11, not in MSVC, and it would leave the length to the C compiler instead of the verifier.

## Unresolved questions

- Embeds in dependencies: today a dependency's module can't embed (its keys would be looked up in the root manifest); the dependency's own manifest and lock should own them.
- `fastc diff` reporting a changed table between two revisions (today the `fastc.lock` diff shows it).
- Read-only slices (#308): once fastC has them, embedded constants become read-only views and the C array `const`.
- Float elements (as bit patterns today, `u32` / `u64`).
