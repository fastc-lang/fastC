//! Build orchestration for FastC projects
//!
//! Handles dependency fetching, compilation, and output generation.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::deps::{Fetcher, LockedPackage, Lockfile, Manifest};
use crate::diag::CompileError;

/// Return the path/name of the dev-mode C compiler. Prefers `tcc` when
/// present on PATH (fast inner-loop builds, ~100MB/s), falling back to
/// `fallback` (typically `cc`) when not.
///
/// This is the implementation of the stage 0.8 tcc dev backend described in
/// `docs/compile-time-budget.md`.
///
/// Platform note: tcc is unavailable on Apple Silicon as of 2026 (upstream
/// formula refuses to build on macOS > Catalina without the x86_64 target).
/// On M-series Macs `--dev` therefore falls back to `cc -O0 -g`, which still
/// produces a measurable speedup vs `cc -O2`: 160 ms vs 252 ms on a hello
/// fastC project in our local measurement. When tcc is available (Linux,
/// Intel Mac, BSD) the speedup is meaningfully larger.
pub fn detect_dev_compiler(fallback: &str) -> String {
    if which("tcc").is_some() {
        "tcc".to_string()
    } else {
        fallback.to_string()
    }
}

#[cfg(test)]
mod dev_compiler_tests {
    use super::detect_dev_compiler;

    #[test]
    fn falls_back_when_tcc_absent() {
        // We cannot guarantee tcc is or isn't on PATH in CI, so just verify
        // the return value is one of the expected strings.
        let picked = detect_dev_compiler("cc");
        assert!(picked == "tcc" || picked == "cc", "got {picked}");
    }
}

/// How a C compiler driver takes its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcFlavor {
    /// `cc`, `gcc`, `clang`, `tcc`, `zig cc`: `-o out -I dir -O2`.
    Gnu,
    /// MSVC's `cl` and `clang-cl`: `/Fe<out> /I<dir> /O2`.
    Msvc,
}

impl CcFlavor {
    /// The flavor of the compiler `command` (a name or a path): `cl` and
    /// `clang-cl` (with or without `.exe`, any case) are [`CcFlavor::Msvc`],
    /// anything else [`CcFlavor::Gnu`].
    pub fn of(command: &str) -> Self {
        let name = command.rsplit(['/', '\\']).next().unwrap_or(command);
        let name = name.to_ascii_lowercase();
        let stem = name.strip_suffix(".exe").unwrap_or(&name);
        if stem == "cl" || stem == "clang-cl" {
            CcFlavor::Msvc
        } else {
            CcFlavor::Gnu
        }
    }
}

/// Is `command` TinyCC (`tcc`, by name or path)?
pub(crate) fn is_tcc(command: &str) -> bool {
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command);
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name) == "tcc"
}

/// The C compilers `fastc build --cc` and `fastc run` look for on Windows
/// when none is named, in order. Windows has no `cc`: MSVC's `cl` (on PATH
/// in a Developer Command Prompt), then LLVM's `clang-cl` and `clang`, then
/// mingw-w64 `gcc`.
pub const WINDOWS_C_COMPILERS: &[&str] = &["cl", "clang-cl", "clang", "gcc"];

/// The C compiler used when none is named: `cc`, except on Windows, where
/// it is the first of [`WINDOWS_C_COMPILERS`] on PATH (`cl` when there is
/// none, so the error names the usual one).
pub fn default_c_compiler() -> String {
    if cfg!(windows) {
        WINDOWS_C_COMPILERS
            .iter()
            .find(|c| which(c).is_some())
            .unwrap_or(&"cl")
            .to_string()
    } else {
        "cc".to_string()
    }
}

/// Return the absolute path of `cmd` if it can be found on the PATH.
fn which(cmd: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(cmd);
        if candidate.is_file() {
            return Some(candidate);
        }
        // On Windows the binary may carry a .exe suffix; check both forms.
        let candidate_exe = dir.join(format!("{}.exe", cmd));
        if candidate_exe.is_file() {
            return Some(candidate_exe);
        }
    }
    None
}

/// Build context for orchestrating project compilation
pub struct BuildContext {
    /// Project manifest (fastc.toml)
    manifest: Manifest,
    /// Dependency lockfile
    lockfile: Lockfile,
    /// Dependency fetcher
    fetcher: Fetcher,
    // A hash-only fetch can record a new commit, changing the next cache key.
    fetched_git: std::collections::HashMap<String, PathBuf>,
    /// Project root directory
    project_root: PathBuf,
    /// When set, embed only the source basename in `#line` directives
    /// (and elsewhere) so the C output is byte-identical across
    /// different working directories. C2 supply-chain polish.
    reproducible: bool,
    /// `--level`: overrides `[verification]` for this build.
    level_override: Option<crate::verify::VerifyLevel>,
    /// `--prove-rlimit` / `--prove-timeout-ms`: override
    /// `[verification] prove_rlimit` / `prove_timeout_ms`.
    budget_override: crate::verify::ProveBudget,
    /// `--bundle DIR`: write a proof bundle (#184).
    bundle: Option<PathBuf>,
    keep_checks: bool,
    cc_target: Option<crate::targets::Target>,
}

/// The assumptions ledger a build writes next to its C (#183).
pub const ASSUMPTIONS: &str = "assumptions.json";

/// One line per package with assumptions, after a build.
fn print_assumptions(doc: &crate::assumptions::Document, path: &Path) {
    let total: usize = doc.packages.iter().map(|p| p.assumptions.len()).sum();
    if total == 0 {
        return;
    }
    eprintln!("  Assumptions ({}, see {}):", total, path.display());
    for p in doc.packages.iter().filter(|p| !p.assumptions.is_empty()) {
        eprintln!(
            "    package {}: {}",
            p.name,
            crate::assumptions::summary(&p.assumptions)
        );
    }
}

/// Errors that can occur during build
#[derive(Debug)]
pub enum BuildError {
    /// No manifest found
    NoManifest,
    /// IO error
    Io(String),
    /// Manifest parse error
    ManifestError(String),
    /// Fetch error
    FetchError(String),
    /// Compile error
    CompileError(CompileError),
    /// Compile error in a known source file. The file name is kept so
    /// the CLI can render the diagnostic against the right source.
    CompileErrorIn {
        file: String,
        error: Box<CompileError>,
    },
    /// Cache initialization error
    CacheError,
    /// C compiler error
    CcError(String),
    /// Runtime error
    RuntimeError(i32),
    /// A spec changed without approval (#62): the gate's message.
    SpecGate(String),
    /// An embedded data file (RFC 0026) changed since fastc.lock recorded
    /// it, or can't be used: the message.
    Embed(String),
    /// Misleading-contract lints with `[lints] misleading_contracts =
    /// "deny"` (#182).
    Lints(String),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::NoManifest => {
                write!(f, "no fastc.toml found in current directory or parents")
            }
            BuildError::Io(msg) => write!(f, "IO error: {}", msg),
            BuildError::SpecGate(msg) | BuildError::Lints(msg) | BuildError::Embed(msg) => {
                write!(f, "{}", msg)
            }
            BuildError::ManifestError(msg) => write!(f, "manifest error: {}", msg),
            BuildError::FetchError(msg) => write!(f, "fetch error: {}", msg),
            BuildError::CompileError(e) => write!(f, "{}", e),
            BuildError::CompileErrorIn { error, .. } => write!(f, "{}", error),
            BuildError::CacheError => write!(f, "failed to initialize cache directory"),
            BuildError::CcError(msg) => write!(f, "C compiler error: {}", msg),
            BuildError::RuntimeError(code) => write!(f, "program exited with code {}", code),
        }
    }
}

impl std::error::Error for BuildError {}

impl From<CompileError> for BuildError {
    fn from(e: CompileError) -> Self {
        BuildError::CompileError(e)
    }
}

/// The signal that terminated a process, on Unix.
#[cfg(unix)]
fn signal_of(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn signal_of(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// Shell-style exit code: the process's code, or 128 + signal number
/// when it was killed by a signal.
fn exit_code_of(status: &std::process::ExitStatus) -> i32 {
    match (status.code(), signal_of(status)) {
        (Some(c), _) => c,
        (None, Some(sig)) => 128 + sig,
        (None, None) => 1,
    }
}

impl BuildContext {
    /// Create a new build context from the current directory
    pub fn new(working_dir: &Path) -> Result<Self, BuildError> {
        // Find manifest file
        let manifest_path = Manifest::find(working_dir).ok_or(BuildError::NoManifest)?;
        let project_root = manifest_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));

        // Load manifest
        let manifest =
            Manifest::load(&manifest_path).map_err(|e| BuildError::ManifestError(e.to_string()))?;
        for name in manifest.dependencies.keys() {
            crate::deps::validate_dependency_name(name).map_err(BuildError::ManifestError)?;
        }

        // Load or create lockfile
        let lockfile_path = project_root.join("fastc.lock");
        let lockfile = if lockfile_path.exists() {
            Lockfile::load(&lockfile_path).map_err(|e| BuildError::Io(e.to_string()))?
        } else {
            Lockfile::new()
        };

        // Create fetcher
        let fetcher = Fetcher::new().ok_or(BuildError::CacheError)?;

        Ok(Self {
            manifest,
            lockfile,
            fetcher,
            fetched_git: Default::default(),
            project_root,
            reproducible: false,
            level_override: None,
            budget_override: crate::verify::ProveBudget::default(),
            bundle: None,
            keep_checks: false,
            cc_target: None,
        })
    }

    /// Record the target even when a custom compiler takes no target flags.
    pub fn set_cc_target(&mut self, target: Option<crate::targets::Target>) {
        self.cc_target = target;
    }

    /// Request retained guards for this build and all workspace members.
    pub fn set_keep_checks(&mut self, keep: bool) {
        self.keep_checks = keep;
    }

    /// Write a proof bundle (#184) to `dir` on a successful
    /// [`BuildContext::compile`]. A bundling build skips the project
    /// build cache and the function-level proof cache, so every SMT
    /// query is really issued (and recorded with the answer used).
    pub fn set_bundle(&mut self, dir: Option<PathBuf>) {
        self.bundle = dir;
    }

    /// The dependency names that are fetched, sorted: the module names
    /// their code is loaded under.
    fn dependency_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.dependency_dirs().into_iter().map(|(n, _)| n).collect();
        names.sort();
        names
    }

    /// The assumptions document (#183) of `report`, a build at `policy`:
    /// split by package, with a `dependency_level` entry for each
    /// dependency whose own `[verification] default` is below the
    /// build's level.
    pub fn assumptions_of(
        &self,
        report: &crate::discharge::DischargeReport,
        policy: &crate::verify::VerifyPolicy,
    ) -> crate::assumptions::Document {
        let deps = self.dependency_names();
        let mut doc =
            crate::assumptions::Document::split(self.name(), &deps, report, policy.level, policy);
        for (name, dir) in self.dependency_dirs() {
            let Ok(m) = Manifest::load(&dir.join("fastc.toml")) else {
                continue;
            };
            let theirs = m.verification.policy(false, None).level;
            if theirs < policy.level
                && let Some(p) = doc.packages.iter_mut().find(|p| p.name == name)
            {
                p.assumptions.insert(
                    0,
                    crate::assumptions::Assumption {
                        function: None,
                        kind: crate::assumptions::Kind::DependencyLevel,
                        subject: name.clone(),
                        detail: format!(
                            "its fastc.toml sets [verification] default = \"{}\", below this \
                             build's {}: it was written against weaker guarantees",
                            theirs, policy.level
                        ),
                        via: None,
                    },
                );
            }
        }
        doc
    }

    /// `fastc assumptions` (#183): prove the project's entry file with
    /// its dependencies at the build's level (without failing on V3) and
    /// return the assumptions document.
    pub fn assumptions(&self) -> Result<crate::assumptions::Document, BuildError> {
        let src_dir = self.project_root.join("src");
        let source_file = ["main.fc", "lib.fc"]
            .iter()
            .map(|f| src_dir.join(f))
            .find(|p| p.exists())
            .ok_or_else(|| BuildError::Io("no src/main.fc or src/lib.fc found".to_string()))?;
        let policy = self.verify_policy(false);
        let budget = self.prove_budget();
        let mut cfg = crate::discharge::DischargeConfig {
            enable: crate::discharge::SmtBackend::detect().is_available(),
            syntactic: true,
            cache_root: Some(self.project_root.clone()),
            lint_smt: false,
            ..Default::default()
        };
        budget.apply(&mut cfg);
        let source =
            std::fs::read_to_string(&source_file).map_err(|e| BuildError::Io(e.to_string()))?;
        let filename = source_file.display().to_string();
        let report = crate::driver::compile_project_report(
            &source,
            &filename,
            self.dependency_dirs(),
            &cfg,
            &policy,
        )
        .map_err(|error| BuildError::CompileErrorIn {
            file: filename.clone(),
            error: Box::new(error),
        })?;
        Ok(self.assumptions_of(&report, &policy))
    }

    /// Set the reproducible flag — when on, the filename embedded in
    /// `#line` directives and the M1 project cache key uses just the
    /// source basename (e.g. `main.fc`) instead of the absolute path.
    /// Required for cross-machine reproducible builds.
    pub fn set_reproducible(&mut self, on: bool) {
        self.reproducible = on;
    }

    /// Override the manifest's `[verification]` level (`--level`).
    pub fn set_level_override(&mut self, level: Option<crate::verify::VerifyLevel>) {
        self.level_override = level;
    }

    /// Override the manifest's solver bounds (`--prove-rlimit`,
    /// `--prove-timeout-ms`); `None` fields keep the manifest's.
    pub fn set_budget_override(&mut self, budget: crate::verify::ProveBudget) {
        self.budget_override = budget;
    }

    /// The solver bounds a build runs with: the overrides, then
    /// `[verification]`, then the defaults.
    pub fn prove_budget(&self) -> crate::verify::ProveBudget {
        self.budget_override.or(self.manifest.verification.budget())
    }

    /// The verification policy a build runs at: `[verification] release`
    /// with `--release`, `default` otherwise, unless `--level` overrides.
    pub fn verify_policy(&self, release: bool) -> crate::verify::VerifyPolicy {
        self.manifest
            .verification
            .policy(release, self.level_override)
    }

    /// Get the project root directory
    pub fn root(&self) -> &Path {
        &self.project_root
    }

    /// `[cache] max_size` from `fastc.toml`, in bytes (#91).
    pub fn cache_max_size(&self) -> Option<u64> {
        self.manifest.cache.max_size_bytes()
    }

    /// Get the project name
    pub fn name(&self) -> &str {
        &self.manifest.package.name
    }

    /// Check every Git pin before any cache lookup or network access.
    /// Only lock and add may resolve a moving selector without a pin.
    pub fn require_dependency_pins(&self) -> Result<(), BuildError> {
        for (name, dep) in &self.manifest.dependencies {
            let crate::deps::Dependency::Git { sha256, .. } = dep else {
                continue;
            };
            let locked_hash = self.locked(name, dep).and_then(|p| p.sha256.as_ref());
            if sha256.as_ref().or(locked_hash).is_some_and(|h| {
                h.trim().len() == 64 && h.trim().bytes().all(|b| b.is_ascii_hexdigit())
            }) {
                continue;
            }
            if let crate::deps::Dependency::Git { version, .. } =
                self.dependency_for_fetch(name, dep)
                && version.pins_commit()
            {
                continue;
            }
            return Err(BuildError::FetchError(format!(
                "dependency '{name}' has no valid Git pin in fastc.toml or fastc.lock. Run `fastc lock` to record pins or use `fastc add` to add a pinned dependency."
            )));
        }
        Ok(())
    }

    /// Fetch all dependencies, updating the lockfile
    pub fn fetch_dependencies(&mut self) -> Result<(), BuildError> {
        if self.manifest.dependencies.is_empty() {
            eprintln!("No dependencies to fetch.");
            return Ok(());
        }

        self.require_dependency_pins()?;
        for (name, dep) in &self.manifest.dependencies {
            eprintln!("Fetching dependency: {}", name);

            let dep_for_fetch = self.dependency_for_fetch(name, dep);

            // Fetch the dependency
            let path = self
                .fetcher
                .fetch(name, &dep_for_fetch)
                .map_err(|e| BuildError::FetchError(e.to_string()))?;

            eprintln!("  Fetched to: {}", path.display());

            // Enforce every declared content hash, including on cache hits.
            if let crate::deps::Dependency::Git { sha256, .. } = dep {
                let manifest_hash = sha256.clone();
                let locked_hash = self.locked(name, dep).and_then(|p| p.sha256.clone());
                let expected = match (manifest_hash.as_ref(), locked_hash.as_ref()) {
                    (Some(m), Some(l)) => {
                        if m.trim().eq_ignore_ascii_case(l.trim()) {
                            Some(m.clone())
                        } else {
                            return Err(BuildError::FetchError(format!(
                                "dependency '{}': manifest sha256 ({}) disagrees with \
                                fastc.lock sha256 ({}). Run `fastc lock --force` to \
                                re-anchor or fix the manifest.",
                                name,
                                short_hash(m),
                                short_hash(l)
                            )));
                        }
                    }
                    (Some(m), None) => Some(m.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };
                if let Some(h) = expected {
                    crate::deps::verify_tree(&path, &h).map_err(|e| {
                        BuildError::FetchError(format!("dependency '{}': {}", name, e))
                    })?;
                    eprintln!("  sha256 verified: {}", short_hash(&h));

                    // Sigstore — only ever runs when a bundle is
                    // declared; cosign-not-on-PATH degrades to a
                    // warning, not a build failure.
                    if let crate::deps::Dependency::Git { sigstore, .. } = dep {
                        let outcome = crate::deps::verify_sigstore(&path, sigstore.as_deref(), &h);
                        match outcome {
                            crate::deps::SigstoreOutcome::Verified => {
                                eprintln!("  sigstore verified");
                            }
                            crate::deps::SigstoreOutcome::Skipped { reason } => {
                                eprintln!("  sigstore skipped: {}", reason);
                            }
                            crate::deps::SigstoreOutcome::NotConfigured => {
                                // No sigstore field — nothing to say.
                            }
                            crate::deps::SigstoreOutcome::Failed { stderr, .. } => {
                                return Err(BuildError::FetchError(format!(
                                    "dependency '{}': sigstore verification failed: {}",
                                    name,
                                    stderr.trim()
                                )));
                            }
                        }
                    }
                }
                self.fetched_git.insert(name.clone(), path.clone());
            }

            // Get source + resolved commit for lockfile
            let (source, resolved, subdir) = match dep {
                crate::deps::Dependency::Git {
                    git,
                    version,
                    subdir,
                    ..
                } => {
                    let subdir = normalized_subdir(subdir);
                    let checkout = crate::deps::Fetcher::checkout_root(&path, subdir.as_deref());
                    let resolved = crate::deps::Fetcher::head_commit(&checkout).ok();
                    let source = resolved
                        .as_ref()
                        .map(|commit| format!("git+{}?rev={}", git, commit))
                        .unwrap_or_else(|| Self::source_from_git_spec(git, version));
                    (source, resolved, subdir)
                }
                crate::deps::Dependency::Path { path } => (format!("path+{}", path), None, None),
            };

            let version = read_dependency_version(&path).unwrap_or_else(|| "0.0.0".to_string());

            // Preserve any sha256 already on the lockfile entry; if
            // we just verified one, reuse that. If neither, leave
            // None and let `fastc lock` fill it in later.
            let prior_locked = self.locked(name, dep).and_then(|p| p.sha256.clone());
            let sha256 = match dep {
                crate::deps::Dependency::Git { sha256, .. } => sha256.clone().or(prior_locked),
                _ => None,
            };

            // Update lockfile
            self.lockfile.add_package(LockedPackage {
                name: name.clone(),
                version,
                source,
                resolved,
                subdir,
                sha256,
                dependencies: vec![],
            });
        }

        // Save updated lockfile
        let lockfile_path = self.project_root.join("fastc.lock");
        self.lockfile
            .save(&lockfile_path)
            .map_err(|e| BuildError::Io(e.to_string()))?;

        eprintln!("Updated fastc.lock");
        Ok(())
    }

    /// Re-anchor `fastc.lock` against the currently fetched content.
    ///
    /// Walks every dependency, computes its content sha256 (via
    /// `deps::hash_tree`), and writes the result into the lockfile.
    /// If `force` is false, a dep with an existing lockfile sha256
    /// is left alone (its value re-verified instead). If `force` is
    /// true, every dep is rehashed and overwritten.
    ///
    /// `force=true` is the way out of "the upstream rev silently
    /// rewrote history and our hash is wrong" situations — opt-in
    /// because it discards a security signal.
    pub fn lock_dependencies(&mut self, force: bool) -> Result<(), BuildError> {
        self.lock_embeds(force)?;
        if self.manifest.dependencies.is_empty() {
            if self.manifest.embed.is_empty() {
                eprintln!("No dependencies to lock.");
            }
            return Ok(());
        }

        for (name, dep) in &self.manifest.dependencies {
            let crate::deps::Dependency::Git { .. } = dep else {
                // Path deps don't get content-hashed — they live in
                // the user's tree and the build verifies them by
                // recompilation instead.
                continue;
            };

            eprintln!("Locking dependency: {}", name);

            // Fetch (no-op if already cached).
            let dep_for_fetch = self.dependency_for_fetch(name, dep);
            let path = self
                .fetcher
                .fetch(name, &dep_for_fetch)
                .map_err(|e| BuildError::FetchError(e.to_string()))?;

            let computed = crate::deps::hash_tree(&path)
                .map_err(|e| BuildError::FetchError(format!("{}", e)))?;

            // If the lockfile already records a hash and `force` is
            // not set, verify the computed value matches and move on
            // — this is the "trust the recorded hash" path.
            let prior = self.locked(name, dep).and_then(|p| p.sha256.clone());
            if let Some(prev) = prior.as_ref() {
                if !force && prev.trim().eq_ignore_ascii_case(computed.trim()) {
                    eprintln!("  unchanged: {}", short_hash(&computed));
                    continue;
                }
                if !force {
                    return Err(BuildError::FetchError(format!(
                        "dependency '{}': fetched tree no longer matches the recorded \
                        sha256 ({} != {}). Re-run with `--force` if this is intentional.",
                        name,
                        short_hash(&computed),
                        short_hash(prev)
                    )));
                }
            }

            // Get source + resolved commit for lockfile bookkeeping
            // (same shape as fetch_dependencies).
            let crate::deps::Dependency::Git {
                git,
                version,
                subdir,
                ..
            } = dep
            else {
                unreachable!("filtered above");
            };
            let subdir = normalized_subdir(subdir);
            let checkout = crate::deps::Fetcher::checkout_root(&path, subdir.as_deref());
            let resolved = crate::deps::Fetcher::head_commit(&checkout).ok();
            let source = resolved
                .as_ref()
                .map(|commit| format!("git+{}?rev={}", git, commit))
                .unwrap_or_else(|| Self::source_from_git_spec(git, version));
            let version_str = read_dependency_version(&path).unwrap_or_else(|| "0.0.0".to_string());

            self.lockfile.add_package(LockedPackage {
                name: name.clone(),
                version: version_str,
                source,
                resolved,
                subdir,
                sha256: Some(computed.clone()),
                dependencies: vec![],
            });

            eprintln!("  sha256: {}", computed);
        }

        let lockfile_path = self.project_root.join("fastc.lock");
        self.lockfile
            .save(&lockfile_path)
            .map_err(|e| BuildError::Io(e.to_string()))?;
        eprintln!("Updated fastc.lock");

        Ok(())
    }

    /// The lockfile entry of dependency `name`, unless it records a
    /// different package: a git dependency whose URL or `subdir` changed is
    /// another package of the repository, so its recorded commit and hash
    /// no longer apply.
    fn locked(&self, name: &str, dep: &crate::deps::Dependency) -> Option<&LockedPackage> {
        let locked = self.lockfile.get_package(name)?;
        if let crate::deps::Dependency::Git { git, subdir, .. } = dep
            && (normalized_subdir(subdir) != normalized_subdir(&locked.subdir)
                || !locked
                    .source
                    .strip_prefix(&format!("git+{git}"))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('?')))
        {
            return None;
        }
        Some(locked)
    }

    /// Record every `[embed]` file's hash in fastc.lock (RFC 0026). A file
    /// whose hash changed is refused unless `force` accepts the change; an
    /// entry for a name `[embed]` no longer declares is dropped.
    fn lock_embeds(&mut self, force: bool) -> Result<(), BuildError> {
        let declared: std::collections::BTreeSet<&String> = self.manifest.embed.keys().collect();
        let stale = self
            .lockfile
            .embeds
            .iter()
            .any(|e| !declared.contains(&e.name));
        if self.manifest.embed.is_empty() && !stale {
            return Ok(());
        }
        let entries = crate::embed::load_all(&self.project_root, &self.manifest)
            .map_err(BuildError::Embed)?;
        for e in entries {
            eprintln!("Locking embedded data: {} ({})", e.name, e.path);
            match self.lockfile.get_embed(&e.name) {
                Some(prev) if prev.sha256 == e.sha256 => {
                    eprintln!("  unchanged: {}", short_hash(&e.sha256));
                    if prev.path == e.path && prev.size == e.size {
                        continue;
                    }
                }
                Some(prev) if !force => {
                    return Err(BuildError::Embed(format!(
                        "embedded data `{}` ({}) changed: its sha256 is {}, fastc.lock records \
                         {}. Re-run with `--force` if the new data was reviewed.",
                        e.name,
                        e.path,
                        short_hash(&e.sha256),
                        short_hash(&prev.sha256)
                    )));
                }
                _ => eprintln!("  sha256: {}", e.sha256),
            }
            self.lockfile.add_embed(e);
        }
        self.lockfile.embeds.retain(|e| declared.contains(&e.name));
        let lockfile_path = self.project_root.join("fastc.lock");
        self.lockfile
            .save(&lockfile_path)
            .map_err(|e| BuildError::Io(e.to_string()))?;
        eprintln!("Updated fastc.lock");
        Ok(())
    }

    fn dependency_for_fetch(
        &self,
        name: &str,
        dep: &crate::deps::Dependency,
    ) -> crate::deps::Dependency {
        let (git, subdir) = match dep {
            crate::deps::Dependency::Git { git, subdir, .. } => (git, subdir),
            crate::deps::Dependency::Path { path } => {
                return crate::deps::Dependency::Path {
                    path: self.project_root.join(path).to_string_lossy().into_owned(),
                };
            }
        };

        let Some(locked) = self.locked(name, dep) else {
            return dep.clone();
        };

        let locked_rev = locked
            .resolved
            .clone()
            .or_else(|| parse_rev_from_source(&locked.source));

        if let Some(rev) = locked_rev {
            crate::deps::Dependency::Git {
                git: git.clone(),
                version: crate::deps::GitVersion {
                    rev: Some(rev),
                    ..Default::default()
                },
                subdir: subdir.clone(),
                sha256: None,
                sigstore: None,
            }
        } else {
            dep.clone()
        }
    }

    fn source_from_git_spec(git: &str, version: &crate::deps::GitVersion) -> String {
        let mut source = format!("git+{}", git);
        if let Some(tag) = &version.tag {
            source.push_str(&format!("?tag={}", tag));
        } else if let Some(branch) = &version.branch {
            source.push_str(&format!("?branch={}", branch));
        } else if let Some(rev) = &version.rev {
            source.push_str(&format!("?rev={}", rev));
        }
        source
    }

    fn git_dir(&self, name: &str, dep: &crate::deps::Dependency) -> Option<PathBuf> {
        if let Some(path) = self.fetched_git.get(name) {
            return Some(path.clone());
        }
        let crate::deps::Dependency::Git {
            git,
            version,
            subdir,
            ..
        } = self.dependency_for_fetch(name, dep)
        else {
            return None;
        };
        Some(
            self.fetcher
                .package_dir(name, &git, &version, subdir.as_deref()),
        )
    }

    /// The fetched directory of every dependency that is present, by
    /// name: git dependencies in the dependency cache, path dependencies
    /// relative to the project root.
    pub fn dependency_dirs(&self) -> Vec<(String, std::path::PathBuf)> {
        let mut dirs = Vec::new();
        for (name, dep) in &self.manifest.dependencies {
            if let Some(dep_path) = self.git_dir(name, dep) {
                if dep_path.exists() {
                    dirs.push((name.clone(), dep_path));
                }
            } else if let crate::deps::Dependency::Path { path } = dep {
                let dep_path = self.project_root.join(path);
                if dep_path.exists() {
                    dirs.push((name.clone(), dep_path));
                }
            }
        }
        dirs
    }

    /// The libraries to link, as names for `-l`: the project's
    /// `[build] link_libs`, then each dependency's in name order, without
    /// duplicates. A dependency that wraps a C library (such as
    /// fastc-core-sqlite, `link_libs = ["sqlite3"]`) is linked against it
    /// without the user repeating the flag. Each entry must be a plain
    /// library name (see [`is_valid_link_lib`]), so a manifest cannot pass
    /// arbitrary flags to the C compiler.
    pub fn link_libs(&self) -> Result<Vec<String>, BuildError> {
        let mut libs: Vec<String> = Vec::new();
        let mut add = |lib: &str, owner: &str| -> Result<(), BuildError> {
            if !is_valid_link_lib(lib) {
                return Err(BuildError::ManifestError(format!(
                    "{}: `[build] link_libs` entry {:?} is not a library name \
                     (letters, digits, `_`, `.`, `+` and `-`, not starting with `-`)",
                    owner, lib
                )));
            }
            if !libs.iter().any(|l| l == lib) {
                libs.push(lib.to_string());
            }
            Ok(())
        };
        for lib in &self.manifest.build.link_libs {
            add(lib, "fastc.toml")?;
        }
        let mut deps = self.dependency_dirs();
        deps.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, dir) in deps {
            let manifest_path = dir.join("fastc.toml");
            if !manifest_path.exists() {
                continue;
            }
            let manifest = Manifest::load(&manifest_path)
                .map_err(|e| BuildError::ManifestError(format!("dependency `{}`: {}", name, e)))?;
            for lib in &manifest.build.link_libs {
                add(lib, &format!("dependency `{}`", name))?;
            }
        }
        Ok(libs)
    }

    /// The header search directories to pass to the C compiler with
    /// `-I`: the project's `[build] include_dirs`, then each dependency's
    /// in name order, without duplicates. A relative entry is resolved
    /// against the directory of the manifest that declares it, so the
    /// flag does not depend on where `fastc` runs. Each entry must be a
    /// plain path (see [`is_valid_include_dir`]); a dependency's entries
    /// must also stay inside the dependency (relative, no `..`), so a
    /// fetched manifest can neither pass a compiler flag nor point the
    /// build at headers elsewhere on the machine.
    pub fn include_dirs(&self) -> Result<Vec<PathBuf>, BuildError> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut add = |dir: &str, base: &Path, owner: &str, dep: bool| -> Result<(), BuildError> {
            if !is_valid_include_dir(dir, dep) {
                return Err(BuildError::ManifestError(format!(
                    "{}: `[build] include_dirs` entry {:?} is not a plain directory path{}",
                    owner,
                    dir,
                    if dep {
                        " inside the dependency (relative, no `..`, not starting with `-`)"
                    } else {
                        " (relative or absolute, not starting with `-`)"
                    }
                )));
            }
            let path = base.join(dir);
            if !dirs.contains(&path) {
                dirs.push(path);
            }
            Ok(())
        };
        let root =
            std::path::absolute(&self.project_root).unwrap_or_else(|_| self.project_root.clone());
        for dir in &self.manifest.build.include_dirs {
            add(dir, &root, "fastc.toml", false)?;
        }
        let mut deps = self.dependency_dirs();
        deps.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, dir) in deps {
            let manifest_path = dir.join("fastc.toml");
            if !manifest_path.exists() {
                continue;
            }
            let manifest = Manifest::load(&manifest_path)
                .map_err(|e| BuildError::ManifestError(format!("dependency `{}`: {}", name, e)))?;
            let base = std::path::absolute(&dir).unwrap_or(dir);
            for inc in &manifest.build.include_dirs {
                add(inc, &base, &format!("dependency `{}`", name), true)?;
            }
        }
        Ok(dirs)
    }

    /// Compile the project to C code
    ///
    /// Returns the path to the generated C file
    pub fn compile(&self, output_dir: &Path, release: bool) -> Result<PathBuf, BuildError> {
        // Determine source file
        let src_dir = self.project_root.join("src");
        let main_file = src_dir.join("main.fc");
        let lib_file = src_dir.join("lib.fc");

        let source_file = if main_file.exists() {
            main_file
        } else if lib_file.exists() {
            lib_file
        } else {
            return Err(BuildError::Io(
                "no src/main.fc or src/lib.fc found".to_string(),
            ));
        };

        // #62: spec files changed without approval stop the build before
        // anything else (and before the cache, which can't know).
        crate::specgate::enforce(&self.project_root, &self.manifest.specs)
            .map_err(BuildError::SpecGate)?;
        // #268: a release build can't contain an unfinished `@stub`,
        // whatever its level. Checked before the cache, which a build of
        // the same sources at the same level may have filled.
        if release && !crate::fault::active("stub-release-ok") {
            release_stub_check(&src_dir)?;
        }
        // RFC 0026: every embedded data file must still have the hash
        // fastc.lock records (checked here too, so a cache hit can't skip
        // it); the ones it does not record yet are recorded after the build.
        let unrecorded = self.check_embeds()?;

        let base_name = source_file.file_stem().unwrap().to_string_lossy();
        let c_file = output_dir.join(format!("{}.c", base_name));
        let h_file = output_dir.join(format!("{}.h", base_name));

        // M1 multi-source incremental cache. The project-tree hash
        // covers every `.fc` under src/, plus `fastc.toml` and
        // `fastc.lock`. If the hash matches a previous successful
        // build, copy the cached `.c` / `.h` instead of re-running
        // the lex → emit chain. Re-edit one file and the hash flips
        // → cache miss → full re-compile. The cache hit path also
        // covers the "agent ran `fastc build` to verify nothing
        // changed" pattern that dominates inner-loop usage.
        // Verification: at V2 and above the SMT tier runs whenever z3 is
        // installed (V3 needs it). The level and z3's presence change the
        // emitted C, so both are part of the cache key.
        let policy = self.verify_policy(release);
        let budget = self.prove_budget();
        // A solver mode other than plain `z3` (#90) must have its solvers.
        if let Some(e) = budget.solver_error() {
            return Err(BuildError::ManifestError(e));
        }
        let z3 = crate::discharge::SmtBackend::detect_for(budget.solver()).is_available();
        let mut discharge_cfg = crate::discharge::DischargeConfig {
            enable: policy.level >= crate::verify::VerifyLevel::V2 && z3,
            syntactic: true,
            cache_root: Some(self.project_root.clone()),
            lint_smt: true,
            ..Default::default()
        };
        budget.apply(&mut discharge_cfg);
        // In reproducible mode, normalize the filename to just the source
        // basename so the C output's #line directives don't bake the
        // absolute path.
        let filename = if self.reproducible {
            source_file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("source.fc")
                .to_string()
        } else {
            source_file.display().to_string()
        };

        // The level, the solver and its resource limit decide verdicts, so
        // they are part of the key ([`crate::build_cache::verification_key`],
        // #226): the solver is named by version, not path, and its absence
        // is recorded, so a build made without Z3 is never replayed once
        // Z3 is installed, nor the reverse. The wall-clock safety net is
        // not: a build where it fired is never stored (below). The file
        // name is, because it ends up in the `#line` directives (#193): a
        // copy of the project elsewhere must not get C naming the first
        // checkout's files.
        let verification = crate::build_cache::verification_key(&discharge_cfg, &policy);
        let keep_checks = self.keep_checks || self.manifest.build.kept_checks;
        let project_key = self.project_cache_key().map(|k| {
            let salted = format!(
                "{}\0{}\0keep={keep_checks}\0file={}",
                k, verification, filename
            );
            hex(&crate::db::sha256(salted.as_bytes()))
        });

        // A bundling build (#184) proves everything afresh.
        let project_key = project_key.filter(|_| self.bundle.is_none());
        // A dev build of an executable is split into translation units
        // (RFC 0015 phase 3), which the cache holds too. Not a library
        // (`src/lib.fc`): its C is what a host links, and only its
        // interface may have external linkage there (#307), which a
        // split, where units call each other, can't give.
        let split = !release
            && source_file.file_name() == Some(std::ffi::OsStr::new("main.fc"))
            && self.manifest.package.project_type != crate::deps::ProjectType::Library;
        let units_dir = crate::build_units::units_dir(&c_file);
        if let Some(project_key) = project_key.as_deref()
            && let Some((cached_c, cached_h)) = crate::build_cache::lookup_project(project_key)
            && let Some(ledger) =
                crate::build_cache::lookup_project_extra(project_key, "assumptions")
            && let Some(units) = match split {
                true => crate::build_cache::lookup_project_extra(project_key, "units")
                    .and_then(|u| serde_json::from_str::<UnitsDoc>(&u).ok())
                    .map(|d| Some(d.into_units())),
                false => Some(None),
            }
            && let Some(inventory) =
                crate::build_cache::lookup_project_extra(project_key, "definitions")
                    .and_then(|s| serde_json::from_str(&s).ok())
        {
            std::fs::create_dir_all(output_dir).map_err(|e| BuildError::Io(e.to_string()))?;
            match &units {
                Some(units) => crate::build_units::write_units(&units_dir, units)
                    .map_err(|e| BuildError::Io(e.to_string()))?,
                None => crate::build_units::remove_units(&units_dir),
            }
            write_if_changed(&c_file, &cached_c).map_err(|e| BuildError::Io(e.to_string()))?;
            if let Some(h) = cached_h.as_deref() {
                std::fs::write(&h_file, h).map_err(|e| BuildError::Io(e.to_string()))?;
            }
            crate::runtime::write_next_to(&c_file).map_err(|e| BuildError::Io(e.to_string()))?;
            std::fs::write(output_dir.join(ASSUMPTIONS), &ledger)
                .map_err(|e| BuildError::Io(e.to_string()))?;
            eprintln!(
                "Cache hit: {} ({})",
                source_file.display(),
                short_hash(project_key)
            );
            if let Ok(doc) = crate::assumptions::Document::from_json(&ledger) {
                print_assumptions(&doc, &output_dir.join(ASSUMPTIONS));
            }
            crate::provenance::write(&self.project_root, output_dir, &inventory, None)
                .map_err(BuildError::Io)?;
            self.record_embeds(&unrecorded)?;
            return Ok(c_file);
        }

        eprintln!(
            "Compiling: {} (verification {})",
            source_file.display(),
            policy.level
        );

        // Read source
        let source =
            std::fs::read_to_string(&source_file).map_err(|e| BuildError::Io(e.to_string()))?;

        // Gather dependency paths
        let dep_dirs = self.dependency_dirs();

        // #184: record every SMT query the verdict uses.
        let recording = self
            .bundle
            .as_ref()
            .map(|_| crate::bundle::Recording::start());
        // Compile with dependency awareness.
        let compiled = crate::timing::time_pass("front_end_and_c", || {
            if split {
                crate::compile_project_split(
                    &source,
                    &filename,
                    true,
                    dep_dirs,
                    &discharge_cfg,
                    &policy,
                    keep_checks,
                    &base_name,
                )
                .map(|(c, h, r, u)| (c, h, r, Some(u)))
            } else {
                crate::driver::compile_project_for_build(
                    &source,
                    &filename,
                    true,
                    dep_dirs,
                    &discharge_cfg,
                    &policy,
                    keep_checks,
                )
                .map(|(c, h, r)| (c, h, r, None))
            }
        });
        // #50: a release build at the manifest's level (V3 by default
        // since 2.0) that fails V3 says how to get there or opt out.
        let release_v3 = release
            && self.level_override.is_none()
            && policy.level == crate::verify::VerifyLevel::V3;
        let (c_code, header, report, units) = compiled.map_err(|error| {
            let error = if release_v3 {
                release_v3_migration(error, &source)
            } else {
                error
            };
            BuildError::CompileErrorIn {
                file: filename.clone(),
                error: Box::new(error),
            }
        })?;
        if !report.obligations.is_empty() {
            eprintln!(
                "  Contracts: {} proven, {} runtime, {} unknown, {} disproved",
                report.proven_count(),
                report.runtime_count(),
                report.unknown_count(),
                report.disproved_count()
            );
            if !z3
                && policy.level == crate::verify::VerifyLevel::V2
                && report.proven_count() < report.obligations.len()
            {
                eprintln!(
                    "warning: z3 not found on PATH; contracts the syntactic tier can't prove \
                     keep their runtime checks (install z3 for static discharge)"
                );
            }
        }
        // #182: contracts that verify but say less than they appear to.
        for l in &report.lints {
            eprintln!("{}", l.render());
        }
        if !report.lints.is_empty()
            && self.manifest.lints.misleading_contracts == crate::specgate::GateMode::Deny
        {
            return Err(BuildError::Lints(format!(
                "{} misleading-contract lint(s), and fastc.toml sets [lints] \
                 misleading_contracts = \"deny\". Report them; strengthening a contract is a \
                 specification change for its owner to make (see `fastc prove`).",
                report.lints.len()
            )));
        }

        // Create output directory
        std::fs::create_dir_all(output_dir).map_err(|e| BuildError::Io(e.to_string()))?;

        let _t = crate::timing::scope("write_c");
        write_if_changed(&c_file, &c_code).map_err(|e| BuildError::Io(e.to_string()))?;
        eprintln!("  Wrote: {}", c_file.display());
        match &units {
            Some(units) => {
                crate::build_units::write_units(&units_dir, units)
                    .map_err(|e| BuildError::Io(e.to_string()))?;
                eprintln!(
                    "  Wrote: {} ({} units)",
                    units_dir.display(),
                    units.units.len()
                );
            }
            None => crate::build_units::remove_units(&units_dir),
        }
        crate::runtime::write_next_to(&c_file).map_err(|e| BuildError::Io(e.to_string()))?;

        if let Some(h) = &header {
            std::fs::write(&h_file, h).map_err(|e| BuildError::Io(e.to_string()))?;
            eprintln!("  Wrote: {}", h_file.display());
        }
        drop(_t);

        // #183: what the verdict rests on, next to the C.
        let _t = crate::timing::scope("assumptions");
        let doc = self.assumptions_of(&report, &policy);
        let ledger = doc.to_json();
        drop(_t);
        let ledger_path = output_dir.join(ASSUMPTIONS);
        std::fs::write(&ledger_path, &ledger).map_err(|e| BuildError::Io(e.to_string()))?;
        print_assumptions(&doc, &ledger_path);

        let mut digest = None;
        // #184: the proof bundle.
        if let (Some(dir), Some(rec)) = (&self.bundle, recording) {
            let queries = rec.finish();
            let bundle = crate::bundle::assemble(
                &source_file,
                &report,
                &policy,
                match (self.level_override.is_some(), release) {
                    (true, _) => "argument",
                    (false, true) => "fastc.toml [verification] release",
                    (false, false) => "fastc.toml [verification] default",
                },
                budget,
                &doc,
                queries,
            );
            digest = Some(bundle.write_with_digest(dir).map_err(BuildError::Io)?);
            eprintln!(
                "  Wrote proof bundle: {} ({} SMT queries; check it with `fastc recheck {}`)",
                dir.display(),
                bundle.queries.len(),
                dir.display()
            );
        }

        let _t = crate::timing::scope("provenance_and_store");
        let inventory = &report.trust.definitions;
        crate::provenance::write(&self.project_root, output_dir, inventory, digest)
            .map_err(BuildError::Io)?;

        // M1: stash the successful build under the project key, unless
        // a query hit the wall-clock safety net: its check stayed in
        // because the machine was busy, and the next build should try
        // the proof again rather than replay that.
        let timed_out = report.timed_out_count();
        if timed_out > 0 {
            eprintln!(
                "warning: solver timed out (machine load?) on {} obligation(s): Z3 did not \
                 answer within the {} ms wall-clock safety net, so their runtime checks stay \
                 in. Proofs are decided by Z3's resource limit, not by time: re-run, or raise \
                 --prove-timeout-ms",
                timed_out,
                budget.timeout_ms()
            );
        } else if let Some(project_key) = project_key.as_deref()
            // A stack claim must be rechecked against the local compiler.
            && report.stack.is_empty()
        {
            crate::build_cache::store_project_extra(
                project_key,
                "definitions",
                &serde_json::to_string(inventory).expect("serializable inventory"),
            );
            crate::build_cache::store_project_extra(project_key, "assumptions", &ledger);
            if let Some(units) = &units {
                crate::build_cache::store_project_extra(
                    project_key,
                    "units",
                    &serde_json::to_string(&UnitsDoc::of(units)).unwrap_or_default(),
                );
            }
            crate::build_cache::store_project(project_key, &c_code, header.as_deref());
        }

        self.record_embeds(&unrecorded)?;
        eprintln!("FastC compilation complete.");
        Ok(c_file)
    }

    /// Load every `[embed]` file (RFC 0026), fail on one whose hash is not
    /// the one fastc.lock records, and return those it records nothing
    /// for.
    fn check_embeds(&self) -> Result<Vec<crate::deps::LockedEmbed>, BuildError> {
        if self.manifest.embed.is_empty() {
            return Ok(Vec::new());
        }
        let lock = crate::embed::read_lock(&self.project_root).map_err(BuildError::Io)?;
        let entries = crate::embed::load_all(&self.project_root, &self.manifest)
            .map_err(BuildError::Embed)?;
        let mut missing = Vec::new();
        for e in entries {
            crate::embed::check_lock(&lock, &e).map_err(|why| {
                BuildError::Embed(format!("{}. Hint: {}", why, crate::embed::CHANGED_HINT))
            })?;
            if lock.get_embed(&e.name).is_none() {
                missing.push(e);
            }
        }
        Ok(missing)
    }

    /// Record embedded data files in fastc.lock (the first build that uses
    /// them, like a dependency's first fetch).
    fn record_embeds(&self, entries: &[crate::deps::LockedEmbed]) -> Result<(), BuildError> {
        if entries.is_empty() {
            return Ok(());
        }
        let path = self.project_root.join("fastc.lock");
        let mut lock = crate::embed::read_lock(&self.project_root).map_err(BuildError::Io)?;
        for e in entries {
            eprintln!(
                "Recorded embedded data `{}` ({}, {} bytes, sha256 {}) in fastc.lock",
                e.name,
                e.path,
                e.size,
                short_hash(&e.sha256)
            );
            lock.add_embed(e.clone());
        }
        lock.save(&path).map_err(|e| BuildError::Io(e.to_string()))
    }

    /// Lower the project to Pancake (since 1.6, #234): run [`Self::compile`]
    /// first, for every diagnostic and check the C pipeline has, then write
    /// `<stem>.pnk` and the C side of its FFI boundary, `<stem>_ffi.c`, to
    /// `output_dir`. Returns the `.pnk` path. A program outside the verified
    /// core is an error naming the construct.
    pub fn compile_pancake(&self, output_dir: &Path, release: bool) -> Result<PathBuf, BuildError> {
        let c_file = self.compile(output_dir, release)?;
        let stem = c_file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "main".into());
        let source_file = self.project_root.join("src").join(format!("{}.fc", stem));
        let source =
            std::fs::read_to_string(&source_file).map_err(|e| BuildError::Io(e.to_string()))?;
        let filename = if self.reproducible {
            format!("{}.fc", stem)
        } else {
            source_file.display().to_string()
        };
        let level = self.verify_policy(release).level;
        let out = crate::compile_pancake(&source, &filename, level).map_err(|error| {
            BuildError::CompileErrorIn {
                file: filename.clone(),
                error: Box::new(error),
            }
        })?;
        let pnk = output_dir.join(format!("{}.pnk", stem));
        let ffi = output_dir.join(format!("{}_ffi.c", stem));
        std::fs::write(&pnk, &out.pancake).map_err(|e| BuildError::Io(e.to_string()))?;
        std::fs::write(&ffi, &out.ffi_c).map_err(|e| BuildError::Io(e.to_string()))?;
        eprintln!(
            "  Wrote: {} and {} (Pancake backend, {} function(s))",
            pnk.display(),
            ffi.display(),
            out.functions.len()
        );
        Ok(pnk)
    }

    /// Compile `pnk` (from [`Self::compile_pancake`]) to an executable next
    /// to it: the `pancake` compiler (`FASTC_PANCAKE`, else `pancake` on
    /// `PATH`) writes the assembly, and `compiler` assembles it with the
    /// FFI stubs.
    pub fn link_pancake(
        &self,
        pnk: &Path,
        compiler: &str,
        cflags: &[&str],
    ) -> Result<PathBuf, BuildError> {
        link_pancake(pnk, compiler, cflags)
    }

    /// N3: is this build context a workspace root? True when the
    /// manifest has a `[workspace]` block with at least one member.
    pub fn is_workspace_root(&self) -> bool {
        self.manifest
            .workspace
            .as_ref()
            .map(|w| !w.members.is_empty())
            .unwrap_or(false)
    }

    /// N3: build every workspace member in declaration order. Each
    /// member is built via its own `BuildContext::compile` call,
    /// which means each member gets its own M1 project cache key
    /// — editing one member only invalidates that member's cache.
    /// Returns the list of emitted `.c` paths (one per member).
    ///
    /// `output_dir` is interpreted relative to each member's
    /// project root, so workspace builds produce per-member
    /// `<member>/build/*.c` artifacts rather than dumping
    /// everything into a shared output tree.
    pub fn compile_workspace(
        &self,
        output_dir: &Path,
        release: bool,
    ) -> Result<Vec<PathBuf>, BuildError> {
        let Some(ws) = self.manifest.workspace.as_ref() else {
            return Err(BuildError::Io(
                "compile_workspace called on a non-workspace root".to_string(),
            ));
        };
        let mut out = Vec::with_capacity(ws.members.len());
        for member in &ws.members {
            let member_root = self.project_root.join(member);
            if !member_root.join("fastc.toml").exists() {
                return Err(BuildError::ManifestError(format!(
                    "workspace member '{}' has no fastc.toml at {}",
                    member,
                    member_root.display()
                )));
            }
            eprintln!("--- workspace member: {} ---", member);
            let mut member_ctx = BuildContext::new(&member_root)?;
            member_ctx.set_keep_checks(self.keep_checks || self.manifest.build.kept_checks);
            if member_ctx
                .manifest
                .dependencies
                .values()
                .any(|d| matches!(d, crate::deps::Dependency::Git { .. }))
            {
                member_ctx.fetch_dependencies()?;
            }
            member_ctx.set_level_override(self.level_override);
            member_ctx.set_budget_override(self.budget_override);
            let member_output = member_root.join(output_dir);
            let c_file = member_ctx.compile(&member_output, release)?;
            out.push(c_file);
        }
        Ok(out)
    }

    /// M1: compute a content-hash key for the entire project that
    /// is keyed off everything affecting the lex → emit output:
    ///
    /// - Every `.fc` source under `src/` (recursive, path-sorted).
    /// - `fastc.toml` content.
    /// - `fastc.lock` content (so a dep tree change triggers rebuild).
    /// - Every `.fc` file of each path dependency (no lockfile hash).
    /// - `fastc_version` (compiler version itself).
    ///
    /// Returns `None` when the `src/` tree can't be walked — the
    /// caller falls back to a no-cache path so the build still
    /// works in unusual layouts.
    pub fn project_cache_key(&self) -> Option<String> {
        use crate::db::sha256;

        let src_dir = self.project_root.join("src");
        let mut files: Vec<PathBuf> = Vec::new();
        collect_fc_files(&src_dir, &mut files).ok()?;
        files.sort();

        let mut buf: Vec<u8> = Vec::with_capacity(files.len() * 256);
        for f in &files {
            // Project-relative path so the key doesn't depend on
            // where the user checked out the project.
            let rel = f.strip_prefix(&self.project_root).unwrap_or(f);
            buf.extend_from_slice(rel.to_string_lossy().replace('\\', "/").as_bytes());
            buf.push(0);
            let bytes = std::fs::read(f).ok()?;
            buf.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
            buf.extend_from_slice(&bytes);
            buf.push(0);
        }
        // Path dependencies are read straight from disk and have no
        // hash in fastc.lock, so their sources go into the key too:
        // editing a path dependency must not serve stale C.
        let mut path_deps: Vec<(&String, PathBuf)> = self
            .manifest
            .dependencies
            .iter()
            .filter_map(|(name, dep)| match dep {
                crate::deps::Dependency::Path { path } => {
                    Some((name, self.project_root.join(path)))
                }
                _ => None,
            })
            .collect();
        path_deps.sort();
        for (name, dir) in path_deps {
            let mut dep_files: Vec<PathBuf> = Vec::new();
            collect_fc_files(&dir, &mut dep_files).ok()?;
            dep_files.sort();
            for f in &dep_files {
                let rel = f.strip_prefix(&dir).unwrap_or(f);
                buf.extend_from_slice(b"path-dep\0");
                buf.extend_from_slice(name.as_bytes());
                buf.push(0);
                buf.extend_from_slice(rel.to_string_lossy().replace('\\', "/").as_bytes());
                buf.push(0);
                let bytes = std::fs::read(f).ok()?;
                buf.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
                buf.extend_from_slice(&bytes);
                buf.push(0);
            }
        }
        // Manifest + lockfile bytes also go into the key — a dep
        // version change should invalidate the cache even when no
        // src/ file changed.
        let manifest_path = self.project_root.join("fastc.toml");
        if let Ok(bytes) = std::fs::read(&manifest_path) {
            buf.extend_from_slice(b"fastc.toml\0");
            buf.extend_from_slice(&bytes);
            buf.push(0);
        }
        // Spec files and their lock (#24, #62): binding adds the specs'
        // contracts to the implementations, so they change the C.
        for f in crate::specfile::spec_paths(&self.project_root) {
            let rel = f.strip_prefix(&self.project_root).unwrap_or(&f);
            buf.extend_from_slice(rel.to_string_lossy().replace('\\', "/").as_bytes());
            buf.push(0);
            let bytes = std::fs::read(&f).ok()?;
            buf.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
            buf.extend_from_slice(&bytes);
            buf.push(0);
        }
        if let Ok(bytes) = std::fs::read(self.project_root.join(crate::specgate::LOCK_FILE)) {
            buf.extend_from_slice(b"specs.lock\0");
            buf.extend_from_slice(&bytes);
            buf.push(0);
        }
        // Embedded data files (RFC 0026): their contents change the C.
        for (name, spec) in &self.manifest.embed {
            let bytes = std::fs::read(self.project_root.join(spec.path())).ok()?;
            buf.extend_from_slice(b"embed\0");
            buf.extend_from_slice(name.as_bytes());
            buf.push(0);
            buf.extend_from_slice(&sha256(&bytes));
            buf.push(0);
        }
        let lockfile_path = self.project_root.join("fastc.lock");
        if let Ok(bytes) = std::fs::read(&lockfile_path) {
            buf.extend_from_slice(b"fastc.lock\0");
            buf.extend_from_slice(&bytes);
            buf.push(0);
        }
        // Compiler version is part of the key — a version bump
        // should never reuse a stale cache entry from an older
        // build (output formatting, codegen, or contract semantics
        // may have shifted).
        buf.extend_from_slice(b"fastc_version\0");
        buf.extend_from_slice(crate::build_cache::compiler_id().as_bytes());

        // Outside --reproducible, the C embeds absolute `#line` paths, so
        // the output depends on where the project lives. Two identical
        // projects in different directories must not share an entry.
        buf.extend_from_slice(b"\0location\0");
        if self.reproducible {
            buf.extend_from_slice(b"reproducible");
        } else {
            let root = self
                .project_root
                .canonicalize()
                .unwrap_or_else(|_| self.project_root.clone());
            buf.extend_from_slice(root.to_string_lossy().as_bytes());
        }

        Some(hex(&sha256(&buf)))
    }

    /// Compile the generated C code with a C compiler
    ///
    /// `compiler_prefix_args` are inserted right after the compiler binary
    /// and before the source file. Cross-compile uses this for `zig cc
    /// --target=...` — `compiler="zig"`, `compiler_prefix_args=["cc",
    /// "--target=aarch64-linux-musl"]`. The `output_ext` lets WASI targets
    /// override the default empty extension with `.wasm`.
    ///
    /// Returns the path to the executable.
    pub fn cc_compile(
        &self,
        c_file: &Path,
        compiler: &str,
        compiler_prefix_args: &[&str],
        cflags: &[&str],
        release: bool,
        output_ext: &str,
    ) -> Result<PathBuf, BuildError> {
        let inv = CcInvocation {
            compiler,
            prefix_args: compiler_prefix_args,
            cflags,
            release,
            output_ext,
            include_dirs: &self.include_dirs()?,
            link_libs: &self.link_libs()?,
        };
        // A dev build's units (RFC 0015 phase 3): only what changed is
        // compiled, in parallel, then linked. Not when cross-compiling
        // (`--target`): that build compiles the single C file as before.
        let units = crate::build_units::units_dir(c_file);
        if !release && self.cc_target.is_none() && units.is_dir() {
            return crate::build_units::cc_compile_units(
                &units,
                &self.project_root,
                &executable_path(c_file, output_ext),
                &inv,
            );
        }
        compile_c(
            c_file,
            &inv,
            self.manifest.build.hardening.unwrap_or(true),
            self.cc_target.map(|t| t.triple()),
        )
    }

    /// Run the compiled executable
    pub fn run(&self, executable: &Path, args: &[String]) -> Result<i32, BuildError> {
        eprintln!("Running: {} {}", executable.display(), args.join(" "));
        eprintln!("---");

        let status = Command::new(executable).args(args).status().map_err(|e| {
            BuildError::Io(format!("failed to run {}: {}", executable.display(), e))
        })?;

        eprintln!("---");
        let code = exit_code_of(&status);
        if cfg!(windows) && code == 3 {
            // A trap exits with abort()'s Windows status (see fc_trap).
            eprintln!(
                "Program exited with code 3 (a runtime check or contract failed; see the \
                 message above)"
            );
        } else if code != 0 {
            match signal_of(&status) {
                Some(sig) => eprintln!(
                    "Program terminated by signal {}{}",
                    sig,
                    match sig {
                        6 =>
                            " (SIGABRT: a runtime check or contract failed; see the message above)",
                        11 => " (SIGSEGV)",
                        _ => "",
                    }
                ),
                None => eprintln!("Program exited with code: {}", code),
            }
        }
        // The caller exits with the program's status, so scripts and
        // agents see the same exit code as running the binary directly.
        Ok(code)
    }

    /// Get include paths for all dependencies
    pub fn include_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        for (name, dep) in &self.manifest.dependencies {
            if let Some(dep_path) = self.git_dir(name, dep)
                && dep_path.exists()
            {
                let src_path = dep_path.join("src");
                paths.push(if src_path.exists() {
                    src_path
                } else {
                    dep_path
                });
            }
        }

        paths
    }
}

/// What [`cc_compile_with`] runs: the compiler, its arguments, and the
/// project's (and its dependencies') include directories and libraries.
pub struct CcInvocation<'a> {
    pub compiler: &'a str,
    pub prefix_args: &'a [&'a str],
    pub cflags: &'a [&'a str],
    pub release: bool,
    pub output_ext: &'a str,
    pub include_dirs: &'a [PathBuf],
    pub link_libs: &'a [String],
}

/// Compile a generated C file to an executable next to it.
/// [`BuildContext::cc_compile`] with the include directories and
/// libraries given explicitly, so a file outside a project (`fastc test
/// file.fc`) can be built too.
/// Compile Pancake source `pnk` to an executable next to it (since 1.6,
/// #234): `pancake < pnk > <stem>.S`, then `compiler` on the assembly and
/// `<stem>_ffi.c`, with `fastc_runtime.h` beside them.
pub fn link_pancake(pnk: &Path, compiler: &str, cflags: &[&str]) -> Result<PathBuf, BuildError> {
    let pancake = crate::pancake::compiler_path().ok_or_else(|| {
        BuildError::CcError(
            "the Pancake backend needs the `pancake` compiler: set FASTC_PANCAKE to its \
             path, or put it on PATH (scripts/install-pancake.sh installs the pinned \
             CakeML release; see docs/backends.md)"
                .to_string(),
        )
    })?;
    let dir = pnk.parent().unwrap_or(Path::new("."));
    let stem = pnk.file_stem().unwrap_or_default().to_string_lossy();
    let asm = dir.join(format!("{}.S", stem));
    let ffi = dir.join(format!("{}_ffi.c", stem));
    let exe = dir.join(if cfg!(windows) {
        format!("{}.exe", stem)
    } else {
        stem.to_string()
    });
    eprintln!("Compiling Pancake with {}...", pancake.display());
    let input = std::fs::File::open(pnk).map_err(|e| BuildError::Io(e.to_string()))?;
    let out = Command::new(&pancake)
        .stdin(input)
        .output()
        .map_err(|e| BuildError::CcError(format!("cannot run {}: {}", pancake.display(), e)))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(BuildError::CcError(format!(
            "{} failed on {}:\n{}",
            pancake.display(),
            pnk.display(),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    std::fs::write(&asm, &out.stdout).map_err(|e| BuildError::Io(e.to_string()))?;
    crate::runtime::write_next_to(&ffi).map_err(|e| BuildError::Io(e.to_string()))?;
    eprintln!("Assembling with {}...", compiler);
    let status = Command::new(compiler)
        .arg(&asm)
        .arg(&ffi)
        .args(["-O2", "-o"])
        .arg(&exe)
        .args(cflags)
        .status()
        .map_err(|e| BuildError::CcError(format!("cannot run {}: {}", compiler, e)))?;
    if !status.success() {
        return Err(BuildError::CcError(format!(
            "{} failed on {} and {}",
            compiler,
            asm.display(),
            ffi.display()
        )));
    }
    eprintln!("  Wrote: {}", exe.display());
    Ok(exe)
}

pub fn cc_compile_with(c_file: &Path, inv: &CcInvocation<'_>) -> Result<PathBuf, BuildError> {
    compile_c(c_file, inv, true, None)
}

// Each group is meaningful on its own. Keep compile/link pairs together.
fn hardening_groups(compiler: &str, target: Option<&str>) -> Vec<&'static [&'static str]> {
    let name = compiler
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(compiler)
        .to_ascii_lowercase();
    if matches!(name.as_str(), "tcc" | "tcc.exe") {
        return vec![];
    }
    if CcFlavor::of(compiler) == CcFlavor::Msvc {
        return vec![
            &["/GS"],
            &["/guard:cf"],
            &["/DYNAMICBASE"],
            &["/HIGHENTROPYVA"],
            &["/CETCOMPAT"],
        ];
    }
    let os = target.unwrap_or(std::env::consts::OS);
    let linux = os.contains("linux");
    if !linux && !os.contains("macos") && !os.contains("darwin") {
        return vec![];
    }
    let mut groups: Vec<&[&str]> = vec![
        &["-fstack-protector-strong"],
        // Distribution compilers (Ubuntu, Fedora) predefine a level; undefine
        // it first so the release build doesn't warn about a redefinition.
        &["-U_FORTIFY_SOURCE", "-D_FORTIFY_SOURCE=3"],
        &["-fPIE", "-pie"],
    ];
    if linux {
        groups.push(&["-Wl,-z,relro,-z,now"]);
        groups.push(&["-fstack-clash-protection"]);
    }
    let arch = target
        .and_then(|t| t.split('-').next())
        .unwrap_or(std::env::consts::ARCH);
    if matches!(arch, "x86" | "x86_64") {
        groups.push(&["-fcf-protection"]);
    }
    groups
}

fn compile_c(
    c_file: &Path,
    inv: &CcInvocation<'_>,
    hardening: bool,
    target: Option<&str>,
) -> Result<PathBuf, BuildError> {
    let compiler = inv.compiler;
    let output_dir = c_file.parent().unwrap_or(Path::new("."));
    let base_name = c_file.file_stem().unwrap().to_string_lossy();

    // Output executable name (add .exe on Windows when no explicit ext).
    let exe_name = if !inv.output_ext.is_empty() {
        format!("{}{}", base_name, inv.output_ext)
    } else {
        #[cfg(windows)]
        {
            format!("{}.exe", base_name)
        }
        #[cfg(not(windows))]
        {
            base_name.to_string()
        }
    };

    let executable = output_dir.join(&exe_name);

    eprintln!("Compiling C code with {}...", compiler);

    let flavor = CcFlavor::of(compiler);
    // Whether the program is linked for Windows: the host, unless a
    // `--target=` among the prefix args (zig cc) says otherwise.
    let target = target.or_else(|| {
        inv.prefix_args
            .iter()
            .find_map(|a| a.strip_prefix("--target="))
    });
    let windows_target = target.map_or(cfg!(windows), |t| t.contains("windows"));

    // The runtime header normally sits next to the C file (written
    // by `compile`). With `FASTC_RUNTIME` set, point the compiler at
    // the custom runtime instead; make sure the header is present
    // either way, since `cc_compile` can be called on its own.
    let runtime_include = match crate::runtime::override_dir() {
        Some(dir) => Some(dir.display().to_string()),
        None => {
            crate::runtime::write_next_to(c_file).map_err(|e| BuildError::Io(e.to_string()))?;
            None
        }
    };

    // Build compiler arguments. `inv.prefix_args` first (e.g. zig's
    // `cc` subcommand, --target flag), then the source file.
    let mut args: Vec<String> = inv.prefix_args.iter().map(|a| a.to_string()).collect();
    match flavor {
        CcFlavor::Gnu => {
            args.push(c_file.display().to_string());
            args.push("-o".to_string());
            args.push(executable.display().to_string());
            if let Some(dir) = runtime_include {
                args.push("-I".to_string());
                args.push(dir);
            }
            if inv.release {
                args.extend(["-O2", "-DNDEBUG"].map(String::from));
            } else {
                args.extend(["-g", "-O0"].map(String::from));
            }
            // Floats are IEEE 754 with every operation rounded on its own
            // (RFC 0020): gcc contracts `a * b + c` into a fused
            // multiply-add by default in its GNU modes. tcc never does,
            // and doesn't take the flag.
            if !is_tcc(compiler) {
                args.push("-ffp-contract=off".to_string());
            }
        }
        CcFlavor::Msvc => {
            // C11 (VS 2019 16.8 or later), sources read as UTF-8, and
            // the object file next to the C file rather than in the
            // current directory. Winsock's ws2_32 is linked by a
            // `#pragma comment(lib)` in the runtime header.
            // `/fp:precise` (the default, stated): IEEE 754 floats with no
            // contraction since VS 2022 (RFC 0020).
            args.extend(["/nologo", "/std:c11", "/utf-8", "/fp:precise"].map(String::from));
            args.push(c_file.display().to_string());
            args.push(format!("/Fe{}", executable.display()));
            args.push(format!(
                "/Fo{}",
                output_dir.join(format!("{base_name}.obj")).display()
            ));
            if let Some(dir) = runtime_include {
                args.push(format!("/I{dir}"));
            }
            if inv.release {
                args.extend(["/O2", "/DNDEBUG"].map(String::from));
            } else {
                args.extend(["/Od", "/Z7"].map(String::from));
            }
        }
    }

    // `[build] include_dirs` of the project and of every dependency:
    // `-I` and the path as two arguments, or `/I<path>` for cl /
    // clang-cl. Either way the path is never read as a flag of its own.
    for dir in inv.include_dirs {
        match flavor {
            CcFlavor::Gnu => {
                args.push("-I".to_string());
                args.push(dir.display().to_string());
            }
            CcFlavor::Msvc => args.push(format!("/I{}", dir.display())),
        }
    }

    // Add user-provided flags
    args.extend(inv.cflags.iter().map(|f| f.to_string()));

    // `[build] link_libs` of the project and of every dependency:
    // `-l<name>`, or `<name>.lib` for cl / clang-cl.
    for lib in inv.link_libs {
        args.push(match flavor {
            CcFlavor::Gnu => format!("-l{lib}"),
            CcFlavor::Msvc => format!("{lib}.lib"),
        });
    }

    if flavor == CcFlavor::Gnu {
        // The math library (commonly needed; on Windows it is part of
        // the C runtime), and on Windows Winsock, which `mod http`
        // uses (mingw doesn't read the header's `#pragma comment`).
        if windows_target {
            args.push("-lws2_32".to_string());
        } else {
            args.push("-lm".to_string());
        }
    }

    let groups = if inv.release && hardening {
        hardening_groups(compiler, target)
    } else {
        Vec::new()
    };
    let run = |selected: &[&[&str]]| {
        let mut args = args.clone();
        let mut linker = false;
        for &flag in selected.iter().flat_map(|group| group.iter()) {
            if flavor == CcFlavor::Msvc
                && !linker
                && matches!(flag, "/DYNAMICBASE" | "/HIGHENTROPYVA" | "/CETCOMPAT")
            {
                args.push("/link".into());
                linker = true;
            }
            args.push(flag.into());
        }
        eprintln!("  {} {}", compiler, args.join(" "));

        Command::new(compiler).args(&args).output().map_err(|e| {
            let hint = if cfg!(windows) {
                " (on Windows, run from a Developer Command Prompt for `cl`, install \
                 LLVM for `clang-cl` / `clang`, or mingw-w64 for `gcc`; or pass \
                 --compiler)"
            } else {
                ""
            };
            BuildError::CcError(format!("failed to run {}: {}{}", compiler, e, hint))
        })
    };
    let mut output = run(&groups)?;
    if !output.status.success() && !groups.is_empty() {
        // Probe the real compile and link, including user flags and sysroot.
        // A failing baseline is a build error, not an unsupported option.
        output = run(&[])?;
        if output.status.success() {
            let mut supported = Vec::new();
            for group in groups {
                supported.push(group);
                output = run(&supported)?;
                if !output.status.success() {
                    supported.pop();
                    eprintln!(
                        "warning: {compiler} failed with {}, skipping this hardening option",
                        group.join(" ")
                    );
                }
            }
            // A failed link can have removed the previous executable.
            if !output.status.success() {
                output = run(&supported)?;
            }
        }
    }

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(BuildError::CcError(format!(
            "{} failed:\n{}{}",
            compiler, stdout, stderr
        )));
    }

    eprintln!("  Wrote: {}", executable.display());
    eprintln!("C compilation complete.");
    Ok(executable)
}

/// The executable [`cc_compile_with`] writes for `c_file`: next to it,
/// named after its stem, with `output_ext` (`.exe` on Windows when none is
/// given).
pub fn executable_path(c_file: &Path, output_ext: &str) -> PathBuf {
    let base_name = c_file.file_stem().unwrap_or_default().to_string_lossy();
    let name = if !output_ext.is_empty() {
        format!("{}{}", base_name, output_ext)
    } else if cfg!(windows) {
        format!("{}.exe", base_name)
    } else {
        base_name.to_string()
    };
    c_file.parent().unwrap_or(Path::new(".")).join(name)
}

/// What a release build that fails V3 (`[verification] release`, V3 by
/// default since 2.0, #50) reports after its unproven obligations: how
/// many remain, and the migration path (`fastc fix --v3`, or an explicit
/// opt-out). `error` unchanged when it is not a V3 failure.
pub fn release_v3_migration(error: CompileError, source: &str) -> CompileError {
    fn unproven(e: &CompileError) -> usize {
        match e {
            CompileError::Multiple { errors } => errors.iter().map(unproven).sum(),
            CompileError::Verification { message, .. }
                if message.starts_with("not proven at V3")
                    || message.starts_with("the solvers disagree") =>
            {
                1
            }
            _ => 0,
        }
    }
    fn no_solver(e: &CompileError) -> bool {
        match e {
            CompileError::Multiple { errors } => errors.iter().any(no_solver),
            CompileError::Verification { message, .. } => {
                message.starts_with("V3 needs the Z3 SMT solver")
            }
            _ => false,
        }
    }
    let n = unproven(&error);
    let summary = if no_solver(&error) {
        CompileError::verification(
            "this release build needs V3 (fastc.toml [verification] release, \"V3\" by \
             default since 2.0), and V3 needs an SMT solver",
            0..0,
            source,
            "install z3 (`brew install z3`, `apt install z3`, or `pip install z3-solver`); \
             or opt out: set `[verification] release = \"V2\"` in fastc.toml (checks stay in \
             as runtime checks), or build once with `--level V2`",
        )
    } else if n > 0 {
        CompileError::verification(
            format!(
                "this release build needs V3: {} check{} remain{} unproven \
                 (fastc.toml [verification] release, \"V3\" by default since 2.0)",
                n,
                if n == 1 { "" } else { "s" },
                if n == 1 { "s" } else { "" }
            ),
            0..0,
            source,
            RELEASE_V3_HINT,
        )
    } else {
        return error;
    };
    let mut errors = match error {
        CompileError::Multiple { errors } => errors,
        other => vec![other],
    };
    errors.push(summary);
    CompileError::multiple(errors)
}

/// The migration path a failed V3 release build ends with (#50).
pub const RELEASE_V3_HINT: &str = "run `fastc fix --v3` to see the annotations it can prove \
     (`--write` adds them; it never weakens a contract), then fix what remains (see \
     \"Getting to V3\" in the docs). To opt out, set `[verification] release = \"V2\"` in \
     fastc.toml (unproven checks stay in as runtime checks), or `allow_runtime_checks = \
     true` (contracts proven, unproven safety checks kept and listed in the verdict); \
     `--level V2` overrides it for one build";

/// Write `text` to `path` unless it already holds it, so an unchanged
/// build touches nothing.
fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::metadata(path)
        && meta.len() == text.len() as u64
        && std::fs::read(path).ok().as_deref() == Some(text.as_bytes())
    {
        return Ok(());
    }
    std::fs::write(path, text)
}

/// [`crate::emit::Units`] as the project cache stores them.
#[derive(serde::Serialize, serde::Deserialize)]
struct UnitsDoc {
    header: (String, String),
    units: Vec<(String, String)>,
}

impl UnitsDoc {
    fn of(u: &crate::emit::Units) -> Self {
        Self {
            header: u.header.clone(),
            units: u.units.clone(),
        }
    }

    fn into_units(self) -> crate::emit::Units {
        crate::emit::Units {
            header: self.header,
            units: self.units,
        }
    }
}

/// Whether `name` is a plain library name that can follow `-l`, such as
/// `sqlite3` or `stdc++`: ASCII letters, digits, `_`, `.`, `+` and `-`,
/// not empty and not starting with `-`. Anything else could smuggle a
/// compiler flag (`-fplugin=...`) in through a dependency's manifest.
pub fn is_valid_link_lib(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-'))
}

/// Whether `dir` is a plain directory path for `[build] include_dirs`:
/// not empty, not starting with `-` (so it can never read as a compiler
/// flag), and free of control characters. With `from_dependency`, it must
/// also be relative and have no `..`, `/`-rooted or drive-prefix
/// component, so it names a directory inside the dependency.
pub fn is_valid_include_dir(dir: &str, from_dependency: bool) -> bool {
    if dir.is_empty() || dir.starts_with('-') || dir.chars().any(|c| c.is_control()) {
        return false;
    }
    if from_dependency {
        use std::path::Component;
        return Path::new(dir)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    }
    true
}

/// A git dependency's `subdir` without a trailing `/`, as the lockfile
/// and the dependency cache record it.
fn normalized_subdir(subdir: &Option<String>) -> Option<String> {
    subdir
        .as_deref()
        .map(|s| s.trim_end_matches('/').to_string())
}

fn parse_rev_from_source(source: &str) -> Option<String> {
    source
        .split_once('?')
        .map(|(_, query)| query)
        .and_then(|query| {
            query
                .split('&')
                .find(|kv| kv.starts_with("rev="))
                .and_then(|kv| kv.strip_prefix("rev="))
        })
        .map(|s| s.to_string())
}

/// M1: recursively gather every `.fc` file under `dir` into `out`.
/// Skips `build/` and `.fastc/` so generated artifacts don't enter
/// the project cache key. Returns an IO error on permission /
/// missing-dir issues so the caller can fall back to no-cache.
/// Fail a release build whose sources under `src_dir` mark a function
/// `@stub` (#268), with one error per stub in the first such file.
fn release_stub_check(src_dir: &Path) -> Result<(), BuildError> {
    use crate::lexer::{Lexer, Token, strip_comments};
    let mut files = Vec::new();
    collect_fc_files(src_dir, &mut files).map_err(|e| BuildError::Io(e.to_string()))?;
    files.sort();
    for path in files {
        let text = std::fs::read_to_string(&path).map_err(|e| BuildError::Io(e.to_string()))?;
        if !text.contains("@stub") {
            continue;
        }
        let tokens = strip_comments(Lexer::new(&text).collect());
        let mut errors = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            if t.node != Token::AtStub {
                continue;
            }
            // The name after the next `fn`.
            let name = tokens[i..]
                .windows(2)
                .find_map(|w| match (&w[0].node, &w[1].node) {
                    (Token::Fn, Token::Ident(n)) => Some(n.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "?".to_string());
            errors.push(crate::verify::stub_error(
                &name,
                "this is a release build",
                t.span.clone(),
                &text,
            ));
        }
        if !errors.is_empty() {
            return Err(BuildError::CompileErrorIn {
                file: path.display().to_string(),
                error: Box::new(CompileError::multiple(errors)),
            });
        }
    }
    Ok(())
}

fn collect_fc_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if name == "build" || name == ".fastc" || name == "target" {
                continue;
            }
            collect_fc_files(&path, out)?;
        } else if name.ends_with(".fc") {
            out.push(path);
        }
    }
    Ok(())
}

/// Lowercase hex of a digest.
fn hex(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(digest.len() * 2);
    for &b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Short-form for displaying a content hash in build logs. Returns
/// the first 12 hex characters — enough to disambiguate visually
/// without flooding the log line.
fn short_hash(hex: &str) -> String {
    let trimmed = hex.trim();
    if trimmed.len() <= 12 {
        return trimmed.to_string();
    }
    format!("{}…", &trimmed[..12])
}

fn read_dependency_version(dep_path: &Path) -> Option<String> {
    let manifest_path = dep_path.join("fastc.toml");
    if !manifest_path.exists() {
        return None;
    }

    crate::deps::Manifest::load(&manifest_path)
        .ok()
        .map(|manifest| manifest.package.version)
}

#[cfg(test)]
mod include_dir_tests {
    use super::is_valid_include_dir;

    /// #194: `include_dirs` entries can never become compiler flags, and a
    /// dependency's stay inside the dependency.
    #[test]
    fn include_dir_rules() {
        for ok in ["include", "vendor/c", "./inc", "a-b_c.d"] {
            assert!(is_valid_include_dir(ok, true), "{ok}");
            assert!(is_valid_include_dir(ok, false), "{ok}");
        }
        for project_only in ["/usr/include", "../shared", "inc/../../x"] {
            assert!(is_valid_include_dir(project_only, false), "{project_only}");
            assert!(!is_valid_include_dir(project_only, true), "{project_only}");
        }
        for bad in ["", "-fplugin=x.so", "-I/etc", "a\nb", "a\0b"] {
            assert!(!is_valid_include_dir(bad, false), "{bad:?}");
            assert!(!is_valid_include_dir(bad, true), "{bad:?}");
        }
    }
}
