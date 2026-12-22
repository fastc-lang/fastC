//! Proof outcomes do not depend on machine load (#141).
//!
//! Z3 is bounded by its deterministic resource limit (`rlimit`); the
//! wall-clock timeout is only a safety net. These tests run the same
//! proofs many times at once, next to threads that keep every core busy,
//! and check that every run gives exactly the serial run's verdicts:
//! V3 builds of the agent-bug showcase all pass, and a file with proven,
//! disproved and resource-limited (`unknown`) obligations gets the same
//! status for each, every time.
//!
//! Skipped when `z3` is not on PATH.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Concurrent `fastc` processes per test.
const RUNS: usize = 24;

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// `fastc` with a private cache directory, so no run reuses another's
/// proofs or build output.
fn fastc(dir: &Path, cache: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir)
        .env("XDG_CACHE_HOME", cache)
        .env("HOME", cache);
    cmd
}

/// Spin one thread per core (twice over) until the guard is dropped.
struct Load {
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Load {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()) * 2;
        let threads = (0..n)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    let mut x: u64 = 1;
                    while !stop.load(Ordering::Relaxed) {
                        for _ in 0..10_000 {
                            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                        }
                        std::hint::black_box(x);
                    }
                })
            })
            .collect();
        Load { stop, threads }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Run `make(i)` for `0..RUNS` at once, under load.
fn in_parallel(make: impl Fn(usize) -> Command + Sync) -> Vec<Output> {
    let _load = Load::start();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..RUNS)
            .map(|i| {
                let make = &make;
                s.spawn(move || make(i).output().expect("spawn fastc"))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

fn new_project(root: &Path, name: &str, main: &str, manifest_extra: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("fastc.toml"),
        format!(
            "[package]\nname = \"{}\"\nversion = \"0.1.0\"\n{}",
            name, manifest_extra
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.fc"), main).unwrap();
    dir
}

#[test]
fn v3_builds_of_the_showcase_pass_under_parallel_load() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let after = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/showcase/agent-bug/after.fc"),
    )
    .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dirs: Vec<(PathBuf, PathBuf)> = (0..RUNS)
        .map(|i| {
            let p = new_project(tmp.path(), &format!("p{}", i), &after, "");
            let c = tmp.path().join(format!("cache{}", i));
            (p, c)
        })
        .collect();
    let outs = in_parallel(|i| {
        let mut cmd = fastc(&dirs[i].0, &dirs[i].1);
        cmd.args(["build", "--level", "V3"]);
        cmd
    });
    let failed: Vec<String> = outs
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.status.success())
        .map(|(i, o)| format!("run {}: {}", i, String::from_utf8_lossy(&o.stderr)))
        .collect();
    assert!(
        failed.is_empty(),
        "{} of {} parallel V3 builds failed:\n{}",
        failed.len(),
        RUNS,
        failed.join("\n")
    );
}

/// A file whose obligations cover every verdict: proven by Z3, disproved,
/// and `unknown` because the (deliberately small) resource limit runs out
/// on a factoring problem.
const MIXED: &str = "\
@requires((a > cast(i64, 1)) && (a < cast(i64, 2147483647)))
@requires((b > cast(i64, 1)) && (b < cast(i64, 2147483647)))
@ensures(result != cast(i64, 1000000007))
fn product(a: i64, b: i64) -> i64 {
    return (a * b);
}

@requires(x < 100)
@ensures(result > x)
fn inc(x: i32) -> i32 {
    return (x + 1);
}

@requires((lo >= 0) && (lo <= hi))
@ensures((result >= lo) && (result <= hi))
fn midpoint(lo: i32, hi: i32) -> i32 {
    return (lo + ((hi - lo) / 2));
}

@ensures(result >= 0)
fn bad(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return (inc(1) + midpoint(2, 8));
}
";

/// `id -> (status, timed_out)` from a `fastc prove --output-format json`.
fn statuses(out: &Output) -> Vec<(String, String, bool)> {
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "bad JSON ({}): {}\n{}",
            e,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    report["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (
                o["id"].as_str().unwrap().to_string(),
                o["status"].as_str().unwrap().to_string(),
                o["timed_out"].as_bool().unwrap_or(false),
            )
        })
        .collect()
}

#[test]
fn prove_verdicts_are_identical_under_parallel_load() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    // The limit comes from fastc.toml here; `--prove-rlimit` is the same.
    let manifest = "\n[verification]\nprove_rlimit = 1000000\n";
    let serial_dir = new_project(tmp.path(), "serial", MIXED, manifest);
    let serial = fastc(&serial_dir, &tmp.path().join("serial-cache"))
        .args(["prove", "--output-format", "json"])
        .output()
        .unwrap();
    let expected = statuses(&serial);
    // Z3's unit counts differ between releases, so only the clear-cut
    // verdicts are pinned: the factoring goal runs out of budget, `bad`
    // is disproved, `inc` is proven. With Z3 5.5.0 `midpoint` is proven
    // too; whatever it is, every parallel run must agree with this one.
    let status_of = |needle: &str| expected.iter().filter(|(_, s, _)| s == needle).count();
    assert!(status_of("unknown") >= 1, "{:?}", expected);
    assert_eq!(status_of("disproved"), 1, "{:?}", expected);
    assert!(status_of("proven") >= 2, "{:?}", expected);
    assert!(expected.iter().all(|(_, _, t)| !t), "{:?}", expected);

    let dirs: Vec<(PathBuf, PathBuf)> = (0..RUNS)
        .map(|i| {
            (
                new_project(tmp.path(), &format!("m{}", i), MIXED, manifest),
                tmp.path().join(format!("mcache{}", i)),
            )
        })
        .collect();
    let outs = in_parallel(|i| {
        let mut cmd = fastc(&dirs[i].0, &dirs[i].1);
        cmd.args(["prove", "--output-format", "json"]);
        cmd
    });
    for (i, out) in outs.iter().enumerate() {
        assert_eq!(
            statuses(out),
            expected,
            "run {} differs from the serial run",
            i
        );
    }
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '│')
        .collect()
}

#[test]
fn a_wall_clock_timeout_is_reported_apart_and_never_cached() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = new_project(tmp.path(), "t", MIXED, "");
    let cache = tmp.path().join("cache");
    // A huge resource limit and a tiny safety net: the factoring query
    // runs into the wall clock.
    let run = |extra: &[&str]| {
        let mut cmd = fastc(&dir, &cache);
        cmd.args(["build", "--level", "V3", "--prove-rlimit", "1000000000"])
            .args(extra);
        cmd.output().unwrap()
    };
    // Twice: had the first verdict been cached (by query or by function),
    // the second build would replay it as a plain `unknown`.
    for _ in 0..2 {
        let out = run(&["--prove-timeout-ms", "300"]);
        assert!(!out.status.success());
        // miette wraps lines; compare without whitespace and gutters.
        let err = squash(&String::from_utf8_lossy(&out.stderr));
        assert!(
            err.contains(&squash("solver timed out (machine load?)")),
            "{}",
            err
        );
        assert!(err.contains("--prove-timeout-ms"), "{}", err);
    }

    // With a resource limit the query does spend, it is a plain,
    // deterministic `unknown` that names the limit.
    let out = fastc(&dir, &cache)
        .args([
            "prove",
            "--output-format",
            "json",
            "--prove-rlimit",
            "300000",
            "--prove-rlimit-max",
            "300000",
        ])
        .output()
        .unwrap();
    let s = statuses(&out);
    assert!(s.iter().any(|(_, st, t)| st == "unknown" && !t), "{:?}", s);
    assert!(s.iter().all(|(_, _, t)| !t), "{:?}", s);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let reason = report["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["status"] == "unknown")
        .and_then(|o| o["reason"].as_str())
        .unwrap()
        .to_string();
    assert!(
        reason.contains("resource limit (rlimit 300000,"),
        "{}",
        reason
    );
    assert!(reason.contains("--prove-rlimit"), "{}", reason);
}

#[test]
fn the_old_budget_flags_still_parse() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("a.fc");
    std::fs::write(&f, "fn main() -> i32 { return 0; }\n").unwrap();
    for args in [
        vec!["compile", "a.fc", "--prove-budget", "500"],
        vec!["prove", "a.fc", "--budget", "500"],
        vec![
            "prove",
            "a.fc",
            "--prove-rlimit",
            "1000",
            "--prove-timeout-ms",
            "500",
        ],
    ] {
        let out = fastc(tmp.path(), &tmp.path().join("c"))
            .args(&args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
