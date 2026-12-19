# MCP Server

`fastc mcp` runs fastC as an MCP (Model Context Protocol) server over
stdio. Coding agents such as Claude Code, Codex CLI, Gemini CLI, VS Code
(Copilot agent mode), Cursor and OpenCode can then call fastC's tools
directly: check a file, prove its contracts, list its functions, and so
on. They get structured JSON back instead of parsing terminal output.

The server is built into the `fastc` binary. There is no separate
`fastc-mcp` program and no third-party MCP SDK.

## Usage

```bash
fastc mcp
```

No flags. The server runs until stdin closes.

Paths in tool arguments are resolved relative to the directory the
server was started in. Clients start it in the directory you launch
them from, so start your agent from the project root (the directory
with `fastc.toml`). Absolute paths always work.

## Client setup

Every client needs the same thing: run the command `fastc` with the
single argument `mcp`, over stdio. `fastc` must be on the `PATH` the
client sees. If it is not, use the absolute path, for example
`~/.cargo/bin/fastc`.

### Claude Code

```bash
# This project only, private to you (default scope: local)
claude mcp add fastc -- fastc mcp

# Shared with the team: writes .mcp.json in the project root
claude mcp add -s project fastc -- fastc mcp

# All your projects
claude mcp add -s user fastc -- fastc mcp
```

The project scope writes this `.mcp.json`, which you can also create by hand:

```json
{
  "mcpServers": {
    "fastc": {
      "type": "stdio",
      "command": "fastc",
      "args": ["mcp"],
      "env": {}
    }
  }
}
```

Claude Code asks you to approve project-scoped servers from `.mcp.json`
the first time it sees them. Older docs mention `~/.claude/mcp.json`;
current Claude Code does not read that file.

**Check it works:**

```text
$ claude mcp list
Checking MCP server health…

fastc: fastc mcp - ✔ Connected
```

Then, in a session, run `/mcp` to see the fastc tools, or ask
"use the fastc check tool on src/main.fc".

Tested with: Claude Code 2.1.292 on 2026-12-19 (all three scopes, and
the `claude mcp list` health check).

### Codex CLI

```bash
codex mcp add fastc -- fastc mcp
```

This adds a global server to `~/.codex/config.toml` (or
`$CODEX_HOME/config.toml`). You can also write the block yourself:

```toml
[mcp_servers.fastc]
command = "fastc"
args = ["mcp"]
```

**Check it works:** `codex mcp list` shows the server as enabled:

```text
Name   Command  Args  Env  Cwd  Status   Auth
fastc  fastc    mcp   -    -    enabled  Unsupported
```

(`Auth: Unsupported` is normal for a stdio server.) Then start `codex`
in the project and ask it to call the fastc `check` tool on
`src/main.fc`.

Tested with: Codex CLI 0.178.0 on 2026-12-19 (`codex mcp add`,
`codex mcp list`, `codex mcp get`). `codex mcp list` does not start the
server, so a tool call was not run end to end.

### Gemini CLI

Add the server to `~/.gemini/settings.json` (all projects) or
`.gemini/settings.json` in the project root:

```json
{
  "mcpServers": {
    "fastc": {
      "command": "fastc",
      "args": ["mcp"]
    }
  }
}
```

Recent versions also have `gemini mcp add fastc fastc mcp`.

**Check it works:** run `/mcp` inside Gemini CLI. It lists `fastc` and
its six tools.

Not verified locally: Gemini CLI was not installed on the test machine.
The format above follows the Gemini CLI documentation.

### VS Code (Copilot agent mode)

Create `.vscode/mcp.json` in the project:

```json
{
  "servers": {
    "fastc": {
      "type": "stdio",
      "command": "fastc",
      "args": ["mcp"]
    }
  }
}
```

Note the top-level key is `servers`, not `mcpServers`. To add it to your
user profile from the command line instead:

```bash
code --add-mcp '{"name":"fastc","command":"fastc","args":["mcp"]}'
```

**Check it works:** run **MCP: List Servers** from the command palette,
or open the Chat view in Agent mode and click the tools icon. The fastc
tools appear in the list.

Config format checked against VS Code 1.127.0 on 2026-12-19
(`code --help` lists `--add-mcp`). Not run end to end: Copilot agent mode
needs a signed-in GUI session.

### Cursor

Create `.cursor/mcp.json` in the project, or `~/.cursor/mcp.json` for all
projects:

```json
{
  "mcpServers": {
    "fastc": {
      "command": "fastc",
      "args": ["mcp"]
    }
  }
}
```

**Check it works:** open Cursor Settings, then MCP. `fastc` shows a green
dot and lists six tools.

Not verified locally: Cursor 3.29.9 is installed but needs a signed-in
GUI session.

### OpenCode

```bash
opencode mcp add fastc -- fastc mcp
```

This writes `opencode.json` in the project root (`--global` writes your
global config instead):

```json
{
  "mcp": {
    "servers": {
      "fastc": {
        "type": "local",
        "command": ["fastc", "mcp"]
      }
    }
  }
}
```

OpenCode looks for the project config at the root of the git
repository. In a new project, run `git init` first.

**Check it works:**

```text
$ opencode mcp list
✓ fastc  connected
```

Tested with: OpenCode 2.4.1 on 2026-12-19 (`opencode mcp add`, and
`opencode mcp list` connecting to the server).

### Other clients

Any MCP client with stdio transport works. Configure the command `fastc`
with the argument `mcp`. No environment variables or config files are
needed.

## Protocol

- **Transport**: stdio. One JSON-RPC 2.0 message per line
  (newline-delimited JSON), as the MCP stdio transport specifies.
- **Encoding**: UTF-8.
- **Concurrency**: one request at a time, in arrival order.
- **Protocol version**: the server supports `2025-11-25`, `2025-06-18`,
  `2025-03-26` and `2024-11-05`. It answers `initialize` with the version
  the client asked for if it is in that list, otherwise with
  `2025-11-25`.
- **Notifications** (messages without an `id`, such as
  `notifications/initialized`) are accepted and never answered.

| Method        | Description |
|---------------|-------------|
| `initialize`  | Protocol version, capabilities, `serverInfo` and short `instructions` for the model |
| `ping`        | Returns `{}` |
| `tools/list`  | The six tools and their input schemas |
| `tools/call`  | Run a tool |

### `initialize` response

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "protocolVersion": "2025-06-18",
    "capabilities": { "tools": { "listChanged": false } },
    "serverInfo": { "name": "fastc", "title": "fastC", "version": "1.0.0" },
    "instructions": "fastC tools. Paths are resolved relative to the directory the server was started in (normally the project root). Run `check` after every edit, then `prove` with `unresolved: true` to see the contract obligations that still need work. ..."
  }
}
```

`serverInfo.version` is the version of the `fastc` binary.

## Tools

Every tool returns one `text` content item. For most tools the text is
JSON, which the client parses as a second step.

| Tool           | Arguments          | Returns |
|----------------|--------------------|---------|
| `check`        | `path`             | JSON `{ok, diagnostics}`. Runs the same checks as `fastc compile` (parse, resolve, types, capabilities, Power of 10) without emitting C. Each diagnostic is `{kind, rule_id, severity, span: {file, start, end, line, column}, message, hint}` |
| `prove`        | `path`, `function?`, `unresolved?` | JSON discharge report: per obligation a stable `id` (`PO-...`), `goal`, `status` (`proven`, `runtime`, `unknown`, `disproved`) and, when disproved, a `counterexample`. See [prove](prove.md) |
| `mutate`       | `path`, `function?`, `max?` | JSON mutation-testing report (`fastc.mutate.v1`): mutants of each function whose `@ensures` are proven, each `killed`, `survived` (a spec gap, with its diff), `inconclusive` or `stillborn`, and a score per function. See [mutate](mutate.md) |
| `review`       | `path`, `since?`, `format?` | Reviewer manifest, markdown or JSON (`format: "json"`, `fastc.review.v1`): every function's signature, capabilities, contracts with obligation IDs and statuses. With `since` (a git ref), only what changed, with weakened/strengthened flags and new capability grants. See [review](review.md) |
| `explain`      | `path`             | JSON summary of every function, the same as `fastc explain` |
| `context`      | `path`, `module?`  | Markdown list of signatures and contracts, grouped by module. `module` keeps one module and its submodules |
| `diff`         | `old`, `new`, `format?`, `deny_weakening?` | Semantic diff, markdown or JSON (`format: "json"`): added, removed and changed function signatures, plus `spec_weakened` findings for contracts that got weaker. With `deny_weakening: true` a weakening sets `isError` |
| `caps_summary` | `path`             | JSON capability graph: which functions take which `Cap*` tokens |

`tools/list` is the source of truth for the input schemas.

## Worked example

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"shell","version":"1"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"caps_summary","arguments":{"path":"examples/capabilities_demo.fc"}}}' \
  | fastc mcp
```

The output has two lines, because the notification gets no reply. The
second line is:

```json
{"id":2,"jsonrpc":"2.0","result":{"content":[{"type":"text","text":"{\n  \"schema\": \"fastc.caps.v1\",\n  \"functions\": [\n    {\"name\": \"count_files_read\", \"caps\": [\"CapFsRead\"]},\n    {\"name\": \"main\", \"caps\": []}\n  ],\n  \"summary\": {\n    \"total_functions\": 2,\n    \"capability_using\": 1,\n    \"capabilities_seen\": [\"CapFsRead\"]\n  }\n}\n"}],"isError":false}}
```

A `check` call on a file with a type error returns `isError: false`
(diagnostics are a normal answer) with a diagnostic such as:

```json
{
  "kind": "compile_error",
  "rule_id": "E_TYPE",
  "severity": "error",
  "span": {"file": "ty.fc", "start": 43, "end": 58, "line": 3, "column": 5},
  "message": "type mismatch: expected `i64`, got `i32`",
  "hint": "fastC never converts numbers implicitly; write `cast(i64, <expr>)`"
}
```

## Errors

There are two kinds of error, as the MCP specification describes.

**Tool errors** are reported inside a normal result with
`"isError": true`, so the model sees them and can react. Examples: the
file does not exist, or it does not parse (for `explain`, `context`,
`diff`, `caps_summary`, `prove`, `mutate` and `review`).

```json
{"jsonrpc":"2.0","id":4,"result":{"content":[{"type":"text","text":"Failed to read nope.fc: No such file or directory (os error 2) (paths are relative to /home/me/my_project)"}],"isError":true}}
```

**Protocol errors** use the JSON-RPC `error` key:

| Code     | Meaning |
|----------|---------|
| `-32700` | Parse error: the line was not valid JSON |
| `-32601` | Method not found (for example `resources/list`; the server only offers tools) |
| `-32602` | Invalid params: a required argument is missing, or the tool name is unknown |

```json
{"jsonrpc":"2.0","id":6,"error":{"code":-32602,"message":"Unknown tool: 'bogus'. Available: check, prove, mutate, review, explain, context, diff, caps_summary"}}
```

## Stability

The tool list is additive. New tools may appear in later releases, and
existing tools keep their argument shape. Clients should read
`tools/list` rather than hard-code the list.

## See also

- [prove](prove.md): backs the `prove` tool
- [mutate](mutate.md) and [review](review.md): back the `mutate` and `review` tools
- [explain](explain.md): backs the `explain` tool
- [context](context.md): backs the `context` tool
- [diff](diff.md): backs the `diff` tool
