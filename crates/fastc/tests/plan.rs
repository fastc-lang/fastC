//! Work orders are stable and independently checkable (#263).
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

fn cli(dir: &Path, args: &[&str], ok: bool) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        out.status.success(),
        ok,
        "{args:?}: {stdout} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

fn golden(dir: &Path, want: &str) {
    let first = cli(dir, &["plan", "--json"], true);
    assert_eq!(first, cli(dir, &["plan", "--json"], true));
    assert_eq!(first, want);
}

fn fixture() -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("src")).unwrap();
    fs::create_dir(dir.join("specs")).unwrap();
    fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"orders\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("specs/base.fcs"),
        "@ensures(result == x)\nspec fn identity(x: i32) -> i32;\n",
    )
    .unwrap();
    fs::write(dir.join("specs/api.fcs"),"spec fn wrapper(x: i32) -> i32;\nspec fn missing() -> i32;\nspec fn later() -> i32;\nspec fn broken() -> i32;\n").unwrap();
    let specs = fastc::specfile::SpecSet::load_detached(dir).unwrap();
    fs::write(
        dir.join("specs.lock"),
        fastc::specgate::Lock::from_specs(&specs).render(),
    )
    .unwrap();
    fs::write(
        dir.join("src/base.fc"),
        "@implements(base::identity)\npub fn echo(x: i32) -> i32 { return x; }\npub fn other() -> i32 { return true; }\n",
    )
    .unwrap();
    fs::write(
        dir.join("src/main.fc"),
        r#"mod base;
use base::{echo, other};
fn helper(x: i32) -> i32 { return echo(x); }
@implements(api::wrapper)
fn wrap(x: i32) -> i32 { return helper(x); }
@implements(api::later)
@stub
fn later() -> i32 { return 0; }
@implements(api::broken)
fn broken() -> i32 { return true; }
fn main() -> i32 { return broken(); }
test "selected" { let value = wrap(7); @assert(value == 7); }
test "other" { let value = broken(); @assert(value == 1); }
"#,
    )
    .unwrap();
    tmp
}

#[test]
fn frame() {
    if fastc::discharge::SmtBackend::detect().is_available() {
        golden(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/specs/frame"),
            include_str!("plan/frame.json"),
        );
    }
}

#[test]
fn graph() {
    let tmp = fixture();
    golden(tmp.path(), include_str!("plan/multi.json"));
    let commands = cli(tmp.path(), &["plan", "--grite"], true);
    assert_eq!(commands.matches("grite issue create").count(), 3);
    assert!(!commands.contains("Implement api::wrapper"));
}

#[test]
fn scoped_gate() {
    let tmp = fixture();
    let dir = tmp.path();
    let gate = ["verify", "--level", "V3", "--only", "api::wrapper"];
    cli(dir, &gate, true);
    let code = fs::read_to_string(dir.join("build/test/main_test.c")).unwrap();
    assert!(!code.contains("broken"));
    let path = dir.join("src/base.fc");
    let good = fs::read_to_string(&path).unwrap();
    fs::write(&path, good.replace("return x;", "return 0;")).unwrap();
    let out = cli(
        dir,
        &[
            "verify",
            "--only",
            "api::wrapper",
            "--output-format",
            "json",
        ],
        false,
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap()["ok"],
        false
    );
    fs::write(&path, good).unwrap();
    for name in ["api::later", "api::broken", "api::missing", "api::unknown"] {
        cli(dir, &["verify", "--only", name], false);
    }
    let path = dir.join("src/main.fc");
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("value == 7", "value == 8"),
    )
    .unwrap();
    cli(dir, &gate, false);
}

#[test]
fn approvals() {
    let tmp = fixture();
    let dir = tmp.path();
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--no-gpg-sign",
            "-qm",
            "base",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(dir)
                .status()
                .unwrap()
                .success()
        );
    }
    let json = cli(dir, &["plan", "--since", "HEAD", "--json"], true);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap()["orders"],
        serde_json::json!([])
    );
    cli(dir, &["plan", "--since", "bad-ref"], false);
    fs::write(
        dir.join("specs/base.fcs"),
        "spec fn identity(x: i32) -> i32;\n",
    )
    .unwrap();
    cli(dir, &["plan"], false);
    cli(dir, &["verify", "--only", "api::wrapper"], false);
    let specs = fastc::specfile::SpecSet::load_detached(dir).unwrap();
    fs::write(
        dir.join("specs.lock"),
        fastc::specgate::Lock::from_specs(&specs).render(),
    )
    .unwrap();
    let json = cli(dir, &["plan", "--since", "HEAD", "--json"], true);
    let v = serde_json::from_str::<serde_json::Value>(&json).unwrap();
    assert_eq!(v["orders"].as_array().unwrap().len(), 2);
    assert_eq!(v["orders"][0]["id"], "api::wrapper");
}
