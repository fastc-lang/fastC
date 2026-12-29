//! `fastc bench` on the generated 10K-line fixture: the fixture is
//! written, every fixture mode produces a measurement, and the JSON
//! report carries units.

use std::process::Command;

#[test]
fn bench_runs_fixture_budgets() {
    let dir = tempfile::tempdir().unwrap();
    let budget = dir.path().join("compile-time-budget.toml");
    std::fs::write(
        &budget,
        r#"
[budgets.check]
description = "incremental check"
target_ms = 100000
fixture = "contracts_10k"
mode = "check_incremental"

[budgets.rss]
description = "peak rss"
target_mb = 4096
fixture = "contracts_10k"
mode = "peak_rss"

[measurement]
runs_per_benchmark = 1
warmup_runs = 0

[reporting]
emit_json = "report.json"
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["bench", "--budget"])
        .arg(&budget)
        .arg("--fail-on-regression")
        .output()
        .expect("spawn fastc");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}", stderr);

    let main_fc = dir
        .path()
        .join("target/bench-fixture/contracts_10k/src/main.fc");
    let lines = std::fs::read_to_string(&main_fc).unwrap().lines().count();
    assert!(lines > 9_500, "fixture has {} lines", lines);

    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("report.json")).unwrap())
            .unwrap();
    let results = report["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    for r in results {
        assert_eq!(r["status"], "pass", "{}\n{}", r, stderr);
        assert!(r["measured"].as_u64().unwrap() > 0, "{}", r);
    }
    let rss = results.iter().find(|r| r["name"] == "rss").unwrap();
    assert_eq!(rss["unit"], "MB");
}

#[test]
fn bench_fails_when_the_measured_command_fails() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("broken.fc"),
        "fn main() -> i32 { return ; }\n",
    )
    .unwrap();
    let budget = dir.path().join("compile-time-budget.toml");
    std::fs::write(
        &budget,
        r#"
[budgets.broken]
description = "peak rss of a file that fails to compile"
target_mb = 4096
inputs = "broken.fc"
mode = "peak_rss"

[measurement]
runs_per_benchmark = 1
warmup_runs = 0

[reporting]
emit_json = "report.json"
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["bench", "--budget"])
        .arg(&budget)
        .arg("--fail-on-regression")
        .output()
        .expect("spawn fastc");
    assert!(
        !out.status.success(),
        "a failing budget command must fail the gate\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("report.json")).unwrap())
            .unwrap();
    assert_eq!(report["overall_status"], "fail", "{}", report);
    let r = &report["results"][0];
    assert_eq!(r["status"], "fail", "{}", r);
    assert!(r["note"].as_str().unwrap_or("").contains("error:"), "{}", r);
}
