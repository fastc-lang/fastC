//! Dependency and module resolution for FastC
//!
//! This module handles:
//! - Parsing fastc.toml manifest files
//! - Resolving module paths (mod declarations)
//! - Loading and expanding module files
//! - Fetching Git-based dependencies
//! - Managing the dependency cache
//! - Lock file management for reproducible builds

/// Dependencies and the prelude share the root module namespace.
pub fn validate_dependency_name(name: &str) -> Result<(), String> {
    let module = dep_module_name(name);
    if crate::prelude::is_module(&module) {
        return Err(format!(
            "dependency '{name}' conflicts with prelude module '{module}'. Rename the dependency in fastc.toml or use `fastc add` with `--name my_{module}`"
        ));
    }
    Ok(())
}

mod cache;
mod fetcher;
mod integrity;
mod loader;
mod lockfile;
mod manifest;
mod resolver;
mod sigstore;

pub use cache::Cache;
pub use fetcher::{FetchError, Fetcher};
pub use integrity::{IntegrityError, hash_tree, verify_tree};
pub(crate) use loader::parse_at;
pub use loader::{LoaderError, ModuleLoader, with_overlay};
pub use lockfile::{LockedEmbed, LockedPackage, Lockfile, LockfileError};
pub use manifest::{
    CacheConfig, Dependency, EmbedSpec, GitVersion, LintsConfig, Manifest, ManifestError, Package,
    ProjectType, VerificationConfig, validate_subdir,
};
pub use resolver::{ModuleError, ModuleResolver, ResolvedModule, dep_module_name};
pub use sigstore::{SigstoreOutcome, verify as verify_sigstore};
