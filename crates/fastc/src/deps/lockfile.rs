//! Lock file management for reproducible builds
//!
//! The lock file (fastc.lock) records exact versions of dependencies
//! to ensure reproducible builds.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// A lock file recording exact dependency versions
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Lockfile {
    /// Packages in the lock file
    #[serde(default, rename = "package")]
    pub packages: Vec<LockedPackage>,
    /// Embedded data files (since 1.6, RFC 0026), sorted by name. A
    /// fastC before 1.6 ignores them.
    #[serde(default, rename = "embed")]
    pub embeds: Vec<LockedEmbed>,
}

/// An embedded data file as `fastc.lock` records it: what it is called,
/// where it is, and the hash its contents must have. A build whose file
/// no longer has this hash fails until the change is accepted with
/// `fastc lock --force`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedEmbed {
    /// The `[embed]` key.
    pub name: String,
    /// The file, relative to the project root, with `/` separators.
    pub path: String,
    /// Its size in bytes.
    pub size: u64,
    /// SHA-256 of its contents, lowercase hex.
    pub sha256: String,
}

/// A locked package with exact version information.
///
/// Stage 1.7 added `sha256`: the content-hash of the fetched tree
/// (sans `.git/`). It's the verifier's source of truth when the
/// manifest entry doesn't carry its own `sha256`. The build cross-
/// checks both: if both are set and disagree, the build fails;
/// if only one is set, that one is enforced; if neither, the build
/// warns but proceeds (gradual-adoption escape hatch).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedPackage {
    /// Package name
    pub name: String,
    /// Package version
    pub version: String,
    /// Source specification
    pub source: String,
    /// Resolved Git commit hash (if applicable)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    /// The package's directory inside the repository, for a git
    /// dependency with a `subdir` (a repository of several packages).
    /// `resolved` is the repository's commit; `sha256` hashes this
    /// subtree only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdir: Option<String>,
    /// Content-tree SHA-256 (lowercase hex) recorded at fetch time.
    /// Written by `fastc lock`; verified on every subsequent fetch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Dependencies of this package
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<String>,
}

impl Lockfile {
    /// Create a new empty lockfile
    pub fn new() -> Self {
        Self::default()
    }

    /// Load a lockfile from a path
    pub fn load(path: &Path) -> Result<Self, LockfileError> {
        let content = std::fs::read_to_string(path).map_err(|e| LockfileError::Io {
            path: path.to_path_buf(),
            error: e.to_string(),
        })?;

        toml::from_str(&content).map_err(|e| LockfileError::Parse {
            path: path.to_path_buf(),
            error: e.to_string(),
        })
    }

    /// Save the lockfile to a path
    pub fn save(&self, path: &Path) -> Result<(), LockfileError> {
        let content = self.to_string();
        std::fs::write(path, content).map_err(|e| LockfileError::Io {
            path: path.to_path_buf(),
            error: e.to_string(),
        })
    }

    /// Add or update a package in the lockfile
    pub fn add_package(&mut self, pkg: LockedPackage) {
        // Remove existing entry for this package
        self.packages.retain(|p| p.name != pkg.name);
        self.packages.push(pkg);
        // Keep sorted for deterministic output
        self.packages.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// Get a package by name
    pub fn get_package(&self, name: &str) -> Option<&LockedPackage> {
        self.packages.iter().find(|p| p.name == name)
    }

    /// Check if a package is locked
    pub fn is_locked(&self, name: &str) -> bool {
        self.packages.iter().any(|p| p.name == name)
    }

    /// Record `e`, replacing an entry of the same name.
    pub fn add_embed(&mut self, e: LockedEmbed) {
        self.embeds.retain(|x| x.name != e.name);
        self.embeds.push(e);
        self.embeds.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// The recorded embed called `name`.
    pub fn get_embed(&self, name: &str) -> Option<&LockedEmbed> {
        self.embeds.iter().find(|e| e.name == name)
    }

    /// Create a lookup map for quick access
    pub fn as_map(&self) -> HashMap<String, &LockedPackage> {
        self.packages.iter().map(|p| (p.name.clone(), p)).collect()
    }
}

impl std::fmt::Display for Lockfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "# This file is auto-generated by fastc. Do not edit.")?;
        writeln!(
            f,
            "# Commit this file to version control for reproducible builds."
        )?;
        writeln!(f)?;

        for pkg in &self.packages {
            writeln!(f, "[[package]]")?;
            writeln!(f, "name = \"{}\"", pkg.name)?;
            writeln!(f, "version = \"{}\"", pkg.version)?;
            writeln!(f, "source = \"{}\"", pkg.source)?;
            if let Some(resolved) = &pkg.resolved {
                writeln!(f, "resolved = \"{}\"", resolved)?;
            }
            if let Some(subdir) = &pkg.subdir {
                writeln!(f, "subdir = \"{}\"", subdir)?;
            }
            if let Some(sha256) = &pkg.sha256 {
                writeln!(f, "sha256 = \"{}\"", sha256)?;
            }
            if !pkg.dependencies.is_empty() {
                write!(f, "dependencies = [")?;
                for (i, dep) in pkg.dependencies.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "\"{}\"", dep)?;
                }
                writeln!(f, "]")?;
            }
            writeln!(f)?;
        }

        for e in &self.embeds {
            writeln!(f, "[[embed]]")?;
            // Quoted and escaped as TOML strings.
            writeln!(f, "name = {}", toml::Value::String(e.name.clone()))?;
            writeln!(f, "path = {}", toml::Value::String(e.path.clone()))?;
            writeln!(f, "size = {}", e.size)?;
            writeln!(f, "sha256 = \"{}\"", e.sha256)?;
            writeln!(f)?;
        }

        Ok(())
    }
}

/// Errors that can occur with lockfiles
#[derive(Debug)]
pub enum LockfileError {
    /// IO error
    Io {
        path: std::path::PathBuf,
        error: String,
    },
    /// Parse error
    Parse {
        path: std::path::PathBuf,
        error: String,
    },
}

impl std::fmt::Display for LockfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockfileError::Io { path, error } => {
                write!(f, "failed to read {}: {}", path.display(), error)
            }
            LockfileError::Parse { path, error } => {
                write!(f, "failed to parse {}: {}", path.display(), error)
            }
        }
    }
}

impl std::error::Error for LockfileError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lockfile_roundtrip() {
        let mut lockfile = Lockfile::new();
        lockfile.add_package(LockedPackage {
            name: "mylib".to_string(),
            version: "1.0.0".to_string(),
            source: "git+https://github.com/user/mylib?tag=v1.0.0".to_string(),
            resolved: Some("abc123def456".to_string()),
            subdir: Some("packages/mylib".to_string()),
            sha256: Some(
                "0000000000000000000000000000000000000000000000000000000000000000".to_string(),
            ),
            dependencies: vec!["utils".to_string()],
        });
        lockfile.add_package(LockedPackage {
            name: "utils".to_string(),
            version: "0.5.0".to_string(),
            source: "git+https://github.com/user/utils?branch=main".to_string(),
            resolved: Some("789xyz".to_string()),
            subdir: None,
            sha256: None,
            dependencies: vec![],
        });

        let serialized = lockfile.to_string();
        let parsed: Lockfile = toml::from_str(&serialized).unwrap();

        assert_eq!(parsed.packages.len(), 2);
        assert_eq!(parsed.packages[0].name, "mylib");
        assert_eq!(parsed.packages[0].subdir.as_deref(), Some("packages/mylib"));
        assert_eq!(parsed.packages[1].name, "utils");
        assert_eq!(parsed.packages[1].subdir, None);
        assert!(!serialized.contains("subdir = \"\""), "{}", serialized);
    }

    #[test]
    fn test_add_package_replaces_existing() {
        let mut lockfile = Lockfile::new();

        lockfile.add_package(LockedPackage {
            name: "test".to_string(),
            version: "1.0.0".to_string(),
            source: "old".to_string(),
            resolved: None,
            subdir: None,
            sha256: None,
            dependencies: vec![],
        });

        lockfile.add_package(LockedPackage {
            name: "test".to_string(),
            version: "2.0.0".to_string(),
            source: "new".to_string(),
            resolved: None,
            subdir: None,
            sha256: None,
            dependencies: vec![],
        });

        assert_eq!(lockfile.packages.len(), 1);
        assert_eq!(lockfile.packages[0].version, "2.0.0");
    }
}
