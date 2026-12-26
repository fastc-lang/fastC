//! The assumptions ledger (#183) and proof bundles with `fastc recheck`
//! (#184), end to end through the CLI.
//!
//! Set `FASTC_BLESS=1` to rewrite the golden file.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn data(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(rel)
}

fn fastc_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join(".home"))
        .env("XDG_CACHE_HOME", dir.join(".home/cache"))
        .env("NO_COLOR", "1")
        .env_remove("SOURCE_DATE_EPOCH")
        .envs(env.iter().copied())
        .output()
        .expect("spawn fastc")
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
    fastc_env(dir, args, &[])
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn ok(o: &Output) -> String {
    assert!(o.status.success(), "fastc failed:\n{}", text(o));
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

const LEDGER: &str = r#"extern "C" {
    fn getpid() -> i32;
}

mod sys {
    extern "C" {
        fn getuid() -> i32;
    }

    pub fn uid() -> i32 {
        unsafe {
            return getuid();
        }
    }
}

fn pid() -> i32 {
    unsafe {
        return getpid();
    }
}

fn helper(x: i32) -> i32 {
    return x;
}

@verify(V3)
fn checked() -> i32 {
    return helper(pid()) - sys::uid();
}

fn main() -> i32 {
    return checked();
}
"#;

#[test]
fn ledger_document_matches_golden() {
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("ledger.fc"), LEDGER);
    let out = ok(&fastc(
        tmp.path(),
        &["assumptions", "ledger.fc", "--level", "V0"],
    ));
    let golden = data("golden/assumptions_ledger.json");
    if std::env::var_os("FASTC_BLESS").is_some() {
        write(&golden, &out);
        return;
    }
    let want = std::fs::read_to_string(&golden).expect("run with FASTC_BLESS=1");
    assert_eq!(
        out.replace("\r\n", "\n"),
        want.replace("\r\n", "\n"),
        "assumptions_ledger.json differs; run with FASTC_BLESS=1 if intended"
    );
    // Deterministic: a second run gives the same bytes.
    let again = ok(&fastc(
        tmp.path(),
        &["assumptions", "ledger.fc", "--level", "V0"],
    ));
    assert_eq!(out, again);
    // The text form names the same entries.
    let t = ok(&fastc(
        tmp.path(),
        &[
            "assumptions",
            "ledger.fc",
            "--level",
            "V0",
            "--output-format",
            "text",
        ],
    ));
    assert!(t.contains("fn checked: callee_level_v0 helper"), "{}", t);
    assert!(
        t.contains("fn checked: extern_call sys::getuid (indirect)"),
        "{}",
        t
    );
}

#[test]
fn a_v3_function_calling_an_extern_reports_it_and_removing_the_call_removes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let src = "extern \"C\" { fn getpid() -> i32; }\n\n\
               @verify(V3)\n\
               fn f(x: i32) -> i32 {\n    unsafe {\n        return getpid();\n    }\n}\n\n\
               fn main() -> i32 {\n    return f(1);\n}\n";
    write(&tmp.path().join("m.fc"), src);
    let verdict = |dir: &Path| -> serde_json::Value {
        let o = fastc(dir, &["prove", "m.fc", "--output-format", "json"]);
        let v: serde_json::Value =
            serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{}: {}", e, text(&o)));
        v["verdict"].clone()
    };
    let v = verdict(tmp.path());
    let has = |v: &serde_json::Value, kind: &str, f: &str, subject: &str| {
        v["assumptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["kind"] == kind && a["function"] == f && a["subject"] == subject)
    };
    assert!(has(&v, "extern_call", "f", "getpid"), "{:#}", v);
    assert!(has(&v, "unsafe_block", "f", "block 1"), "{:#}", v);
    assert!(
        v["trusted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["component"] == "prelude"
                && t["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("build-time V3 proofs")
                        && detail.contains("raw memory")))
    );
    // The text report lists them too.
    let t = text(&fastc(tmp.path(), &["prove", "m.fc"]));
    assert!(t.contains("fn f: extern_call getpid"), "{}", t);
    write(
        &tmp.path().join("m.fc"),
        &src.replace(
            "    unsafe {\n        return getpid();\n    }\n",
            "    return x;\n",
        ),
    );
    let v = verdict(tmp.path());
    assert!(!has(&v, "extern_call", "f", "getpid"), "{:#}", v);
    assert!(!has(&v, "unsafe_block", "f", "block 1"), "{:#}", v);
}

/// A project `app` with a path dependency `wire` that it imports.
fn project() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    write(
        &root.join("fastc.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nwire = { path = \"../vendor/wire\" }\n",
    );
    write(
        &root.join("src/main.fc"),
        "mod wire;\n\nfn main() -> i32 {\n    return wire::ping(1);\n}\n",
    );
    write(
        &tmp.path().join("vendor/wire/fastc.toml"),
        "[package]\nname = \"wire\"\nversion = \"0.2.0\"\ntype = \"library\"\n",
    );
    write(
        &tmp.path().join("vendor/wire/src/lib.fc"),
        "pub fn ping(x: i32) -> i32 {\n    return x;\n}\n",
    );
    (tmp, root)
}

const NET_WITH_EXTERN: &str = "extern \"C\" {\n    fn getpid() -> i32;\n}\n\n\
     pub fn ping(x: i32) -> i32 {\n    unsafe {\n        return getpid();\n    }\n}\n";

#[test]
fn baseline_fails_when_a_dependency_gains_an_extern_or_unsafe_block() {
    let (tmp, root) = project();
    ok(&fastc(
        &root,
        &["assumptions", "-o", "assumptions.baseline.json"],
    ));
    let base = std::fs::read_to_string(root.join("assumptions.baseline.json")).unwrap();
    assert!(
        base.contains("\"schema\": \"fastc.assumptions.v1\""),
        "{}",
        base
    );
    ok(&fastc(
        &root,
        &["assumptions", "--baseline", "assumptions.baseline.json"],
    ));

    // The dependency update brings an extern call in an unsafe block.
    write(&tmp.path().join("vendor/wire/src/lib.fc"), NET_WITH_EXTERN);
    let o = fastc(
        &root,
        &["assumptions", "--baseline", "assumptions.baseline.json"],
    );
    assert!(!o.status.success(), "{}", text(&o));
    let t = text(&o);
    assert!(
        t.contains("package wire: fn wire::ping: extern_call wire::getpid"),
        "{}",
        t
    );
    assert!(
        t.contains("package wire: fn wire::ping: unsafe_block block 1"),
        "{}",
        t
    );
    // The root reaches it through the dependency.
    assert!(
        t.contains("package app: fn main: extern_call wire::getpid (indirect)"),
        "{}",
        t
    );

    // Accepting the change: refresh the baseline.
    ok(&fastc(
        &root,
        &["assumptions", "-o", "assumptions.baseline.json"],
    ));
    ok(&fastc(
        &root,
        &["assumptions", "--baseline", "assumptions.baseline.json"],
    ));

    // A second unsafe block in a function that already had one is new too.
    write(
        &tmp.path().join("vendor/wire/src/lib.fc"),
        &NET_WITH_EXTERN.replace(
            "    unsafe {\n        return getpid();",
            "    unsafe {\n        let p: i32 = getpid();\n    }\n    unsafe {\n        return getpid();",
        ),
    );
    let o = fastc(
        &root,
        &["assumptions", "--baseline", "assumptions.baseline.json"],
    );
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("unsafe_block block 2"), "{}", text(&o));
}

#[test]
fn a_dependency_below_the_project_level_is_an_assumption() {
    let (tmp, root) = project();
    write(
        &tmp.path().join("vendor/wire/fastc.toml"),
        "[package]\nname = \"wire\"\nversion = \"0.2.0\"\ntype = \"library\"\n\n[verification]\ndefault = \"V1\"\n",
    );
    let out = ok(&fastc(&root, &["assumptions"]));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let dep = v["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "wire")
        .unwrap();
    assert!(
        dep["assumptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["kind"] == "dependency_level" && a["function"].is_null()),
        "{:#}",
        v
    );
}

#[test]
fn sbom_records_assumption_counts_per_package() {
    let (tmp, root) = project();
    write(&tmp.path().join("vendor/wire/src/lib.fc"), NET_WITH_EXTERN);
    let out = ok(&fastc(&root, &["sbom"]));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let dep = v["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "wire")
        .unwrap();
    let prop = |name: &str| {
        dep["properties"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .map(|p| p["value"].as_str().unwrap().to_string())
    };
    assert_eq!(
        prop("fastc:assumptions:extern_functions").as_deref(),
        Some("1")
    );
    assert_eq!(
        prop("fastc:assumptions:unsafe_blocks").as_deref(),
        Some("1")
    );
    let root_props = v["metadata"]["properties"].as_array().unwrap();
    assert!(
        root_props
            .iter()
            .any(|p| p["name"] == "fastc:assumptions:extern_functions" && p["value"] == "0")
    );
}

#[test]
fn build_writes_the_ledger_and_a_cache_hit_restores_it() {
    let (tmp, root) = project();
    write(&tmp.path().join("vendor/wire/src/lib.fc"), NET_WITH_EXTERN);
    let o = fastc(&root, &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("Assumptions ("), "{}", text(&o));
    let ledger = std::fs::read_to_string(root.join("build/assumptions.json")).unwrap();
    assert!(ledger.contains("extern_call"), "{}", ledger);
    std::fs::remove_file(root.join("build/assumptions.json")).unwrap();
    let o = fastc(&root, &["build"]);
    assert!(text(&o).contains("Cache hit"), "{}", text(&o));
    assert_eq!(
        std::fs::read_to_string(root.join("build/assumptions.json")).unwrap(),
        ledger
    );
}

#[test]
fn review_lists_assumptions_first() {
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("ledger.fc"), LEDGER);
    let md = ok(&fastc(tmp.path(), &["review", "ledger.fc"]));
    let a = md.find("## Assumptions").expect(&md);
    assert!(md.contains("**extern_call** `getpid`"), "{}", md);
    for later in ["## FFI and unsafe code", "## `checked`"] {
        if let Some(i) = md.find(later) {
            assert!(a < i, "Assumptions must come before {}", later);
        }
    }
    let json = ok(&fastc(tmp.path(), &["review", "ledger.fc", "--json"]));
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        v["assumptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["kind"] == "extern_call" && a["function"] == "pid")
    );
}

const PROVED: &str = "@requires(x < 100)\n@ensures(result > x)\nfn inc(x: i32) -> i32 {\n    return x + 1;\n}\n\n\
                      @ensures(result >= 0)\nfn clamp(x: i32) -> i32 {\n    if (x < 0) {\n        return 0;\n    }\n    return x;\n}\n\n\
                      fn main() -> i32 {\n    return inc(clamp(5) % 50);\n}\n";

#[test]
fn bundle_round_trips_and_is_deterministic() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("p.fc"), PROVED);
    let o = fastc_env(
        tmp.path(),
        &["prove", "p.fc", "--bundle", "b1"],
        &[("SOURCE_DATE_EPOCH", "1798761599")],
    );
    assert!(o.status.success(), "{}", text(&o));
    let m: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(tmp.path().join("b1/manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(m["schema"], "fastc.bundle.v1");
    assert_eq!(m["created"], 1798761599u64);
    assert_eq!(m["entry"], "p.fc");
    assert!(m["solver"]["rlimit"].as_u64().unwrap() > 0);
    assert!(!m["queries"].as_array().unwrap().is_empty());
    assert!(
        m["queries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|q| q["answer"] == "unsat" && !q["obligations"].as_array().unwrap().is_empty())
    );
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(tmp.path().join("b1/report.json")).unwrap())
            .unwrap();
    assert!(report["verdict"]["assumptions"].is_array());
    // Recheck from the bundle alone, elsewhere, with no cache.
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("b");
    std::fs::create_dir_all(copy.join("queries")).unwrap();
    for e in walk(&tmp.path().join("b1")) {
        let rel = e.strip_prefix(tmp.path().join("b1")).unwrap();
        std::fs::copy(&e, copy.join(rel)).unwrap();
    }
    let o = fastc(
        elsewhere.path(),
        &["recheck", "b", "--output-format", "json"],
    );
    assert!(o.status.success(), "{}", text(&o));
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["passed"], true);
    assert!(
        r["queries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|q| q["outcome"] == "agrees")
    );
    // The same sources, compiler and solver give the same bytes, with a
    // warm cache too.
    let o = fastc_env(
        tmp.path(),
        &["prove", "p.fc", "--bundle", "b2"],
        &[("SOURCE_DATE_EPOCH", "1798761599")],
    );
    assert!(o.status.success(), "{}", text(&o));
    for f in walk(&tmp.path().join("b1")) {
        let rel = f.strip_prefix(tmp.path().join("b1")).unwrap();
        assert_eq!(
            std::fs::read(&f).unwrap(),
            std::fs::read(tmp.path().join("b2").join(rel)).unwrap(),
            "{} differs",
            rel.display()
        );
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out.sort();
    out
}

#[test]
fn recheck_reports_an_edited_bundle() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("p.fc"), PROVED);
    ok(&fastc(tmp.path(), &["prove", "p.fc", "--bundle", "b"]));
    let b = tmp.path().join("b");
    // A query script edited after the fact.
    let q = walk(&b.join("queries")).remove(0);
    let script = std::fs::read_to_string(&q).unwrap();
    std::fs::write(
        &q,
        script.replace("(check-sat)", "(assert false)\n(check-sat)"),
    )
    .unwrap();
    let o = fastc(tmp.path(), &["recheck", "b"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("TAMPERED"), "{}", text(&o));
    assert!(text(&o).contains("hash does not match"), "{}", text(&o));
    std::fs::write(&q, &script).unwrap();
    ok(&fastc(tmp.path(), &["recheck", "b"]));
    // A forged answer, with every hash recomputed so the bundle is
    // consistent: re-running the solver still catches it.
    let manifest = std::fs::read_to_string(b.join("manifest.json")).unwrap();
    let mut m: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    let q = m["queries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|q| q["answer"] == "unsat" && !q["obligations"].as_array().unwrap().is_empty())
        .expect("a proof with an obligation");
    q["answer"] = "sat".into();
    let forged = serde_json::to_string_pretty(&m).unwrap() + "\n";
    assert_ne!(forged, manifest);
    std::fs::write(b.join("manifest.json"), &forged).unwrap();
    std::fs::write(
        b.join("manifest.json.sha256"),
        format!(
            "{}  manifest.json\n",
            fastc::bundle::sha256_hex(forged.as_bytes())
        ),
    )
    .unwrap();
    let o = fastc(tmp.path(), &["recheck", "b"]);
    assert!(!o.status.success());
    let t = text(&o);
    assert!(t.contains("DIFFERS"), "{}", t);
    assert!(t.contains("PO-"), "the obligation is named: {}", t);
    assert!(!t.contains("TAMPERED"), "{}", t);
}

#[test]
fn recheck_needs_a_bundle_and_cvc5_must_be_configured() {
    let tmp = tempfile::tempdir().unwrap();
    let o = fastc(tmp.path(), &["recheck", "nothing"]);
    assert!(!o.status.success());
    // cvc5 is found as the solver portfolio finds it (#90): FASTC_CVC5,
    // else PATH; a FASTC_CVC5 that is not a file is an error.
    let o = fastc_env(
        tmp.path(),
        &["recheck", "nothing", "--solver", "cvc5"],
        &[("FASTC_CVC5", "/nonexistent/cvc5")],
    );
    assert!(!o.status.success());
    assert!(text(&o).contains("FASTC_CVC5"), "{}", text(&o));
}

#[cfg(unix)]
fn fake_solver(dir: &Path, answer: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(format!("fake-{}", answer));
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo fake-solver 0.1; exit 0; fi\ncat >/dev/null\necho {}\n",
            answer
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(unix)]
#[test]
fn recheck_with_a_solver_that_disagrees_fails() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("p.fc"), PROVED);
    ok(&fastc(tmp.path(), &["prove", "p.fc", "--bundle", "b"]));
    // A "Z3" that finds a counterexample to everything.
    let sat = fake_solver(tmp.path(), "sat");
    let o = fastc_env(
        tmp.path(),
        &["recheck", "b"],
        &[("FASTC_Z3", sat.to_str().unwrap())],
    );
    assert!(!o.status.success());
    let t = text(&o);
    assert!(t.contains("DIFFERS") && t.contains("z3 says sat"), "{}", t);
    assert!(t.contains("note: the bundle was made with"), "{}", t);
    // A cvc5 that agrees with Z3's `unsat` answers and gives up on the
    // rest: nothing differs.
    let unsat = fake_solver(tmp.path(), "unsat");
    let o = fastc_env(
        tmp.path(),
        &[
            "recheck",
            "b",
            "--solver",
            "cvc5",
            "--output-format",
            "json",
        ],
        &[("FASTC_CVC5", unsat.to_str().unwrap())],
    );
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(r["solver"], "cvc5");
    let differs = r["queries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|q| q["outcome"] == "differs")
        .count();
    let sat_answers = r["queries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|q| q["expected"] == "sat")
        .count();
    assert_eq!(differs, sat_answers, "{:#}", r);
}

#[test]
fn build_bundle_catches_a_poisoned_proof_cache() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("p");
    write(
        &root.join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    );
    write(
        &root.join("src/main.fc"),
        "@ensures(result > x)\nfn inc(x: i32) -> i32 {\n    if (x > 100) {\n        return x;\n    }\n    return x + 1;\n}\n\nfn main() -> i32 {\n    return inc(1);\n}\n",
    );
    let o = fastc(&root, &["build", "--level", "V3"]);
    assert!(!o.status.success(), "{}", text(&o));
    // Rewrite every cached SMT verdict to "proven".
    let mut n = 0;
    for f in walk(&root.join(".fastc/cache/discharge")) {
        let t = std::fs::read_to_string(&f).unwrap();
        if t.contains("\"r\":\"failed\"") || t.contains("\"r\": \"failed\"") {
            std::fs::write(&f, "{\"r\":\"proven\"}").unwrap();
            n += 1;
        }
    }
    assert!(n > 0, "nothing to poison");
    let o = fastc(&root, &["build", "--level", "V3", "--bundle", "bundle"]);
    assert!(
        o.status.success(),
        "the poisoned cache makes the build pass: {}",
        text(&o)
    );
    let o = fastc(&root, &["recheck", "bundle"]);
    assert!(!o.status.success(), "{}", text(&o));
    let t = text(&o);
    assert!(t.contains("DIFFERS"), "{}", t);
    assert!(t.contains("bundle says unsat, z3 says sat"), "{}", t);
    // The obligation the build trusted the cache for is named.
    let report = std::fs::read_to_string(root.join("bundle/report.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&report).unwrap();
    let id = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["function"] == "inc" && o["clause"] == "ensures")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(t.contains(&id), "{} not named in:\n{}", id, t);
}

/// Acceptance for #184: every program in `examples/` round-trips through
/// a bundle with zero differences.
#[test]
fn examples_round_trip_through_bundles() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&examples)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "fc"))
        .collect();
    files.sort();
    let tmp = tempfile::tempdir().unwrap();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let queries = std::sync::atomic::AtomicUsize::new(0);
    let jobs = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(f) = files.get(i) else { break };
                    let dir = tmp.path().join(format!("b{}", i));
                    let o = fastc(
                        tmp.path(),
                        &[
                            "prove",
                            f.to_str().unwrap(),
                            "--bundle",
                            dir.to_str().unwrap(),
                        ],
                    );
                    if !dir.join("manifest.json").exists() {
                        // A file `prove` rejects writes no bundle.
                        assert!(!o.status.success());
                        continue;
                    }
                    let o = fastc(
                        tmp.path(),
                        &["recheck", dir.to_str().unwrap(), "--output-format", "json"],
                    );
                    let r: serde_json::Value =
                        serde_json::from_slice(&o.stdout).unwrap_or_default();
                    queries.fetch_add(
                        r["queries"].as_array().map_or(0, |q| q.len()),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    if r["passed"] != true {
                        failures
                            .lock()
                            .unwrap()
                            .push(format!("{}:\n{}", f.display(), text(&o)));
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        queries.into_inner() > 0,
        "the examples sent no SMT query at all"
    );
}

/// One program in the long form of 1.5 and in the compact body syntax of
/// RFC 0010 (#236): `let` without a type, a `u64` literal typed by its
/// context, `+=`, bare conditions, `-> void` left out. The long form is
/// what the shorthand means (an `i32` literal needs no cast in 1.5).
const LONG_FORM: &str = r#"extern "C" {
    fn getpid() -> i32;
}

fn pid() -> i32 {
    unsafe {
        return getpid();
    }
}

@requires(n <= 1000)
@ensures(result >= 0)
fn sum_to(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    @invariant(total >= 0)
    @invariant(i >= 0)
    while (i < n) {
        i = i + 1;
        total = total + 1;
    }
    return total;
}

@verify(V3)
@requires((x >= 0) && (x <= 100))
@ensures(result > x)
fn bump(x: i32) -> i32 {
    let y: i32 = x + 1;
    if (y > 100) {
        return y;
    }
    return y;
}

fn note(x: i32) -> void {
    let p: i32 = pid();
}

@ensures(result >= 7)
fn widen(n: u32) -> u64 {
    let t: u64 = cast(u64, 7);
    t = t + cast(u64, n);
    return t;
}

fn main() -> i32 {
    note(1);
    return bump(3) + sum_to(10);
}
"#;

const COMPACT_FORM: &str = r#"extern "C" {
    fn getpid() -> i32;
}

fn pid() -> i32 {
    unsafe {
        return getpid();
    }
}

@requires(n <= 1000)
@ensures(result >= 0)
fn sum_to(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    @invariant(total >= 0)
    @invariant(i >= 0)
    while i < n {
        i += 1;
        total += 1;
    }
    return total;
}

@verify(V3)
@requires((x >= 0) && (x <= 100))
@ensures(result > x)
fn bump(x: i32) -> i32 {
    let y = x + 1;
    if y > 100 {
        return y;
    }
    return y;
}

fn note(x: i32) {
    let p = pid();
}

@ensures(result >= 7)
fn widen(n: u32) -> u64 {
    let t: u64 = 7;
    t += cast(u64, n);
    return t;
}

fn main() -> i32 {
    note(1);
    return bump(3) + sum_to(10);
}
"#;

/// #183 and #184 over RFC 0010: the shorthand is elaborated to the long
/// form before verification, so a program's ledger, report and SMT
/// queries do not depend on which form it is written in. (The bundle's
/// `inputs` hash the source text, so they differ, as they should.)
#[test]
fn compact_and_long_form_have_the_same_ledger_and_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let run = |name: &str, src: &str| -> (String, serde_json::Value, PathBuf) {
        let dir = tmp.path().join(name);
        write(&dir.join("p.fc"), src);
        let doc = ok(&fastc(&dir, &["assumptions", "p.fc", "--level", "V2"]));
        let o = fastc(&dir, &["prove", "p.fc", "--output-format", "json"]);
        let v: serde_json::Value =
            serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{}: {}", e, text(&o)));
        let o = fastc(&dir, &["prove", "p.fc", "--bundle", "b"]);
        assert!(dir.join("b/manifest.json").exists(), "{}", text(&o));
        (doc, v["verdict"].clone(), dir.join("b"))
    };
    let (long_doc, long_verdict, long_b) = run("long", LONG_FORM);
    let (short_doc, short_verdict, short_b) = run("compact", COMPACT_FORM);
    assert!(long_doc.contains("extern_call"), "{}", long_doc);
    assert_eq!(long_doc, short_doc, "the assumptions documents differ");
    assert_eq!(long_verdict, short_verdict, "the verdicts differ");
    for f in ["report.json", "assumptions.json"] {
        assert_eq!(
            std::fs::read_to_string(long_b.join(f)).unwrap(),
            std::fs::read_to_string(short_b.join(f)).unwrap(),
            "bundle {} differs",
            f
        );
    }
    let names = |b: &Path| -> Vec<PathBuf> {
        walk(&b.join("queries"))
            .into_iter()
            .map(|p| p.strip_prefix(b).unwrap().to_path_buf())
            .collect()
    };
    assert_eq!(names(&long_b), names(&short_b), "the SMT queries differ");
    let manifest = |b: &Path| -> serde_json::Value {
        let mut m: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(b.join("manifest.json")).unwrap())
                .unwrap();
        // The sources themselves differ; everything else must not.
        m.as_object_mut().unwrap().remove("inputs");
        m
    };
    assert_eq!(manifest(&long_b), manifest(&short_b));
    if z3() {
        assert!(
            !manifest(&long_b)["queries"].as_array().unwrap().is_empty(),
            "no SMT query to compare"
        );
    }
}
