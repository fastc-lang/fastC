//! End-to-end provenance for two implementations of one approved spec.
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .current_dir(root)
        .env("HOME", root.join(".home"))
        .env("XDG_CACHE_HOME", root.join(".home/cache"))
        .env("SOURCE_DATE_EPOCH", "1")
        .args(args)
        .output()
        .unwrap()
}

fn ok(root: &Path, args: &[&str]) -> String {
    let o = run(root, args);
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/specs/frame");
    for dir in ["src", "specs"] {
        fs::create_dir(tmp.path().join(dir)).unwrap();
        for entry in fs::read_dir(example.join(dir)).unwrap() {
            let e = entry.unwrap();
            fs::copy(e.path(), tmp.path().join(dir).join(e.file_name())).unwrap();
        }
    }
    for file in ["fastc.toml", "specs.lock"] {
        fs::copy(example.join(file), tmp.path().join(file)).unwrap();
    }
    tmp
}

#[test]
fn bundle_and_approved_spec_are_bound_to_the_build() {
    let tmp = project();
    let root = tmp.path();
    let args = ["build", "--level", "V1", "--bundle", "proof"];
    ok(root, &args);
    let file = root.join("build/provenance.json");
    let bytes = fs::read(&file).unwrap();
    ok(root, &args);
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let rows = doc["functions"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let digest = fastc::bundle::sha256_hex(&fs::read(root.join("proof/manifest.json")).unwrap());
    for row in rows {
        assert_eq!(row["bundle_sha256"], digest);
    }
    let row: Value = serde_json::from_str(&ok(root, &["why", "frame_wide::payload_end"])).unwrap();
    assert_eq!(row, rows[1]);
    assert_eq!(row["spec"], "frame::payload_end");
    assert_eq!(row["approved_version"], row["spec_version"]);
    assert!(
        row["approved_version"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(rows[2]["spec"].is_null());
    assert!(!run(root, &["why", "payload_end"]).status.success());
    for args in [&["sbom"][..], &["sbom", "--format", "spdx"]] {
        assert!(ok(root, args).contains(doc["head_sha256"].as_str().unwrap()));
    }
    // Even editing a different function must invalidate a query for main.
    let edited =
        String::from_utf8(bytes)
            .unwrap()
            .replacen("frame::payload_end", "fake::payload_end", 1);
    fs::write(file, edited).unwrap();
    assert!(!run(root, &["why", "main"]).status.success());
    assert!(!run(root, &["sbom"]).status.success());
}

#[test]
fn cache_hits_refresh_attribution_and_reject_stale_orders() {
    let tmp = project();
    let root = tmp.path();
    let args = ["build", "--level", "V1"];
    ok(root, &args);
    let why = || serde_json::from_str::<Value>(&ok(root, &["why", "main"])).unwrap();
    let row = why();
    assert!(row["author"].is_null());
    assert!(row["bundle_sha256"].is_null());
    let order = root.join("fastc-changes.json");
    let mut change = json!({"main":{"author":"agent-17","commit":"a".repeat(40),"definition_sha256":row["definition_sha256"]}});
    fs::write(&order, change.to_string()).unwrap();
    let o = run(root, &args);
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(
        o.status.success() && stderr.contains("Cache hit"),
        "{stderr}"
    );
    assert_eq!(why()["author"], "agent-17");
    assert_eq!(why()["commit"], "a".repeat(40));
    change["main"]["definition_sha256"] = json!("stale");
    fs::write(order, change.to_string()).unwrap();
    assert!(!run(root, &args).status.success());
}
