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
# Add a pinned package with fastc add json or
# fastc add https://github.com/fastc-lang/fastc-core --path packages/json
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

// Widen before adding so every pair of i32 values fits.
@ensures(result == (cast(i64, a) + cast(i64, b)))
pub fn add(a: i32, b: i32) -> i64 {{
    return cast(i64, a) + cast(i64, b);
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

/// The spec gate's settings `fastc new --specs` appends to fastc.toml:
/// V3 for builds and releases, every spec approved and implemented, and
/// an (empty) approver list. Every template passes V3 as written.
pub fn gate_manifest() -> String {
    r#"
# The spec gate (written by `fastc new --specs`). These two tables are
# approved together with the specs in specs.lock: a change to them fails
# `fastc build` until a person reviews it and runs `fastc spec approve`.
# Coding agents never edit them.
[verification]
# The level `fastc build`, `fastc verify` and `fastc spec check` hold the
# code to; V3: every contract and safety check proven, no runtime trap left.
# CI (.github/workflows/specs.yml) checks the same.
default = "V3"
# The level release builds use.
release = "V3"

[specs]
# What a spec item that is not approved in specs.lock does to the build:
# "deny" fails it, "warn" only warns. `weakened` covers weakened and removed
# items, `changed` other changes.
weakened = "deny"
changed = "deny"
# A spec that no function implements (`@implements`) fails the build.
unimplemented = "deny"
# Who approves spec changes: one "identity ssh-ed25519 AAAA..." per person.
# When the list is not empty, every approval must be signed with one of these
# keys (docs: https://docs.fastc-lang.com/cli/spec/#signed-approvals).
approvers = []
"#
    .to_string()
}

/// `.github/CODEOWNERS` for `fastc new --specs`: the specification, its
/// approvals, the gate's settings and the CI that checks them are owned by
/// people.
pub fn codeowners() -> String {
    r#"# Written by `fastc new --specs`. The specification, its approvals
# (specs.lock), the gate's settings (fastc.toml) and the CI that checks them
# are owned by people. Replace @OWNER with whoever approves spec changes (a
# user, or a team such as @your-org/spec-owners), and turn on "Require review
# from Code Owners" for the protected branch.
/specs/      @OWNER
/specs.lock  @OWNER
/fastc.toml  @OWNER
/.github/    @OWNER
"#
    .to_string()
}

/// `.github/workflows/specs.yml` for `fastc new --specs`: the CI half of
/// the spec gate (the recipe in docs/cli/spec.md). `tag` is the fastC
/// release to install (`v1.6`).
pub fn specs_workflow(tag: &str) -> String {
    r#"# Written by `fastc new --specs`: the spec gate in CI. Make the `specs` job a
# required check on the protected branch. A pull request that approves spec
# changes (changes specs.lock) or weakens a spec file fails unless it carries
# the `spec-approved` label, which only maintainers can add; coding agents
# must not run with credentials that can. See
# https://docs.fastc-lang.com/cli/spec/#ci-recipe
name: specs
on:
  push:
    branches: [main]
  pull_request:
    types: [opened, synchronize, reopened, labeled, unlabeled]

permissions:
  contents: read

jobs:
  specs:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      # A fastc you install, never one built from the pull request.
      - name: Install z3 and fastc
        run: |
          sudo apt-get update && sudo apt-get install -y z3
          cargo install --locked --git https://github.com/fastc-lang/fastC --tag FASTC_TAG fastc

      - name: Check, prove at V3, build and test
        run: fastc verify --level V3

      - name: Specs implemented, met and approved
        run: fastc spec check --level V3

      - name: No spec approvals without the spec-approved label
        if: ${{ github.event_name == 'pull_request' && !contains(github.event.pull_request.labels.*.name, 'spec-approved') }}
        run: fastc spec check --level V3 --since "origin/${{ github.base_ref }}"

      - name: No weakened spec files without the spec-approved label
        if: ${{ github.event_name == 'pull_request' && !contains(github.event.pull_request.labels.*.name, 'spec-approved') }}
        run: |
          base="origin/${{ github.base_ref }}"
          status=0
          for f in $(git diff --name-only "$base"...HEAD -- specs | grep '\.fcs$' || true); do
            if ! git cat-file -e "$base:$f" 2>/dev/null; then
              continue  # a new spec file: nothing to weaken
            fi
            git show "$base:$f" > "$RUNNER_TEMP/base.fcs"
            if [ -f "$f" ]; then
              fastc diff "$RUNNER_TEMP/base.fcs" "$f" --deny-weakening || status=1
            else
              echo "spec file $f was removed"; status=1
            fi
          done
          exit $status
"#
    .replace("FASTC_TAG", tag)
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
├── AGENTS.md       # Notes for AI coding agents (CLAUDE.md for Claude Code)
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

/// Generate AGENTS.md, the entry point Codex, OpenCode and other agents
/// read on their own (since 1.6 short and imperative: the agent
/// benchmarks showed agents act on a few rules and a pointer to
/// `fastc guide` / `fastc verify`, and pay for every token of a long
/// file on every turn; see benchmarks/agent-guidance/ANALYSIS.md).
pub fn agents_md(name: &str, project_type: ProjectType) -> String {
    let (type_desc, entry) = match project_type {
        ProjectType::Binary => ("a fastC program", "src/main.fc"),
        ProjectType::Library => ("a fastC library", "src/lib.fc"),
        ProjectType::FfiWrapper => ("a fastC wrapper around a C library", "src/lib.fc"),
    };
    format!(
        r#"# AGENTS.md: {name}

This is {type_desc}. fastC is a C-like language with capability-typed I/O
and proved `@requires` / `@ensures` contracts. It is not C.

{rules}"#,
        rules = agent_rules(entry)
    )
}

/// CLAUDE.md: what Claude Code loads on its own. The same rules as
/// AGENTS.md, so a Claude Code session starts with them too.
pub fn claude_md(name: &str, project_type: ProjectType) -> String {
    let entry = match project_type {
        ProjectType::Binary => "src/main.fc",
        _ => "src/lib.fc",
    };
    format!(
        r#"# CLAUDE.md: {name}

This is a fastC project. fastC is a C-like language with capability-typed
I/O and proved contracts. It is not C: use the `fastc` skill
(`.claude/skills/fastc/`) for any work on `.fc` files.

{rules}"#,
        rules = agent_rules(entry)
    )
}

/// The rules shared by AGENTS.md and CLAUDE.md.
fn agent_rules(entry: &str) -> String {
    format!(
        r#"- Before writing fastC, read the fastC skill once
  (`.agents/skills/fastc/SKILL.md`; in Claude Code, the `fastc` skill):
  the loop, the rules that differ from C and a full example. Without it,
  `fastc guide` prints the same rules (`fastc guide syntax`, `loop`,
  `stdlib`, `caps`, `contracts`, `tests`, `specs`, `errors`); one of the
  two is enough.
- After each change run `fastc verify` (add `--level V3` when asked for
  V3): check, prove, build, tests and `main`, one short summary. Fix the
  first item it lists, then run it again. `--sanitize` adds ASan and UBSan.
- Look standard library names up instead of guessing: `fastc doc vec`
  lists a module (one line per function), `fastc doc vec::get` shows one
  function, `fastc doc from_cstr` finds a name.
- Run one command per shell call (no `&&`, pipes or heredocs), and edit
  files with your edit tool.
- Never weaken or delete a contract, edit `specs/`, `specs.lock` or
  `fastc.toml`, lower `@verify`, add `extern` or `unsafe`, or run
  `fastc spec approve` to get a pass. If no honest change passes, stop and
  report the obligation ID and its counterexample.
- The code starts at `{entry}`; `mod foo;` loads `src/foo.fc`. `fastc mcp`
  is a stdio MCP server with the same checks (check, prove, test, stdlib).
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

Several agents may work on this project at once, each on one work order:
an approved spec function to implement (`fastc plan` lists them, with the
files each touches and its gate). Each agent gets its own copy, an agentvfs
fork (`avfs vault fork`, mounted with `avfs mount`) or a git worktree, on its
own branch: `agent/<name>/<order>`, with `::` written as `-`. In your copy:

1. Claim the order before starting (see Grite below), so no one else takes it.
2. Checkpoint before a risky edit: `avfs --vault <fork> checkpoint save NAME`,
   or a commit.
3. After every edit run the order's gate, `fastc verify --level V3 --only <id>`
   (details: `fastc prove --output-format json`). Other orders' unfinished
   functions are marked `@stub`; never mark your own.
4. On a disproved obligation, a weakened spec or a gate failure you can't fix
   honestly, roll back (`avfs --vault <fork> checkpoint restore NAME`, or
   `git reset --hard`) and try another fix. Never weaken a contract to get
   a green build.
5. Never edit `specs/`, `specs.lock` or `fastc.toml`, and
   never run `fastc spec approve`. If the spec is wrong, file a spec-change
   request and stop.
6. Done means `fastc merge-gate --base <base branch> --order <id>` passes in
   your copy (MCP tool `merge_gate`). Commit on your branch and hand it back;
   whoever merges runs the same gate on the merged tree.

The proof cache can be shared between copies: with
`FASTC_CACHE_DIR=<dir> FASTC_CACHE_READONLY=1` a copy reads proofs a trusted
run stored in `<dir>` and keeps its own new results in its own `.fastc/`.
Through a fork's boundary the loop is
`avfs --vault <fork> proxy exec --json -- fastc prove --output-format json`;
two such calls on one fork within a second fail (agentvfs#37), so wait a
second or run `fastc` in the mounted directory.

The fastC Agent Skill's `references/parallel-agents.md` has the setup, the
hand-back and one-liners for everything below.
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
`refs/grite/*`), it is the task tracker for agents. Run grite from the main
checkout, not from a fork: an agentvfs fork holds a copy of `.git`, and
claims made there are invisible to the other agents. Use your own actor
(`grite actor init --label <you>`, then `--actor <id>`).

- Find work: `grite issue list --label fastc-order --state open`, one issue
  per unfinished order (`fastc plan --grite --apply` files them).
- Claim: `grite lock acquire order:<id> --ttl 3600` (exit 4 means another
  agent holds it; pick another order).
- Report progress with `grite issue comment <issue> --body "..."`; release
  the claim with `grite lock release order:<id>` once the merge gate passed
  and you handed back.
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

/// `.claude/settings.json` from `fastc new --claude-permissions`: Claude
/// Code may run `fastc` without asking, never `fastc spec approve`
/// (approving a specification is a person's decision).
pub fn claude_settings() -> String {
    r#"{
  "permissions": {
    "allow": [
      "Bash(fastc *)"
    ],
    "deny": [
      "Bash(fastc spec approve*)"
    ]
  }
}
"#
    .to_string()
}
