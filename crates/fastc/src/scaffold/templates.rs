//! Template strings for project scaffolding

use super::{BuildTemplate, ProjectType};

/// Generate fastc.toml manifest content
pub fn manifest(name: &str, project_type: ProjectType) -> String {
    let type_str = match project_type {
        ProjectType::Binary => "binary",
        ProjectType::Library => "library",
        ProjectType::FfiWrapper => "ffi-wrapper",
    };

    format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
type = "{type_str}"

[build]
# Include directories for C compilation
# include_dirs = ["include"]

# Libraries to link
# link_libs = []

[dependencies]
# Git dependencies with version pinning
# example = {{ git = "https://github.com/user/example", tag = "v1.0.0" }}
# local_dep = {{ path = "../local_dep" }}
"#
    )
}

/// Generate main.fc for binary projects
pub fn main_fc(name: &str) -> String {
    format!(
        r#"// {name} - A FastC application

use io::println;

fn main() -> i32 {{
    println(cstr("Hello from {name}!"));
    return 0;
}}
"#
    )
}

/// Generate lib.fc for library projects
pub fn lib_fc(name: &str) -> String {
    format!(
        r#"// {name} - A FastC library

// Example function
fn add(a: i32, b: i32) -> i32 {{
    return (a + b);
}}

// Example constant
const VERSION: i32 = 1;
"#
    )
}

/// `specs/clamp.fcs` for `fastc new --specs` (#24).
pub fn clamp_fcs() -> String {
    r#"// Specifications for this project. Spec files hold `spec fn`
// declarations (contracts and a signature, no body) and `type` aliases,
// and cannot import anything. They are owned by people: a change here
// must be reviewed and approved with `fastc spec approve`, which records
// it in specs.lock. Coding agents implement specs; they never edit them.

/// `x` limited to the range `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@ensures(((x >= lo) && (x <= hi)) == (result == x))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
"#
    .to_string()
}

/// `src/clamp.fc`: implements `clamp::clamp`.
pub fn clamp_fc() -> String {
    r#"// Implements specs/clamp.fcs. The spec's @requires and @ensures are
// this function's contracts; `fastc spec check` proves them.

@implements(clamp::clamp)
pub fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}
"#
    .to_string()
}

/// The binary template's `main.fc`, calling the spec'd `clamp`.
pub fn with_clamp_main(main: &str) -> String {
    main.replacen("use io::println;", "mod clamp;\n\nuse io::println;", 1)
        .replacen("    return 0;", "    return clamp::clamp(0, 0, 100);", 1)
}

/// An entry file with `mod clamp;` added after its header comment.
pub fn with_clamp_mod(entry: &str) -> String {
    match entry.find("\n\n") {
        Some(i) => format!("{}\n\nmod clamp;{}", &entry[..i], &entry[i..]),
        None => format!("mod clamp;\n\n{}", entry),
    }
}

/// Generate lib.fc for FFI wrapper projects
pub fn ffi_lib_fc(name: &str) -> String {
    format!(
        r#"// {name} - A FastC FFI wrapper library

// Declare external C functions
extern "C" {{
    // Example: wrap a C library function
    // unsafe fn external_func(arg: i32) -> i32;
}}

// Safe wrapper around unsafe FFI
fn wrapped_function(x: i32) -> i32 {{
    // unsafe {{
    //     return external_func(x);
    // }}
    return x;
}}

// Export functions for C callers
fn {name}_init() -> i32 {{
    return 0;
}}

fn {name}_cleanup() -> void {{
    // Cleanup code here
}}
"#,
        name = name.replace('-', "_")
    )
}

/// Generate Makefile
pub fn makefile(name: &str, project_type: ProjectType) -> String {
    let src_file = match project_type {
        ProjectType::Binary => "main",
        ProjectType::Library | ProjectType::FfiWrapper => "lib",
    };

    let target = match project_type {
        ProjectType::Binary => name.to_string(),
        ProjectType::Library | ProjectType::FfiWrapper => {
            format!("lib{}.a", name.replace('-', "_"))
        }
    };

    let emit_header = if project_type == ProjectType::FfiWrapper {
        " --emit-header"
    } else {
        ""
    };

    let build_rule = match project_type {
        ProjectType::Binary => r#"$(TARGET): build/$(SRC_NAME).o
	$(CC) $(CFLAGS) -o $@ $< $(LDLIBS)"#
            .to_string(),
        ProjectType::Library | ProjectType::FfiWrapper => r#"$(TARGET): build/$(SRC_NAME).o
	$(AR) rcs $@ $<"#
            .to_string(),
    };

    format!(
        r#"# {name} - FastC project Makefile

# Configuration. `fastc run` / `fastc build` do the same job without
# make; this file is for projects that already use make.
FASTC ?= fastc
CFLAGS ?= -std=c11 -Wall -O2
LDLIBS ?= -lm
AR ?= ar

# Project
SRC_NAME = {src_file}
TARGET = {target}

# Directories
SRC_DIR = src
BUILD_DIR = build

# Rules
.PHONY: all clean check fmt

all: $(TARGET)

{build_rule}

build/$(SRC_NAME).o: build/$(SRC_NAME).c
	$(CC) $(CFLAGS) -c -o $@ $<

# Every module under src/ is part of the build. `fastc compile` also
# writes build/fastc_runtime.h next to the C file.
build/$(SRC_NAME).c: $(wildcard $(SRC_DIR)/*.fc) | $(BUILD_DIR)
	$(FASTC) compile $(SRC_DIR)/$(SRC_NAME).fc{emit_header} -o $@

$(BUILD_DIR):
	mkdir -p $(BUILD_DIR)

check:
	$(FASTC) check $(SRC_DIR)/$(SRC_NAME).fc

fmt:
	$(FASTC) fmt $(SRC_DIR)/$(SRC_NAME).fc

clean:
	rm -rf $(BUILD_DIR) $(TARGET)
"#
    )
}

/// Generate CMakeLists.txt
pub fn cmakelists(name: &str, project_type: ProjectType) -> String {
    let (src_file, target_type) = match project_type {
        ProjectType::Binary => ("main", "add_executable"),
        ProjectType::Library => ("lib", "add_library"),
        ProjectType::FfiWrapper => ("lib", "add_library"),
    };

    let emit_header = if project_type == ProjectType::FfiWrapper {
        " --emit-header"
    } else {
        ""
    };

    format!(
        r#"# {name} - FastC project CMakeLists.txt
cmake_minimum_required(VERSION 3.16)
project({name} C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)

# Find FastC compiler
find_program(FASTC fastc REQUIRED)

# Source files
set(FC_SOURCE "${{CMAKE_SOURCE_DIR}}/src/{src_file}.fc")
set(C_OUTPUT "${{CMAKE_BINARY_DIR}}/{src_file}.c")

# Custom command to compile FastC to C
add_custom_command(
    OUTPUT ${{C_OUTPUT}}
    COMMAND ${{FASTC}} compile ${{FC_SOURCE}}{emit_header} -o ${{C_OUTPUT}}
    DEPENDS ${{FC_SOURCE}}
    COMMENT "Compiling FastC to C"
)

# Build target
{target_type}({name} ${{C_OUTPUT}})

# Custom target for type-checking
add_custom_target(check
    COMMAND ${{FASTC}} check ${{FC_SOURCE}}
    COMMENT "Type-checking FastC source"
)

# Custom target for formatting
add_custom_target(fmt
    COMMAND ${{FASTC}} fmt ${{FC_SOURCE}}
    COMMENT "Formatting FastC source"
)
"#
    )
}

/// Generate meson.build
pub fn meson_build(name: &str, project_type: ProjectType) -> String {
    let (src_file, target_func) = match project_type {
        ProjectType::Binary => ("main", "executable"),
        ProjectType::Library => ("lib", "static_library"),
        ProjectType::FfiWrapper => ("lib", "static_library"),
    };

    let emit_header = if project_type == ProjectType::FfiWrapper {
        ", '--emit-header'"
    } else {
        ""
    };

    format!(
        r#"# {name} - FastC project meson.build
project('{name}', 'c',
  version: '0.1.0',
  default_options: ['c_std=c11', 'warning_level=2']
)

# Find FastC compiler
fastc = find_program('fastc', required: true)

# Generate C from FastC
fc_source = files('src/{src_file}.fc')
c_output = custom_target('{src_file}_c',
  input: fc_source,
  output: '{src_file}.c',
  command: [fastc, 'compile', '@INPUT@'{emit_header}, '-o', '@OUTPUT@']
)

# Build target
{name}_target = {target_func}('{name}', c_output)

# Type-check target
run_target('check',
  command: [fastc, 'check', fc_source]
)

# Format target
run_target('fmt',
  command: [fastc, 'fmt', fc_source]
)
"#
    )
}

/// Generate .gitignore
pub fn gitignore() -> String {
    r#"# Build outputs
/build/
*.o
*.a
*.so
*.dylib

# Generated C files
*.c
*.h
!src/*.h

# fastC proof and build caches (at any depth)
.fastc/

# Editor files
*.swp
*.swo
*~
.vscode/
.idea/

# OS files
.DS_Store
Thumbs.db
"#
    .to_string()
}

/// Generate README.md
pub fn readme(name: &str, project_type: ProjectType, build_template: BuildTemplate) -> String {
    let type_desc = match project_type {
        ProjectType::Binary => "A FastC application",
        ProjectType::Library => "A FastC library",
        ProjectType::FfiWrapper => "A FastC FFI wrapper library",
    };

    let run_line = match project_type {
        ProjectType::Binary => "fastc run                 # build, compile the C and run it\n",
        _ => "",
    };
    let alt_build = match build_template {
        BuildTemplate::Make => {
            "make                      # the same build through the generated Makefile"
        }
        BuildTemplate::CMake => {
            "cmake -S . -B build/cmake && cmake --build build/cmake   # through CMake"
        }
        BuildTemplate::Meson => {
            "meson setup build/meson && meson compile -C build/meson  # through Meson"
        }
    };

    format!(
        r#"# {name}

{type_desc}.

## Building

```bash
{run_line}fastc build               # compile src/ to C in build/
fastc build --cc          # ... and compile the C with cc
fastc check src/{entry}   # type-check only
fastc prove               # prove @requires / @ensures contracts (needs z3)
fastc test                # run the tests (`test "name" {{ ... }}` blocks)
fastc fmt src/{entry}     # format
{alt_build}
```

## Project Structure

```
{name}/
├── fastc.toml      # Project manifest
├── AGENTS.md       # Notes for AI coding agents
├── src/
│   └── *.fc        # FastC source files
└── build/          # Build outputs (generated)
```

## License

MIT
"#,
        entry = match project_type {
            ProjectType::Binary => "main.fc",
            _ => "lib.fc",
        }
    )
}

/// Generate AGENTS.md — the agent-facing entry point that ships with
/// every new fastC project (stage 1.6 / 2.1 DoD). Tells an LLM
/// (a) what language this is, (b) which compiler entry points
/// produce structured artifacts, (c) the capability and contract
/// surfaces it should query before generating code.
pub fn agents_md(name: &str, project_type: ProjectType) -> String {
    let type_desc = match project_type {
        ProjectType::Binary => "a binary fastC application",
        ProjectType::Library => "a fastC library",
        ProjectType::FfiWrapper => "a fastC FFI wrapper around an existing C library",
    };

    format!(
        r#"# AGENTS.md — {name}

Self-describing entry point for AI coding agents (Claude Code, Cursor,
Codex, …) working in this repository. fastC is **C-like, memory-safe
without a GC, capability-typed I/O, contract-annotated, no executable
build scripts.** This project is {type_desc}.

## TL;DR for agents

- Source files live in `src/*.fc`; `src/main.fc` (or `src/lib.fc`) is
  the entry point and `mod foo;` loads `src/foo.fc`.
- The edit loop:
  1. `fastc check src/main.fc` after every edit (add
     `--output-format json` for machine-readable diagnostics with
     line, column and a hint).
  2. `fastc obligations --unresolved` lists the `@requires` /
     `@ensures` obligations that are not proven yet; `fastc prove`
     tries to prove them with Z3 and exits 1 if one is disproved,
     printing a counterexample. Both default to this project's entry
     file and take `--output-format json`.
  3. `fastc test` runs the tests: `test "name" {{ ... }}` blocks and
     `@test fn name() -> void` functions. A test passes by returning and
     fails by trapping (`@assert(cond);`, a contract, a runtime check);
     exit 1 means a test failed, 2 that the tests did not build.
  4. `fastc run` builds and runs; its exit code is the program's.
- For a disproved obligation, fix the code or add a guard. Do not
  weaken a contract unless the specification really was wrong.
- `fastc explain src/<file>.fc` gives JSON for every function: params,
  return type, capabilities, contracts, doc comments. Prefer it over
  reading bodies.
- Standard library: `fastc doc` lists every prelude module and its
  functions; `fastc doc fs` shows a module, `fastc doc fs::read_bytes`
  one function (signature, contracts, capabilities), and a bare name
  such as `fastc doc from_cstr` searches every module. Look names up
  there instead of guessing.
- `fastc fix src/<file>.fc` applies mechanical fixes (missing `;`,
  missing parentheses) and formats.
- Will it pass V3? `fastc prove --level V3` exits 1 and lists every
  obligation that blocks it; the JSON report (and the MCP `prove` tool
  with `level: "V3"`) has a `verdict` with `passes` and `blocking`.
- MCP: `fastc mcp` is a stdio MCP server with the tools `check`,
  `prove`, `mutate`, `review`, `explain`, `context`, `diff`,
  `caps_summary`, `stdlib`, `spec_check` and `test`. Claude Code: `claude mcp add fastc -- fastc mcp`;
  Codex CLI: `codex mcp add fastc -- fastc mcp`; OpenCode:
  `opencode mcp add fastc -- fastc mcp`. Details for every client:
  https://docs.fastc-lang.com/cli/mcp/

## Spec files (if this project has `specs/`)

- `specs/*.fcs` hold the specification: `spec fn` declarations with
  `@requires` / `@ensures` and no body. They are owned by people.
- Implement a spec in `src/` with `@implements(<file>::<name>)` above a
  function with the same signature; the spec's contracts become that
  function's contracts. You may add `@ensures`, never a `@requires` the
  spec does not already imply.
- `fastc spec check` (MCP: `spec_check`) says whether every spec is
  implemented, met, and approved in `specs.lock`.
- **Never edit `specs/` or `specs.lock` to make a check pass, and never
  run `fastc spec approve`.** Approving a spec change is a human decision.
  If a spec looks wrong, stop and tell the user what you would change
  and why.
- Keep every `@implements`, and leave `[specs]`, `[verification]` and
  `[lints]` in `fastc.toml` alone: `fastc build` fails on a spec nothing
  implements and on gate settings that differ from the approved ones.

## Syntax that differs from C (common first-compile errors)

- Functions: `fn add(a: i32, b: i32) -> i32 {{ return (a + b); }}`
- Every `let` has a type, and there is no `mut`:
  `let n: i32 = 0;` then `n = (n + 1);`
- No operator precedence: chained operators need parentheses,
  `((a + b) + c)`.
- No implicit numeric conversion: `cast(i64, x)`.
- Strings are not expressions on their own: `cstr("text")` is a C
  string (`raw(u8)`). Printing: `use io::println;` then
  `println(cstr("hi"));`.
- Prelude functions live in modules: `use fs::exists;` or call
  `fs::exists(...)`.
- I/O needs a capability: `main` does `let caps: Caps = caps::init();`
  and passes `addr(caps.fs_read)` to a function that takes
  `c: ref(CapFsRead)`.

## The wedge — what makes fastC different from C / Rust / Zig / Go

1. **Capability-typed I/O.** A function that reads files takes
   `c: ref(CapFsRead)` as a parameter. A function with no `Cap*`
   parameters structurally cannot reach the filesystem, the network,
   the clock, env vars, or anything else — the type system makes
   ambient authority impossible.
2. **No executable build scripts.** `fastc.toml` is closed-schema
   TOML enforced by `#[serde(deny_unknown_fields)]`. There is no
   place to put code that runs at install / build time — supply
   chain attacks (faster_log, async_println, CVE-2026-28353) don't
   apply.
3. **Compile-time contracts.** `@requires(x > 0)` and
   `@ensures(result >= 0)` are first-class on every function. A
   three-tier discharge pipeline (syntactic → SMT → runtime) proves
   what it can; the rest stays as runtime traps.
4. **Portable C11 output.** fastC compiles to readable C. gdb,
   valgrind, perf, ASan, every C compiler optimisation all work.
   Cross-compile via `fastc build --target=aarch64-linux-musl` etc.

## What to do BEFORE writing code in this repo

1. Read `src/main.fc` (or `src/lib.fc`) to see the existing surface.
2. Run `fastc explain src/main.fc` for the structured signature.
3. If you're adding I/O, route it through a `Cap*` token threaded
   from `main`. Never call `caps::init()` outside `main` — the
   compiler will reject it.
4. If you're adding a new contract, add the smallest tier-1
   tautology if you can — it gets discharged for free.

## Tooling shortcuts

- `fastc compile <file>.fc -o out.c` — emit C (and `fastc_runtime.h`
  next to it) without linking.
- `fastc compile <file>.fc -o /dev/null --caps-output=-` — the
  capability surface: which `Cap*` tokens each function demands.
- `fastc target list` — see the cross-compile target matrix.
- `fastc check --safety-level=critical <file>.fc` — full P10 check.
- `fastc bench` — run the compile-time budget gate.
- `fastc prove src/main.fc --output-format json` — prove contracts; each
  `disproved` obligation has a `counterexample` and maybe a `suggestion`.
  Fix the code or add the suggested `@requires`; never weaken an
  `@ensures` or delete a contract without asking. Repeat until nothing is
  disproved. `fastc obligations --unresolved` lists what is left.
- The fastC Agent Skill (`skills/fastc/` in the fastC repo) packages this
  loop and a verified syntax cheatsheet; copy it to `.claude/skills/fastc/`.

## What NOT to do

- Don't add a `build.rs` equivalent. It doesn't exist on purpose.
- Don't fabricate a `Cap*` struct (`CapFsRead {{}}`) outside `mod caps`
  — the compiler will reject it.
- Don't disable Power of 10 rules to silence a warning. Fix the
  underlying issue or use `--safety-level=relaxed` only as a temporary
  signal that the code needs to be revisited.
- Don't pin a dependency without recording its content sha256 in
  `fastc.lock`. Run `fastc lock` after adding a new dep.

## Reading order if you're new to this project

1. `fastc.toml` — what the project declares about itself.
2. `src/main.fc` (or `src/lib.fc`) — entry point.
3. `fastc explain src/<file>.fc` — JSON signature surface for every
   function. **Use this instead of reading bodies when you're
   collecting context.**
4. This file (`AGENTS.md`).
"#
    )
}

/// The heading `fastc new --parallel-agents` adds to AGENTS.md.
pub const PARALLEL_AGENTS_HEADING: &str = "## Parallel agents: one workspace per task";

/// The heading grite's `grite init` looks for before appending its own
/// section to AGENTS.md (grite 0.5): when it is there, grite leaves the
/// file alone.
pub const GRITE_HEADING: &str = "## Grite";

/// The AGENTS.md section for projects worked on by several agents at once
/// (`fastc new --parallel-agents`): agentvfs forks or git worktrees, the
/// shared proof cache, and grite for claims and spec-change requests.
pub fn parallel_agents_md() -> String {
    format!(
        r#"
{PARALLEL_AGENTS_HEADING}

Several agents may work on this project at once. Each task gets its own
copy: an agentvfs fork (`avfs vault fork`, mounted with `avfs mount`) or a
git worktree (`git worktree add ../task-N -b task-N`). In your copy:

1. Claim the task before starting (see Grite below), so no one else takes it.
2. Checkpoint before a risky edit: `avfs --vault <fork> checkpoint save NAME`,
   or a commit in a worktree.
3. After every edit run the proof loop, through the fork's boundary when
   there is one:
   `avfs --vault <fork> proxy exec --json -- fastc prove --output-format json`
   (in a worktree: `fastc prove --output-format json`).
4. On a disproved obligation, a weakened spec or a gate failure you can't fix
   honestly, roll back (`avfs --vault <fork> checkpoint restore NAME`, or
   `git reset --hard`) and try another fix. Never weaken a contract to get
   a green build.
5. Never edit `specs/`, `specs.lock` or the `[specs]`, `[verification]` and
   `[lints]` tables of `fastc.toml`, and never run `fastc spec approve`.
   If the spec is wrong, file a spec-change request and stop.
6. Done means `fastc build --level V3`, `fastc spec check` and `fastc test`
   pass in your copy. Hand back a diff. Whoever merges re-runs the gate on
   the merged tree and rejects a diff that touches the spec or the gate.

The proof cache can be shared between copies: with
`FASTC_CACHE_DIR=<dir> FASTC_CACHE_READONLY=1` a copy reads proofs a trusted
run stored in `<dir>` and keeps its own new results in its own `.fastc/`.
Two `avfs proxy exec` calls on one fork within a second fail (agentvfs
0.1.8); wait a second or run `fastc` in the mounted directory.

The fastC Agent Skill's `references/parallel-agents.md` has the setup, the
merge-back diff and one-liners for everything below.
"#
    )
}

/// The grite part of [`parallel_agents_md`], under the heading `grite
/// init` recognises, so running `grite init` afterwards keeps this file.
pub fn grite_md() -> String {
    format!(
        r#"
{GRITE_HEADING}

If this repository uses grite (`grite init` has been run; issues live in
`refs/grite/*`), it is the task tracker for agents:

- Claim: `grite lock acquire issue:<id> --ttl 3600` (exit 4 means another
  agent holds it; pick another task), and
  `grite issue label add <id> --label agent:in-progress`.
- Report progress with `grite issue comment <id> --body "..."`; release the
  lock with `grite lock release issue:<id>` when you hand back.
- File what fastC finds instead of working around it: a disproved
  obligation (label `disproved`, with its ID and counterexample), a
  `fastc mutate` survivor (label `spec-gap`), a `fastc review` lint
  (label `lint`).
- A spec change is a request, never an edit:
  `grite issue create --label spec-change --label needs-human --title "spec change: <item>" --body "<clause, counterexample, proposed change>"`.
- Store what you learn for later sessions as an issue labelled `memory`.
"#
    )
}
