//! Project scaffolding for FastC
//!
//! This module provides functionality to create new FastC projects
//! with appropriate directory structure and build files.

mod templates;

use miette::{IntoDiagnostic, Result, bail};
use std::fs;
use std::path::Path;

/// Type of project to create
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectType {
    /// A binary application with main.fc
    Binary,
    /// A library with lib.fc
    Library,
    /// An FFI wrapper library with header generation
    FfiWrapper,
}

impl std::str::FromStr for ProjectType {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "binary" | "bin" => Ok(ProjectType::Binary),
            "library" | "lib" => Ok(ProjectType::Library),
            "ffi-wrapper" | "ffi" => Ok(ProjectType::FfiWrapper),
            _ => Err(format!(
                "Unknown project type: '{}'. Use 'binary', 'library', or 'ffi-wrapper'.",
                s
            )),
        }
    }
}

impl std::fmt::Display for ProjectType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectType::Binary => write!(f, "binary"),
            ProjectType::Library => write!(f, "library"),
            ProjectType::FfiWrapper => write!(f, "ffi-wrapper"),
        }
    }
}

/// A starter program for `fastc new --template` (since 1.6): each passes
/// `fastc verify --level V3` as written, in a shape agents and people
/// write most (#281): a parser with a cursor, an out-parameter, a state
/// struct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeTemplate {
    /// A parser over `ref(Vec[u8])` with a cursor.
    Parser,
    /// A function writing to an `mref(Vec[u8])` out-parameter.
    OutParam,
    /// A state struct and a transition function.
    StateMachine,
}

impl CodeTemplate {
    /// Every template.
    pub const ALL: [CodeTemplate; 3] = [
        CodeTemplate::Parser,
        CodeTemplate::OutParam,
        CodeTemplate::StateMachine,
    ];

    /// The `--template` value.
    pub fn name(self) -> &'static str {
        match self {
            CodeTemplate::Parser => "parser",
            CodeTemplate::OutParam => "out-param",
            CodeTemplate::StateMachine => "state-machine",
        }
    }

    /// The program (`src/main.fc`).
    pub fn source(self) -> &'static str {
        match self {
            CodeTemplate::Parser => include_str!("code/parser.fc"),
            CodeTemplate::OutParam => include_str!("code/out_param.fc"),
            CodeTemplate::StateMachine => include_str!("code/state_machine.fc"),
        }
    }
}

/// Build system template to use
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildTemplate {
    /// GNU Make
    Make,
    /// CMake
    CMake,
    /// Meson
    Meson,
}

impl std::str::FromStr for BuildTemplate {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "make" => Ok(BuildTemplate::Make),
            "cmake" => Ok(BuildTemplate::CMake),
            "meson" => Ok(BuildTemplate::Meson),
            _ => Err(format!(
                "Unknown build template: '{}'. Use 'make', 'cmake', or 'meson'.",
                s
            )),
        }
    }
}

impl std::fmt::Display for BuildTemplate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildTemplate::Make => write!(f, "make"),
            BuildTemplate::CMake => write!(f, "cmake"),
            BuildTemplate::Meson => write!(f, "meson"),
        }
    }
}

/// Create a new FastC project
pub fn create_project(
    name: &str,
    path: &Path,
    project_type: ProjectType,
    build_template: BuildTemplate,
) -> Result<()> {
    // Validate project name
    if name.is_empty() {
        bail!("Project name cannot be empty");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        bail!("Project name must contain only alphanumeric characters, underscores, and hyphens");
    }

    // Create project directory
    let project_dir = path.join(name);
    if project_dir.exists() {
        bail!("Directory '{}' already exists", project_dir.display());
    }

    fs::create_dir_all(&project_dir).into_diagnostic()?;

    // Create subdirectories
    fs::create_dir_all(project_dir.join("src")).into_diagnostic()?;

    if project_type == ProjectType::FfiWrapper {
        fs::create_dir_all(project_dir.join("include")).into_diagnostic()?;
    }

    // Write files
    write_manifest(&project_dir, name, project_type)?;
    write_source_files(&project_dir, name, project_type)?;
    write_build_files(&project_dir, name, project_type, build_template)?;
    write_gitignore(&project_dir)?;
    write_readme(&project_dir, name, project_type, build_template)?;
    write_agents_md(&project_dir, name, project_type)?;

    eprintln!(
        "Created {} project '{}' at {}",
        project_type,
        name,
        project_dir.display()
    );
    eprintln!();
    eprintln!("To get started:");
    eprintln!("  cd {}", name);
    print_next_steps(project_type, build_template);

    Ok(())
}

/// What `fastc new` / `fastc init` write for coding agents besides
/// AGENTS.md (since 1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentFiles {
    /// The fastC skill, in `.claude/skills/fastc/` (Claude Code) and
    /// `.agents/skills/fastc/` (the Agent Skills layout Codex and others read).
    pub skill: bool,
    /// CLAUDE.md, which Claude Code loads on its own (it does not read AGENTS.md).
    pub claude_md: bool,
    /// `.claude/settings.json` allowing `fastc` commands (opt-in).
    pub claude_permissions: bool,
}

impl Default for AgentFiles {
    fn default() -> Self {
        Self {
            skill: true,
            claude_md: true,
            claude_permissions: false,
        }
    }
}

/// Write the agent files `which` selects into `project_dir`. Existing
/// CLAUDE.md and `.claude/settings.json` are kept; the skill is
/// (re)installed, so it matches this compiler.
pub fn write_agent_files(project_dir: &Path, which: AgentFiles) -> Result<()> {
    let manifest = fs::read_to_string(project_dir.join("fastc.toml")).unwrap_or_default();
    let project_type =
        if project_dir.join("src/main.fc").exists() || manifest.contains("\"binary\"") {
            ProjectType::Binary
        } else {
            ProjectType::Library
        };
    let name = project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project");
    if which.skill {
        for dir in [".claude/skills/fastc", ".agents/skills/fastc"] {
            crate::guide::install_skill(&project_dir.join(dir)).into_diagnostic()?;
        }
    }
    if which.claude_md && !project_dir.join("CLAUDE.md").exists() {
        fs::write(
            project_dir.join("CLAUDE.md"),
            templates::claude_md(name, project_type),
        )
        .into_diagnostic()?;
    }
    if which.claude_permissions {
        let path = project_dir.join(".claude/settings.json");
        if path.exists() {
            eprintln!(
                "Kept the existing .claude/settings.json; to let Claude Code run fastc, add \
                 \"Bash(fastc *)\" to permissions.allow and \"Bash(fastc spec approve*)\" to \
                 permissions.deny"
            );
        } else {
            fs::create_dir_all(project_dir.join(".claude")).into_diagnostic()?;
            fs::write(&path, templates::claude_settings()).into_diagnostic()?;
        }
    }
    if which.skill || which.claude_md {
        eprintln!(
            "Agent files: AGENTS.md, CLAUDE.md and the fastC skill in .claude/skills/fastc and \
             .agents/skills/fastc (`--no-agent-files` to skip). Agents start with `fastc guide`."
        );
    }
    Ok(())
}

/// Add an example spec file to a new project (`fastc new --specs`, #24):
/// `specs/clamp.fcs` with one `spec fn`, `src/clamp.fc` implementing it,
/// a `mod clamp;` in the entry file, and a `specs.lock` approving the
/// example (the person running `fastc new` is its author). Since 1.6 it
/// also writes the gate the docs describe: `[verification]` (V3) and
/// `[specs]` in fastc.toml, approved in specs.lock, a CI workflow running
/// `fastc verify --level V3` and the spec checks, and CODEOWNERS for the
/// specification ([`add_spec_gate`]).
pub fn add_specs(project_dir: &Path, project_type: ProjectType) -> Result<()> {
    fs::create_dir_all(project_dir.join("specs")).into_diagnostic()?;
    fs::write(project_dir.join("specs/clamp.fcs"), templates::clamp_fcs()).into_diagnostic()?;
    fs::write(project_dir.join("src/clamp.fc"), templates::clamp_fc()).into_diagnostic()?;
    let entry = match project_type {
        ProjectType::Binary => project_dir.join("src/main.fc"),
        ProjectType::Library | ProjectType::FfiWrapper => project_dir.join("src/lib.fc"),
    };
    let text = fs::read_to_string(&entry).into_diagnostic()?;
    let text = match project_type {
        ProjectType::Binary => templates::with_clamp_main(&text),
        _ => templates::with_clamp_mod(&text),
    };
    fs::write(&entry, text).into_diagnostic()?;
    let written = add_spec_gate(project_dir)?;
    let specs = crate::specfile::SpecSet::load_detached(project_dir)
        .map_err(|e| miette::miette!("{}", crate::specgate::render_error(&e)))?;
    // The example and the gate's settings, approved by whoever ran
    // `fastc new` (as `fastc spec approve` would record them).
    let cfg = crate::deps::Manifest::load(&project_dir.join("fastc.toml"))
        .map(|m| m.specs)
        .unwrap_or_default();
    let report = crate::specgate::gate_report(project_dir, None, &specs, false, &cfg)
        .map_err(|e| miette::miette!("{}", e))?;
    crate::specgate::Lock::default()
        .approve(&specs, &report, &[])
        .map_err(|e| miette::miette!("{}", e))?
        .write(project_dir)
        .map_err(|e| miette::miette!("{}", e))?;
    eprintln!("Added specs/clamp.fcs (a spec), src/clamp.fc (its implementation) and specs.lock.");
    if !written.is_empty() {
        eprintln!(
            "Added the spec gate: {}. Replace @OWNER in .github/CODEOWNERS and make the \
             `specs` job a required check.",
            written.join(", ")
        );
    }
    eprintln!("  fastc spec check   # every spec implemented, met and approved");
    Ok(())
}

/// The gate around the specs (since 1.6): `[verification]` and `[specs]`
/// in fastc.toml (unless it has them), `.github/workflows/specs.yml` and
/// `.github/CODEOWNERS` (unless they exist). Returns what it wrote.
pub fn add_spec_gate(project_dir: &Path) -> Result<Vec<String>> {
    let mut written = Vec::new();
    let manifest_path = project_dir.join("fastc.toml");
    let manifest = fs::read_to_string(&manifest_path).into_diagnostic()?;
    let has_table = |t: &str| manifest.lines().any(|l| l.trim() == t);
    if !has_table("[verification]") && !has_table("[specs]") {
        let mut text = manifest;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&templates::gate_manifest());
        fs::write(&manifest_path, text).into_diagnostic()?;
        written.push("[verification] and [specs] in fastc.toml".to_string());
    }
    let version = env!("CARGO_PKG_VERSION");
    let tag = format!(
        "v{}",
        version.splitn(3, '.').take(2).collect::<Vec<_>>().join(".")
    );
    for (rel, text) in [
        (
            ".github/workflows/specs.yml",
            templates::specs_workflow(&tag),
        ),
        (".github/CODEOWNERS", templates::codeowners()),
    ] {
        let path = project_dir.join(rel);
        if path.exists() {
            continue;
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).into_diagnostic()?;
        }
        fs::write(&path, text).into_diagnostic()?;
        written.push(rel.to_string());
    }
    Ok(written)
}

/// Tell the user what to run next. `fastc run` / `fastc build` work
/// for every template; the generated build files are an alternative.
/// Add the parallel-agents guidance to a project's AGENTS.md (`fastc new
/// --parallel-agents`): one workspace per task in an agentvfs fork or a
/// git worktree, the shared proof cache, and grite for claims and
/// spec-change requests. Appends, and does nothing if the section is
/// already there. The grite part goes under grite's own `## Grite`
/// heading, unless the file already has one (`grite init` ran first), so
/// running `grite init` afterwards leaves the file as it is.
pub fn add_parallel_agents(project_dir: &Path) -> Result<()> {
    let path = project_dir.join("AGENTS.md");
    let mut text = fs::read_to_string(&path).unwrap_or_default();
    if text.contains(templates::PARALLEL_AGENTS_HEADING) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&templates::parallel_agents_md());
    if !text.contains(templates::GRITE_HEADING) {
        text.push_str(&templates::grite_md());
    }
    fs::write(&path, text).into_diagnostic()?;
    eprintln!(
        "Added parallel-agents guidance to AGENTS.md (agentvfs forks or git worktrees, grite)."
    );
    Ok(())
}

fn print_next_steps(project_type: ProjectType, build_template: BuildTemplate) {
    match project_type {
        ProjectType::Binary => eprintln!("  fastc run          # build and run"),
        _ => eprintln!("  fastc build        # compile to build/*.c"),
    }
    eprintln!(
        "  fastc check src/{}  # type-check only",
        match project_type {
            ProjectType::Binary => "main.fc",
            _ => "lib.fc",
        }
    );
    match build_template {
        BuildTemplate::Make => eprintln!("Or build with the generated Makefile: make"),
        BuildTemplate::CMake => {
            eprintln!("Or with CMake: cmake -S . -B build/cmake && cmake --build build/cmake")
        }
        BuildTemplate::Meson => {
            eprintln!("Or with Meson: meson setup build/meson && meson compile -C build/meson")
        }
    }
}

/// Initialize a FastC project in an existing directory
pub fn init_project(
    path: &Path,
    project_type: ProjectType,
    build_template: BuildTemplate,
) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project");

    // Check if already initialized
    if path.join("fastc.toml").exists() {
        bail!("Directory already contains a fastc.toml file");
    }

    // Create subdirectories if needed
    let src_dir = path.join("src");
    if !src_dir.exists() {
        fs::create_dir_all(&src_dir).into_diagnostic()?;
    }

    if project_type == ProjectType::FfiWrapper {
        let include_dir = path.join("include");
        if !include_dir.exists() {
            fs::create_dir_all(&include_dir).into_diagnostic()?;
        }
    }

    // Write files (skip if they exist)
    write_manifest(path, name, project_type)?;

    let main_file = match project_type {
        ProjectType::Binary => src_dir.join("main.fc"),
        ProjectType::Library | ProjectType::FfiWrapper => src_dir.join("lib.fc"),
    };
    if !main_file.exists() {
        write_source_files(path, name, project_type)?;
    }

    // Write build files
    write_build_files(path, name, project_type, build_template)?;

    // Write .gitignore if not present
    if !path.join(".gitignore").exists() {
        write_gitignore(path)?;
    }

    // Write README if not present
    if !path.join("README.md").exists() {
        write_readme(path, name, project_type, build_template)?;
    }

    // Write AGENTS.md if not present — gives AI agents a self-
    // describing entry point on every new fastC project.
    if !path.join("AGENTS.md").exists() {
        write_agents_md(path, name, project_type)?;
    }

    eprintln!("Initialized {} project in {}", project_type, path.display());
    eprintln!();
    eprintln!("Next:");
    print_next_steps(project_type, build_template);

    Ok(())
}

fn write_manifest(project_dir: &Path, name: &str, project_type: ProjectType) -> Result<()> {
    let content = templates::manifest(name, project_type);
    fs::write(project_dir.join("fastc.toml"), content).into_diagnostic()
}

fn write_source_files(project_dir: &Path, name: &str, project_type: ProjectType) -> Result<()> {
    let (filename, content) = match project_type {
        ProjectType::Binary => ("main.fc", templates::main_fc(name)),
        ProjectType::Library => ("lib.fc", templates::lib_fc(name)),
        ProjectType::FfiWrapper => ("lib.fc", templates::ffi_lib_fc(name)),
    };

    fs::write(project_dir.join("src").join(filename), content).into_diagnostic()
}

fn write_build_files(
    project_dir: &Path,
    name: &str,
    project_type: ProjectType,
    build_template: BuildTemplate,
) -> Result<()> {
    match build_template {
        BuildTemplate::Make => {
            let content = templates::makefile(name, project_type);
            fs::write(project_dir.join("Makefile"), content).into_diagnostic()
        }
        BuildTemplate::CMake => {
            let content = templates::cmakelists(name, project_type);
            fs::write(project_dir.join("CMakeLists.txt"), content).into_diagnostic()
        }
        BuildTemplate::Meson => {
            let content = templates::meson_build(name, project_type);
            fs::write(project_dir.join("meson.build"), content).into_diagnostic()
        }
    }
}

fn write_gitignore(project_dir: &Path) -> Result<()> {
    let content = templates::gitignore();
    fs::write(project_dir.join(".gitignore"), content).into_diagnostic()
}

fn write_readme(
    project_dir: &Path,
    name: &str,
    project_type: ProjectType,
    build_template: BuildTemplate,
) -> Result<()> {
    let content = templates::readme(name, project_type, build_template);
    fs::write(project_dir.join("README.md"), content).into_diagnostic()
}

/// Drop an `AGENTS.md` into the new project root. Documented by the
/// stage 1.6 roadmap entry; the contents are a short, self-describing
/// pointer to the agent-facing tooling (`fastc explain`, `caps.json`,
/// `discharge.json`, `fastc-mcp`) so an LLM running with this repo
/// in its context has a single canonical entry point.
fn write_agents_md(project_dir: &Path, name: &str, project_type: ProjectType) -> Result<()> {
    let content = templates::agents_md(name, project_type);
    fs::write(project_dir.join("AGENTS.md"), content).into_diagnostic()
}
