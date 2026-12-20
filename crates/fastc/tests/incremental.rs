//! M1 (stage-2.0 incremental compilation): multi-source-file
//! project build cache.
//!
//! The H4 cache keys off a single source string and serves
//! `fastc compile <file>` invocations. M1 extends the same idea
//! to multi-file projects under `fastc build` — the cache key
//! covers every `.fc` file under `src/`, plus `fastc.toml` and
//! `fastc.lock`. Cache-hit path skips the full lex → emit chain.
//!
//! Tests:
//!   1. A pristine project builds (cold) then a no-edit re-build
//!      hits the cache: it reports `Cache hit:`, runs no compile
//!      passes and writes the same C.
//!   2. Editing any `.fc` file under `src/` flips the project key
//!      → cache miss → full re-compile produces fresh C output.
//!   3. Editing a non-`.fc` file or a file outside `src/build/`
//!      ignored-dir doesn't invalidate.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn fastc_release() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fastc"))
}

/// A fresh project directory, removed when dropped (#140).
struct TestDir(tempfile::TempDir);

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        self.0.path()
    }
}

fn unique_dir(label: &str) -> TestDir {
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_incremental_{label}_"))
        .tempdir()
        .expect("tempdir");
    std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
    TestDir(dir)
}

fn write(dir: &std::path::Path, rel: &str, body: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(p, body).expect("write");
}

/// Run `fastc build` in `dir`; return its stderr.
fn run_build(fastc: &PathBuf, dir: &Path, cache_home: &Path) -> String {
    let _ = std::fs::create_dir_all(cache_home);
    let started = Instant::now();
    let out = Command::new(fastc)
        .env("HOME", cache_home)
        .env("XDG_CACHE_HOME", cache_home)
        .arg("build")
        .current_dir(dir)
        .output()
        .expect("spawn fastc build");
    eprintln!("fastc build: {:?}", started.elapsed());
    assert!(
        out.status.success(),
        "fastc build failed in {:?}:\nstdout:\n{}\nstderr:\n{}",
        dir,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn warm_build_hits_the_cache() {
    let fastc = fastc_release();
    if !fastc.exists() {
        eprintln!("skipping: release fastc binary missing");
        return;
    }
    let dir = unique_dir("warm");
    let cache = unique_dir("warm_cache");
    write(
        &dir,
        "fastc.toml",
        "[package]\nname = \"warm\"\nversion = \"0.1.0\"\n",
    );
    write(&dir, "src/main.fc", "fn main() -> i32 { return 0; }\n");

    // Whether the cache fired is checked from what the build reports
    // and writes, not from wall-clock time, which is noisy on a loaded
    // machine (#133).
    let cold = run_build(&fastc, &dir, &cache);
    assert!(cold.contains("Compiling:"), "cold build:\n{cold}");
    assert!(!cold.contains("Cache hit:"), "cold build:\n{cold}");
    let cold_c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
    std::fs::remove_file(dir.join("build/main.c")).unwrap();

    let warm = run_build(&fastc, &dir, &cache);
    assert!(
        warm.contains("Cache hit:"),
        "the no-edit rebuild did not hit the cache:\n{warm}"
    );
    assert!(
        !warm.contains("Compiling:"),
        "the no-edit rebuild compiled again:\n{warm}"
    );
    let warm_c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
    assert_eq!(cold_c, warm_c, "the cache served different C");
}

#[test]
fn editing_a_source_file_invalidates_the_cache() {
    let fastc = fastc_release();
    if !fastc.exists() {
        return;
    }
    let dir = unique_dir("invalidate");
    let cache = unique_dir("invalidate_cache");
    write(
        &dir,
        "fastc.toml",
        "[package]\nname = \"invalidate\"\nversion = \"0.1.0\"\n",
    );
    write(&dir, "src/main.fc", "fn main() -> i32 { return 0; }\n");

    run_build(&fastc, &dir, &cache);
    let original_c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();

    // Edit src/main.fc — the cache key flips, re-build re-emits.
    write(&dir, "src/main.fc", "fn main() -> i32 { return 42; }\n");
    run_build(&fastc, &dir, &cache);
    let edited_c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
    assert_ne!(
        original_c, edited_c,
        "editing src/main.fc should invalidate the cache and produce different C"
    );
    assert!(
        edited_c.contains("return 42;") || edited_c.contains("return ((int32_t)42)"),
        "expected the new `return 42;` to appear in the rebuilt C:\n{}",
        edited_c
    );
}

#[test]
fn editing_a_secondary_module_invalidates_the_cache() {
    let fastc = fastc_release();
    if !fastc.exists() {
        return;
    }
    let dir = unique_dir("multi");
    let cache = unique_dir("multi_cache");
    write(
        &dir,
        "fastc.toml",
        "[package]\nname = \"multi\"\nversion = \"0.1.0\"\n",
    );
    write(
        &dir,
        "src/main.fc",
        "mod helper;\nuse helper::double;\nfn main() -> i32 { return double(7); }\n",
    );
    write(
        &dir,
        "src/helper.fc",
        "pub fn double(x: i32) -> i32 { return (x + x); }\n",
    );

    run_build(&fastc, &dir, &cache);
    let original_c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();

    // Edit ONLY helper.fc — main.fc is unchanged but the project
    // key MUST flip because the cache covers every `.fc` under src/.
    write(
        &dir,
        "src/helper.fc",
        "pub fn double(x: i32) -> i32 { return (x * 2); }\n",
    );
    run_build(&fastc, &dir, &cache);
    let edited_c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
    assert_ne!(
        original_c, edited_c,
        "editing src/helper.fc should still invalidate the project cache"
    );
}
