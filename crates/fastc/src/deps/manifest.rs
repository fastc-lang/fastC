//! FastC manifest (fastc.toml) parsing

use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

use crate::verify::{VerifyLevel, VerifyPolicy};

/// A FastC project manifest (fastc.toml).
///
/// `deny_unknown_fields` is load-bearing for the supply-chain
/// story: a malicious dependency cannot smuggle an executable
/// `build = "build.rs"` key (or any other novel hook) past the
/// parser. Every legal field is enumerated below; anything else
/// is rejected with a clear error pointing at the offending key.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub package: Package,
    #[serde(default)]
    pub build: BuildConfig,
    #[serde(default)]
    pub dependencies: HashMap<String, Dependency>,
    /// N3: `[workspace]` table — declares this manifest as a
    /// workspace root that owns one or more member projects.
    /// `fastc build` from a workspace root iterates its members in
    /// declaration order, building each via the standard per-project
    /// flow (which carries its own M1 incremental cache). The root's
    /// own `[package]` still has to be present — v1 keeps the
    /// invariant that every manifest names a package. Pure
    /// workspace-orchestrator manifests can declare an empty
    /// `type = "library"` package as a stub.
    #[serde(default)]
    pub workspace: Option<WorkspaceConfig>,
    /// `[verification]` table: which verification level `fastc build`
    /// runs at. Omitted, it is `default = "V2"`, `release = "V3"` (since 2.0),
    /// `allow_unknown = false`.
    #[serde(default)]
    pub verification: VerificationConfig,
    /// `[specs]` table: what an unapproved spec change does (#62). See
    /// [`crate::specgate::SpecsConfig`].
    #[serde(default)]
    pub specs: crate::specgate::SpecsConfig,
    /// `[cache]` table: limits for the project's proof caches (#91).
    #[serde(default)]
    pub cache: CacheConfig,
    /// `[lints]` table: what the misleading-contract lints do (#182).
    #[serde(default)]
    pub lints: LintsConfig,
    /// `[embed]` table (since 1.6, RFC 0026): the data files a program
    /// may include with `embed("name")`, by name. Each is hashed into
    /// `fastc.lock`. See [`crate::embed`].
    #[serde(default)]
    pub embed: std::collections::BTreeMap<String, EmbedSpec>,
}

/// One `[embed]` entry: `name = "data/table.bin"`, or
/// `name = { path = "data/table.bin", max_bytes = 33554432 }`.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum EmbedSpec {
    Path(String),
    Table {
        path: String,
        /// The largest the file may be, in bytes. Default
        /// [`crate::embed::DEFAULT_MAX_BYTES`], at most
        /// [`crate::embed::HARD_MAX_BYTES`].
        #[serde(default)]
        max_bytes: Option<u64>,
    },
}

impl EmbedSpec {
    /// The file, as written (relative to the project root).
    pub fn path(&self) -> &str {
        match self {
            EmbedSpec::Path(p) | EmbedSpec::Table { path: p, .. } => p,
        }
    }

    /// The size limit.
    pub fn max_bytes(&self) -> u64 {
        match self {
            EmbedSpec::Table {
                max_bytes: Some(m), ..
            } => *m,
            _ => crate::embed::DEFAULT_MAX_BYTES,
        }
    }
}

/// `[lints]`: whether contracts that verify but say less than they appear
/// to (`MC001` .. `MC007`, see `fastc prove`) only warn or fail the
/// build.
///
/// ```toml
/// [lints]
/// misleading_contracts = "deny"   # default "warn"
/// ```
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintsConfig {
    #[serde(default = "lint_warn")]
    pub misleading_contracts: crate::specgate::GateMode,
}

impl Default for LintsConfig {
    fn default() -> Self {
        Self {
            misleading_contracts: crate::specgate::GateMode::Warn,
        }
    }
}

fn lint_warn() -> crate::specgate::GateMode {
    crate::specgate::GateMode::Warn
}

/// `[cache]`: a size cap for the project's proof caches
/// (`.fastc/cache/`). After each `fastc build` / `fastc run`, the least
/// recently used entries are removed until the caches fit. The user-level
/// caches are capped by the `FASTC_CACHE_MAX_SIZE` environment variable
/// instead. See `fastc cache --help`.
///
/// ```toml
/// [cache]
/// max_size = "200MB"
/// ```
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheConfig {
    /// Size such as `"200MB"` or `"1GiB"`; unset means no cap.
    #[serde(default)]
    pub max_size: Option<String>,
}

impl CacheConfig {
    /// The cap in bytes, if set. Validated when the manifest is loaded.
    pub fn max_size_bytes(&self) -> Option<u64> {
        self.max_size
            .as_deref()
            .and_then(|s| crate::cache_admin::parse_size(s).ok())
    }
}

/// `[verification]`: verification levels for project builds. See
/// `crate::verify` for what each level means.
///
/// ```toml
/// [verification]
/// default = "V2"             # fastc build
/// release = "V3"             # fastc build --release (since 2.0; "V2" opts out)
/// allow_unknown = false      # at V3, accept `unknown` obligations (check stays in)
/// allow_runtime_checks = false # at V3, accept unproven safety checks (since 1.6)
/// prove_rlimit = 10000000    # Z3 resource limit per query (deterministic)
/// prove_rlimit_max = 160000000  # ceiling of adaptive effort (default 16x prove_rlimit)
/// prove_timeout_ms = 60000   # wall-clock safety net per query
/// solver = "z3"              # or "cvc5", "portfolio", "cross-check" (#90)
/// require_termination = false  # V3 also requires every function proven to terminate (#294)
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationConfig {
    /// Level for `fastc build` and `fastc run`.
    #[serde(default = "default_dev_level")]
    pub default: VerifyLevel,
    /// Level for `fastc build --release` and `fastc run --release`.
    #[serde(default = "default_release_level")]
    pub release: VerifyLevel,
    /// At V3, let an obligation the solver gave up on (budget exhausted)
    /// pass, keeping its runtime check, instead of failing the build.
    #[serde(default)]
    pub allow_unknown: bool,
    /// At V3, let a safety check (overflow, division, shift, bounds) or a
    /// call into the prelude that is not proven pass, keeping its runtime
    /// check, instead of failing the build (the rule before 1.6, RFC
    /// 0014). Approved with the specs, like `allow_unknown`.
    #[serde(default)]
    pub allow_runtime_checks: bool,
    /// Z3 resource limit per query: the deterministic proof budget
    /// (#141). `--prove-rlimit` overrides it. See
    /// [`crate::verify::ProveBudget`].
    #[serde(default)]
    pub prove_rlimit: Option<u64>,
    /// Ceiling of adaptive effort (since 1.6): an obligation Z3 answers
    /// `unknown` at `prove_rlimit` is retried at 4x, 16x, ... up to it.
    /// `--prove-rlimit-max` overrides it. Approved with the spec gate's
    /// settings ([`crate::specgate::GatePolicy`]): it decides which
    /// obligations a build proves.
    #[serde(default)]
    pub prove_rlimit_max: Option<u64>,
    /// Wall-clock safety net per query, in milliseconds.
    /// `--prove-timeout-ms` overrides it.
    #[serde(default)]
    pub prove_timeout_ms: Option<u64>,
    /// Which SMT solver(s) decide (#90): `z3` (the default), `cvc5`,
    /// `portfolio` or `cross-check`. `--solver` overrides it. See
    /// [`crate::discharge::Solver`].
    #[serde(default)]
    pub solver: Option<crate::discharge::Solver>,
    /// At V3, also require every function to be proven to terminate
    /// (#294, RFC 0018): its loops and recursion have proven measures,
    /// and everything it calls terminates. Part of the approved gate
    /// policy: turning it off is a relaxation.
    #[serde(default)]
    pub require_termination: bool,
}

fn default_dev_level() -> VerifyLevel {
    VerifyLevel::V2
}

/// V3 since 2.0 (#50, RFC 0031): a release build leaves no runtime trap
/// and every contract proven (RFC 0014), or it fails and says how to get
/// there (`fastc fix --v3`) or opt out (`release = "V2"`, or
/// `allow_runtime_checks = true` to keep unproven safety checks at V3).
/// `--level` still overrides it per build.
fn default_release_level() -> VerifyLevel {
    VerifyLevel::V3
}

impl Default for VerificationConfig {
    fn default() -> Self {
        Self {
            default: default_dev_level(),
            release: default_release_level(),
            allow_unknown: false,
            allow_runtime_checks: false,
            prove_rlimit: None,
            prove_rlimit_max: None,
            prove_timeout_ms: None,
            solver: None,
            require_termination: false,
        }
    }
}

impl VerificationConfig {
    /// The solver bounds this table sets (`prove_rlimit`,
    /// `prove_timeout_ms`, `solver`); unset ones are `None`.
    pub fn budget(&self) -> crate::verify::ProveBudget {
        crate::verify::ProveBudget {
            rlimit: self.prove_rlimit,
            rlimit_max: self.prove_rlimit_max,
            timeout_ms: self.prove_timeout_ms,
            solver: self.solver,
        }
    }

    /// The policy for a build: `release` or `default`, unless `level`
    /// (the `--level` flag) overrides both.
    pub fn policy(&self, release: bool, level: Option<VerifyLevel>) -> VerifyPolicy {
        let configured = if release { self.release } else { self.default };
        VerifyPolicy {
            level: level.unwrap_or(configured),
            allow_unknown: self.allow_unknown,
            allow_runtime_checks: self.allow_runtime_checks,
            require_termination: self.require_termination,
        }
    }
}

/// N3: workspace configuration. `members` is a list of directory
/// paths relative to the workspace root; each path must contain
/// its own `fastc.toml`. The workspace root itself doesn't ship
/// code — it just orchestrates the members.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceConfig {
    /// Member project paths. Each must point at a directory
    /// containing a `fastc.toml` with its own `[package]` block.
    pub members: Vec<String>,
}

/// Package metadata
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(rename = "type", default)]
    pub project_type: ProjectType,
    /// Compiler versions this package supports, as a semver requirement
    /// such as `">=1.0"`. Checked when the manifest is loaded, like
    /// Cargo's `rust-version`.
    #[serde(default)]
    pub fastc: Option<String>,
    /// Strict module mode (#171, since 1.4): every inline `mod` in the
    /// project's own source must carry a complete `//!` module header.
    #[serde(default)]
    pub strict_modules: bool,
}

fn default_version() -> String {
    "0.1.0".to_string()
}

/// Project type
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectType {
    #[default]
    Binary,
    Library,
    FfiWrapper,
}

/// Build configuration
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildConfig {
    /// Release C compiler hardening defaults to enabled.
    pub hardening: Option<bool>,
    /// Retain proven runtime guards in generated C.
    #[serde(default)]
    pub kept_checks: bool,
    #[serde(default)]
    pub include_dirs: Vec<String>,
    #[serde(default)]
    pub link_libs: Vec<String>,
}

/// A dependency specification
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Dependency {
    /// Git dependency with optional version specifier and integrity fields.
    Git {
        git: String,
        #[serde(flatten)]
        version: GitVersion,
        /// The package's directory inside the repository, for a
        /// repository that holds several packages (such as
        /// `fastc-lang/fastc-core`, one package per `packages/<name>/`).
        /// A relative POSIX path without `.` or `..` components; see
        /// [`validate_subdir`]. The package is that directory: its
        /// `fastc.toml`, its sources and its content hash (`sha256` hashes
        /// that subtree only, not the rest of the repository).
        #[serde(default)]
        subdir: Option<String>,
        /// SHA-256 of the dependency's resolved git tree (`git
        /// archive` of the locked rev). Optional in the manifest;
        /// `fastc lock` records it in fastc.lock. Without a hash in
        /// either file the build requires a pinned commit.
        #[serde(default)]
        sha256: Option<String>,
        /// Sigstore bundle (`.sigstore.json`) attesting the rev.
        /// Required for every `fastc-core` dependency. Optional
        /// for third-party deps until a stage-2.x sub-slice tightens
        /// the policy. Bundle verification uses the public Sigstore
        /// transparency log via `cosign verify-bundle`.
        #[serde(default)]
        sigstore: Option<String>,
    },
    /// Local path dependency. Skipped by the integrity checker
    /// because there's no upstream to attest.
    Path { path: String },
}

/// Git version specifier
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GitVersion {
    pub tag: Option<String>,
    pub branch: Option<String>,
    pub rev: Option<String>,
}

impl GitVersion {
    /// The fetcher selects tags and branches before considering a rev.
    pub(crate) fn pins_commit(&self) -> bool {
        self.tag.is_none()
            && self.branch.is_none()
            && self
                .rev
                .as_ref()
                .is_some_and(|r| r.len() == 40 && r.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    /// The version as part of a dependency-cache key: `tag-<t>`,
    /// `branch-<b>`, `rev-<r>` or `default`.
    pub fn cache_key(&self) -> String {
        if let Some(tag) = &self.tag {
            format!("tag-{}", tag)
        } else if let Some(branch) = &self.branch {
            format!("branch-{}", branch)
        } else if let Some(rev) = &self.rev {
            format!("rev-{}", rev)
        } else {
            "default".to_string()
        }
    }
}

/// Check a git dependency's `subdir`: a non-empty relative POSIX path
/// (`packages/json`) whose components are neither empty, `.` nor `..`,
/// without a backslash, a `#`, a `:` or a control character, so it can
/// only name a directory inside the repository's checkout. Returns the
/// path without a trailing `/`.
pub fn validate_subdir(subdir: &str) -> Result<String, String> {
    let trimmed = subdir.strip_suffix('/').unwrap_or(subdir);
    let bad = |why: &str| {
        Err(format!(
            "`subdir = \"{}\"` {}; write a relative path inside the repository \
             such as \"packages/json\"",
            subdir, why
        ))
    };
    if trimmed.is_empty() {
        return bad("is empty");
    }
    if trimmed.starts_with('/') {
        return bad("is absolute");
    }
    if let Some(c) = trimmed
        .chars()
        .find(|c| matches!(c, '\\' | '#' | ':') || c.is_control())
    {
        return bad(&format!("contains {:?}", c));
    }
    if trimmed
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return bad("has an empty, `.` or `..` component");
    }
    Ok(trimmed.to_string())
}

impl Dependency {
    /// Report missing manifest metadata without consulting fastc.lock.
    /// BuildContext checks the effective pins before fetching.
    pub fn integrity_warnings(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Dependency::Git {
            version,
            sha256,
            sigstore,
            ..
        } = self
        {
            // Must specify a rev — tags and branches can move and
            // are unsafe for supply-chain integrity.
            if version.rev.is_none() {
                out.push(format!(
                    "dependency '{}': missing commit `rev` — tags and branches can move; pin to a 40-char commit hash",
                    name
                ));
            }
            if sha256.is_none() {
                out.push(format!(
                    "dependency '{}': missing `sha256` content hash — record one with `fastc lock`",
                    name
                ));
            }
            // Sigstore is required for fastc-core deps. We can't tell
            // by URL alone whether a dep is fastc-core, so just warn
            // when missing — strict mode tightens to "required for
            // anything under github.com/fastc-core/".
            if sigstore.is_none() {
                out.push(format!(
                    "dependency '{}': missing `sigstore` bundle — every `fastc-core` package will be required to ship one once stage-1.8 lands",
                    name
                ));
            }
        }
        out
    }
}

impl Manifest {
    /// Load a manifest from a file
    pub fn load(path: &Path) -> Result<Self, ManifestError> {
        let content = std::fs::read_to_string(path).map_err(|e| ManifestError::Io {
            path: path.to_path_buf(),
            error: e.to_string(),
        })?;

        let manifest: Manifest = toml::from_str(&content).map_err(|e| ManifestError::Parse {
            path: path.to_path_buf(),
            error: e.to_string(),
        })?;
        manifest
            .check_dependency_shapes(&content)
            .map_err(|error| ManifestError::Parse {
                path: path.to_path_buf(),
                error,
            })?;
        manifest.check_compiler_version(path, crate::VERSION)?;
        if let Some(size) = manifest.cache.max_size.as_deref() {
            crate::cache_admin::parse_size(size).map_err(|e| ManifestError::Parse {
                path: path.to_path_buf(),
                error: format!("[cache] max_size: {}", e),
            })?;
        }
        Ok(manifest)
    }

    /// Reject dependency entries that parse but cannot mean what they
    /// say: a `subdir` that could leave the repository (see
    /// [`validate_subdir`]), and `path` next to `git` (a git dependency
    /// that lives in a subdirectory names it with `subdir`; `path` is for
    /// local path dependencies, and the untagged parse would otherwise
    /// drop it silently). `content` is the manifest's text.
    pub fn check_dependency_shapes(&self, content: &str) -> Result<(), String> {
        let mut names: Vec<&String> = self.dependencies.keys().collect();
        names.sort();
        for name in names {
            if let Dependency::Git {
                subdir: Some(sub), ..
            } = &self.dependencies[name]
            {
                validate_subdir(sub).map_err(|e| format!("dependency '{}': {}", name, e))?;
            }
        }
        let Ok(raw) = content.parse::<toml::Table>() else {
            return Ok(());
        };
        if let Some(deps) = raw.get("dependencies").and_then(|d| d.as_table()) {
            let mut names: Vec<&String> = deps.keys().collect();
            names.sort();
            for name in names {
                if let Some(entry) = deps[name].as_table()
                    && entry.contains_key("git")
                    && entry.contains_key("path")
                {
                    return Err(format!(
                        "dependency '{}' has both `git` and `path`; for a package in a \
                         subdirectory of a git repository write `subdir = \"...\"` \
                         (`path` is for local path dependencies)",
                        name
                    ));
                }
            }
        }
        Ok(())
    }

    /// Fail if `[package] fastc = "<req>"` excludes `compiler_version`.
    pub fn check_compiler_version(
        &self,
        path: &Path,
        compiler_version: &str,
    ) -> Result<(), ManifestError> {
        let Some(req) = self.package.fastc.as_deref() else {
            return Ok(());
        };
        let parsed = semver::VersionReq::parse(req).map_err(|e| ManifestError::Parse {
            path: path.to_path_buf(),
            error: format!(
                "`fastc = \"{}\"` is not a valid version requirement: {}",
                req, e
            ),
        })?;
        // fastC versions are MAJOR.MINOR (VERSIONING.md); semver wants a patch.
        let full = if compiler_version.matches('.').count() == 1 {
            format!("{}.0", compiler_version)
        } else {
            compiler_version.to_string()
        };
        let current = semver::Version::parse(&full).expect("compiler version is valid");
        if parsed.matches(&current) {
            Ok(())
        } else {
            Err(ManifestError::CompilerVersion {
                path: path.to_path_buf(),
                required: req.to_string(),
                found: compiler_version.to_string(),
            })
        }
    }

    /// Find the manifest file in the current directory or ancestors
    pub fn find(start: &Path) -> Option<std::path::PathBuf> {
        let mut current = start;
        loop {
            let manifest_path = current.join("fastc.toml");
            if manifest_path.exists() {
                return Some(manifest_path);
            }
            {
                let parent = current.parent()?;
                current = parent
            }
        }
    }
}

/// Errors that can occur when loading a manifest
#[derive(Debug)]
pub enum ManifestError {
    Io {
        path: std::path::PathBuf,
        error: String,
    },
    Parse {
        path: std::path::PathBuf,
        error: String,
    },
    CompilerVersion {
        path: std::path::PathBuf,
        required: String,
        found: String,
    },
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Io { path, error } => {
                write!(f, "failed to read {}: {}", path.display(), error)
            }
            ManifestError::Parse { path, error } => {
                write!(f, "failed to parse {}: {}", path.display(), error)
            }
            ManifestError::CompilerVersion {
                path,
                required,
                found,
            } => write!(
                f,
                "{} requires fastc {}, but this is fastc {}",
                path.display(),
                required,
                found
            ),
        }
    }
}

impl std::error::Error for ManifestError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_req(req: &str) -> Manifest {
        toml::from_str(&format!("[package]\nname = \"p\"\nfastc = \"{}\"\n", req)).unwrap()
    }

    #[test]
    fn compiler_version_requirement_is_enforced() {
        let p = Path::new("fastc.toml");
        assert!(with_req(">=1.0").check_compiler_version(p, "1.0").is_ok());
        assert!(with_req(">=1.0").check_compiler_version(p, "2.3.1").is_ok());
        let err = with_req(">=2.0")
            .check_compiler_version(p, "1.0")
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "fastc.toml requires fastc >=2.0, but this is fastc 1.0"
        );
        assert!(
            with_req("not a version")
                .check_compiler_version(p, "1.0")
                .is_err()
        );
    }

    #[test]
    fn manifest_without_requirement_accepts_any_compiler() {
        let m: Manifest = toml::from_str("[package]\nname = \"p\"\n").unwrap();
        assert!(
            m.check_compiler_version(Path::new("fastc.toml"), "0.0.1")
                .is_ok()
        );
    }

    #[test]
    fn verification_defaults_when_table_is_absent() {
        let m: Manifest = toml::from_str("[package]\nname = \"p\"\n").unwrap();
        assert_eq!(m.verification.default, VerifyLevel::V2);
        assert_eq!(
            m.verification.release,
            VerifyLevel::V3,
            "V3 by default since 2.0 (#50)"
        );
        assert!(!m.verification.allow_unknown);
        assert!(!m.verification.allow_runtime_checks);
        assert_eq!(m.verification.policy(false, None).level, VerifyLevel::V2);
        assert_eq!(m.verification.policy(true, None).level, VerifyLevel::V3);
    }

    #[test]
    fn verification_table_parses_and_partial_tables_keep_defaults() {
        let m: Manifest = toml::from_str(
            "[package]\nname = \"p\"\n\n[verification]\ndefault = \"V1\"\nallow_unknown = true\n",
        )
        .unwrap();
        assert_eq!(m.verification.default, VerifyLevel::V1);
        assert_eq!(m.verification.release, VerifyLevel::V3);
        assert!(m.verification.allow_unknown);
        let p = m.verification.policy(true, Some(VerifyLevel::V0));
        assert_eq!(p.level, VerifyLevel::V0, "--level overrides the manifest");
        assert!(p.allow_unknown);
    }

    #[test]
    fn verification_rejects_bad_levels_and_unknown_keys() {
        let err = toml::from_str::<Manifest>(
            "[package]\nname = \"p\"\n\n[verification]\nrelease = \"V4\"\n",
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("invalid verification level \"V4\"") && err.contains("\"V3\""),
            "{}",
            err
        );
        let err = toml::from_str::<Manifest>(
            "[package]\nname = \"p\"\n\n[verification]\nstrict = true\n",
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("unknown field `strict`") && err.contains("allow_unknown"),
            "{}",
            err
        );
    }

    #[test]
    fn test_parse_minimal_manifest() {
        let toml = r#"
[package]
name = "test_project"
"#;
        let manifest: Manifest = toml::from_str(toml).unwrap();
        assert_eq!(manifest.package.name, "test_project");
        assert_eq!(manifest.package.version, "0.1.0");
        assert_eq!(manifest.package.project_type, ProjectType::Binary);
    }

    #[test]
    fn test_parse_full_manifest() {
        let toml = r#"
[package]
name = "my_lib"
version = "1.2.3"
type = "library"

[build]
include_dirs = ["include", "vendor"]
link_libs = ["nng", "pthread"]

[dependencies]
mylib = { git = "https://github.com/user/mylib", tag = "v1.0.0" }
utils = { git = "https://github.com/user/utils", branch = "main" }
local = { path = "../local_lib" }
"#;
        let manifest: Manifest = toml::from_str(toml).unwrap();
        assert_eq!(manifest.package.name, "my_lib");
        assert_eq!(manifest.package.version, "1.2.3");
        assert_eq!(manifest.package.project_type, ProjectType::Library);
        assert_eq!(manifest.build.include_dirs, vec!["include", "vendor"]);
        assert_eq!(manifest.build.link_libs, vec!["nng", "pthread"]);
        assert_eq!(manifest.dependencies.len(), 3);
    }

    #[test]
    fn test_integrity_warnings_flag_missing_pin() {
        // A dep using a moving tag, no sha256, no sigstore — the
        // worst-case supply-chain shape. Should produce three
        // warnings.
        let toml = r#"
[package]
name = "p"

[dependencies]
risky = { git = "https://github.com/x/y", tag = "v1.0.0" }
"#;
        let manifest: Manifest = toml::from_str(toml).unwrap();
        let warns = manifest.dependencies["risky"].integrity_warnings("risky");
        assert_eq!(warns.len(), 3);
        assert!(warns.iter().any(|w| w.contains("rev")));
        assert!(warns.iter().any(|w| w.contains("sha256")));
        assert!(warns.iter().any(|w| w.contains("sigstore")));
    }

    #[test]
    fn test_integrity_warnings_clean_when_fully_pinned() {
        let toml = r#"
[package]
name = "p"

[dependencies]
safe = { git = "https://github.com/fastc-core/json", rev = "abc1234567890abc1234567890abc1234567890a", sha256 = "0000000000000000000000000000000000000000000000000000000000000000", sigstore = "vendor/json.sigstore.json" }
"#;
        let manifest: Manifest = toml::from_str(toml).unwrap();
        let warns = manifest.dependencies["safe"].integrity_warnings("safe");
        assert!(warns.is_empty(), "expected no warnings, got: {:?}", warns);
    }

    #[test]
    fn test_path_dep_has_no_integrity_warnings() {
        // Local path deps are exempt — there's no upstream to
        // attest to.
        let toml = r#"
[package]
name = "p"

[dependencies]
local = { path = "../utils" }
"#;
        let manifest: Manifest = toml::from_str(toml).unwrap();
        let warns = manifest.dependencies["local"].integrity_warnings("local");
        assert!(warns.is_empty());
    }
}
