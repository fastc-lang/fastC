//! The first-run experience: what a new user (or a coding agent) hits
//! in the first ten minutes. Each test drives the real `fastc` binary
//! in a throwaway directory with an isolated cache.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn have_cc() -> bool {
    Command::new("cc")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// A `fastc` command with a private cache and no runtime override, so
/// tests see what a fresh install sees.
fn fastc(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env_remove("FASTC_RUNTIME");
    cmd
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn write(path: &Path, body: &str) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    path.to_path_buf()
}

// --- runtime header -------------------------------------------------

#[test]
fn compile_writes_runtime_header_next_to_output() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("hello.fc"),
        "fn main() -> i32 { return 0; }\n",
    );
    std::fs::create_dir_all(dir.path().join("out")).unwrap();
    let out = fastc(dir.path())
        .args(["compile", "hello.fc", "-o", "out/hello.c"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let header = dir.path().join("out/fastc_runtime.h");
    assert_eq!(
        std::fs::read_to_string(&header).unwrap(),
        fastc::runtime::HEADER
    );

    if have_cc() {
        // The README quick start, verbatim: no -I flag needed.
        let cc = Command::new("cc")
            .current_dir(dir.path())
            .args(["out/hello.c", "-o", "out/hello"])
            .output()
            .unwrap();
        assert!(cc.status.success(), "{}", stderr(&cc));
    }
}

#[test]
fn compile_header_can_be_skipped_and_dev_null_works() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("a.fc"), "fn main() -> i32 { return 0; }\n");
    let out = fastc(dir.path())
        .args(["compile", "a.fc", "-o", "a.c", "--no-runtime-header"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!dir.path().join("fastc_runtime.h").exists());

    // Used in AGENTS.md: must not try to write /dev/fastc_runtime.h.
    let out = fastc(dir.path())
        .args(["compile", "a.fc", "-o", "/dev/null", "--caps-output=-"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
}

// --- fastc new / run --------------------------------------------------

#[test]
fn new_then_run_prints_hello_and_propagates_exit_code() {
    if !have_cc() {
        eprintln!("skipping: no cc");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = fastc(dir.path()).args(["new", "demo"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("fastc run"),
        "next steps should point at `fastc run`: {}",
        stderr(&out)
    );
    let proj = dir.path().join("demo");
    // Issue #128: proof caches are ignored wherever they end up.
    let gitignore = std::fs::read_to_string(proj.join(".gitignore")).unwrap();
    assert!(gitignore.lines().any(|l| l == ".fastc/"), "{gitignore}");

    let out = fastc(&proj).arg("run").output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Hello from demo!"),
        "{}",
        stdout(&out)
    );
    assert!(proj.join("build/fastc_runtime.h").exists());

    write(
        &proj.join("src/main.fc"),
        "fn main() -> i32 { return 3; }\n",
    );
    let out = fastc(&proj).arg("run").output().unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
}

#[test]
fn failed_contract_names_the_obligation_at_runtime() {
    if !have_cc() {
        eprintln!("skipping: no cc");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = fastc(dir.path()).args(["new", "bank"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let proj = dir.path().join("bank");
    write(
        &proj.join("src/main.fc"),
        r#"
@requires(amount <= 100)
fn spend(amount: i32) -> i32 {
    return amount;
}

fn main() -> i32 {
    return spend(500);
}
"#,
    );
    let out = fastc(&proj).arg("run").output().unwrap();
    let err = stderr(&out);
    // The message carries the same stable obligation ID that
    // `fastc obligations` / `fastc prove` report for the clause.
    let listed = fastc(&proj)
        .args(["obligations", "--no-smt", "--output-format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_str(&stdout(&listed)).unwrap();
    let id = report["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clause"] == "requires" && o["function"] == "spend")
        .and_then(|o| o["id"].as_str())
        .unwrap_or_else(|| panic!("no requires obligation for spend: {}", report))
        .to_string();
    assert!(id.starts_with("PO-"), "{}", id);
    assert!(
        err.contains(&format!(
            "fastc: contract violated: {}: @requires(amount <= 100) in spend",
            id
        )),
        "{}",
        err
    );
    assert_ne!(out.status.code(), Some(0));
    #[cfg(unix)]
    assert_eq!(out.status.code(), Some(134), "128 + SIGABRT");
}

#[test]
fn build_shows_full_diagnostics_not_a_one_liner() {
    let dir = tempfile::tempdir().unwrap();
    fastc(dir.path()).args(["new", "p"]).output().unwrap();
    let proj = dir.path().join("p");
    write(
        &proj.join("src/main.fc"),
        "fn main() -> i32 {\n    let y: i64 = 5;\n    return y;\n}\n",
    );
    let out = fastc(&proj).arg("build").output().unwrap();
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(
        err.contains("type mismatch: expected `i32`, got `i64`"),
        "{}",
        err
    );
    assert!(err.contains("main.fc:3:5"), "file and position: {}", err);
    assert!(err.contains("cast(i32, <expr>)"), "hint: {}", err);
}

#[test]
fn parse_error_in_a_module_points_at_the_module_file() {
    let dir = tempfile::tempdir().unwrap();
    fastc(dir.path()).args(["new", "m"]).output().unwrap();
    let proj = dir.path().join("m");
    write(
        &proj.join("src/main.fc"),
        "mod util;\nfn main() -> i32 { return util::f(); }\n",
    );
    write(
        &proj.join("src/util.fc"),
        "pub fn f() -> i32 {\n    return 1 * 2 + 3;\n}\n",
    );
    let out = fastc(&proj)
        .args(["check", "src/main.fc"])
        .output()
        .unwrap();
    let err = stderr(&out);
    assert!(err.contains("util.fc:2:"), "{}", err);
    assert!(
        err.contains("return 1 * 2 + 3"),
        "snippet from util.fc: {}",
        err
    );
}

#[test]
fn context_on_a_project_root_includes_modules() {
    let dir = tempfile::tempdir().unwrap();
    fastc(dir.path()).args(["new", "c"]).output().unwrap();
    let proj = dir.path().join("c");
    write(
        &proj.join("src/main.fc"),
        "mod util;\nfn main() -> i32 { return util::f(); }\n",
    );
    write(
        &proj.join("src/util.fc"),
        "@ensures(result > 0)\npub fn f() -> i32 {\n    return 1;\n}\n",
    );
    let out = fastc(&proj).args(["context", "."]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let md = stdout(&out);
    assert!(md.contains("## Module `util`"), "{}", md);
    assert!(md.contains("@ensures(result > 0)"), "{}", md);
}

// --- diagnostics ------------------------------------------------------

fn check_file(body: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("t.fc"), body);
    let out = fastc(dir.path()).args(["check", "t.fc"]).output().unwrap();
    (out.status.success(), stderr(&out))
}

#[test]
fn check_runs_the_capability_rules() {
    let (ok, err) = check_file(
        "fn sneaky() -> CapFsRead { return CapFsRead {}; }\nfn main() -> i32 { return 0; }\n",
    );
    assert!(!ok, "fabricating a capability must fail `fastc check`");
    assert!(err.contains("capability fabrication"), "{}", err);

    let (ok, err) = check_file(
        "use caps::init;\nfn helper() -> i32 { let c: Caps = init(); return 0; }\nfn main() -> i32 { return helper(); }\n",
    );
    assert!(!ok);
    assert!(err.contains("main`-only"), "{}", err);
}

#[test]
fn missing_capability_argument_explains_how_to_get_one() {
    let (ok, err) = check_file(
        "use fs::exists;\nfn present() -> i32 {\n    return exists(cstr(\"x\"));\n}\nfn main() -> i32 { return present(); }\n",
    );
    assert!(!ok);
    assert!(
        err.contains("'exists' takes 2 arguments but 1 was given"),
        "{}",
        err
    );
    assert!(err.contains("ref(CapFsRead)"), "{}", err);
    assert!(err.contains("caps::init()"), "{}", err);
    // No cascade of positional type mismatches after an arity error.
    assert!(!err.contains("type mismatch"), "{}", err);
}

#[test]
fn common_first_program_mistakes_get_hints() {
    let cases: &[(&str, &str)] = &[
        (
            "fn main() -> i32 {\n    println(cstr(\"hi\"));\n    return 0;\n}\n",
            "use io::println;",
        ),
        (
            "use io::println;\nfn main() -> i32 {\n    println(\"hi\");\n    return 0;\n}\n",
            "cstr(\"hi\")",
        ),
        (
            "fn main() -> i32 {\n    let i = 0;\n    let n: usize = 3;\n    if i < n {\n        return 1;\n    }\n    return 0;\n}\n",
            "`let i: usize = ...;`",
        ),
        (
            "fn main() -> i32 {\n    let mut x: i32 = 5;\n    return x;\n}\n",
            "no `mut`",
        ),
        (
            "fn main() -> i32 {\n    let x: i32 = 1 * 2 + 3;\n    return x;\n}\n",
            "(1 * 2) + ...",
        ),
        ("int main() {\n    return 0;\n}\n", "fn name("),
        (
            "fn main() -> i32 {\n    let x: i32 = 5;\n    let y: i64 = x;\n    return 0;\n}\n",
            "cast(i64, <expr>)",
        ),
    ];
    for (src, needle) in cases {
        let (ok, err) = check_file(src);
        assert!(!ok, "should fail:\n{}", src);
        assert!(err.contains(needle), "expected {:?} in:\n{}", needle, err);
        assert!(
            !err.contains("Primitive("),
            "types must be written as fastC types:\n{}",
            err
        );
        assert!(!err.contains("help: \n"), "no empty help lines:\n{}", err);
    }
}

#[test]
fn json_diagnostics_have_line_and_column() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("t.fc"),
        "fn main() -> i32 {\n    let x: i32 = 5;\n    let y: i64 = x;\n    return 0;\n}\n",
    );
    let out = fastc(dir.path())
        .args(["check", "t.fc", "--output-format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let d = &v["diagnostics"][0];
    assert_eq!(d["span"]["line"], 3);
    assert_eq!(d["span"]["column"], 5);
    assert_eq!(d["message"], "type mismatch: expected `i64`, got `i32`");
    assert!(d["hint"].as_str().unwrap().contains("cast(i64"));
}

#[test]
fn chained_operator_fix_keeps_c_meaning() {
    let dir = tempfile::tempdir().unwrap();
    // `a * b + c` groups as `(a * b) + c`, so `fastc fix` may insert it.
    let f = write(
        &dir.path().join("ok.fc"),
        "fn f(a: i32, b: i32, c: i32) -> i32 {\n    return a * b + c;\n}\nfn main() -> i32 { return f(1, 2, 3); }\n",
    );
    let out = fastc(dir.path()).args(["fix", "ok.fc"]).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(std::fs::read_to_string(&f).unwrap().contains("(a * b) + c"));

    // `a + b * c` means `a + (b * c)` in C.
    let g = write(
        &dir.path().join("no.fc"),
        "fn f(a: i32, b: i32, c: i32) -> i32 {\n    return a + b * c;\n}\nfn main() -> i32 { return f(1, 2, 3); }\n",
    );
    fastc(dir.path()).args(["fix", "no.fc"]).output().unwrap();
    assert!(std::fs::read_to_string(&g).unwrap().contains("a + (b * c)"));
}

// --- MCP ----------------------------------------------------------------

#[test]
fn prelude_dependency_rejected_before_fetch_or_build() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("fastc.toml");
    let package = "[package]\nname = \"app\"\n";
    write(&manifest, package);
    let add = fastc(dir.path())
        .args([
            "add",
            "https://example.invalid/lib",
            "--path",
            "packages/json",
            "--name",
            "json",
            "--yes",
        ])
        .output()
        .unwrap();
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), package);
    write(
        &manifest,
        &format!("{package}[dependencies]\njson = {{ path = \"missing\" }}\n"),
    );
    let build = fastc(dir.path()).arg("build").output().unwrap();
    for out in [add, build] {
        let err = stderr(&out);
        assert!(!out.status.success());
        assert_eq!(err.matches("prelude module 'json'").count(), 1, "{err}");
        assert!(
            err.contains("my_json") && !err.contains("redefinition"),
            "{err}"
        );
    }
}

#[test]
fn standalone_check_loads_sibling_modules() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("main.fc"),
        "mod helpers; fn main() -> i32 { return helpers::f(); }",
    );
    let check = || {
        fastc(dir.path())
            .args(["check", "main.fc"])
            .output()
            .unwrap()
    };
    let missing = check();
    assert!(!missing.status.success());
    let message = stderr(&missing);
    assert!(
        message.contains("helpers.fc") && message.contains("mod.fc"),
        "{message}"
    );
    write(
        &dir.path().join("helpers.fc"),
        "pub fn f() -> i32 { return 1; }",
    );
    let found = check();
    assert!(found.status.success(), "{}", stderr(&found));
}

fn mcp_session(dir: &Path, lines: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut child = fastc(dir)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            writeln!(stdin, "{}", l).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("every line is JSON"))
        .collect()
}

#[test]
fn mcp_handshake_negotiates_version_and_ignores_notifications() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let resps = mcp_session(
        dir.path(),
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
            json!({"jsonrpc":"2.0","id":3,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/list"}),
        ],
    );
    // Four requests, one notification: exactly four responses.
    assert_eq!(resps.len(), 4, "{:#?}", resps);
    assert_eq!(resps[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(resps[0]["result"]["serverInfo"]["version"], fastc::VERSION);
    assert_eq!(resps[0]["result"]["serverInfo"]["name"], "fastc");
    assert_eq!(resps[1]["id"], 2);
    assert!(resps[1]["result"].is_object());
    // Unknown revision: answer with the newest one we speak.
    assert_eq!(resps[2]["result"]["protocolVersion"], "2025-11-25");
    let names: Vec<&str> = resps[3]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for t in [
        "verify",
        "guide",
        "check",
        "prove",
        "mutate",
        "review",
        "explain",
        "context",
        "diff",
        "caps_summary",
        "stdlib",
        "test",
    ] {
        assert!(names.contains(&t), "{} missing from {:?}", t, names);
    }
}

#[test]
fn mcp_every_tool_answers() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("a.fc"),
        "@requires(x > 0)\nfn f(x: i32, c: ref(CapFsRead)) -> i32 { discard(c); return x; }\nfn main() -> i32 { return 0; }\n",
    );
    write(&dir.path().join("b.fc"), "fn main() -> i32 { return 0; }\n");
    let call = |id: i64, name: &str, args: serde_json::Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}});
    let resps = mcp_session(
        dir.path(),
        &[
            call(1, "check", json!({"path":"a.fc"})),
            call(2, "explain", json!({"path":"a.fc"})),
            call(3, "context", json!({"path":"a.fc"})),
            call(4, "diff", json!({"old":"a.fc","new":"b.fc"})),
            call(5, "caps_summary", json!({"path":"a.fc"})),
            call(6, "diff", json!({"old":"missing.fc","new":"b.fc"})),
            call(7, "no_such_tool", json!({})),
            call(8, "check", json!({})),
            call(9, "prove", json!({"path":"a.fc","unresolved":true})),
            call(10, "prove", json!({"path":"missing.fc"})),
        ],
    );
    assert_eq!(resps.len(), 10);
    for r in &resps[..5] {
        assert_eq!(r["result"]["isError"], false, "{}", r);
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.is_empty(), "{}", r);
    }
    let check: serde_json::Value =
        serde_json::from_str(resps[0]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(check["ok"], true);
    let explain: serde_json::Value =
        serde_json::from_str(resps[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(explain.is_object() || explain.is_array(), "{}", explain);
    assert!(
        resps[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Removed")
    );
    assert!(
        resps[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("CapFsRead")
    );
    // A missing file is a tool error the model can read, not a crash
    // and not an empty diff.
    assert_eq!(resps[5]["result"]["isError"], true);
    assert_eq!(resps[6]["error"]["code"], -32602);
    assert_eq!(resps[7]["error"]["code"], -32602);
    assert_eq!(resps[8]["result"]["isError"], false, "{}", resps[8]);
    let prove: serde_json::Value =
        serde_json::from_str(resps[8]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(prove["obligations"].is_array(), "{}", prove);
    assert_eq!(resps[9]["result"]["isError"], true, "{}", resps[9]);
}

/// #142: `prove` and `review` take a `level`, and say whether a build at
/// that level passes and what blocks it.
#[test]
fn mcp_prove_and_review_report_a_verdict_for_a_level() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    // Passes V3 with or without Z3: the only non-`requires` obligation is
    // a call site the syntactic tier proves.
    write(
        &dir.path().join("ok.fc"),
        "@requires(x > 0)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return f(1); }\n",
    );
    // Fails V3 with or without Z3: an @ensures relating a loop's result
    // to its bound needs an invariant, and stays `runtime` without one.
    write(
        &dir.path().join("loop.fc"),
        "@requires(n >= 0)\n@ensures(result == n)\nfn g(n: i32) -> i32 {\n    let t: i32 = 0;\n    while (t < n) {\n        t = (t + 1);\n    }\n    return t;\n}\nfn main() -> i32 { return g(3); }\n",
    );
    let call = |id: i64, name: &str, args: serde_json::Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}});
    let resps = mcp_session(
        dir.path(),
        &[
            call(1, "prove", json!({"path":"ok.fc","level":"V3"})),
            call(2, "prove", json!({"path":"loop.fc","level":"V3"})),
            call(3, "prove", json!({"path":"loop.fc"})),
            call(4, "prove", json!({"path":"loop.fc","level":"V7"})),
            call(
                5,
                "review",
                json!({"path":"loop.fc","level":"V3","format":"json"}),
            ),
            call(6, "review", json!({"path":"loop.fc"})),
        ],
    );
    let text = |i: usize| -> serde_json::Value {
        serde_json::from_str(resps[i]["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let ok = text(0);
    assert_eq!(ok["verdict"]["level"], "V3", "{}", ok);
    assert_eq!(ok["verdict"]["level_source"], "argument");
    assert_eq!(ok["verdict"]["passes"], true, "{}", ok);
    let bad = text(1);
    assert_eq!(bad["verdict"]["passes"], false, "{}", bad);
    let blocking = bad["verdict"]["blocking"].as_array().unwrap();
    assert_eq!(blocking.len(), 1, "{}", bad);
    assert_eq!(blocking[0]["clause"], "ensures");
    assert_eq!(blocking[0]["function"], "g");
    // Without `level`: the default level, which this file passes.
    let v2 = text(2);
    assert_eq!(v2["verdict"]["level"], "V2", "{}", v2);
    assert_eq!(
        v2["verdict"]["level_source"],
        "built-in default, no fastc.toml"
    );
    assert_eq!(v2["verdict"]["passes"], true);
    assert_eq!(resps[3]["error"]["code"], -32602, "{}", resps[3]);
    let review = text(4);
    assert_eq!(review["verification"]["level"], "V3", "{}", review);
    assert_eq!(review["verification"]["checks"][0]["passes"], false);
    let md = resps[5]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        md.contains("Checked at V2 (built-in default, no fastc.toml)"),
        "{}",
        md
    );
    assert!(md.contains("`--level V2`: passes"), "{}", md);
}

/// #143: the `stdlib` tool and `fastc doc` list prelude signatures,
/// contracts and capabilities.
#[test]
fn stdlib_lookup_through_mcp_and_cli() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let call = |id: i64, args: serde_json::Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"stdlib","arguments":args}});
    let resps = mcp_session(
        dir.path(),
        &[
            call(1, json!({})),
            call(2, json!({"query":"fs::read_bytes"})),
            call(3, json!({"query":"from_cstr","format":"json"})),
            call(4, json!({"query":"no_such_thing"})),
        ],
    );
    let text = |i: usize| {
        resps[i]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(
        text(0).contains("| `fs` | CapFsRead, CapFsWrite |"),
        "{}",
        text(0)
    );
    assert!(text(1).contains("fn read_bytes("), "{}", text(1));
    assert!(
        text(1).contains("- Capabilities: `CapFsRead`"),
        "{}",
        text(1)
    );
    let found: serde_json::Value = serde_json::from_str(&text(2)).unwrap();
    assert_eq!(found["schema"], "fastc.doc.v1");
    assert_eq!(found["functions"][0]["path"], "str::from_cstr", "{}", found);
    assert_eq!(resps[3]["result"]["isError"], true);

    let out = fastc(dir.path())
        .args(["doc", "io::print_i64"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("fn print_i64(n: i64)"));
    let out = fastc(dir.path())
        .args(["doc", "io::print_i6"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("io::print_i64"), "{}", stderr(&out));
}

#[test]
fn mcp_check_returns_structured_diagnostics() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("cap.fc"),
        "fn sneaky() -> CapFsRead { return CapFsRead {}; }\nfn main() -> i32 { return 0; }\n",
    );
    let resps = mcp_session(
        dir.path(),
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"check","arguments":{"path":"cap.fc"}}}),
        ],
    );
    assert_eq!(resps[0]["result"]["isError"], false, "{}", resps[0]);
    let check: serde_json::Value =
        serde_json::from_str(resps[0]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(check["ok"], false);
    let d = &check["diagnostics"][0];
    assert!(
        d["message"]
            .as_str()
            .unwrap()
            .contains("capability fabrication"),
        "{}",
        d
    );
    assert_eq!(d["span"]["line"], 1);
}

#[test]
fn mcp_guide_and_verify_match_cli() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        &root.join("fastc.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    std::fs::create_dir(root.join("src")).unwrap();
    write(
        &root.join("src/main.fc"),
        "fn main() -> i32 { return missing; }\n",
    );
    let responses = mcp_session(
        root,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"guide","arguments":{"topic":"overview"}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"verify","arguments":{"level":"V2"}}}),
        ],
    );
    let guide = fastc(root).args(["guide", "overview"]).output().unwrap();
    assert_eq!(responses[0]["result"]["content"][0]["text"], stdout(&guide));
    let cli = fastc(root)
        .args(["verify", "--level", "V2", "--output-format", "json"])
        .output()
        .unwrap();
    let expected: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
    let actual: serde_json::Value = serde_json::from_str(
        responses[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(actual["ok"], false);
    assert_eq!(actual, expected);
}
