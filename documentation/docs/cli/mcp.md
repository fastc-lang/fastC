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

Most clients also load the [fastC Agent Skill](https://github.com/fastc-lang/fastC/blob/main/skills/fastc/SKILL.md)
(`skills/fastc/` in the repository: a `SKILL.md` plus `references/`).
It teaches the syntax and the prove → counterexample → fix loop, and the
MCP tools give the agent structured results while it follows that loop.
Each section below says where to put the skill directory.

The Claude Code, Codex CLI and OpenCode instructions were re-checked on
2026-12-20 against the installed versions named in each section, with
the agent harness in
[`benchmarks/agent-harness/`](https://github.com/fastc-lang/fastC/tree/main/benchmarks/agent-harness),
which creates a project with these exact files and runs each agent on it.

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

In an interactive session Claude Code asks you to approve a server from
`.mcp.json` the first time it sees it. Until then `claude mcp list`
shows `fastc: fastc mcp - ⏸ Pending approval (run `claude` to approve)`.
Headless runs (`claude -p`) skip that dialog and load `.mcp.json`
directly. For scripts, `--mcp-config .mcp.json --strict-mcp-config`
loads this server and no other. Older docs mention
`~/.claude/mcp.json`, but current Claude Code does not read that file.

The tools are named `mcp__fastc__check`, `mcp__fastc__prove`, and so
on. To allow all of them without a prompt, add `"mcp__fastc"` to
`permissions.allow` in `.claude/settings.json`, or pass
`--allowedTools mcp__fastc`. Claude Code ignores `permissions` in a
project's `.claude/settings.json` until you have accepted the workspace
trust dialog there; a headless run in a new directory prints
`Ignoring 4 permissions.allow entries from .claude/settings.json: this
workspace has not been trusted`. Use `--allowedTools` for scripts.
Claude Code may also defer MCP tool schemas: the model first looks the
tools up (a `ToolSearch` call), then calls them.

**Skill:** `fastc new` and `fastc init` (since 1.6) install it in
`.claude/skills/fastc` and write a short `CLAUDE.md`; for another project,
copy `skills/fastc` to `.claude/skills/fastc` (this project) or
`~/.claude/skills/fastc` (every project). To let Claude Code run `fastc`
without asking, see [Coding agents](agents.md#claude-code-permissions).

**Check it works:**

```text
$ claude -p "Call the fastc check tool on src/main.fc and print its ok field" \
    --mcp-config .mcp.json --strict-mcp-config --allowedTools mcp__fastc
The fastc MCP check tool returned ok: true for src/main.fc, with no diagnostics.
```

In an interactive session, `/mcp` lists the fastc tools and `/skills`
lists `fastc`.

Tested with Claude Code 2.1.292 on 2026-12-20: `.mcp.json` with
`--mcp-config` and without it, `claude mcp list`, the project skill
(listed in the session's skills), and tool calls (`check`, `prove`,
`mutate`) in headless runs. The three `claude mcp add` scopes were
tested on 2026-12-19.

### Codex CLI

```bash
codex mcp add fastc -- fastc mcp
```

This adds a global server to `~/.codex/config.toml` (or
`$CODEX_HOME/config.toml`). For one project, put the same block in
`.codex/config.toml` in the project root:

```toml
[mcp_servers.fastc]
command = "fastc"
args = ["mcp"]
# Let `codex exec` call the tools. Without it, every call in a
# non-interactive run fails with "MCP tool call requires approval,
# but approval policy is never".
default_tools_approval_mode = "approve"
```

Codex reads a project's `.codex/config.toml` only when the project is
trusted. In an untrusted project, `codex exec` ignores it and warns:
`Untrusted project-local configuration is disabled. Run codex exec
--trust to allow project configuration and MCP servers ...`. You can
trust the project once in the TUI or with `codex exec --trust`. Both
save the trust in your user config. To try it without changing any
config, pass the keys on the command line:

```bash
codex exec -s workspace-write -c 'approval_policy="never"' \
  -c 'mcp_servers.fastc.command="fastc"' -c 'mcp_servers.fastc.args=["mcp"]' \
  -c 'mcp_servers.fastc.default_tools_approval_mode="approve"' \
  "Call the fastc check tool on src/main.fc and print its ok field"
```

**Skill and instructions:** `fastc new` and `fastc init` (since 1.6)
install the skill in `.agents/skills/fastc`; elsewhere, copy
`skills/fastc` there. Codex also reads `AGENTS.md`, and `fastc new` writes
one.

**Check it works:** `codex mcp list` shows the server as enabled (it
does not start it):

```text
Name   Command  Args  Env  Cwd  Status   Auth
fastc  fastc    mcp   -    -    enabled  Unsupported
```

(`Auth: Unsupported` is normal for a stdio server.) The `codex exec`
command above should answer `ok: true`. With `--json`, each call shows
up as an `mcp_tool_call` item with `"server":"fastc"`.

Tested with Codex CLI 0.179.0 on 2026-12-20: the `-c` overrides, the
untrusted-project warning, `default_tools_approval_mode`, the
`.agents/skills` skill (listed as available) and tool calls in
`codex exec`. `codex mcp add` and `codex mcp list` were tested with
0.178.0 on 2026-12-19, and were not re-run because they change the
global config.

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
its sixteen tools.

**Not re-verified.** Gemini CLI was not installed on the test machine
on 2026-12-19 or 2026-12-20. The format above follows the Gemini CLI
documentation. Gemini CLI also reads `AGENTS.md`-style context files
(`GEMINI.md` by default); point it at the skill by hand if you want it.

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

**Not re-verified** on 2026-12-20. The config format was checked
against VS Code 1.127.0 on 2026-12-19 (`code --help` lists `--add-mcp`).
It has not been run end to end: Copilot agent mode needs a signed-in GUI
session.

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
dot and lists sixteen tools.

**Not re-verified.** Cursor 3.29.9 is installed on the test machine
but needs a signed-in GUI session.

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

**Skill:** copy `skills/fastc` to `.agents/skills/fastc` in the project
(the same place Codex uses). OpenCode 2.4.1 also watches these skill folders:
`~/.agents/skills`, `~/.claude/skills` and `~/.config/opencode/skills`.

**Check it works:** start a run with logs on, and look for the
connection line:

```text
$ opencode run --standalone --print-logs --log-level info "say hi" 2>&1 | grep "mcp connected"
... message="mcp connected" server=fastc tools=8 ... directory=/path/to/project ...
```

`opencode mcp list` talks to OpenCode's background service. On the
test machine it failed when that service was already running, and
`opencode mcp list --standalone` printed `No MCP servers configured`
even though the project config was loaded, so it is not a reliable
check in 2.4.1.

Tested with OpenCode 2.4.1 on 2026-12-20: `opencode mcp add` (writes
the file above), the server connecting with all eight tools in
`opencode run`, and the project skill directory being loaded. **No
tool call was made end to end**: the default model's provider key on
the test machine had expired, so every run stopped with an
authentication error before the model replied.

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
| `tools/list`  | The sixteen tools and their input schemas |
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
| `verify` | `level?`, `no_run?`, `args?` | The [project verification](agents.md#fastc-verify) report from `fastc verify --output-format json`, including failed steps. Runs tests and, for binaries, runs main with the string array `args`. Set `no_run` to skip main and omit `args`. |
| `guide` | `topic?` | Text from `fastc guide`. The default topic is `overview`. |
| `check`        | `path`             | JSON `{ok, diagnostics}`, plus `spec_bindings` when the file implements specs. Runs the same checks as `fastc compile` (parse, resolve, types, capabilities, Power of 10) without emitting C. Each diagnostic is `{kind, rule_id, severity, span: {file, start, end, line, column}, message, hint}`. `spec_bindings` (since 1.4) lists each `@implements` as `{function, spec, spec_file}`; it is present only when the file checks and implements at least one spec |
| `prove`        | `path`, `level?`, `function?`, `unresolved?`, `hide_entry_checks?` | JSON discharge report: per obligation a stable `id` (`PO-...`), `goal`, `status` (`proven`, `runtime`, `unknown`, `disproved`) and, when disproved, a `counterexample`; plus a `verdict`: would `fastc build --level <level>` pass (`passes`), and the `blocking` obligations. `level` (`"V0"`..`"V3"`, since 1.3) defaults to the project's `[verification] default`. Since 1.4 also `spec_bindings` when the file implements specs, as for `check`. Since 1.6 the `verdict` lists the `assumptions` it rests on and the `trusted` components ([assumptions](assumptions.md)); surface them with the verdict. See [prove](prove.md#will-v3-pass) |
| `mutate`       | `path`, `function?`, `max?` | JSON mutation-testing report (`fastc.mutate.v1`): mutants of each function whose `@ensures` are proven, each `killed`, `survived` (a spec gap, with its diff), `inconclusive` or `stillborn`, and a score per function. See [mutate](mutate.md) |
| `review`       | `path`, `level?`, `since?`, `format?` | Reviewer manifest, markdown or JSON (`format: "json"`, `fastc.review.v1`): every function's signature, capabilities, contracts with obligation IDs and statuses; the level it was checked at and where that came from, and whether it passes at that level and at V3. With `since` (a git ref), only what changed, with weakened/strengthened flags and new capability grants. Since 1.4 also the project's spec items, their implementations and approval state. Since 1.6 an Assumptions section first (`assumptions` and `trusted` in JSON). See [review](review.md) |
| `explain`      | `path`             | JSON summary of every function, the same as `fastc explain` |
| `context`      | `path`, `module?`  | Markdown list of signatures and contracts, grouped by module. `module` keeps one module and its submodules |
| `diff`         | `old`, `new`, `format?`, `deny_weakening?` | Semantic diff, markdown or JSON (`format: "json"`): added, removed and changed function signatures, plus `spec_weakened` findings for contracts that got weaker. Two spec files (`.fcs`, since 1.4) are compared spec by spec. With `deny_weakening: true` a weakening sets `isError` |
| `caps_summary` | `path`             | JSON capability graph: which functions take which `Cap*` tokens |
| `stdlib`       | `query?`, `format?` | The standard library, as `fastc doc`: with no `query`, every prelude module and its functions; with a module (`fs`), `module::fn` (`fs::read_bytes`), type (`Str`) or bare name (`from_cstr`), the signatures, `@requires` / `@ensures`, capabilities and doc comments. Markdown, or JSON (`fastc.doc.v1`) with `format: "json"`. Since 1.3 |
| `test`         | `path?`, `filter?`, `exact?`, `list?`, `level?` | Build and run the tests of a file or project, as [`fastc test`](test.md): the JSON report `{status, file, level, summary, obligations, tests: [{name, function, file, line, outcome, duration_ms, exit_code, signal, message, stdout, stderr}]}`, with `isError: true` when a test failed; the `{status: "error", diagnostics}` envelope when the tests do not build. `filter` is an array of substrings. Since 1.5 |
| `fix_v3`       | `path`, `write?`   | [`fastc fix --v3`](fix.md#-v3-proven-clauses-for-v3-since-16): the clauses Z3 proved unblock V3 (loop `@invariant`s, exact `@ensures`, `@requires` on functions with no contract), added one at a time; dry run unless `write: true`. JSON `{file, written, added, blocking_before, blocking_after, passes, trials}`. Never changes a clause or adds a `@requires` to a function with a contract. Since 1.6 |
| `spec_check`   | `path?`, `level?`  | Read-only `fastc spec check` for the project containing `path` (default: the server's working directory): every spec implemented, met at its level, and approved in `specs.lock`. JSON `fastc.spec_check.v1` with `passes`. See [spec](spec.md). Since 1.4 |
| `plan`         | `since?`           | The project's work orders, as [`fastc plan --json`](plan.md) (`fastc.plan.v1`): per approved spec function its approved hash, files, dependencies, static status, gate and (since 2.0) `claim`, the lock resource to claim it with. Read-only. Since 2.0 |
| `merge_gate`   | `base`, `orders?`  | [`fastc merge-gate --base BASE`](merge-gate.md) on the server's project: the JSON report `fastc.merge_gate.v1` with `passes`, `checks`, `orders` and `remaining`, and `isError: true` when the change must not be merged. Runs project tests. Since 2.0 |

`tools/list` is the source of truth for the input schemas.

There is deliberately no tool that approves spec changes or writes `specs.lock`: approving a spec change is a human decision (`fastc spec approve`, run in a terminal). The server's instructions tell the agent never to edit `specs/` or `specs.lock` to make a check pass.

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
{"jsonrpc":"2.0","id":6,"error":{"code":-32602,"message":"Unknown tool: 'bogus'. Available: check, prove, mutate, review, explain, context, diff, caps_summary, stdlib, spec_check, test, fix_v3"}}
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
