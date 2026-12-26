//! C-phase fixit-backfill regression tests.
//!
//! Each test exercises `fastc fix` against a source that has a
//! specific deliberately-broken pattern. The fix should land, the
//! rewritten source should compile.

use std::path::PathBuf;
use std::process::Command;

fn fastc_release() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fastc"))
}

/// A source file in its own temporary directory, removed with it when
/// dropped (#140).
struct TmpFile {
    dir: tempfile::TempDir,
    path: PathBuf,
}

impl std::ops::Deref for TmpFile {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.path
    }
}

impl AsRef<std::path::Path> for TmpFile {
    fn as_ref(&self) -> &std::path::Path {
        &self.path
    }
}

impl AsRef<std::ffi::OsStr> for TmpFile {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.path.as_os_str()
    }
}

fn write_tmp(name: &str, body: &str) -> TmpFile {
    let dir = tempfile::Builder::new()
        .prefix("fastc_fix_tests_")
        .tempdir()
        .expect("mkdir");
    let path = dir.path().join(name);
    std::fs::write(&path, body).expect("write");
    TmpFile { dir, path }
}

#[test]
fn typed_unwrap_migration_preserves_calls_comments_and_branches() {
    let source = r#"enum E { Bad, }
fn get(x: i32) -> res(i32, E) { return ok(x); }
fn read(o: opt(i32)) -> i32 {
    // unwrap_checked(o) stays here
    if let x = unwrap_checked(o) {
        if let y = unwrap_checked(get((x + 1))) { return y; } else { return 2; }
    } else { return 3; }
    return 4;
}
fn main() -> i32 { return read(some(2)); }
"#
    .replace('\n', "\r\n");
    let file = write_tmp("legacy.fc", &source);
    let run = |preview| {
        let mut cmd = Command::new(fastc_release());
        cmd.args(["fix", "--unwrap-checked"]).arg(&file.path);
        if preview {
            cmd.arg("--dry-run");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let preview = run(true);
    assert!(preview.contains("some(x) = o") && preview.contains("ok(y) = get((x + 1))"));
    assert_eq!(std::fs::read_to_string(&file.path).unwrap(), source);
    let expected = source
        .replace("let x = unwrap_checked(o)", "let some(x) = o")
        .replace(
            "let y = unwrap_checked(get((x + 1)))",
            "let ok(y) = get((x + 1))",
        );
    for _ in 0..2 {
        run(false);
        assert_eq!(std::fs::read_to_string(&file.path).unwrap(), expected);
    }
    assert_eq!(
        fastc::compile(&source, "legacy.fc").unwrap(),
        fastc::compile(&expected, "legacy.fc").unwrap()
    );
}

#[test]
fn unwrap_json_edits_preserve_struct_grouping_and_test_bodies() {
    let source = "// λ\nstruct Boxed { value: opt(i32), }\ntest { fn probe() { if let x = unwrap_checked(Boxed { value: some(3) }.value) { discard(x); } } }\n";
    let file = write_tmp("group.fc", source);
    let run = |preview| {
        let mut cmd = Command::new(fastc_release());
        cmd.args(["fix", "--unwrap-checked", "--output-format", "json"])
            .arg(&file.path);
        if preview {
            cmd.arg("--dry-run");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let report = run(true);
    assert_eq!(report["rule_id"], "M_UNWRAP_CHECKED");
    assert_eq!(report["written"], false);
    let mut replay = source.to_string();
    for edit in report["edits"].as_array().unwrap().iter().rev() {
        replay.replace_range(
            edit["start"].as_u64().unwrap() as usize..edit["end"].as_u64().unwrap() as usize,
            edit["replacement"].as_str().unwrap(),
        );
    }
    assert!(replay.contains("if let some(x) = (Boxed { value: some(3) }.value)"));
    assert_eq!(run(false)["written"], true);
    assert_eq!(std::fs::read_to_string(&file.path).unwrap(), replay);
    assert_eq!(run(false)["edits"], serde_json::json!([]));
}

#[test]
fn unwrap_migration_is_typed_and_file_local() {
    let input = "mod helper;\nfn f() { if let /* a */ x = unwrap_checked(/* b */ helper::read()) { discard(x); } }\n";
    let file = write_tmp("entry.fc", input);
    let helper = file.dir.path().join("helper.fc");
    let other = "pub fn read() -> opt(i32) { return some(1); }\nfn g() { if let y = unwrap_checked(read()) { discard(y); } }\n";
    std::fs::write(&helper, other).unwrap();
    let fix = || {
        Command::new(fastc_release())
            .args(["fix", "--unwrap-checked"])
            .arg(&file.path)
            .output()
            .unwrap()
    };
    let out = fix();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(&helper).unwrap(), other);
    assert_eq!(
        std::fs::read_to_string(&file.path).unwrap(),
        input.replace(
            "x = unwrap_checked(/* b */ helper::read())",
            "some(x) = /* b */ helper::read()"
        )
    );
    for invalid in [
        "fn f() { if let x = unwrap_checked(missing()) {} }",
        "fn f() { if let x = unwrap_checked(3) {} }",
    ] {
        std::fs::write(&file.path, invalid).unwrap();
        assert!(!fix().status.success());
        assert_eq!(std::fs::read_to_string(&file.path).unwrap(), invalid);
    }
}

#[test]
fn missing_semicolon_fixit_dry_run_shows_label() {
    let fastc = fastc_release();
    if !fastc.exists() {
        eprintln!("skipping: release fastc binary missing — `cargo build --release -p fastc`");
        return;
    }
    let src = "fn add(a: i32, b: i32) -> i32 {\n    return (a + b)\n}\n\nfn main() -> i32 {\n    return add(1, 2);\n}\n";
    let p = write_tmp("missing_semi_dry.fc", src);

    let out = Command::new(&fastc)
        .arg("fix")
        .arg(&p)
        .arg("--dry-run")
        .output()
        .expect("spawn");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "fastc fix --dry-run failed:\n{}\n{}",
        stdout,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("structured fixits applied"),
        "expected structured-fixit label, got:\n{}",
        stdout
    );
    assert!(
        stdout.contains("insert missing ';'"),
        "expected missing-';' label, got:\n{}",
        stdout
    );

    // Source on disk must be unchanged (--dry-run).
    let after = std::fs::read_to_string(&p).expect("read");
    assert_eq!(after, src, "source changed under --dry-run");
}

#[test]
fn missing_semicolon_fixit_applies_and_source_compiles() {
    let fastc = fastc_release();
    if !fastc.exists() {
        return;
    }
    let src = "fn add(a: i32, b: i32) -> i32 {\n    return (a + b)\n}\n\nfn main() -> i32 {\n    return add(1, 2);\n}\n";
    let p = write_tmp("missing_semi_apply.fc", src);

    let out = Command::new(&fastc)
        .arg("fix")
        .arg(&p)
        .output()
        .expect("spawn");
    assert!(
        out.status.success(),
        "fastc fix failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // Source on disk should now contain the inserted semicolon.
    let after = std::fs::read_to_string(&p).expect("read");
    assert!(
        after.contains("return (a + b);"),
        "missing ';' was not inserted; source after fix:\n{}",
        after
    );

    // And the fixed source should now compile cleanly.
    let c_path = p.dir.path().join("missing_semi_apply.c");
    let compile = Command::new(&fastc)
        .arg("compile")
        .arg(&p)
        .arg("-o")
        .arg(&c_path)
        .output()
        .expect("spawn compile");
    assert!(
        compile.status.success(),
        "post-fix source still doesn't compile:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
}

#[test]
fn formatting_only_source_falls_through_to_fmt() {
    let fastc = fastc_release();
    if !fastc.exists() {
        return;
    }
    // No structural error — just bad formatting.
    let src = "fn  main()->i32{return 0;}";
    let p = write_tmp("fmt_only.fc", src);

    let out = Command::new(&fastc)
        .arg("fix")
        .arg(&p)
        .output()
        .expect("spawn");
    assert!(
        out.status.success(),
        "fastc fix failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let after = std::fs::read_to_string(&p).expect("read");
    assert!(
        after.contains("fn main()") && after.contains("-> i32"),
        "fmt didn't normalize the source:\n{}",
        after
    );
}

#[test]
fn contracts_inside_a_body_move_above_the_fn_line_in_order() {
    // #96: `fastc fix` moves every misplaced clause above its `fn` line,
    // in its original order, and the result compiles with the contracts.
    let fastc = fastc_release();
    let src = "fn f(x: i32) -> i32 {\n    @requires(x > 0)\n    @ensures(result > x);\n    return (x + 1);\n}\n\n\
               mod m {\n    pub fn g(y: i32) -> i32 {\n        let z: i32 = (y * 2); @requires(y < 100)\n        return z;\n    }\n}\n\n\
               fn main() -> i32 {\n    return (f(1) + m::g(2));\n}\n";
    let p = write_tmp("contract_in_body.fc", src);
    let out = Command::new(&fastc).arg("fix").arg(&p).output().unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let after = std::fs::read_to_string(&p).unwrap();
    assert!(
        after.starts_with(
            "@requires(x > 0)\n@ensures(result > x)\nfn f(x: i32) -> i32 {\n    return (x + 1);\n}"
        ),
        "{after}"
    );
    assert!(
        after.contains("    @requires(y < 100)\n    pub fn g(y: i32) -> i32 {\n        let z: i32 = (y * 2);\n        return z;"),
        "{after}"
    );
    let c_path = p.dir.path().join("out.c");
    let compile = Command::new(&fastc)
        .arg("compile")
        .arg(&p)
        .arg("-o")
        .arg(&c_path)
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let c = std::fs::read_to_string(&c_path).unwrap();
    assert!(
        c.contains("x > 0") && c.contains("y < 100"),
        "contracts kept:\n{c}"
    );
}

#[test]
fn mixed_chains_check_and_format_in_one_run() {
    let file = write_tmp(
        "chains.fc",
        "fn f(a:i32,b:i32,c:i32)->i32{if a > 0 && a < 5 {return a + b * c;} return a + b + c * a;}\nfn main()->i32{return f(1,2,3);}",
    );
    let mut previous = None;
    for command in ["fix", "check", "fix"] {
        let out = Command::new(fastc_release())
            .arg(command)
            .arg(&file)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("(a > 0) && (a < 5)")
                && text.contains("a + (b * c)")
                && text.contains("a + b + (c * a)"),
            "{text}"
        );
        assert_eq!(fastc::fmt::format(&text, "chains.fc").unwrap(), text);
        if let Some(before) = previous.replace(text.clone()) {
            assert_eq!(before, text);
        }
    }
}
