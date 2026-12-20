//! `fastc diff` spec-weakening findings and `--deny-weakening` (#25).

use std::path::PathBuf;
use std::process::Command;

const OLD: &str = r#"
@requires(x >= 0)
@requires(x < 100)
@ensures(result > x)
@ensures(result < 200)
fn inc(x: i32) -> i32 {
    return x + 1;
}
"#;

/// Write `OLD` and `new` into a fresh temporary directory, which is
/// removed when the returned guard is dropped (#140).
fn write_pair(name: &str, new: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_diffw_{name}_"))
        .tempdir()
        .unwrap();
    let (o, n) = (dir.path().join("old.fc"), dir.path().join("new.fc"));
    std::fs::write(&o, OLD).unwrap();
    std::fs::write(&n, new).unwrap();
    (dir, o, n)
}

fn diff(old: &PathBuf, new: &PathBuf, extra: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("diff")
        .arg(old)
        .arg(new)
        .args(extra)
        .output()
        .expect("run fastc diff");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
    )
}

#[test]
fn dropped_ensures_is_reported_in_json_and_markdown() {
    let (_dir, o, n) = write_pair("drop", &OLD.replace("@ensures(result < 200)\n", ""));
    let (code, json) = diff(&o, &n, &["--format", "json"]);
    assert_eq!(code, 0, "findings alone don't fail the command");
    let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    let findings = v["spec_weakened"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{}", json);
    assert_eq!(findings[0]["name"], "inc");
    assert_eq!(findings[0]["kind"], "ensures-weakened");
    assert_eq!(findings[0]["clause"], "result < 200");

    let (_, md) = diff(&o, &n, &[]);
    assert!(md.contains("## Spec weakened (1)"), "{}", md);
    assert!(md.contains("ensures-weakened"), "{}", md);
}

#[test]
fn deny_weakening_exits_non_zero_only_on_findings() {
    let (_dir, o, n) = write_pair(
        "deny",
        &OLD.replace("@requires(x < 100)", "@requires(x < 50)"),
    );
    let (code, _) = diff(&o, &n, &["--deny-weakening"]);
    assert_eq!(code, 1);

    let (_dir, o, n) = write_pair("same", OLD);
    let (code, md) = diff(&o, &n, &["--deny-weakening"]);
    assert_eq!(code, 0, "{}", md);
    assert!(md.contains("_No semantic changes._"), "{}", md);
}
