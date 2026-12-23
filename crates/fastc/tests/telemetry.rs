use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn local_private_and_opt_in() {
    let temp = tempfile::tempdir().unwrap();
    ok(temp.path(), &["new", "p", "--no-agent-files"]);
    let root = temp.path().join("p");
    let log = root.join(".fastc/telemetry.jsonl");
    fs::write(
        root.join("src/main.fc"),
        "fn main() -> i32 { let private_marker: bool = true; return private_marker; }",
    )
    .unwrap();
    assert!(!run(&root, &["verify"]).status.success());
    assert!(!log.exists());
    let args = ["verify", "--work-order", "/secret/order", "--turns", "4"];
    assert_eq!(run(&root.join("src"), &args).status.code(), Some(1));
    let raw = fs::read_to_string(log).unwrap();
    for secret in [
        "private_marker",
        "secret",
        "main.fc",
        root.to_str().unwrap(),
    ] {
        assert!(!raw.contains(secret));
    }
    let a: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(a["schema"], "fastc.telemetry.v1");
    assert_eq!(a["outcome"], "type_error", "{raw}");
    assert_eq!(a["usage"]["turns"], 4);
    assert_eq!(a["work_order"].as_str().unwrap().len(), 64);
    let failed = run(
        &root,
        &["verify", "--work-order", "a", "--telemetry-file", "."],
    );
    assert_eq!(failed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failed.stderr).contains("telemetry not recorded"));
}

#[test]
fn stable_export_and_first_green() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let args = ["report", "--output-format", "json"];
    assert_eq!(
        serde_json::from_str::<Value>(&ok(dir, &args)).unwrap(),
        json!({"schema":"fastc.report.v1","orders":{}})
    );
    for outcome in ["disproved", "spec-gate", "lint", "pass", "pass"] {
        ok(
            dir,
            &[
                "record",
                "--work-order",
                "one",
                "--duration-ms",
                "10",
                "--outcome",
                outcome,
                "--input-tokens",
                "2",
                "--cost-usd-micros",
                "0",
            ],
        );
    }
    ok(
        dir,
        &[
            "record",
            "--work-order",
            "two",
            "--duration-ms",
            "20",
            "--outcome",
            "test",
        ],
    );
    let log = dir.join(".fastc/telemetry.jsonl");
    let mut data = String::new();
    for (i, line) in fs::read_to_string(&log).unwrap().lines().enumerate() {
        let mut a: Value = serde_json::from_str(line).unwrap();
        a["finished_unix_ms"] = json!(100 + i * 20);
        data.push_str(&format!("{a}\n"));
    }
    fs::write(&log, data).unwrap();
    let report = ok(dir, &args);
    assert_eq!(report, ok(dir, &args));
    let v: Value = serde_json::from_str(&report).unwrap();
    let get = |id: &str| &v["orders"][fastc::bundle::sha256_hex(id.as_bytes())];
    assert_eq!(
        get("one"),
        &json!({"attempts":5,"rework":4,"failures":{"disproved":1,"spec_gate":1,"lint":1},
        "time_to_green_ms":70,"usage":{"input_tokens":10,"output_tokens":null,"turns":null,"cost_usd_micros":0}})
    );
    assert!(get("two")["time_to_green_ms"].is_null());
    assert!(ok(dir, &["report"]).contains("attempts=5"));
    fs::write(log, "{\"schema\":\"private_marker\"}\n").unwrap();
    let failed = run(dir, &args);
    assert!(!failed.status.success());
    assert!(!String::from_utf8_lossy(&failed.stderr).contains("private_marker"));
}

#[test]
fn verify_distinguishes_denied_lints_disproofs_and_unapproved_specs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n[lints]\nmisleading_contracts = \"deny\"\n",
    )
    .unwrap();
    let verify = |body: &str, expected: &str| {
        fs::write(
            dir.join("src/main.fc"),
            format!("{body}\nfn main() -> i32 {{ return 0; }}\n"),
        )
        .unwrap();
        let result = run(dir, &["verify", "--work-order", "p"]);
        let log = fs::read_to_string(dir.join(".fastc/telemetry.jsonl")).unwrap();
        let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
        assert_eq!(last["outcome"], expected, "{result:?}");
        assert_eq!(result.status.success(), expected == "pass");
    };
    verify(
        "@ensures(result == result)\nfn f(x: i32) -> i32 { return x; }",
        "lint",
    );
    if fastc::discharge::SmtBackend::detect().is_available() {
        verify(
            "@ensures(result > x)\nfn f(x: i32) -> i32 { return x; }",
            "disproved",
        );
        if Command::new("cc").arg("--version").output().is_ok() {
            verify("", "pass");
        }
        fs::create_dir(dir.join("specs")).unwrap();
        fs::write(
            dir.join("specs/math.fcs"),
            "@ensures(result == x)\nspec fn identity(x: i32) -> i32;\n",
        )
        .unwrap();
        verify(
            "@implements(math::identity)\nfn identity(x: i32) -> i32 { return x; }",
            "spec_gate",
        );
    }
}
