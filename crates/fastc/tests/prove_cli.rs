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

fn write_src(name: &str, body: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fastc_prove_cli_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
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

#[test]
fn prove_caches_next_to_a_bare_file_name() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = write_src("bare_name.fc", TRANSFER);
    let dir = src.parent().unwrap();
    let cache = dir.join(".fastc/cache/discharge");
    let _ = std::fs::remove_dir_all(&cache);
    // Run with a bare file name (no directory part) from the file's directory.
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["prove", "bare_name.fc"])
        .current_dir(dir)
        .output()
        .expect("spawn fastc");
    assert_eq!(out.status.code(), Some(1));
    let entries = std::fs::read_dir(&cache).map(|d| d.count()).unwrap_or(0);
    assert!(
        entries > 0,
        "no SMT cache written under {}",
        cache.display()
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
            "params":{"name":"prove","arguments":{"path": ok}}}),
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"check","arguments":{"path": bad}}}),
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
