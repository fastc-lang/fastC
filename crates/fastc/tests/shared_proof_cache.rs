//! `FASTC_CACHE_DIR`: copies of a project (git worktrees, agentvfs forks,
//! agent-harness runs) share one proof cache. Sharing must never leak a
//! verdict from one copy to another copy whose code differs, concurrent
//! writers must be safe, and with `FASTC_CACHE_READONLY=1` the shared
//! directory is only read.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GOOD: &str = "@requires((x >= 0) && (x <= 1000))\n@ensures(result >= 7)\nfn f(x: i32) -> i32 {\n    let a: i32 = (x * 3);\n    if (a > 100) {\n        return 8;\n    }\n    return (a + 7);\n}\n\n@requires((x >= 0) && (x <= 1000))\n@ensures(result >= 9)\nfn g(x: i32) -> i32 {\n    return (x + 9);\n}\n\nfn main() -> i32 {\n    return 0;\n}\n";

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// `GOOD` with `g` changed: `buggy` breaks its `@ensures`.
fn variant(buggy: bool) -> String {
    let body = if buggy {
        "return (x + 8);"
    } else {
        "return (x + 10);"
    };
    GOOD.replace("return (x + 9);", body)
}

fn copy(root: &Path, name: &str, src: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.fc"), src).unwrap();
    dir
}

fn prove(dir: &Path, home: &Path, env: &[(&str, &Path)], readonly: bool) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_fastc"));
    c.args(["prove", "--output-format", "json"])
        .current_dir(dir)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home)
        .env("FASTC_USER_CACHE_HOME", home)
        .env_remove("FASTC_CACHE_DIR")
        .env_remove("FASTC_CACHE_READONLY");
    for (k, v) in env {
        c.env(k, v);
    }
    if readonly {
        c.env("FASTC_CACHE_READONLY", "1");
    }
    c.output().expect("spawn fastc")
}

/// The functions with a disproved obligation.
fn disproved(out: &Output) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "bad JSON ({e}): {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let mut d: Vec<String> = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["status"] == "disproved")
        .map(|o| o["function"].as_str().unwrap().to_string())
        .collect();
    d.sort();
    d.dedup();
    d
}

/// Every cache entry (not temporary file) under `dir`, recursively.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if !e.file_name().to_string_lossy().contains(".tmp") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
    entries(dir)
        .into_iter()
        .map(|p| {
            let t = std::fs::metadata(&p).unwrap().modified().unwrap();
            (p, t)
        })
        .collect()
}

#[test]
fn copies_share_proofs_and_never_each_others_verdicts() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shared = tmp.path().join("shared");
    let env = [("FASTC_CACHE_DIR", shared.as_path())];

    let a = copy(tmp.path(), "a", GOOD);
    let out = prove(&a, &home, &env, false);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(disproved(&out).is_empty());
    let warm = entries(&shared);
    assert!(
        !warm.is_empty() && !a.join(".fastc").exists(),
        "proofs go to FASTC_CACHE_DIR, not the project"
    );

    // An identical copy elsewhere hits every entry: nothing new is written.
    let b = copy(tmp.path(), "b", GOOD);
    assert!(prove(&b, &home, &env, false).status.success());
    assert_eq!(entries(&shared), warm, "an identical copy re-proved");

    // A copy with a bug in `g` sees its own verdict, not `a`'s.
    let c = copy(tmp.path(), "c", &variant(true));
    let out = prove(&c, &home, &env, false);
    assert_eq!(disproved(&out), vec!["g".to_string()], "the bug was hidden");
    assert!(!out.status.success());

    // ... and its result doesn't leak back into the good copies.
    let out = prove(&a, &home, &env, false);
    assert!(out.status.success() && disproved(&out).is_empty());
    let out = prove(&b, &home, &env, false);
    assert!(out.status.success() && disproved(&out).is_empty());
}

#[test]
fn concurrent_copies_share_one_cache_safely() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shared = tmp.path().join("shared");
    // Half the copies are buggy, half not, all cold and all at once.
    let dirs: Vec<(PathBuf, bool)> = (0..8)
        .map(|i| {
            let buggy = i % 2 == 1;
            (copy(tmp.path(), &format!("c{i}"), &variant(buggy)), buggy)
        })
        .collect();
    for round in 0..2 {
        let handles: Vec<_> = dirs
            .iter()
            .cloned()
            .map(|(d, buggy)| {
                let home = home.clone();
                let shared = shared.clone();
                std::thread::spawn(move || {
                    let out = prove(&d, &home, &[("FASTC_CACHE_DIR", shared.as_path())], false);
                    (disproved(&out), buggy)
                })
            })
            .collect();
        for h in handles {
            let (d, buggy) = h.join().unwrap();
            let want: Vec<String> = if buggy { vec!["g".into()] } else { vec![] };
            assert_eq!(d, want, "round {round}: wrong verdict from a shared cache");
        }
    }
    let tmps: Vec<_> = std::fs::read_dir(shared.join("queries").join("discharge"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(tmps.is_empty(), "temporary files left behind: {:?}", tmps);
}

#[test]
fn a_readonly_shared_cache_is_read_and_never_written() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shared = tmp.path().join("shared");
    let env = [("FASTC_CACHE_DIR", shared.as_path())];

    // A trusted run warms the shared cache.
    let main = copy(tmp.path(), "main", GOOD);
    assert!(prove(&main, &home, &env, false).status.success());
    let before = snapshot(&shared);
    assert!(!before.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(20));

    // A fork that changed `g` reads `f`'s proofs from the shared cache and
    // keeps its own new results to itself.
    let fork = copy(tmp.path(), "fork", &variant(false));
    let out = prove(&fork, &home, &env, true);
    assert!(out.status.success() && disproved(&out).is_empty());
    assert_eq!(snapshot(&shared), before, "the read-only cache was written");
    // Only the changed function's records are new: its statuses, and
    // (RFC 0015 phase 2) its obligations, under a key with their spans.
    // (The fork's module records, `queries/modules/`, are its own too.)
    let own = entries(
        &fork
            .join(".fastc")
            .join("cache")
            .join("queries")
            .join("discharge"),
    );
    assert_eq!(own.len(), 2, "only the changed function is new: {:?}", own);
    for e in &own {
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(e).unwrap()).unwrap();
        assert_eq!(doc["function"], "g", "{}", e.display());
    }

    // `fastc cache clean` leaves a read-only shared cache alone.
    let cache = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(args)
            .current_dir(&fork)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &home)
            .env("FASTC_USER_CACHE_HOME", &home)
            .env("FASTC_CACHE_DIR", &shared)
            .env("FASTC_CACHE_READONLY", "1")
            .output()
            .unwrap()
    };
    let info = cache(&["cache", "info", "--output-format", "json"]);
    assert!(info.status.success());
    let report: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap();
    for c in report["caches"].as_array().unwrap() {
        let path = Path::new(c["path"].as_str().unwrap());
        assert!(
            path.starts_with(tmp.path()) || path.starts_with(tmp.path().canonicalize().unwrap()),
            "unisolated cache: {path:?}"
        );
    }
    let clean = cache(&["cache", "clean", "--proofs"]);
    assert!(clean.status.success());
    assert_eq!(
        snapshot(&shared),
        before,
        "clean emptied the read-only cache"
    );
    assert!(entries(&fork.join(".fastc").join("cache")).is_empty());
}

#[test]
fn cache_info_lists_the_shared_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let shared = tmp.path().join("shared");
    let p = copy(tmp.path(), "p", GOOD);
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["cache", "info", "--output-format", "json"])
        .current_dir(&p)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .env("FASTC_USER_CACHE_HOME", &home)
        .env("FASTC_CACHE_DIR", &shared)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let shared_rows: Vec<&serde_json::Value> = v["caches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["scope"] == "shared")
        .collect();
    // The three proof caches, and the per-module check records (RFC 0015).
    assert_eq!(shared_rows.len(), 5, "{v}");
    assert!(shared_rows.iter().all(|c| {
        c["path"]
            .as_str()
            .unwrap()
            .starts_with(&*shared.to_string_lossy())
    }));
}

/// #308: `fastc build -o <out> --cache-dir <dir>` (a build driven by
/// another build system) writes nothing into the project directory: the
/// C goes to `<out>`, the proof caches to `<dir>`. `--cache-dir` wins
/// over `FASTC_CACHE_DIR`.
#[test]
fn build_with_cache_dir_writes_nothing_into_the_source_tree() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let dir = copy(root.path(), "app", GOOD);
    let out = root.path().join("out");
    let cache = root.path().join("proofs");
    let env_cache = root.path().join("env-proofs");
    let o = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("build")
        .arg("-o")
        .arg(&out)
        .arg("--cache-dir")
        .arg(&cache)
        .current_dir(&dir)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .env("FASTC_USER_CACHE_HOME", &home)
        .env("FASTC_CACHE_DIR", &env_cache)
        .env_remove("FASTC_CACHE_READONLY")
        .output()
        .expect("spawn fastc");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out.join("main.c").exists());
    let mut left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        ["fastc.toml", "src"],
        "the build wrote into the project"
    );
    assert!(
        entries(&env_cache).is_empty(),
        "--cache-dir overrides FASTC_CACHE_DIR"
    );
    if z3_available() {
        assert!(
            !entries(&cache).is_empty(),
            "the proofs went to --cache-dir"
        );
    }
}
