//! `--output-format json` returns the documented error envelope
//! (`{"status": "error", "diagnostics": [...]}`) and exit code 1,
//! for both `compile` and `check`.

use std::process::Command;

fn run(subcommand: &str) -> (i32, String) {
    let dir = std::env::temp_dir().join(format!("fastc_json_output_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join(format!("bad_{}.fc", subcommand));
    std::fs::write(&src, "fn main() -> i32 { return x; }\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg(subcommand)
        .arg(&src)
        .args(["--output-format", "json"])
        .output()
        .expect("spawn fastc");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn assert_error_envelope(subcommand: &str) {
    let (code, stdout) = run(subcommand);
    assert_eq!(code, 1, "{} should exit 1 on error", subcommand);
    let v: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("{} stdout is not JSON ({}):\n{}", subcommand, e, stdout));
    assert_eq!(v["status"], "error");
    let d = &v["diagnostics"][0];
    assert_eq!(d["rule_id"], "E_RESOLVE");
    assert_eq!(d["message"], "undefined name 'x'");
    assert!(d["span"]["start"].is_u64());
}

#[test]
fn compile_json_reports_errors_as_envelope() {
    assert_error_envelope("compile");
}

#[test]
fn check_json_reports_errors_as_envelope() {
    assert_error_envelope("check");
}

#[test]
fn version_flag_reports_the_crate_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("--version")
        .output()
        .expect("spawn fastc");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("fastc {}", env!("CARGO_PKG_VERSION"))
    );
}
