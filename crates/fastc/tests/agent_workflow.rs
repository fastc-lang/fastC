//! The spec-first agent workflow, as the 1.6 transcript "let a coding
//! agent write fastC" ran it: failures in module files are named by
//! their own file and line, help never suggests a shortcut the generated
//! AGENTS.md forbids, `fastc verify` counts every blocker, `fastc mutate`
//! covers the whole project, and `fastc plan` says its gates are not a
//! merge gate.
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SPEC: &str = "\
/// The port worker number `worker` listens on, or -1 past 65535.
@requires((base >= 1) && (base <= 65535))
@requires(worker >= 0)
@ensures((result == -1) || (result == (base + worker)))
@ensures(result <= 65535)
@panics(never)
spec fn worker_port(base: i32, worker: i32) -> i32;
";

/// The agent's first attempt: `base + worker` may overflow.
const OVERFLOWS: &str = "\
// Implements specs/port.fcs.

@implements(port::worker_port)
pub fn worker_port(base: i32, worker: i32) -> i32 {
    let p: i32 = base + worker;
    if (p > 65535) {
        return -1;
    }
    return p;
}

test \"worker 3\" {
    let p: i32 = worker_port(8000, 3);
    @assert(p == 8003);
}
";

/// The fixed body: compare against the room left first.
const GUARDED: &str = "\
// Implements specs/port.fcs.

@implements(port::worker_port)
pub fn worker_port(base: i32, worker: i32) -> i32 {
    if (worker > (65535 - base)) {
        return -1;
    }
    return base + worker;
}
";

fn project(port: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("specs")).unwrap();
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"portcfg\"\nversion = \"0.1.0\"\ntype = \"binary\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("specs/port.fcs"), SPEC).unwrap();
    let specs = fastc::specfile::SpecSet::load_detached(dir).unwrap();
    fastc::specgate::Lock::from_specs(&specs)
        .write(dir)
        .unwrap();
    std::fs::write(
        dir.join("src/main.fc"),
        "mod port;\n\nfn main() -> i32 {\n    return 0;\n}\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/port.fc"), port).unwrap();
    tmp
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("NO_COLOR", "1")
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

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// Help an agent reads must not offer a shortcut AGENTS.md forbids.
fn no_forbidden_shortcut(t: &str) {
    for shortcut in [
        "lower this function's level",
        "build this function at V2",
        "set `allow_runtime_checks = true`",
        "bound the operands with @requires",
        "weaken @ensures",
        "or drop @panics(never)",
        "--level V2`",
    ] {
        assert!(!t.contains(shortcut), "{shortcut:?} in:\n{t}");
    }
}

#[test]
fn verify_only_names_the_module_file_and_gives_spec_aware_help() {
    if !z3() {
        return;
    }
    let p = project(OVERFLOWS);
    let o = fastc(
        p.path(),
        &["verify", "--level", "V3", "--only", "port::worker_port"],
    );
    assert!(!o.status.success());
    let t = text(&o);
    // `let p: i32 = base + worker;` is line 5 of src/port.fc.
    assert!(t.replace('\\', "/").contains("src/port.fc:5:"), "{t}");
    assert!(!t.contains("<input>"), "{t}");
    assert!(
        t.contains("help: the signed arithmetic may overflow"),
        "{t}"
    );
    assert!(t.contains("spec's owner"), "{t}");
    no_forbidden_shortcut(&t);
    // Loop-free code: the symptom table, not the loop topic.
    assert!(t.contains("fastc guide errors"), "{t}");
    assert!(!t.contains("fastc guide loop"), "{t}");
}

#[test]
fn verify_counts_panics_never_and_renders_it_as_text() {
    if !z3() {
        return;
    }
    let p = project(OVERFLOWS);
    let o = fastc(p.path(), &["verify", "--level", "V3"]);
    assert!(!o.status.success());
    let t = text(&o);
    let prove = t.lines().find(|l| l.starts_with("prove:")).unwrap_or("");
    // The overflow, and the @panics(never) claim that fails on it.
    assert!(prove.contains("V3 blocked by 1"), "{t}");
    assert!(
        prove.contains("@panics(never) of `port::worker_port`"),
        "{t}"
    );
    assert!(!t.contains("panics_never: {"), "{t}");
    assert!(
        t.contains("@panics(never) of `port::worker_port` is not proven; what may trap:"),
        "{t}"
    );
    assert!(t.contains("(listed above)"), "{t}");
    no_forbidden_shortcut(&t);
}

#[test]
fn test_and_prove_point_at_the_module_file() {
    if !z3() {
        return;
    }
    let p = project(OVERFLOWS);
    // @panics(never) fails at every level, so the tests do not build.
    let o = fastc(p.path(), &["test", "--level", "V2"]);
    assert!(!o.status.success());
    let t = text(&o);
    assert!(t.replace('\\', "/").contains("src/port.fc:5:"), "{t}");
    assert!(!t.contains("main.fc:1:1"), "{t}");
    no_forbidden_shortcut(&t);
    let o = fastc(p.path(), &["prove", "--level", "V3"]);
    let t = text(&o);
    assert!(
        t.replace('\\', "/").contains("src/port.fc:5:18: PO-"),
        "{t}"
    );
}

#[test]
fn mutate_covers_module_files_and_rejects_an_unknown_function() {
    if !z3() {
        return;
    }
    let p = project(GUARDED);
    let o = fastc(p.path(), &["mutate", "--max", "2", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let f = &v["functions"][0];
    assert_eq!(f["function"], "port::worker_port", "{v}");
    assert!(
        Path::new(f["file"].as_str().unwrap_or("")).ends_with("src/port.fc"),
        "{v}"
    );
    assert_eq!(f["mutants"].as_array().map(Vec::len), Some(2), "{v}");
    // A bare name finds `port::worker_port`.
    let o = fastc(
        p.path(),
        &["mutate", "--function", "worker_port", "--max", "1"],
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("port::worker_port: 1 mutants"),
        "{}",
        text(&o)
    );
    // A name that matches nothing is an error, with the closest name.
    let o = fastc(p.path(), &["mutate", "--function", "port::worker_prt"]);
    assert!(!o.status.success());
    let t = text(&o);
    assert!(t.contains("matches no function"), "{t}");
    assert!(t.contains("did you mean `port::worker_port`?"), "{t}");
}

#[test]
fn plan_and_verify_only_say_they_are_not_a_merge_gate() {
    let p = project(GUARDED);
    let o = fastc(p.path(), &["plan"]);
    assert!(o.status.success(), "{}", text(&o));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("not a merge gate"), "{err}");
    assert!(err.contains("fastc spec check --since <base>"), "{err}");
    // The orders themselves stay on stdout, one per line.
    assert!(!String::from_utf8_lossy(&o.stdout).contains("merge gate"));
    if !z3() {
        return;
    }
    let o = fastc(
        p.path(),
        &["verify", "--level", "V3", "--only", "port::worker_port"],
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("not a merge gate"), "{}", text(&o));
}
