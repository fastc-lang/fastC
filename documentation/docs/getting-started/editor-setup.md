# Editor Setup

Configure your editor for the best FastC development experience.

## VS Code

### Language Server (Recommended)

FastC includes a Language Server Protocol (LSP) implementation for rich editor support.

#### Building the LSP

```bash
cd fastc
cargo build --release -p fastc-lsp
```

The binary is at `target/release/fastc-lsp`.

#### VS Code Configuration

Create or edit `.vscode/settings.json` in your workspace:

```json
{
    "fastc.serverPath": "/path/to/fastc/target/release/fastc-lsp"
}
```

### Syntax Highlighting

FastC syntax is similar to C. You can use C syntax highlighting as a fallback:

1. Open a `.fc` file
2. Click the language mode in the status bar (bottom right)
3. Select "Configure File Association for '.fc'"
4. Choose "C"

### Recommended Extensions

- **C/C++** by Microsoft - Provides C syntax highlighting
- **Error Lens** - Inline error display

## Tree-sitter highlighting

Use [fastc-lang/tree-sitter-fastc](https://github.com/fastc-lang/tree-sitter-fastc)
for fastC syntax highlighting. The language server is optional. Start with
a checkout and record its commit for the editor configuration.

```bash
git clone https://github.com/fastc-lang/tree-sitter-fastc.git
cd tree-sitter-fastc
git rev-parse HEAD
```

In the examples below, replace `COMMIT` with that hash. Run the shell
commands from the grammar checkout. Paths assume the default Linux setup.

### Neovim

With the Tree-sitter CLI and a C compiler installed, build the parser
and install the highlight query on [Neovim's runtime path](https://neovim.io/doc/user/treesitter.html).

```bash
mkdir -p ~/.config/nvim/{parser,queries/fastc}
tree-sitter build -o ~/.config/nvim/parser/fastc.so
cp queries/highlights.scm ~/.config/nvim/queries/fastc/
```

Add this to `init.lua` so both source and spec files start highlighting.

```lua
vim.filetype.add({ extension = { fc = "fastc", fcs = "fastc" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "fastc",
  callback = function() vim.treesitter.start() end,
})
```

### Helix

Add the language and grammar to `~/.config/helix/languages.toml`
([Helix language guide](https://docs.helix-editor.com/guides/adding_languages.html)).

```toml
[[language]]
name = "fastc"
scope = "source.fastc"
file-types = ["fc", "fcs"]
roots = ["fastc.toml"]
comment-token = "//"

[[grammar]]
name = "fastc"
source = { git = "https://github.com/fastc-lang/tree-sitter-fastc", rev = "COMMIT" }
```

Install the query, fetch and build the parser, then restart Helix.

```bash
mkdir -p ~/.config/helix/runtime/queries/fastc
cp queries/highlights.scm ~/.config/helix/runtime/queries/fastc/
hx --grammar fetch
hx --grammar build
hx --health fastc
```

### Zed

Create a local [Zed language extension](https://zed.dev/docs/extensions/languages).
Put the highlight query beside the language configuration.

```bash
mkdir -p ../zed-fastc/languages/fastc
cp queries/highlights.scm ../zed-fastc/languages/fastc/
```

Create `../zed-fastc/extension.toml` with the pinned grammar revision.

```toml
id = "fastc"
name = "fastC"
version = "0.1.0"
schema_version = 1
authors = ["Local"]
description = "fastC syntax highlighting"
repository = "https://github.com/fastc-lang/tree-sitter-fastc"

[grammars.fastc]
repository = "https://github.com/fastc-lang/tree-sitter-fastc"
rev = "COMMIT"
```

Create `../zed-fastc/languages/fastc/config.toml` with these settings.

```toml
name = "fastC"
grammar = "fastc"
path_suffixes = ["fc", "fcs"]
line_comments = ["// "]
```

In Zed's Extensions view, choose **Install Dev Extension**, select
`zed-fastc`, then open a `.fc` file and check that the language selector
shows **fastC**.

## Vim/Neovim

### Vim fallback

If you don't use Tree-sitter or the fastC language server, add this to
`.vimrc` or `init.vim`:

```vim
" Treat .fc files as C for syntax highlighting
autocmd BufRead,BufNewFile *.fc set filetype=c
```

### LSP with nvim-lspconfig

If using Neovim with nvim-lspconfig:

```lua
local lspconfig = require('lspconfig')
local configs = require('lspconfig.configs')

-- Define FastC LSP
if not configs.fastc then
  configs.fastc = {
    default_config = {
      cmd = { '/path/to/fastc-lsp' },
      filetypes = { 'fastc' },
      root_dir = lspconfig.util.root_pattern('fastc.toml', '.git'),
    },
  }
end

lspconfig.fastc.setup{}
```

If you skipped the Neovim configuration above, add filetype detection in `~/.config/nvim/ftdetect/fastc.vim`:

```vim
autocmd BufRead,BufNewFile *.fc,*.fcs set filetype=fastc
```

## Emacs

### Basic Setup

Add to your Emacs config:

```elisp
;; Associate .fc files with c-mode for syntax highlighting
(add-to-list 'auto-mode-alist '("\\.fc\\'" . c-mode))
```

### With eglot (LSP)

```elisp
(require 'eglot)
(add-to-list 'eglot-server-programs
             '(c-mode . ("/path/to/fastc-lsp")))
```

## Sublime Text

### Syntax Highlighting

1. Open a `.fc` file
2. Go to View > Syntax > Open all with current extension as... > C

### Build System

Create `FastC.sublime-build`:

```json
{
    "cmd": ["fastc", "check", "$file"],
    "selector": "source.c",
    "file_patterns": ["*.fc"],
    "working_dir": "$file_path"
}
```

## Command Line Workflow

If you prefer minimal editor setup, use the CLI tools:

```bash
# Check for errors
fastc check src/main.fc

# Format code
fastc fmt src/main.fc

# Build and run
fastc run
```

### Watch Mode (with external tools)

Use `watchexec` or `entr` for auto-rebuild:

```bash
# Using watchexec
watchexec -e fc -- fastc check src/main.fc

# Using entr
find src -name '*.fc' | entr fastc check src/main.fc
```

## LSP Features

The FastC language server provides:

- **Diagnostics** - Compile errors as you type; since 1.4, disproved proof obligations as warnings with their counterexample, and V3 blockers as errors
- **Hover** - Since 1.4, a function's signature, capabilities, contracts and the proof status of each obligation; standard library entries from `fastc doc`; refined types' predicates
- **Code actions** - Since 1.4, the compiler's fix-its (what `fastc fix` applies) and Z3-verified `@requires` repairs as Quick Fixes
- **Go to Definition** - Jump to function/type definitions
- **Document Symbols** - Outline view of functions and types

See [Language Server](language-server.md) for the details.

## Tips

1. **Proofs run in the background** - The LSP checks on every change and proves once you pause typing
2. **Use fastc check** - Quick validation without full compilation
3. **Format on save** - Configure your editor to run `fastc fmt`

## Troubleshooting

### LSP not connecting

1. Check the server path is correct
2. Ensure the binary has execute permissions
3. Check editor's LSP logs for errors

### No syntax highlighting

Ensure `.fc` files are associated with C syntax as a fallback.

### Errors not showing

Run `fastc check` manually to verify the file has errors. Some editors need explicit save to trigger diagnostics.
