# Project Management

FastC projects are configured with `fastc.toml` and can be scaffolded with CLI commands.

## Creating Projects

### fastc new

Create a new project in a new directory:

```bash
fastc new my_project
cd my_project
```

With `--specs` (since 1.4), the project also gets `specs/clamp.fcs` (an example [spec file](../language/spec-files.md)), `src/clamp.fc` implementing it, `mod clamp;` in the entry file, and a `specs.lock` approving the example. Since 1.6 it also gets the gate around the specs: commented `[verification]` (V3) and `[specs]` tables in `fastc.toml`, approved in `specs.lock`; a CI workflow, `.github/workflows/specs.yml`, that runs `fastc verify --level V3` and the spec checks and rejects spec approvals without a maintainer's `spec-approved` label; and `.github/CODEOWNERS` for `specs/`, `specs.lock`, `fastc.toml` and `.github/` (replace its `@OWNER`). See [fastc new --specs](spec.md#fastc-new-specs):

```bash
fastc new my_project --specs
cd my_project
fastc spec check
```

Since 1.6, `--template parser`, `--template out-param` or
`--template state-machine` starts `src/main.fc` from a program in that
shape that passes `fastc verify --level V3` as written, with tests: a
parser over `ref(Vec[u8])` with a cursor (reads through a helper that
returns -1 past the end, counters bounded by what was consumed), a
function writing to an `mref(Vec)` out-parameter, and a state struct
whose transition function is over integers. `--print` prints the
program instead of creating a project (`fastc new --print --template
parser`); `--build make|cmake|meson` picks the build system with them.
The same programs are in `examples/templates/`.

With `--parallel-agents` (since 1.6), `AGENTS.md` also gets a
section for several agents working at once: one agentvfs fork or git
worktree per task, checkpoints and roll back instead of weakening, the
shared proof cache, and [grite](https://github.com/tokenshore/grite) for
claiming tasks and filing spec-change requests. The grite part is under the
`## Grite` heading `grite init` looks for, so running `grite init` later
keeps the file as it is. `fastc new` runs no other tool. See
[Parallel agents](../guides/parallel-agents.md).

```bash
fastc new my_project --specs --parallel-agents
```

For coding agents (since 1.6), `fastc new` also writes `CLAUDE.md` and
installs the fastC skill in `.claude/skills/fastc` and
`.agents/skills/fastc`; `--no-agent-files` skips them, and
`--claude-permissions` adds a `.claude/settings.json` that lets Claude
Code run `fastc` commands. See [Coding agents](agents.md).

### fastc init

Initialize a project in an existing directory:

```bash
mkdir my_project
cd my_project
fastc init
```

## Project Types

Specify the project type with `-t` or `--type`:

```bash
# Binary application (default)
fastc new my_app -t binary

# Library
fastc new my_lib -t library

# FFI wrapper library
fastc new my_wrapper -t ffi-wrapper
```

## Build Templates

Choose a build system template with `--template`:

```bash
# GNU Make (default)
fastc new my_project --template make

# CMake
fastc new my_project --template cmake

# Meson
fastc new my_project --template meson
```

## Project Structure

### Binary Project

```
my_project/
├── fastc.toml          # Project configuration
├── AGENTS.md           # Notes for AI coding agents
├── README.md
├── Makefile            # Optional build script (or CMakeLists.txt/meson.build)
├── src/
│   └── main.fc         # Entry point
└── build/              # Output directory (created by fastc build)
```

### Library Project

```
my_lib/
├── fastc.toml
├── Makefile
├── src/
│   └── lib.fc          # Library source
└── build/
```

## fastc.toml

The project configuration file.

### Minimal Configuration

```toml
[package]
name = "my_project"
```

### Full Configuration

```toml
[package]
name = "my_project"
version = "0.1.0"
type = "binary"         # binary, library, or ffi-wrapper

[build]
include_dirs = ["include", "vendor"]
link_libs = ["pthread", "ssl"]

[verification]
default = "V2"          # level for `fastc build`
release = "V3"          # level for `fastc build --release` (V3 by default since 2.0; "V2" opts out)
allow_unknown = false   # at V3, accept `unknown` obligations (check stays in)
allow_runtime_checks = false # at V3, accept unproven safety checks (since 1.6)
prove_rlimit = 10000000 # Z3 resource limit per query: decides proofs, deterministically
prove_rlimit_max = 160000000 # ceiling of adaptive effort (since 1.6; default 16 x prove_rlimit)
prove_timeout_ms = 60000 # wall-clock safety net per query (machine load)
solver = "z3"           # since 1.6: "z3", "cvc5", "portfolio" or "cross-check"

[specs]
weakened = "deny"       # unapproved weakened/removed spec, or no specs.lock: "deny" or "warn"
changed = "deny"        # unapproved new or changed (not weaker) spec: "deny" or "warn"
unimplemented = "deny"  # since 1.5: a spec no function implements: "deny" or "warn"
approvers = []          # since 1.5: OpenSSH allowed_signers lines; non-empty, approvals must be signed (see fastc spec)

[lints]
misleading_contracts = "warn"   # contracts that mislead (MC001..MC007): "warn" or "deny" (since 1.4)

[dependencies]
# Git dependency with tag
mylib = { git = "https://github.com/user/mylib", tag = "v1.0.0" }

# Git dependency with branch
utils = { git = "https://github.com/user/utils", branch = "main" }

# Git dependency with specific commit
core = { git = "https://github.com/user/core", rev = "0123456789abcdef0123456789abcdef01234567" }

# Local path dependency
local = { path = "../local_lib" }
```

### Package Section

| Field | Description | Default |
|-------|-------------|---------|
| `name` | Project name | Required |
| `version` | Semantic version | `0.1.0` |
| `fastc` | Supported compiler versions, as a semver requirement. A compiler outside the range refuses to build the package. | (none) |
| `type` | Project type | `binary` |
| `strict_modules` | Require a complete `//!` header on every inline `mod` in the project's own sources (see [Modules](../language/modules.md#strict-mode)). Since 1.4. | `false` |

### Build Section

| Field | Description |
|-------|-------------|
| `include_dirs` | Header directories, passed to the C compiler as `-I <dir>` by `fastc build --cc` and `fastc run`, for the project and then every dependency, once each. A relative entry is resolved against the directory of the `fastc.toml` that lists it. The project's entries may be relative or absolute; a dependency's must be relative and stay inside the dependency (no `..`). No entry may be empty or start with `-`, so an entry can never become a compiler flag. The generated C includes only fastC's runtime header, so these directories are for headers your own C files or `--cflags` (e.g. `-include config.h`) name. Before 1.4 this field was ignored. |
| `link_libs` | Libraries to link, as names for `-l` (`["sqlite3"]` links `-lsqlite3`). `fastc build --cc` and `fastc run` link the project's libraries and every dependency's, once each. Each entry must be a plain library name: letters, digits, `_`, `.`, `+`, `-`, not starting with `-`. Before 1.4 this field was ignored. |

### Verification Section

Sets the [verification level](prove.md#verification-levels) for project builds. Every field is optional, and a missing table means the defaults below.

| Field | Description | Default |
|-------|-------------|---------|
| `default` | Level for `fastc build` and `fastc run`: `"V0"`, `"V1"`, `"V2"` or `"V3"` | `"V2"` |
| `release` | Level for `fastc build --release` and `fastc run --release` | `"V3"` (since 2.0; `"V2"` in 1.x) |
| `allow_unknown` | At V3, let an obligation the solver gave up on (`unknown`) pass. Its runtime check stays in | `false` |
| `allow_runtime_checks` | Since 1.6 ([RFC 0014](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0014-v3-no-runtime-traps.md)). At V3, let unproven safety checks (overflow, division, shift, bounds), unproven calls into the standard library and functions whose C keeps a trap pass, with their runtime checks: the 1.5 rule. The verdict lists each under `runtime_checks_allowed` | `false` |

`fastc build --level <LEVEL>` overrides both `default` and `release` for one build. Since 2.0 (unreleased, [#50](https://github.com/fastc-lang/fastC/issues/50)) `release` defaults to `"V3"`: a release build fails on any `@ensures`, call-site obligation or safety check that is not proven, and the error ends with how many remain and the migration path (`fastc fix --v3`, or `release = "V2"` / `allow_runtime_checks = true` to opt out). In 1.x it defaulted to `"V2"`; set `release = "V2"` to keep that behaviour. Unknown keys and invalid levels are rejected:

```text
manifest error: failed to parse fastc.toml: TOML parse error at line 6, column 11
  |
6 | default = "V9"
  |           ^^^^
invalid verification level "V9": expected one of "V0", "V1", "V2", "V3"
```

### Specs Section

*Since 1.4.* What `fastc build`, `fastc run` and `fastc spec check` do when a spec item in `specs/` is not approved in `specs.lock`. See [fastc spec](spec.md#specs-in-fastctoml).

| Field | Applies to | Default |
|-------|------------|---------|
| `weakened` | items weakened or removed since approval, and every item when there is no `specs.lock` | `"deny"` |
| `changed` | new items, and items changed without getting weaker | `"deny"` |
| `unimplemented` | since 1.5: spec items (`spec fn`) no function implements with `@implements` | `"deny"` |
| `approvers` | since 1.5: who may approve ([Signed approvals](spec.md#signed-approvals)) | `[]` |

`"deny"` fails the build; `"warn"` prints a warning. A lock entry edited by hand always fails.

**These settings are approved with the specs** (since 1.5, [#214](https://github.com/fastc-lang/fastC/issues/214)). In a project with `specs/` or a `specs.lock`, the gate's own settings, which are the `[specs]` table above, `[verification]` `default`, `release`, `allow_unknown` and (since 1.6) `solver` and `prove_rlimit_max`, and `[lints] misleading_contracts`, are recorded in `specs.lock` when a person runs `fastc spec approve`. A setting that differs from the approved one (or, with no record, from the defaults) fails `fastc build`, `fastc run` and `fastc spec check` until it is approved, whichever way it changed; `fastc spec check --since` flags any change to them. The solver budget (`prove_rlimit`, `prove_timeout_ms`) is not part of it. See [fastc spec](spec.md#the-gate-settings).

### Dependencies Section

Since 1.6, Git dependencies need a full commit `rev` or
`sha256` in the manifest, or a matching pin in `fastc.lock`. For the tag
and branch examples below, run [`fastc lock`](lock.md) before building.
[`fastc add`](add.md) records pins when adding a dependency. Local path
dependencies need no pin.

```toml
[dependencies]
# Tag (recommended for releases)
dep1 = { git = "https://...", tag = "v1.0.0" }

# Branch (for development)
dep2 = { git = "https://...", branch = "main" }

# Commit (for exact reproducibility)
dep3 = { git = "https://...", rev = "0123456789abcdef0123456789abcdef01234567" }

# Local path (for development)
dep4 = { path = "../sibling_project" }
```

## Lock File

`fastc.lock` records exact dependency versions:

```toml
# This file is auto-generated by fastc. Do not edit.

[[package]]
name = "mylib"
version = "1.0.0"
source = "git+https://github.com/user/mylib?tag=v1.0.0"
resolved = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[package]]
name = "utils"
version = "0.5.0"
source = "git+https://github.com/user/utils?branch=main"
resolved = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
```

**Commit this file** for reproducible builds.

## Modules

Multi-file projects use the module system. The two files below build and
run together with `fastc run` (the program exits with 42); `src/main.fc`
alone does not compile, because `utils::helper` lives in the other file.

### src/main.fc

<!-- doc-test: expect-error "module 'utils' not found" -->
```fastc
mod utils;        // Loads src/utils.fc (or src/utils/mod.fc)

fn main() -> i32 {
    return utils::helper();   // or: use utils::helper; then helper()
}
```

### src/utils.fc

```fastc
pub fn helper() -> i32 {
    return 42;
}
```

### Module Resolution

For `mod foo;`, fastC checks beside the source file even without a manifest. For `src/main.fc` it looks for both paths.

1. `src/foo.fc` - Single file module
2. `src/foo/mod.fc` - Directory module

## Build System Integration

### Makefile (default)

```makefile
.PHONY: all clean

all: build/main

build/main.c: $(wildcard src/*.fc)
	fastc compile src/main.fc -o $@ --emit-header

# fastc compile wrote build/fastc_runtime.h next to build/main.c
build/main: build/main.c
	$(CC) $< -o $@ -lm

clean:
	rm -rf build/
```

### CMakeLists.txt

```cmake
cmake_minimum_required(VERSION 3.10)
project(my_project)

# Custom command to run fastc
add_custom_command(
    OUTPUT ${CMAKE_BINARY_DIR}/main.c
    COMMAND fastc compile ${CMAKE_SOURCE_DIR}/src/main.fc -o ${CMAKE_BINARY_DIR}/main.c
    DEPENDS ${CMAKE_SOURCE_DIR}/src/main.fc
)

add_executable(main ${CMAKE_BINARY_DIR}/main.c)
target_include_directories(main PRIVATE $ENV{FASTC_RUNTIME})
```

### meson.build

```meson
project('my_project', 'c')

fastc = find_program('fastc')

main_c = custom_target('main_c',
    input: 'src/main.fc',
    output: 'main.c',
    command: [fastc, 'compile', '@INPUT@', '-o', '@OUTPUT@']
)

executable('main', main_c)
```

## Workflow

### Development

```bash
# Create project
fastc new my_project
cd my_project

# Edit code
vim src/main.fc

# Check for errors
fastc check src/main.fc

# Build and run
fastc run

# Format code
fastc fmt src/main.fc
```

### Release

```bash
# Build release
fastc build --cc --release

# Run release
./build/main
```

## See Also

- [Build & Run](build-run.md) - Building projects
- [Build Systems](../c-interop/build-systems.md) - Integration details
