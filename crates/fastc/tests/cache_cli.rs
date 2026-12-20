//! `fastc cache info` / `fastc cache clean` and the size caps (#91):
//! populate the caches, evict by age and by size, and check that the
//! next build is still correct (misses recompute).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

const SRC: &str = "@requires(a >= 0)\n@requires(b >= 0)\n@requires(a <= 1000)\n@requires(b <= 1000)\n@ensures(result >= 0)\nfn add(a: i32, b: i32) -> i32 {\n    return a + b;\n}\n\nfn main() -> i32 {\n    return add(1, 2);\n}\n";

struct Project {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    cache: PathBuf,
}

fn project(extra_manifest: &str) -> Project {
    let tmp = tempfile::Builder::new()
        .prefix("fastc_cache_cli_")
        .tempdir()
        .unwrap();
    let root = tmp.path().join("app");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("fastc.toml"),
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}",
            extra_manifest
        ),
    )
    .unwrap();
    std::fs::write(root.join("src/main.fc"), SRC).unwrap();
    let cache = tmp.path().join("cache");
    Project {
        _tmp: tmp,
        root,
        cache,
    }
}

impl Project {
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_fastc"));
        c.args(args)
            .current_dir(&self.root)
            .env("HOME", &self.cache)
            .env("XDG_CACHE_HOME", &self.cache)
            .env_remove("FASTC_CACHE_MAX_SIZE");
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().expect("spawn fastc")
    }

    fn ok(&self, args: &[&str]) -> Output {
        let o = self.run(args, &[]);
        assert!(
            o.status.success(),
            "fastc {:?} failed: {}",
            args,
            String::from_utf8_lossy(&o.stderr)
        );
        o
    }

    fn info(&self) -> serde_json::Value {
        let o = self.ok(&["cache", "info", "--output-format", "json"]);
        serde_json::from_slice(&o.stdout).unwrap()
    }

    fn proofs_dir(&self) -> PathBuf {
        self.root.join(".fastc/cache/discharge")
    }

    fn project_build_dir(&self) -> PathBuf {
        // dirs::cache_dir() is $XDG_CACHE_HOME on Linux and
        // ~/Library/Caches on macOS; HOME points at the same directory.
        let linux = self.cache.join("fastc/project");
        if linux.exists() {
            linux
        } else {
            self.cache.join("Library/Caches/fastc/project")
        }
    }
}

fn entries(info: &serde_json::Value, name: &str, scope: &str) -> u64 {
    info["caches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name && c["scope"] == scope)
        .unwrap_or_else(|| panic!("no cache {} {}", name, scope))["entries"]
        .as_u64()
        .unwrap()
}

fn set_age(p: &Path, secs: u64) {
    let f = std::fs::File::options().write(true).open(p).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs))
        .unwrap();
}

fn mtime(p: &Path) -> SystemTime {
    std::fs::metadata(p).unwrap().modified().unwrap()
}

/// Fake proof-cache entries; a lookup that can't decode one is a miss.
fn fake_proofs(p: &Project, n: usize, bytes: usize, age_secs: u64) -> Vec<PathBuf> {
    std::fs::create_dir_all(p.proofs_dir()).unwrap();
    (0..n)
        .map(|i| {
            let f = p
                .proofs_dir()
                .join(format!("fake{:02}-{}.json", i, age_secs));
            std::fs::write(&f, "x".repeat(bytes)).unwrap();
            set_age(&f, age_secs);
            f
        })
        .collect()
}

fn build_c(p: &Project) -> (String, String) {
    let o = p.ok(&["build"]);
    (
        std::fs::read_to_string(p.root.join("build/main.c")).unwrap(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

#[test]
fn info_lists_locations_sizes_and_entry_counts() {
    let p = project("");
    let before = p.info();
    assert_eq!(before["schema"], "fastc.cache.v1");
    assert_eq!(before["total_entries"], 0);
    let names: Vec<String> = before["caches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "{}/{}",
                c["name"].as_str().unwrap(),
                c["scope"].as_str().unwrap()
            )
        })
        .collect();
    for n in [
        "proofs-smt/project",
        "proofs-fn/project",
        "build/user",
        "build-project/user",
        "proofs-smt/user",
        "proofs-fn/user",
        "deps/user",
    ] {
        assert!(
            names.contains(&n.to_string()),
            "{} missing from {:?}",
            n,
            names
        );
    }

    build_c(&p);
    fake_proofs(&p, 3, 100, 0);
    let after = p.info();
    assert_eq!(entries(&after, "build-project", "user"), 1);
    assert!(entries(&after, "proofs-smt", "project") >= 3);
    assert!(after["total_bytes"].as_u64().unwrap() > 300);

    let text = String::from_utf8(p.ok(&["cache", "info"]).stdout).unwrap();
    assert!(text.contains("build-project") && text.contains("FASTC_CACHE_MAX_SIZE"));
}

#[test]
fn clean_by_age_removes_only_old_entries_and_the_rebuild_is_correct() {
    let p = project("");
    let (c1, _) = build_c(&p);
    let old = fake_proofs(&p, 2, 50, 10 * 86400);
    let fresh = fake_proofs(&p, 2, 50, 0);

    let o = p.ok(&[
        "cache",
        "clean",
        "--proofs",
        "--older-than",
        "7",
        "--output-format",
        "json",
    ]);
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["removed_entries"], 2);
    assert!(old.iter().all(|f| !f.exists()));
    assert!(fresh.iter().all(|f| f.exists()));
    // --proofs leaves the build cache alone.
    assert_eq!(entries(&p.info(), "build-project", "user"), 1);

    let o = p.ok(&["cache", "clean", "--all"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("Removed"));
    assert_eq!(p.info()["total_entries"], 0);

    // Everything is a miss now; the build recomputes the same C.
    let (c2, log) = build_c(&p);
    assert!(log.contains("Compiling:"), "{}", log);
    assert_eq!(c1, c2);
}

#[test]
fn clean_by_size_evicts_least_recently_used_first() {
    let p = project("");
    let oldest = fake_proofs(&p, 1, 400, 3000);
    let middle = fake_proofs(&p, 1, 400, 2000);
    let newest = fake_proofs(&p, 1, 400, 1000);
    // A hit refreshes an entry: the oldest becomes the most recent.
    let f = std::fs::File::options()
        .write(true)
        .open(&oldest[0])
        .unwrap();
    f.set_modified(SystemTime::now()).unwrap();

    let o = p.ok(&[
        "cache",
        "clean",
        "--proofs",
        "--max-size",
        "900B",
        "--output-format",
        "json",
    ]);
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["removed_entries"], 1);
    assert!(!middle[0].exists(), "least recently used goes first");
    assert!(oldest[0].exists() && newest[0].exists());

    // --dry-run reports without removing.
    let o = p.ok(&["cache", "clean", "--dry-run", "--output-format", "json"]);
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["removed_entries"], 2);
    assert!(oldest[0].exists() && newest[0].exists());
}

#[test]
fn a_build_cache_hit_refreshes_the_entry() {
    let p = project("");
    build_c(&p);
    let dir = p.project_build_dir();
    let c = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|f| f.extension().is_some_and(|x| x == "c"))
        .expect("a project-build entry");
    set_age(&c, 30 * 86400);
    let (_, log) = build_c(&p);
    assert!(log.contains("Cache hit"), "{}", log);
    let age = SystemTime::now()
        .duration_since(mtime(&c))
        .unwrap_or_default();
    assert!(
        age < Duration::from_secs(3600),
        "hit did not touch the entry"
    );
    // So an age-based clean keeps it.
    p.ok(&["cache", "clean", "--build", "--older-than", "7"]);
    assert!(c.exists());
}

#[test]
fn builds_trim_caches_to_the_configured_caps() {
    let p = project("\n[cache]\nmax_size = \"1KB\"\n");
    let fakes = fake_proofs(&p, 4, 400, 5000);
    build_c(&p);
    let info = p.info();
    let proofs_bytes: u64 = info["caches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["scope"] == "project")
        .map(|c| c["bytes"].as_u64().unwrap())
        .sum();
    assert!(
        proofs_bytes <= 1000,
        "project caches at {} bytes",
        proofs_bytes
    );
    assert!(fakes.iter().filter(|f| f.exists()).count() <= 2);
    assert_eq!(info["limits"]["project_max_bytes"], 1000);

    // The user-level cap comes from the environment.
    let o = p.run(&["build"], &[("FASTC_CACHE_MAX_SIZE", "1")]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("Trimmed user cache"));
    assert_eq!(entries(&p.info(), "build-project", "user"), 0);

    let o = p.run(&["build"], &[("FASTC_CACHE_MAX_SIZE", "lots")]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("warning: FASTC_CACHE_MAX_SIZE"));
}

#[test]
fn an_invalid_cache_cap_in_the_manifest_is_rejected() {
    let p = project("\n[cache]\nmax_size = \"huge\"\n");
    let o = p.run(&["build"], &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("max_size"));
}

#[test]
fn proofs_are_recomputed_after_a_clean() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = project("");
    let (c1, _) = build_c(&p);
    let n =
        entries(&p.info(), "proofs-smt", "project") + entries(&p.info(), "proofs-fn", "project");
    assert!(n > 0, "the build should have stored proofs");
    p.ok(&["cache", "clean"]);
    assert_eq!(p.info()["total_entries"], 0);
    let (c2, log) = build_c(&p);
    assert!(log.contains("proven"), "{}", log);
    assert_eq!(c1, c2, "same proofs, same C");
    let m =
        entries(&p.info(), "proofs-smt", "project") + entries(&p.info(), "proofs-fn", "project");
    assert_eq!(n, m);
}
