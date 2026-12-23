//! Git-based dependency fetching
//!
//! Fetches dependencies from Git repositories

use git2::build::RepoBuilder;
use git2::{FetchOptions, Oid, RemoteCallbacks, Repository};
use std::path::Path;

use super::cache::Cache;
use super::manifest::{Dependency, GitVersion};

/// Fetches dependencies from Git repositories
pub struct Fetcher {
    cache: Cache,
}

impl Fetcher {
    /// Create a new fetcher with the default cache
    pub fn new() -> Option<Self> {
        Some(Self {
            cache: Cache::new()?,
        })
    }

    /// Create a fetcher with a custom cache
    pub fn with_cache(cache: Cache) -> Self {
        Self { cache }
    }

    /// Fetch a dependency if not already cached
    ///
    /// Returns the path to the fetched dependency
    /// Returns the path to the fetched dependency: the package directory,
    /// which for a dependency with a `subdir` is that directory of the
    /// checkout.
    pub fn fetch(&self, name: &str, dep: &Dependency) -> Result<std::path::PathBuf, FetchError> {
        match dep {
            Dependency::Git {
                git,
                version,
                subdir,
                ..
            } => self.fetch_git(name, git, version, subdir.as_deref()),
            Dependency::Path { path } => {
                // Local paths don't need fetching
                let path = std::path::PathBuf::from(path);
                if !path.exists() {
                    return Err(FetchError::PathNotFound(path));
                }
                Ok(path)
            }
        }
    }

    /// The cache key of a git dependency's checkout: the version, and
    /// the subdirectory when there is one (two packages of one
    /// repository get separate checkouts, so each is hashed and pinned on
    /// its own).
    fn checkout_key(version: &GitVersion, subdir: Option<&str>) -> String {
        match subdir {
            Some(sub) => format!("{}#{}", version.cache_key(), sub.trim_end_matches('/')),
            None => version.cache_key(),
        }
    }

    /// Where a git dependency is (or would be) in the cache: the package
    /// directory, `<checkout>/<subdir>` for a dependency with a `subdir`.
    /// Does not fetch.
    pub fn package_dir(
        &self,
        name: &str,
        url: &str,
        version: &GitVersion,
        subdir: Option<&str>,
    ) -> std::path::PathBuf {
        let root = self
            .cache
            .dep_path(name, url, &Self::checkout_key(version, subdir));
        match subdir {
            Some(sub) => root.join(sub.trim_end_matches('/')),
            None => root,
        }
    }

    /// Fetch a Git dependency
    fn fetch_git(
        &self,
        name: &str,
        url: &str,
        version: &GitVersion,
        subdir: Option<&str>,
    ) -> Result<std::path::PathBuf, FetchError> {
        let subdir = subdir
            .map(super::manifest::validate_subdir)
            .transpose()
            .map_err(FetchError::Subdir)?;
        let subdir = subdir.as_deref();
        let key = Self::checkout_key(version, subdir);
        let dest = self.cache.dep_path(name, url, &key);
        let package = self.package_dir(name, url, version, subdir);

        // Check if already cached
        if package.join("fastc.toml").exists() {
            return Self::checked_package_dir(&dest, &package, subdir);
        }

        // Ensure parent directory exists
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| FetchError::Io(e.to_string()))?;
        }
        // A checkout without the package (an interrupted clone, or a
        // subdirectory missing at this version) is cloned again.
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| FetchError::Io(e.to_string()))?;
        }

        // Clone the repository
        self.clone_repo(url, &dest, version)?;

        Self::checked_package_dir(&dest, &package, subdir)
    }

    /// `package`, after checking that it is a directory inside the
    /// checkout `root` (a symbolic link in the repository cannot point
    /// the package outside it) that holds a `fastc.toml`.
    fn checked_package_dir(
        root: &Path,
        package: &Path,
        subdir: Option<&str>,
    ) -> Result<std::path::PathBuf, FetchError> {
        let Some(sub) = subdir else {
            return Ok(package.to_path_buf());
        };
        let (Ok(real_root), Ok(real_package)) = (root.canonicalize(), package.canonicalize())
        else {
            return Err(FetchError::Subdir(format!(
                "the repository has no directory `{}` at this version",
                sub
            )));
        };
        if !real_package.starts_with(&real_root) || !real_package.is_dir() {
            return Err(FetchError::Subdir(format!(
                "`{}` is not a directory inside the repository",
                sub
            )));
        }
        if !package.join("fastc.toml").exists() {
            return Err(FetchError::Subdir(format!(
                "`{}` has no fastc.toml: it is not a package",
                sub
            )));
        }
        Ok(package.to_path_buf())
    }

    /// Clone a Git repository
    fn clone_repo(&self, url: &str, dest: &Path, version: &GitVersion) -> Result<(), FetchError> {
        // Set up callbacks for progress (could be extended for authentication)
        let mut callbacks = RemoteCallbacks::new();
        callbacks.transfer_progress(|_stats| {
            // Could report progress here
            true
        });

        let mut fetch_options = FetchOptions::new();
        fetch_options.remote_callbacks(callbacks);

        let mut builder = RepoBuilder::new();
        builder.fetch_options(fetch_options);

        // Clone the repository
        let repo = builder
            .clone(url, dest)
            .map_err(|e| FetchError::Git(e.to_string()))?;

        // Checkout the specific version
        self.checkout_version(&repo, version)?;

        Ok(())
    }

    /// Checkout a specific version (tag, branch, or rev)
    fn checkout_version(&self, repo: &Repository, version: &GitVersion) -> Result<(), FetchError> {
        let refspec = if let Some(tag) = &version.tag {
            // For tags, try refs/tags/TAG first
            format!("refs/tags/{}", tag)
        } else if let Some(branch) = &version.branch {
            format!("refs/remotes/origin/{}", branch)
        } else if let Some(rev) = &version.rev {
            rev.clone()
        } else {
            // Default to HEAD (already at default branch after clone)
            return Ok(());
        };

        // Find the reference
        let reference = if version.rev.is_some() {
            // For revisions, look up the commit directly
            let oid = Oid::from_str(&refspec)
                .map_err(|e| FetchError::Git(format!("invalid revision: {}", e)))?;
            let commit = repo
                .find_commit(oid)
                .map_err(|e| FetchError::Git(format!("commit not found: {}", e)))?;
            repo.checkout_tree(commit.as_object(), None)
                .map_err(|e| FetchError::Git(format!("failed to checkout: {}", e)))?;
            repo.set_head_detached(oid)
                .map_err(|e| FetchError::Git(format!("failed to checkout: {}", e)))?;
            return Ok(());
        } else {
            repo.find_reference(&refspec)
                .map_err(|e| FetchError::Git(format!("reference '{}' not found: {}", refspec, e)))?
        };

        // Checkout the reference
        let commit = reference
            .peel_to_commit()
            .map_err(|e| FetchError::Git(format!("failed to resolve commit: {}", e)))?;

        repo.checkout_tree(commit.as_object(), None)
            .map_err(|e| FetchError::Git(format!("failed to checkout: {}", e)))?;

        repo.set_head(reference.name().unwrap_or(&refspec))
            .map_err(|e| FetchError::Git(format!("failed to set HEAD: {}", e)))?;

        Ok(())
    }

    /// Convert version specifier to a string for caching
    #[cfg(test)]
    fn version_string(&self, version: &GitVersion) -> String {
        version.cache_key()
    }

    /// Get the cache being used
    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    /// The checkout a package directory returned by [`Fetcher::fetch`] is
    /// in: `package` itself, or for a dependency with a `subdir` the
    /// directory that many levels up.
    pub fn checkout_root(package: &Path, subdir: Option<&str>) -> std::path::PathBuf {
        let depth = subdir.map_or(0, |s| s.trim_end_matches('/').split('/').count());
        package
            .ancestors()
            .nth(depth)
            .unwrap_or(package)
            .to_path_buf()
    }

    /// Read the current HEAD commit hash for a fetched dependency, whose
    /// checkout is at `path` (see [`Fetcher::checkout_root`]).
    pub fn head_commit(path: &Path) -> Result<String, FetchError> {
        let repo = Repository::open(path).map_err(|e| FetchError::Git(e.to_string()))?;
        let head = repo.head().map_err(|e| FetchError::Git(e.to_string()))?;
        let commit = head
            .peel_to_commit()
            .map_err(|e| FetchError::Git(e.to_string()))?;
        Ok(commit.id().to_string())
    }
}

/// Errors that can occur during fetching
#[derive(Debug)]
pub enum FetchError {
    /// Git operation failed
    Git(String),
    /// IO error
    Io(String),
    /// Path dependency not found
    PathNotFound(std::path::PathBuf),
    /// A git dependency's `subdir` is invalid or is not a package at the
    /// fetched version.
    Subdir(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Git(msg) => write!(f, "git error: {}", msg),
            FetchError::Io(msg) => write!(f, "io error: {}", msg),
            FetchError::PathNotFound(path) => {
                write!(f, "path dependency not found: {}", path.display())
            }
            FetchError::Subdir(msg) => write!(f, "subdir: {}", msg),
        }
    }
}

impl std::error::Error for FetchError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_string() {
        let fetcher = Fetcher::with_cache(Cache::with_dir(std::path::PathBuf::from("/tmp")));

        assert_eq!(
            fetcher.version_string(&GitVersion {
                tag: Some("v1.0.0".to_string()),
                ..Default::default()
            }),
            "tag-v1.0.0"
        );

        assert_eq!(
            fetcher.version_string(&GitVersion {
                branch: Some("main".to_string()),
                ..Default::default()
            }),
            "branch-main"
        );

        assert_eq!(fetcher.version_string(&GitVersion::default()), "default");
    }

    /// `fastc add` / `fastc fetch` of an https:// URL needs libgit2's
    /// TLS support. git2 0.21 dropped `https` from its default
    /// features, which silently broke every https fetch.
    #[test]
    fn libgit2_is_built_with_https() {
        assert!(
            git2::Version::get().https(),
            "git2 must be built with the `https` feature"
        );
    }
}
