# Explain Command

The `explain` command emits a machine-readable JSON summary of every function in
a fastC source file, for agents and tools that need signatures and
contracts without re-parsing the source.

For each function it reports the signature, capability tokens, contracts,
annotations (`@purity`, `@complexity`, ...), doc comments, and (since 1.4) its `unsafe` blocks and the `extern` (FFI) functions it calls
directly or through other functions. A top-level `modules` array carries any
`//!` module headers found in inline `mod` declarations, and `externs` lists
every `extern` function the file declares.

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

The top level is a single JSON object with three arrays:

```json
{
  "functions": [ ... ],
  "modules":   [ ... ],
  "externs":   [ ... ]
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
| `panics`       | string \| null  | `never`, `no_explicit` (since 1.5), `always`, `on(expr)`, or `null` |
| `purity`       | string \| null  | `pure`, `effect`, `io`, or `null` |
| `complexity`   | string \| null  | Big-O class (`O(1)`, `O(n)`, `O(n log n)`, ...) or `null` |
| `is_test`      | bool            | True for `@test` functions, functions in a `test { }` block, and `test "..." { }` blocks |
| `test_name`    | string \| null  | The name of a `test "..." { }` block (whose `name` is a generated `__fc_test_N`), else `null` (since 1.5) |
| `is_unsafe`    | bool            | True for `unsafe fn` |
| `unsafe_blocks` | number         | Number of `unsafe { ... }` blocks in the body (since 1.4) |
| `calls_extern` | array of string | `extern` functions the body calls or takes as a value (since 1.4) |
| `reaches_extern` | array of string | `extern` functions reached directly or through other functions of the file (since 1.4) |
| `reaches_unsafe` | array of string | Other functions of the file with `unsafe` code that it calls, directly or not (since 1.4) |
| `implements`   | string \| null  | The spec path from `@implements(...)`, e.g. `math::clamp` (since 1.4) |
| `doc_comments` | array of string | `///` lines attached to this function |

### Extern entries

Since 1.4. One per `extern` function the file declares
(`extern "C" { ... }` blocks, inside modules too), sorted by name.

| Field       | Type   | Description |
|-------------|--------|-------------|
| `name`      | string | `fopen`, or `cfile::fopen` inside module `cfile` |
| `abi`       | string | `"C"` |
| `signature` | string | `unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE)`; a variadic one keeps its `...`: `unsafe fn printf(fmt: raw(u8), ...) -> i32` |

Foreign functions have no contracts and no capability checks (see
[THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#escape-hatches)),
so a function whose `caps` is empty but whose `reaches_extern` is not can
still do I/O. Names are resolved the way the compiler resolves them
(innermost module first); a name that resolves to nothing but matches an
extern function's name is counted as a use of it, so the lists err on the
side of reporting. The prelude is trusted and not walked: a call into it
is not reported.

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
      "test_name": null,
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
      "test_name": null,
      "is_unsafe": false,
      "unsafe_blocks": 0,
      "calls_extern": [],
      "reaches_extern": [],
      "reaches_unsafe": [],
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
  ],
  "externs": []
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
