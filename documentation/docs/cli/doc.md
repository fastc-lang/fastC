# Doc: standard library lookup

*Since 1.3.*

`fastc doc` prints the signature, contracts, capabilities and doc comment
of anything in the prelude (the standard library compiled into every
program). It is generated from the prelude inside the `fastc` binary you
run, so it cannot drift from what the compiler accepts. Agents should use
it instead of guessing names or reading generated C; the MCP server exposes
the same lookup as its `stdlib` tool (see [MCP server](mcp.md)).

## Usage

```bash
fastc doc [OPTIONS] [QUERY]
```

| Argument / option | Description |
|---|---|
| `[QUERY]` | A module (`fs`), a function (`fs::read_bytes`), a type (`Str`, or an enum such as `FsError`), an enum variant as code writes it (`FsError_NotFound`, which shows its enum) or a bare name (`from_cstr`, searched in every module). Without it, every module is listed with its functions |
| `--json` | Print JSON (schema `fastc.doc.v1`) |
| `-h, --help` | Print help |

## Examples

`fastc doc` with no query prints one table row per module, with the
capability its functions need, followed by the prelude's types and the
`opt` / `res` builtins.

Look up one function:

```bash
fastc doc fs::read_bytes
```

```text
## `fs::read_bytes`

    fn read_bytes(c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[u8])

- Capabilities: `CapFsRead`
- Requires: none
- Ensures: none

Read the whole file at `path`. Requires `CapFsRead`. `none` if
it cannot be read (`last_error`: `NotFound`, `PermissionDenied`,
`IsDirectory`, ...) or is larger than `read_limit()` bytes
(`TooLarge`; nothing is allocated for it). The caller owns the
result (`vec::release`).
```

(The real output fences the signature as a fastc code block.)

The same lookup as JSON:

```bash
fastc doc --json fs::read_bytes
```

```json
{
  "functions": [
    {
      "capabilities": [
        "CapFsRead"
      ],
      "doc": "Read the whole file at `path`. Requires `CapFsRead`. `none` if\nit cannot be read (`last_error`: `NotFound`, `PermissionDenied`,\n`IsDirectory`, ...) or is larger than `read_limit()` bytes\n(`TooLarge`; nothing is allocated for it). The caller owns the\nresult (`vec::release`).",
      "ensures": [],
      "module": "fs",
      "name": "read_bytes",
      "path": "fs::read_bytes",
      "requires": [],
      "signature": "fn read_bytes(c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[u8])",
      "unsafe": false
    }
  ],
  "schema": "fastc.doc.v1",
  "types": []
}
```

Since 1.5 (unreleased), the prelude's enums are listed with the types
([#221](https://github.com/fastc-lang/fastC/issues/221)): `fastc doc
ParseIntError` shows `enum ParseIntError { Empty, InvalidDigit, Overflow }`
and the spellings code uses (`ParseIntError_Overflow`). In JSON, each type
has a `variants` array: those spellings for an enum, empty for a struct.

## See Also

- [fastc-core](../language/fastc-core.md) - the prelude modules, with examples
- [Capabilities](../language/capabilities.md) - what the `Cap*` parameters mean
- [MCP server](mcp.md) - the `stdlib` tool
