# Explain Command

The `explain` command emits a machine-readable JSON summary of every function in
a fastC source file, for agents and tools that need signatures and
contracts without re-parsing the source.

For each function it reports the signature, capability tokens, contracts,
annotations (`@purity`, `@complexity`, ...), and doc comments. A top-level `modules` array carries any
`//!` module headers found in inline `mod` declarations.

## Usage

```bash
fastc explain <INPUT>
```

## Arguments

| Argument  | Description                   |
|-----------|-------------------------------|
| `<INPUT>` | Input FastC source file (.fc) |

## Options

`fastc explain` takes no flags today. The schema is fixed at one shape
(JSON to stdout) so agent integrations can pipe the output without
parsing flags.

## Output Schema

The top level is a single JSON object with two arrays:

```json
{
  "functions": [ ... ],
  "modules":   [ ... ]
}
```

### Function entries

| Field          | Type            | Description |
|----------------|-----------------|-------------|
| `name`         | string          | Function name as written |
| `module`       | string \| null  | Dotted module path (`foo::bar`) or `null` for the root |
| `params`       | array           | List of `{name, type}` objects |
| `return`       | string          | Return type, rendered as fastC text |
| `annotations`  | array of string | Free-form `@annotation` names |
| `caps`         | array of string | Capability tokens this function accepts (`CapFsRead`, `CapNetConnect`, ...) |
| `requires`     | array of string | `@requires(...)` clauses, rendered as expressions |
| `ensures`      | array of string | `@ensures(...)` clauses, rendered as expressions |
| `mem`          | string \| null  | `arena=NAME` when `@mem(arena=...)` is set, else `null` |
| `panics`       | string \| null  | `never`, `always`, `on(expr)`, or `null` |
| `purity`       | string \| null  | `pure`, `effect`, `io`, or `null` |
| `complexity`   | string \| null  | Big-O class (`O(1)`, `O(n)`, `O(n log n)`, ...) or `null` |
| `is_test`      | bool            | True for `@test` functions and functions in a `test { }` block |
| `is_unsafe`    | bool            | True for `unsafe fn` |
| `implements`   | string \| null  | The spec path from `@implements(...)`, e.g. `math::clamp` (since 1.4, unreleased) |
| `doc_comments` | array of string | `///` lines attached to this function |

### Module entries

A module entry appears for every inline `mod` declaration that carries a
`//!` header. Bodies without a header are skipped.

| Field        | Type            | Description |
|--------------|-----------------|-------------|
| `path`       | string          | Dotted module path |
| `module`     | string \| null  | Header `@module = "..."` value |
| `owns`       | array of string | `owns` list |
| `arch`       | string \| null  | Architecture tag |
| `depends`    | array of string | `depends` list |
| `threading`  | string \| null  | Threading model tag |
| `invariants` | array of string | Free-form invariant strings |

## Stability

The schema is **additive**: new fields may appear in future releases, but
existing fields keep their meaning. Agents should treat unknown fields as
ignorable and use `null` (or an empty array) as the absence sentinel.

## Worked Example

Source (`store.fc`):

```fastc
mod store {
    //! @module = "store"
    //! @owns = "records"
    //! @arch = "leaf"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "count >= 0"

    /// Size in bytes of `count` fixed-width records.
    @purity(pure)
    @complexity(O(1))
    @requires((count >= 0) && (count <= 1000))
    @ensures(result >= 0)
    pub fn bytes_for(count: i32) -> i32 {
        return (count * 16);
    }
}

fn main() -> i32 {
    return (store::bytes_for(2) - 32);
}
```

Running:

```bash
fastc explain store.fc
```

Output:

```json
{
  "functions": [
    {
      "name": "bytes_for",
      "module": "store",
      "params": [
      { "name": "count", "type": "i32" }
      ],
      "return": "i32",
      "annotations": [],
      "caps": [],
      "requires": ["(((count >= 0)) && ((count <= 1000)))"],
      "ensures": ["(result >= 0)"],
      "mem": null,
      "panics": null,
      "purity": "pure",
      "complexity": "O(1)",
      "is_test": false,
      "is_unsafe": false,
      "implements": null,
      "doc_comments": ["Size in bytes of `count` fixed-width records."]
    },
    {
      "name": "main",
      "module": null,
      "params": [
      ],
      "return": "i32",
      "annotations": [],
      "caps": [],
      "requires": [],
      "ensures": [],
      "mem": null,
      "panics": null,
      "purity": null,
      "complexity": null,
      "is_test": false,
      "is_unsafe": false,
      "implements": null,
      "doc_comments": []
    }
  ],
  "modules": [
    {
      "path": "store",
      "module": "store",
      "owns": ["records"],
      "arch": "leaf",
      "depends": [],
      "threading": "single",
      "invariants": ["count >= 0"]
    }
  ]
}
```

## When to Use It

- Feeding a fastC project surface into an LLM tool call.
- Building editor integrations that need fn signatures + contracts without
  re-implementing the parser.
- Driving CI checks: e.g. fail the build if a `pub fn` lost its
  `@requires` clause between commits.

## See Also

- [Context](context.md) — markdown / JSON dump of the project's pub surface
- [MCP Server](mcp.md) — exposes `explain` as an MCP tool over JSON-RPC
- [Annotations](../language/annotations.md) — the annotation grammar the schema mirrors
- [Modules](../language/modules.md) — `//!` module header reference
