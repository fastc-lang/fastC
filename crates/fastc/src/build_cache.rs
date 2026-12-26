//! Stage-1.7 follow-up (H4) — global build cache for emitted C.
//!
//! Hashes `(source_text, fastc_version, safety_level, target_triple)`,
//! the project's other inputs and the verification context
//! ([`verification_key`]: level, solver and its budget) and stores the resulting C output under
//! `~/Library/Caches/fastc/build/<hex>.c` (or
//! `~/.cache/fastc/build/<hex>.c` on Linux). A subsequent compile
//! with the same inputs reads the cached C verbatim instead of
//! re-running the full lex → parse → resolve → typecheck → mono →
//! lower → emit pipeline.
//!
//! This is the on-disk persistence layer that complements the
//! in-process Salsa query cache from stage 0.8. Salsa gives us
//! "the same `fastc compile` invocation doesn't redo work";
//! `build_cache` gives us "two invocations against the same source
//! / version / target share work."
//!
//! ## What we do NOT cache
//!
//! - The header (`.h`) output. Cheap to regenerate; would add a
//!   second cache key for marginal savings.
//! - The discharge report. That's cached by the SMT layer itself
//!   under `.fastc/cache/discharge/`.
//! - The linked binary. That's a cc invocation, not a fastc one;
//!   caching it would conflate compiler caches.
//!
//! ## Why a separate disk layout from the discharge cache
//!
//! The discharge cache lives next to the *project* (`.fastc/cache/`)
//! so it ships with the source tree if a user wants to vendor it.
//! The build cache lives in `~/Library/Caches/` because it's a
//! machine-local performance store: the same `(source, version,
//! target)` triple compiles to the same C on any machine, but the
//! cache itself is not meant to be checked into a repo.

use std::path::PathBuf;

use crate::db::sha256;

/// Identity of the running compiler for cache keys: the crate version
/// plus the size and mtime of the `fastc` executable. The version alone
/// is not enough: a compiler rebuilt from source without a version bump
/// would otherwise be served C emitted by an older build. Computed once
/// per process.
pub fn compiler_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let exe = std::env::current_exe()
            .and_then(std::fs::metadata)
            .ok()
            .map(|m| {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                format!("{}-{}", m.len(), mtime)
            })
            .unwrap_or_else(|| "unknown-exe".to_string());
        format!("{}+{}", env!("CARGO_PKG_VERSION"), exe)
    })
}

/// The verification context of a compile, for build cache keys (#226):
/// everything besides the sources that can change whether verification
/// passes or which runtime checks the C keeps. That is the policy (level,
/// `allow_unknown` and `require_termination`), which tiers run, the
/// solver's resource limit, whether the Z3-backed lints run, and the
/// solver itself
/// ([`crate::discharge::SmtBackend::identity`]: `none` without Z3, else
/// its version and size, never its path; with a mode other than `z3`,
/// the mode and each solver it runs, #90). The solver is the one detected
/// now, whether or not `cfg` enables the SMT tier: the pipeline switches
/// it on for `@verify(V3)`, `@example` and `@panics(never)`, so a compile
/// made without Z3 never answers one made with it, nor the reverse.
///
/// The wall-clock safety net is not part of it: a compile where it fired
/// is never stored.
pub fn verification_key(
    cfg: &crate::discharge::DischargeConfig,
    policy: &crate::verify::VerifyPolicy,
) -> String {
    format!(
        "effects=4 level={} allow_unknown={} allow_runtime_checks={} smt={} syntactic={} rlimit={} \
         rlimit_max={} lint_smt={} solver={}{}",
        policy.level,
        policy.allow_unknown,
        policy.allow_runtime_checks,
        cfg.enable,
        cfg.syntactic,
        cfg.smt_rlimit,
        cfg.rlimit_max(),
        cfg.lint_smt,
        crate::discharge::SmtBackend::detect_for(cfg.solver).identity(),
        // Only when set, so other keys are unchanged (#294).
        if policy.require_termination {
            " require_termination"
        } else {
            ""
        }
    )
}

/// What goes into the cache key. Identical keys produce identical
/// cached C, so any field that affects code generation must be here.
#[derive(Debug, Clone)]
pub struct CacheKey<'a> {
    pub source: &'a str,
    /// The input file name as given, which the C's `#line` directives
    /// carry (#193). The same source compiled under another name or
    /// from another directory must not reuse C that names the first.
    pub filename: &'a str,
    pub fastc_version: &'a str,
    pub safety_level: &'a str,
    pub target_triple: Option<&'a str>,
    pub emit_header: bool,
    /// `--strict` flag — affects whether warnings become errors,
    /// which can change whether a compile succeeds.
    pub strict: bool,
    /// SHA-256 of the project's resolved deps. Computed from the
    /// `sha256` fields of every locked dep in `fastc.lock`, sorted
    /// by name. Changing a dep version, adding a dep, or removing
    /// one flips this hash. `None` for single-file compiles with
    /// no dep graph.
    pub dep_content_hash: Option<&'a str>,
    /// [`verification_key`] of the compile: the level and the solver
    /// decide verdicts and which checks the C keeps (#226).
    pub verification: &'a str,
}

impl<'a> CacheKey<'a> {
    /// Hex-encoded SHA-256 of the key fields concatenated with `\0`
    /// separators so two distinct fields can't collide via
    /// concatenation.
    pub fn hash_hex(&self) -> String {
        let mut buf: Vec<u8> = Vec::with_capacity(self.source.len() + 128);
        buf.extend_from_slice(self.source.as_bytes());
        buf.push(0);
        buf.extend_from_slice(self.filename.as_bytes());
        buf.push(0);
        buf.extend_from_slice(self.fastc_version.as_bytes());
        buf.push(0);
        buf.extend_from_slice(self.safety_level.as_bytes());
        buf.push(0);
        buf.extend_from_slice(self.target_triple.unwrap_or("native").as_bytes());
        buf.push(0);
        buf.push(if self.emit_header { 1 } else { 0 });
        buf.push(if self.strict { 1 } else { 0 });
        buf.push(0);
        buf.extend_from_slice(self.dep_content_hash.unwrap_or("nodeps").as_bytes());
        buf.push(0);
        buf.extend_from_slice(self.verification.as_bytes());
        hex_encode(&sha256(&buf))
    }
}

/// Where the build cache lives. Returns `None` on platforms where
/// `dirs::cache_dir()` can't resolve a home (extremely rare —
/// containers running as uid 0 with no /root sometimes hit this).
fn artifact_dir(kind: &str) -> Option<PathBuf> {
    // Proof-cache isolation alone cannot force regeneration: a project
    // hit returns C and the ledger before the verifier runs.
    if std::env::var("FASTC_BUILD_CACHE").as_deref() == Ok("0") {
        return None;
    }
    Some(crate::cache_admin::user_cache()?.join(kind))
}

fn artifact_path(hex: &str) -> Option<PathBuf> {
    Some(artifact_dir("build")?.join(format!("{}.c", hex)))
}

/// Look up the cached C output for `key`. Returns `Some(c_code)`
/// on hit, `None` on miss or read error.
pub fn lookup(key: &CacheKey<'_>) -> Option<String> {
    let path = artifact_path(&key.hash_hex())?;
    let c = std::fs::read_to_string(&path).ok()?;
    // A hit refreshes the mtime, so `fastc cache clean` evicts LRU.
    crate::cache_admin::touch(&path);
    Some(c)
}

/// Store the C output for `key`. Failures are silent — a build
/// that emits cleanly shouldn't fail just because the cache dir
/// is unwriteable.
pub fn store(key: &CacheKey<'_>, c_code: &str) {
    let Some(path) = artifact_path(&key.hash_hex()) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = write_atomic(&path, c_code);
}

/// Write `contents` to `path` so concurrent readers see either the old
/// file or the complete new one, never a partial write: write a unique
/// temp file in the same directory, then rename over the target.
/// Parallel builds (e.g. the cross-compile tests) share this cache.
pub(crate) fn write_atomic(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // The counter keeps two threads of one process apart (proofs run in
    // parallel, #231) even when the clock reads the same for both.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp.{}.{}.{}", std::process::id(), nanos, seq));
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// M1 project-level cache. The path layout uses a separate
/// `project/` subdirectory so single-file and multi-file builds
/// don't collide on the same hash space. Each cached project key
/// gets two artifacts stored next to each other — `<hex>.c` and
/// `<hex>.h` (when a header was emitted).
fn project_dir() -> Option<PathBuf> {
    artifact_dir("project")
}

fn project_paths(hex: &str) -> Option<(PathBuf, PathBuf)> {
    let dir = project_dir()?;
    Some((
        dir.join(format!("{}.c", hex)),
        dir.join(format!("{}.h", hex)),
    ))
}

/// Look up a cached multi-source build by project key. Returns
/// `Some((c_code, optional_header))` on hit; `None` on miss or
/// read error. The header is `None` when no `.h` was cached
/// alongside (the project didn't request `emit_header`).
pub fn lookup_project(project_key: &str) -> Option<(String, Option<String>)> {
    let (c_path, h_path) = project_paths(project_key)?;
    let c = std::fs::read_to_string(&c_path).ok()?;
    let h = std::fs::read_to_string(&h_path).ok();
    // Eviction removes the `.c` before the `.h`. If the `.h` was missing
    // because an eviction ran between the two reads, the `.c` is gone
    // now too: report a miss rather than C without its header.
    if h.is_none() && !c_path.exists() {
        return None;
    }
    // A hit refreshes the mtime, so `fastc cache clean` evicts LRU.
    crate::cache_admin::touch(&c_path);
    if h.is_some() {
        crate::cache_admin::touch(&h_path);
    }
    Some((c, h))
}

/// Look up a file stored next to a cached project build with
/// [`store_project_extra`] (`<key>.<name>`).
pub fn lookup_project_extra(project_key: &str, name: &str) -> Option<String> {
    let path = project_dir()?.join(format!("{}.{}", project_key, name));
    let text = std::fs::read_to_string(&path).ok()?;
    crate::cache_admin::touch(&path);
    Some(text)
}

/// Store a file next to a project build (the assumptions ledger, #183),
/// as `<key>.<name>`. `name` has no dot, so `fastc cache` counts and
/// evicts it with the build's `.c` and `.h`. Written before the build
/// itself, so a reader that finds the build finds it too. Failures are
/// swallowed, as for [`store_project`].
pub fn store_project_extra(project_key: &str, name: &str, text: &str) {
    let Some(dir) = project_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let _ = write_atomic(&dir.join(format!("{}.{}", project_key, name)), text);
}

/// Store a successful build under the given project key. Failures
/// are swallowed silently so a permission problem on the cache
/// directory doesn't fail the user's build. Future lookups will
/// just see a miss and re-compile.
pub fn store_project(project_key: &str, c_code: &str, header: Option<&str>) {
    let Some((c_path, h_path)) = project_paths(project_key) else {
        return;
    };
    if let Some(parent) = c_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Header first: a reader that finds the `.c` must also find its `.h`.
    if let Some(h) = header {
        let _ = write_atomic(&h_path, h);
    } else {
        let _ = std::fs::remove_file(&h_path);
    }
    let _ = write_atomic(&c_path, c_code);
}

/// A standalone entry or a project's example can load sibling modules
/// outside the `src/` tree covered by `project_inputs_hash`. In that case
/// skip the whole-file shortcut; the ordinary proof caches still apply.
pub fn modules_covered(source_path: &std::path::Path, source: &str) -> bool {
    if !source.contains("mod") {
        return true;
    }
    if let Ok(entry) = source_path.canonicalize()
        && let Some(manifest) = entry.parent().and_then(crate::deps::Manifest::find)
        && let Some(root) = manifest.parent()
        && entry.starts_with(root.join("src"))
    {
        return true;
    }
    !crate::lexer::Lexer::new(source).any(|t| matches!(t.node, crate::lexer::Token::Mod))
}

/// A hash of the project inputs a compile of `source_path` can read
/// besides the file itself: every `.fc` under `src/`, every spec file
/// under `specs/`, and `fastc.toml`, `fastc.lock` and `specs.lock`.
/// `None` outside a project. `fastc compile` puts it in its cache key so
/// a changed module or spec file is never answered from the cache.
pub fn project_inputs_hash(source_path: &std::path::Path) -> Option<String> {
    fn walk(dir: &std::path::Path, ext: &str, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, ext, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
                out.push(p);
            }
        }
    }
    let abs = std::path::absolute(source_path).ok()?;
    let root = crate::deps::Manifest::find(abs.parent()?)?
        .parent()?
        .to_path_buf();
    let mut files = Vec::new();
    walk(&root.join("src"), "fc", &mut files);
    walk(
        &root.join(crate::specfile::SPEC_DIR),
        crate::specfile::SPEC_EXT,
        &mut files,
    );
    files.sort();
    for name in ["fastc.toml", "fastc.lock", crate::specgate::LOCK_FILE] {
        files.push(root.join(name));
    }
    let mut buf = Vec::new();
    for f in &files {
        buf.extend_from_slice(
            f.strip_prefix(&root)
                .unwrap_or(f)
                .to_string_lossy()
                .as_bytes(),
        );
        buf.push(0);
        if let Ok(bytes) = std::fs::read(f) {
            buf.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
            buf.extend_from_slice(&bytes);
        }
        buf.push(0);
    }
    Some(hex_encode(&sha256(&buf)))
}

fn hex_encode(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes.iter() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_a() -> CacheKey<'static> {
        CacheKey {
            source: "fn main() -> i32 { return 0; }",
            filename: "a.fc",
            fastc_version: "0.1.0",
            safety_level: "standard",
            target_triple: None,
            emit_header: false,
            strict: false,
            dep_content_hash: None,
            verification: "level=V2 solver=none",
        }
    }

    /// #226: a compile made without a solver never answers one made with
    /// it, nor one made with another solver version, rlimit or level.
    #[test]
    fn different_verification_context_different_hash() {
        let a = key_a();
        for other in [
            "level=V2 solver=Z3 version 4.13.0 - 64 bit size=1",
            "level=V3 solver=none",
        ] {
            let mut b = key_a();
            b.verification = other;
            assert_ne!(a.hash_hex(), b.hash_hex(), "{}", other);
        }
    }

    #[test]
    fn verification_key_names_the_solver_and_budget() {
        let cfg = crate::discharge::DischargeConfig::default();
        let policy = crate::verify::VerifyPolicy::at(crate::verify::VerifyLevel::V2);
        let k = verification_key(&cfg, &policy);
        assert!(k.contains("level=V2"), "{}", k);
        assert!(k.contains(&format!("rlimit={}", cfg.smt_rlimit)), "{}", k);
        assert!(k.contains("solver="), "{}", k);
        let mut more = cfg.clone();
        more.smt_rlimit += 1;
        assert_ne!(k, verification_key(&more, &policy));
    }

    #[test]
    fn identical_keys_hash_identically() {
        let a = key_a();
        let b = key_a();
        assert_eq!(a.hash_hex(), b.hash_hex());
        assert_eq!(a.hash_hex().len(), 64);
    }

    #[test]
    fn different_source_different_hash() {
        let mut a = key_a();
        let mut b = key_a();
        a.source = "fn main() -> i32 { return 0; }";
        b.source = "fn main() -> i32 { return 1; }";
        assert_ne!(a.hash_hex(), b.hash_hex());
    }

    /// #193: the file name ends up in `#line`, so it is part of the key.
    #[test]
    fn different_filename_different_hash() {
        let a = key_a();
        let mut b = key_a();
        b.filename = "/elsewhere/a.fc";
        assert_ne!(a.hash_hex(), b.hash_hex());
    }

    #[test]
    fn different_target_different_hash() {
        let mut a = key_a();
        let mut b = key_a();
        a.target_triple = None;
        b.target_triple = Some("aarch64-linux-musl");
        assert_ne!(a.hash_hex(), b.hash_hex());
    }

    #[test]
    fn different_safety_level_different_hash() {
        let mut a = key_a();
        let mut b = key_a();
        a.safety_level = "standard";
        b.safety_level = "critical";
        assert_ne!(a.hash_hex(), b.hash_hex());
    }

    #[test]
    fn different_dep_content_hash_different_hash() {
        let mut a = key_a();
        let mut b = key_a();
        a.dep_content_hash = Some("aaa111");
        b.dep_content_hash = Some("bbb222");
        assert_ne!(a.hash_hex(), b.hash_hex());
    }

    #[test]
    fn dep_content_none_vs_some_different_hash() {
        let mut a = key_a();
        let mut b = key_a();
        a.dep_content_hash = None;
        b.dep_content_hash = Some("aaa111");
        assert_ne!(a.hash_hex(), b.hash_hex());
    }

    #[test]
    fn store_then_lookup_round_trips() {
        let key = key_a();
        // Use a unique source so this test doesn't collide with parallel runs.
        let unique = format!("// build-cache-test-{}\n{}", std::process::id(), key.source);
        let mut k = key.clone();
        k.source = &unique;
        // Stash the C, read it back.
        store(&k, "int main(void) { return 0; }\n");
        let got = lookup(&k).expect("cache hit");
        assert!(got.contains("int main"));
    }
}

#[cfg(test)]
mod atomic_tests {
    use super::write_atomic;

    #[test]
    fn write_atomic_replaces_whole_file_and_leaves_no_temp_files() {
        let dir = std::env::temp_dir().join(format!("fastc_atomic_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.c");
        write_atomic(&path, "old contents").unwrap();
        write_atomic(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
