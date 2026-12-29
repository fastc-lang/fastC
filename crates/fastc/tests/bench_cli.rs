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
        if cfg!(not(unix)) && r["name"] == "rss" {
            assert_eq!(r["status"], "skip");
            continue;
        }
        assert_eq!(r["status"], "pass", "{}\n{}", r, stderr);
        assert!(r["measured"].as_u64().unwrap() > 0, "{}", r);
    }
    let rss = results.iter().find(|r| r["name"] == "rss").unwrap();
    assert_eq!(rss["unit"], "MB");
}

#[test]
fn failed_budget_command_is_visible_in_both_reports() {
    for (enforce, warmups, gate, status, exit) in [
        (true, 1, true, "fail", 1),
        (true, 0, false, "fail", 0),
        (false, 0, true, "warn", 0),
    ] {
        let dir = tempfile::tempdir().unwrap();
        // The child build must fail while parsing the manifest, before proof or linking.
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/main.fc"),
            "fn main() -> i32 { return 0; }",
        )
        .unwrap();
        std::fs::write(dir.path().join("fastc.toml"), "[invalid").unwrap();
        std::fs::write(
            dir.path().join("compile-time-budget.toml"),
            format!(
                r#"
[budgets.build]
description = "failed command"
mode = "build_noop"
inputs = "src/main.fc"
target_ms = 100
enforce = {enforce}
note = "baseline"
[measurement]
warmup_runs = {warmups}
runs_per_benchmark = 2
[reporting]
emit_json = "report.json"
emit_markdown = "report.md"
"#
            ),
        )
        .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
        // Satisfy solver discovery on hosts without Z3; the solver is never run.
        cmd.env("FASTC_Z3", env!("CARGO_BIN_EXE_fastc"))
            .current_dir(dir.path())
            .arg("bench");
        if gate {
            cmd.arg("--fail-on-regression");
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(exit), "{out:?}");
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        let report: serde_json::Value = serde_json::from_str(&read("report.json")).unwrap();
        assert_eq!(report["overall_status"], status);
        let row = &report["results"][0];
        assert_eq!(row["status"], status);
        assert_eq!(row["all_runs"], serde_json::json!([]));
        let note = row["note"].as_str().unwrap();
        assert!(
            note.contains("fastc build failed (") && note.contains("baseline"),
            "{note}"
        );
        let diagnostic = note
            .split_once("): ")
            .unwrap()
            .1
            .trim_end_matches("; baseline");
        assert!(diagnostic.chars().any(char::is_alphanumeric), "{note}");
        assert_eq!(note.contains("warmup"), warmups > 0);
        let md = read("report.md");
        let label = if enforce {
            "Error"
        } else {
            "Error (warn-only)"
        };
        assert!(md.contains(&format!("| — | — | {label} |")) && md.contains(note));
    }
}
