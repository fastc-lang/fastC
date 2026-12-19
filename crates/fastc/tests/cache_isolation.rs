//! The project build cache must not hand one project's C to another.
//! Generated C embeds absolute `#line` paths (outside --reproducible), so
//! two byte-identical projects in different directories need different
//! cache entries. Found via cross-compile tests that build identical
//! projects in parallel.

use std::path::{Path, PathBuf};
use std::process::Command;

fn project(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"same\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.fc"), "fn main() -> i32 { return 0; }\n").unwrap();
    dir
}

fn build(dir: &Path, cache: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .env("HOME", cache)
        .env("XDG_CACHE_HOME", cache)
        .arg("build")
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(dir.join("build").join("main.c")).unwrap()
}

#[test]
fn identical_projects_in_different_dirs_get_their_own_line_paths() {
    let root = std::env::temp_dir().join(format!("fastc_cache_iso_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cache = root.join("cache");
    let a = project(&root, "a");
    let b = project(&root, "b");

    let c_a = build(&a, &cache);
    let c_b = build(&b, &cache); // same sources, same shared cache

    let a_main = a.canonicalize().unwrap().join("src").join("main.fc");
    let b_main = b.canonicalize().unwrap().join("src").join("main.fc");
    assert!(c_a.contains(&*a_main.to_string_lossy()));
    assert!(
        c_b.contains(&*b_main.to_string_lossy()) && !c_b.contains(&*a_main.to_string_lossy()),
        "project b was served project a's cached C"
    );
    let _ = std::fs::remove_dir_all(&root);
}
