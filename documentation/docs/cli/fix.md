# Fix Command

The `fix` command applies mechanical fixes to a fastC source file. Today it
runs the universal mechanical fix — `fastc fmt` — and exposes the
infrastructure for per-diagnostic structured fix-its from `fastc check`.

The Fix-it infrastructure (`Fixit` struct + applier) ships in v1.x; the
per-diagnostic backfill — wrap-in-unsafe, add-missing-use, missing-semicolon
suggestions — is incremental work landing one site at a time.

Since 1.3, a contract or other function annotation written
inside a function body (rule `E_CONTRACT_IN_BODY`) has a fix-it that
moves it above the function's `fn` line. Several misplaced clauses keep
their original order:

```text
fn f(x: i32) -> i32 {          @requires(x > 0)
    @requires(x > 0)      ->   @ensures(result > x)
    @ensures(result > x);      fn f(x: i32) -> i32 {
    return (x + 1);                return (x + 1);
}                              }
```

Since 1.6, a call inside `@assert` (rule: contracts call nothing) has a
fix-it that binds the call to a local on the line before:

```text
    @assert(triple(2) == 6);   ->   let got = triple(2);
                                    @assert(got == 6);
```

To preview the proposed 2.0 migration for legacy `if let` bindings, run
`fastc fix --unwrap-checked --dry-run FILE`. Omit `--dry-run` to write
that file. For `if let x = unwrap_checked(e)`, the type checker selects
`if let some(x) = e` for `opt` and `if let ok(x) = e` for `res`. The
expression still runs once. This mode preserves comments and both branches,
skips unrelated formatting, and checks the edited file before writing.
Resolve missing or ambiguous types first. Ordinary `fastc fix` keeps the
legacy spelling. Add `--output-format json` for rule `M_UNWRAP_CHECKED`,
the `written` flag and edits in source order. Each edit has a half-open
byte range `start` to `end`, `replacement` and `reason`. Apply the edits
in reverse order to the original bytes. A type error returns the usual
JSON diagnostics and leaves the file unchanged.

Since 1.6, `untrusted` is a hard keyword. `fastc fix FILE`
renames old identifiers to `untrusted_2`, increasing the suffix if that
name already occurs in the file, and leaves types such as
`untrusted(i32)` intact. It applies the renames together only if the
file then parses, and runs the other fixes on a later run. It works on
one file: references from other files (`use untrusted::f;`, a call to a
function or a field named `untrusted` declared elsewhere) and compound
enum names such as `E_untrusted` must be renamed separately.

Since 2.0, `capture`, `dyn`, `frozen` and `view` are reserved for 2.1
features (RFC 0031) and have no production, so `fastc fix FILE` renames
every identifier spelled like one, the same way: `view` becomes `view_2`
(or the first free suffix), `frozen::share` becomes `frozen_2::share`.
Comments and string literals are left alone. The same one-file limits
apply. A type named like a reserved prelude type (`Handle`, `CapThread`,
...) or a reserved annotation (`@packed`, ...) has no automatic fix: the
error says what to rename or remove.

`fastc verify` says when the errors of its check step have fix-its.

## Usage

```bash
fastc fix [INPUT] [OPTIONS]
```

## Arguments

| Argument  | Description                   |
|-----------|-------------------------------|
| `[INPUT]` | Source file. Without a file, both plain `fix` and `fix --v3` process every `.fc` file under `src/` in the nearest enclosing project with a `fastc.toml`, skipping symlinks. With multiple files, `--v3 --output-format json` returns an array of reports. |

## Options

| Option                          | Description |
|---------------------------------|-------------|
| `--dry-run`                     | Print the diff to stdout without writing changes back |
| `--unwrap-checked`              | Migrate legacy `if let` patterns in one explicit input file. Incompatible with `--v3`. |
| `--output-format <FORMAT>`      | `text` (default) or `json` — the structured envelope |
| `-h, --help`                    | Print help |

## Behavior

`fastc fix` runs the formatter pass over the input and compares the result
with the on-disk text:

- If the file is already up-to-date, prints `<path>: already up-to-date.`
  to stderr and exits 0.
- With `--dry-run`, prints a unified-style line diff and exits 0 without
  touching the file.
- Otherwise, overwrites the input file with the fixed text and prints
  `<path>: applied fixes.` to stderr.

The JSON output format wraps the same operation in a structured envelope
that editor integrations and the MCP `fix` tool consume directly.

## JSON Envelope

```json
{
  "status": "ok",
  "applied": [
    {
      "label": "fmt: normalize whitespace",
      "file": "src/main.fc",
      "span": { "start": 0, "end": 42 }
    }
  ],
  "skipped": []
}
```

| Field     | Type   | Description |
|-----------|--------|-------------|
| `status`  | string | `ok`, `noop`, or `error` |
| `applied` | array  | Per-fixit summary: human label, file path, byte span replaced |
| `skipped` | array  | Fixits that overlapped or fell outside source bounds |

When the input is already canonical, the envelope reports
`"status": "noop"` with empty `applied` / `skipped` arrays.

## Worked Example

A file with sloppy formatting (`bad.fc`):

```fastc
fn add(a:i32,b:i32)->i32{return a+b;}
```

Dry-run:

```bash
fastc fix bad.fc --dry-run
```

Output:

```
--- bad.fc
+++ bad.fc (after fastc fix)
- 1: fn add(a:i32,b:i32)->i32{return a+b;}
+ 1: fn add(a: i32, b: i32) -> i32 {
```

Applying the fix:

```bash
fastc fix bad.fc
```

prints `bad.fc: applied fixes.` to stderr, and the file is now:

```fastc
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}
```

JSON envelope of the same run:

```bash
fastc fix bad.fc --output-format=json
```

```json
{
  "status": "ok",
  "applied": [
    { "label": "fmt: normalize source", "file": "bad.fc", "span": { "start": 0, "end": 37 } }
  ],
  "skipped": []
}
```

## `--v3`: proven clauses for V3 (since 1.6)

`fastc fix --v3 FILE` adds the clauses that get the file closer to V3
([#285](https://github.com/fastc-lang/fastC/issues/285)): loop
`@invariant` bounds and counters, the exact `@ensures` of loop-free
helpers, and `@requires` on functions that have no contract (exactly
the condition under which their body does not trap). Each clause is
added only after Z3 proved the program with it and fewer obligations
block V3, and the program is proven again after each one. It never
changes or removes a clause, and never adds a `@requires` to a function
that has a contract or implements a spec. It is a dry run unless
`--write` is given:

```text
$ fastc fix --v3 demo.fc
demo.fc:11: fn `count_to`: + @invariant(total <= i) (unblocks PO-67ff04a22e)
demo.fc:5: fn `double`: + @ensures(result == (value * 2)) (unblocks PO-0e38841df4, PO-9120b274e8)
demo.fc:1: fn `add`: + @requires(((cast(i64, a) + cast(i64, b)) >= -2147483648) && ((cast(i64, a) + cast(i64, b)) <= 2147483647)) (unblocks PO-1c27266380)
demo.fc: would add 3 proven clause group(s); obligations blocking V3: 8 -> 3 (dry run: `--write` adds them)
```

| Option | Description |
|---|---|
| `--write` | Add the clauses to the file |
| `--trials <N>` | Candidate clauses to prove, at most (default 64; each is one proof of the program, through the proof caches) |
| `--output-format json` | `{file, written, added: [{function, kind, clauses, line, insert, unblocks, proven}], blocking_before, blocking_after, passes, trials}` |
| `--prove-rlimit`, `--prove-timeout-ms` | Solver bounds, as for `fastc prove` |

`fastc prove --level V3` lists the same suggestions (`suggestions` in
JSON; `--no-suggest` turns them off), and so do `fastc verify`, the MCP
`prove` and `fix_v3` tools and the language server's code actions. See
[Getting to V3](../guides/getting-to-v3.md).

## How Structured Fix-its Work

The infrastructure lives in `crates/fastc/src/fixit.rs`. A `Fixit` carries
three things:

```rust
pub struct Fixit {
    pub span: Span,            // byte range to replace
    pub replacement: String,   // text to substitute (may be empty)
    pub label: String,         // human-readable description
}
```

`apply_all` sorts a batch by span end descending so earlier edits don't
shift later spans, then applies them in order. Overlapping fixits skip
the later one — the first wins. This means a diagnostic emitter can opt
into structured fixits by attaching `Some(Fixit { ... })` to its
`.with_help(...)` site, and `fastc fix` will pick them up automatically.

## When to Use It

- **Pre-commit hook**: drop `fastc fix --dry-run` into `pre-commit` and
  fail the commit if formatting drifted.
- **Editor save-on-format**: editors can invoke `fastc fix --output-format=json`
  on save and apply the returned spans without re-reading the file.
- **CI gates**: pair `fastc fix --dry-run` with `fastc fmt --check` so
  the build catches both formatting drift and structured fix-it
  opportunities.
- **Agent loops**: the MCP `fix` tool wraps this command so an LLM can
  request a mechanical cleanup pass between diagnose / re-check cycles.

## Limitations

- Today's universal fix is formatter-only. Per-diagnostic Fixits land
  incrementally — the v1.x infrastructure ships, the backfill follows.
- `apply_all` is whole-file; the diff is line-aligned, not character-
  precise. For surgical edits, the MCP `fix` tool returns spans the
  editor can apply directly.

## See Also

- [Annotations](../language/annotations.md) — annotation surface the structured envelope reflects
- [MCP Server](mcp.md) — exposes `fix` as an MCP tool over JSON-RPC
- [Compile](compile.md) — the `fastc fmt` companion this command wraps
