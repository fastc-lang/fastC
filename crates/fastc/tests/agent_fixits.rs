//! Fix-its and hints that carry the rule for the first errors agents hit
//! most in the #281 transcripts: a call in `@assert`, a value passed where
//! a reference is expected, a function over the length limit, `fastc prove
//! --unresolved`, and `fastc verify` naming `fastc fix`.

use std::path::Path;
use std::process::{Command, Output};

fn fastc(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir).env("XDG_CACHE_HOME", dir.join("xdg"));
    cmd
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// miette wraps lines; compare without whitespace and gutters.
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '│')
        .collect()
}

const ASSERT_CALL: &str = "\
fn triple(x: i32) -> i32 {
    return x * 3;
}

fn main() -> i32 {
    @assert(triple(2) == 6);
    @assert((triple(1) + triple(2)) == 9);
    return 0;
}
";

#[test]
fn a_call_in_assert_is_hoisted_by_fastc_fix() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("a.fc");
    std::fs::write(&file, ASSERT_CALL).unwrap();
    let out = fastc(tmp.path()).args(["check", "a.fc"]).output().unwrap();
    assert!(!out.status.success());
    assert!(
        squash(&text(&out)).contains(&squash("`fastc fix FILE` does it for you")),
        "{}",
        text(&out)
    );
    let out = fastc(tmp.path()).args(["fix", "a.fc"]).output().unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let fixed = std::fs::read_to_string(&file).unwrap();
    assert!(
        fixed.contains("    let got = triple(2);\n    @assert(got == 6);"),
        "{fixed}"
    );
    assert!(
        fixed.contains(
            "    let got2 = triple(1);\n    let got3 = triple(2);\n    @assert((got2 + got3) == 9);"
        ),
        "{fixed}"
    );
    let out = fastc(tmp.path()).args(["check", "a.fc"]).output().unwrap();
    assert!(out.status.success(), "{}\n{fixed}", text(&out));
}

#[test]
fn a_value_where_a_reference_is_expected_names_addr() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("r.fc"),
        "struct P {\n    x: i32,\n}\n\nfn get(p: ref(P)) -> i32 {\n    return deref(p).x;\n}\n\n\
         fn bump(p: mref(P)) {\n    deref(p).x = 1;\n}\n\n\
         fn main() -> i32 {\n    let p: P = P { x: 0 };\n    bump(p);\n    return get(p);\n}\n",
    )
    .unwrap();
    let out = fastc(tmp.path()).args(["check", "r.fc"]).output().unwrap();
    assert!(!out.status.success());
    let t = squash(&text(&out));
    assert!(t.contains(&squash("`addrm(x)`")), "{}", text(&out));
}

#[test]
fn a_long_test_block_is_named_and_the_fix_is_concrete() {
    let tmp = tempfile::tempdir().unwrap();
    let mut body = String::new();
    for i in 0..62 {
        body.push_str(&format!("    let v{i}: i32 = {i};\n"));
    }
    std::fs::write(
        tmp.path().join("t.fc"),
        format!("test \"many lets\" {{\n{body}}}\n\nfn main() -> i32 {{\n    return 0;\n}}\n"),
    )
    .unwrap();
    let out = fastc(tmp.path()).args(["check", "t.fc"]).output().unwrap();
    let t = squash(&text(&out));
    assert!(
        t.contains(&squash("test \"many lets\" has 62 lines")),
        "{}",
        text(&out)
    );
    assert!(
        t.contains(&squash("split it into two `test` blocks")),
        "{}",
        text(&out)
    );
}

#[test]
fn prove_accepts_unresolved() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("u.fc"),
        "@requires(x > 0)\nfn f(x: i32) -> i32 {\n    return x;\n}\n\nfn main() -> i32 {\n    return f(1) - 1;\n}\n",
    )
    .unwrap();
    let out = fastc(tmp.path())
        .args(["prove", "u.fc", "--unresolved", "--output-format", "json"])
        .output()
        .unwrap();
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(&out)));
    for o in v["obligations"].as_array().unwrap() {
        assert_ne!(o["status"], "proven", "{o}");
    }
}

#[test]
fn verify_names_fastc_fix_when_fix_its_exist() {
    let tmp = tempfile::tempdir().unwrap();
    let out = fastc(tmp.path())
        .args(["new", "p", "--no-agent-files"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let dir = tmp.path().join("p");
    std::fs::write(dir.join("src/main.fc"), ASSERT_CALL).unwrap();
    let out = fastc(&dir).args(["verify"]).output().unwrap();
    assert!(!out.status.success());
    assert!(
        text(&out).contains("`fastc fix src/main.fc` applies them"),
        "{}",
        text(&out)
    );
}
