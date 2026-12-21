# Diff Command

The `diff` command computes a semantic, AST-level diff between two fastC
sources. It reports added / removed functions, signature changes, and
contracts that got weaker, ignoring whitespace, comment edits, and body
churn so PR review hooks only see what actually moves the API surface.

## Usage

```bash
fastc diff <OLD> <NEW> [OPTIONS]
```

## Arguments

| Argument | Description                              |
|----------|------------------------------------------|
| `<OLD>`  | Path to the previous source              |
| `<NEW>`  | Path to the new source                   |

Both may be spec files (`.fcs`, since 1.4): each `spec fn` is
compared as a function, with the refined types in its signature expanded
into `@requires` / `@ensures` clauses, and refined `type` aliases are
compared as below. `fastc diff old.fcs new.fcs --deny-weakening` is the
spec-file check in the [CI recipe](spec.md#ci-recipe).

## Options

| Option              | Description |
|---------------------|-------------|
| `--format <FORMAT>` | Output format: `markdown` (default) or `json` |
| `--include-bodies`  | Reserved for a future body-aware diff slice — currently a no-op |
| `--deny-weakening`  | Exit with status 1 if any contract got weaker (see [Spec weakening](#spec-weakening)) |
| `-h, --help`        | Print help |

## Markdown Output

The markdown form has three sections, each suppressed when empty:

```
# Semantic diff

## Added (+N)
- name

## Removed (-N)
- name

## Changed (N)
- **name**
  - was: `signature`
  - now: `signature`

## Spec weakened (N)
- **name**: `ensures-weakened` (smt) `@ensures(clause)`: detail
  - counterexample: `result = 200, x = 0`
```

If nothing semantically changed, output collapses to:

```
# Semantic diff

_No semantic changes._
```

## JSON Output

```json
{
  "added":   ["name", "..."],
  "removed": ["name", "..."],
  "changed": [
    { "name": "name", "old": "signature", "new": "signature" }
  ],
  "spec_weakened": [
    {
      "name": "name",
      "kind": "ensures-weakened",
      "method": "smt",
      "clause": "result < 200",
      "old": ["result > x", "result < 200"],
      "new": ["result > x", "result <= 200"],
      "detail": "the new contract allows a result this clause ruled out",
      "counterexample": { "result": 200, "x": 0 }
    }
  ],
  "verify_lowered": [
    { "name": "name", "old": "@verify(V3)", "new": "the build's level" }
  ]
}
```

Keys are printed in alphabetical order.

The `signature` strings are compact textual renderings of the parameter
list and return type — same form `fastc explain` uses.

## Worked Example

Old (`v1.fc`):

```fastc
pub fn read(buf: mref(slice(u8))) -> usize {
    return cast(usize, 0);
}

pub fn close_file() -> void {}
```

New (`v2.fc`):

```fastc
pub fn read(cap: ref(CapFsRead), buf: mref(slice(u8))) -> usize {
    return cast(usize, 0);
}

pub fn open_file(path: ref(slice(u8))) -> i32 {
    return 0;
}
```

Running:

```bash
fastc diff v1.fc v2.fc
```

Output:

```text
# Semantic diff

## Added (+1)

- open_file

## Removed (-1)

- close_file

## Changed (1)

- **read**
  - was: `fn read(buf: mref(slice(u8))) -> usize`
  - now: `fn read(cap: ref(CapFsRead), buf: mref(slice(u8))) -> usize`
```

JSON form:

```bash
fastc diff v1.fc v2.fc --format=json
```

```json
{
  "added": [
    "open_file"
  ],
  "changed": [
    {
      "name": "read",
      "new": "fn read(cap: ref(CapFsRead), buf: mref(slice(u8))) -> usize",
      "old": "fn read(buf: mref(slice(u8))) -> usize"
    }
  ],
  "removed": [
    "close_file"
  ],
  "spec_weakened": [],
  "verify_lowered": []
}
```

## Spec weakening

For every function present in both versions, `diff` checks whether the
contract callers relied on still holds. Two findings exist:

| Kind | Meaning | Check |
|------|---------|-------|
| `ensures-weakened` | An old `@ensures` clause is no longer guaranteed: callers may get a result the old contract ruled out. | For each old clause: old `@requires` ∧ new `@requires` ∧ new `@ensures` ⇒ old clause |
| `requires-strengthened` | A new `@requires` clause rejects inputs the old contract accepted: a call that used to be valid can now trap. | For each new clause: old `@requires` ⇒ new clause |

Weakening a `@requires` or strengthening an `@ensures` is compatible and
is not reported. The ensures check assumes both preconditions, so it only
looks at inputs both versions accept; a stricter precondition is its own
`requires-strengthened` finding.

**With Z3 on `PATH`** (`"method": "smt"`), the implications are checked
with the same bit-precise encoding `fastc prove` uses: fixed-width
integers, and signed arithmetic that would overflow counts as a trap. A
failed check includes a counterexample: parameter values (and `result`)
that the new contract allows and the old one did not. An equivalent
rewrite, such as `result > x` to `x < result` or `result < 200` to
`result <= 199`, is not flagged.

**Without Z3** (`"method": "syntactic"`), or when a clause is outside
the encodable subset (pointers, floats, calls, `usize`) or the signature
changed, clauses are compared as text after formatting:

- an old `@ensures` clause with no identical new clause is flagged; when
  a new clause is the same comparison loosened (`<` to `<=`, `>` to
  `>=`, `==` to `<=` / `>=`), the detail says so;
- a new `@requires` clause with no identical old clause is flagged, with
  "tightened" for the reverse case.

The syntactic rules are conservative: an equivalent rewrite is flagged
too, and the detail says the check was syntactic and why.

### Verification level lowered

*Since 1.5.* A function whose `@verify(..)` was removed or lowered
(`@verify(V3)` to `@verify(V1)`, or to nothing, the build's level) is
listed under "Verification level lowered" (`verify_lowered` in JSON):
its obligations no longer have to be proven at the level they were. It
counts as a weakening for `--deny-weakening` (#185).

### Guardrails

`--deny-weakening` makes any finding fail the command (exit status 1),
after printing the diff:

```bash
fastc diff main.fc pr.fc --deny-weakening
```

The MCP `diff` tool reports the same findings. Pass `"format": "json"` for
the JSON shape above, and `"deny_weakening": true` to have the result
flagged with `isError` when a contract got weaker.

## What Counts as a Change

Today the diff considers a function "changed" when its signature summary
shifts — parameter names, parameter types, or return type. Body edits
are ignored. The diff walks every free function, private ones included,
at the top level and inside `mod` blocks (reported as `mod::name`).
Methods in `impl` blocks are not compared yet.

Contract changes are reported under `spec_weakened` when they make the
contract weaker (see above). Future revisions will cover other annotation
changes and module header drift. The schema is additive — existing fields
keep meaning.

## When to Use It

- **PR review hooks**: post a comment summarizing the API surface delta
  before a human reviewer reads the diff.
- **CI gates**: fail the build if `## Removed` is non-empty on a
  minor-version branch, or if a contract got weaker (`--deny-weakening`).
- **Agent guardrails**: an agent that edits code runs the MCP `diff` tool
  with `deny_weakening` and stops to ask before weakening a contract.
- **Changelog drafting**: a starting point for the "what changed" section
  of a release note.
- **Refactor verification**: ensure a pure rename / extract didn't
  accidentally shift a public signature.

## Limitations

- `--include-bodies` is reserved but currently does nothing. The body-aware
  slice will land alongside structured fixit support.
- The diff is one-file-at-a-time; project-wide diffing requires shelling
  the command per file pair (or use the MCP `diff` tool from an agent).
- Items renamed in place are reported as one Added + one Removed pair,
  not as a Renamed event. Future versions may add a heuristic match.

## See Also

- [Explain](explain.md) — per-fn JSON the signatures are derived from
- [Context](context.md) — pairs nicely with `diff` for review bots
- [MCP Server](mcp.md) — exposes `diff` as an MCP tool over JSON-RPC
