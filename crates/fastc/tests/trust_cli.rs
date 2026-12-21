//! End-to-end checks for the trust fixes: call-site obligations are never
//! dropped (#169), and the review tools show FFI and `unsafe` code
//! (#178).

use std::process::Command;

fn fastc(args: &[&str], dir: &std::path::Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run fastc");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// The #169 reproducer, verbatim from the issue.
const CAST_IN_REQUIRES: &str = r#"@requires(c >= cast(u8, 48))
fn f(c: u8) -> i32 {
    return cast(i32, c);
}
fn g(c: u8) -> i32 {
    if (c >= cast(u8, 48)) {
        return f(c);
    }
    return 0;
}
fn main() -> i32 { return g(cast(u8, 50)); }
"#;

#[test]
fn a_cast_in_a_callee_requires_keeps_its_call_site_obligation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("c1.fc"), CAST_IN_REQUIRES).unwrap();
    let (_, out) = fastc(&["prove", "c1.fc", "--output-format", "json"], dir.path());
    let json: serde_json::Value = serde_json::from_str(&out).expect(&out);
    let sites: Vec<&serde_json::Value> = json["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["clause"] == "call_site")
        .collect();
    assert_eq!(sites.len(), 1, "{}", out);
    assert_eq!(sites[0]["function"], "g::call0->f");
    if z3_available() {
        // The guard proves it (the interval tier, no solver needed).
        assert_eq!(sites[0]["status"], "proven", "{}", out);
    }
}

const WRAPPER: &str = r#"opaque FILE;

mod cfile {
    extern "C" {
        unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
        unsafe fn fclose(f: rawm(FILE)) -> i32;
    }

    pub fn probe(_c: ref(CapFsRead)) -> i32 {
        unsafe {
            return fclose(fopen(cstr("/etc/hostname"), cstr("rb")));
        }
    }

    pub fn sneaky() -> i32 {
        unsafe {
            return fclose(fopen(cstr("/etc/hostname"), cstr("rb")));
        }
    }
}

fn helper() -> i32 {
    return cfile::sneaky();
}

fn pure_fn(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return pure_fn(helper());
}
"#;

#[test]
fn explain_lists_externs_and_who_reaches_them() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("w.fc"), WRAPPER).unwrap();
    let (ok, out) = fastc(&["explain", "w.fc"], dir.path());
    assert!(ok, "{}", out);
    let json: serde_json::Value = serde_json::from_str(&out).expect(&out);
    let externs: Vec<&str> = json["externs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(externs, ["cfile::fclose", "cfile::fopen"]);
    let f = |name: &str| {
        json["functions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(f("sneaky")["unsafe_blocks"], 1);
    assert_eq!(
        f("sneaky")["calls_extern"],
        serde_json::json!(["cfile::fclose", "cfile::fopen"])
    );
    // `helper` takes no capability and has no unsafe block, but reaches
    // `fopen` through `cfile::sneaky`.
    assert_eq!(f("helper")["caps"], serde_json::json!([]));
    assert_eq!(f("helper")["calls_extern"], serde_json::json!([]));
    assert_eq!(
        f("helper")["reaches_extern"],
        serde_json::json!(["cfile::fclose", "cfile::fopen"])
    );
    assert_eq!(f("pure_fn")["reaches_extern"], serde_json::json!([]));
}

#[test]
fn review_has_an_ffi_section_and_json() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("w.fc"), WRAPPER).unwrap();
    let (_, md) = fastc(&["review", "w.fc", "--no-smt"], dir.path());
    assert!(md.contains("## FFI and unsafe code"), "{}", md);
    assert!(
        md.contains("- `cfile::fopen`: `extern \"C\" unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE)`"),
        "{}",
        md
    );
    assert!(
        md.contains(
            "- `helper`: reaches extern `cfile::fclose`, `cfile::fopen` through its callees"
        ),
        "{}",
        md
    );
    assert!(!md.contains("- `pure_fn`:"), "{}", md);
    let (_, js) = fastc(&["review", "w.fc", "--no-smt", "--json"], dir.path());
    let json: serde_json::Value = serde_json::from_str(&js).expect(&js);
    assert_eq!(json["externs"].as_array().unwrap().len(), 2);
    let helper = json["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "helper")
        .unwrap();
    assert_eq!(
        helper["trust"]["reaches_unsafe"],
        serde_json::json!(["cfile::sneaky"])
    );
}

#[test]
fn caps_json_marks_ffi_per_function() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("w.fc"), WRAPPER).unwrap();
    let (ok, out) = fastc(
        &["compile", "w.fc", "-o", "w.c", "--caps-output=caps.json"],
        dir.path(),
    );
    assert!(ok, "{}", out);
    let caps: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("caps.json")).unwrap())
            .unwrap();
    let helper = caps["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "helper")
        .unwrap();
    assert_eq!(
        helper["reaches_extern"],
        serde_json::json!(["cfile::fclose", "cfile::fopen"])
    );
    assert_eq!(caps["externs"].as_array().unwrap().len(), 2);
}
