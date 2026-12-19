//! Spec-quality tooling: `fastc mutate` (#60), `fastc review` (#61), their
//! MCP tools, and the obligation-ID uniqueness every report must have
//! (#107).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn fastc_in(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("spawn fastc");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// `@ensures(result >= 0)` on a sum: true, and far too weak.
const WEAK: &str = r#"@requires(a >= 0)
@requires(b >= 0)
@requires(a <= 1000)
@requires(b <= 1000)
@ensures(result >= 0)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(1, 2);
}
"#;

fn strong() -> String {
    WEAK.replace("@ensures(result >= 0)", "@ensures(result == (a + b))")
}

fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn a_weak_ensures_has_survivors_and_a_strong_one_kills_them_all() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "weak.fc", WEAK);
    write(dir.path(), "strong.fc", &strong());

    let (code, out, err) = fastc_in(dir.path(), &["mutate", "weak.fc", "--json"]);
    assert_eq!(code, 0, "{}", err);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["schema"], "fastc.mutate.v1");
    let f = &v["functions"][0];
    assert_eq!(f["function"], "add");
    let survived = f["survived"].as_u64().unwrap();
    assert!(survived >= 1, "{}", out);
    // `return a;` verifies against `result >= 0`.
    let mutants = f["mutants"].as_array().unwrap();
    let ret_a = mutants
        .iter()
        .find(|m| m["description"] == "return `a` instead of `(a + b)`")
        .expect("return-parameter mutant");
    assert_eq!(ret_a["outcome"], "survived");
    assert_eq!(ret_a["still_proven"][0]["goal"], "result >= 0");
    assert!(ret_a["diff"].as_str().unwrap().contains("+    return a;"));
    let score = f["score"].as_f64().unwrap();
    assert!(score < 1.0);
    let killed = f["killed"].as_u64().unwrap();
    assert!((score - killed as f64 / (killed + survived) as f64).abs() < 1e-9);

    // --fail-on-survivors gates on it.
    let (code, out, _) = fastc_in(dir.path(), &["mutate", "weak.fc", "--fail-on-survivors"]);
    assert_eq!(code, 1);
    assert!(out.contains("SURVIVED add#"), "{}", out);

    let (code, out, err) = fastc_in(
        dir.path(),
        &["mutate", "strong.fc", "--json", "--fail-on-survivors"],
    );
    assert_eq!(code, 0, "{}\n{}", out, err);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let f = &v["functions"][0];
    assert_eq!(f["survived"], 0, "{}", out);
    assert!(f["killed"].as_u64().unwrap() >= 5);
    assert_eq!(f["score"], 1.0);
}

#[test]
fn mutate_is_deterministic_and_reuses_the_proof_cache() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "weak.fc", WEAK);
    let src = std::fs::read_to_string(&path).unwrap();
    let file = path.display().to_string();
    let req = fastc::mutate::MutateRequest {
        jobs: 1,
        cache_root: Some(dir.path().to_path_buf()),
        ..Default::default()
    };
    let first = fastc::mutate::mutate_source(&src, &file, &req).unwrap();
    let before = fastc::discharge::cache_stats();
    let second = fastc::mutate::mutate_source(&src, &file, &req).unwrap();
    let after = fastc::discharge::cache_stats();
    assert_eq!(first.to_json(), second.to_json());
    assert_eq!(first.render_text(), second.render_text());
    assert_eq!(
        after.z3_runs, before.z3_runs,
        "a second run over unchanged code must not run Z3"
    );
    assert!(after.function_hits > before.function_hits);
    // In parallel, the same answer.
    let parallel = fastc::mutate::mutate_source(
        &src,
        &file,
        &fastc::mutate::MutateRequest {
            jobs: 4,
            ..req.clone()
        },
    )
    .unwrap();
    assert_eq!(first.to_json(), parallel.to_json());
}

#[test]
fn mutate_skips_functions_without_a_proven_spec() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "loop.fc",
        r#"@ensures(result >= 0)
fn count(n: i32) -> i32 {
    let i: i32 = 0;
    while (i < n) { i = (i + 1); }
    return i;
}

fn plain(x: i32) -> i32 { return x; }

fn main() -> i32 { return count(3); }
"#,
    );
    let (code, out, err) = fastc_in(dir.path(), &["mutate", "loop.fc", "--json"]);
    assert_eq!(code, 0, "{}", err);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["functions"].as_array().unwrap().len(), 0);
    let skipped = v["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{}", out);
    assert_eq!(skipped[0]["function"], "count");
    assert!(
        skipped[0]["reason"]
            .as_str()
            .unwrap()
            .contains("needs a proven spec")
    );
}

const REVIEWED: &str = r#"use fs::size_bytes;

@requires(x >= 0)
@ensures(result >= x)
fn grow(x: i32) -> i32 {
    if (x > 100) {
        return x;
    }
    return (x + 1);
}

fn size(cap: ref(CapFsRead)) -> i64 {
    return size_bytes(cap, cstr("a.txt"));
}

fn main() -> i32 {
    return grow(1);
}
"#;

#[test]
fn review_lists_every_function_deterministically() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "r.fc", REVIEWED);
    let (code, md, err) = fastc_in(dir.path(), &["review", "r.fc"]);
    assert_eq!(code, 0, "{}", err);
    let (_, again, _) = fastc_in(dir.path(), &["review", "r.fc", "--markdown"]);
    assert_eq!(md, again, "review output is deterministic");
    assert!(md.starts_with("# Review manifest: `r.fc`"), "{}", md);
    assert!(md.contains("fn size(cap: ref(CapFsRead)) -> i64"), "{}", md);
    assert!(md.contains("- Capabilities: `CapFsRead`"), "{}", md);
    assert!(md.contains("`@ensures(result >= x)`: PO-"), "{}", md);
    // Sorted by name.
    let order: Vec<usize> = ["## `grow`", "## `main`", "## `size`"]
        .iter()
        .map(|h| md.find(h).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]));

    let (code, out, _) = fastc_in(dir.path(), &["review", "r.fc", "--json"]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["schema"], "fastc.review.v1");
    let grow = &v["functions"][0];
    assert_eq!(grow["name"], "grow");
    assert_eq!(grow["signature"], "fn grow(x: i32) -> i32");
    assert_eq!(grow["requires"][0]["goal"], "x >= 0");
    assert_eq!(grow["level"], "V2");
    if z3_available() {
        assert_eq!(grow["ensures"][0]["status"], "proven");
        assert_eq!(grow["ensures"][0]["tier"], "smt");
    }
    let main = &v["functions"][1];
    assert_eq!(main["call_sites"][0]["callee"], "grow");
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .expect("git")
        .status
        .success();
    assert!(ok, "git {:?}", args);
}

#[test]
fn review_since_shows_only_changes_with_flags_and_grants() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("skipping: git not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    write(dir.path(), "r.fc", REVIEWED);
    git(dir.path(), &["add", "r.fc"]);
    git(dir.path(), &["commit", "-q", "-m", "v1"]);
    // Weaken grow's @ensures, give main a capability-taking helper, and
    // leave `size` alone.
    let edited = REVIEWED
        .replace("@ensures(result >= x)", "@ensures(result >= 0)")
        .replace(
            "fn main() -> i32 {",
            "fn stamp(clock: ref(CapTimeRead)) -> i64 {\n    return time::now(clock);\n}\n\nfn main() -> i32 {",
        );
    write(dir.path(), "r.fc", &edited);

    let (code, out, err) = fastc_in(dir.path(), &["review", "r.fc", "--since", "HEAD", "--json"]);
    assert_eq!(code, 0, "{}", err);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["since"], "HEAD");
    let names: Vec<&str> = v["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["grow", "stamp"], "{}", out);
    let grow = &v["functions"][0]["change"];
    assert_eq!(grow["contracts"], true);
    assert_eq!(grow["old_ensures"][0], "result >= x");
    let spec = grow["spec"].as_array().unwrap();
    assert!(
        spec.iter()
            .any(|f| f["kind"] == "ensures-weakened" && f["breaking"] == true),
        "{}",
        out
    );
    assert_eq!(
        v["capability_grants"],
        serde_json::json!([{"function": "stamp", "capability": "CapTimeRead"}])
    );

    let (code, md, _) = fastc_in(dir.path(), &["review", "r.fc", "--since", "HEAD"]);
    assert_eq!(code, 0);
    assert!(md.contains("## New capability grants"), "{}", md);
    assert!(md.contains("- `stamp` takes `CapTimeRead`"), "{}", md);
    assert!(md.contains("**ensures-weakened**, breaking"), "{}", md);
    assert!(
        !md.contains("## `size`"),
        "unchanged functions are left out"
    );

    // An unknown ref is an error, not an empty diff.
    let (code, _, err) = fastc_in(dir.path(), &["review", "r.fc", "--since", "no-such-ref"]);
    assert_ne!(code, 0);
    assert!(err.contains("not a commit"), "{}", err);
}

fn mcp(dir: &Path, requests: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .current_dir(dir)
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

#[test]
fn mcp_mutate_and_review_tools() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "weak.fc", WEAK);
    let resps = mcp(
        dir.path(),
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                "params":{"name":"review","arguments":{"path":"weak.fc","format":"json"}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
                "params":{"name":"mutate","arguments":{"path":"weak.fc","max":3}}}),
        ],
    );
    let names: Vec<&str> = resps[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"mutate") && names.contains(&"review"));
    let text = |r: &serde_json::Value| -> serde_json::Value {
        assert_eq!(r["result"]["isError"], false, "{}", r);
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let review = text(&resps[1]);
    assert_eq!(review["schema"], "fastc.review.v1");
    let mutate = text(&resps[2]);
    assert_eq!(mutate["schema"], "fastc.mutate.v1");
    if z3_available() {
        let f = &mutate["functions"][0];
        assert_eq!(f["mutants"].as_array().unwrap().len(), 3);
        assert!(f["generated"].as_u64().unwrap() > 3);
    }
}

/// #107: every obligation ID in a report is unique, over every example
/// program in the repository (the discharge pass also checks this with a
/// debug assertion on every report it builds).
#[test]
fn obligation_ids_are_unique_in_every_example() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fc"))
        .collect();
    files.push(root.join("showcase/agent-bug/before.fc"));
    files.push(root.join("showcase/agent-bug/spec.fc"));
    files.sort();
    let mut checked = 0;
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        let req = fastc::prove::ProveRequest {
            cache_root: None,
            ..Default::default()
        };
        // Some examples need a project around them; those that don't
        // compile on their own are not about IDs.
        if let Ok(report) = fastc::prove::prove_source(&src, "example.fc", &req) {
            assert!(
                fastc::discharge::ids_unique(&report.obligations),
                "{}: duplicate IDs",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 20, "only {} examples compiled", checked);
}
