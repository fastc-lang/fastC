//! `fastc prove`, `fastc obligations` and the MCP `prove` / `check`
//! tools: one discharge report, with the same JSON everywhere.

use std::io::Write;
use std::process::{Command, Stdio};

const TRANSFER: &str = r#"
@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
fn transfer(balance: i64, amount: i64) -> i64 {
    return balance - amount;
}

fn main() -> i32 { return 0; }
"#;

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// A source file in its own temporary directory, removed with it when
/// dropped (#140).
struct SrcFile {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
}

impl std::ops::Deref for SrcFile {
    type Target = std::path::PathBuf;
    fn deref(&self) -> &std::path::PathBuf {
        &self.path
    }
}

fn write_src(name: &str, body: &str) -> SrcFile {
    let dir = tempfile::Builder::new()
        .prefix("fastc_prove_cli_")
        .tempdir()
        .unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, body).unwrap();
    SrcFile { _dir: dir, path }
}

fn fastc(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .output()
        .expect("spawn fastc");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn prove_exits_1_and_reports_the_counterexample() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = write_src("transfer.fc", TRANSFER);
    let (code, out) = fastc(&["prove", src.to_str().unwrap(), "--output-format", "json"]);
    assert_eq!(code, 1, "a disproved obligation fails `fastc prove`");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["disproved"], 1);
    let ens = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["status"] == "disproved")
        .unwrap();
    assert!(ens["id"].as_str().unwrap().starts_with("PO-"));
    assert!(ens["counterexample"]["result"].as_i64().unwrap() < 0);
}

#[test]
fn prove_exits_0_when_nothing_is_disproved() {
    let src = write_src(
        "ok.fc",
        "@ensures(true)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n",
    );
    let (code, out) = fastc(&["prove", src.to_str().unwrap()]);
    assert_eq!(code, 0, "{}", out);
    assert!(out.contains("1 obligations: 1 proven"), "{}", out);
}

/// Issue #128: the caches used to be rooted at the proved file's
/// directory, leaving an untracked `.fastc/` next to every source file.
/// A file outside a project caches in the user cache directory; a file
/// in a project, at the project root (next to `fastc.toml`).
#[test]
fn prove_caches_at_the_project_root_or_in_the_user_cache_dir() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let xdg = home.join("cache");
    let prove = |args: &[&str], cwd: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(args)
            .current_dir(cwd)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &xdg)
            .output()
            .expect("spawn fastc")
    };
    let entries = |dir: std::path::PathBuf| std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);

    // A loose file, by a bare name and by a path: nothing next to it.
    let loose = tmp.path().join("loose");
    std::fs::create_dir_all(loose.join("sub")).unwrap();
    std::fs::write(loose.join("bare_name.fc"), TRANSFER).unwrap();
    std::fs::write(loose.join("sub/nested.fc"), TRANSFER).unwrap();
    assert_eq!(
        prove(&["prove", "bare_name.fc"], &loose).status.code(),
        Some(1)
    );
    assert_eq!(
        prove(&["prove", "sub/nested.fc"], &loose).status.code(),
        Some(1)
    );
    assert!(!loose.join(".fastc").exists(), "cache next to a loose file");
    assert!(
        !loose.join("sub/.fastc").exists(),
        "cache next to a loose file"
    );
    // The user cache dir is $XDG_CACHE_HOME on Linux and ~/Library/Caches
    // on macOS (the `dirs` crate convention). On Windows it is the known
    // folder %LOCALAPPDATA%, which no environment variable redirects.
    let user_cache = if cfg!(target_os = "macos") {
        home.join("Library/Caches")
    } else if cfg!(windows) {
        dirs::cache_dir().expect("LocalAppData")
    } else {
        xdg.clone()
    };
    assert!(
        entries(user_cache.join("fastc/proofs/.fastc/cache/discharge")) > 0,
        "no SMT cache written in the user cache dir"
    );

    // A file deep in a project: one cache, at the project root.
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(proj.join("src/deep")).unwrap();
    std::fs::write(
        proj.join("fastc.toml"),
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(proj.join("src/deep/t.fc"), TRANSFER).unwrap();
    let out = prove(&["prove", "src/deep/t.fc"], &proj);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let out = prove(
        &["compile", "--prove", "t.fc", "-o", null],
        &proj.join("src/deep"),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!proj.join("src/.fastc").exists());
    assert!(!proj.join("src/deep/.fastc").exists());
    assert!(
        entries(proj.join(".fastc/cache/discharge")) > 0,
        "no cache at the project root"
    );
}

#[test]
fn obligations_unresolved_filters_proven_ones() {
    let src = write_src(
        "mixed.fc",
        "@requires(true)\n@requires(x > 3)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n",
    );
    let (code, out) = fastc(&[
        "obligations",
        src.to_str().unwrap(),
        "--unresolved",
        "--no-smt",
        "--output-format",
        "json",
    ]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let goals: Vec<&str> = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["clause"] != "call_site")
        .map(|o| o["goal"].as_str().unwrap())
        .collect();
    assert_eq!(goals, vec!["x > 3"]);
}

#[test]
fn obligations_stats_counts_each_tier() {
    // #94: the loop's bound is inferred by the interval tier, with no
    // invariant and no solver.
    let src = write_src(
        "tiers.fc",
        "@requires(true)\n@ensures(result >= 0)\nfn f(x: i32) -> i32 {\n\
         let i: i32 = 0;\nwhile (i < x) { i = (i + 1); }\nreturn i;\n}\n\
         fn main() -> i32 { return 0; }\n",
    );
    let (code, out) = fastc(&[
        "obligations",
        src.to_str().unwrap(),
        "--stats",
        "--output-format",
        "json",
    ]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["total"], 2, "{}", out);
    assert_eq!(v["syntactic"], 1, "{}", out);
    assert_eq!(v["interval"], 1, "{}", out);
    let (code, out) = fastc(&["obligations", src.to_str().unwrap(), "--stats"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("2 obligations\n"), "{}", out);
    assert!(out.contains("interval        1   50.0%"), "{}", out);
}

fn mcp(requests: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn fastc mcp");
    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in requests {
            writeln!(stdin, "{}", r).unwrap();
        }
    }
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn tool_text(resp: &serde_json::Value) -> serde_json::Value {
    serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn mcp_prove_and_structured_check() {
    let ok = write_src(
        "mcp_ok.fc",
        "@requires(true)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n",
    );
    let bad = write_src("mcp_bad.fc", "fn main() -> i32 { return x; }\n");
    let resps = mcp(&[
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"prove","arguments":{"path": &*ok}}}),
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"check","arguments":{"path": &*bad}}}),
        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
    ]);
    let prove = tool_text(&resps[0]);
    assert_eq!(prove["proven"], 1);
    assert!(
        prove["obligations"][0]["id"]
            .as_str()
            .unwrap()
            .starts_with("PO-")
    );

    let check = tool_text(&resps[1]);
    assert_eq!(check["ok"], false);
    assert_eq!(check["diagnostics"][0]["rule_id"], "E_RESOLVE");

    let names: Vec<&str> = resps[2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"prove"));
}

/// The #44 project: `withdraw` in a module file, called from main.
fn bank_project() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("fastc_prove_bank_")
        .tempdir()
        .unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("fastc.toml"),
        "[package]\nname = \"bank\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/account.fc"),
        "@requires(balance >= 0)\n@requires(amount >= 0)\n@ensures(result >= 0)\n\
         pub fn withdraw(balance: i64, amount: i64) -> i64 {\n    return (balance - amount);\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.fc"),
        "mod account;\nfn main() -> i32 {\n    let left: i64 = account::withdraw(cast(i64, 100), cast(i64, 30));\n    return cast(i32, left);\n}\n",
    )
    .unwrap();
    dir
}

fn fastc_in(dir: &std::path::Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .expect("spawn fastc");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn prove_text_has_small_counterexamples_and_source_names() {
    // #44: Z3's first model was `amount=5764607523034234881 ...`; the
    // reported one is minimised. Names read `account::withdraw`.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = bank_project();
    let (code, out) = fastc_in(dir.path(), &["prove"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("account::withdraw"), "{out}");
    assert!(!out.contains("account__withdraw"), "{out}");
    assert!(
        out.contains(
            "DISPROVED: amount=1 balance=0 result=-1  (suggest @requires(amount <= balance))"
        ),
        "{out}"
    );
    // The JSON keeps the mangled name it has always reported.
    let (_, json) = fastc_in(dir.path(), &["prove", "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let ens = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["status"] == "disproved")
        .unwrap();
    assert_eq!(ens["function"], "account__withdraw");
    assert_eq!(ens["counterexample"]["amount"], 1);
    assert_eq!(ens["counterexample"]["balance"], 0);
}

#[test]
fn obligations_can_hide_entry_checks() {
    // #44: preconditions checked on entry are not work items; the
    // call-site obligations that hold callers to them still are.
    let dir = bank_project();
    let (code, out) = fastc_in(
        dir.path(),
        &[
            "obligations",
            "--unresolved",
            "--hide-entry-checks",
            "--no-smt",
        ],
    );
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("requires  balance >= 0"), "{out}");
    assert!(out.contains("ensures   result >= 0"), "{out}");
    let (_, all) = fastc_in(dir.path(), &["obligations", "--unresolved", "--no-smt"]);
    assert!(all.contains("requires  balance >= 0"), "{all}");
}

#[cfg(unix)]
#[test]
fn brittleness_replays_uncached_and_reports_changes_by_obligation() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let solver = dir.path().join("solver");
    std::fs::write(
        &solver,
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo "Z3 version test"; exit; fi
script=$(cat)
case "$script" in
    *:random-seed*) echo "$script" >> trials; echo unknown ;;
    *) echo unsat ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&solver, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.path().join("t.fc"), TRANSFER).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .current_dir(dir.path())
        .env("FASTC_Z3", &solver)
        .env("XDG_CACHE_HOME", dir.path())
        .args([
            "prove",
            "t.fc",
            "--solver",
            "z3",
            "--brittleness",
            "3",
            "--prove-rlimit",
            "1000",
            "--prove-rlimit-max",
            "1000",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let b = &v["brittleness"];
    let checked = b["checked"].as_u64().unwrap() as usize;
    assert!(checked > 0, "{v}");
    let changes = b["changes"].as_array().unwrap();
    assert_eq!(changes.len(), checked * 3);
    let scripts = std::fs::read_to_string(dir.path().join("trials")).unwrap();
    assert_eq!(scripts.matches(":random-seed").count(), changes.len());
    for change in changes {
        assert!(change["id"].as_str().unwrap().starts_with("PO-"));
        assert_eq!(change["baseline"], "unsat");
        assert_eq!(change["observed"], "unknown");
        assert!(change["rlimit"].as_u64().unwrap() < 1000);
        assert!(scripts.contains(&format!(":rlimit {})", change["rlimit"])));
    }
    assert_ne!(changes[0]["seed"], changes[1]["seed"]);
}

#[test]
fn brittleness_requires_a_solver_and_positive_count() {
    let src = write_src("t.fc", TRANSFER);
    for n in ["0", "1"] {
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(["prove", "--solver", "z3", "--brittleness", n])
            .arg(src.as_path())
            .env_remove("FASTC_Z3")
            .env("PATH", src.parent().unwrap())
            .output()
            .unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("--brittleness"), "{err}");
        if n == "1" {
            assert!(err.contains("FASTC_Z3"), "{err}");
        }
    }
}

/// #386: `@requires` clauses the verifier can't encode (a field of a
/// struct passed by value), and goals that would assume them.
const UNENCODED: &str = r#"struct P {
    x: i32,
    y: i32,
}

@requires(p.x > 0)
@ensures(result > 0)
fn get(p: P) -> i32 {
    return p.x;
}

@requires((n > 0) && (p.x > 0))
@ensures(result > 0)
fn first(p: P, n: i32) -> i32 {
    return n;
}

@requires((n > 0) && (p.x > 0))
@ensures(result > n)
fn wrong(p: P, n: i32) -> i32 {
    return n;
}

@requires(n > 0)
fn pos(n: i32) -> i32 {
    return n;
}

@requires((n > 0) && (p.x > 0))
fn caller(p: P, n: i32) -> i32 {
    return pos(n);
}

@requires((n > 0) && (p.x > 0))
fn looped(p: P, n: i32) -> i32 {
    let i: i32 = n;
    @invariant(i > 0)
    while (i < 100) {
        i = i + 1;
    }
    return i;
}

@requires((n > 0) && (p.x > 0))
fn asserted(p: P, n: i32) -> i32 {
    @assert(n > 0);
    return n;
}

@requires(n > 0)
@ensures(result > n)
fn plain(n: i32) -> i32 {
    return n;
}

@requires(p.x > 0)
@ensures(result > 0)
fn by_ref(p: ref(P)) -> i32 {
    return p.x;
}

@requires(p.x > 0)
@ensures(result > 1)
fn by_ref_wrong(p: ref(P)) -> i32 {
    return p.x;
}

fn main() -> i32 {
    let q: P = P { x: 1, y: 0 };
    return get(q) - 1;
}
"#;

/// The obligation of `function` (display name) and `clause` in a JSON report.
fn obligation<'a>(v: &'a serde_json::Value, function: &str, clause: &str) -> &'a serde_json::Value {
    v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| {
            o["clause"] == clause
                && (o["function"] == function
                    || o["function"]
                        .as_str()
                        .is_some_and(|f| f.starts_with(&format!("{function}::"))))
        })
        .unwrap_or_else(|| panic!("no {clause} of {function} in {v:#}"))
}

#[test]
fn a_goal_checked_without_an_unencoded_requires_is_never_disproved() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = write_src("unencoded.fc", UNENCODED);
    let (code, out) = fastc(&["prove", src.to_str().unwrap(), "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();

    // The issue's example: not disproved (and not proven: the field is
    // not modelled), and the JSON names the clause left out.
    let get = obligation(&v, "get", "ensures");
    assert_ne!(get["status"], "disproved", "{get:#}");
    assert_ne!(get["status"], "proven", "{get:#}");
    assert_eq!(
        get["unencoded_assumptions"][0]["goal"], "p.x > 0",
        "{get:#}"
    );
    assert_eq!(get["unencoded_assumptions"][0]["clause"], "requires");
    assert_eq!(get["unencoded_assumptions"][0]["index"], 0);
    assert!(get.get("counterexample").is_none(), "{get:#}");

    // Z3 finds `n = 0`, which the precondition excludes: unknown, naming
    // the clause, with no counterexample and no suggested `@requires`
    // (`n > 0` is already in the clause left out).
    for (function, clause) in [
        ("first", "ensures"),
        ("caller", "call_site"),
        ("looped", "invariant_entry"),
        ("asserted", "assert"),
    ] {
        let o = obligation(&v, function, clause);
        assert_eq!(o["status"], "unknown", "{o:#}");
        let reason = o["reason"].as_str().unwrap();
        assert!(reason.starts_with("not disproved: "), "{reason}");
        assert!(
            reason.contains("@requires((n > 0) && (p.x > 0)) is not modelled (a struct field (`.x`) in a clause)"),
            "{reason}"
        );
        assert_eq!(
            o["unencoded_assumptions"][0]["goal"], "(n > 0) && (p.x > 0)",
            "{o:#}"
        );
        assert!(o.get("counterexample").is_none(), "{o:#}");
        assert!(o.get("suggestion").is_none(), "{o:#}");
    }
    // A genuinely wrong `@ensures` is still never proven.
    let wrong = obligation(&v, "wrong", "ensures");
    assert_eq!(wrong["status"], "unknown", "{wrong:#}");
    // Without an unencoded clause, a wrong `@ensures` is still disproved.
    let plain = obligation(&v, "plain", "ensures");
    assert_eq!(plain["status"], "disproved", "{plain:#}");
    assert!(plain.get("unencoded_assumptions").is_none(), "{plain:#}");
    // A field behind a `ref` is modelled: proven when right, disproved
    // when wrong.
    assert_eq!(obligation(&v, "by_ref", "ensures")["status"], "proven");
    let by_ref_wrong = obligation(&v, "by_ref_wrong", "ensures");
    assert_eq!(by_ref_wrong["status"], "disproved", "{by_ref_wrong:#}");
    assert_eq!(by_ref_wrong["counterexample"]["result"], 1);
    // The `@requires` obligations themselves assume nothing.
    assert!(
        obligation(&v, "first", "requires")
            .get("unencoded_assumptions")
            .is_none()
    );
    // Only `plain` and `by_ref_wrong` are disproved.
    assert_eq!(v["disproved"], 2, "{v:#}");
    assert_eq!(code, 1);

    // The text names the clause too.
    let (_, text) = fastc(&["prove", src.to_str().unwrap()]);
    let line = text
        .lines()
        .find(|l| l.contains(" first ") && l.contains("ensures"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(
        line.contains("unknown: @requires((n > 0) && (p.x > 0)) is not modelled"),
        "{line}"
    );
}

#[test]
fn an_unencoded_requires_never_lets_v3_pass() {
    // Not disproved is not proven: the V3 gate blocks such a goal even
    // with `allow_unknown` and `allow_runtime_checks`, as it blocked the
    // disproved goal before (#386).
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::Builder::new()
        .prefix("fastc_prove_unencoded_")
        .tempdir()
        .unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("fastc.toml"),
        "[package]\nname = \"u\"\nversion = \"0.1.0\"\n\n[verification]\ndefault = \"V3\"\n\
         allow_unknown = true\nallow_runtime_checks = true\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.fc"),
        "struct P {\n    x: i32,\n    y: i32,\n}\n\n@requires((n > 0) && (p.x > 0))\n\
         @ensures(result > 0)\nfn first(p: P, n: i32) -> i32 {\n    return n;\n}\n\n\
         fn main() -> i32 {\n    return 0;\n}\n",
    )
    .unwrap();
    let (code, out) = fastc_in(root, &["prove", "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let first = obligation(&v, "first", "ensures");
    assert_eq!(first["status"], "unknown", "{first:#}");
    assert_eq!(v["verdict"]["passes"], false, "{:#}", v["verdict"]);
    let blocking = v["verdict"]["blocking"].to_string();
    assert!(
        blocking.contains(first["id"].as_str().unwrap()),
        "{blocking}"
    );
    assert_ne!(code, 0, "V3 fails");
}
