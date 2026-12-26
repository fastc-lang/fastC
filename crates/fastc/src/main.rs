mod package_index;
mod telemetry;
use clap::{Parser, Subcommand, ValueEnum};
use miette::{IntoDiagnostic, Result};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "fastc", version = fastc::VERSION)]
#[command(
    about = "fastC compiler: a small C-like language with capabilities and contracts, compiled to C11",
    long_about = None,
    after_help = "Getting started:\n  \
        fastc new hello && cd hello && fastc run   create and run a project\n  \
        fastc check src/main.fc                    type-check a file\n  \
        fastc obligations --unresolved             contracts that still need work\n  \
        fastc prove                                prove contracts (needs z3 on PATH)\n\n\
        Docs: https://docs.fastc-lang.com"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Keep the proof caches in DIR instead of the project's `.fastc/cache`
    /// (since 1.6). Same as `FASTC_CACHE_DIR=DIR`, which it overrides: a
    /// build driven by another build system then writes nothing into the
    /// source tree.
    #[arg(long, global = true, value_name = "DIR")]
    cache_dir: Option<PathBuf>,
}

/// Safety level for Power of 10 rule enforcement
#[derive(Debug, Clone, Copy, ValueEnum, Default)]
enum CliSafetyLevel {
    /// Standard FastC safety (default)
    #[default]
    Standard,
    /// Full Power of 10 compliance for safety-critical code
    Critical,
    /// Relaxed mode for prototyping
    Relaxed,
}

impl From<CliSafetyLevel> for fastc::SafetyLevel {
    fn from(level: CliSafetyLevel) -> Self {
        match level {
            CliSafetyLevel::Standard => fastc::SafetyLevel::Standard,
            CliSafetyLevel::Critical => fastc::SafetyLevel::SafetyCritical,
            CliSafetyLevel::Relaxed => fastc::SafetyLevel::Relaxed,
        }
    }
}

/// Project type for scaffolding
#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliProjectType {
    /// A binary application
    Binary,
    /// A library
    Library,
    /// An FFI wrapper library
    FfiWrapper,
}

impl From<CliProjectType> for fastc::ProjectType {
    fn from(t: CliProjectType) -> Self {
        match t {
            CliProjectType::Binary => fastc::ProjectType::Binary,
            CliProjectType::Library => fastc::ProjectType::Library,
            CliProjectType::FfiWrapper => fastc::ProjectType::FfiWrapper,
        }
    }
}

/// Build system template
#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliBuildTemplate {
    /// GNU Make
    Make,
    /// CMake
    Cmake,
    /// Meson
    Meson,
}

/// `fastc new --template`: a build system (as before 1.6), or since 1.6 a
/// starter program that passes V3 as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum CliNewTemplate {
    /// GNU Make build files
    Make,
    /// CMake build files
    Cmake,
    /// Meson build files
    Meson,
    /// A parser over `ref(Vec[u8])` with a cursor (passes V3)
    Parser,
    /// A function writing to an `mref(Vec)` out-parameter (passes V3)
    OutParam,
    /// A state struct with a transition function (passes V3)
    StateMachine,
}

impl CliNewTemplate {
    fn code(self) -> Option<fastc::scaffold::CodeTemplate> {
        match self {
            CliNewTemplate::Parser => Some(fastc::scaffold::CodeTemplate::Parser),
            CliNewTemplate::OutParam => Some(fastc::scaffold::CodeTemplate::OutParam),
            CliNewTemplate::StateMachine => Some(fastc::scaffold::CodeTemplate::StateMachine),
            _ => None,
        }
    }

    fn build(self) -> Option<CliBuildTemplate> {
        match self {
            CliNewTemplate::Make => Some(CliBuildTemplate::Make),
            CliNewTemplate::Cmake => Some(CliBuildTemplate::Cmake),
            CliNewTemplate::Meson => Some(CliBuildTemplate::Meson),
            _ => None,
        }
    }
}

impl From<CliBuildTemplate> for fastc::BuildTemplate {
    fn from(t: CliBuildTemplate) -> Self {
        match t {
            CliBuildTemplate::Make => fastc::BuildTemplate::Make,
            CliBuildTemplate::Cmake => fastc::BuildTemplate::CMake,
            CliBuildTemplate::Meson => fastc::BuildTemplate::Meson,
        }
    }
}

/// Output format for `fastc check`. Agents want JSON; humans want
/// the existing "No errors found." text. Default stays text to keep
/// the inner loop unchanged.
#[derive(Debug, Clone, Copy, ValueEnum, Default)]
enum CliCheckFormat {
    #[default]
    Text,
    Json,
}

/// What `fastc compile` emits, and which backend `fastc build` / `run`
/// use (since 1.6, #234).
#[derive(Debug, Clone, Copy, ValueEnum, Default, PartialEq, Eq)]
enum CliBackend {
    /// C11, compiled by a C compiler (the default).
    #[default]
    C,
    /// Pancake, compiled to machine code by the verified CakeML backend.
    /// For programs in the verified core (integers, bool, control flow,
    /// calls, contracts); see docs/backends.md.
    Pancake,
}

/// Report output format
#[derive(Debug, Clone, Copy, ValueEnum, Default)]
enum CliReportFormat {
    /// Pretty-printed JSON (for AI agents)
    #[default]
    Json,
    /// Compact JSON (for CI/CD)
    Compact,
    /// Human-readable text
    Text,
}

/// Solver bounds, shared by every command that proves (#141).
#[derive(clap::Args, Debug, Clone, Copy, Default)]
struct ProveBudgetArgs {
    /// Z3 resource limit per proof obligation: the deterministic budget
    /// that decides whether it is proven. The same source and limit give
    /// the same result under any machine load. Default: `prove_rlimit`
    /// under [verification] in fastc.toml, else 10000000.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    prove_rlimit: Option<u64>,

    /// Ceiling of adaptive effort: an obligation Z3 answers `unknown` at
    /// the resource limit is retried at 4x the limit, then 4x again, up to
    /// this ceiling, and the report names it as expensive. Deterministic
    /// like the limit itself. Default: `prove_rlimit_max` under
    /// [verification] in fastc.toml, else 16x the resource limit; a value
    /// at or below the limit turns escalation off.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    prove_rlimit_max: Option<u64>,

    /// Wall-clock safety net per proof obligation, in milliseconds. It
    /// never decides a proof: when it fires, the obligation is `unknown`
    /// and reported as a likely machine-load problem. Default:
    /// `prove_timeout_ms` under [verification] in fastc.toml, else 60000.
    /// (`--prove-budget` and `--budget` are deprecated aliases.)
    #[arg(
        long,
        value_name = "MS",
        alias = "prove-budget",
        alias = "budget",
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    prove_timeout_ms: Option<u64>,

    /// Which SMT solver decides: `z3`, `cvc5`, `portfolio` (Z3, then cvc5
    /// when Z3 gives no verdict) or `cross-check` (proven only when both
    /// answer unsat; a disagreement fails the build). Default: `solver`
    /// under [verification] in fastc.toml, else z3. cvc5 is found through
    /// FASTC_CVC5, else on PATH.
    #[arg(long, value_name = "SOLVER", value_parser = parse_solver)]
    solver: Option<fastc::discharge::Solver>,
}

fn parse_solver(s: &str) -> Result<fastc::discharge::Solver, String> {
    s.parse()
}

impl From<ProveBudgetArgs> for fastc::verify::ProveBudget {
    fn from(a: ProveBudgetArgs) -> Self {
        Self {
            rlimit: a.prove_rlimit,
            rlimit_max: a.prove_rlimit_max,
            timeout_ms: a.prove_timeout_ms,
            solver: a.solver,
        }
    }
}

/// What `fastc new` / `fastc init` write for coding agents (since 1.6).
#[derive(clap::Args, Debug, Clone, Copy, Default)]
struct AgentFileArgs {
    /// Do not install the fastC agent skill (`.claude/skills/fastc`,
    /// `.agents/skills/fastc`) or write CLAUDE.md
    #[arg(long)]
    no_agent_files: bool,

    /// Also write `.claude/settings.json` allowing Claude Code to run
    /// `fastc` commands without asking (and denying `fastc spec approve`)
    #[arg(long)]
    claude_permissions: bool,
}

impl From<AgentFileArgs> for fastc::scaffold::AgentFiles {
    fn from(a: AgentFileArgs) -> Self {
        Self {
            skill: !a.no_agent_files,
            claude_md: !a.no_agent_files,
            claude_permissions: a.claude_permissions,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Compile a FastC source file to C
    Compile {
        /// Input FastC source file
        input: PathBuf,

        /// Output C file (use - for stdout). When writing to a file, the
        /// runtime header `fastc_runtime.h` is written next to it, so
        /// `cc out.c -o out` works without extra flags.
        #[arg(short, long, default_value = "-")]
        output: String,

        /// Do not write `fastc_runtime.h` next to the output file
        #[arg(long)]
        no_runtime_header: bool,

        /// What to emit: `c` (default) or `pancake`. With `pancake` the
        /// output is Pancake source for the verified CakeML backend, and
        /// the C side of its FFI boundary is written next to it as
        /// `<stem>_ffi.c` (docs/backends.md). The program must be in the
        /// verified core; anything else is an error naming the construct.
        #[arg(long, value_enum, default_value = "c")]
        emit: CliBackend,

        /// Also emit a C header file
        #[arg(long)]
        emit_header: bool,

        /// Enable Power of 10 safety-critical rules (enabled by default)
        #[arg(long, hide = true)]
        p10: bool,

        /// Safety level: standard (default), critical (strictest), relaxed (no P10 checks)
        #[arg(long, value_enum, default_value = "standard")]
        safety_level: CliSafetyLevel,

        /// Treat Power of 10 warnings as errors. Only affects the P10
        /// rules; contract verification is controlled by `--level`.
        #[arg(long)]
        strict: bool,

        /// Emit per-pass timing JSON when compilation finishes
        #[arg(long)]
        timing: bool,

        /// Path to write the timing JSON (default: stderr)
        #[arg(long, value_name = "PATH", requires = "timing")]
        timing_output: Option<PathBuf>,

        /// Stage 2.1: opt into SMT contract discharge. Tier-1
        /// syntactic discharge always runs; this flag also enables
        /// the tier-2 SMT pipeline (shells out to `z3`). Off by
        /// default to keep `fastc compile` fast; `--level V2`/`V3`
        /// and `fastc build` turn it on whenever z3 is installed.
        #[arg(long, conflicts_with = "no_prove")]
        prove: bool,

        /// Disable contract discharge entirely (skip both tier-1
        /// and tier-2). Every obligation falls to the runtime trap.
        /// Useful for benchmarking the unproven cost.
        #[arg(long)]
        no_prove: bool,

        #[command(flatten)]
        budget: ProveBudgetArgs,

        /// Write the discharge report JSON to this path. Omit to
        /// suppress the report. Use `-` to write to stderr.
        #[arg(long, value_name = "PATH")]
        discharge_output: Option<String>,

        /// Verification level: V0 (contracts unchecked), V1 (runtime
        /// checks only), V2 (prove what we can, check the rest at runtime)
        /// or V3 (every obligation proven, or fail). Without it, `--prove` decides whether Z3 runs; with V2 or
        /// V3, Z3 runs whenever it is installed.
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,

        /// Write the per-build `caps.json` capability surface to
        /// this path. Documents every function's declared cap
        /// parameters — the agent-facing answer to "what can this
        /// program structurally do?". `-` writes to stderr.
        #[arg(long, value_name = "PATH")]
        caps_output: Option<String>,

        /// Produce path-independent output. C `#line` directives embed
        /// `"foo.fc"` instead of the absolute path, so compiling
        /// the same source in different working directories
        /// produces byte-identical C output. Use this for
        /// reproducible-build verification and content-hash-based
        /// caches that key off the C output across machines.
        #[arg(long)]
        reproducible: bool,

        /// Output format. `text` (default) writes the C source to
        /// `--output`. `json` writes a unified JSON envelope to
        /// stdout: `{"status": "ok", "c_path": "...", "diagnostics": [...]}`
        /// on success, `{"status": "error", "diagnostics": [...]}` on
        /// failure. Diagnostics follow the schema in `diag::json`.
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Type-check a FastC source file without emitting C
    Check {
        /// Input FastC source file. Defaults to the project's
        /// `src/main.fc` (or `src/lib.fc`) inside a project.
        input: Option<PathBuf>,

        /// Enable Power of 10 safety-critical rules (enabled by default)
        #[arg(long, hide = true)]
        p10: bool,

        /// Safety level: standard (default), critical (strictest), relaxed (no P10 checks)
        #[arg(long, value_enum, default_value = "standard")]
        safety_level: CliSafetyLevel,

        /// Treat Power of 10 warnings as errors. Only affects the P10
        /// rules; contract verification is controlled by `--level`.
        #[arg(long)]
        strict: bool,

        /// Emit per-pass timing JSON when compilation finishes
        #[arg(long)]
        timing: bool,

        /// Path to write the timing JSON (default: stderr)
        #[arg(long, value_name = "PATH", requires = "timing")]
        timing_output: Option<PathBuf>,

        /// Output format. `json` prints one JSON object on stdout:
        /// `{"status": "ok", "file": "...", "safety_level": "..."}` on
        /// success, or `{"status": "error", "file": "...", "diagnostics":
        /// [...]}` (exit code 1) where each diagnostic has `rule_id`,
        /// `message`, `hint` and a `span` with `line` and `column`.
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// List Power of 10 rules and their status
    P10Rules {
        /// Safety level to show rules for
        #[arg(long, value_enum, default_value = "critical")]
        safety_level: CliSafetyLevel,
    },

    /// Generate compliance certification report (for AI agents and audits)
    CertReport {
        /// Input FastC source file(s)
        #[arg(required = true)]
        inputs: Vec<PathBuf>,

        /// Output format: json (default), text, or compact
        #[arg(long, value_enum, default_value = "json")]
        format: CliReportFormat,

        /// Output file (use - for stdout)
        #[arg(short, long, default_value = "-")]
        output: String,

        /// Safety level for checking
        #[arg(long, value_enum, default_value = "standard")]
        safety_level: CliSafetyLevel,

        /// Generate project-wide report (aggregates all files)
        #[arg(long)]
        project: bool,

        /// Project name for project report
        #[arg(long)]
        project_name: Option<String>,

        /// Fail with exit code 1 if non-compliant
        #[arg(long)]
        fail_on_violation: bool,
    },

    /// Print the token stream or the syntax tree of a file in the stable
    /// format the self-hosted front end is tested against (#233, RFC
    /// 0034; see `fastc::syntax_dump`). Internal: the format may change.
    #[command(hide = true)]
    DumpSyntax {
        /// Source file (`-` for stdin)
        input: String,

        /// Dump the token stream instead of the syntax tree
        #[arg(long)]
        tokens: bool,

        /// Leave the `@start:end` spans out of the syntax tree
        #[arg(long)]
        no_spans: bool,
    },

    /// Format FastC source files
    ///
    /// Formats each file in place, or with `--check` lists the files that
    /// are not formatted and exits 1 (for pre-commit hooks and CI).
    Fmt {
        /// Source files (defaults to all .fc files under the project src directory)
        #[arg(value_name = "INPUT")]
        inputs: Vec<PathBuf>,

        /// Output file (use - for stdout, omit to format in place). One
        /// input only.
        #[arg(short, long)]
        output: Option<String>,

        /// Check that the files are already formatted: list the ones that
        /// are not and exit 1
        #[arg(long)]
        check: bool,

        /// Rewrite function bodies into the compact form (since 1.6, RFC
        /// 0010): `let x = e;`, `x += 1`, `if x > 0 { }`, `a + b + c`,
        /// literals without `cast` where the context fixes their type, no
        /// `-> void`. Only where the program stays exactly the same (same C,
        /// same proof obligations); contracts are never touched. Without
        /// it, `fmt` keeps whichever form each line is written in.
        #[arg(long)]
        compact: bool,

        /// Output format. `text` (default) writes formatted source.
        /// `json` writes `{"status": "ok", "formatted": "...",
        /// "changed": bool}` on stdout.
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Create a new FastC project
    ///
    /// `--template parser|out-param|state-machine` (since 1.6) starts
    /// `src/main.fc` from a program in that shape that passes
    /// `fastc verify --level V3` as written; `--print` prints it instead.
    New {
        /// Project name (not needed with --print)
        #[arg(required_unless_present = "print")]
        name: Option<String>,

        /// Project type
        #[arg(long, short = 't', value_enum, default_value = "binary")]
        r#type: CliProjectType,

        /// A starter program (parser, out-param, state-machine; each
        /// passes V3) or a build system (make, cmake, meson)
        #[arg(long, value_enum, default_value = "make")]
        template: CliNewTemplate,

        /// Build system, with a starter-program --template
        #[arg(long, value_enum)]
        build: Option<CliBuildTemplate>,

        /// Print the --template's program to stdout instead of creating a
        /// project
        #[arg(long, requires = "template")]
        print: bool,

        /// Also create specs/ with an example spec file, its
        /// implementation and specs.lock
        #[arg(long)]
        specs: bool,

        /// Add guidance for several agents working at once to AGENTS.md:
        /// one agentvfs fork or git worktree per task, the shared proof
        /// cache, and grite for claims and spec-change requests (kept
        /// when `grite init` runs later)
        #[arg(long)]
        parallel_agents: bool,

        #[command(flatten)]
        agents: AgentFileArgs,
    },

    /// Initialize a FastC project in the current directory
    Init {
        /// Directory to initialize (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Project type
        #[arg(long, short = 't', value_enum, default_value = "binary")]
        r#type: CliProjectType,

        /// Build system template
        #[arg(long, value_enum, default_value = "make")]
        template: CliBuildTemplate,

        #[command(flatten)]
        agents: AgentFileArgs,
    },

    /// Print the fastC guide for coding agents (since 1.6)
    ///
    /// With no topic, one page: the edit-verify loop and the rules that
    /// differ from C. The text is cut from the fastC agent skill compiled
    /// into this binary (`skills/fastc`), so it matches the installed
    /// compiler. `--list` shows every topic.
    Guide {
        /// Topic: overview (default), syntax, loop, stdlib, caps,
        /// contracts, tests, specs, errors
        topic: Option<String>,
        /// List the topics
        #[arg(long)]
        list: bool,
    },

    /// Summarize local work-order telemetry
    Report {
        #[command(flatten)]
        log: telemetry::Log,
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Append one harness-supplied gate attempt to local telemetry
    Record {
        #[arg(long)]
        work_order: String,
        #[arg(long)]
        outcome: fastc::verify_all::Outcome,
        #[arg(long)]
        duration_ms: u64,
        #[command(flatten)]
        usage: telemetry::Usage,
        #[command(flatten)]
        log: telemetry::Log,
    },

    /// Check, prove, build, test and run the project in one step (since 1.6)
    ///
    /// Runs `fastc check`, `fastc prove`, `fastc build` (with `--cc` for a
    /// program), `fastc test` and the program's `main`, stops at the first
    /// step that cannot go on, and prints one line per step plus only what
    /// needs action: errors with their fixes, disproved and blocking
    /// obligations, failed tests, a failing `main`. Exits 0 when every
    /// step passed, 1 otherwise.
    Verify {
        /// Arguments passed only to main, after --
        #[arg(last = true, conflicts_with_all = ["only", "no_run"])]
        args: Vec<String>,
        /// Verify only this approved spec function, its callees and direct tests at V3.
        #[arg(long, value_name="MODULE::ITEM", conflicts_with_all=["sanitize", "no_run", "run_timeout"])]
        only: Option<String>,
        /// Opt into local telemetry for this work order (stored as a digest)
        #[arg(long)]
        work_order: Option<String>,
        #[command(flatten)]
        usage: telemetry::Usage,
        #[command(flatten)]
        log: telemetry::Log,
        /// Verification level for prove and build (e.g. V3). Defaults to
        /// the project's `[verification] default`.
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        /// Compile the tests and `main` with AddressSanitizer and
        /// UndefinedBehaviorSanitizer (leak detection off unless
        /// `ASAN_OPTIONS` is set)
        #[arg(long)]
        sanitize: bool,
        /// Do not run the program's `main`
        #[arg(long)]
        no_run: bool,
        /// Wall-clock limit for `main`, in seconds
        #[arg(long, value_name = "SECS", default_value_t = 60,
              value_parser = clap::value_parser!(u64).range(1..))]
        run_timeout: u64,
        /// Output format. `json` prints `{"ok", "level", "steps": [{"step",
        /// "ok", "summary", "items"?}], "next"?}`.
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Compile the project in the current directory to C (add --cc for a binary)
    ///
    /// Compiles `src/main.fc` (or `src/lib.fc`) and every module it
    /// loads into `build/` (C file, header and `fastc_runtime.h`).
    /// With `--cc`, also runs the C compiler to produce `build/main`.
    Build {
        /// Internal channel for verify, independent of human progress messages.
        #[arg(long, hide = true, requires = "cc")]
        print_executable: bool,
        /// Enable optimizations and select the release verification level
        /// from fastc.toml ([verification] release). --level overrides it
        #[arg(long, conflicts_with = "dev")]
        release: bool,

        /// Keep proven runtime checks in generated C without changing verification.
        #[arg(long)]
        keep_checks: bool,

        /// Build in dev mode (tcc backend when available, no optimization)
        #[arg(long)]
        dev: bool,

        /// Output directory for generated C files
        #[arg(short, long, default_value = "build")]
        output: PathBuf,

        /// Compile the generated C code with a C compiler
        #[arg(long)]
        cc: bool,

        /// C compiler to use. Default: tcc when --dev and tcc is on PATH, else cc.
        #[arg(long)]
        compiler: Option<String>,

        /// Additional flags to pass to the C compiler, e.g.
        /// `--cflags "-fsanitize=address,undefined"`
        #[arg(long, allow_hyphen_values = true)]
        cflags: Option<String>,

        /// Cross-compile target triple (e.g. aarch64-linux-musl, wasm32-wasi).
        /// Run `fastc target list` to see the full set. Backed by `zig cc` by
        /// default; override with --cc-override for a custom toolchain.
        #[arg(long, value_name = "TRIPLE")]
        target: Option<String>,

        /// Override the C compiler with a custom binary (proprietary
        /// cross-toolchain, distro gcc-cross, etc). Bypasses zig cc.
        #[arg(long, value_name = "PATH", conflicts_with = "compiler")]
        cc_override: Option<String>,

        /// Normalize source paths embedded in #line directives to
        /// basenames so the same source bytes in different working
        /// directories produce byte-identical C. Required for
        /// reproducible-build verification across CI runners.
        #[arg(long)]
        reproducible: bool,

        /// Verification level, overriding `[verification]` in fastc.toml
        /// (`default`, or `release` with --release). V0 (contracts
        /// unchecked), V1 (runtime checks only), V2 (prove what we can,
        /// check the rest), V3 (every obligation proven, or the build fails).
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,

        #[command(flatten)]
        budget: ProveBudgetArgs,

        /// Write a proof bundle to this directory: every SMT query the
        /// verdict used, its answer, the solver and a hashed manifest.
        /// Check it with `fastc recheck DIR`. Skips the build cache.
        #[arg(long, value_name = "DIR")]
        bundle: Option<PathBuf>,

        /// Backend: `c` (default) or `pancake` (since 1.6): the verified
        /// CakeML backend, for programs in the verified core. Writes
        /// `build/main.pnk` and `build/main_ffi.c`; with --cc, runs the
        /// `pancake` compiler (FASTC_PANCAKE or PATH) and links
        /// `build/main`. See docs/backends.md.
        #[arg(long, value_enum, default_value = "c")]
        backend: CliBackend,

        /// Emit per-pass timing JSON when the build finishes (the C
        /// compiler's work included, as `cc` passes)
        #[arg(long)]
        timing: bool,

        /// Path to write the timing JSON (default: stderr)
        #[arg(long, value_name = "PATH", requires = "timing")]
        timing_output: Option<PathBuf>,
    },

    /// Build the project, compile the C and run it
    ///
    /// Exits with the program's exit code (128 + signal number if it
    /// was killed by a signal, e.g. 134 when a runtime check aborts).
    Run {
        /// Override the project verification level for the build
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        /// Build in release mode (optimizations enabled)
        #[arg(long, conflicts_with = "dev")]
        release: bool,

        /// Build in dev mode (tcc backend when available, no optimization)
        #[arg(long)]
        dev: bool,

        /// C compiler to use. Default: tcc when --dev and tcc is on PATH, else cc.
        #[arg(long)]
        compiler: Option<String>,

        /// Additional flags to pass to the C compiler, e.g.
        /// `--cflags "-fsanitize=address,undefined"`
        #[arg(long, allow_hyphen_values = true)]
        cflags: Option<String>,

        /// Cross-compile target triple (e.g. aarch64-linux-musl, wasm32-wasi).
        /// `fastc run` will refuse to execute non-native binaries.
        #[arg(long, value_name = "TRIPLE")]
        target: Option<String>,

        /// Override the C compiler with a custom binary.
        #[arg(long, value_name = "PATH", conflicts_with = "compiler")]
        cc_override: Option<String>,

        #[command(flatten)]
        budget: ProveBudgetArgs,

        /// Backend: `c` (default) or `pancake` (since 1.6); see
        /// `fastc build --backend`.
        #[arg(long, value_enum, default_value = "c")]
        backend: CliBackend,

        /// Arguments to pass to the program
        #[arg(last = true)]
        args: Vec<String>,
    },

    /// Build and run the program's tests (since 1.5)
    ///
    /// Tests are `@test` functions, the functions of `test { }` blocks and
    /// `test "name" { }` blocks, plus one per `@example`. A test passes when it returns and fails
    /// when it traps: a failed `@assert`, a violated contract or runtime
    /// check, a crash, or a non-zero exit. Each test runs in its own
    /// process. Exits 0 when every selected test passed, 1 when one
    /// failed, 2 when the tests could not be built.
    Test {
        /// Run tests despite unproven @panics(never) claims; report them and keep runtime checks.
        #[arg(long)]
        ignore_claims: bool,
        /// Also run all combinations of declared test domains.
        #[arg(long)]
        exhaustive: bool,
        /// A source file or project directory. Defaults to the project's
        /// src/main.fc or src/lib.fc.
        input: Option<PathBuf>,
        /// Run only tests whose name contains this (repeatable)
        #[arg(long, value_name = "TEXT")]
        filter: Vec<String>,
        /// `--filter` must match the whole test name
        #[arg(long)]
        exact: bool,
        /// List the tests without building or running them
        #[arg(long)]
        list: bool,
        /// Verification level, overriding `[verification] default`. A
        /// test's own checks stay at V2 or below (they are what running
        /// it exercises) unless it has `@verify(V3)`.
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        /// Wall-clock limit per test, in milliseconds
        #[arg(long, value_name = "MS", default_value_t = fastc::testrun::DEFAULT_TIMEOUT_SECS * 1000,
              value_parser = clap::value_parser!(u64).range(1..))]
        timeout_ms: u64,
        /// Tests run at the same time. Default: the number of CPUs
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
        jobs: Option<u64>,
        /// C compiler to use. Default: cc
        #[arg(long)]
        compiler: Option<String>,
        /// Additional flags to pass to the C compiler, e.g.
        /// `--cflags "-fsanitize=address,undefined"`
        #[arg(long, allow_hyphen_values = true)]
        cflags: Option<String>,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        /// Output format. `json` prints one report on stdout; its fields
        /// are documented in docs/cli/test.md.
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Inspect cross-compile targets and verify backend availability
    Target {
        #[command(subcommand)]
        action: TargetAction,
    },

    /// Fetch project dependencies without building
    Fetch,

    /// Record the content sha256 of every dependency in fastc.lock
    ///
    /// Use this after adding a new dep (or after a rev/tag bump) to
    /// anchor the verifier against the current fetched tree. Subsequent
    /// `fastc build` runs will refuse to proceed if a dep no longer
    /// hashes to the recorded value.
    Lock {
        /// Re-hash dependencies even when their recorded sha256
        /// still matches. Use this when an upstream rev was rewritten
        /// (force-push) and you've decided the new contents are safe.
        #[arg(long)]
        force: bool,
    },

    /// Search the bundled package index by name or summary
    Search {
        #[arg(default_value = "")]
        query: String,
        /// Require a capability (e.g. CapRand), or none for an empty scan.
        #[arg(long)]
        caps: Option<String>,
        /// Use a trusted local snapshot (file:///absolute/path).
        #[arg(long)]
        index: Option<String>,
        /// Use only local data (already the default).
        #[arg(long)]
        offline: bool,
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Add a git dependency after showing the capabilities it uses
    ///
    /// Fetches a candidate dependency, surfaces what capabilities it
    /// asks for, and (with confirmation) writes it into `fastc.toml`.
    /// This is the supply-chain front door: a fastC dep can declare
    /// `ref(CapFsRead)` / `ref(CapNetConnect)` / etc. in its public
    /// surface — `fastc add` extracts that set and shows it to the
    /// user *before* the dep ever runs in a build.
    ///
    /// A package in a subdirectory of a repository (such as the
    /// standard-library packages, one per directory of
    /// `fastc-lang/fastc-core`) is added with `--path <dir>` or a URL
    /// fragment: `fastc add https://github.com/fastc-lang/fastc-core#packages/json`.
    /// The lockfile records the repository's commit, the subdirectory and
    /// the content hash of that subtree only.
    Add {
        /// Use a trusted local snapshot (file:///absolute/path) for a name.
        #[arg(long)]
        index: Option<String>,
        /// Indexed name or Git URL to add (e.g. `https://github.com/fastc-lang/fastc-core`).
        /// `<url>#<dir>` names a package in directory `<dir>` of the
        /// repository, like `--path <dir>`.
        url: String,
        /// The package's directory inside the repository, for a
        /// repository that holds several packages (e.g. `packages/json`).
        /// Recorded as `subdir` in fastc.toml and fastc.lock.
        #[arg(long, visible_alias = "subdir", value_name = "DIR")]
        path: Option<String>,
        /// Pin to a specific git commit. If omitted, `fastc add` uses
        /// the resolved HEAD of the default branch and records it.
        #[arg(long)]
        rev: Option<String>,
        /// Name to use for the dep entry in fastc.toml. Defaults to
        /// the dep's own `[package].name` value.
        #[arg(long)]
        name: Option<String>,
        /// Skip the interactive confirmation prompt. Useful for CI
        /// and scripted setups; do not use as a default.
        #[arg(long)]
        yes: bool,
    },

    /// Run the compile-time budget benchmark and report results
    Bench {
        /// Path to the budget TOML (default: auto-discovered)
        #[arg(long)]
        budget: Option<PathBuf>,

        /// Fail with exit code 1 if any benchmark is over budget
        #[arg(long)]
        fail_on_regression: bool,

        /// Only run the named benchmark (matches a key under [budgets.*])
        #[arg(long)]
        only: Option<String>,

        /// Write generated fixture NAME (e.g. `scale_100k`) under
        /// --fixture-dir and print the path of its `src/main.fc`, instead
        /// of running benchmarks. With --edit, edit the existing fixture
        /// instead.
        #[arg(long, value_name = "NAME", hide = true)]
        write_fixture: Option<String>,

        /// Directory for --write-fixture (default: target/bench-fixture)
        #[arg(long, value_name = "DIR", hide = true, requires = "write_fixture")]
        fixture_dir: Option<PathBuf>,

        /// With --write-fixture: apply edit number --edit-n of this kind
        /// (`body`, `contract`, `signature`, `newfn`, or `reset` to undo)
        /// to the fixture.
        #[arg(long, value_name = "KIND", hide = true, requires = "write_fixture")]
        edit: Option<String>,

        /// The edit number for --edit; distinct numbers give distinct edits.
        #[arg(long, value_name = "N", default_value_t = 0, hide = true)]
        edit_n: u64,
    },

    /// Print a JSON summary of every function in a source file
    ///
    /// Name, params, return type, annotations, capabilities and
    /// requires/ensures clauses: the agent-facing artifact, designed
    /// for Claude Code / Cursor / Codex consumption without re-parsing
    /// the source.
    Explain {
        /// Input FastC source file
        input: PathBuf,
    },

    /// Apply mechanical fixes (missing `;`, missing parentheses) and format
    ///
    /// Runs every fix-it the checker registers for the file, then
    /// `fastc fmt`. Use `--dry-run` to see the result without writing.
    ///
    /// With `--v3` (since 1.6, #285) it adds the clauses that get the file
    /// closer to V3 instead: loop `@invariant`s, exact `@ensures`, and
    /// `@requires` on functions with no contract, each added only after Z3
    /// proved the program with it and fewer obligations block V3. It never
    /// changes or removes a clause and never adds a `@requires` to a
    /// function that has a contract. Dry run unless `--write`.
    Fix {
        /// Source file (defaults to all .fc files under the project src directory)
        input: Option<PathBuf>,
        /// Print the diff without writing changes back
        #[arg(long)]
        dry_run: bool,
        /// Add proven clauses that unblock V3 (dry run unless --write)
        #[arg(long)]
        v3: bool,
        /// Migrate legacy if-let unwrap_checked to typed some/ok patterns in one file
        #[arg(long, conflicts_with = "v3", requires = "input")]
        unwrap_checked: bool,
        /// With --v3: write the clauses into the file
        #[arg(long, requires = "v3", conflicts_with = "dry_run")]
        write: bool,
        /// With --v3: candidate clauses to prove, at most (each is one
        /// proof of the program)
        #[arg(long, requires = "v3", value_name = "N", default_value_t = 64)]
        trials: usize,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        /// Output format (with --v3 or --unwrap-checked)
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Preview migration to V3. Exit 1 if the source on disk still fails.
    ///
    /// Prove the project entry point or one file. Report the original
    /// verdict, proposed annotations and remaining blockers. Only --write
    /// edits the file. Project verification allowances remain visible.
    Migrate {
        /// Source file (defaults to the project entry point)
        input: Option<PathBuf>,
        /// Apply proven annotations to the entry file
        #[arg(long)]
        write: bool,
        /// Maximum candidate proofs (zero for a report without suggestions)
        #[arg(long, default_value_t = 64)]
        trials: usize,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Print the signatures in a source file for AI context windows
    ///
    /// Emits a markdown (default) or JSON summary of functions,
    /// contracts, structs and traits, grouped by module. No bodies:
    /// agents get the signature surface only, optimized for token
    /// efficiency.
    Context {
        /// Input FastC source file (or project root)
        input: PathBuf,
        /// Output format
        #[arg(long, value_enum, default_value = "markdown")]
        format: ContextFormat,
        /// Restrict to a single module path (e.g., `vec`, `cli`)
        #[arg(long, value_name = "NAME")]
        module: Option<String>,
    },

    /// Semantic diff of two fastC sources, flagging weakened contracts
    ///
    /// Reports added / removed pub functions and signature changes, and
    /// contracts that got weaker (an `@ensures` no longer implied, or a
    /// stronger `@requires`), checked with Z3 when it is on PATH.
    Diff {
        /// Old source
        old: PathBuf,
        /// New source
        new: PathBuf,
        /// Output format
        #[arg(long, value_enum, default_value = "markdown")]
        format: DiffFormat,
        /// Include text diffs of function bodies (off by default —
        /// only signature / annotation / header changes are shown)
        #[arg(long)]
        include_bodies: bool,
        /// Exit with status 1 if any contract got weaker
        /// (`ensures-weakened` or `requires-strengthened`). For CI and
        /// agent guardrails.
        #[arg(long)]
        deny_weakening: bool,
    },

    /// Prove @requires/@ensures obligations; exits 1 if one is disproved
    ///
    /// Runs the syntactic and Z3 tiers (Z3 must be on PATH), then prints each
    /// obligation with its stable ID, goal and status; disproved
    /// obligations come with a counterexample. Exits 1 if any
    /// obligation is disproved, or if any obligation at V3 (`--level V3`,
    /// `[verification] default = "V3"`, or `@verify(V3)`) is not proven.
    Prove {
        /// Replay each SMT obligation N times with varied seeds and resource limits.
        #[arg(long, value_name="N", value_parser=clap::value_parser!(u32).range(1..))]
        brittleness: Option<u32>,
        /// Source file. Defaults to the project's src/main.fc or src/lib.fc.
        input: Option<PathBuf>,
        /// Verification level. Defaults to the project's
        /// `[verification] default` (V2 outside a project). With V3, exit
        /// non-zero on anything unproven.
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        /// Only obligations owned by this function
        #[arg(long, value_name = "NAME")]
        function: Option<String>,
        /// Don't look for proven suggestions. By default, when the file
        /// fails V3, candidate `@invariant` / `@ensures` / `@requires`
        /// clauses are proven and those that unblock something are listed
        /// (`suggestions`); `fastc fix --v3 --write` adds them.
        #[arg(long)]
        no_suggest: bool,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        /// Output format
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
        /// Write a proof bundle to this directory: every SMT query the
        /// verdict used, its answer, the solver and a hashed manifest.
        /// Check it with `fastc recheck DIR`.
        #[arg(long, value_name = "DIR", conflicts_with = "function")]
        bundle: Option<PathBuf>,
        /// Only obligations that are not proven (as `fastc obligations
        /// --unresolved`)
        #[arg(long)]
        unresolved: bool,
        /// Emit per-pass timing JSON when the proof finishes; each module
        /// proven from its record (RFC 0015) is a pass that hit
        #[arg(long)]
        timing: bool,
        /// Path to write the timing JSON (default: stderr)
        #[arg(long, value_name = "PATH", requires = "timing")]
        timing_output: Option<PathBuf>,
    },

    /// List contract obligations (use --unresolved for what is left)
    ///
    /// Like `prove`, but `--unresolved` narrows the list to what still
    /// needs work, and the exit code is 0 unless compilation fails.
    Obligations {
        /// Source file. Defaults to the project's src/main.fc or src/lib.fc.
        input: Option<PathBuf>,
        /// Only obligations that are not proven
        #[arg(long)]
        unresolved: bool,
        /// Leave out `@requires` checked on function entry; the call-site
        /// obligations that hold callers to them are still listed
        #[arg(long)]
        hide_entry_checks: bool,
        /// Only obligations owned by this function
        #[arg(long, value_name = "NAME")]
        function: Option<String>,
        /// Skip the Z3 tier (syntactic tier only)
        #[arg(long)]
        no_smt: bool,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        /// Print only how many obligations each tier closed, and their share
        #[arg(long)]
        stats: bool,
        /// Output format
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Mutation-test contracts: find @ensures that a wrong body still satisfies
    ///
    /// Applies small deterministic mutations to the body of every function
    /// whose @ensures are all proven (flip a comparison, change a constant by
    /// one, swap `+`/`-`, replace an operand with another parameter of the
    /// same type, drop a statement, negate an `if`, return a parameter), and
    /// re-proves each mutant. A mutant whose @ensures still verify is a spec
    /// gap: the contract does not pin down that behaviour. Prints each
    /// survivor with its diff and a mutation score per function, killed /
    /// (killed + survived). Needs Z3 on PATH.
    Mutate {
        /// Source file (only its own functions). Default: the whole
        /// project, src/main.fc or src/lib.fc and the module files it loads
        input: Option<PathBuf>,
        /// Only this function (`f` or `mod::f`; a bare name finds the one
        /// `mod::f` it names). An error when nothing matches
        #[arg(long, value_name = "NAME")]
        function: Option<String>,
        /// At most N mutants per function (the first N in source order)
        #[arg(long, value_name = "N")]
        max: Option<usize>,
        /// Threads proving mutants. Defaults to the number of CPUs
        #[arg(long, value_name = "N")]
        jobs: Option<usize>,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        /// Verification level, as for `fastc prove`
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        /// Print the report as JSON (schema `fastc.mutate.v1`)
        #[arg(long)]
        json: bool,
        /// Exit with status 1 if any mutant survives
        #[arg(long)]
        fail_on_survivors: bool,
    },

    /// Print a reviewer manifest: every function's capabilities and contracts
    ///
    /// For every function: its signature, the capabilities it takes, its
    /// @requires/@ensures as canonical source with each obligation's ID,
    /// status and tier, the call-site obligations in its body, and its
    /// verification level. With --since, only the functions whose
    /// signature, contracts, capabilities or @verify level changed since a
    /// git ref, flagged ensures-weakened / requires-strengthened (breaking)
    /// or ensures-strengthened / requires-weakened, plus removed functions
    /// and new capability grants. Deterministic output.
    Review {
        /// Source file. Defaults to the project's src/main.fc or src/lib.fc.
        input: Option<PathBuf>,
        /// Only list what changed since this git ref (branch, tag or commit)
        #[arg(long, value_name = "GIT_REF")]
        since: Option<String>,
        /// Print JSON (schema `fastc.review.v1`)
        #[arg(long, conflicts_with = "markdown")]
        json: bool,
        /// Print markdown (the default)
        #[arg(long)]
        markdown: bool,
        /// Skip the Z3 tier (syntactic tier only)
        #[arg(long)]
        no_smt: bool,
        /// Verification level, as for `fastc prove`
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        #[command(flatten)]
        budget: ProveBudgetArgs,
    },

    /// Look up the standard library: signatures, contracts and capabilities
    ///
    /// Lists the prelude's public functions and types, generated from the
    /// prelude compiled into this binary. QUERY is a module (`fs`), a
    /// function (`fs::read_bytes`), a type (`Str`) or a bare name
    /// (`from_cstr`, searched in every module). Without QUERY, lists every
    /// module and its functions.
    Doc {
        /// Module, `module::function`, type, or bare name
        query: Option<String>,
        /// Print JSON (schema `fastc.doc.v1`)
        #[arg(long)]
        json: bool,
    },

    /// Plan independently verifiable work for approved spec functions
    Plan {
        /// Emit fastc.plan.v1 JSON
        #[arg(long)]
        json: bool,
        /// Print issue-create commands for unfinished orders
        #[arg(long, conflicts_with = "json")]
        grite: bool,
        /// With --grite: run grite (since 2.0): create the missing issues,
        /// close those of finished orders and of superseded spec versions.
        /// Verifies finished orders with their tests first. Run it in the
        /// main checkout, not in a fork
        #[arg(long, requires = "grite", conflicts_with = "since")]
        apply: bool,
        /// Only approvals changed since this git revision and affected callers
        #[arg(long, value_name = "REF")]
        since: Option<String>,
    },

    /// Decide whether a change may be merged (since 2.0)
    ///
    /// For parallel agent work (#232): compares the working tree with the
    /// merge base of --base and fails when an approval or gate setting
    /// changed without a sign-off, `specs/`, `specs.lock` or `fastc.toml`
    /// changed (unless --allow-spec-changes), a contract in a changed
    /// source file got weaker or a check was switched off, or a finished
    /// work order fails `fastc verify --level V3 --only ID`. Runs project
    /// tests. Exits 1 when the change must not be merged.
    MergeGate {
        /// The branch or commit the change will be merged into
        #[arg(long, value_name = "REF")]
        base: String,
        /// A work order the change finishes; it must pass (repeatable)
        #[arg(long = "order", value_name = "ID")]
        orders: Vec<String>,
        /// Allow changes to specs/, specs.lock and fastc.toml (a person's
        /// spec change); approvals must still be signed off
        #[arg(long)]
        allow_spec_changes: bool,
        /// Also run `fastc verify --level V3 --no-run` on the whole
        /// project (the last merge, when no order is unfinished)
        #[arg(long)]
        full: bool,
        /// Build the tests with ASan and UBSan
        #[arg(long)]
        sanitize: bool,
        /// Print JSON (schema `fastc.merge_gate.v1`)
        #[arg(long)]
        json: bool,
    },

    /// Spec files (specs/*.fcs): check implementations, approve spec changes
    ///
    /// `fastc spec check` checks every spec against its implementations
    /// and `specs.lock`; `fastc spec list` lists the specs and who
    /// implements them; `fastc spec approve` records the current specs as
    /// approved. Approving is a human decision: coding agents must never
    /// run it.
    Spec {
        #[command(subcommand)]
        action: SpecAction,
    },

    /// Run the MCP (Model Context Protocol) server on stdin/stdout
    ///
    /// For coding agents. Speaks newline-delimited JSON-RPC 2.0 (the
    /// MCP stdio transport). Tools: check, prove, mutate, review, explain,
    /// context, diff, caps_summary, stdlib, spec_check (there is no tool to
    /// approve spec changes). Paths in tool calls are relative to the
    /// directory the server starts in. Claude Code setup:
    /// `claude mcp add fastc -- fastc mcp`. Other clients:
    /// https://docs.fastc-lang.com/cli/mcp/
    Mcp {},

    /// Serve `fastc build` for this project from a long-lived process
    /// (experimental, Unix)
    ///
    /// Runs in the foreground until stopped. With `FASTC_DAEMON=1`,
    /// `fastc build` and `fastc check` reuse decoded records and parsed
    /// module files between requests (RFC 0015, #231, #31).
    #[command(hide = true)]
    Daemon {
        /// Stop the project's daemon instead
        #[arg(long)]
        stop: bool,
    },

    /// Show or clean fastC's build, proof and dependency caches
    ///
    /// `fastc cache info` lists each cache with its location, entry count
    /// and size. `fastc cache clean` removes entries: all of them, those
    /// unused for longer than `--older-than`, or the least recently used
    /// until the caches fit in `--max-size`. Every cache is safe to
    /// delete; the next run recomputes what it needs.
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },

    /// Write a software bill of materials (CycloneDX or SPDX JSON)
    ///
    /// Lists the project's dependencies from `fastc.toml` and `fastc.lock`
    /// (git URL, commit and content sha256; path dependencies are hashed
    /// now), the compiler version, and the C runtime header fastC embeds.
    /// The timestamp comes from SOURCE_DATE_EPOCH when set.
    Sbom {
        /// Output format
        #[arg(long, value_enum, default_value = "cyclonedx")]
        format: SbomFormat,
        /// Write to this file instead of stdout
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
        /// Fail if a git dependency has no recorded sha256 (run `fastc lock`)
        #[arg(long)]
        require_pinned: bool,
    },

    /// Report the capabilities each package uses; check against a baseline
    ///
    /// Lists, per package (the project and each fetched dependency), the
    /// functions that take capability parameters and the extern (FFI)
    /// functions it declares. With `--baseline`, exits 1 when a package
    /// uses a capability (or FFI) the baseline does not record. Write a
    /// baseline with `fastc caps -o caps.baseline.json`.
    Caps {
        /// A single source file instead of the current project
        input: Option<PathBuf>,
        /// Output format
        #[arg(long, value_enum, default_value = "json")]
        output_format: CapsFormat,
        /// Write the report to this file instead of stdout
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
        /// Compare against this report and fail on new capability grants
        #[arg(long, value_name = "PATH", visible_alias = "fail-on-new-caps")]
        baseline: Option<PathBuf>,
        /// With --baseline, also fail when a capability reaches a function
        /// that did not take it before, even if its package already used it
        #[arg(long, requires = "baseline")]
        per_function: bool,
    },

    /// Report static stack bounds in bytes (x86-64 Linux cc or Windows clang)
    Stack {
        input: PathBuf,
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },

    /// Check build provenance and print one qualified function's record as JSON
    Why {
        function: String,
        #[arg(long, default_value = "build/provenance.json")]
        from: PathBuf,
    },

    /// List what the verdict rests on; check against a baseline
    ///
    /// Proves the file (or the project and the dependencies it uses) and
    /// lists, per package, every assumption: extern functions reached,
    /// unsafe code, obligations left to runtime checks, callee clauses
    /// that are only checked at runtime, callees built at V0 or V1,
    /// `allow_unknown`, `allow_runtime_checks` and each runtime check it
    /// lets through at V3, dependencies built below the project's level and
    /// `@panics(never)` assumptions. With `--baseline`, exits 1 when a
    /// package has an assumption the baseline does not record. Write a
    /// baseline with `fastc assumptions -o assumptions.baseline.json`.
    Assumptions {
        /// A single source file instead of the current project
        input: Option<PathBuf>,
        /// Verification level. Defaults to the project's `[verification]
        /// default` (V2 outside a project).
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        #[command(flatten)]
        budget: ProveBudgetArgs,
        /// Output format
        #[arg(long, value_enum, default_value = "json")]
        output_format: CliCheckFormat,
        /// Write the document to this file instead of stdout
        #[arg(short, long, value_name = "PATH")]
        output: Option<PathBuf>,
        /// Compare against this document and fail on new assumptions
        #[arg(long, value_name = "PATH")]
        baseline: Option<PathBuf>,
    },

    /// Re-run every SMT query of a proof bundle, with no cache
    ///
    /// Checks the bundle's hashes, then runs each recorded query from
    /// scratch and fails on any answer that differs from the recorded
    /// one. Needs only the bundle, not the sources. `--solver cvc5`
    /// cross-checks with cvc5 (set FASTC_CVC5 to its path): `sat` against
    /// `unsat` fails, and an answer cvc5 does not give is reported as
    /// unconfirmed.
    Recheck {
        /// The bundle directory (`fastc prove --bundle DIR`)
        dir: PathBuf,
        /// Solver to re-run the queries with
        #[arg(long, value_enum, default_value = "z3")]
        solver: RecheckSolverArg,
        /// Wall-clock limit per query, in milliseconds
        #[arg(long, value_name = "MS", default_value_t = 60000,
              value_parser = clap::value_parser!(u64).range(1..))]
        timeout_ms: u64,
        /// Output format
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum RecheckSolverArg {
    Z3,
    Cvc5,
}

#[derive(Subcommand)]
enum CacheAction {
    /// List the caches: location, entries, size
    Info {
        /// Output format
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },
    /// Remove cache entries (default: the build and proof caches, everything)
    Clean {
        /// Clean the build caches (emitted C)
        #[arg(long)]
        build: bool,
        /// Clean the proof caches (SMT verdicts and function proof records). Without
        /// --older-than or --max-size, also the build caches, whose C was built from them
        #[arg(long)]
        proofs: bool,
        /// Clean the fetched dependency sources (re-fetched on the next build)
        #[arg(long)]
        deps: bool,
        /// Clean every cache, including dependencies
        #[arg(long, conflicts_with_all = ["build", "proofs", "deps"])]
        all: bool,
        /// Only remove entries unused for longer than this (days, or e.g. 12h)
        #[arg(long, value_name = "AGE")]
        older_than: Option<String>,
        /// Remove least recently used entries until the selected caches
        /// take at most this much space (e.g. 500MB, 2GiB)
        #[arg(long, value_name = "SIZE")]
        max_size: Option<String>,
        /// Show what would be removed without removing it
        #[arg(long)]
        dry_run: bool,
        /// Output format
        #[arg(long, value_enum, default_value = "text")]
        output_format: CliCheckFormat,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum SbomFormat {
    /// CycloneDX 1.5 JSON
    Cyclonedx,
    /// SPDX 2.3 JSON
    Spdx,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum CapsFormat {
    Json,
    Markdown,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ContextFormat {
    Markdown,
    Json,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum DiffFormat {
    Markdown,
    Json,
}

#[derive(Subcommand)]
enum SpecAction {
    /// Check every spec: implemented, met by each implementation at the
    /// package's level, and approved in specs.lock
    ///
    /// Exits 1 when a spec has no implementation, an implementation's
    /// @ensures is disproved (or, at V3, not proven), or a spec item is
    /// new, changed or weakened since it was approved (per `[specs]` in
    /// fastc.toml; weakened and removed specs fail by default). When
    /// `[specs] approvers` is set, also exits 1 if an approval is not
    /// signed by a listed approver. With --since, also exits 1 if
    /// specs.lock changed since that git ref: the change approves a spec
    /// change, which needs a human sign-off outside the agent's reach
    /// (see the CI recipe in the docs). If the ref lists approvers, its
    /// list is the one used, and a signed approval that is not a
    /// weakening or a removal is that sign-off.
    Check {
        /// Print JSON (schema `fastc.spec_check.v1`)
        #[arg(long)]
        json: bool,
        /// Verification level, as for `fastc prove`
        #[arg(long, value_name = "LEVEL", value_parser = parse_level)]
        level: Option<fastc::verify::VerifyLevel>,
        /// Skip the Z3 tier (syntactic tier only)
        #[arg(long)]
        no_smt: bool,
        /// Fail if specs.lock changed since this git ref (signed approvals
        /// pass, unless they weaken or remove a spec)
        #[arg(long, value_name = "GIT_REF")]
        since: Option<String>,
        /// Also compile the project's entry file with a generated `main`
        /// that calls every implementation on its `@example` inputs (#180),
        /// run it, and fail if one returns another value or traps. Needs
        /// a C compiler. Builds in build/examples/.
        #[arg(long)]
        run_examples: bool,
        #[command(flatten)]
        budget: ProveBudgetArgs,
    },
    /// List every spec, its contract and the functions implementing it
    List {
        /// Print JSON (schema `fastc.spec_list.v1`)
        #[arg(long)]
        json: bool,
    },
    /// Record the current specs as approved in specs.lock (a human action)
    ///
    /// Shows every unapproved spec change, asks for confirmation on the
    /// terminal, then writes specs.lock. Coding agents must never run
    /// this: approving a spec change is the human sign-off the gate
    /// exists for. Without a terminal it refuses unless --yes is given.
    /// When `[specs] approvers` is set in fastc.toml, each approval is
    /// signed with an SSH key (--key, else git's SSH signing key), and
    /// `fastc spec check` rejects approvals not signed by a listed
    /// approver.
    Approve {
        /// Approve only this item (`module::name`); repeatable
        #[arg(long = "item", value_name = "NAME")]
        items: Vec<String>,
        /// Don't ask for confirmation (for a script a person runs)
        #[arg(long)]
        yes: bool,
        /// Sign the approvals with this SSH key (a private key file, or a
        /// public key whose private half is in ssh-agent). Default: git's
        /// `user.signingkey` when `gpg.format = ssh` and the project lists
        /// approvers
        #[arg(long, value_name = "PATH")]
        key: Option<std::path::PathBuf>,
        /// The identity to sign as, as listed in `[specs] approvers`.
        /// Default: git's `user.email`
        #[arg(long = "as", value_name = "IDENTITY")]
        identity: Option<String>,
    },
}

#[derive(Subcommand)]
enum TargetAction {
    /// List all cross-compile target triples fastC ships presets for.
    List,
    /// Verify that the backend (zig cc by default, or --cc-override) can
    /// produce a binary for `triple`. Exits 0 on success, 1 on failure.
    /// Used by CI matrices to skip targets the runner doesn't support.
    Check {
        /// Target triple (e.g. aarch64-linux-musl)
        triple: String,
        /// Override the C compiler with a custom binary.
        #[arg(long, value_name = "PATH")]
        cc_override: Option<String>,
    },
}

/// Stack for the compiler's main thread. The parser, checker and
/// verifier recurse over the program, and Windows gives the main thread
/// only 1 MiB (Linux 8 MiB), which a debug build of `fastc prove`
/// overflows on ordinary programs.
const MAIN_STACK_BYTES: usize = 64 << 20;

/// The command already emitted its diagnostic. Only the outermost CLI
/// may exit the process: a daemon worker must return to the listener.
#[derive(Debug, thiserror::Error, miette::Diagnostic)]
#[error("check failed")]
struct CheckReported;

#[test]
fn daemon_check_recovers_after_a_json_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.fc");
    let check = || {
        run_for_daemon(vec![
            "fastc".into(),
            "check".into(),
            "--output-format".into(),
            "json".into(),
            file.display().to_string(),
        ])
    };
    std::fs::write(&file, "fn f() -> i32 { return false; }").unwrap();
    assert_eq!(check(), 1);
    std::fs::write(&file, "fn f() -> i32 { return 1; }").unwrap();
    assert_eq!(check(), 0);
}

fn main() -> Result<()> {
    // Forward eligible build/check requests (RFC 0015 phase 4).
    #[cfg(unix)]
    if let Some(code) = fastc::daemon::forward(&std::env::args().collect::<Vec<_>>()) {
        std::process::exit(code);
    }
    let worker = std::thread::Builder::new()
        .name("fastc".to_string())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(real_main)
        .into_diagnostic()?;
    match worker.join() {
        Ok(Err(report)) if report.is::<CheckReported>() => std::process::exit(1),
        Ok(Err(report)) if is_compile_error(&report) => {
            // A compile error points at the guide (since 1.6).
            let text = format!("{report:?}");
            eprintln!("Error: {text}");
            eprintln!("hint: {}", fastc::guide::hint_for(&text));
            std::process::exit(1);
        }
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Is `report` a fastC compile error that the guide helps with (a parse,
/// name, type, safety or P10 error), rather than a usage or I/O error or a
/// V3 verification failure (which carries its own suggestion)?
fn is_compile_error(report: &miette::Report) -> bool {
    needs_guide(report.as_ref())
}

fn needs_guide(d: &dyn miette::Diagnostic) -> bool {
    match d.code().map(|c| c.to_string()) {
        Some(c) if c == "fastc::multiple" => d
            .related()
            .is_some_and(|mut related| related.any(needs_guide)),
        Some(c) => c.starts_with("fastc::") && c != "fastc::verify",
        None => false,
    }
}

/// Run the command line `args` in this process on a fresh thread, as
/// `main` does, and return its exit code: how `fastc daemon` serves a
/// request.
#[cfg(any(unix, test))]
fn run_for_daemon(args: Vec<String>) -> i32 {
    let worker = std::thread::Builder::new()
        .name("fastc".to_string())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(move || {
            let cli = match Cli::try_parse_from(&args) {
                Ok(cli) => cli,
                Err(e) => {
                    let _ = e.print();
                    return e.exit_code();
                }
            };
            match real_main_with(cli) {
                Ok(()) => 0,
                Err(report) if report.is::<CheckReported>() => 1,
                Err(report) if is_compile_error(&report) => {
                    let text = format!("{report:?}");
                    eprintln!("Error: {text}");
                    eprintln!("hint: {}", fastc::guide::hint_for(&text));
                    1
                }
                Err(report) => {
                    eprintln!("Error: {report:?}");
                    1
                }
            }
        });
    match worker.map(|w| w.join()) {
        Ok(Ok(code)) => code,
        _ => 101,
    }
}

fn real_main() -> Result<()> {
    real_main_with(Cli::parse())
}

fn real_main_with(cli: Cli) -> Result<()> {
    if let Some(dir) = &cli.cache_dir {
        fastc::cache_admin::set_proof_cache_dir(dir);
    }

    // A FASTC_Z3 that doesn't name a file is a configuration error for
    // every command that may run the solver (#92), not a quiet fallback
    // to runtime checks.
    if matches!(
        cli.command,
        Commands::Compile { .. }
            | Commands::Check { .. }
            | Commands::CertReport { .. }
            | Commands::Build { .. }
            | Commands::Run { .. }
            | Commands::Test { .. }
            | Commands::Bench { .. }
            | Commands::Prove { .. }
            | Commands::Migrate { .. }
            | Commands::Obligations { .. }
            | Commands::Mutate { .. }
            | Commands::Review { .. }
            | Commands::Stack { .. }
            | Commands::Assumptions { .. }
            | Commands::Recheck { .. }
    ) && let Some(e) = fastc::discharge::SmtBackend::detect().config_error()
    {
        return Err(miette::miette!("{}", e));
    }
    if let Err(e) = fastc::discharge::Solver::from_env() {
        return Err(miette::miette!("{}", e));
    }

    match cli.command {
        Commands::Compile {
            input,
            output,
            emit_header,
            p10: _,
            safety_level,
            strict,
            timing,
            timing_output,
            prove,
            no_prove,
            budget,
            discharge_output,
            level,
            caps_output,
            reproducible,
            output_format,
            no_runtime_header,
            emit,
        } => {
            let json_mode = matches!(output_format, CliCheckFormat::Json);
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            // Module and spec lookup always start at the actual input file.
            let filename = input.display().to_string();

            // P10 rules are always enabled (use --safety-level=relaxed to disable)
            let mut config = fastc::P10Config::from_level(safety_level.into());
            if strict {
                config.strict_mode = true;
            }

            if timing {
                fastc::timing::install(&filename);
            }

            // --prove enables the SMT tier (tier-1 syntactic discharge
            // always runs unless --no-prove forces every obligation to
            // runtime). --no-prove wins if both somehow set. H2: on-disk
            // discharge cache, rooted at the project (or the user cache
            // dir, #128) so repeat `fastc compile --prove` runs reuse Z3
            // verdicts.
            let cache_root = fastc::prove::cache_root_for(&input);
            // Verification level: an explicit V2 or V3 runs Z3 whenever it is
            // installed (V3 also switches it on inside the pipeline). Without
            // --level, compile keeps its historical default: V2 semantics with
            // Z3 only under --prove.
            if no_prove && level == Some(fastc::verify::VerifyLevel::V3) {
                return Err(miette::miette!(
                    "--no-prove disables discharge, so nothing could be proven at --level V3"
                ));
            }
            let budget = fastc::prove::budget_for(&input.display().to_string(), budget.into());
            if !no_prove && let Some(e) = budget.solver_error() {
                return Err(miette::miette!("{}", e));
            }
            let z3 = fastc::discharge::SmtBackend::detect_for(budget.solver()).is_available();
            let smt_by_level = level.is_some_and(|l| l >= fastc::verify::VerifyLevel::V2) && z3;
            let mut discharge_cfg = fastc::discharge::DischargeConfig {
                enable: (prove || smt_by_level) && !no_prove,
                syntactic: !no_prove,
                cache_root,
                ..Default::default()
            };
            budget.apply(&mut discharge_cfg);
            let policy = fastc::prove::policy_for(
                &input.display().to_string(),
                Some(level.unwrap_or_default()),
            );

            // H4 — global build cache. Skip the lex→…→emit pipeline
            // entirely when this exact (source, version, safety, target,
            // header, strict) tuple has been compiled before. Only
            // active when neither --prove nor --no-prove was passed
            // (so the discharge report — which we'd otherwise lose —
            // isn't silently skipped), and when the header isn't
            // needed (the cache stores the C output only). For
            // common edit-loop usage of `fastc compile foo.fc`, this
            // shaves the per-pass time down to a single read.
            let level_label = match safety_level {
                CliSafetyLevel::Standard => "standard",
                CliSafetyLevel::Critical => "critical",
                CliSafetyLevel::Relaxed => "relaxed",
            };
            // Module and spec files change the C without changing this
            // file, so their contents are part of the key.
            let project_hash = fastc::build_cache::project_inputs_hash(&input);
            // The level, the solver (or its absence) and its budget decide
            // verdicts and which checks the C keeps (#226).
            let verification = fastc::build_cache::verification_key(&discharge_cfg, &policy);
            let verification = format!("{verification}\0repro={reproducible}");
            let build_key = fastc::build_cache::CacheKey {
                source: &source,
                filename: &filename,
                fastc_version: fastc::build_cache::compiler_id(),
                safety_level: level_label,
                target_triple: None,
                emit_header,
                strict,
                dep_content_hash: project_hash.as_deref(),
                verification: &verification,
            };
            // The cache stores only the C, so a build that must also
            // produce a report from the pipeline (discharge, timing)
            // always runs it (#116).
            let cache_eligible = !prove
                && !no_prove
                && level.is_none()
                && !emit_header
                && !timing
                && discharge_output.is_none()
                && fastc::build_cache::modules_covered(&input, &source);

            let (c_code, header, discharge_report) = if cache_eligible
                && let Some(cached) = fastc::build_cache::lookup(&build_key)
            {
                (cached, None, fastc::discharge::DischargeReport::default())
            } else {
                let compile = if reproducible {
                    fastc::compile_reproducible
                } else {
                    fastc::compile_verified
                };
                let result = match compile(
                    &source,
                    &filename,
                    emit_header,
                    config,
                    &discharge_cfg,
                    &policy,
                ) {
                    Ok(r) => r,
                    Err(e) if json_mode => json_error_exit(&e, &filename),
                    Err(e) => return Err(e.with_file_name(&filename).into()),
                };
                // A compile where a query hit the wall-clock safety net
                // is not stored: that verdict reflects machine load.
                if cache_eligible && result.2.timed_out_count() == 0 && result.2.stack.is_empty() {
                    fastc::build_cache::store(&build_key, &result.0);
                }
                result
            };

            if timing {
                emit_timing(timing_output.as_deref())?;
            }

            if (prove || level == Some(fastc::verify::VerifyLevel::V2))
                && !z3
                && discharge_report.proven_count() < discharge_report.obligations.len()
            {
                eprintln!(
                    "warning: z3 not found on PATH; contracts the syntactic tier can't prove \
                     keep their runtime checks (install z3 for static discharge)"
                );
            }

            if let Some(path) = &discharge_output {
                let json = fastc::prove::with_assumptions_json(
                    &discharge_report.to_json(),
                    &discharge_report,
                    &policy,
                );
                if path == "-" {
                    eprintln!("{}", json);
                } else {
                    std::fs::write(path, json).into_diagnostic()?;
                    eprintln!("Discharge report: {}", path);
                }
            }

            if let Some(path) = &caps_output {
                let ast =
                    fastc::parse(&source, &filename).map_err(|e| e.with_file_name(&filename))?;
                let json = fastc::caps_summary::CapsSummary::from_file(&ast).to_json();
                if path == "-" {
                    eprintln!("{}", json);
                } else {
                    std::fs::write(path, json).into_diagnostic()?;
                    eprintln!("Caps report: {}", path);
                }
            }

            if emit == CliBackend::Pancake {
                let out = match fastc::compile_pancake(&source, &filename, policy.level) {
                    Ok(o) => o,
                    Err(e) if json_mode => json_error_exit(&e, &filename),
                    Err(e) => return Err(e.with_file_name(&filename).into()),
                };
                if output == "-" {
                    if !json_mode {
                        print!("{}", out.pancake);
                    }
                    return Ok(());
                }
                let path = std::path::Path::new(&output);
                std::fs::write(path, &out.pancake).into_diagnostic()?;
                let ffi = pancake_ffi_path(path);
                std::fs::write(&ffi, &out.ffi_c).into_diagnostic()?;
                if !no_runtime_header {
                    fastc::runtime::write_next_to(path).into_diagnostic()?;
                }
                if json_mode {
                    println!(
                        "{}",
                        serde_json::json!({
                            "status": "ok",
                            "pancake_path": output,
                            "ffi_c_path": ffi.display().to_string(),
                            "functions": out.functions,
                            "diagnostics": [],
                        })
                    );
                }
                return Ok(());
            }

            if output != "-" && !no_runtime_header {
                fastc::runtime::write_next_to(std::path::Path::new(&output)).into_diagnostic()?;
            }

            if json_mode {
                // B4: unified JSON envelope on success. Writes the C
                // to the requested output path (defaulting to stdout
                // suppressed when --output-format=json) so structured
                // consumers don't get the C body inline in stdout.
                let c_path = if output == "-" {
                    "<stdout>".to_string()
                } else {
                    std::fs::write(&output, &c_code).into_diagnostic()?;
                    output.clone()
                };
                let header_path = if let Some(ref h) = header {
                    let p = output.replace(".c", ".h");
                    if output != "-" {
                        std::fs::write(&p, h).into_diagnostic()?;
                    }
                    Some(p)
                } else {
                    None
                };
                println!(
                    "{{\n  \"status\": \"ok\",\n  \"c_path\": \"{}\",\n  \"header_path\": {},\n  \"diagnostics\": []\n}}",
                    c_path.replace('\\', "\\\\").replace('"', "\\\""),
                    match header_path {
                        Some(p) => format!("\"{}\"", p.replace('\\', "\\\\").replace('"', "\\\"")),
                        None => "null".to_string(),
                    }
                );
            } else if output == "-" {
                println!("{}", c_code);
                if let Some(h) = header {
                    eprintln!("\n--- Header ---\n{}", h);
                }
            } else {
                std::fs::write(&output, &c_code).into_diagnostic()?;

                if let Some(h) = header {
                    let header_path = output.replace(".c", ".h");
                    std::fs::write(&header_path, &h).into_diagnostic()?;
                }
            }
        }

        Commands::Check {
            input,
            p10: _,
            safety_level,
            strict,
            timing,
            timing_output,
            output_format,
        } => {
            if input.is_none() {
                require_project_pins()?;
            }
            let input = input.or_else(|| {
                let root = current_project_root()?;
                ["src/main.fc", "src/lib.fc"]
                    .iter()
                    .map(|rel| root.join(rel))
                    .find(|p| p.exists())
            });
            let Some(input) = input else {
                return Err(miette::miette!(
                    "no input file: pass one, or run inside a fastC project with \
                     src/main.fc or src/lib.fc"
                ));
            };
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            let filename = input.display().to_string();

            // P10 rules are always enabled (use --safety-level=relaxed to disable)
            let mut config = fastc::P10Config::from_level(safety_level.into());
            if strict {
                config.strict_mode = true;
            }

            if timing {
                fastc::timing::install(&filename);
            }

            // #182: the misleading-contract lints that need no solver,
            // from the same run of the front end as the check (#231).
            let lints = match fastc::check_with_lints(&source, &filename, config) {
                Ok(lints) => lints,
                Err(e) => {
                    if matches!(output_format, CliCheckFormat::Json) {
                        print_json_error(&e, &filename);
                        return Err(CheckReported.into());
                    }
                    return Err(e.with_file_name(&filename).into());
                }
            };

            if timing {
                emit_timing(timing_output.as_deref())?;
            }

            let deny_lints = !lints.is_empty() && fastc::prove::lints_deny_for(&filename);
            match output_format {
                CliCheckFormat::Text => {
                    eprintln!("No errors found.");
                    for l in &lints {
                        eprintln!("{}", l.render());
                    }
                }
                CliCheckFormat::Json => {
                    // Print a stable JSON status line to stdout so agents
                    // can grep for `"status": "ok"`. Hand-rolled to
                    // avoid pulling serde_json into the hot path.
                    let level_label = match safety_level {
                        CliSafetyLevel::Standard => "standard",
                        CliSafetyLevel::Critical => "critical",
                        CliSafetyLevel::Relaxed => "relaxed",
                    };
                    let lints_json = if lints.is_empty() {
                        String::new()
                    } else {
                        format!(
                            ", \"lints\": [{}]",
                            lints
                                .iter()
                                .map(|l| l.json().to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    };
                    println!(
                        "{{\"status\": \"ok\", \"file\": \"{}\", \"safety_level\": \"{}\", \"strict\": {}{}}}",
                        escape_json(&filename),
                        level_label,
                        strict,
                        lints_json
                    );
                }
            }
            if deny_lints {
                eprintln!(
                    "error: {} misleading-contract lint(s), and fastc.toml sets [lints] \
                     misleading_contracts = \"deny\"",
                    lints.len()
                );
                return Err(CheckReported.into());
            }
        }

        Commands::P10Rules { safety_level } => {
            let config = fastc::P10Config::from_level(safety_level.into());
            let checker = fastc::P10Checker::new(config);
            checker.print_rules_summary();
        }

        Commands::CertReport {
            inputs,
            format,
            output,
            safety_level,
            project,
            project_name,
            fail_on_violation,
        } => {
            let config = fastc::P10Config::from_level(safety_level.into());
            let checker = fastc::P10Checker::new(config.clone());

            let mut file_reports = Vec::new();
            let mut any_non_compliant = false;

            for input in &inputs {
                let source = std::fs::read_to_string(input).into_diagnostic()?;
                let filename = input.display().to_string();

                // Parse the file to count functions and check for violations
                let ast = match fastc::parse(&source, &filename) {
                    Ok(ast) => ast,
                    Err(e) => {
                        eprintln!("{:?}", miette::Report::new(e.with_file_name(&filename)));
                        continue;
                    }
                };

                let function_count = ast
                    .items
                    .iter()
                    .filter(|item| matches!(item, fastc::Item::Fn(_)))
                    .count();
                let violations = checker.check(&ast, &source);

                let report = fastc::ComplianceReport::new(
                    &filename,
                    &config,
                    &violations,
                    &source,
                    function_count,
                );

                if !report.is_compliant() {
                    any_non_compliant = true;
                }

                file_reports.push(report);
            }

            // Generate output
            let output_text = if project {
                let project_report = fastc::ProjectReport::from_files(
                    project_name,
                    safety_level.into(),
                    file_reports,
                );
                match format {
                    CliReportFormat::Json => project_report.to_json(),
                    CliReportFormat::Compact => {
                        serde_json::to_string(&project_report).unwrap_or_default()
                    }
                    CliReportFormat::Text => {
                        // For project reports in text, concatenate individual reports
                        let mut text = String::new();
                        text.push_str(&format!(
                            "Project: {}\n",
                            project_report.project_name.as_deref().unwrap_or("unnamed")
                        ));
                        text.push_str(&format!("Status: {:?}\n", project_report.status));
                        text.push_str(&format!(
                            "Files: {} analyzed, {} compliant\n\n",
                            project_report.summary.files_analyzed,
                            project_report.summary.files_compliant
                        ));
                        text
                    }
                }
            } else if file_reports.len() == 1 {
                let report = &file_reports[0];
                match format {
                    CliReportFormat::Json => report.to_json(),
                    CliReportFormat::Compact => report.to_json_compact(),
                    CliReportFormat::Text => report.to_text(),
                }
            } else {
                // Multiple files without project flag - output as JSON array
                match format {
                    CliReportFormat::Json => {
                        serde_json::to_string_pretty(&file_reports).unwrap_or_default()
                    }
                    CliReportFormat::Compact => {
                        serde_json::to_string(&file_reports).unwrap_or_default()
                    }
                    CliReportFormat::Text => file_reports
                        .iter()
                        .map(|r| r.to_text())
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                }
            };

            if output == "-" {
                println!("{}", output_text);
            } else {
                std::fs::write(&output, &output_text).into_diagnostic()?;
                eprintln!("Report written to {}", output);
            }

            if fail_on_violation && any_non_compliant {
                std::process::exit(1);
            }
        }

        Commands::DumpSyntax {
            input,
            tokens,
            no_spans,
        } => {
            let source = if input == "-" {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .into_diagnostic()?;
                text
            } else {
                std::fs::read_to_string(&input).into_diagnostic()?
            };
            if tokens {
                print!("{}", fastc::syntax_dump::dump_tokens(&source));
            } else if input.ends_with(".fcs") {
                print!("{}", fastc::syntax_dump::dump_spec_ast(&source, !no_spans));
            } else {
                print!("{}", fastc::syntax_dump::dump_ast(&source, !no_spans));
            }
        }

        Commands::Fmt {
            inputs,
            output,
            check,
            compact,
            output_format,
        } => {
            let json_mode = matches!(output_format, CliCheckFormat::Json);
            let inputs = source_inputs(inputs)?;
            if inputs.len() > 1 {
                return fmt_many(&inputs, check, compact, output.is_some() || json_mode);
            }
            let input = inputs
                .into_iter()
                .next()
                .expect("source_inputs is nonempty");
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            let filename = input.display().to_string();

            if check {
                // Check mode: verify already formatted
                let already = fastc::fmt::format_path_with(&source, &filename, compact)
                    .map(|f| f == source)
                    .map_err(|e| e.with_file_name(&filename))?;
                if json_mode {
                    println!(
                        "{{\n  \"status\": \"ok\",\n  \"already_formatted\": {},\n  \"diagnostics\": []\n}}",
                        already
                    );
                    if !already {
                        std::process::exit(1);
                    }
                } else if already {
                    eprintln!("File is already formatted.");
                } else {
                    eprintln!(
                        "File is not formatted. Run `fastc fmt {}{}` to format.",
                        if compact { "--compact " } else { "" },
                        input.display()
                    );
                    std::process::exit(1);
                }
            } else {
                // Format mode
                let formatted = fastc::fmt::format_path_with(&source, &filename, compact)?;
                if json_mode {
                    let changed = formatted != source;
                    let escaped = formatted
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                        .replace('\r', "\\r")
                        .replace('\n', "\\n");
                    println!(
                        "{{\n  \"status\": \"ok\",\n  \"changed\": {},\n  \"formatted\": \"{}\",\n  \"diagnostics\": []\n}}",
                        changed, escaped
                    );
                    // Side effect: if the user passed an output path
                    // (not stdout), also write the file.
                    if let Some(path) = output.as_deref()
                        && path != "-"
                    {
                        std::fs::write(path, &formatted).into_diagnostic()?;
                    }
                } else {
                    match output.as_deref() {
                        Some("-") => {
                            print!("{}", formatted);
                        }
                        Some(path) => {
                            std::fs::write(path, &formatted).into_diagnostic()?;
                        }
                        None => {
                            // In-place formatting
                            std::fs::write(&input, &formatted).into_diagnostic()?;
                            eprintln!("Formatted {}.", input.display());
                        }
                    }
                }
            }
        }

        Commands::New {
            name,
            r#type,
            template,
            build,
            print,
            specs,
            parallel_agents,
            agents,
        } => {
            let code = template.code();
            if print {
                let Some(code) = code else {
                    return Err(miette::miette!(
                        "--print shows a starter program: use --template parser, out-param \
                         or state-machine"
                    ));
                };
                print!("{}", code.source());
                return Ok(());
            }
            let name = name.unwrap_or_default();
            if code.is_some() && !matches!(r#type, CliProjectType::Binary) {
                return Err(miette::miette!(
                    "--template {} is a program with a `main`: use it with --type binary",
                    code.map(|c| c.name()).unwrap_or_default()
                ));
            }
            let build_template = build.or(template.build()).unwrap_or(CliBuildTemplate::Make);
            let current_dir = std::env::current_dir().into_diagnostic()?;
            fastc::create_project(&name, &current_dir, r#type.into(), build_template.into())?;
            if let Some(code) = code {
                std::fs::write(current_dir.join(&name).join("src/main.fc"), code.source())
                    .into_diagnostic()?;
                eprintln!(
                    "src/main.fc is the {} template: `fastc verify --level V3` passes as \
                     written; keep its shape as you change it",
                    code.name()
                );
            }
            if specs {
                fastc::scaffold::add_specs(&current_dir.join(&name), r#type.into())?;
            }
            if parallel_agents {
                fastc::scaffold::add_parallel_agents(&current_dir.join(&name))?;
            }
            fastc::scaffold::write_agent_files(&current_dir.join(&name), agents.into())?;
        }

        Commands::Init {
            path,
            r#type,
            template,
            agents,
        } => {
            let path = if path.is_absolute() {
                path
            } else {
                std::env::current_dir().into_diagnostic()?.join(path)
            };
            fastc::init_project(&path, r#type.into(), template.into())?;
            fastc::scaffold::write_agent_files(&path, agents.into())?;
        }

        Commands::Guide { topic, list } => {
            if list {
                for t in fastc::guide::topics() {
                    println!("{}", t.name);
                }
                return Ok(());
            }
            let name = topic.as_deref().unwrap_or(fastc::guide::DEFAULT_TOPIC);
            match fastc::guide::topic(name) {
                Some(text) => print!("{text}"),
                None => {
                    eprintln!(
                        "error: no guide topic `{name}`; topics: {}",
                        fastc::guide::topic_names().join(", ")
                    );
                    std::process::exit(2);
                }
            }
        }

        Commands::Plan {
            json,
            grite,
            apply,
            since,
        } => {
            let root = current_project_root()
                .ok_or_else(|| miette::miette!("no fastc.toml here or above"))?;
            let orders = if apply {
                fastc::plan::verified_orders(&root)
            } else {
                fastc::plan::orders(&root, since.as_deref())
            }
            .map_err(|e| miette::miette!("{}", e))?;
            if apply {
                let actions = fastc::plan::grite::sync(&root, &orders)
                    .map_err(|e| miette::miette!("{}", e))?;
                // Kept issues may predate the current file layout.
                for order in &orders {
                    if let Some(warning) = order.overlap_warning() {
                        eprintln!("{}: {warning}", order.id());
                    }
                }
                for a in &actions {
                    println!("{:10} {}  {}", a.action, a.issue_id, a.order);
                }
                if actions.is_empty() {
                    eprintln!("grite issues are up to date");
                }
            } else if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"schema":"fastc.plan.v1","orders":orders})
                    )
                    .into_diagnostic()?
                );
            } else {
                for order in orders.iter().filter(|o| !grite || !o.done()) {
                    println!("{}", order.line(grite))
                }
                if !grite && !orders.is_empty() {
                    eprintln!("{}", fastc::plan::MERGE_REMINDER);
                }
            }
        }
        Commands::MergeGate {
            base,
            orders,
            allow_spec_changes,
            full,
            sanitize,
            json,
        } => {
            let root = current_project_root()
                .ok_or_else(|| miette::miette!("no fastc.toml here or above"))?;
            let opts = fastc::merge_gate::Options {
                base,
                orders,
                allow_spec_changes,
                full: if full {
                    Some(std::env::current_exe().into_diagnostic()?)
                } else {
                    None
                },
                sanitize,
            };
            let report =
                fastc::merge_gate::run(&root, &opts).map_err(|e| miette::miette!("{}", e))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).into_diagnostic()?
                );
            } else {
                print!("{}", fastc::merge_gate::render_text(&report));
            }
            if !report.passes {
                std::process::exit(1);
            }
        }
        Commands::Report { log, output_format } => {
            log.report(matches!(output_format, CliCheckFormat::Json))?
        }
        Commands::Record {
            log,
            work_order,
            outcome,
            duration_ms,
            usage,
        } => log.append(&work_order, outcome, duration_ms, usage)?,
        Commands::Verify {
            args,
            only,
            usage,
            work_order,
            log,
            level,
            sanitize,
            no_run,
            run_timeout,
            output_format,
        } => {
            let Some(root) = current_project_root() else {
                return Err(miette::miette!(
                    "`fastc verify` runs in a fastC project: no fastc.toml here or in a parent \
                     directory (for one file, use `fastc check FILE` and `fastc prove FILE`)"
                ));
            };
            let start = std::time::Instant::now();
            let report = if let Some(id) = only {
                if level.is_some_and(|l| l != fastc::verify::VerifyLevel::V3) {
                    return Err(miette::miette!("--only requires V3"));
                }
                fastc::plan::verify(&root, &id)
            } else {
                let opts = fastc::verify_all::Options {
                    exe: std::env::current_exe().into_diagnostic()?,
                    dir: root,
                    level,
                    sanitize,
                    run_main: !no_run,
                    run_args: args,
                    run_timeout: std::time::Duration::from_secs(run_timeout),
                };
                fastc::verify_all::run(&opts)
            };
            if let Some(id) = work_order {
                let outcome = report
                    .steps
                    .iter()
                    .find(|s| !s.ok)
                    .map_or(fastc::verify_all::Outcome::Pass, |s| s.outcome);
                if let Err(e) = log.append(&id, outcome, start.elapsed().as_millis() as u64, usage)
                {
                    eprintln!("warning: telemetry not recorded: {e}");
                }
            }
            match output_format {
                CliCheckFormat::Json => {
                    println!("{}", verify_json(&report));
                }
                CliCheckFormat::Text => {
                    let text = fastc::verify_all::render_text(&report);
                    print!("{}", text);
                    if !report.ok {
                        eprintln!("hint: {}", fastc::guide::hint_for(&text));
                    }
                }
            }
            if !report.ok {
                std::process::exit(1);
            }
        }

        Commands::Build {
            print_executable,
            release,
            keep_checks,
            dev,
            output,
            cc,
            compiler,
            cflags,
            target,
            cc_override,
            reproducible,
            level,
            budget,
            bundle,
            backend,
            timing,
            timing_output,
        } => {
            if timing {
                fastc::timing::install("build");
            }
            let current_dir = std::env::current_dir().into_diagnostic()?;
            let mut ctx = fastc::BuildContext::new(&current_dir).map_err(build_report)?;
            ctx.set_reproducible(reproducible);
            ctx.set_keep_checks(keep_checks);
            ctx.set_level_override(level);
            ctx.set_budget_override(budget.into());
            ctx.set_bundle(bundle);

            ctx.fetch_dependencies().map_err(build_report)?;

            // N3: workspace builds iterate members in declaration
            // order, each member building under its own M1 project
            // cache. cc-linking against a workspace root isn't
            // wired yet (you'd typically link members individually
            // or roll your own driver), so --target / --cc-override
            // are rejected when the root is a workspace.
            if ctx.is_workspace_root() {
                if cc || target.is_some() || cc_override.is_some() {
                    return Err(miette::miette!(
                        "--cc / --target / --cc-override on a `[workspace]` root \
                        isn't supported in v1.0 — build individual members instead, \
                        or open an issue with your use case"
                    ));
                }
                let c_files = ctx
                    .compile_workspace(&output, release)
                    .map_err(build_report)?;
                eprintln!("Workspace build complete ({} members).", c_files.len());
                return Ok(());
            }

            if backend == CliBackend::Pancake {
                if target.is_some() || cc_override.is_some() || ctx.is_workspace_root() {
                    return Err(miette::miette!(
                        "--backend pancake builds a single project for the host: \
                         --target, --cc-override and workspaces are not supported yet"
                    ));
                }
                let pnk = ctx
                    .compile_pancake(&output, release)
                    .map_err(build_report)?;
                trim_caches(&ctx);
                if cc {
                    let cflags_vec: Vec<&str> = cflags
                        .as_deref()
                        .map(|s| s.split_whitespace().collect())
                        .unwrap_or_default();
                    let cc_cmd = compiler.unwrap_or_else(fastc::build::default_c_compiler);
                    ctx.link_pancake(&pnk, &cc_cmd, &cflags_vec)
                        .map_err(build_report)?;
                }
                return Ok(());
            }

            let c_file = ctx.compile(&output, release).map_err(build_report)?;
            trim_caches(&ctx);

            // Anything that uses --target / --cc-override implies cc.
            let needs_cc = cc || target.is_some() || cc_override.is_some();
            if needs_cc {
                let target_enum = parse_target_flag(target.as_deref())?;
                let cflags_vec: Vec<&str> = cflags
                    .as_deref()
                    .map(|s| s.split_whitespace().collect())
                    .unwrap_or_default();
                let plan = plan_cc_invocation(
                    compiler.as_deref(),
                    cc_override.as_deref(),
                    target_enum,
                    dev,
                    release,
                )?;
                let prefix_refs: Vec<&str> = plan.prefix_args.iter().map(|s| s.as_str()).collect();
                let output_ext = target_enum.map(|t| t.output_extension()).unwrap_or("");
                ctx.set_cc_target(target_enum);
                let executable = fastc::timing::time_pass("cc", || {
                    ctx.cc_compile(
                        &c_file,
                        &plan.command,
                        &prefix_refs,
                        &cflags_vec,
                        release,
                        output_ext,
                    )
                })
                .map_err(build_report)?;
                if print_executable {
                    println!("{}", serde_json::to_string(&executable).into_diagnostic()?);
                }
            }
            if timing {
                emit_timing(timing_output.as_deref())?;
            }
        }

        Commands::Run {
            level,
            release,
            dev,
            compiler,
            cflags,
            target,
            cc_override,
            budget,
            backend,
            args,
        } => {
            let target_enum = parse_target_flag(target.as_deref())?;
            if let Some(t) = target_enum {
                return Err(miette::miette!(
                    "`fastc run --target={}` is not supported: running a cross-compiled \
                    binary requires an emulator (qemu, wasmtime) we don't manage. \
                    Use `fastc build --target={}` to produce the binary, then run it \
                    yourself.",
                    t.triple(),
                    t.triple(),
                ));
            }
            let current_dir = std::env::current_dir().into_diagnostic()?;
            let mut ctx = fastc::BuildContext::new(&current_dir).map_err(build_report)?;
            ctx.set_level_override(level);
            ctx.set_budget_override(budget.into());

            ctx.fetch_dependencies().map_err(build_report)?;

            let output = PathBuf::from("build");
            if backend == CliBackend::Pancake {
                if cc_override.is_some() {
                    return Err(miette::miette!(
                        "--backend pancake does not support --cc-override yet"
                    ));
                }
                let pnk = ctx
                    .compile_pancake(&output, release)
                    .map_err(build_report)?;
                trim_caches(&ctx);
                let cflags_vec: Vec<&str> = cflags
                    .as_deref()
                    .map(|s| s.split_whitespace().collect())
                    .unwrap_or_default();
                let cc_cmd = compiler.unwrap_or_else(fastc::build::default_c_compiler);
                let executable = ctx
                    .link_pancake(&pnk, &cc_cmd, &cflags_vec)
                    .map_err(build_report)?;
                let code = ctx.run(&executable, &args).map_err(build_report)?;
                if code != 0 {
                    std::process::exit(code);
                }
                return Ok(());
            }
            let c_file = ctx.compile(&output, release).map_err(build_report)?;
            trim_caches(&ctx);

            let cflags_vec: Vec<&str> = cflags
                .as_deref()
                .map(|s| s.split_whitespace().collect())
                .unwrap_or_default();
            let plan = plan_cc_invocation(
                compiler.as_deref(),
                cc_override.as_deref(),
                None,
                dev,
                release,
            )?;
            let prefix_refs: Vec<&str> = plan.prefix_args.iter().map(|s| s.as_str()).collect();
            let executable = ctx
                .cc_compile(
                    &c_file,
                    &plan.command,
                    &prefix_refs,
                    &cflags_vec,
                    release,
                    "",
                )
                .map_err(build_report)?;

            let code = ctx.run(&executable, &args).map_err(build_report)?;
            if code != 0 {
                std::process::exit(code);
            }
        }

        Commands::Test {
            ignore_claims,
            exhaustive,
            input,
            filter,
            exact,
            list,
            level,
            timeout_ms,
            jobs,
            compiler,
            cflags,
            budget,
            output_format,
        } => {
            let json = matches!(output_format, CliCheckFormat::Json);
            let mut opts = fastc::testrun::TestOptions {
                ignore_claims,
                filters: filter,
                exhaustive,
                exact,
                list_only: list,
                level,
                budget: budget.into(),
                timeout: std::time::Duration::from_millis(timeout_ms),
                compiler,
                cflags: cflags
                    .as_deref()
                    .map(|s| s.split_whitespace().map(String::from).collect())
                    .unwrap_or_default(),
                ..Default::default()
            };
            if let Some(j) = jobs {
                opts.jobs = j as usize;
            }
            let outcome = fastc::testrun::resolve_input(input.as_deref())
                .and_then(|entry| fastc::testrun::run(&entry, &opts));
            match outcome {
                Ok(run) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&fastc::testrun::render_json(&run, list))
                                .into_diagnostic()?
                        );
                    } else {
                        print!("{}", fastc::testrun::render_text(&run, list));
                    }
                    let code = run.exit_code();
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                Err(e) => test_error_exit(e, json),
            }
        }

        Commands::Target { action } => match action {
            TargetAction::List => {
                println!("| Triple | Use case |");
                println!("|---|---|");
                for t in fastc::targets::Target::all() {
                    println!("| {} | {} |", t.triple(), t.description());
                }
                println!();
                println!(
                    "Backed by `zig cc` by default. Pass `--cc-override=<path>` to use a \
                    proprietary cross-toolchain instead."
                );
            }
            TargetAction::Check {
                triple,
                cc_override,
            } => {
                let Some(t) = fastc::targets::Target::from_triple(&triple) else {
                    return Err(miette::miette!(
                        "unknown target `{}`. Run `fastc target list` to see supported triples.",
                        triple
                    ));
                };
                match fastc::targets::resolve_target_compiler(Some(t), cc_override.as_deref()) {
                    Ok(c) => {
                        println!(
                            "OK: target `{}` available via `{}{}`.",
                            t.triple(),
                            c.command,
                            if c.extra_args.is_empty() {
                                String::new()
                            } else {
                                format!(" {}", c.extra_args.join(" "))
                            }
                        );
                    }
                    Err(e) => {
                        eprintln!("ERROR: {}", e);
                        std::process::exit(1);
                    }
                }
            }
        },

        Commands::Fetch => {
            let current_dir = std::env::current_dir().into_diagnostic()?;
            let mut ctx = fastc::BuildContext::new(&current_dir).map_err(build_report)?;

            ctx.fetch_dependencies().map_err(build_report)?;

            eprintln!("Dependencies fetched successfully.");
        }

        Commands::Lock { force } => {
            let current_dir = std::env::current_dir().into_diagnostic()?;
            let mut ctx = fastc::BuildContext::new(&current_dir).map_err(build_report)?;
            ctx.lock_dependencies(force).map_err(build_report)?;
        }

        Commands::Search {
            query,
            caps,
            index,
            offline: _,
            output_format,
        } => {
            package_index::Index::load(index.as_deref())?.search(
                &query,
                caps.as_deref(),
                matches!(output_format, CliCheckFormat::Json),
            )?;
        }
        Commands::Add {
            index,
            url,
            path,
            rev,
            name,
            yes,
        } => {
            let entry = if url.contains([':', '/', '\\']) {
                if index.is_some() {
                    miette::bail!("--index applies only to package names");
                }
                None
            } else {
                if path.is_some() || rev.is_some() {
                    miette::bail!("use a git URL to specify --path or --rev");
                }
                Some(package_index::Index::load(index.as_deref())?.resolve(&url)?)
            };
            run_add(
                &url,
                path.as_deref(),
                rev.as_deref(),
                name.as_deref(),
                yes,
                entry.as_ref(),
            )?;
        }

        Commands::Bench {
            budget,
            fail_on_regression,
            only,
            write_fixture,
            fixture_dir,
            edit,
            edit_n,
        } => {
            let current_dir = std::env::current_dir().into_diagnostic()?;
            if let Some(name) = write_fixture {
                use fastc::bench::fixture;
                let dir = fixture_dir.unwrap_or_else(|| fastc::bench::fixture_dir(&current_dir));
                let main = match edit.as_deref() {
                    None => fixture::write_project(&name, &dir),
                    Some(kind) => {
                        let main = dir.join(&name).join("src").join("main.fc");
                        match (kind, fixture::EditKind::parse(kind)) {
                            ("reset", _) => fixture::reset_edit(&name, &main),
                            (_, Some(k)) => fixture::write_edit(&name, &main, k, edit_n),
                            (other, None) => Err(format!(
                                "unknown --edit '{}' (body, contract, signature, newfn or reset)",
                                other
                            )),
                        }
                        .map(|()| main)
                    }
                }
                .map_err(|e| miette::miette!("{}", e))?;
                println!("{}", main.display());
                return Ok(());
            }
            let budget_path = match budget {
                Some(p) => p,
                None => fastc::bench::find_budget_toml(&current_dir).ok_or_else(|| {
                    miette::miette!(
                        "no compile-time-budget.toml found in {} or any parent",
                        current_dir.display()
                    )
                })?,
            };

            let project_root = budget_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| current_dir.clone());

            let mut config =
                fastc::bench::load_budget(&budget_path).map_err(|e| miette::miette!("{}", e))?;

            if let Some(only_name) = only {
                config.budgets.retain(|k, _| k == &only_name);
                if config.budgets.is_empty() {
                    return Err(miette::miette!("no benchmark matched --only={}", only_name));
                }
            }

            eprintln!(
                "Running {} benchmark(s) from {}",
                config.budgets.len(),
                budget_path.display()
            );

            let report = fastc::bench::run_all(&config, &project_root);

            // Markdown summary always to stderr.
            eprintln!("\n{}", report.to_markdown());

            // Always emit JSON to the configured path.
            if let Some(json_path) = &config.reporting.emit_json {
                let json_path = project_root.join(json_path);
                if let Some(parent) = json_path.parent() {
                    std::fs::create_dir_all(parent).into_diagnostic()?;
                }
                std::fs::write(&json_path, report.to_json()).into_diagnostic()?;
                eprintln!("JSON report: {}", json_path.display());
            }

            if let Some(md_path) = &config.reporting.emit_markdown {
                let md_path = project_root.join(md_path);
                if let Some(parent) = md_path.parent() {
                    std::fs::create_dir_all(parent).into_diagnostic()?;
                }
                std::fs::write(&md_path, report.to_markdown()).into_diagnostic()?;
                eprintln!("Markdown report: {}", md_path.display());
            }

            if fail_on_regression && report.overall_status == fastc::bench::BudgetStatus::Fail {
                std::process::exit(1);
            }
        }

        Commands::Prove {
            brittleness,
            input,
            level,
            function,
            no_suggest,
            budget,
            output_format,
            bundle,
            unresolved,
            timing,
            timing_output,
        } => {
            if timing {
                fastc::timing::install(
                    input
                        .as_deref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                );
            }
            let (report, policy) = run_prove_command(
                input.as_deref(),
                fastc::prove::ProveRequest {
                    smt: true,
                    budget: budget.into(),
                    function,
                    unresolved_only: unresolved,
                    hide_entry_checks: false,
                    level,
                    cache_root: None,
                },
                output_format,
                ProveMode::Prove {
                    brittleness,
                    bundle,
                    suggest: !no_suggest,
                },
            )?;
            if timing {
                emit_timing(timing_output.as_deref())?;
            }
            let unproven = fastc::verify::unproven(&report, &policy);
            let residual = fastc::verify::blocking_residual(&report, policy.level, &policy);
            if !matches!(output_format, CliCheckFormat::Json) {
                for r in &residual {
                    eprintln!("error: not proven at V3: {}", r.describe());
                }
            }
            if !unproven.is_empty() && !matches!(output_format, CliCheckFormat::Json) {
                eprintln!("error: {} obligation(s) not proven at V3:", unproven.len());
                for ob in &unproven {
                    // Already listed with source locations in the proof report.
                    if ob.kind.is_safety_check() || ob.kind.is_invariant() {
                        continue;
                    }
                    eprintln!("  {}", fastc::verify::describe(ob));
                    eprintln!(
                        "    help: {}",
                        fastc::verify::suggestion(
                            ob,
                            true,
                            fastc::verify::is_spec_bound(&report, ob)
                        )
                    );
                }
            }
            // #182: with `[lints] misleading_contracts = "deny"`, a
            // misleading contract fails `fastc prove` as it fails a build.
            let deny_lints = !report.lints.is_empty()
                && fastc::prove::resolve_input(input.as_deref())
                    .is_some_and(|p| fastc::prove::lints_deny_for(&p.display().to_string()));
            if deny_lints && !matches!(output_format, CliCheckFormat::Json) {
                eprintln!(
                    "error: {} misleading-contract lint(s), and fastc.toml sets [lints] \
                     misleading_contracts = \"deny\"",
                    report.lints.len()
                );
            }
            // #179, #180: an unproven @panics(never) or a failing
            // @example fails `fastc prove` as it fails a build, at any level.
            let panics = fastc::verify::failing_panics(&report);
            let examples = fastc::verify::failing_examples(&report, policy.allow_unknown);
            if !matches!(output_format, CliCheckFormat::Json) {
                if !panics.is_empty() {
                    eprintln!(
                        "error: {} @panics(never) function(s) not proven trap-free",
                        panics.len()
                    );
                }
                if !examples.is_empty() {
                    eprintln!(
                        "error: {} @example(s) not entailed by their contract",
                        examples.len()
                    );
                }
            }
            if report.disproved_count() > 0
                || !unproven.is_empty()
                || !residual.is_empty()
                || deny_lints
                || !panics.is_empty()
                || !examples.is_empty()
            {
                std::process::exit(1);
            }
        }

        Commands::Obligations {
            input,
            unresolved,
            hide_entry_checks,
            function,
            no_smt,
            budget,
            stats,
            output_format,
        } => {
            run_prove_command(
                input.as_deref(),
                fastc::prove::ProveRequest {
                    smt: !no_smt,
                    budget: budget.into(),
                    function,
                    unresolved_only: unresolved,
                    hide_entry_checks,
                    ..Default::default()
                },
                output_format,
                if stats {
                    ProveMode::Stats
                } else {
                    ProveMode::List
                },
            )?;
        }

        Commands::Mutate {
            input,
            function,
            max,
            jobs,
            budget,
            level,
            json,
            fail_on_survivors,
        } => {
            let Some(path) = fastc::prove::resolve_input(input.as_deref()) else {
                return Err(miette::miette!(
                    "no input file, and no fastc.toml with src/main.fc or src/lib.fc here"
                ));
            };
            if !fastc::discharge::SmtBackend::detect().is_available() {
                eprintln!(
                    "warning: z3 not found on PATH; only the syntactic tier runs, so few \
                     @ensures are proven and few functions can be mutated"
                );
            }
            let source = std::fs::read_to_string(&path).into_diagnostic()?;
            let filename = path.display().to_string();
            let mut req = fastc::mutate::MutateRequest {
                function,
                max,
                budget: budget.into(),
                level,
                cache_root: fastc::prove::cache_root_for(&path),
                // No input: the whole project, module files included.
                modules: input.is_none(),
                ..Default::default()
            };
            if let Some(j) = jobs {
                req.jobs = j.max(1);
            }
            let report = match fastc::mutate::mutate_source(&source, &filename, &req) {
                Ok(r) => r,
                Err(e) if json => json_error_exit(&e, &filename),
                Err(e) => return Err(e.with_file_name(&filename).into()),
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report.to_json()).unwrap_or_default()
                );
            } else {
                print!("{}", report.render_text());
            }
            if fail_on_survivors && report.survivors() > 0 {
                std::process::exit(1);
            }
        }

        Commands::Review {
            input,
            since,
            json,
            markdown: _,
            no_smt,
            level,
            budget,
        } => {
            let Some(path) = fastc::prove::resolve_input(input.as_deref()) else {
                return Err(miette::miette!(
                    "no input file, and no fastc.toml with src/main.fc or src/lib.fc here"
                ));
            };
            let source = std::fs::read_to_string(&path).into_diagnostic()?;
            let filename = path.display().to_string();
            let old = match &since {
                Some(r) => {
                    Some(fastc::review::source_at(&path, r).map_err(|e| miette::miette!("{}", e))?)
                }
                None => None,
            };
            let base = since.as_deref().map(|r| fastc::review::Base {
                reference: r,
                source: old.as_ref().and_then(|o| o.as_deref()),
            });
            let req = fastc::prove::ProveRequest {
                smt: !no_smt,
                level,
                budget: budget.into(),
                cache_root: fastc::prove::cache_root_for(&path),
                ..Default::default()
            };
            let manifest = match fastc::review::review_source(&source, &filename, &req, base) {
                Ok(m) => m,
                Err(e) if json => json_error_exit(&e, &filename),
                Err(e) => return Err(e.with_file_name(&filename).into()),
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&manifest.to_json()).unwrap_or_default()
                );
            } else {
                print!("{}", manifest.to_markdown());
            }
        }

        Commands::Explain { input } => {
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            let filename = input.display().to_string();
            let file = fastc::parse_with_modules(&source, &filename)
                .map_err(|e| e.with_file_name(&filename))?;
            print_explain_json(&file);
        }

        Commands::Migrate {
            input,
            write,
            trials,
            budget,
            output_format,
        } => {
            let path = fastc::prove::resolve_input(input.as_deref()).ok_or_else(|| {
                miette::miette!("supply a source file or run inside a fastC project")
            })?;
            // Refuse a broken project policy before proposing any edits.
            let absolute = std::path::absolute(&path).into_diagnostic()?;
            if let Some(manifest) = absolute.parent().and_then(fastc::deps::Manifest::find) {
                fastc::deps::Manifest::load(&manifest)
                    .map_err(|e| miette::miette!("{}: {e}", manifest.display()))?;
            }
            let outcome = edit_v3_file(&path, write, trials, budget.into(), output_format)?;
            let current = if write {
                &outcome.after
            } else {
                &outcome.before
            };
            if matches!(output_format, CliCheckFormat::Json) {
                let mut report = fix_v3_report(&path.display().to_string(), &outcome, write);
                report["passes"] = current["passes"].clone();
                report["before"] = outcome.before.clone();
                report["after"] = outcome.after.clone();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).into_diagnostic()?
                );
            } else {
                println!(
                    "{}: V3 on disk: {}; with proposed clauses: {}",
                    path.display(),
                    current["passes"],
                    outcome.after["passes"]
                );
                for item in &outcome.applied {
                    println!(
                        "{} line {}: {}",
                        if write { "Added at" } else { "Proposed at" },
                        item.line,
                        item.text().trim_end()
                    );
                }
                for (key, value) in current.as_object().into_iter().flatten() {
                    if key == "blocking" || key.ends_with("_blocking") {
                        for row in value.as_array().into_iter().flatten() {
                            println!("{key}: {row}");
                        }
                    }
                }
                if current["allow_unknown"] == true || current["allow_runtime_checks"] == true {
                    println!(
                        "Project allowances: allow_unknown={}, allow_runtime_checks={}",
                        current["allow_unknown"], current["allow_runtime_checks"]
                    );
                }
            }
            if current["passes"] != true {
                std::process::exit(1);
            }
        }
        Commands::Fix {
            input,
            v3: true,
            write,
            trials,
            budget,
            output_format,
            ..
        } => {
            let inputs = source_inputs(input.into_iter().collect())?;
            let budget = budget.into();
            let mut reports = Vec::new();
            for input in &inputs {
                if let Some(report) = run_fix_v3(input, write, trials, budget, output_format)? {
                    reports.push(report);
                }
            }
            if !reports.is_empty() {
                let report = if reports.len() == 1 {
                    reports.remove(0)
                } else {
                    serde_json::Value::Array(reports)
                };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).into_diagnostic()?
                );
            }
        }

        Commands::Fix {
            input: Some(input),
            dry_run,
            unwrap_checked: true,
            output_format,
            ..
        } => {
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            let filename = input.display().to_string();
            let json = matches!(output_format, CliCheckFormat::Json);
            let (migrated, edits) = match fastc::fixit::migrate_unwrap_checked(&source, &filename) {
                Ok(result) => result,
                Err(e) if json => json_error_exit(&e, &filename),
                Err(e) => return Err(e.with_file_name(&filename).into()),
            };
            let written = !dry_run && migrated != source;
            if written {
                std::fs::write(&input, &migrated).into_diagnostic()?;
            }
            if json {
                let edits: Vec<_> = edits
                    .iter()
                    .map(|e| {
                        serde_json::json!({
                            "start": e.span.start, "end": e.span.end, "replacement": e.replacement,
                            "reason": e.label,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::json!({
                        "status": "ok", "file": filename, "rule_id": "M_UNWRAP_CHECKED",
                        "written": written, "edits": edits,
                    })
                );
            } else if migrated == source {
                eprintln!("{filename}: already up-to-date.");
            } else if dry_run {
                println!("--- {filename}");
                println!("+++ {filename} (after fastc fix --unwrap-checked)");
                for (i, (before, after)) in source.lines().zip(migrated.lines()).enumerate() {
                    if before != after {
                        println!("- {}: {before}", i + 1);
                        println!("+ {}: {after}", i + 1);
                    }
                }
            } else {
                eprintln!("{filename}: migrated unwrap_checked bindings.");
            }
        }
        Commands::Fix { input, dry_run, .. } => {
            for input in source_inputs(input.into_iter().collect())? {
                fix_file(input, dry_run)?;
            }
        }

        Commands::Context {
            input,
            format,
            module,
        } => {
            // A directory means "this project": use its entry file.
            let input = if input.is_dir() {
                ["src/main.fc", "src/lib.fc"]
                    .iter()
                    .map(|f| input.join(f))
                    .find(|p| p.exists())
                    .ok_or_else(|| {
                        miette::miette!("{} has no src/main.fc or src/lib.fc", input.display())
                    })?
            } else {
                input
            };
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            let filename = input.display().to_string();
            let file = fastc::parse_with_modules(&source, &filename)
                .map_err(|e| e.with_file_name(&filename))?;
            match format {
                ContextFormat::Markdown => print_context_markdown(&file, module.as_deref()),
                ContextFormat::Json => print_context_json(&file, module.as_deref()),
            }
        }

        Commands::Diff {
            old,
            new,
            format,
            include_bodies: _,
            deny_weakening,
        } => {
            let old_src = std::fs::read_to_string(&old).into_diagnostic()?;
            let new_src = std::fs::read_to_string(&new).into_diagnostic()?;
            let old_name = old.display().to_string();
            let new_name = new.display().to_string();
            let (old_file, old_types) =
                diff_input(&old_src, &old_name).map_err(|e| e.with_file_name(&old_name))?;
            let (new_file, new_types) =
                diff_input(&new_src, &new_name).map_err(|e| e.with_file_name(&new_name))?;
            let diff = semantic_diff(&old_file, old_types.as_ref(), &new_file, new_types.as_ref());
            match format {
                DiffFormat::Markdown => println!("{}", diff_to_markdown(&diff).trim_end()),
                DiffFormat::Json => println!("{}", diff_to_json(&diff)),
            }
            if deny_weakening && diff.weakens() > 0 {
                eprintln!(
                    "error: {} contract clause(s) weakened or verification level(s) lowered \
                     (--deny-weakening)",
                    diff.weakens()
                );
                std::process::exit(1);
            }
        }

        Commands::Doc { query, json } => {
            let lib = fastc::stdlib_doc::stdlib();
            match lib.find(query.as_deref()) {
                Ok(found) if json => println!(
                    "{}",
                    serde_json::to_string_pretty(&fastc::stdlib_doc::to_json(&found))
                        .unwrap_or_default()
                ),
                Ok(found) => print!("{}", fastc::stdlib_doc::to_markdown(&found)),
                Err(e) => return Err(miette::miette!("{}", e)),
            }
        }

        Commands::Why { function, from } => {
            let record =
                fastc::provenance::why(&from, &function).map_err(|e| miette::miette!("{}", e))?;
            println!("{record}");
        }
        Commands::Cache { action } => run_cache(action)?,
        Commands::Daemon { stop } => {
            #[cfg(unix)]
            {
                let cwd = std::env::current_dir().into_diagnostic()?;
                let root = cwd
                    .ancestors()
                    .find(|d| d.join("fastc.toml").is_file())
                    .map(std::path::Path::to_path_buf)
                    .ok_or_else(|| miette::miette!("not in a fastC project (no fastc.toml)"))?;
                if stop {
                    if !fastc::daemon::stop(&root) {
                        return Err(miette::miette!("no daemon is serving {}", root.display()));
                    }
                    eprintln!("fastc daemon: stopped");
                } else {
                    fastc::daemon::serve(&root, &run_for_daemon).into_diagnostic()?;
                }
            }
            #[cfg(not(unix))]
            {
                let _ = stop;
                return Err(miette::miette!("`fastc daemon` needs a Unix system"));
            }
        }

        Commands::Sbom {
            format,
            output,
            require_pinned,
        } => {
            let cwd = std::env::current_dir().into_diagnostic()?;
            let manifest = fastc::deps::Manifest::find(&cwd).ok_or_else(|| {
                miette::miette!("no fastc.toml found in the current directory or its parents")
            })?;
            let root = manifest.parent().unwrap_or(&cwd);
            let bom = fastc::sbom::collect(root).map_err(|e| miette::miette!("{}", e))?;
            let unpinned = bom.unpinned();
            if !unpinned.is_empty() {
                let msg = format!(
                    "dependencies without a recorded sha256: {} (run `fastc lock`)",
                    unpinned.join(", ")
                );
                if require_pinned {
                    return Err(miette::miette!("{}", msg));
                }
                eprintln!("warning: {}", msg);
            }
            let text = match format {
                SbomFormat::Cyclonedx => bom.cyclonedx(),
                SbomFormat::Spdx => bom.spdx(),
            };
            write_or_print(output.as_deref(), &text)?;
        }

        Commands::Caps {
            input,
            output_format,
            output,
            baseline,
            per_function,
        } => run_caps(input, output_format, output, baseline, per_function)?,
        Commands::Stack {
            input,
            output_format,
        } => {
            let source = std::fs::read_to_string(&input).into_diagnostic()?;
            let filename = input.display().to_string();
            let report = fastc::stack_report(&source, &filename)
                .map_err(|e| miette::Report::new(e.with_file_name(&filename)))?;
            match output_format {
                CliCheckFormat::Json => println!(
                    "{}",
                    serde_json::to_string_pretty(&report).into_diagnostic()?
                ),
                CliCheckFormat::Text => {
                    for (name, row) in report {
                        match row.bytes {
                            Some(bytes) => println!("{name}: <= {bytes} bytes"),
                            None => {
                                println!("{name}: unknown ({})", row.reason.unwrap_or_default())
                            }
                        }
                    }
                }
            }
        }
        Commands::Assumptions {
            input,
            level,
            budget,
            output_format,
            output,
            baseline,
        } => run_assumptions(input, level, budget.into(), output_format, output, baseline)?,
        Commands::Recheck {
            dir,
            solver,
            timeout_ms,
            output_format,
        } => run_recheck(&dir, solver, timeout_ms, output_format)?,

        Commands::Mcp {} => {
            run_mcp_server();
        }

        Commands::Spec { action } => run_spec(action)?,
    }

    Ok(())
}

/// One side of `fastc diff`: a source file with its types (when it
/// typechecks), or a spec file (`.fcs`) with its specs as functions.
fn diff_input(
    source: &str,
    filename: &str,
) -> std::result::Result<
    (fastc::ast::File, Option<fastc::typecheck::TypeTable>),
    fastc::diag::CompileError,
> {
    if fastc::fmt::is_spec_path(filename) {
        return fastc::specgate::diff_input(source, filename);
    }
    let file = fastc::parse(source, filename)?;
    Ok((file, fastc::type_table(source, filename).ok()))
}

/// The project root (the directory of the nearest fastc.toml).
fn spec_project_root() -> Result<std::path::PathBuf> {
    fastc::deps::Manifest::find(std::path::Path::new("."))
        .and_then(|m| m.parent().map(std::path::Path::to_path_buf))
        .map(|p| {
            if p.as_os_str().is_empty() {
                std::path::PathBuf::from(".")
            } else {
                p
            }
        })
        .ok_or_else(|| {
            miette::miette!("no fastc.toml here or above: spec files belong to a project")
        })
}

/// The project's entry file (`src/main.fc`, else `src/lib.fc`), which a
/// diagnostic without a file of its own belongs to.
fn spec_entry_name(root: &std::path::Path) -> String {
    let main = root.join("src/main.fc");
    if main.exists() {
        main.display().to_string()
    } else {
        root.join("src/lib.fc").display().to_string()
    }
}

/// The `[specs]` table of the project at `root` (defaults if it fails to
/// load; `fastc build` reports a broken manifest).
fn spec_config(root: &std::path::Path) -> fastc::specgate::SpecsConfig {
    fastc::deps::Manifest::load(&root.join("fastc.toml"))
        .map(|m| m.specs)
        .unwrap_or_default()
}

fn run_spec(action: SpecAction) -> Result<()> {
    let root = spec_project_root()?;
    match action {
        SpecAction::Check {
            json,
            level,
            no_smt,
            since,
            run_examples,
            budget,
        } => {
            let mut cfg = spec_config(&root);
            // #209: with --since, the approvers are the ones the ref
            // lists, so a change cannot add its own key or drop the list.
            let mut signed_at_base = false;
            let mut approvers_changed: Option<String> = None;
            if let Some(r) = &since {
                let base = fastc::specgate::approvers_at(&root, r)
                    .map_err(|e| miette::miette!("{}", e))?;
                if !base.is_empty() {
                    signed_at_base = true;
                    if base != cfg.approvers {
                        approvers_changed = Some(format!(
                            "`[specs] approvers` in fastc.toml changed since `{}`; approvals \
                             are checked against the list at `{}`, and the change needs a \
                             sign-off outside the agent's reach",
                            r, r
                        ));
                    }
                    cfg.approvers = base;
                }
            }
            // #214: any change to the gate's settings since the ref needs
            // the sign-off, whatever specs.lock says.
            let policy_changed: Option<String> = match &since {
                Some(r) => {
                    let changes = fastc::specgate::policy_changes_since(&root, r)
                        .map_err(|e| miette::miette!("{}", e))?;
                    (!changes.is_empty()).then(|| {
                        format!(
                            "the spec gate's settings in fastc.toml changed since `{}` ({}); \
                             the change needs a sign-off outside the agent's reach",
                            r,
                            changes
                                .iter()
                                .map(|c| if c.relaxed {
                                    format!("{} (relaxed)", c.line)
                                } else {
                                    c.line.clone()
                                })
                                .collect::<Vec<_>>()
                                .join("; ")
                        )
                    })
                }
                None => None,
            };
            let req = fastc::prove::ProveRequest {
                smt: !no_smt,
                level,
                budget: budget.into(),
                cache_root: Some(root.clone()),
                ..Default::default()
            };
            let check = match fastc::specgate::check_project(&root, &req, cfg) {
                Ok(c) => c,
                Err(e) if json => json_error_exit(&e, &spec_entry_name(&root)),
                Err(e) => {
                    return Err(miette::miette!("{}", fastc::specgate::render_error(&e)));
                }
            };
            let changes = match &since {
                Some(r) => {
                    let specs = fastc::specfile::SpecSet::load_detached(&root)
                        .map_err(|e| miette::miette!("{}", fastc::specgate::render_error(&e)))?;
                    fastc::specgate::lock_changes_since(&root, r, Some(&specs), !no_smt)
                        .map_err(|e| miette::miette!("{}", e))?
                }
                None => Vec::new(),
            };
            let approvals: Vec<String> = changes.iter().map(|c| c.line.clone()).collect();
            let needs_signoff: Vec<String> = changes
                .iter()
                .filter(|c| c.needs_signoff(signed_at_base))
                .map(|c| c.line.clone())
                .collect();
            let since_fails = !needs_signoff.is_empty()
                || approvers_changed.is_some()
                || policy_changed.is_some();
            // #180: run every example against the implementations.
            let runs = if run_examples {
                Some(run_project_examples(&root, &req)?)
            } else {
                None
            };
            let runs_fail = runs
                .as_ref()
                .is_some_and(|r| r.iter().any(|o| o.outcome != "pass"));
            let drafts = fastc::specfile::drafts(&root);
            if json {
                let mut v = check.to_json();
                if !drafts.is_empty() {
                    v["drafts"] = serde_json::json!(drafts);
                }
                if since.is_some() {
                    v["since"] = serde_json::json!(since);
                    v["approved_in_change"] = serde_json::json!(approvals);
                    v["needs_signoff"] = serde_json::json!(needs_signoff);
                    v["approvers_changed"] = serde_json::json!(approvers_changed);
                    v["policy_changed"] = serde_json::json!(policy_changed);
                    if since_fails {
                        v["passes"] = serde_json::json!(false);
                    }
                }
                if let Some(r) = &runs {
                    v["example_runs"] = r.iter().map(|o| o.to_json()).collect();
                    if runs_fail {
                        v["passes"] = serde_json::json!(false);
                    }
                }
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                print!("{}", check.to_markdown());
                if !drafts.is_empty() {
                    println!("\n## Drafts (syntax only, excluded from builds and approvals)\n");
                    for draft in drafts {
                        let detail = match draft.error {
                            Some(e) => format!("draft error: {e}"),
                            None => format!("{} function(s)", draft.functions.len()),
                        };
                        println!("- {:?}: {}", draft.path, detail);
                    }
                }
                if let Some(r) = &since {
                    println!("\n## Approvals since `{}`\n", r);
                    if let Some(why) = &approvers_changed {
                        println!("- **approvers changed**: {}\n", why);
                    }
                    if let Some(why) = &policy_changed {
                        println!("- **gate settings changed**: {}\n", why);
                    }
                    if approvals.is_empty() {
                        println!("specs.lock is unchanged.");
                    } else {
                        for c in &changes {
                            let note = if !c.needs_signoff(signed_at_base) {
                                " (signed by a listed approver)"
                            } else if signed_at_base && c.policy {
                                " (the gate's settings: needs a sign-off as well as a signature)"
                            } else if signed_at_base && c.removed {
                                " (a removal cannot be signed: needs a sign-off)"
                            } else if signed_at_base {
                                " (a weakening: needs a sign-off as well as a signature)"
                            } else {
                                ""
                            };
                            println!("- {}{}", c.line, note);
                        }
                        if !needs_signoff.is_empty() {
                            println!(
                                "\nThis change approves spec changes. It needs a human sign-off \
                                 outside the agent's reach (for example the `spec-approved` label \
                                 in CI)."
                            );
                        }
                    }
                }
                if let Some(r) = &runs {
                    println!("\n## Examples run against the implementations\n");
                    if r.is_empty() {
                        println!("No runnable examples.\n");
                    }
                    for o in r {
                        println!(
                            "- `{}` `{}`: **{}**{}",
                            fastc::prove::display_name(&o.function),
                            o.text,
                            o.outcome,
                            o.got
                                .as_ref()
                                .map(|g| format!(" (returned {})", g))
                                .unwrap_or_default()
                        );
                    }
                }
            }
            if !check.passes() || since_fails || runs_fail {
                std::process::exit(1);
            }
        }
        SpecAction::List { json } => {
            let specs = fastc::specfile::SpecSet::load_detached(&root)
                .map_err(|e| miette::miette!("{}", fastc::specgate::render_error(&e)))?;
            let bindings = ["src/main.fc", "src/lib.fc"]
                .iter()
                .map(|rel| root.join(rel))
                .find(|p| p.exists())
                .map(|entry| {
                    let filename = entry.display().to_string();
                    std::fs::read_to_string(&entry)
                        .ok()
                        .and_then(|src| fastc::spec_bindings(&src, &filename).ok())
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            let list = fastc::specfile::list(&specs, &bindings);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list.to_json()).unwrap_or_default()
                );
            } else {
                print!("{}", list.to_markdown());
            }
        }
        SpecAction::Approve {
            items,
            yes,
            key,
            identity,
        } => {
            // Approval is a human step. Without a terminal (and without
            // `--yes`, for a script a person runs) refuse before anything
            // else, so the refusal names no flag that would get a
            // non-interactive caller further.
            use std::io::IsTerminal;
            let interactive = std::io::stdin().is_terminal();
            if !yes && !interactive {
                return Err(miette::miette!(
                    help = SPEC_APPROVE_HUMAN_HELP,
                    "spec approval is a human step: run it in a terminal (refusing to \
                     approve spec changes without one; nothing was approved)"
                ));
            }
            let specs = fastc::specfile::SpecSet::load_detached(&root)
                .map_err(|e| miette::miette!("{}", fastc::specgate::render_error(&e)))?;
            let lock = fastc::specgate::Lock::read(&root).map_err(|e| miette::miette!("{}", e))?;
            let cfg = spec_config(&root);
            let approvers = cfg.approvers().map_err(|e| miette::miette!("{}", e))?;
            // #214: the gate policy is approved like an item.
            let report = fastc::specgate::gate_report(&root, lock.as_ref(), &specs, true, &cfg)
                .map_err(|e| miette::miette!("{}", e))?;
            // #209: who signs. Required when the project lists approvers.
            let key = key.or_else(|| {
                (!approvers.is_empty())
                    .then(|| fastc::approvals::git_signing_key(&root))
                    .flatten()
            });
            let signer = match key {
                Some(key) => {
                    let who = identity
                        .or_else(|| fastc::approvals::git_config(&root, "user.email"))
                        .ok_or_else(|| {
                            miette::miette!(
                                "no identity to sign as: pass --as IDENTITY (as listed in \
                                 `[specs] approvers`) or set git's user.email"
                            )
                        })?;
                    Some((key, who))
                }
                // A person at a terminal is told how to sign; a script is
                // not (it was written by a person who read the docs).
                None if !approvers.is_empty() && interactive => {
                    return Err(miette::miette!(
                        help = "pass --key with your SSH key (and --as with the identity \
                                `[specs] approvers` lists for it), or configure git's SSH \
                                signing key (gpg.format = ssh, user.signingkey)",
                        "this project requires signed spec approvals (`[specs] approvers` in \
                         fastc.toml); nothing was approved"
                    ));
                }
                None if !approvers.is_empty() => {
                    return Err(miette::miette!(
                        help = SPEC_APPROVE_HUMAN_HELP,
                        "this project requires spec approvals signed by a listed approver \
                         (`[specs] approvers` in fastc.toml); nothing was approved"
                    ));
                }
                None => None,
            };
            let selected = |name: &str| items.is_empty() || items.iter().any(|n| n == name);
            let pending: Vec<&fastc::specgate::GateItem> =
                report.unapproved().filter(|i| selected(&i.name)).collect();
            let tampered: Vec<&String> = report.tampered.iter().filter(|t| selected(t)).collect();
            for name in &items {
                if !report.items.iter().any(|i| &i.name == name)
                    && !report.tampered.contains(name)
                    && name != fastc::specgate::POLICY
                {
                    return Err(miette::miette!("no spec item `{}`", name));
                }
            }
            if pending.is_empty() && tampered.is_empty() {
                println!("Nothing to approve: every spec item is approved in specs.lock.");
                return Ok(());
            }
            print!("{}", report.to_markdown(&cfg));
            if !yes {
                eprint!(
                    "\nApprove {} spec change(s) as this project's specification? \
                     Type `approve` to confirm: ",
                    pending.len() + tampered.len()
                );
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer).into_diagnostic()?;
                if answer.trim() != "approve" {
                    return Err(miette::miette!("not approved; specs.lock is unchanged"));
                }
            }
            let mut new_lock = lock
                .unwrap_or_default()
                .approve(&specs, &report, &items)
                .map_err(|e| miette::miette!("{}", e))?;
            let mut rejected: Vec<String> = Vec::new();
            if let Some((key, who)) = &signer {
                let mut names: Vec<&str> = pending.iter().map(|i| i.name.as_str()).collect();
                if tampered
                    .iter()
                    .any(|t| t.as_str() == fastc::specgate::POLICY)
                {
                    names.push(fastc::specgate::POLICY);
                }
                let lock_ref = &mut new_lock;
                for e in lock_ref
                    .entries
                    .iter_mut()
                    .chain(lock_ref.policy.iter_mut())
                    .filter(|e| names.contains(&e.name.as_str()))
                {
                    e.sign(key, who).map_err(|e| miette::miette!("{}", e))?;
                    if !approvers.is_empty() {
                        let a = e.attestation(&approvers);
                        if !a.is_valid() {
                            rejected.push(format!("`{}`: {}", e.name, a.explanation()));
                        }
                    }
                }
            }
            new_lock
                .write(&root)
                .map_err(|e| miette::miette!("{}", e))?;
            // #214: the gate's settings are counted apart from spec items.
            let is_policy = |n: &str| n == fastc::specgate::POLICY;
            let with_policy =
                pending.iter().any(|i| is_policy(&i.name)) || tampered.iter().any(|t| is_policy(t));
            let what = format!(
                "{} spec item(s){}",
                pending.iter().filter(|i| !is_policy(&i.name)).count()
                    + tampered.iter().filter(|t| !is_policy(t)).count(),
                if with_policy {
                    " and the gate settings (fastc.toml)"
                } else {
                    ""
                }
            );
            match &signer {
                Some((key, who)) => println!(
                    "Approved {} as {} (signed with {}); wrote specs.lock. \
                     Commit it with the spec change.",
                    what,
                    who,
                    key.display()
                ),
                None => println!(
                    "Approved {}; wrote specs.lock. Commit it with the spec change.",
                    what
                ),
            }
            if !rejected.is_empty() {
                eprintln!(
                    "warning: these approvals are not by a listed approver, so `fastc spec \
                     check` and `fastc build` reject them:\n  {}",
                    rejected.join("\n  ")
                );
            }
        }
    }
    Ok(())
}

/// Turn a `BuildError` into a report. Compile errors keep their
/// source snippet, labels and hints instead of collapsing to a
/// one-line message.
/// `fastc fmt` with several files: format each in place, or with
/// `--check` name every unformatted file and exit 1.
fn fmt_many(inputs: &[PathBuf], check: bool, compact: bool, single_only: bool) -> Result<()> {
    if single_only {
        return Err(miette::miette!(
            "--output and --output-format json take a single input file"
        ));
    }
    let mut unformatted = Vec::new();
    let mut failed = false;
    for input in inputs {
        let filename = input.display().to_string();
        let source = match std::fs::read_to_string(input) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {}: {}", filename, e);
                failed = true;
                continue;
            }
        };
        match fastc::fmt::format_path_with(&source, &filename, compact) {
            Ok(f) if f == source => {}
            Ok(_) if check => unformatted.push(filename.clone()),
            Ok(f) => {
                if let Err(e) = std::fs::write(input, &f) {
                    eprintln!("error: writing {}: {}", filename, e);
                    failed = true;
                } else {
                    eprintln!("Formatted {}.", filename);
                }
            }
            Err(e) => {
                let report: miette::Report = e.with_file_name(&filename).into();
                eprintln!("{:?}", report);
                failed = true;
            }
        }
    }
    if !unformatted.is_empty() {
        eprintln!("{} file(s) not formatted:", unformatted.len());
        for f in &unformatted {
            eprintln!("  {}", f);
        }
        eprintln!(
            "Run `fastc fmt {}{}` to format.",
            if compact { "--compact " } else { "" },
            unformatted.join(" ")
        );
    } else if check && !failed {
        eprintln!("All {} files are formatted.", inputs.len());
    }
    if failed || !unformatted.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}

/// Trim the caches to their configured caps after a build (#91).
fn trim_caches(ctx: &fastc::BuildContext) {
    for note in fastc::cache_admin::auto_trim(ctx.root(), ctx.cache_max_size()) {
        eprintln!("{}", note);
    }
}

fn write_or_print(output: Option<&std::path::Path>, text: &str) -> Result<()> {
    match output {
        Some(p) => std::fs::write(p, text).into_diagnostic(),
        None => {
            print!("{}", text);
            Ok(())
        }
    }
}

fn verify_json(report: &fastc::verify_all::Report) -> serde_json::Value {
    let mut value = fastc::verify_all::render_json(report);
    if !report.ok {
        value["hint"] = fastc::guide::hint_for(&fastc::verify_all::render_text(report)).into();
    }
    value
}

/// The help of every `fastc spec approve` refusal a non-interactive
/// caller sees: it names no flag, since approving is a person's decision.
const SPEC_APPROVE_HUMAN_HELP: &str = "approving a spec change is a human decision: a person \
     reviews `fastc spec check` and runs `fastc spec approve` in a terminal. Coding agents \
     must never run it: if a spec needs to change, stop and report which clause and why";

fn source_inputs(mut inputs: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !inputs.is_empty() {
        return Ok(inputs);
    }
    let root = current_project_root().ok_or_else(|| {
        miette::miette!("no fastc.toml here or in a parent directory, specify an input file")
    })?;
    // In-place edits must stay within src, even with symlinks.
    let mut dirs = vec![root.join("src")];
    while let Some(dir) = dirs.pop() {
        if dir.is_symlink() {
            continue;
        }
        for entry in std::fs::read_dir(&dir).into_diagnostic()? {
            let entry = entry.into_diagnostic()?;
            let ty = entry.file_type().into_diagnostic()?;
            let path = entry.path();
            if ty.is_dir() {
                dirs.push(path);
            } else if ty.is_file() && path.extension().is_some_and(|ext| ext == "fc") {
                inputs.push(path);
            }
        }
    }
    if inputs.is_empty() {
        return Err(miette::miette!(
            "no .fc files under {}",
            root.join("src").display()
        ));
    }
    inputs.sort();
    Ok(inputs)
}

fn fix_file(input: PathBuf, dry_run: bool) -> Result<()> {
    let source = std::fs::read_to_string(&input).into_diagnostic()?;
    let filename = input.display().to_string();

    // C-phase: the structured fixits the check pipeline
    // registers (mechanical fixes such as missing semicolons,
    // wrap-in-unsafe, parenthesization), applied to a fixpoint.
    // After that we still run fmt for the universal fix.
    let (fixed_source, fixits) = fastc::fixit::collect(&source, &filename);

    // Then run fmt for the universal formatting fix.
    let formatted = match fastc::fmt::format(&fixed_source, &filename) {
        Ok(out) => out,
        // fmt may fail on still-broken source even after
        // fixit application. Fall back to the structured-fix
        // output without formatting.
        Err(_) => fixed_source.clone(),
    };

    if formatted == source {
        eprintln!("{}: already up-to-date.", input.display());
        return Ok(());
    }
    if dry_run {
        println!("--- {}", input.display());
        println!("+++ {} (after fastc fix)", input.display());
        if !fixits.is_empty() {
            println!("# structured fixits applied ({}):", fixits.len());
            for f in &fixits {
                println!("#   - {} (at {}..{})", f.label, f.span.start, f.span.end);
            }
        }
        for (i, (old_line, new_line)) in source.lines().zip(formatted.lines()).enumerate() {
            if old_line != new_line {
                println!("- {}: {}", i + 1, old_line);
                println!("+ {}: {}", i + 1, new_line);
            }
        }
        return Ok(());
    }
    std::fs::write(&input, &formatted).into_diagnostic()?;
    if fixits.is_empty() {
        eprintln!("{}: applied formatting fixes.", input.display());
    } else {
        eprintln!(
            "{}: applied {} structured fixit(s) + formatting.",
            input.display(),
            fixits.len()
        );
    }
    Ok(())
}

/// The root of the project enclosing the current directory, if any.
// Project check and prove do not fetch or update the lockfile.
fn require_project_pins() -> Result<()> {
    if let Some(root) = current_project_root() {
        fastc::BuildContext::new(&root)
            .and_then(|ctx| ctx.require_dependency_pins())
            .map_err(build_report)?;
    }
    Ok(())
}

fn current_project_root() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    fastc::deps::Manifest::find(&cwd).and_then(|m| m.parent().map(|p| p.to_path_buf()))
}

fn run_cache(action: CacheAction) -> Result<()> {
    use fastc::cache_admin::{self as ca, CacheKind};
    let root = current_project_root();
    let locs = ca::locations(root.as_deref());
    match action {
        CacheAction::Info { output_format } => {
            let rows: Vec<(ca::CacheLocation, ca::CacheStats)> = locs
                .into_iter()
                .map(|l| {
                    let s = ca::stats(&l);
                    (l, s)
                })
                .collect();
            let project_cap = root
                .as_ref()
                .and_then(|r| fastc::deps::Manifest::load(&r.join("fastc.toml")).ok())
                .and_then(|m| m.cache.max_size_bytes());
            let user_cap = ca::user_max_size().map_err(|e| miette::miette!("{}", e))?;
            if matches!(output_format, CliCheckFormat::Json) {
                let secs = |t: Option<std::time::SystemTime>| {
                    t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                };
                let caches: Vec<serde_json::Value> = rows
                    .iter()
                    .map(|(l, s)| {
                        serde_json::json!({
                            "name": l.name,
                            "kind": l.kind.as_str(),
                            "scope": l.scope.as_str(),
                            "path": l.path.display().to_string(),
                            "exists": s.exists,
                            "entries": s.entries,
                            "bytes": s.bytes,
                            "oldest_mtime": secs(s.oldest),
                            "newest_mtime": secs(s.newest),
                        })
                    })
                    .collect();
                let doc = serde_json::json!({
                    "schema": "fastc.cache.v1",
                    "project_root": root.as_ref().map(|r| r.display().to_string()),
                    "caches": caches,
                    "total_entries": rows.iter().map(|(_, s)| s.entries).sum::<u64>(),
                    "total_bytes": rows.iter().map(|(_, s)| s.bytes).sum::<u64>(),
                    "limits": {
                        "project_max_bytes": project_cap,
                        "user_max_bytes": user_cap,
                    },
                });
                println!("{}", serde_json::to_string_pretty(&doc).into_diagnostic()?);
                return Ok(());
            }
            println!(
                "{:<14} {:<8} {:<7} {:>8} {:>10}  Path",
                "Cache", "Scope", "Kind", "Entries", "Size"
            );
            for (l, s) in &rows {
                println!(
                    "{:<14} {:<8} {:<7} {:>8} {:>10}  {}{}",
                    l.name,
                    l.scope.as_str(),
                    l.kind.as_str(),
                    s.entries,
                    ca::human_size(s.bytes),
                    l.path.display(),
                    if s.exists { "" } else { " (absent)" }
                );
            }
            println!(
                "{:<14} {:<8} {:<7} {:>8} {:>10}",
                "total",
                "",
                "",
                rows.iter().map(|(_, s)| s.entries).sum::<u64>(),
                ca::human_size(rows.iter().map(|(_, s)| s.bytes).sum())
            );
            let cap = |c: Option<u64>| c.map(ca::human_size).unwrap_or_else(|| "none".into());
            println!();
            println!(
                "Size caps: project ([cache] max_size in fastc.toml): {}; user ({}): {}",
                if root.is_some() {
                    cap(project_cap)
                } else {
                    "no project".into()
                },
                ca::MAX_SIZE_ENV,
                cap(user_cap)
            );
        }
        CacheAction::Clean {
            build,
            proofs,
            deps,
            all,
            older_than,
            max_size,
            dry_run,
            output_format,
        } => {
            let mut kinds = Vec::new();
            if build || all {
                kinds.push(CacheKind::Build);
            }
            if proofs || all {
                kinds.push(CacheKind::Proofs);
            }
            if deps || all {
                kinds.push(CacheKind::Deps);
            }
            if kinds.is_empty() {
                kinds = vec![CacheKind::Build, CacheKind::Proofs];
            }
            // Emitted C in the build caches was built from the proofs: a
            // full clean of the proofs (after a suspected bad verdict, say a
            // poisoned cache) must not leave a build that still removes
            // their checks (#185). Eviction by age or size needn't.
            if kinds.contains(&CacheKind::Proofs)
                && !kinds.contains(&CacheKind::Build)
                && older_than.is_none()
                && max_size.is_none()
            {
                kinds.push(CacheKind::Build);
            }
            let opts = ca::CleanOptions {
                older_than: older_than
                    .as_deref()
                    .map(ca::parse_age)
                    .transpose()
                    .map_err(|e| miette::miette!("{}", e))?,
                max_size: max_size
                    .as_deref()
                    .map(ca::parse_size)
                    .transpose()
                    .map_err(|e| miette::miette!("{}", e))?,
                dry_run,
            };
            let sel: Vec<ca::CacheLocation> = locs
                .into_iter()
                .filter(|l| kinds.contains(&l.kind))
                .collect();
            let r = ca::clean(&sel, &opts);
            if matches!(output_format, CliCheckFormat::Json) {
                let per: Vec<serde_json::Value> = r
                    .per_cache
                    .iter()
                    .map(|(n, sc, e, b)| {
                        serde_json::json!({"name": n, "scope": sc.as_str(), "removed_entries": e, "removed_bytes": b})
                    })
                    .collect();
                let doc = serde_json::json!({
                    "schema": "fastc.cache.clean.v1",
                    "dry_run": dry_run,
                    "removed_entries": r.removed_entries,
                    "removed_bytes": r.removed_bytes,
                    "kept_entries": r.kept_entries,
                    "kept_bytes": r.kept_bytes,
                    "failed": r.failed,
                    "caches": per,
                });
                println!("{}", serde_json::to_string_pretty(&doc).into_diagnostic()?);
            } else {
                for (n, sc, e, b) in &r.per_cache {
                    if *e > 0 {
                        eprintln!(
                            "  {} ({}): {} entries, {}",
                            n,
                            sc.as_str(),
                            e,
                            ca::human_size(*b)
                        );
                    }
                }
                eprintln!(
                    "{} {} entries ({}); {} entries ({}) kept.",
                    if dry_run { "Would remove" } else { "Removed" },
                    r.removed_entries,
                    ca::human_size(r.removed_bytes),
                    r.kept_entries,
                    ca::human_size(r.kept_bytes)
                );
                if r.failed > 0 {
                    eprintln!(
                        "warning: {} entries could not be removed (in use?); they were kept",
                        r.failed
                    );
                }
            }
        }
    }
    Ok(())
}

fn run_caps(
    input: Option<PathBuf>,
    format: CapsFormat,
    output: Option<PathBuf>,
    baseline: Option<PathBuf>,
    per_function: bool,
) -> Result<()> {
    use fastc::caps_report::{CapsReport, compare};
    let report = match &input {
        Some(p) => fastc::caps_report::for_file(p),
        None => {
            let cwd = std::env::current_dir().into_diagnostic()?;
            let ctx = fastc::BuildContext::new(&cwd).map_err(build_report)?;
            fastc::caps_report::for_project(&ctx)
        }
    }
    .map_err(|e| miette::miette!("{}", e))?;

    if let Some(path) = &baseline {
        let text = std::fs::read_to_string(path)
            .map_err(|e| miette::miette!("reading baseline {}: {}", path.display(), e))?;
        let base = CapsReport::from_json(&text)
            .map_err(|e| miette::miette!("baseline {}: {}", path.display(), e))?;
        let cmp = compare(&base, &report, per_function);
        if output.is_some() {
            let text = match format {
                CapsFormat::Json => report.to_json(),
                CapsFormat::Markdown => report.to_markdown(),
            };
            write_or_print(output.as_deref(), &text)?;
        }
        for g in &cmp.removed {
            eprintln!(
                "note: no longer used: {}",
                g.to_string().replacen(": +", ": -", 1)
            );
        }
        if cmp.added.is_empty() {
            eprintln!(
                "Capability check passed: no new grants versus {}.",
                path.display()
            );
            return Ok(());
        }
        eprintln!("New capability grants versus {}:", path.display());
        for g in &cmp.added {
            eprintln!("  {}", g);
        }
        eprintln!(
            "Review them; if intended, update the baseline with `fastc caps -o {}`.",
            path.display()
        );
        std::process::exit(1);
    }

    let text = match format {
        CapsFormat::Json => report.to_json(),
        CapsFormat::Markdown => report.to_markdown(),
    };
    write_or_print(output.as_deref(), &text)?;
    if output.is_some() {
        for l in report.summary_lines() {
            eprintln!("{}", l);
        }
    }
    Ok(())
}

fn run_assumptions(
    input: Option<PathBuf>,
    level: Option<fastc::verify::VerifyLevel>,
    budget: fastc::verify::ProveBudget,
    format: CliCheckFormat,
    output: Option<PathBuf>,
    baseline: Option<PathBuf>,
) -> Result<()> {
    use fastc::assumptions::{Document, compare};
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!(
            "warning: z3 not found on PATH (or FASTC_Z3); obligations only Z3 can prove are \
             listed as runtime checks, so this ledger differs from one made with Z3"
        );
    }
    let doc = match &input {
        Some(p) => {
            let source = std::fs::read_to_string(p)
                .map_err(|e| miette::miette!("reading {}: {}", p.display(), e))?;
            let filename = p.display().to_string();
            fastc::assumptions::for_file(&source, &filename, level, budget)
                .map_err(|e| miette::Report::new(e.with_file_name(&filename)))?
        }
        None => {
            let cwd = std::env::current_dir().into_diagnostic()?;
            let mut ctx = fastc::BuildContext::new(&cwd).map_err(build_report)?;
            ctx.set_level_override(level);
            ctx.set_budget_override(budget);
            ctx.fetch_dependencies().map_err(build_report)?;
            ctx.assumptions().map_err(build_report)?
        }
    };
    let text = match format {
        CliCheckFormat::Json => doc.to_json(),
        CliCheckFormat::Text => doc.render_text(),
    };
    if let Some(path) = &baseline {
        let old = std::fs::read_to_string(path)
            .map_err(|e| miette::miette!("reading baseline {}: {}", path.display(), e))?;
        let base = Document::from_json(&old)
            .map_err(|e| miette::miette!("baseline {}: {}", path.display(), e))?;
        if output.is_some() {
            write_or_print(output.as_deref(), &text)?;
        }
        let cmp = compare(&base, &doc);
        for c in &cmp.removed {
            eprintln!("note: no longer assumed: {}", c);
        }
        if cmp.added.is_empty() {
            eprintln!(
                "Assumptions check passed: nothing new versus {}.",
                path.display()
            );
            return Ok(());
        }
        eprintln!("New assumptions versus {}:", path.display());
        for c in &cmp.added {
            eprintln!("  {}", c);
        }
        eprintln!(
            "Review them; if intended, update the baseline with `fastc assumptions -o {}`.",
            path.display()
        );
        std::process::exit(1);
    }
    write_or_print(output.as_deref(), &text)?;
    if output.is_some() {
        for p in &doc.packages {
            eprintln!(
                "package {}{}: {}",
                p.name,
                if p.root { " (root)" } else { "" },
                fastc::assumptions::summary(&p.assumptions)
            );
        }
    }
    Ok(())
}

fn run_recheck(
    dir: &std::path::Path,
    solver: RecheckSolverArg,
    timeout_ms: u64,
    format: CliCheckFormat,
) -> Result<()> {
    let which = match solver {
        RecheckSolverArg::Z3 => fastc::bundle::RecheckSolver::Z3,
        RecheckSolverArg::Cvc5 => fastc::bundle::RecheckSolver::Cvc5,
    };
    let bin = fastc::bundle::solver_path(which).map_err(|e| miette::miette!("{}", e))?;
    let r = fastc::bundle::recheck(dir, which, &bin, timeout_ms)
        .map_err(|e| miette::miette!("{}", e))?;
    match format {
        CliCheckFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&r.to_json()).unwrap_or_default()
        ),
        CliCheckFormat::Text => print!("{}", r.render_text()),
    }
    if !r.passed() {
        std::process::exit(1);
    }
    Ok(())
}

fn build_report(e: fastc::BuildError) -> miette::Report {
    match e {
        fastc::BuildError::CompileErrorIn { file, error } => {
            miette::Report::new((*error).with_file_name(&file))
        }
        fastc::BuildError::CompileError(error) => miette::Report::new(error),
        other => miette::miette!("{}", other),
    }
}

/// MCP protocol revisions this server can speak. The first entry is
/// the newest; it is what we answer with when a client asks for a
/// revision we do not know. The tool surface (text content only, no
/// structured output, no sampling or elicitation) is the same in all
/// of them.
const MCP_PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Short guidance sent in the `initialize` result. Clients that
/// support `instructions` show it to the model.
const MCP_INSTRUCTIONS: &str = "fastC tools. Paths are resolved relative to the directory the \
server was started in (normally the project root). Use `guide` for syntax and `verify` for the full project loop. Run `check` after every edit, then `prove` \
with `unresolved: true` to see the contract obligations that still need work (add `level: \"V3\"` \
to see whether a V3 build would pass). For a disproved obligation, fix the code or add a guard; \
do not weaken the contract without asking. A verdict holds only under its \
`verdict.assumptions` (extern functions, unsafe code, checks left to runtime, lower-level callees): \
report them with it, and never add one to get a pass. Look up standard library functions with `stdlib`. \
Spec files (specs/*.fcs) and specs.lock belong to the people who own the specification: implement \
a spec with `@implements(module::name)` in src/, and use `spec_check` to see whether every spec is \
implemented, met and approved. Never edit specs/ or specs.lock to make a check pass, and never run \
`fastc spec approve`: approving a spec change is a human decision, and this server has no tool for it.";

/// Minimal MCP (Model Context Protocol) stdio server.
///
/// Reads newline-delimited JSON-RPC 2.0 messages from stdin (the MCP
/// stdio transport) and writes one response per request to stdout.
/// Notifications (messages without an `id`) never get a response.
/// Methods: `initialize`, `ping`, `tools/list`, `tools/call`.
fn run_mcp_server() {
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let reader = stdin.lock();
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(req) => handle_mcp_request(req),
            Err(e) => Some(mcp_error_response(
                serde_json::Value::Null,
                -32700,
                &format!("Parse error: {}", e),
            )),
        };
        let Some(response) = response else {
            continue;
        };
        let serialized = serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_string());
        if writeln!(out, "{}", serialized).is_err() {
            break;
        }
        let _ = out.flush();
    }
}

/// Handle one JSON-RPC message. Returns `None` for notifications,
/// which must not be answered.
fn handle_mcp_request(req: serde_json::Value) -> Option<serde_json::Value> {
    let method = req
        .get("method")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    let Some(id) = req.get("id").cloned() else {
        // A notification (`notifications/initialized`,
        // `notifications/cancelled`, ...). Nothing to send back.
        return None;
    };
    let response = match method.as_str() {
        "initialize" => {
            let requested = req
                .pointer("/params/protocolVersion")
                .and_then(|v| v.as_str());
            let version = requested
                .filter(|v| MCP_PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(MCP_PROTOCOL_VERSIONS[0]);
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "fastc",
                        "title": "fastC",
                        "version": fastc::VERSION,
                    },
                    "instructions": MCP_INSTRUCTIONS,
                }
            })
        }
        "ping" => serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": mcp_tool_list() }
        }),
        "tools/call" => handle_tools_call(req, id),
        _ => mcp_error_response(id, -32601, &format!("Method not found: {}", method)),
    };
    Some(response)
}

/// The tools served by `tools/list`. Every tool returns a single
/// `text` content item.
fn mcp_tool_list() -> serde_json::Value {
    let path = serde_json::json!({
        "type": "string",
        "description": "Path to a .fc source file, relative to the server's working directory or absolute."
    });
    let level = serde_json::json!({
        "type": "string",
        "enum": ["V0", "V1", "V2", "V3"],
        "description": "Verification level to check at, as `fastc build --level`. Default: the project's `[verification] default` (V2 outside a project)."
    });
    serde_json::json!([
        {
            "name": "verify",
            "description": "Check, prove, build, test and run the current project. Executes project code. Returns fastc verify --output-format json, including failures.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "level": level,
                    "no_run": {"type": "boolean", "description": "Skip main (tests still run)."},
                    "args": {"type": "array", "items": {"type": "string"}, "description": "Arguments for main."}
                },
                "additionalProperties": false
            }
        },
        {
            "name": "plan",
            "description": "List the project's work orders (`fastc plan --json`, schema fastc.plan.v1, since 1.6): one per approved spec function, with its approved hash, implementation files, dependencies, status (unimplemented | stub | failing | done; static, no tests run), the gate to run before handing work back (`fastc verify --level V3 --only ID`) and, since 2.0, `claim`: the lock resource to claim it with (`grite lock acquire order:ID`, run in the main checkout). Read-only. Implement only an order you were assigned or claimed; never edit specs/ or specs.lock.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "since": { "type": "string", "description": "Only orders whose approved spec changed since this git ref, and their callers." }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "merge_gate",
            "description": "`fastc merge-gate --base BASE` (since 2.0, #232): may the current working tree be merged into BASE? Fails when specs.lock approvals or gate settings changed without a sign-off, specs/, specs.lock or fastc.toml changed, a contract in a changed source file got weaker or a check was switched off (@verify lowered, @stub or unsafe added, @implements removed, extern added), or a finished work order fails its V3 gate with its tests. Executes project tests. Returns JSON (schema fastc.merge_gate.v1) with `passes`, `checks`, `orders` and `remaining`. Run it before handing work back; fix failures in the implementation, never by editing specs or weakening contracts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "base": { "type": "string", "description": "The branch or commit the work will be merged into (e.g. main)." },
                    "orders": { "type": "array", "items": { "type": "string" }, "description": "Work order IDs this change finishes; each must pass." }
                },
                "required": ["base"],
                "additionalProperties": false
            }
        },
        {
            "name": "guide",
            "description": "Read a fastC guide topic as text (default overview).",
            "inputSchema": {
                "type": "object",
                "properties": {"topic": {"type": "string", "enum": fastc::guide::topic_names()}},
                "additionalProperties": false
            }
        },
        {
            "name": "check",
            "description": "Parse, resolve, type-check and capability-check a fastC source file (the same checks as `fastc compile`, without emitting C). Returns JSON {ok: bool, diagnostics: [{kind, rule_id, severity, span: {file, start, end, line, column}, message, hint}]}.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": path },
                "required": ["path"]
            }
        },
        {
            "name": "prove",
            "description": "Prove a fastC file's contract obligations (@requires/@ensures, call sites, @assert, @invariant, refinements) with the syntactic and interval tiers, plus Z3 if installed. Returns the discharge report as JSON: per obligation a stable id (PO-...), goal, status (proven | runtime | unknown | disproved) and, for disproved ones, a counterexample, plus a top-level `verdict`: {level, level_source, passes, blocking: [{id, function, clause, goal, status}]}, i.e. whether `fastc build --level <level>` would pass and which obligations stop it. Pass `level: \"V3\"` to ask whether the file is accepted at V3 (every obligation other than a `requires` clause must be `proven`, and since 1.6 every safety check (`checks`: overflow, division, bounds, shift) and every call into the standard library too, so no runtime trap is left; `unknown` blocks unless `[verification] allow_unknown = true`, kept safety checks unless `allow_runtime_checks = true`, which lists them under `verdict.runtime_checks_allowed`). Without `level`, the project's `[verification] default` is used (V2 outside a project). Fix code or add a guard for disproved obligations; do not weaken a contract without asking. An `unknown` with `timed_out: true` hit the wall-clock safety net (machine load), not the deterministic Z3 resource limit: retry it. When the file fails V3, `suggestions` lists clauses Z3 confirmed unblock it (each {function, kind: invariant | ensures | requires, clauses, line, insert, unblocks: [ids]}); add them by hand or with the `fix_v3` tool.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": path,
                    "level": level,
                    "function": { "type": "string", "description": "Only obligations owned by this function." },
                    "unresolved": { "type": "boolean", "description": "Only obligations that are not proven." },
                    "hide_entry_checks": { "type": "boolean", "description": "Leave out @requires checked on function entry; the call-site obligations that hold callers to them stay listed." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "mutate",
            "description": "Contract mutation testing: mutate the bodies of functions whose @ensures are all proven (flip comparisons, constants +/-1, swap +/-, replace an operand with another same-typed parameter, drop a statement, negate an if, return a parameter) and re-prove each mutant. A mutant whose @ensures still verify is a spec gap: the contract does not rule out that wrong body. Returns JSON (schema fastc.mutate.v1): per function killed/survived/inconclusive/stillborn counts, a mutation score killed/(killed+survived), and each mutant's diff and outcome. Report survivors to the user and propose a stronger @ensures; do not change a contract without asking. Needs Z3.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": path,
                    "function": { "type": "string", "description": "Only this function (`f` or `mod::f`)." },
                    "max": { "type": "integer", "minimum": 1, "description": "At most this many mutants per function." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "review",
            "description": "Reviewer manifest of a fastC file: for every function its signature, capabilities, @requires/@ensures as canonical source with obligation IDs, status (proven | runtime | unknown | disproved) and tier, call-site obligations, the level it is checked at and whether it passes V3. At the top: the level the file was checked at and where that came from (`level` argument, or fastc.toml `[verification] default`; the release level too when it differs), and whether a build passes at that level and at V3, listing the blocking obligations. With `since` (a git ref), only functions whose signature, contracts, capabilities or @verify changed, flagged ensures-weakened/requires-strengthened (breaking) or ensures-strengthened/requires-weakened, plus removed functions and new capability grants. Markdown by default, JSON with format=json. Run it before asking a human to approve a change, and give them the manifest.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": path,
                    "level": level,
                    "since": { "type": "string", "description": "Git ref to compare with (branch, tag or commit)." },
                    "format": { "type": "string", "enum": ["markdown", "json"], "description": "Output format (default markdown)." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "explain",
            "description": "Return a JSON summary of every fn in a fastC source file: name, params, return type, annotations, @requires/@ensures clauses, capabilities and doc comments.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": path },
                "required": ["path"]
            }
        },
        {
            "name": "context",
            "description": "Return a markdown summary of the items in a fastC source file (fn signatures, contracts, structs, traits), grouped by module. Signatures only, no bodies.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": path,
                    "module": { "type": "string", "description": "Only items in this module (and its submodules), e.g. `account`." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "diff",
            "description": "Semantic diff of the free functions (public and private, including those in mod blocks; impl methods are not compared) of two fastC source files, or of two spec files (.fcs, compared spec by spec): added, removed and changed signatures, plus spec_weakened findings for contracts that got weaker (ensures-weakened: the new @ensures no longer imply an old one; requires-strengthened: the old @requires no longer imply a new one). Checked with Z3 when installed (with a counterexample), otherwise syntactically. Markdown by default, JSON with format=json. Treat a weakening as a breaking change: do not weaken a contract without asking.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "old": { "type": "string", "description": "Path to the old source." },
                    "new": { "type": "string", "description": "Path to the new source." },
                    "format": { "type": "string", "enum": ["markdown", "json"], "description": "Output format (default markdown)." },
                    "deny_weakening": { "type": "boolean", "description": "Mark the result as an error (isError) if any contract got weaker." }
                },
                "required": ["old", "new"]
            }
        },
        {
            "name": "caps_summary",
            "description": "Return the capability graph (caps.json) for a fastC source: which functions accept which Cap* tokens, i.e. what I/O each function can do.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": path },
                "required": ["path"]
            }
        },
        {
            "name": "spec_check",
            "description": "Check the project's spec files (specs/*.fcs), read-only: every spec has an implementation (`@implements(module::name)` in src/), every implementation meets its spec at the package's verification level (no @ensures disproved; at V3 every one proven), and every spec item is approved in specs.lock (approved | new | changed | weakened | removed | unlocked, with the clauses that got weaker). Returns JSON (schema fastc.spec_check.v1) with `passes`. Specs and specs.lock are owned by people: if a spec is wrong or an item is not approved, tell the user; never edit specs/ or specs.lock to make this pass. There is deliberately no tool to approve spec changes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Any path inside the project (default: the server's working directory)." },
                    "level": level
                }
            }
        },
        {
            "name": "test",
            "description": "Build and run a fastC program's tests (`fastc test`, since 1.5): `@test` functions, functions in `test { }` blocks and `test \"name\" { }` blocks. Every @example with values is also a test, named `example: f(args) == value`. A test returns void; it passes by returning and fails by trapping (a failed `@assert`, a violated contract, a runtime check, a crash, a non-zero exit). Each test runs in its own process, so one failure does not stop the others. Returns JSON {status: passed | failed | listed, file, level, summary: {total, selected, passed, failed, timed_out, filtered_out}, obligations: {proven, runtime}, tests: [{name, function, file, line, outcome: passed | failed | timed_out, duration_ms, exit_code, signal, message, stdout, stderr}]}; `message` is the runtime's one-line reason (e.g. `fastc: contract violated: PO-...: @assert(x == 4) in t`). A program that does not build returns {status: \"error\", diagnostics: [...]}. Fix the code under test, not the test, unless the user agrees the test is wrong.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "A .fc file or a project directory (default: the project around the server's working directory)." },
                    "filter": { "type": "array", "items": { "type": "string" }, "description": "Run only tests whose name contains one of these." },
                    "exact": { "type": "boolean", "description": "Filters must match the whole test name." },
                    "list": { "type": "boolean", "description": "List the tests without building or running them." },
                    "level": level
                }
            }
        },
        {
            "name": "fix_v3",
            "description": "`fastc fix --v3` (since 1.6, #285): add the clauses that get a fastC file closer to V3: loop @invariant bounds and counters, exact @ensures of loop-free helpers, and @requires on functions with no contract (exactly the condition under which their body does not trap). Each clause is added only after Z3 proved the program with it and fewer obligations block V3; it never changes or removes a clause and never adds a @requires to a function that has a contract or implements a spec. Dry run unless `write: true`. Returns JSON {file, written, added: [{function, kind, clauses, line, insert, unblocks}], blocking_before, blocking_after, passes, trials}.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": path,
                    "write": { "type": "boolean", "description": "Write the clauses into the file (default: dry run)." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "stdlib",
            "description": "Look up the fastC standard library (the prelude compiled into fastc): public functions with their signature, @requires/@ensures, the capabilities they take (ref(CapFsRead), ...) and doc comment, and the prelude's types. `query` is a module (`fs`), a function (`fs::read_bytes`), a type (`Str`) or a bare name (`from_cstr`, searched in every module); without it, lists every module and its function names. Same output as `fastc doc`. Use it instead of guessing stdlib names or grepping generated C.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Module, module::function, type, or bare name. Omit for the overview." },
                    "format": { "type": "string", "enum": ["markdown", "json"], "description": "Output format (default markdown; JSON schema fastc.doc.v1)." }
                }
            }
        }
    ])
}

/// Spec bindings as a JSON array, for the MCP `check` and `prove` tools.
fn bindings_text(bindings: &[fastc::specfile::Binding]) -> String {
    serde_json::to_string(&fastc::specfile::bindings_json(bindings)).unwrap_or_else(|_| "[]".into())
}

/// `json` (an object) with a trailing `"spec_bindings"` field when the
/// file implements specs (#24); unchanged otherwise.
fn with_spec_bindings(json: &str, bindings: &[fastc::specfile::Binding]) -> String {
    if bindings.is_empty() {
        return json.to_string();
    }
    let body = json.trim_end();
    let body = body.strip_suffix('}').unwrap_or(body).trim_end();
    format!(
        "{},\n  \"spec_bindings\": {}\n}}\n",
        body,
        bindings_text(bindings)
    )
}

/// A successful tool result with one text item.
fn mcp_tool_text(id: serde_json::Value, text: String) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "content": [ { "type": "text", "text": text } ], "isError": false }
    })
}

/// A tool execution error. Per the MCP spec these are reported in the
/// result with `isError: true` (so the model sees them), not as
/// JSON-RPC protocol errors.
fn mcp_tool_error(id: serde_json::Value, text: String) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "content": [ { "type": "text", "text": text } ], "isError": true }
    })
}

/// Render a compile error for a tool result: the JSON diagnostic
/// envelope, the same shape `check` returns.
fn mcp_diagnostics_text(err: &fastc::diag::CompileError, path: &str) -> String {
    let diags = fastc::diag::json::flatten_compile_error(err, path);
    format!(
        "{{\n  \"ok\": false,\n  \"diagnostics\": {}\n}}",
        fastc::diag::json::diagnostics_array_json(&diags).trim_end()
    )
}

fn handle_tools_call(req: serde_json::Value, id: serde_json::Value) -> serde_json::Value {
    let params = req
        .get("params")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let name = params
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("")
        .to_string();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    // Reads a source path argument.
    let read = |key: &str| -> Result<(String, String), serde_json::Value> {
        let Some(path) = args.get(key).and_then(|p| p.as_str()) else {
            return Err(mcp_error_response(
                id.clone(),
                -32602,
                &format!("Missing required '{}' argument", key),
            ));
        };
        match std::fs::read_to_string(path) {
            Ok(source) => Ok((path.to_string(), source)),
            Err(e) => Err(mcp_tool_error(
                id.clone(),
                format!(
                    "Failed to read {}: {} (paths are relative to {})",
                    path,
                    e,
                    std::env::current_dir()
                        .map(|d| d.display().to_string())
                        .unwrap_or_else(|_| "the server's working directory".to_string())
                ),
            )),
        }
    };

    match name.as_str() {
        "guide" => {
            let topic = match args.get("topic") {
                None => fastc::guide::DEFAULT_TOPIC,
                Some(serde_json::Value::String(t)) => t,
                _ => return mcp_error_response(id, -32602, "Expected a string topic"),
            };
            match fastc::guide::topic(topic) {
                Some(text) => mcp_tool_text(id, text),
                None => mcp_error_response(
                    id,
                    -32602,
                    &format!(
                        "Unknown guide topic '{topic}'. Topics: {}",
                        fastc::guide::topic_names().join(", ")
                    ),
                ),
            }
        }
        "verify" => {
            #[derive(Default, serde::Deserialize)]
            #[serde(default, deny_unknown_fields)]
            struct VerifyArgs {
                level: Option<fastc::verify::VerifyLevel>,
                no_run: bool,
                args: Vec<String>,
            }
            let params = if args.is_null() {
                VerifyArgs::default()
            } else {
                match serde_json::from_value::<VerifyArgs>(args) {
                    Ok(v) => v,
                    Err(e) => return mcp_error_response(id, -32602, &e.to_string()),
                }
            };
            if params.no_run && !params.args.is_empty() {
                return mcp_error_response(id, -32602, "args conflicts with no_run");
            }
            let Some(dir) = current_project_root() else {
                return mcp_tool_error(id, "No fastc.toml here or in a parent directory".into());
            };
            let exe = match std::env::current_exe() {
                Ok(path) => path,
                Err(e) => return mcp_tool_error(id, e.to_string()),
            };
            let report = fastc::verify_all::run(&fastc::verify_all::Options {
                exe,
                dir,
                level: params.level,
                sanitize: false,
                run_main: !params.no_run,
                run_args: params.args,
                run_timeout: std::time::Duration::from_secs(60),
            });
            mcp_tool_text(id, verify_json(&report).to_string())
        }
        "fix_v3" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let write = args.get("write").and_then(|w| w.as_bool()).unwrap_or(false);
            match fix_v3_json(&path, &source, write) {
                Ok(v) => mcp_tool_text(id, serde_json::to_string_pretty(&v).unwrap_or_default()),
                Err(text) => mcp_tool_error(id, text),
            }
        }
        "test" => {
            let level = match mcp_level(&args) {
                Ok(l) => l,
                Err(e) => return mcp_error_response(id, -32602, &e),
            };
            let filters = match args.get("filter") {
                None => Vec::new(),
                Some(serde_json::Value::String(f)) => vec![f.clone()],
                Some(serde_json::Value::Array(a)) => a
                    .iter()
                    .filter_map(|f| f.as_str().map(str::to_string))
                    .collect(),
                Some(_) => {
                    return mcp_error_response(id, -32602, "'filter' must be an array of strings");
                }
            };
            let list = args.get("list").and_then(|v| v.as_bool()).unwrap_or(false);
            let opts = fastc::testrun::TestOptions {
                filters,
                exact: args.get("exact").and_then(|v| v.as_bool()).unwrap_or(false),
                list_only: list,
                level,
                ..Default::default()
            };
            let path = args
                .get("path")
                .and_then(|p| p.as_str())
                .map(std::path::PathBuf::from);
            match fastc::testrun::resolve_input(path.as_deref())
                .and_then(|entry| fastc::testrun::run(&entry, &opts))
            {
                Ok(run) => {
                    let report = fastc::testrun::render_json(&run, list);
                    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
                    if run.failed() > 0 {
                        mcp_tool_error(id, text)
                    } else {
                        mcp_tool_text(id, text)
                    }
                }
                Err(fastc::testrun::TestError::Compile { file, error }) => {
                    let diags = fastc::diag::json::flatten_compile_error(&error, &file);
                    mcp_tool_error(
                        id,
                        format!(
                            "{{\n  \"status\": \"error\",\n  \"diagnostics\": {}\n}}",
                            fastc::diag::json::diagnostics_array_json(&diags).trim_end()
                        ),
                    )
                }
                Err(fastc::testrun::TestError::Other(message)) => mcp_tool_error(
                    id,
                    serde_json::json!({"status": "error", "message": message, "diagnostics": []})
                        .to_string(),
                ),
            }
        }
        "explain" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            match fastc::parse_with_modules(&source, &path) {
                Ok(file) => mcp_tool_text(id, explain_to_string(&file)),
                Err(e) => mcp_tool_error(id, mcp_diagnostics_text(&e, &path)),
            }
        }
        "check" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let diagnostics = match fastc::check(&source, &path) {
                Ok(()) => Vec::new(),
                Err(e) => fastc::diag::json::flatten_compile_error(&e, &path),
            };
            let bindings = if diagnostics.is_empty() {
                fastc::spec_bindings(&source, &path).unwrap_or_default()
            } else {
                Vec::new()
            };
            let json = format!(
                "{{\n  \"ok\": {},\n  \"diagnostics\": {}\n}}",
                diagnostics.is_empty(),
                fastc::diag::json::diagnostics_array_json(&diagnostics).trim_end(),
            );
            let json = with_spec_bindings(&json, &bindings);
            // #182: misleading-contract lints that need no solver, as
            // `fastc check --output-format json` reports them.
            let json = if diagnostics.is_empty() {
                match fastc::prove::syntactic_lints(&source, &path) {
                    Ok(lints) if !lints.is_empty() => {
                        let mut v: serde_json::Value =
                            serde_json::from_str(&json).unwrap_or_default();
                        v["lints"] = lints.iter().map(|l| l.json()).collect();
                        serde_json::to_string_pretty(&v).unwrap_or(json)
                    }
                    _ => json,
                }
            } else {
                json
            };
            // Diagnostics are the expected answer to `check`, not a tool
            // failure, so this stays `isError: false`.
            mcp_tool_text(id, json)
        }
        "context" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let module = args.get("module").and_then(|m| m.as_str());
            match fastc::parse_with_modules(&source, &path) {
                Ok(file) => mcp_tool_text(id, context_to_markdown(&file, module)),
                Err(e) => mcp_tool_error(id, mcp_diagnostics_text(&e, &path)),
            }
        }
        "diff" => {
            let (old_path, old_src) = match read("old") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let (new_path, new_src) = match read("new") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let (old_file, old_types) = match diff_input(&old_src, &old_path) {
                Ok(f) => f,
                Err(e) => return mcp_tool_error(id, mcp_diagnostics_text(&e, &old_path)),
            };
            let (new_file, new_types) = match diff_input(&new_src, &new_path) {
                Ok(f) => f,
                Err(e) => return mcp_tool_error(id, mcp_diagnostics_text(&e, &new_path)),
            };
            let diff = semantic_diff(&old_file, old_types.as_ref(), &new_file, new_types.as_ref());
            let text = match args.get("format").and_then(|f| f.as_str()) {
                Some("json") => diff_to_json(&diff),
                _ => diff_to_markdown(&diff),
            };
            let deny = args
                .get("deny_weakening")
                .and_then(|d| d.as_bool())
                .unwrap_or(false);
            if deny && diff.weakens() > 0 {
                mcp_tool_error(id, text)
            } else {
                mcp_tool_text(id, text)
            }
        }
        "prove" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let level = match mcp_level(&args) {
                Ok(l) => l,
                Err(e) => return mcp_error_response(id, -32602, &e),
            };
            let req = fastc::prove::ProveRequest {
                level,
                function: args
                    .get("function")
                    .and_then(|f| f.as_str())
                    .map(str::to_string),
                unresolved_only: args
                    .get("unresolved")
                    .and_then(|u| u.as_bool())
                    .unwrap_or(false),
                hide_entry_checks: args
                    .get("hide_entry_checks")
                    .and_then(|u| u.as_bool())
                    .unwrap_or(false),
                cache_root: fastc::prove::cache_root_for(std::path::Path::new(&path)),
                ..Default::default()
            };
            match fastc::prove::prove_source(&source, &path, &req) {
                Ok(report) => {
                    let json = fastc::prove::report_json_with_verdict(&report, &path, level);
                    // #285: proven suggestions when the file fails V3.
                    let suggestions = if req.unresolved_only || req.hide_entry_checks {
                        Vec::new()
                    } else {
                        fastc::prove::suggestions(&source, &path, &req, &report, SUGGESTION_TRIALS)
                    };
                    let json = fastc::prove::with_suggestions_json(&json, &suggestions);
                    let bindings = fastc::spec_bindings(&source, &path).unwrap_or_default();
                    mcp_tool_text(id, with_spec_bindings(&json, &bindings))
                }
                Err(e) => {
                    let diags = fastc::diag::json::flatten_compile_error(&e, &path);
                    mcp_tool_error(
                        id,
                        format!(
                            "{{\n  \"status\": \"error\",\n  \"diagnostics\": {}\n}}",
                            fastc::diag::json::diagnostics_array_json(&diags).trim_end()
                        ),
                    )
                }
            }
        }
        "mutate" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let req = fastc::mutate::MutateRequest {
                function: args
                    .get("function")
                    .and_then(|f| f.as_str())
                    .map(str::to_string),
                max: args.get("max").and_then(|m| m.as_u64()).map(|m| m as usize),
                cache_root: fastc::prove::cache_root_for(std::path::Path::new(&path)),
                ..Default::default()
            };
            match fastc::mutate::mutate_source(&source, &path, &req) {
                Ok(report) => mcp_tool_text(
                    id,
                    serde_json::to_string_pretty(&report.to_json()).unwrap_or_default(),
                ),
                Err(e) => mcp_tool_error(id, mcp_diagnostics_text(&e, &path)),
            }
        }
        "review" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let since = args.get("since").and_then(|s| s.as_str());
            let old = match since {
                Some(r) => match fastc::review::source_at(std::path::Path::new(&path), r) {
                    Ok(o) => Some(o),
                    Err(e) => return mcp_tool_error(id, e),
                },
                None => None,
            };
            let base = since.map(|r| fastc::review::Base {
                reference: r,
                source: old.as_ref().and_then(|o| o.as_deref()),
            });
            let level = match mcp_level(&args) {
                Ok(l) => l,
                Err(e) => return mcp_error_response(id, -32602, &e),
            };
            let req = fastc::prove::ProveRequest {
                level,
                cache_root: fastc::prove::cache_root_for(std::path::Path::new(&path)),
                ..Default::default()
            };
            match fastc::review::review_source(&source, &path, &req, base) {
                Ok(m) => mcp_tool_text(
                    id,
                    match args.get("format").and_then(|f| f.as_str()) {
                        Some("json") => {
                            serde_json::to_string_pretty(&m.to_json()).unwrap_or_default()
                        }
                        _ => m.to_markdown(),
                    },
                ),
                Err(e) => mcp_tool_error(id, mcp_diagnostics_text(&e, &path)),
            }
        }
        "caps_summary" => {
            let (path, source) = match read("path") {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            match fastc::parse_with_modules(&source, &path) {
                Ok(file) => {
                    let summary = fastc::caps_summary::CapsSummary::from_file(&file);
                    mcp_tool_text(id, summary.to_json())
                }
                Err(e) => mcp_tool_error(id, mcp_diagnostics_text(&e, &path)),
            }
        }
        "plan" => {
            let Some(root) = current_project_root() else {
                return mcp_tool_error(id, "No fastc.toml here or in a parent directory".into());
            };
            let since = match args.get("since") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(s)) => Some(s.clone()),
                _ => return mcp_error_response(id, -32602, "Expected a string 'since'"),
            };
            match fastc::plan::orders(&root, since.as_deref()) {
                Ok(orders) => mcp_tool_text(
                    id,
                    serde_json::to_string_pretty(
                        &serde_json::json!({"schema":"fastc.plan.v1","orders":orders}),
                    )
                    .unwrap_or_default(),
                ),
                Err(e) => mcp_tool_error(id, e),
            }
        }
        "merge_gate" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct GateArgs {
                base: String,
                #[serde(default)]
                orders: Vec<String>,
            }
            let params = match serde_json::from_value::<GateArgs>(args) {
                Ok(v) => v,
                Err(e) => return mcp_error_response(id, -32602, &e.to_string()),
            };
            let Some(root) = current_project_root() else {
                return mcp_tool_error(id, "No fastc.toml here or in a parent directory".into());
            };
            let opts = fastc::merge_gate::Options {
                base: params.base,
                orders: params.orders,
                ..Default::default()
            };
            match fastc::merge_gate::run(&root, &opts) {
                Ok(r) => {
                    let text = serde_json::to_string_pretty(&r).unwrap_or_default();
                    if r.passes {
                        mcp_tool_text(id, text)
                    } else {
                        mcp_tool_error(id, text)
                    }
                }
                Err(e) => mcp_tool_error(id, e),
            }
        }
        "spec_check" => {
            let start = args
                .get("path")
                .and_then(|p| p.as_str())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let dir = if start.is_dir() {
                start.clone()
            } else {
                start
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_else(|| std::path::PathBuf::from("."))
            };
            let Some(root) = fastc::deps::Manifest::find(&dir)
                .and_then(|m| m.parent().map(std::path::Path::to_path_buf))
            else {
                return mcp_tool_error(id, format!("no fastc.toml at or above {}", dir.display()));
            };
            let level = match mcp_level(&args) {
                Ok(l) => l,
                Err(e) => return mcp_error_response(id, -32602, &e),
            };
            let req = fastc::prove::ProveRequest {
                level,
                cache_root: Some(root.clone()),
                ..Default::default()
            };
            match fastc::specgate::check_project(&root, &req, spec_config(&root)) {
                Ok(c) => mcp_tool_text(
                    id,
                    serde_json::to_string_pretty(&c.to_json()).unwrap_or_default(),
                ),
                Err(e) => mcp_tool_error(id, mcp_diagnostics_text(&e, &spec_entry_name(&root))),
            }
        }
        "stdlib" => {
            let lib = fastc::stdlib_doc::stdlib();
            let query = args.get("query").and_then(|q| q.as_str());
            match lib.find(query) {
                Ok(found) => mcp_tool_text(
                    id,
                    match args.get("format").and_then(|f| f.as_str()) {
                        Some("json") => {
                            serde_json::to_string_pretty(&fastc::stdlib_doc::to_json(&found))
                                .unwrap_or_default()
                        }
                        _ => fastc::stdlib_doc::to_markdown(&found),
                    },
                ),
                Err(e) => mcp_tool_error(id, e),
            }
        }
        _ => mcp_error_response(
            id,
            -32602,
            &format!(
                "Unknown tool: '{}'. Available: check, prove, mutate, review, explain, context, diff, caps_summary, stdlib, spec_check, test, fix_v3, verify, guide, plan, merge_gate",
                name
            ),
        ),
    }
}

/// The optional `level` argument of the `prove` and `review` tools.
fn mcp_level(args: &serde_json::Value) -> Result<Option<fastc::verify::VerifyLevel>, String> {
    match args.get("level") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(l)) => l
            .parse()
            .map(Some)
            .map_err(|e| format!("Invalid 'level' argument: {}", e)),
        Some(other) => Err(format!(
            "Invalid 'level' argument: expected a string \"V0\" to \"V3\", got {}",
            other
        )),
    }
}

/// Build the same markdown context that `fastc context` prints, as a
/// String. `filter` restricts the output to one module subtree.
fn context_to_markdown(file: &fastc::ast::File, filter: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str("# Project Surface\n\n");
    walk_for_context_md(&file.items, None, filter, &mut out);
    out
}

/// What `fastc diff` (and the MCP `diff` tool) reports.
struct SemanticDiff {
    added: Vec<String>,
    removed: Vec<String>,
    /// (name, old signature, new signature)
    changed: Vec<(String, String, String)>,
    /// Contract clauses that got weaker, in functions present in both.
    weakened: Vec<fastc::spec_diff::SpecFinding>,
    /// Functions whose `@verify(..)` level went down or was removed
    /// (#185): (name, old level, new level). What the function must
    /// establish got weaker, like a weakened clause.
    lowered: Vec<(String, String, String)>,
}

impl SemanticDiff {
    /// Anything `--deny-weakening` refuses.
    fn weakens(&self) -> usize {
        self.weakened.len() + self.lowered.len()
    }
}

/// Compare two parsed sources. Spec weakening is checked with Z3 when
/// it is on PATH, syntactically otherwise.
/// `old_types` / `new_types` are each version's typechecker types
/// ([`fastc::type_table`]); without them the spec check is syntactic.
fn semantic_diff(
    old: &fastc::ast::File,
    old_types: Option<&fastc::typecheck::TypeTable>,
    new: &fastc::ast::File,
    new_types: Option<&fastc::typecheck::TypeTable>,
) -> SemanticDiff {
    use std::collections::BTreeMap;

    let old_map: BTreeMap<String, &fastc::ast::FnDecl> =
        collect_pub_fns(&old.items).into_iter().collect();
    let new_map: BTreeMap<String, &fastc::ast::FnDecl> =
        collect_pub_fns(&new.items).into_iter().collect();
    let mut added = Vec::new();
    let mut changed = Vec::new();
    let mut lowered = Vec::new();
    for (k, f_new) in &new_map {
        match old_map.get(k) {
            None => added.push(k.clone()),
            Some(f_old) => {
                if let Some(was) = f_old.verify
                    && f_new.verify.is_none_or(|now| now < was)
                {
                    lowered.push((
                        k.clone(),
                        format!("@verify({})", was),
                        f_new.verify.map_or("the build's level".to_string(), |v| {
                            format!("@verify({})", v)
                        }),
                    ));
                }
                let old_sig = fn_signature_summary(f_old);
                let new_sig = fn_signature_summary(f_new);
                if old_sig != new_sig {
                    changed.push((k.clone(), old_sig, new_sig));
                }
            }
        }
    }
    let removed = old_map
        .keys()
        .filter(|k| !new_map.contains_key(*k))
        .cloned()
        .collect();
    SemanticDiff {
        added,
        removed,
        changed,
        weakened: fastc::spec_diff::spec_weakenings(
            fastc::spec_diff::Version {
                file: old,
                types: old_types,
            },
            fastc::spec_diff::Version {
                file: new,
                types: new_types,
            },
            true,
        ),
        lowered,
    }
}

/// `fastc diff` markdown output.
fn diff_to_markdown(d: &SemanticDiff) -> String {
    use std::fmt::Write;

    let mut s = String::new();
    let _ = writeln!(s, "# Semantic diff\n");
    if d.added.is_empty()
        && d.removed.is_empty()
        && d.changed.is_empty()
        && d.weakened.is_empty()
        && d.lowered.is_empty()
    {
        s.push_str("_No semantic changes._");
        return s;
    }
    if !d.added.is_empty() {
        let _ = writeln!(s, "## Added (+{})\n", d.added.len());
        for k in &d.added {
            let _ = writeln!(s, "- {}", k);
        }
        s.push('\n');
    }
    if !d.removed.is_empty() {
        let _ = writeln!(s, "## Removed (-{})\n", d.removed.len());
        for k in &d.removed {
            let _ = writeln!(s, "- {}", k);
        }
        s.push('\n');
    }
    if !d.changed.is_empty() {
        let _ = writeln!(s, "## Changed ({})\n", d.changed.len());
        for (k, old_sig, new_sig) in &d.changed {
            let _ = writeln!(s, "- **{}**", k);
            let _ = writeln!(s, "  - was: `{}`", old_sig);
            let _ = writeln!(s, "  - now: `{}`", new_sig);
        }
        s.push('\n');
    }
    if !d.weakened.is_empty() {
        let _ = writeln!(s, "## Spec weakened ({})\n", d.weakened.len());
        for f in &d.weakened {
            let _ = writeln!(s, "{}", f.to_markdown());
        }
    }
    if !d.lowered.is_empty() {
        if !d.weakened.is_empty() {
            s.push('\n');
        }
        let _ = writeln!(s, "## Verification level lowered ({})\n", d.lowered.len());
        for (name, was, now) in &d.lowered {
            let _ = writeln!(
                s,
                "- **{}**: `{}` is now {}: its obligations no longer have to be proven at that level",
                name,
                was,
                if now.starts_with('@') {
                    format!("`{}`", now)
                } else {
                    now.clone()
                }
            );
        }
    }
    s
}

/// `fastc diff --format json` output.
fn diff_to_json(d: &SemanticDiff) -> String {
    let v = serde_json::json!({
        "added": d.added,
        "removed": d.removed,
        "changed": d
            .changed
            .iter()
            .map(|(name, old, new)| serde_json::json!({"name": name, "old": old, "new": new}))
            .collect::<Vec<_>>(),
        "spec_weakened": d.weakened.iter().map(|f| f.to_json()).collect::<Vec<_>>(),
        "verify_lowered": d
            .lowered
            .iter()
            .map(|(name, old, new)| serde_json::json!({"name": name, "old": old, "new": new}))
            .collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn mcp_error_response(id: serde_json::Value, code: i64, message: &str) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

/// Render the same JSON `print_explain_json` outputs, but return it
/// as a String instead of writing to stdout. Used by the MCP server
/// to embed the explain output as a tool result.
fn explain_to_string(file: &fastc::ast::File) -> String {
    let trust = fastc::trust_surface::TrustSurface::from_file(file);
    let mut entries: Vec<String> = Vec::new();
    walk_for_explain(&file.items, None, &trust, &mut entries);
    let body = entries.join(",\n");
    format!(
        "{{\n  \"functions\": [\n{}\n  ],\n  \"externs\": {}\n}}",
        if body.is_empty() { String::new() } else { body },
        explain_externs_json(&trust)
    )
}

/// The `externs` array of `fastc explain` (#178): every `extern`
/// function the file declares, one per line.
fn explain_externs_json(trust: &fastc::trust_surface::TrustSurface) -> String {
    if trust.externs.is_empty() {
        return "[]".to_string();
    }
    let items: Vec<String> = trust
        .externs
        .iter()
        .map(|e| {
            format!(
                "    {{ \"name\": \"{}\", \"abi\": \"{}\", \"signature\": \"{}\" }}",
                escape_json(&e.name),
                escape_json(&e.abi),
                escape_json(&e.signature)
            )
        })
        .collect();
    format!("[\n{}\n  ]", items.join(",\n"))
}

/// Walk the parsed file and emit a JSON document describing every
/// top-level (and mod-nested) `fn` declaration. Format mirrors what
/// the future `fastc-mcp` server will surface as an MCP resource:
///
/// ```json
/// {
///   "functions": [
///     {
///       "name": "safe_div",
///       "module": null,
///       "params": [
///         { "name": "value",   "type": "i32" },
///         { "name": "divisor", "type": "i32" }
///       ],
///       "return": "i32",
///       "annotations": [],
///       "requires": ["(divisor != 0)", "(divisor > 0)"],
///       "is_unsafe": false,
///       "doc_comments": []
///     }
///   ]
/// }
/// ```
///
/// Hand-rolled because pulling in `serde_json` for one subcommand
/// would inflate compile time more than the savings buy us.
fn print_explain_json(file: &fastc::ast::File) {
    let trust = fastc::trust_surface::TrustSurface::from_file(file);
    let mut entries: Vec<String> = Vec::new();
    walk_for_explain(&file.items, None, &trust, &mut entries);
    let mut module_entries: Vec<String> = Vec::new();
    walk_for_module_explain(&file.items, None, &mut module_entries);
    println!("{{");
    println!("  \"functions\": [");
    for (i, e) in entries.iter().enumerate() {
        let comma = if i + 1 < entries.len() { "," } else { "" };
        println!("{}{}", e, comma);
    }
    println!("  ],");
    println!("  \"modules\": [");
    for (i, e) in module_entries.iter().enumerate() {
        let comma = if i + 1 < module_entries.len() {
            ","
        } else {
            ""
        };
        println!("{}{}", e, comma);
    }
    println!("  ],");
    println!("  \"externs\": {}", explain_externs_json(&trust));
    println!("}}");
}

/// Walk every inline `mod` declaration and emit its header (when set)
/// as a JSON entry. Empty when no modules carry headers — agents
/// can use the presence of header info to detect v1.3-style sources.
fn walk_for_module_explain(
    items: &[fastc::ast::Item],
    parent: Option<&str>,
    out: &mut Vec<String>,
) {
    for item in items {
        if let fastc::ast::Item::Mod(m) = item {
            let path = match parent {
                Some(p) => format!("{}::{}", p, m.name),
                None => m.name.clone(),
            };
            if let Some(h) = &m.header {
                out.push(render_module_header_json(&path, h));
            }
            if let Some(body) = &m.body {
                walk_for_module_explain(body, Some(&path), out);
            }
        }
    }
}

fn render_module_header_json(path: &str, h: &fastc::ast::ModuleHeader) -> String {
    let owns = h
        .owns
        .iter()
        .map(|s| format!("\"{}\"", escape_json(s)))
        .collect::<Vec<_>>()
        .join(", ");
    let depends = h
        .depends
        .iter()
        .map(|s| format!("\"{}\"", escape_json(s)))
        .collect::<Vec<_>>()
        .join(", ");
    let invariants = h
        .invariants
        .iter()
        .map(|s| format!("\"{}\"", escape_json(s)))
        .collect::<Vec<_>>()
        .join(", ");
    let module_name = match &h.module_name {
        Some(n) => format!("\"{}\"", escape_json(n)),
        None => "null".to_string(),
    };
    let arch = match &h.arch {
        Some(a) => format!("\"{}\"", escape_json(a)),
        None => "null".to_string(),
    };
    let threading = match &h.threading {
        Some(t) => format!("\"{}\"", escape_json(t)),
        None => "null".to_string(),
    };
    format!(
        "    {{\n      \"path\": \"{}\",\n      \"module\": {},\n      \"owns\": [{}],\n      \"arch\": {},\n      \"depends\": [{}],\n      \"threading\": {},\n      \"invariants\": [{}]\n    }}",
        escape_json(path),
        module_name,
        owns,
        arch,
        depends,
        threading,
        invariants
    )
}

fn walk_for_explain(
    items: &[fastc::ast::Item],
    module: Option<&str>,
    trust: &fastc::trust_surface::TrustSurface,
    out: &mut Vec<String>,
) {
    for item in items {
        match item {
            fastc::ast::Item::Fn(f) => {
                let path = match module {
                    Some(m) => format!("{}::{}", m, f.name),
                    None => f.name.clone(),
                };
                out.push(render_fn_explain(f, module, &trust.get(&path)));
            }
            fastc::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    let nested = match module {
                        Some(parent) => format!("{}::{}", parent, m.name),
                        None => m.name.clone(),
                    };
                    walk_for_explain(body, Some(&nested), trust, out);
                }
            }
            _ => {}
        }
    }
}

fn render_fn_explain(
    f: &fastc::ast::FnDecl,
    module: Option<&str>,
    trust: &fastc::trust_surface::FnTrust,
) -> String {
    let names = |v: &[String]| {
        v.iter()
            .map(|n| format!("\"{}\"", escape_json(n)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let params = f
        .params
        .iter()
        .map(|p| {
            format!(
                "      {{ \"name\": \"{}\", \"type\": \"{}\" }}",
                escape_json(&p.name),
                escape_json(&type_to_string(&p.ty))
            )
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let annotations = f
        .annotations
        .iter()
        .map(|a| format!("\"{}\"", escape_json(a)))
        .collect::<Vec<_>>()
        .join(", ");
    let requires = f
        .requires
        .iter()
        .map(|e| format!("\"{}\"", escape_json(&expr_to_string(e))))
        .collect::<Vec<_>>()
        .join(", ");
    let ensures = f
        .ensures
        .iter()
        .map(|e| format!("\"{}\"", escape_json(&expr_to_string(e))))
        .collect::<Vec<_>>()
        .join(", ");
    // Stage 1.4 / agent-facing surface: which capability tokens does
    // this fn accept? Scans `ref(Cap*)` / `mref(Cap*)` params in
    // declaration order with duplicates collapsed.
    let caps = collect_fn_caps(f)
        .iter()
        .map(|c| format!("\"{}\"", escape_json(c)))
        .collect::<Vec<_>>()
        .join(", ");
    let doc_comments = f
        .doc_comments
        .iter()
        .map(|s| format!("\"{}\"", escape_json(s)))
        .collect::<Vec<_>>()
        .join(", ");
    let module_field = match module {
        Some(m) => format!("\"{}\"", escape_json(m)),
        None => "null".to_string(),
    };
    // v1.3 structured annotations. Emitted as JSON-null when unset
    // so consumers can detect "not annotated" from "annotated false".
    let mem_field = match &f.mem {
        Some(m) => format!("\"arena={}\"", escape_json(&m.arena)),
        None => "null".to_string(),
    };
    let panics_field = match &f.panics {
        Some(fastc::ast::PanicsAnnot::Never) => "\"never\"".to_string(),
        Some(fastc::ast::PanicsAnnot::NoExplicit) => "\"no_explicit\"".to_string(),
        Some(fastc::ast::PanicsAnnot::Always) => "\"always\"".to_string(),
        Some(fastc::ast::PanicsAnnot::On(e)) => {
            format!("\"on({})\"", escape_json(&expr_to_string(e)))
        }
        None => "null".to_string(),
    };
    let purity_field = match &f.purity {
        Some(fastc::ast::PurityLevel::Pure) => "\"pure\"".to_string(),
        Some(fastc::ast::PurityLevel::Effect) => "\"effect\"".to_string(),
        Some(fastc::ast::PurityLevel::Io) => "\"io\"".to_string(),
        None => "null".to_string(),
    };
    let complexity_field = match &f.complexity {
        Some(c) => format!("\"{}\"", bigo_to_string(c)),
        None => "null".to_string(),
    };
    format!(
        "    {{\n      \"name\": \"{}\",\n      \"module\": {},\n      \"params\": [{}\n      ],\n      \"return\": \"{}\",\n      \"annotations\": [{}],\n      \"caps\": [{}],\n      \"requires\": [{}],\n      \"ensures\": [{}],\n      \"mem\": {},\n      \"panics\": {},\n      \"purity\": {},\n      \"complexity\": {},\n      \"is_test\": {},\n      \"test_name\": {},\n      \"is_unsafe\": {},\n      \"unsafe_blocks\": {},\n      \"calls_extern\": [{}],\n      \"reaches_extern\": [{}],\n      \"reaches_unsafe\": [{}],\n      \"implements\": {},\n      \"doc_comments\": [{}]\n    }}",
        escape_json(&f.name),
        module_field,
        if f.params.is_empty() {
            "".to_string()
        } else {
            format!("\n{}", params)
        },
        escape_json(&type_to_string(&f.return_type)),
        annotations,
        caps,
        requires,
        ensures,
        mem_field,
        panics_field,
        purity_field,
        complexity_field,
        f.is_test,
        f.test_name
            .as_ref()
            .map_or("null".to_string(), |n| format!("\"{}\"", escape_json(n))),
        f.is_unsafe,
        trust.unsafe_blocks,
        names(&trust.calls_extern),
        names(&trust.reaches_extern),
        names(&trust.reaches_unsafe),
        match &f.implements {
            Some(i) => format!("\"{}\"", escape_json(&i.display())),
            None => "null".to_string(),
        },
        doc_comments
    )
}

fn bigo_to_string(b: &fastc::ast::BigO) -> String {
    use fastc::ast::BigO;
    match b {
        BigO::Const => "O(1)".to_string(),
        BigO::N => "O(n)".to_string(),
        BigO::Log => "O(log n)".to_string(),
        BigO::NLogN => "O(n log n)".to_string(),
        BigO::NPow(k) => format!("O(n^{})", k),
        BigO::Exp => "O(2^n)".to_string(),
        BigO::Other(s) => format!("O({})", s),
    }
}

/// Walk a function's params and return the set of `Cap*` struct
/// names it accepts via `ref(...)` / `mref(...)` — the agent-facing
/// answer to "what permissions does this fn demand to call?".
fn collect_fn_caps(f: &fastc::ast::FnDecl) -> Vec<String> {
    use fastc::ast::TypeExpr;
    const KNOWN: &[&str] = &[
        "CapFsRead",
        "CapFsWrite",
        "CapNetConnect",
        "CapNetListen",
        "CapProcSpawn",
        "CapTimeRead",
        "CapRand",
        "CapEnvRead",
    ];
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for p in &f.params {
        let inner = match &p.ty {
            TypeExpr::Ref(t) | TypeExpr::Mref(t) => t.as_ref(),
            _ => continue,
        };
        let name = match inner {
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => n.clone(),
            _ => continue,
        };
        if KNOWN.contains(&name.as_str()) && seen.insert(name.clone()) {
            out.push(name);
        }
    }
    out
}

fn type_to_string(ty: &fastc::ast::TypeExpr) -> String {
    use fastc::ast::TypeExpr;
    match ty {
        TypeExpr::Void => "void".to_string(),
        TypeExpr::Infer => "_".to_string(),
        TypeExpr::Primitive(p) => format!("{:?}", p).to_lowercase(),
        TypeExpr::Named(n) => n.clone(),
        TypeExpr::NamedGeneric(n, args) => format!(
            "{}[{}]",
            n,
            args.iter()
                .map(type_to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        TypeExpr::Ref(t) => format!("ref({})", type_to_string(t)),
        TypeExpr::Mref(t) => format!("mref({})", type_to_string(t)),
        TypeExpr::Raw(t) => format!("raw({})", type_to_string(t)),
        TypeExpr::Rawm(t) => format!("rawm({})", type_to_string(t)),
        TypeExpr::Own(t) => format!("own({})", type_to_string(t)),
        TypeExpr::Slice(t) => format!("slice({})", type_to_string(t)),
        TypeExpr::Arr(t, _) => format!("arr({}, ..)", type_to_string(t)),
        TypeExpr::Opt(t) => format!("opt({})", type_to_string(t)),
        TypeExpr::Untrusted(t) => format!("untrusted({})", type_to_string(t)),
        TypeExpr::Res(a, b) => format!("res({}, {})", type_to_string(a), type_to_string(b)),
        TypeExpr::Fn { params, ret, .. } => format!(
            "fn({}) -> {}",
            params
                .iter()
                .map(type_to_string)
                .collect::<Vec<_>>()
                .join(", "),
            type_to_string(ret)
        ),
    }
}

fn expr_to_string(e: &fastc::ast::Expr) -> String {
    // Best-effort textual rendering for the requires JSON. Round-
    // tripping through the formatter would give nicer output but
    // pulls in a lot of bytes; the explain JSON is for AI agents,
    // not human review, so a structural dump is fine.
    use fastc::ast::Expr;
    match e {
        Expr::IntLit { value, .. } => value.to_string(),
        Expr::FloatLit { raw, .. } => raw.clone(),
        Expr::BoolLit { value, .. } => value.to_string(),
        Expr::Ident { name, .. } => name.clone(),
        Expr::Binary { op, lhs, rhs, .. } => format!(
            "({} {} {})",
            expr_to_string(lhs),
            binop_to_string(*op),
            expr_to_string(rhs)
        ),
        Expr::Unary { op, operand, .. } => {
            let s = match op {
                fastc::ast::UnaryOp::Neg => "-",
                fastc::ast::UnaryOp::Not => "!",
                fastc::ast::UnaryOp::BitNot => "~",
            };
            format!("({}{})", s, expr_to_string(operand))
        }
        Expr::Paren { inner, .. } => format!("({})", expr_to_string(inner)),
        Expr::Call { callee, args, .. } => format!(
            "{}({})",
            expr_to_string(callee),
            args.iter()
                .map(expr_to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Expr::Field { base, field, .. } => format!("{}.{}", expr_to_string(base), field),
        _ => "<expr>".to_string(),
    }
}

fn binop_to_string(op: fastc::ast::BinOp) -> &'static str {
    use fastc::ast::BinOp;
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

/// Shared body of `fastc prove` and `fastc obligations`.
/// `fastc spec check --run-examples` (#180): build the project's entry
/// file with the examples runner as `main` and run it.
fn run_project_examples(
    root: &std::path::Path,
    req: &fastc::prove::ProveRequest,
) -> miette::Result<Vec<fastc::examples::RunOutcome>> {
    let Some(entry) = ["src/main.fc", "src/lib.fc"]
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.exists())
    else {
        return Ok(Vec::new());
    };
    let source = std::fs::read_to_string(&entry).into_diagnostic()?;
    let filename = entry.display().to_string();
    let mut cfg = fastc::discharge::DischargeConfig {
        enable: req.smt,
        syntactic: true,
        cache_root: Some(root.to_path_buf()),
        ..Default::default()
    };
    fastc::prove::budget_for(&filename, req.budget).apply(&mut cfg);
    let policy = fastc::prove::policy_for(&filename, req.level);
    fastc::examples::run(
        &source,
        &filename,
        &cfg,
        &policy,
        &root.join("build").join("examples"),
    )
    .map_err(|e| miette::miette!("running the examples: {}", e))
}

/// What `run_prove_command` prints.
enum ProveMode {
    /// `fastc prove`: the report, its assumptions (#183), and with
    /// `bundle` a proof bundle (#184).
    Prove {
        brittleness: Option<u32>,
        bundle: Option<PathBuf>,
        /// Look for proven suggestions (#285) when V3 fails.
        suggest: bool,
    },
    /// `fastc obligations`: the report.
    List,
    /// `fastc obligations --stats`.
    Stats,
}

/// Shared file handling for `migrate` and `fix --v3`.
fn edit_v3_file(
    input: &std::path::Path,
    write: bool,
    trials: usize,
    budget: fastc::verify::ProveBudget,
    format: CliCheckFormat,
) -> miette::Result<fastc::adopt::FixOutcome> {
    let json = matches!(format, CliCheckFormat::Json);
    if !fastc::discharge::SmtBackend::detect().is_available() {
        return Err(miette::miette!(
            "V3 migration proves each clause before adding it, and needs Z3: install z3 \
             or set FASTC_Z3"
        ));
    }
    let source = std::fs::read_to_string(input).into_diagnostic()?;
    let filename = input.display().to_string();
    let out = match fix_v3_outcome(&filename, &source, budget, trials) {
        Ok(o) => o,
        Err(e) if json => json_error_exit(&e, &filename),
        Err(e) => return Err(e.into()),
    };
    if write && !out.applied.is_empty() {
        if std::fs::read_to_string(input).into_diagnostic()? != source {
            return Err(miette::miette!(
                "{} changed during verification; retry",
                input.display()
            ));
        }
        std::fs::write(input, &out.source).into_diagnostic()?;
    }
    Ok(out)
}

/// `fastc fix --v3` (#285): add proven clauses until none unblocks more.
fn run_fix_v3(
    input: &std::path::Path,
    write: bool,
    trials: usize,
    budget: fastc::verify::ProveBudget,
    format: CliCheckFormat,
) -> miette::Result<Option<serde_json::Value>> {
    let out = edit_v3_file(input, write, trials, budget, format)?;
    if matches!(format, CliCheckFormat::Json) {
        let v = fix_v3_report(&input.display().to_string(), &out, write);
        return Ok(Some(v));
    }
    for s in &out.applied {
        println!(
            "{}:{}: fn `{}`: + {} (unblocks {})",
            input.display(),
            s.line,
            fastc::prove::display_name(&s.function),
            s.clauses
                .iter()
                .map(|c| format!("@{}({})", s.kind.as_str(), c))
                .collect::<Vec<_>>()
                .join(" "),
            s.unblocks.join(", ")
        );
    }
    let verb = if write { "added" } else { "would add" };
    eprintln!(
        "{}: {} {} proven clause group(s); obligations blocking V3: {} -> {}{}",
        input.display(),
        verb,
        out.applied.len(),
        out.blocking_before,
        out.blocking_after,
        if !write && !out.applied.is_empty() {
            " (dry run: `--write` adds them)"
        } else {
            ""
        }
    );
    Ok(None)
}

/// `fastc fix --v3` on `source` (the file `filename`).
fn fix_v3_outcome(
    filename: &str,
    source: &str,
    budget: fastc::verify::ProveBudget,
    trials: usize,
) -> Result<fastc::adopt::FixOutcome, fastc::diag::CompileError> {
    let req = fastc::prove::ProveRequest {
        budget,
        cache_root: fastc::prove::cache_root_for(std::path::Path::new(filename)),
        level: Some(fastc::verify::VerifyLevel::V3),
        ..Default::default()
    };
    let cfg = fastc::prove::discharge_config(filename, &req);
    let policy = fastc::prove::policy_for(filename, req.level);
    fastc::adopt::fix_v3(
        source,
        filename,
        &cfg,
        &policy,
        fastc::adopt::Limits { trials },
    )
}

/// The JSON of `fastc fix --v3 --output-format json` and the MCP tool.
fn fix_v3_report(filename: &str, out: &fastc::adopt::FixOutcome, write: bool) -> serde_json::Value {
    serde_json::json!({
        "file": filename,
        "written": write && !out.applied.is_empty(),
        "added": out.applied.iter().map(|s| s.to_json()).collect::<Vec<_>>(),
        "blocking_before": out.blocking_before,
        "blocking_after": out.blocking_after,
        "passes": out.after["passes"],
        "trials": out.trials,
    })
}

/// The MCP `fix_v3` tool: the report, or the error text.
fn fix_v3_json(path: &str, source: &str, write: bool) -> Result<serde_json::Value, String> {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        return Err("fix_v3 proves each clause before adding it, and needs Z3".to_string());
    }
    let out = fix_v3_outcome(path, source, fastc::verify::ProveBudget::default(), 64)
        .map_err(|e| mcp_diagnostics_text(&e, path))?;
    if write && !out.applied.is_empty() {
        std::fs::write(path, &out.source).map_err(|e| format!("writing {}: {}", path, e))?;
    }
    Ok(fix_v3_report(path, &out, write))
}

/// Candidate clauses proven per `fastc prove` that fails V3 (#285): each
/// is one more proof of the program, through the proof caches.
const SUGGESTION_TRIALS: usize = 12;

fn run_prove_command(
    input: Option<&std::path::Path>,
    req: fastc::prove::ProveRequest,
    format: CliCheckFormat,
    mode: ProveMode,
) -> miette::Result<(
    fastc::discharge::DischargeReport,
    fastc::verify::VerifyPolicy,
)> {
    let json = matches!(format, CliCheckFormat::Json);
    if input.is_none() {
        require_project_pins()?;
    }
    let Some(path) = fastc::prove::resolve_input(input) else {
        return Err(miette::miette!(
            "no input file, and no fastc.toml with src/main.fc or src/lib.fc here"
        ));
    };
    let budget = fastc::prove::budget_for(&path.display().to_string(), req.budget);
    if req.smt
        && let Some(e) = budget.solver_error()
    {
        return Err(miette::miette!("{}", e));
    }
    if req.smt && !fastc::discharge::SmtBackend::detect_for(budget.solver()).is_available() {
        if matches!(
            mode,
            ProveMode::Prove {
                brittleness: Some(_),
                ..
            }
        ) {
            return Err(miette::miette!(
                "--brittleness requires z3. Install z3 or set FASTC_Z3 to its path."
            ));
        }
        eprintln!("{}", fastc::prove::NO_Z3_WARNING);
    }
    let source = std::fs::read_to_string(&path).into_diagnostic()?;
    let filename = path.display().to_string();
    let req = fastc::prove::ProveRequest {
        cache_root: fastc::prove::cache_root_for(&path),
        ..req
    };
    let policy = fastc::prove::policy_for(&filename, req.level);
    let bundle_dir = match &mode {
        ProveMode::Prove { bundle, .. } => bundle.clone(),
        _ => None,
    };
    // #184: record every SMT query the verdict uses.
    let recording = bundle_dir
        .as_ref()
        .map(|_| fastc::bundle::Recording::start());
    let report = match fastc::prove::prove_source(&source, &filename, &req) {
        Ok(r) => r,
        Err(e) if json => json_error_exit(&e, &filename),
        Err(e) => return Err(e.into()),
    };
    if let (Some(dir), Some(rec)) = (&bundle_dir, recording) {
        let queries = rec.finish();
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "main".to_string());
        let doc = fastc::assumptions::Document::single(&name, &report, policy.level, &policy);
        let budget = fastc::prove::budget_for(&filename, req.budget);
        let bundle = fastc::bundle::assemble(
            &path,
            &report,
            &policy,
            fastc::prove::level_source(&filename, req.level),
            budget,
            &doc,
            queries,
        );
        bundle.write(dir).map_err(|e| miette::miette!("{}", e))?;
        eprintln!(
            "Wrote proof bundle {} ({} SMT queries); check it with `fastc recheck {}`",
            dir.display(),
            bundle.queries.len(),
            dir.display()
        );
    }
    let stability = match mode {
        ProveMode::Prove {
            brittleness: Some(n),
            ..
        } => Some(fastc::prove::brittleness(&report, budget, n)),
        _ => None,
    };
    if !json && let Some(result) = &stability {
        println!(
            "Brittleness: {} SMT obligations, {} replays each",
            result.checked, result.runs
        );
        for change in &result.changes {
            println!(
                "brittle {} in {}: {} -> {} (seed {}, rlimit {}, ceiling {})",
                change.id,
                fastc::prove::display_name(change.function),
                change.baseline,
                change.observed,
                change.seed,
                change.rlimit,
                change.ceiling
            );
        }
    }
    // #285: clauses Z3 confirmed unblock V3, when it fails.
    let suggestions = match &mode {
        ProveMode::Prove { suggest: true, .. } => {
            fastc::prove::suggestions(&source, &filename, &req, &report, SUGGESTION_TRIALS)
        }
        _ => Vec::new(),
    };
    match (json, &mode) {
        (true, ProveMode::Stats) => print!("{}", fastc::prove::stats_json(&report)),
        (false, ProveMode::Stats) => print!("{}", fastc::prove::render_stats(&report)),
        (true, _) => {
            let output = fastc::prove::with_suggestions_json(
                &fastc::prove::with_solver_json(&fastc::prove::report_json_with_verdict(
                    &report, &filename, req.level,
                )),
                &suggestions,
            );
            if let Some(result) = stability {
                let mut value: serde_json::Value =
                    serde_json::from_str(&output).into_diagnostic()?;
                value["brittleness"] = serde_json::to_value(result).into_diagnostic()?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).into_diagnostic()?
                );
            } else {
                print!("{output}");
            }
        }
        (false, ProveMode::List) => print!("{}", fastc::prove::render_text(&report)),
        (false, ProveMode::Prove { .. }) => {
            print!("{}", fastc::prove::render_text(&report));
            // Module files are named by their own path and line (#408).
            let files = std::cell::OnceCell::new();
            for ob in fastc::verify::unproven(&report, &policy) {
                if ob.kind.is_safety_check() || ob.kind.is_invariant() {
                    let files = files.get_or_init(|| fastc::source_files(&source, &filename));
                    let location = fastc::locate(files, &filename, &source, ob.span.start)
                        .map(|(file, line, column)| format!("{file}:{line}:{column}: "))
                        .unwrap_or_default();
                    println!("{location}{}", fastc::verify::describe(ob));
                    println!(
                        "    help: {}",
                        fastc::verify::suggestion(
                            ob,
                            true,
                            fastc::verify::is_spec_bound(&report, ob)
                        )
                    );
                }
            }
            // #183: what the verdict rests on.
            let ledger = fastc::assumptions::ledger(&report, policy.level, &policy);
            if !ledger.is_empty() {
                print!("{}", fastc::assumptions::render_text(&ledger));
            }
            for s in &suggestions {
                println!(
                    "suggestion (proven): add {} above line {} in fn `{}` (unblocks {}); \
                     `fastc fix --v3 --write` adds it",
                    s.clauses
                        .iter()
                        .map(|c| format!("`@{}({})`", s.kind.as_str(), c))
                        .collect::<Vec<_>>()
                        .join(" "),
                    s.line,
                    fastc::prove::display_name(&s.function),
                    s.unblocks.join(", ")
                );
            }
            // What the verdict gives a reader, and what it does not.
            let g = fastc::guarantees::of(&report, &policy);
            print!(
                "{}",
                fastc::guarantees::render_text(&g.to_json(), !ledger.is_empty())
            );
        }
    }
    Ok((report, policy))
}

/// Render a build failure. Compile errors (including V3 verification
/// failures) keep their spans and help text; the rest are plain messages.
/// clap value parser for `--level`.
fn parse_level(s: &str) -> Result<fastc::verify::VerifyLevel, String> {
    s.parse()
        .map_err(|e: fastc::verify::ParseLevelError| e.to_string())
}

/// Print the documented `{"status": "error", ...}` envelope for
/// `--output-format json` and exit 1, so agents get structured
/// diagnostics instead of miette's rendered text.
fn json_error_exit(err: &fastc::diag::CompileError, filename: &str) -> ! {
    print_json_error(err, filename);
    std::process::exit(1);
}

fn print_json_error(err: &fastc::diag::CompileError, filename: &str) {
    let diags = fastc::diag::json::flatten_compile_error(err, filename);
    println!(
        "{{\n  \"status\": \"error\",\n  \"file\": \"{}\",\n  \"diagnostics\": {},\n  \"hint\": \"{}\"\n}}",
        escape_json(filename),
        fastc::diag::json::diagnostics_array_json(&diags).trim_end(),
        escape_json(fastc::guide::ERROR_HINT)
    );
}

/// Report why `fastc test` could not run the tests, and exit 2: a JSON
/// `{"status": "error", ...}` envelope with `--output-format json`,
/// rendered diagnostics otherwise.
fn test_error_exit(err: fastc::testrun::TestError, json: bool) -> ! {
    match (err, json) {
        (fastc::testrun::TestError::Compile { file, error }, true) => {
            let diags = fastc::diag::json::flatten_compile_error(&error, &file);
            println!(
                "{{\n  \"status\": \"error\",\n  \"file\": \"{}\",\n  \"diagnostics\": {}\n}}",
                escape_json(&file),
                fastc::diag::json::diagnostics_array_json(&diags).trim_end()
            );
        }
        (fastc::testrun::TestError::Compile { file, error }, false) => {
            eprintln!(
                "Error: {:?}",
                miette::Report::new(error.with_file_name(&file))
            );
        }
        (fastc::testrun::TestError::Other(message), true) => {
            println!(
                "{}",
                serde_json::json!({"status": "error", "message": message, "diagnostics": []})
            );
        }
        (fastc::testrun::TestError::Other(message), false) => eprintln!("error: {message}"),
    }
    std::process::exit(2);
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Parse a `--target=<triple>` value into the enum, returning a helpful
/// error pointing the user at `fastc target list` for typos.
fn parse_target_flag(triple: Option<&str>) -> Result<Option<fastc::targets::Target>> {
    match triple {
        None => Ok(None),
        Some(t) => match fastc::targets::Target::from_triple(t) {
            Some(target) => Ok(Some(target)),
            None => Err(miette::miette!(
                "unknown target `{}`. Run `fastc target list` to see supported triples.",
                t
            )),
        },
    }
}

/// The resolved C compiler invocation plan: which binary to call and any
/// args that must appear before the source file (e.g. zig's `cc`
/// subcommand + `--target=...`).
struct CcPlan {
    command: String,
    prefix_args: Vec<String>,
}

/// Resolve `(--compiler, --cc-override, --target, --dev, --release)` into
/// a concrete compiler invocation plan.
///
/// Priority (highest first):
/// 1. `--cc-override=<path>` — explicit user-supplied binary. Wins over
///    everything, including --target (we trust the user knows their toolchain
///    targets the right triple).
/// 2. `--target=<triple>` — route through `zig cc --target=...`. Errors if
///    zig isn't on PATH.
/// 3. `--compiler=<path>` — legacy explicit compiler flag, no target.
/// 4. `--dev` (and not `--release`) — auto-detect tcc on PATH.
/// 5. Default — `cc`; on Windows the first of `cl`, `clang-cl`, `clang`,
///    `gcc` on PATH ([`fastc::build::default_c_compiler`]).
fn plan_cc_invocation(
    explicit_compiler: Option<&str>,
    cc_override: Option<&str>,
    target: Option<fastc::targets::Target>,
    dev: bool,
    release: bool,
) -> Result<CcPlan> {
    if cc_override.is_some() || target.is_some() {
        let resolved = fastc::targets::resolve_target_compiler(target, cc_override)
            .map_err(|e| miette::miette!("{}", e))?;
        return Ok(CcPlan {
            command: resolved.command,
            prefix_args: resolved.extra_args,
        });
    }
    if let Some(c) = explicit_compiler {
        return Ok(CcPlan {
            command: c.to_string(),
            prefix_args: vec![],
        });
    }
    let default = fastc::build::default_c_compiler();
    let command = if dev && !release {
        fastc::build::detect_dev_compiler(&default)
    } else {
        default
    };
    Ok(CcPlan {
        command,
        prefix_args: vec![],
    })
}

/// Split `fastc add`'s URL and `--path` into the repository URL and the
/// package's subdirectory: `<url>#<dir>` and `--path <dir>` both name
/// one (and must agree when both are given). The subdirectory is checked
/// with [`fastc::deps::validate_subdir`].
fn split_add_source(url: &str, path: Option<&str>) -> Result<(String, Option<String>)> {
    let (repo, fragment) = match url.split_once('#') {
        Some((repo, frag)) => (repo, Some(frag)),
        None => (url, None),
    };
    let subdir = match (fragment, path) {
        (Some(f), Some(p)) if f.trim_end_matches('/') != p.trim_end_matches('/') => {
            return Err(miette::miette!(
                "the URL names directory `{}` (after `#`) but --path names `{}`; give one",
                f,
                p
            ));
        }
        (Some(f), _) => Some(f),
        (None, p) => p,
    };
    let subdir = subdir
        .map(fastc::deps::validate_subdir)
        .transpose()
        .map_err(|e| miette::miette!("{}", e))?;
    Ok((repo.to_string(), subdir))
}

/// Implements `fastc add <url>` — fetches a candidate dependency,
/// surfaces its capability surface, prompts the user, and appends
/// the entry to `fastc.toml` + records the content hash in
/// `fastc.lock`.
///
/// This is intentionally a "transparent prompt" flow, not a silent
/// installer. The point of fastC's supply-chain story is that the
/// user sees what they're authorizing before any of the dep's code
/// runs (and remember: fastC dep code cannot run at install time
/// because there is no build.rs equivalent — the worst a malicious
/// dep can do is be incorrect after you import it).
fn run_add(
    url: &str,
    path: Option<&str>,
    rev: Option<&str>,
    name_override: Option<&str>,
    yes: bool,
    entry: Option<&package_index::Entry>,
) -> Result<()> {
    use fastc::deps::{Cache, Dependency, Fetcher, GitVersion, Manifest};
    use std::io::Write;

    if let Some(name) = name_override {
        fastc::deps::validate_dependency_name(name).map_err(|e| miette::miette!("{e}"))?;
    }
    let (url, path, rev) = match entry {
        Some(p) => (p.url.as_str(), p.subdir.as_deref(), Some(p.rev.as_str())),
        None => (url, path, rev),
    };
    let (url, subdir) = split_add_source(url, path)?;
    let url = url.as_str();

    let cwd = std::env::current_dir().into_diagnostic()?;
    let manifest_path = Manifest::find(&cwd)
        .ok_or_else(|| miette::miette!("no fastc.toml found in current directory or parents"))?;
    let project_root = manifest_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| cwd.clone());

    match &subdir {
        Some(sub) => eprintln!("Adding dependency from {} (directory {})", url, sub),
        None => eprintln!("Adding dependency from {}", url),
    }

    // 1. Fetch into the shared cache.
    let cache =
        Cache::new().ok_or_else(|| miette::miette!("failed to locate fastc cache directory"))?;
    let fetcher = Fetcher::with_cache(cache);
    let probe_name = name_override.unwrap_or("__probe");
    let probe_version = GitVersion {
        rev: rev.map(|r| r.to_string()),
        ..Default::default()
    };
    let probe_dep = Dependency::Git {
        git: url.to_string(),
        version: probe_version,
        subdir: subdir.clone(),
        sha256: None,
        sigstore: None,
    };
    let path = fetcher
        .fetch(probe_name, &probe_dep)
        .map_err(|e| miette::miette!("fetch failed: {}", e))?;
    eprintln!("  fetched to {}", path.display());

    let resolved_rev = match rev {
        Some(r) => r.to_string(),
        None => Fetcher::head_commit(&Fetcher::checkout_root(&path, subdir.as_deref()))
            .map_err(|e| miette::miette!("couldn't resolve HEAD commit: {}", e))?,
    };

    // 2. Compute content hash (of the package's subtree only, for a
    //    package in a subdirectory).
    let sha = fastc::deps::hash_tree(&path)
        .map_err(|e| miette::miette!("hashing dep tree failed: {}", e))?;

    // 3. Probe the dep's own manifest for its name / version.
    let dep_manifest = path.join("fastc.toml");
    if !dep_manifest.exists() {
        return Err(miette::miette!(
            "the fetched dependency at {} has no fastc.toml — refusing to add",
            path.display()
        ));
    }
    let dep_mf = Manifest::load(&dep_manifest)
        .map_err(|e| miette::miette!("invalid dep manifest: {}", e))?;
    let dep_name = name_override
        .map(|s| s.to_string())
        .unwrap_or_else(|| dep_mf.package.name.clone());

    fastc::deps::validate_dependency_name(&dep_name).map_err(|e| miette::miette!("{e}"))?;

    // 4. Scan capability surface.
    let caps = scan_capabilities(&path);

    if let Some(entry) = entry {
        let head = Fetcher::head_commit(&Fetcher::checkout_root(&path, subdir.as_deref()))
            .map_err(|e| miette::miette!("cannot verify indexed revision: {e}"))?;
        if head != entry.rev {
            miette::bail!("indexed revision mismatch");
        }
        entry.verify(&path, &dep_mf, &sha, &caps)?;
    }
    // 5. Print summary.
    eprintln!();
    eprintln!(
        "  package: {} {}",
        dep_mf.package.name, dep_mf.package.version
    );
    eprintln!("  git:     {}", url);
    if let Some(sub) = &subdir {
        eprintln!("  subdir:  {}", sub);
    }
    eprintln!("  rev:     {}", resolved_rev);
    eprintln!("  sha256:  {}", sha);
    eprintln!("  caps:    {}", format_capabilities(&caps));
    // A dependency that wraps a C library links it into your program.
    if !dep_mf.build.link_libs.is_empty() {
        eprintln!("  links:   {}", dep_mf.build.link_libs.join(", "));
        if let Some(bad) = dep_mf
            .build
            .link_libs
            .iter()
            .find(|l| !fastc::build::is_valid_link_lib(l))
        {
            return Err(miette::miette!(
                "the dependency's `[build] link_libs` entry {:?} is not a library name; \
                refusing to add",
                bad
            ));
        }
    }
    if !dep_mf.build.include_dirs.is_empty() {
        eprintln!("  headers: {}", dep_mf.build.include_dirs.join(", "));
        if let Some(bad) = dep_mf
            .build
            .include_dirs
            .iter()
            .find(|d| !fastc::build::is_valid_include_dir(d, true))
        {
            return Err(miette::miette!(
                "the dependency's `[build] include_dirs` entry {:?} is not a relative path \
                inside the dependency; refusing to add",
                bad
            ));
        }
    }
    eprintln!();

    // 6. The same source may already be a dependency (#411): then
    //    report it, or re-pin that entry in place. A second entry
    //    under the same key would make fastc.toml unparseable.
    let current = Manifest::load(&manifest_path)
        .map_err(|e| miette::miette!("cannot read {}: {}", manifest_path.display(), e))?;
    let repin_key = match existing_dep(
        &current,
        &dep_name,
        name_override.is_some(),
        url,
        subdir.as_deref(),
        &resolved_rev,
        &sha,
    ) {
        ExistingDep::New => None,
        ExistingDep::Same { key } => {
            eprintln!(
                "`{}` is already a dependency at this rev and sha256. Nothing changed.",
                key
            );
            note_other_name(&key, name_override);
            return Ok(());
        }
        ExistingDep::NameTaken { source } => {
            miette::bail!(
                "fastc.toml already has a dependency named `{}`, from {}. \
                Nothing changed. Choose another name with `--name <name>`, \
                or remove the existing entry first.",
                dep_name,
                source
            );
        }
        ExistingDep::Repin { key, changes } => {
            eprintln!("`{}` is already a dependency, pinned differently:", key);
            for (field, old, new) in &changes {
                eprintln!("  {:<8} {} -> {}", format!("{field}:"), old, new);
            }
            eprintln!();
            Some(key)
        }
        ExistingDep::Alongside { key } => {
            eprintln!(
                "  `{}` comes from the same source at another pin and stays as it is; \
                this adds `{}` as a separate dependency.",
                key, dep_name
            );
            eprintln!();
            None
        }
        ExistingDep::Ambiguous { keys } => {
            let keys: Vec<String> = keys.iter().map(|k| format!("`{k}`")).collect();
            miette::bail!(
                "{} all come from this source, pinned differently. Nothing changed. \
                Say which one to update with `--name <name>`.",
                keys.join(", ")
            );
        }
    };

    if caps
        .iter()
        .any(|c| c == "CapNetConnect" || c == "CapProcSpawn" || c == "CapFsWrite")
    {
        eprintln!(
            "  ⚠ this dependency declares high-impact capabilities. \
            Review its source before approving."
        );
    }

    // 7. Prompt.
    if !yes {
        match &repin_key {
            Some(key) => eprint!("Update `{}` in fastc.toml? [y/N] ", key),
            None => eprint!("Add `{}` to fastc.toml? [y/N] ", dep_name),
        }
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).into_diagnostic()?;
        let trimmed = answer.trim().to_ascii_lowercase();
        if trimmed != "y" && trimmed != "yes" {
            eprintln!("Aborted. Nothing changed.");
            return Ok(());
        }
    }

    // 8. Write fastc.toml: re-pin the existing entry, or append a new one.
    let import_name = match &repin_key {
        Some(key) => {
            repin_dep_in_manifest(&manifest_path, key, &resolved_rev, &sha)
                .map_err(|e| miette::miette!("failed to update fastc.toml: {}", e))?;
            key.as_str()
        }
        None => {
            append_dep_to_manifest(
                &manifest_path,
                &dep_name,
                url,
                subdir.as_deref(),
                &resolved_rev,
                &sha,
            )
            .map_err(|e| miette::miette!("failed to update fastc.toml: {}", e))?;
            dep_name.as_str()
        }
    };
    eprintln!("Updated {}", manifest_path.display());
    eprintln!(
        "Import it with `mod {};`",
        fastc::deps::dep_module_name(import_name)
    );

    // 9. Update the lockfile via BuildContext::lock_dependencies so
    //    every dep (including the new one) ends up anchored. A locked
    //    commit wins over the manifest's, so a re-pinned entry's old
    //    lock record goes first.
    if let Some(key) = &repin_key {
        let lock_path = project_root.join("fastc.lock");
        if lock_path.exists() {
            let mut lock = fastc::deps::Lockfile::load(&lock_path)
                .map_err(|e| miette::miette!("cannot read fastc.lock: {}", e))?;
            lock.packages.retain(|p| &p.name != key);
            lock.save(&lock_path)
                .map_err(|e| miette::miette!("cannot write fastc.lock: {}", e))?;
        }
    }
    let mut ctx = fastc::BuildContext::new(&project_root).map_err(build_report)?;
    ctx.lock_dependencies(false).map_err(build_report)?;

    Ok(())
}

/// A pin field that a re-pin changes: `(field, old, new)`.
type PinChange = (&'static str, String, String);

/// What `fastc add` finds in fastc.toml for the dependency it is adding.
#[derive(Debug, PartialEq)]
enum ExistingDep {
    /// Neither the name nor the source is in fastc.toml yet.
    New,
    /// The same source, pinned to the same commit (and hash): nothing to do.
    Same { key: String },
    /// The same source under `key`, pinned differently. `changes` lists
    /// each pin field that differs as `(field, old, new)`.
    Repin {
        key: String,
        changes: Vec<PinChange>,
    },
    /// The same source is already there under `key` at another pin, and
    /// `--name` asked for a second, separate entry under a free name.
    Alongside { key: String },
    /// Several entries come from this source; `--name` must say which.
    Ambiguous { keys: Vec<String> },
    /// The name is taken by a dependency from another source.
    NameTaken { source: String },
}

/// Compare a dependency about to be added (`name`, from `url` and
/// `subdir`, at `rev` with tree hash `sha256`) with the dependencies
/// already in `manifest`. A dependency's identity is its source, the
/// repository URL plus the package directory, not its key, so the same
/// source under another key is still found (#411). `explicit_name` is
/// whether `name` came from `--name`: only then may the same source get
/// a second entry, at another pin, under a new key.
fn existing_dep(
    manifest: &fastc::deps::Manifest,
    name: &str,
    explicit_name: bool,
    url: &str,
    subdir: Option<&str>,
    rev: &str,
    sha256: &str,
) -> ExistingDep {
    use fastc::deps::Dependency;
    let mut keys: Vec<&String> = manifest.dependencies.keys().collect();
    // The entry named `name` first, then the rest in a stable order.
    keys.sort_by_key(|k| (k.as_str() != name, k.as_str()));
    let mut matches: Vec<(String, Vec<PinChange>)> = Vec::new();
    for key in keys {
        let Dependency::Git {
            git,
            version,
            subdir: dep_subdir,
            sha256: dep_sha,
            ..
        } = &manifest.dependencies[key]
        else {
            continue;
        };
        let dep_subdir = dep_subdir
            .as_deref()
            .map(|s| fastc::deps::validate_subdir(s).unwrap_or_else(|_| s.to_string()));
        if !same_git_source(git, url) || dep_subdir.as_deref() != subdir {
            continue;
        }
        let none = || "(none)".to_string();
        let mut changes = Vec::new();
        if let Some(tag) = &version.tag {
            changes.push(("tag", tag.clone(), "(removed)".to_string()));
        }
        if let Some(branch) = &version.branch {
            changes.push(("branch", branch.clone(), "(removed)".to_string()));
        }
        if version.rev.as_deref() != Some(rev) {
            changes.push((
                "rev",
                version.rev.clone().unwrap_or_else(none),
                rev.to_string(),
            ));
        }
        // An entry without a hash at the same rev is the same pin: the
        // lockfile carries the hash.
        if dep_sha.as_deref().is_some_and(|s| s != sha256) {
            changes.push((
                "sha256",
                dep_sha.clone().unwrap_or_else(none),
                sha256.to_string(),
            ));
        }
        matches.push((key.clone(), changes));
    }
    // Already there at this pin, under whatever name.
    if let Some((key, _)) = matches.iter().find(|(_, c)| c.is_empty()) {
        return ExistingDep::Same { key: key.clone() };
    }
    // There at another pin: re-pin the entry that has this name, or the
    // only entry from this source unless `--name` asked for a new one.
    let first_key = matches.first().map(|(k, _)| k.clone());
    let mut matches = matches.into_iter();
    match (matches.next(), matches.next()) {
        (Some((key, changes)), _) if key == name => {
            return ExistingDep::Repin { key, changes };
        }
        (Some((key, changes)), None) if !explicit_name => {
            return ExistingDep::Repin { key, changes };
        }
        (Some((first, _)), Some((second, _))) if !explicit_name => {
            let mut keys = vec![first, second];
            keys.extend(matches.map(|(k, _)| k));
            return ExistingDep::Ambiguous { keys };
        }
        _ => {}
    }
    match manifest.dependencies.get(name) {
        Some(Dependency::Git { git, subdir, .. }) => ExistingDep::NameTaken {
            source: match subdir {
                Some(sub) => format!("{} (directory {})", git, sub),
                None => git.clone(),
            },
        },
        Some(Dependency::Path { path }) => ExistingDep::NameTaken {
            source: format!("path {}", path),
        },
        None => match first_key {
            Some(key) => ExistingDep::Alongside { key },
            None => ExistingDep::New,
        },
    }
}

/// Whether two git URLs name the same repository: equal up to trailing
/// slashes and, for a remote URL, a trailing `.git`. Local paths and
/// `file://` URLs compare exactly, since `repo` and `repo.git` can be
/// two different directories.
fn same_git_source(a: &str, b: &str) -> bool {
    fn normalize(url: &str) -> &str {
        let url = url.trim_end_matches('/');
        let remote = if url.contains("://") {
            !url.starts_with("file://")
        } else {
            // scp-like `git@host:owner/repo`
            url.contains('@') && url.contains(':')
        };
        if remote {
            url.strip_suffix(".git").unwrap_or(url)
        } else {
            url
        }
    }
    normalize(a) == normalize(b)
}

/// After `fastc add` finds the dependency, at the same pin, under another
/// key, say that it did not add it again under the `--name` it was given.
fn note_other_name(key: &str, name_override: Option<&str>) {
    if let Some(name) = name_override.filter(|n| *n != key) {
        eprintln!(
            "  (not adding it again as `{}`: rename the key in fastc.toml to change its name)",
            name
        );
    }
}

/// Re-pin dependency `key` of fastc.toml to `rev` and `sha256` in place:
/// set both, drop any `tag` or `branch`, and keep the rest of the file
/// (comments, layout, other keys of the entry) as it was.
fn repin_dep_in_manifest(
    path: &std::path::Path,
    key: &str,
    rev: &str,
    sha256: &str,
) -> std::result::Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let entry = doc
        .get_mut("dependencies")
        .and_then(|deps| deps.get_mut(key))
        .and_then(|dep| dep.as_table_like_mut())
        .ok_or_else(|| format!("no `[dependencies]` entry `{key}`"))?;
    entry.remove("tag");
    entry.remove("branch");
    for (field, value) in [("rev", rev), ("sha256", sha256)] {
        match entry.get_mut(field).and_then(|item| item.as_value_mut()) {
            // Replace the value, keeping the spacing around it.
            Some(old) => {
                let decor = old.decor().clone();
                *old = toml_edit::Value::from(value);
                *old.decor_mut() = decor;
            }
            None => {
                entry.insert(field, toml_edit::value(value));
            }
        }
    }
    std::fs::write(path, doc.to_string()).map_err(|e| e.to_string())
}

/// Walk every `.fc` file under `root` and collect the set of `Cap*`
/// types that appear in `ref(Cap...)` / `mref(Cap...)` positions.
/// This is the capability surface — what the dep can do once you've
/// passed it the right tokens.
///
/// Intentionally a string-level scan rather than full parsing: it's
/// fast, works on any dep regardless of compile errors, and the
/// false-positive shape (a comment that happens to mention `CapX`)
/// errs toward over-warning, which is the safer default for a
/// supply-chain prompt.
fn scan_capabilities(root: &std::path::Path) -> Vec<String> {
    use std::collections::BTreeSet;
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<std::path::PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name == ".git" || name == "target" || name == "build" {
                    continue;
                }
                stack.push(path);
                continue;
            }
            if !name.ends_with(".fc") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for cap in extract_caps_from_text(&text) {
                found.insert(cap);
            }
        }
    }
    found.into_iter().collect()
}

fn extract_caps_from_text(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if &bytes[i..i + 3] == b"Cap" {
            // Must be a token start: preceded by non-identifier byte.
            let prev_ok = i == 0 || !is_ident_byte(bytes[i - 1]);
            if !prev_ok {
                i += 1;
                continue;
            }
            let mut j = i + 3;
            while j < bytes.len() && is_ident_byte(bytes[j]) {
                j += 1;
            }
            if j > i + 3
                && let Ok(s) = std::str::from_utf8(&bytes[i..j])
            {
                out.push(s.to_string());
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn format_capabilities(caps: &[String]) -> String {
    if caps.is_empty() {
        return "(none declared)".to_string();
    }
    caps.join(", ")
}

/// Append a new `[dependencies]` entry to fastc.toml. Preserves the
/// file's existing content exactly; just adds the new line under
/// the `[dependencies]` table (creating the table if absent).
///
/// We don't use a TOML serializer here on purpose — `toml`'s
/// serializer rewrites the whole file and would clobber comments,
/// formatting, and field ordering. A line-level append is enough
/// for what `fastc add` needs to do; richer edits live in a future
/// `fastc edit` command if it's ever needed.
fn append_dep_to_manifest(
    path: &std::path::Path,
    name: &str,
    url: &str,
    subdir: Option<&str>,
    rev: &str,
    sha256: &str,
) -> std::io::Result<()> {
    let existing = std::fs::read_to_string(path)?;
    let subdir = subdir
        .map(|s| format!(", subdir = \"{}\"", s))
        .unwrap_or_default();
    let entry = format!(
        "{} = {{ git = \"{}\"{}, rev = \"{}\", sha256 = \"{}\" }}\n",
        name, url, subdir, rev, sha256
    );

    let mut out = String::new();
    let mut inserted = false;
    let mut in_deps_section = false;
    let mut deps_section_end: Option<usize> = None;
    for (idx, line) in existing.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_deps_section && deps_section_end.is_none() {
                deps_section_end = Some(idx);
            }
            in_deps_section = trimmed == "[dependencies]";
        }
        out.push_str(line);
        out.push('\n');
    }
    if in_deps_section && deps_section_end.is_none() {
        // [dependencies] is the last section; append at the end.
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&entry);
        inserted = true;
    } else if let Some(_end_idx) = deps_section_end {
        // [dependencies] was followed by another section. Reconstruct
        // with the new entry inserted at the section's end.
        let mut rebuilt = String::new();
        let mut in_deps = false;
        for line in existing.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                if in_deps {
                    if !rebuilt.ends_with("\n\n") {
                        rebuilt.push('\n');
                    }
                    rebuilt.push_str(&entry);
                    in_deps = false;
                }
                if trimmed == "[dependencies]" {
                    in_deps = true;
                }
            }
            rebuilt.push_str(line);
            rebuilt.push('\n');
        }
        out = rebuilt;
        inserted = true;
    }
    if !inserted {
        // No [dependencies] table yet — append one.
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\n[dependencies]\n");
        out.push_str(&entry);
    }

    std::fs::write(path, out)
}

/// Write the active `TimingReport` to `dest`. `None` writes JSON to stderr;
/// `Some(path)` writes to that file, creating parent directories as needed.
fn emit_timing(dest: Option<&std::path::Path>) -> Result<()> {
    let Some(report) = fastc::timing::take() else {
        return Ok(());
    };
    let json = report.to_json();
    match dest {
        None => eprintln!("{}", json),
        Some(path) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).into_diagnostic()?;
            }
            std::fs::write(path, &json).into_diagnostic()?;
            eprintln!("Timing report written to {}", path.display());
        }
    }
    Ok(())
}

/// `fastc context` — markdown summary of every `pub` item across the
/// project. Optimized for AI context windows: signatures only, no
/// bodies. Each module section lists its functions, structs, traits,
/// and constants in source order with their full signature and
/// annotation surface.
fn print_context_markdown(file: &fastc::ast::File, module_filter: Option<&str>) {
    print!("{}", context_to_markdown(file, module_filter));
}

fn walk_for_context_md(
    items: &[fastc::ast::Item],
    path: Option<&str>,
    filter: Option<&str>,
    out: &mut String,
) {
    use std::fmt::Write;
    let mut emitted_header = false;
    for item in items {
        match item {
            fastc::ast::Item::Mod(m) => {
                let nested = match path {
                    Some(p) => format!("{}::{}", p, m.name),
                    None => m.name.clone(),
                };
                if let Some(body) = &m.body {
                    walk_for_context_md(body, Some(&nested), filter, out);
                }
            }
            fastc::ast::Item::Fn(f) => {
                if !filter_match(path, filter) {
                    continue;
                }
                if !emitted_header {
                    if !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    let _ = writeln!(out, "## Module `{}`\n", path.unwrap_or("(root)"));
                    emitted_header = true;
                }
                let params = f
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, type_to_string(&p.ty)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(
                    out,
                    "- `fn {}({}) -> {}`",
                    f.name,
                    params,
                    type_to_string(&f.return_type)
                );
                for a in &f.annotations {
                    let _ = writeln!(out, "  - @{}", a);
                }
                if let Some(p) = &f.purity {
                    let _ = writeln!(out, "  - @purity({:?})", p);
                }
                if let Some(p) = &f.panics {
                    let _ = writeln!(out, "  - @panics({:?})", p);
                }
                if let Some(c) = &f.complexity {
                    let _ = writeln!(out, "  - @complexity({})", bigo_to_string(c));
                }
                for r in &f.requires {
                    let _ = writeln!(out, "  - @requires({})", fastc::fmt::expr_to_source(r));
                }
                for e in &f.ensures {
                    let _ = writeln!(out, "  - @ensures({})", fastc::fmt::expr_to_source(e));
                }
            }
            fastc::ast::Item::Struct(s) => {
                if !filter_match(path, filter) {
                    continue;
                }
                if !emitted_header {
                    if !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    let _ = writeln!(out, "## Module `{}`\n", path.unwrap_or("(root)"));
                    emitted_header = true;
                }
                let _ = writeln!(out, "- `struct {}`", s.name);
                for fld in &s.fields {
                    let _ = writeln!(out, "  - `{}: {}`", fld.name, type_to_string(&fld.ty));
                }
            }
            fastc::ast::Item::Trait(t) => {
                if !filter_match(path, filter) {
                    continue;
                }
                if !emitted_header {
                    if !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    let _ = writeln!(out, "## Module `{}`\n", path.unwrap_or("(root)"));
                    emitted_header = true;
                }
                let _ = writeln!(out, "- `trait {}` ({} methods)", t.name, t.methods.len());
            }
            _ => {}
        }
    }
}

fn filter_match(path: Option<&str>, filter: Option<&str>) -> bool {
    match (path, filter) {
        (_, None) => true,
        (Some(p), Some(f)) => p == f || p.starts_with(&format!("{}::", f)),
        (None, Some(_)) => false,
    }
}

/// `fastc context --format=json` — same surface, JSON shape that
/// mirrors `fastc explain` so MCP / agent tooling can consume it
/// uniformly.
fn print_context_json(file: &fastc::ast::File, _filter: Option<&str>) {
    // For now, JSON form is just the same as explain. The schema is
    // additive — future revisions may split functions / structs /
    // traits / constants into distinct arrays.
    print_explain_json(file);
}

fn collect_pub_fns(items: &[fastc::ast::Item]) -> Vec<(String, &fastc::ast::FnDecl)> {
    let mut out = Vec::new();
    collect_pub_fns_inner(items, None, &mut out);
    out
}

fn collect_pub_fns_inner<'a>(
    items: &'a [fastc::ast::Item],
    path: Option<&str>,
    out: &mut Vec<(String, &'a fastc::ast::FnDecl)>,
) {
    for item in items {
        match item {
            fastc::ast::Item::Fn(f) => {
                let key = match path {
                    Some(p) => format!("{}::{}", p, f.name),
                    None => f.name.clone(),
                };
                out.push((key, f));
            }
            fastc::ast::Item::Mod(m) => {
                if let Some(body) = &m.body {
                    let nested = match path {
                        Some(p) => format!("{}::{}", p, m.name),
                        None => m.name.clone(),
                    };
                    collect_pub_fns_inner(body, Some(&nested), out);
                }
            }
            _ => {}
        }
    }
}

fn fn_signature_summary(f: &fastc::ast::FnDecl) -> String {
    let params = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, type_to_string(&p.ty)))
        .collect::<Vec<_>>()
        .join(", ");
    let purity = match &f.purity {
        Some(p) => format!(" @purity({:?})", p),
        None => String::new(),
    };
    let panics = match &f.panics {
        Some(p) => format!(" @panics({:?})", p),
        None => String::new(),
    };
    format!(
        "fn {}({}) -> {}{}{}",
        f.name,
        params,
        type_to_string(&f.return_type),
        purity,
        panics
    )
}

/// The C side of the FFI boundary of Pancake output `pnk`: `<stem>_ffi.c`
/// next to it.
fn pancake_ffi_path(pnk: &std::path::Path) -> std::path::PathBuf {
    let stem = pnk
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "main".into());
    pnk.with_file_name(format!("{}_ffi.c", stem))
}
