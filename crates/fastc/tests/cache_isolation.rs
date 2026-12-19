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

/// Issue #116: the global build cache stores only the C, so a warm cache
/// must not answer a `compile --discharge-output` (which used to write
/// an empty report on a hit).
#[test]
fn discharge_report_is_complete_on_a_warm_cache() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let src = root.path().join("main.fc");
    std::fs::write(
        &src,
        "@requires(x > 0)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return f(1); }\n",
    )
    .unwrap();
    let compile = |extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .arg("compile")
            .arg(&src)
            .arg("-o")
            .arg(root.path().join("main.c"))
            .args(extra)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let report = root.path().join("discharge.json");
    let report_arg = report.to_str().unwrap();

    compile(&["--discharge-output", report_arg]);
    let cold = std::fs::read_to_string(&report).unwrap();
    assert!(cold.contains("\"obligations\""), "{cold}");
    assert!(
        !cold.contains("\"obligations\": [\n  ]"),
        "cold report empty: {cold}"
    );

    compile(&[]); // warms the cache
    std::fs::remove_file(&report).unwrap();
    compile(&["--discharge-output", report_arg]);
    let warm = std::fs::read_to_string(&report).unwrap();
    assert_eq!(cold, warm, "the report changed once the cache was warm");
}
