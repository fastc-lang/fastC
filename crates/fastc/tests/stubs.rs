//! `@stub` (#268, since 1.6): parallel work on a program whose specs say
//! `@panics(never)`.
//!
//! With two specs carrying `@panics(never)`, an unfinished implementation
//! of one made every build, test and proof of the whole program fail, at
//! every level. Marking it `@stub` defers its claim (and the claims that
//! wait on it) instead:
//!
//! - below V3 the program builds, its tests run and `fastc prove` passes,
//!   with the stub's runtime checks kept;
//! - a build at V3, and every release build, fails on the stub;
//! - `fastc spec check` reports the implementation as `stub`;
//! - a stub never hides a real failure, and the issue's program without
//!   the mark still fails as before.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

const MANIFEST: &str = "[package]\nname = \"p\"\nversion = \"0.1.0\"\ntype = \"binary\"\n";

const SPEC_A: &str = "@requires(x < 100)
@ensures(result == (x + 1))
@panics(never)
spec fn inc(x: u32) -> u32;
";

const SPEC_B: &str = "@ensures(result == (x > 10))
@panics(never)
spec fn big(x: u32) -> bool;
";

const SRC_A: &str = "@implements(a::inc)
pub fn inc(x: u32) -> u32 {
    return x + 1;
}

test \"a: inc\" {
    let r = inc(1);
    @assert(r == 2);
}
";

/// `b` is another agent's module: a stub that breaks its spec.
fn src_b(stub: bool) -> String {
    format!(
        "@implements(b::big)
{}pub fn big(x: u32) -> bool {{
    discard(x);
    return false;
}}
",
        if stub { "@stub\n" } else { "" }
    )
}

const MAIN: &str = "mod a;
mod b;

/// Waits for `b`: its claim is deferred with `b::big`'s.
@panics(never)
fn check_big(x: u32) -> bool {
    return b::big(x);
}

fn main() -> i32 {
    if (a::inc(1) == 2) {
        return 0;
    }
    return 1;
}
";

fn project(stub: bool) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("fastc.toml", MANIFEST.to_string()),
        ("specs/a.fcs", SPEC_A.to_string()),
        ("specs/b.fcs", SPEC_B.to_string()),
        ("src/a.fc", SRC_A.to_string()),
        ("src/b.fc", src_b(stub)),
        ("src/main.fc", MAIN.to_string()),
    ];
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let approve = fastc(dir.path(), &["spec", "approve", "--yes"]);
    assert!(approve.status.success(), "{}", text(&approve));
    dir
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("HOME", dir)
        .stdin(Stdio::null())
        .output()
        .expect("run fastc")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// Diagnostics without the renderer's gutters and line breaks.
fn flat(o: &Output) -> String {
    text(o)
        .lines()
        .map(|l| l.trim_start_matches(|c: char| c.is_whitespace() || "│×".contains(c)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The issue's repro, without the mark: unchanged, every level fails.
#[test]
fn an_unmarked_stub_still_fails_every_level() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = project(false);
    for args in [
        &["test", "--level", "V1", "--filter", "a:"][..],
        &["build", "--level", "V2"][..],
    ] {
        let out = fastc(dir.path(), args);
        assert!(!out.status.success(), "{args:?} passed:\n{}", text(&out));
        assert!(
            flat(&out).contains("`b::big` is @panics(never), but a trap may be reachable"),
            "{args:?}:\n{}",
            text(&out)
        );
    }
}

/// Marked `@stub`: the other modules build and test below V3.
#[test]
fn a_stub_defers_panics_never_below_v3() {
    let dir = project(true);
    let test = fastc(dir.path(), &["test", "--level", "V1", "--filter", "a:"]);
    assert!(test.status.success(), "{}", text(&test));
    assert!(text(&test).contains("1 passed"), "{}", text(&test));
    for level in ["V0", "V1", "V2"] {
        let build = fastc(dir.path(), &["build", "--level", level]);
        assert!(build.status.success(), "{level}:\n{}", text(&build));
    }
    // The stub keeps its runtime checks: its broken `@ensures` traps.
    let c = std::fs::read_to_string(dir.path().join("build/main.c")).unwrap();
    assert!(c.contains("result == (x > 10)"), "the stub's check is gone");

    let prove = fastc(dir.path(), &["prove", "src/main.fc"]);
    let out = text(&prove);
    assert!(
        out.contains("@panics(never) b::big: deferred"),
        "the stub's claim:\n{out}"
    );
    assert!(
        out.contains("@panics(never) check_big: deferred"),
        "a caller waits for the stub:\n{out}"
    );
    if z3() {
        assert!(
            out.contains("@panics(never) a::inc: proven"),
            "the finished module is still proven:\n{out}"
        );
    }
    let json = fastc(
        dir.path(),
        &["prove", "src/main.fc", "--output-format", "json"],
    );
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let verdict = &v["verdict"];
    assert_eq!(verdict["passes"], true, "{verdict}");
    let deferred: Vec<&str> = verdict["panics_deferred"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["status"].as_str().unwrap())
        .collect();
    assert_eq!(deferred, ["deferred", "deferred"], "{verdict}");
    assert!(verdict.get("panics_blocking").is_none(), "{verdict}");
    // The assumptions ledger (#183) lists what the passing verdict rests
    // on: both deferred claims, naming the stub.
    let stubs: Vec<&str> = verdict["assumptions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["subject"] == "stub: b::big")
        .map(|a| a["function"].as_str().unwrap())
        .collect();
    assert_eq!(stubs, ["b::big", "check_big"], "{verdict}");
}

/// A stub can't be verified at V3 or released.
#[test]
fn v3_and_release_builds_fail_on_a_stub() {
    let dir = project(true);
    let v3 = fastc(dir.path(), &["build", "--level", "V3"]);
    assert!(!v3.status.success(), "{}", text(&v3));
    assert!(
        flat(&v3).contains("`b::big` is a @stub, and this build is at V3"),
        "{}",
        text(&v3)
    );
    let release = fastc(dir.path(), &["build", "--release", "--level", "V1"]);
    assert!(!release.status.success(), "{}", text(&release));
    assert!(
        flat(&release).contains("`big` is a @stub, and this is a release build"),
        "{}",
        text(&release)
    );
    // Not from the build cache either: a dev build at the same level first.
    let dev = fastc(dir.path(), &["build", "--level", "V1"]);
    assert!(dev.status.success(), "{}", text(&dev));
    let again = fastc(dir.path(), &["build", "--release", "--level", "V1"]);
    assert!(!again.status.success(), "{}", text(&again));
    let json = fastc(
        dir.path(),
        &[
            "prove",
            "src/main.fc",
            "--level",
            "V3",
            "--output-format",
            "json",
        ],
    );
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(v["verdict"]["passes"], false);
    assert_eq!(
        v["verdict"]["stubs_blocking"],
        serde_json::json!(["b::big"])
    );
}

/// `fastc spec check` reports a stub, accepts it below V3 and fails it at V3.
#[test]
fn spec_check_reports_stubs() {
    let dir = project(true);
    let check = fastc(dir.path(), &["spec", "check", "--level", "V2"]);
    assert!(check.status.success(), "{}", text(&check));
    assert!(
        text(&check).contains("`b::big` at V2: **stub**"),
        "{}",
        text(&check)
    );
    let strict = fastc(dir.path(), &["spec", "check", "--level", "V3"]);
    assert!(!strict.status.success(), "{}", text(&strict));
    let review = fastc(dir.path(), &["review", "src/main.fc"]);
    assert!(text(&review).contains("**@stub**"), "{}", text(&review));
}

/// `@stub` is a plain flag: `fastc fmt` keeps it, a spec can't carry it.
#[test]
fn fmt_keeps_stub_and_specs_reject_it() {
    let dir = project(true);
    let fmt = fastc(dir.path(), &["fmt", "src/b.fc"]);
    assert!(fmt.status.success(), "{}", text(&fmt));
    let b = std::fs::read_to_string(dir.path().join("src/b.fc")).unwrap();
    assert!(b.contains("@stub\n"), "fmt dropped @stub:\n{b}");
    let err = fastc::specfile::check_source("@stub\nspec fn f(x: i32) -> i32;\n", "specs/s.fcs")
        .unwrap_err();
    assert!(format!("{err}").contains("may annotate a spec fn"), "{err}");
}
