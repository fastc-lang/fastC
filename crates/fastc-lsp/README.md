# FastC Language Server

Language Server Protocol (LSP) implementation for FastC.

## Features

- **Diagnostics** - Compile errors as you type; disproved proof obligations (with their counterexample) as warnings and V3 blockers as errors, from a background `fastc prove`
- **Hover** - A function's signature, capabilities, contracts and each obligation's proof status; standard library entries; refined types' predicates
- **Code actions** - The compiler's fix-its (what `fastc fix` applies) and Z3-verified `@requires` repairs as Quick Fixes
- **Spec files** - Diagnostics for `specs/*.fcs` (errors, unimplemented specs, approval state from `specs.lock`, read-only), spec clauses in an implementation's hover, implementations and their proof status in a spec's hover, navigation between `@implements(...)` and the spec
- **Formatting** - `fastc fmt` for `.fc` and `.fcs` files
- **Go to Definition** - Navigate to function and type definitions
- **Workspace Support** - Multi-file project support

See the [Language Server guide](https://docs.fastc-lang.com/getting-started/language-server/) for details and settings.

## Installation

```bash
# Build from source
cargo install --path .

# Or build the workspace
cargo build --release -p fastc-lsp
```

## Editor Setup

### VS Code

Install the FastC extension or configure manually:

```json
{
  "fastc.lsp.path": "/path/to/fastc-lsp"
}
```

### Neovim (nvim-lspconfig)

```lua
local lspconfig = require('lspconfig')
local configs = require('lspconfig.configs')

configs.fastc = {
  default_config = {
    cmd = { 'fastc-lsp' },
    filetypes = { 'fastc' },
    root_dir = lspconfig.util.root_pattern('fastc.toml', '.git'),
  },
}

lspconfig.fastc.setup{}
```

### Helix

Add to `~/.config/helix/languages.toml`:

```toml
[[language]]
name = "fastc"
scope = "source.fastc"
file-types = ["fc", "fcs"]
language-servers = ["fastc-lsp"]

[language-server.fastc-lsp]
command = "fastc-lsp"
```

## Usage

The language server is typically started automatically by your editor. For manual testing:

```bash
# Start the server (communicates via stdio)
fastc-lsp
```

## Documentation

- [Editor Setup Guide](https://docs.fastc-lang.com/getting-started/editor-setup/)
- [FastC Documentation](https://docs.fastc-lang.com)

## License

This project is licensed under the [MIT License](../../LICENSE).
