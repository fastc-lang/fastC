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
        .env("FASTC_USER_CACHE_HOME", cache)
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
fn disabling_generated_artifacts_skips_both_reads_and_writes() {
    let root = tempfile::tempdir().unwrap();
    let dir = project(root.path(), "fresh");
    let run = |enabled: bool| {
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .env("HOME", root.path())
            .env("XDG_CACHE_HOME", root.path())
            .env("FASTC_USER_CACHE_HOME", root.path())
            .env("FASTC_BUILD_CACHE", if enabled { "1" } else { "0" })
            .env("FASTC_DAEMON", "0")
            .arg("build")
            .current_dir(&dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        stderr.contains("Cache hit:")
    };
    assert!(!run(false));
    assert!(!run(true), "the disabled build populated the cache");
    assert!(run(true), "expected a warm project artifact");
    assert!(!run(false), "the disabled build read the warm artifact");
    assert!(run(true), "bypassing unexpectedly removed the artifact");
}

#[test]
fn identical_projects_in_different_dirs_get_their_own_line_paths() {
    let root_guard = tempfile::Builder::new()
        .prefix("fastc_cache_iso_")
        .tempdir()
        .unwrap();
    let root = root_guard.path().to_path_buf();
    let cache = root.join("cache");
    let a = project(&root, "a");
    let b = project(&root, "b");

    let c_a = build(&a, &cache);
    let c_b = build(&b, &cache); // same sources, same shared cache

    // The CLI sees the process working directory. On Windows canonicalize()
    // adds a verbatim prefix, and C string literals double the separators.
    let directive = |dir: &Path| {
        let main = dir.canonicalize().unwrap().join("src").join("main.fc");
        let path = main.to_string_lossy();
        let path = if cfg!(windows) {
            path.strip_prefix(r"\\?\").unwrap_or(&path)
        } else {
            &path
        };
        format!(
            "#line 1 \"{}\"",
            path.replace('\\', "\\\\").replace('"', "\\\"")
        )
    };
    let a_main = directive(&a);
    let b_main = directive(&b);
    assert!(c_a.contains(&a_main));
    assert!(
        c_b.contains(&b_main) && !c_b.contains(&a_main),
        "project b was served project a's cached C"
    );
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
            .env("FASTC_USER_CACHE_HOME", home.join("cache"))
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
