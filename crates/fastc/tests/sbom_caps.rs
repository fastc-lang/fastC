//! `fastc sbom` and `fastc caps` (#86).
//!
//! The SBOM is checked against golden files and validated against the
//! official schemas, vendored in `tests/data/schemas/`:
//! `bom-1.5.schema.json`, `spdx.schema.json` and `jsf-0.82.schema.json`
//! from github.com/CycloneDX/specification (tag 1.5, Apache-2.0), and
//! `spdx-2.3.schema.json` from github.com/spdx/spdx-spec (tag v2.3).
//!
//! Set `FASTC_BLESS=1` to rewrite the golden files.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GIT_SHA: &str = "4f2a9c0d1e3b5a7c9e1f3a5b7c9d1e3f5a7b9c1d3e5f7a9b1c3d5e7f9a1b3c5d";
const GIT_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn data(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(rel)
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join(".home"))
        .env("XDG_CACHE_HOME", dir.join(".home/cache"))
        .env("SOURCE_DATE_EPOCH", "1798761599")
        .output()
        .expect("spawn fastc")
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project `app` with a vendored path dependency `netkit` and, when
/// `with_git` is set, a git dependency `jsonkit` pinned in `fastc.lock`
/// (the SBOM needs no fetch; `fastc caps` does, so it uses `with_git =
/// false`).
fn project(with_git: bool) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::Builder::new()
        .prefix("fastc_sbom_caps_")
        .tempdir()
        .unwrap();
    let root = tmp.path().join("app");
    let mut manifest = String::from(
        "[package]\nname = \"app\"\nversion = \"0.3.0\"\n\n[dependencies]\nnetkit = { path = \"../vendor/net\" }\n",
    );
    if with_git {
        manifest.push_str(
            "jsonkit = { git = \"https://github.com/acme/fastc-json\", tag = \"v0.2.0\" }\n",
        );
        write(
            &root.join("fastc.lock"),
            &format!(
                "[[package]]\nname = \"jsonkit\"\nversion = \"0.2.0\"\nsource = \"git+https://github.com/acme/fastc-json?rev={c}\"\nresolved = \"{c}\"\nsha256 = \"{s}\"\n",
                c = GIT_COMMIT,
                s = GIT_SHA
            ),
        );
    }
    write(&root.join("fastc.toml"), &manifest);
    write(
        &root.join("src/main.fc"),
        "fn log_time(t: ref(CapTimeRead)) -> i32 { return 0; }\n\nfn main() -> i32 { return 0; }\n",
    );
    write(
        &tmp.path().join("vendor/net/fastc.toml"),
        "[package]\nname = \"netkit\"\nversion = \"0.2.0\"\ntype = \"library\"\n",
    );
    write(
        &tmp.path().join("vendor/net/src/lib.fc"),
        "pub fn ping(x: i32) -> i32 { return x; }\n\nfn helper(r: ref(CapRand)) -> i32 { return 0; }\n",
    );
    (tmp, root)
}

fn stdout(o: &Output) -> String {
    assert!(
        o.status.success(),
        "fastc failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// Replace what changes between releases (compiler version, runtime
/// header hash, and the SPDX namespace derived from them).
fn mask(json: &str) -> String {
    let runtime = hex(&fastc::db::sha256(fastc::runtime::HEADER.as_bytes()));
    let mut v: serde_json::Value = serde_json::from_str(json).unwrap();
    if v.get("documentNamespace").is_some() {
        v["documentNamespace"] = "<namespace>".into();
    }
    // CycloneDX's own `specVersion` ("1.5") can equal fastC's version, so
    // keep it out of the version masking below.
    let spec_version = v.get("specVersion").cloned();
    if spec_version.is_some() {
        v["specVersion"] = "<cyclonedx-spec-version>".into();
    }
    let s = serde_json::to_string_pretty(&v).unwrap();
    let s = s
        .replace(&runtime, "<runtime-sha256>")
        .replace(&format!("\"{}\"", fastc::VERSION), "\"<version>\"")
        .replace(&format!("fastc-{}\"", fastc::VERSION), "fastc-<version>\"");
    let s = match spec_version {
        Some(sv) => s.replace(
            "\"<cyclonedx-spec-version>\"",
            &serde_json::to_string(&sv).unwrap(),
        ),
        None => s,
    };
    s + "\n"
}

fn golden(name: &str, actual: &str) {
    let path = data(&format!("golden/{}", name));
    if std::env::var_os("FASTC_BLESS").is_some() {
        write(&path, actual);
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing {}; run with FASTC_BLESS=1", path.display()));
    assert_eq!(
        actual.replace("\r\n", "\n"),
        expected.replace("\r\n", "\n"),
        "{} differs; run with FASTC_BLESS=1 if the change is intended",
        name
    );
}

/// Validate `instance` against the schema with `$id` `root_id`, with
/// every vendored schema registered under its `$id`.
fn validate(instance: &str, root_id: &str) {
    let mut compiler = boon::Compiler::new();
    for f in [
        "bom-1.5.schema.json",
        "spdx.schema.json",
        "jsf-0.82.schema.json",
        "spdx-2.3.schema.json",
    ] {
        let text = std::fs::read_to_string(data(&format!("schemas/{}", f))).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let id = v["$id"].as_str().unwrap().to_string();
        compiler.add_resource(&id, v).unwrap();
    }
    let mut schemas = boon::Schemas::new();
    let idx = compiler.compile(root_id, &mut schemas).unwrap();
    let inst: serde_json::Value = serde_json::from_str(instance).unwrap();
    if let Err(e) = schemas.validate(&inst, idx) {
        panic!("{} validation failed:\n{:#}", root_id, e);
    }
}

#[test]
fn cyclonedx_sbom_matches_golden_and_validates() {
    let (_t, root) = project(true);
    let out = stdout(&fastc(&root, &["sbom"]));
    validate(&out, "http://cyclonedx.org/schema/bom-1.5.schema.json");
    golden("sbom.cyclonedx.json", &mask(&out));
    // Deterministic: the same inputs give the same bytes.
    assert_eq!(out, stdout(&fastc(&root, &["sbom"])));
}

#[test]
fn spdx_sbom_matches_golden_and_validates() {
    let (_t, root) = project(true);
    let out = stdout(&fastc(&root, &["sbom", "--format", "spdx"]));
    validate(&out, "http://spdx.org/rdf/terms/2.3");
    golden("sbom.spdx.json", &mask(&out));
}

#[test]
fn sbom_records_pins_and_can_require_them() {
    let (_t, root) = project(true);
    let out = stdout(&fastc(&root, &["sbom", "-o", "bom.json"]));
    assert!(out.is_empty());
    let bom = std::fs::read_to_string(root.join("bom.json")).unwrap();
    assert!(bom.contains(GIT_SHA) && bom.contains(GIT_COMMIT));
    // Path dependencies are hashed like fetched ones.
    let net = fastc::deps::hash_tree(&root.join("../vendor/net")).unwrap();
    assert!(bom.contains(&net));

    // Drop the lockfile: the git dependency is no longer pinned.
    std::fs::remove_file(root.join("fastc.lock")).unwrap();
    let o = fastc(&root, &["sbom"]);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("without a recorded sha256: jsonkit"));
    let o = fastc(&root, &["sbom", "--require-pinned"]);
    assert!(!o.status.success());
}

#[test]
fn sbom_records_the_specs_lock() {
    let (_t, root) = project(true);
    let lock = "# specs.lock\nversion = 1\n";
    write(&root.join("specs.lock"), lock);
    let want = hex(&fastc::db::sha256(lock.as_bytes()));
    let cdx = stdout(&fastc(&root, &["sbom"]));
    validate(&cdx, "http://cyclonedx.org/schema/bom-1.5.schema.json");
    assert!(cdx.contains("fastc:specs-lock-sha256") && cdx.contains(&want));
    let spdx = stdout(&fastc(&root, &["sbom", "--format", "spdx"]));
    validate(&spdx, "http://spdx.org/rdf/terms/2.3");
    assert!(spdx.contains(&want));
    // CRLF checkouts hash the same.
    write(&root.join("specs.lock"), &lock.replace('\n', "\r\n"));
    assert!(stdout(&fastc(&root, &["sbom"])).contains(&want));
}

#[test]
fn caps_report_is_per_package_and_matches_golden() {
    let (_t, root) = project(false);
    let out = stdout(&fastc(&root, &["caps"]));
    golden("caps.report.json", &out);
    let md = stdout(&fastc(&root, &["caps", "--output-format", "markdown"]));
    assert!(
        md.contains("- package app (root): CapTimeRead (1 fn)"),
        "{}",
        md
    );
    assert!(md.contains("- package netkit: CapRand (1 fn)"), "{}", md);
}

#[test]
fn baseline_check_fails_when_a_dependency_gains_cap_net_connect() {
    let (tmp, root) = project(false);
    let o = fastc(&root, &["caps", "-o", "caps.baseline.json"]);
    assert!(o.status.success());
    let o = fastc(&root, &["caps", "--baseline", "caps.baseline.json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    // The dependency's public function now takes a network capability.
    write(
        &tmp.path().join("vendor/net/src/lib.fc"),
        "pub fn ping(x: i32, c: ref(CapNetConnect)) -> i32 { return x; }\n\nfn helper(r: ref(CapRand)) -> i32 { return 0; }\n",
    );
    let o = fastc(&root, &["caps", "--baseline", "caps.baseline.json"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}", err);
    assert!(err.contains("package netkit: +CapNetConnect"), "{}", err);
    let o = fastc(&root, &["caps", "--fail-on-new-caps", "caps.baseline.json"]);
    assert_eq!(o.status.code(), Some(1));

    // Accepting the change: refresh the baseline.
    assert!(
        fastc(&root, &["caps", "-o", "caps.baseline.json"])
            .status
            .success()
    );
    assert!(
        fastc(&root, &["caps", "--baseline", "caps.baseline.json"])
            .status
            .success()
    );
}

#[test]
fn new_extern_and_per_function_grants_are_reported() {
    let (tmp, root) = project(false);
    assert!(fastc(&root, &["caps", "-o", "base.json"]).status.success());
    // Another function of the root package takes a capability the
    // package already used: only --per-function flags it.
    write(
        &root.join("src/main.fc"),
        "fn log_time(t: ref(CapTimeRead)) -> i32 { return 0; }\n\nfn stamp(t: ref(CapTimeRead)) -> i32 { return 0; }\n\nfn main() -> i32 { return 0; }\n",
    );
    assert!(
        fastc(&root, &["caps", "--baseline", "base.json"])
            .status
            .success()
    );
    let o = fastc(
        &root,
        &["caps", "--baseline", "base.json", "--per-function"],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("package app: fn stamp +CapTimeRead"));

    // A dependency declaring FFI functions is a new grant.
    write(
        &tmp.path().join("vendor/net/src/lib.fc"),
        "extern \"C\" { fn socket(a: i32, b: i32, c: i32) -> i32; }\n\npub fn ping(x: i32) -> i32 { return x; }\n\nfn helper(r: ref(CapRand)) -> i32 { return 0; }\n",
    );
    let o = fastc(&root, &["caps", "--baseline", "base.json"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("package netkit: +FFI"));
}

#[test]
fn caps_for_a_single_file() {
    let (_t, root) = project(false);
    let out = stdout(&fastc(&root, &["caps", "src/main.fc"]));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["packages"][0]["name"], "main");
    assert_eq!(v["packages"][0]["capabilities"]["CapTimeRead"], 1);
}
