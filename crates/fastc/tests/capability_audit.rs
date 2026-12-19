//! The capability-audit walkthrough
//! (`documentation/docs/language/capability-audit.md`) shows real tool
//! output for the before/after example in `examples/capability-audit/`.
//! This test reruns those commands and checks that the page still
//! embeds exactly what fastC prints, so the walkthrough cannot drift
//! from the compiler.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn example_dir() -> PathBuf {
    repo_root().join("examples/capability-audit")
}

fn page() -> String {
    std::fs::read_to_string(repo_root().join("documentation/docs/language/capability-audit.md"))
        .expect("read capability-audit.md")
}

fn fastc(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(example_dir())
        .output()
        .expect("run fastc");
    assert!(
        out.status.success(),
        "fastc {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 output")
}

/// `fastc diff` without z3 on PATH. With z3 the weakened-contract check
/// is semantic and its counterexample is whatever model the installed
/// Z3 picks, so the page shows the syntactic output, which is the same
/// everywhere, and describes the z3 variant in prose.
fn fastc_diff_without_z3(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("diff")
        .args(args)
        .current_dir(example_dir())
        .env("PATH", "")
        .output()
        .expect("run fastc");
    assert!(
        out.status.success(),
        "fastc diff {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 output")
}

fn assert_on_page(page: &str, what: &str, text: &str) {
    assert!(
        page.contains(text),
        "capability-audit.md is out of date: {what} is not on the page verbatim.\n\
         Current output:\n{text}"
    );
}

#[test]
fn page_embeds_current_sources() {
    let page = page();
    for v in ["before", "after"] {
        let src = std::fs::read_to_string(example_dir().join(v).join("main.fc")).unwrap();
        assert_on_page(&page, &format!("{v}/main.fc"), &src);
    }
}

#[test]
fn page_shows_real_caps_json() {
    let page = page();
    let work = tempfile::tempdir().unwrap();
    let mut seen = Vec::new();
    for v in ["before", "after"] {
        let caps = work.path().join(format!("{v}-caps.json"));
        let c_out = work.path().join(format!("{v}.c"));
        fastc(&[
            "compile",
            &format!("{v}/main.fc"),
            "-o",
            c_out.to_str().unwrap(),
            &format!("--caps-output={}", caps.display()),
        ]);
        let text = std::fs::read_to_string(&caps).unwrap();
        assert_on_page(&page, &format!("caps.json for {v}"), &text);
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        seen.push(json["summary"]["capabilities_seen"].clone());
    }
    // The point of the walkthrough: the PR adds network access.
    assert_eq!(seen[0], serde_json::json!(["CapFsRead"]));
    assert_eq!(seen[1], serde_json::json!(["CapFsRead", "CapNetConnect"]));
}

#[test]
fn page_shows_real_diff_and_context() {
    let page = page();
    let diff_md = fastc_diff_without_z3(&["before/main.fc", "after/main.fc"]);
    assert!(diff_md.contains("ref(CapNetConnect)"), "{diff_md}");
    assert_on_page(&page, "fastc diff", &diff_md);
    let diff_json = fastc_diff_without_z3(&["before/main.fc", "after/main.fc", "--format", "json"]);
    assert!(
        diff_json.contains("\"kind\": \"ensures-weakened\""),
        "{diff_json}"
    );
    assert_on_page(&page, "fastc diff --format json", &diff_json);
    for v in ["before", "after"] {
        let ctx = fastc(&["context", &format!("{v}/main.fc")]);
        assert_on_page(&page, &format!("fastc context {v}/main.fc"), &ctx);
    }
}
