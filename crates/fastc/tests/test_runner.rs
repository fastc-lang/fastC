//! `fastc test` (#190, RFC 0006): discovery, the pass/fail convention,
//! per-test process isolation, filters, JSON output, exit codes and
//! verification levels. Each test drives the real binary in a temporary
//! directory with a private cache.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn have_cc() -> bool {
    Command::new("cc")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn have_z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn fastc(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env_remove("FASTC_RUNTIME");
    cmd
}

fn write(path: &Path, body: &str) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    path.to_path_buf()
}

fn text(o: &Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(o)))
}

#[test]
fn diagnostic_tests_report_unproven_claims_and_still_trap() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        &root.join("trap.fc"),
        r#"
@panics(never)
fn increment(x: i32) -> i32 { return x + 1; }
test "ordinary" { discard(increment(1)); }
test "overflow" { discard(increment(2147483647)); }
"#,
    );
    let invoke = |args: &[&str]| {
        fastc(root)
            .args(["test", "trap.fc"])
            .args(args)
            .output()
            .unwrap()
    };
    let strict = invoke(&["--list"]);
    assert!(!strict.status.success(), "{}", text(&strict));
    assert!(
        text(&strict).contains("@panics(never)"),
        "{}",
        text(&strict)
    );
    let listed = invoke(&["--ignore-claims", "--list"]);
    assert!(listed.status.success(), "{}", text(&listed));
    assert!(
        text(&listed).contains("increment: @panics(never) not proven"),
        "{}",
        text(&listed)
    );
    let v3 = invoke(&["--ignore-claims", "--list", "--level", "V3"]);
    assert!(!v3.status.success(), "{}", text(&v3));
    if !have_cc() && !cfg!(windows) {
        return;
    }
    let cc = if cfg!(windows) { "clang-cl" } else { "cc" };
    if !Command::new(cc)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return;
    }
    let run = invoke(&[
        "--ignore-claims",
        "--compiler",
        cc,
        "--output-format",
        "json",
    ]);
    let result = json(&run);
    assert!(!run.status.success(), "{result}");
    assert_eq!(result["summary"]["passed"], 1, "{result}");
    assert_eq!(result["summary"]["failed"], 1, "{result}");
    assert_eq!(result["unproven_claims"][0]["function"], "increment");
    assert_eq!(result["unproven_claims"][0]["status"], "not_proven");
    assert!(!invoke(&["--list"]).status.success());
}

const MIXED: &str = r#"
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

@requires(d != 0)
fn div(n: i32, d: i32) -> i32 {
    return n / d;
}

test "adds two numbers" {
    let x: i32 = add(2, 2);
    @assert(x == 4);
}

@test
fn wrong_sum() -> void {
    let y: i32 = add(1, 1);
    @assert(y == 3);
}

test {
    fn divides_by_zero() -> void {
        let z: i32 = 0;
        let q: i32 = div(1, z);
        @assert(q == 0);
    }
}

test "overflow traps" {
    let big: i32 = 2147483647;
    let r: i32 = add(big, 1);
    @assert(r < 0);
}

fn main() -> i32 {
    return 0;
}
"#;

#[test]
fn a_trap_fails_one_test_and_the_rest_still_run() {
    if !have_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("t.fc"), MIXED);
    let out = fastc(dir.path())
        .args(["test", "t.fc", "--output-format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let r = json(&out);
    assert_eq!(r["status"], "failed");
    assert_eq!(r["summary"]["total"], 4);
    assert_eq!(r["summary"]["passed"], 1);
    assert_eq!(r["summary"]["failed"], 3);
    let tests = r["tests"].as_array().unwrap();
    let by_name = |n: &str| tests.iter().find(|t| t["name"] == n).unwrap().clone();
    assert_eq!(by_name("adds two numbers")["outcome"], "passed");
    assert_eq!(by_name("adds two numbers")["line"], 11);
    let wrong = by_name("wrong_sum");
    assert_eq!(wrong["outcome"], "failed");
    let msg = wrong["message"].as_str().unwrap();
    assert!(
        msg.starts_with("fastc: contract violated: PO-") && msg.contains("@assert(y == 3)"),
        "{msg}"
    );
    let msg = by_name("divides_by_zero")["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(msg.contains("@requires(d != 0) in div"), "{msg}");
    let msg = by_name("overflow traps")["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(msg.contains("runtime safety check failed"), "{msg}");
}

#[test]
fn filters_list_and_exit_codes() {
    if !have_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("t.fc"), MIXED);

    // Only the passing test: exit 0.
    let out = fastc(dir.path())
        .args(["test", "t.fc", "--filter", "adds"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("test adds two numbers ... ok"), "{s}");
    assert!(
        s.contains("test result: ok. 1 passed; 0 failed; 3 filtered out"),
        "{s}"
    );

    // --exact needs the whole name.
    let out = fastc(dir.path())
        .args(["test", "t.fc", "--filter", "adds", "--exact", "--list"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("0 test(s), 4 filtered out"));

    // Repeated filters are alternatives; --list builds nothing.
    let out = fastc(dir.path())
        .args([
            "test",
            "t.fc",
            "--filter",
            "overflow",
            "--filter",
            "wrong",
            "--list",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let r = json(&out);
    assert_eq!(r["status"], "listed");
    let names: Vec<&str> = r["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["wrong_sum", "overflow traps"]);
}

#[test]
fn a_program_without_tests_passes() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("t.fc"), "fn main() -> i32 { return 0; }\n");
    let out = fastc(dir.path()).args(["test", "t.fc"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("0 passed; 0 failed"));
}

#[test]
fn tests_that_cannot_run_are_rejected_with_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("t.fc"),
        r#"
@test
fn returns_bool() -> bool {
    return true;
}

@test
fn takes(x: i32) -> void {
}

@requires(1 > 0)
@test
fn has_precondition() -> void {
}

test "same" { }
test "same" { }

fn main() -> i32 {
    return 0;
}
"#,
    );
    let out = fastc(dir.path())
        .args(["test", "t.fc", "--output-format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    let r = json(&out);
    assert_eq!(r["status"], "error");
    let messages: Vec<String> = r["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap().to_string())
        .collect();
    let all = messages.join("\n");
    assert!(
        all.contains("returns `bool`; a test returns `void`"),
        "{all}"
    );
    assert!(all.contains("test `takes` takes parameters"), "{all}");
    assert!(all.contains("has a `@requires`"), "{all}");
    assert!(all.contains("two tests are named \"same\""), "{all}");

    // `fastc check` keeps accepting them (1.x compatibility); only the
    // runner, which must call them, rejects them.
    let out = fastc(dir.path()).args(["check", "t.fc"]).output().unwrap();
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
fn a_broken_test_body_fails_check() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("t.fc"),
        "test \"broken\" {\n    nonsense(1);\n}\nfn main() -> i32 { return 0; }\n",
    );
    let out = fastc(dir.path()).args(["check", "t.fc"]).output().unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    let out = fastc(dir.path()).args(["test", "t.fc"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[test]
fn a_hanging_test_times_out() {
    if !have_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("t.fc"),
        r#"
test "spins" {
    let s: i32 = 0;
    for (let i: i32 = 0; i < 2000000000; i = i + 1) {
        for (let j: i32 = 0; j < 2000000000; j = j + 1) {
            s = (s + 1) % 7;
        }
    }
    @assert(s >= 0);
}

test "quick" {
    @assert(1 == 1);
}

fn main() -> i32 {
    return 0;
}
"#,
    );
    let out = fastc(dir.path())
        .args([
            "test",
            "t.fc",
            "--timeout-ms",
            "300",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let r = json(&out);
    assert_eq!(r["summary"]["timed_out"], 1);
    assert_eq!(r["summary"]["passed"], 1);
    assert_eq!(r["tests"][0]["outcome"], "timed_out");
}

#[test]
fn level_v0_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("t.fc"), MIXED);
    let out = fastc(dir.path())
        .args(["test", "t.fc", "--level", "V0"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stderr).contains("V1 or above"));
}

/// At V3 the program is held to V3 as `fastc build --level V3` holds it,
/// but a test's own checks stay at V2: running the test is what checks
/// them. `@verify(V3)` on a test raises it.
#[test]
fn v3_gates_the_program_not_the_tests() {
    if !have_cc() || !have_z3() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let program = r#"
@requires(x < 1000)
@ensures(result > x)
fn inc(x: i32) -> i32 {
    return x + 1;
}

test "inc runs" {
    let a: i32 = inc(41);
    @assert(a == 42);
}

fn main() -> i32 {
    return 0;
}
"#;
    write(&dir.path().join("ok.fc"), program);
    let out = fastc(dir.path())
        .args(["test", "ok.fc", "--level", "V3"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));

    let raised = program.replace(
        "test \"inc runs\" {\n    let a: i32 = inc(41);\n    @assert(a == 42);\n}",
        "@verify(V3)\n@test\nfn inc_runs() -> void {\n    let a: i32 = inc(41);\n    @assert(a == 42);\n}",
    );
    assert_ne!(raised, program);
    write(&dir.path().join("raised.fc"), &raised);
    let out = fastc(dir.path())
        .args(["test", "raised.fc", "--level", "V2"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not proven at V3"));

    // The program itself is still gated.
    let weak = program.replace("@ensures(result > x)", "@ensures(result > x + 1)");
    write(&dir.path().join("weak.fc"), &weak);
    let out = fastc(dir.path())
        .args(["test", "weak.fc", "--level", "V3"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[test]
fn project_tests_include_modules_and_may_mint_capabilities() {
    if !have_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        &root.join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\ntype = \"binary\"\n",
    );
    write(
        &root.join("src/geo.fc"),
        r#"
@ensures(result >= 0)
pub fn area(w: i32, h: i32) -> i32 {
    if ((w < 0) || (h < 0)) {
        return 0;
    }
    if ((w > 1000) || (h > 1000)) {
        return 0;
    }
    return w * h;
}

test {
    fn unit_square() -> void {
        let a: i32 = area(1, 1);
        @assert(a == 1);
    }
}
"#,
    );
    write(
        &root.join("src/main.fc"),
        r#"
use io::println;

mod geo;

fn main() -> i32 {
    return 0;
}

test "prints" {
    let caps: Caps = caps::init();
    discard(caps);
    println(cstr("hello from a test"));
}
"#,
    );
    let out = fastc(root)
        .args(["test", "--output-format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let r = json(&out);
    let names: Vec<&str> = r["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["geo::unit_square", "prints"]);
    assert_eq!(r["tests"][1]["stdout"], "hello from a test\n");
    assert!(root.join("build/test/main_test.c").exists());

    // A project directory works as the input too.
    let out = fastc(root.parent().unwrap())
        .args(["test", root.to_str().unwrap(), "--list"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));

    // `caps::init` stays forbidden outside `main` and tests.
    write(
        &root.join("src/geo.fc"),
        "pub fn leak() -> Caps {\n    return caps::init();\n}\n",
    );
    let out = fastc(root).args(["test"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[test]
fn the_build_still_leaves_tests_out() {
    let src = "test \"t\" {\n    @assert(1 == 1);\n}\n@test\nfn u() -> void {\n}\nfn main() -> i32 {\n    return 0;\n}\n";
    let c = fastc::compile(src, "t.fc").unwrap();
    assert!(!c.contains("__fc_test_0"), "{c}");
    assert!(!c.contains(" u("), "{c}");
    let prog = fastc::compile_tests(
        src,
        "t.fc",
        Vec::new(),
        &fastc::discharge::DischargeConfig::default(),
        &fastc::verify::VerifyPolicy::default(),
    )
    .unwrap();
    let names: Vec<&str> = prog.tests.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["t", "u"]);
    assert!(
        prog.c_code.contains("__fc_test_0(); return 0;"),
        "{}",
        prog.c_code
    );
    assert!(!prog.c_code.contains("fc_user_main"));
}

#[test]
fn mcp_test_tool_runs_tests() {
    if !have_cc() {
        return;
    }
    use serde_json::json;
    use std::io::Write;
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("t.fc"), MIXED);
    let mut child = fastc(dir.path())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        let call = |id: i64, args: serde_json::Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"test","arguments":args}});
        for l in [
            call(1, json!({"path": "t.fc", "filter": ["adds"]})),
            call(2, json!({"path": "t.fc"})),
            call(3, json!({"path": "t.fc", "list": true})),
        ] {
            writeln!(stdin, "{l}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    let resps: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(resps.len(), 3);
    let body = |r: &serde_json::Value| -> serde_json::Value {
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    assert_eq!(resps[0]["result"]["isError"], false, "{}", resps[0]);
    assert_eq!(body(&resps[0])["status"], "passed");
    assert_eq!(resps[1]["result"]["isError"], true, "{}", resps[1]);
    assert_eq!(body(&resps[1])["summary"]["failed"], 3);
    assert_eq!(body(&resps[2])["status"], "listed");
}

/// Each `@example` with values (#180) is also a test, named
/// `example: <the example>`.
#[test]
fn examples_run_as_tests() {
    if !have_cc() || !have_z3() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("t.fc"),
        r#"
@requires(x < 1000)
@ensures(result == (x + 1))
@example(inc(1) == 2)
@example(inc(41) == 42)
fn inc(x: i32) -> i32 {
    if (x > 10) {
        return x;
    }
    return x + 1;
}

fn main() -> i32 {
    return 0;
}
"#,
    );
    let out = fastc(dir.path())
        .args(["test", "t.fc", "--output-format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let r = json(&out);
    let tests = r["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 2, "{r}");
    assert_eq!(tests[0]["name"], "example: inc(1) == 2");
    assert_eq!(tests[0]["outcome"], "passed");
    assert_eq!(tests[0]["function"], "inc");
    assert_eq!(tests[0]["line"], 4);
    assert_eq!(tests[1]["name"], "example: inc(41) == 42");
    assert_eq!(tests[1]["outcome"], "failed");
    let msg = tests[1]["message"].as_str().unwrap();
    assert!(msg.contains("@ensures(result == (x + 1)) in inc"), "{msg}");

    let out = fastc(dir.path())
        .args(["test", "t.fc", "--filter", "inc(1)"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
}

#[test]
fn exhaustive_is_opt_in_and_runs_the_cartesian_product() {
    if !have_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("t.fc"),
        r#"
use io::println;
test "ordinary" { @assert(true); }
test "pairs"(x in -1..2, y in 2..4) {
    if (x == 0) { return; }
    if (y == 2) { println(cstr("two")); }
    if (y == 3) { println(cstr("three")); }
}
test "last"(x in -1..2, y in 2..4) {
    @assert((x != 1) || (y != 3));
}
fn main() -> i32 { return 0; }
"#,
    );
    let run = |extra: &[&str]| {
        fastc(dir.path())
            .args(["test", "t.fc", "--level", "V1", "--output-format", "json"])
            .args(extra)
            .output()
            .unwrap()
    };
    let ordinary = run(&[]);
    assert!(ordinary.status.success(), "{}", text(&ordinary));
    assert_eq!(json(&ordinary)["summary"]["selected"], 1);
    let all = run(&["--exhaustive"]);
    assert_eq!(all.status.code(), Some(1), "{}", text(&all));
    let v = json(&all);
    assert_eq!(v["summary"]["selected"], 3);
    assert_eq!(v["tests"][1]["combinations"], 6);
    assert_eq!(v["tests"][1]["stdout"], "two\nthree\ntwo\nthree\n");
    assert_eq!(v["tests"][2]["outcome"], "failed");
}

#[test]
fn invalid_exhaustive_domains_are_rejected_before_running() {
    let dir = tempfile::tempdir().unwrap();
    for (ranges, why) in [
        ("x in 0..256, y in 0..257", "65536"),
        ("x in 4..4", "empty test domain"),
        ("x in 0..2, x in 1..3", "duplicate"),
        ("x in 0..2147483648", "outside i32"),
    ] {
        write(
            &dir.path().join("t.fc"),
            &format!("test \"bad\"({ranges}) {{}}\nfn main() -> i32 {{ return 0; }}\n"),
        );
        let out = fastc(dir.path())
            .args(["test", "t.fc", "--list", "--exhaustive"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{}", text(&out));
        assert!(text(&out).contains(why), "{}", text(&out));
    }
}
