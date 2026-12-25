//! `fastc merge-gate` and `fastc plan --grite --apply` (#232): the native
//! parallel workflow's gate and work-order issues.
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

fn run(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .current_dir(dir)
        .args(args)
        .envs(envs.iter().copied())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

const SPEC: &str = "@requires(x < 100)\n@ensures(result == (x + 1))\n@example(inc(1) == 2)\nspec fn inc(x: u32) -> u32;\n\n@requires(x > 0)\n@ensures(result == (x - 1))\nspec fn dec(x: u32) -> u32;\n";

const IMPL_INC: &str =
    "@implements(calc::inc)\npub fn inc(x: u32) -> u32 {\n    return x + 1;\n}\n";
const STUB_DEC: &str =
    "@stub\n@implements(calc::dec)\npub fn dec(x: u32) -> u32 {\n    return x;\n}\n";
const IMPL_DEC: &str =
    "@implements(calc::dec)\npub fn dec(x: u32) -> u32 {\n    return x - 1;\n}\n";
const HELPER: &str = "@requires(x < 10)\n@ensures(result >= x)\npub fn twice(x: u32) -> u32 {\n    return x + x;\n}\n";

fn write_lock(dir: &Path) {
    let specs = fastc::specfile::SpecSet::load_detached(dir).unwrap();
    fs::write(
        dir.join("specs.lock"),
        fastc::specgate::Lock::from_specs(&specs).render(),
    )
    .unwrap();
}

/// A project with two approved specs: `calc::inc` done, `calc::dec` a stub.
fn fixture() -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("specs")).unwrap();
    fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(dir.join(".gitignore"), "build/\n.fastc/\n").unwrap();
    fs::write(dir.join("specs/calc.fcs"), SPEC).unwrap();
    write_lock(dir);
    fs::write(
        dir.join("src/calc.fc"),
        format!("{IMPL_INC}\n{STUB_DEC}\n{HELPER}"),
    )
    .unwrap();
    fs::write(
        dir.join("src/main.fc"),
        "mod calc;\n\ntest \"inc\" { let v = calc::inc(3); @assert(v == 4); }\n\nfn main() -> i32 {\n    return 0;\n}\n",
    )
    .unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", "base"]);
    tmp
}

fn smt() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn gate(dir: &Path, extra: &[&str]) -> (bool, serde_json::Value) {
    let mut args = vec!["merge-gate", "--base", "main", "--json"];
    args.extend_from_slice(extra);
    let (ok, out) = run(dir, &args, &[]);
    let start = out.find('{').unwrap_or_else(|| panic!("no JSON: {out}"));
    let v: serde_json::Value = serde_json::Deserializer::from_str(&out[start..])
        .into_iter()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(v["passes"].as_bool().unwrap(), ok, "{out}");
    (ok, v)
}

fn failed(v: &serde_json::Value) -> Vec<String> {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["ok"] == false)
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect()
}

fn edit(dir: &Path, rel: &str, from: &str, to: &str) {
    let path = dir.join(rel);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{from:?} not in {rel}");
    fs::write(&path, text.replacen(from, to, 1)).unwrap();
}

#[test]
fn finishing_an_order_passes() {
    if !smt() {
        return;
    }
    let tmp = fixture();
    let dir = tmp.path();
    // Nothing changed: the finished order passes, the stub is listed.
    let (ok, v) = gate(dir, &[]);
    assert!(ok, "{v}");
    assert_eq!(v["schema"], "fastc.merge_gate.v1");
    assert_eq!(v["remaining"], serde_json::json!(["calc::dec"]));
    // Claiming an unfinished order fails.
    let (ok, v) = gate(dir, &["--order", "calc::dec"]);
    assert!(!ok);
    assert_eq!(failed(&v), ["orders"]);
    let (ok, v) = gate(dir, &["--order", "calc::nope"]);
    assert!(!ok);
    assert_eq!(failed(&v), ["orders"]);
    // Finish it.
    edit(dir, "src/calc.fc", STUB_DEC, IMPL_DEC);
    let (ok, v) = gate(dir, &["--order", "calc::dec"]);
    assert!(ok, "{v}");
    assert_eq!(v["changed"], serde_json::json!(["src/calc.fc"]));
    assert_eq!(v["remaining"], serde_json::json!([]));
    assert!(v["next"].as_str().unwrap().contains("--full"));
    let (ok, v) = gate(dir, &["--order", "calc::dec", "--full"]);
    assert!(ok, "{v}");
    assert!(failed(&v).is_empty());
    // Text output.
    let (ok, text) = run(dir, &["merge-gate", "--base", "main"], &[]);
    assert!(ok, "{text}");
    assert!(text.contains("merge-gate: pass"), "{text}");
}

#[test]
fn a_wrong_implementation_is_rejected() {
    if !smt() {
        return;
    }
    let tmp = fixture();
    let dir = tmp.path();
    edit(
        dir,
        "src/calc.fc",
        STUB_DEC,
        &IMPL_DEC.replace("x - 1", "x - 2"),
    );
    let (ok, v) = gate(dir, &["--order", "calc::dec"]);
    assert!(!ok);
    assert_eq!(failed(&v), ["orders"]);
    // A failing test that reaches no stub fails the tests check.
    let tmp = fixture();
    let dir = tmp.path();
    edit(dir, "src/main.fc", "v == 4", "v == 5");
    let (ok, v) = gate(dir, &[]);
    assert!(!ok);
    assert!(failed(&v).contains(&"tests".to_string()), "{v}");
}

#[test]
fn spec_and_gate_edits_are_rejected() {
    let tmp = fixture();
    let dir = tmp.path();
    // Weaken the spec and re-approve it: the protected files and the
    // approvals both fail.
    edit(dir, "specs/calc.fcs", "@ensures(result == (x - 1))\n", "");
    write_lock(dir);
    let (ok, v) = gate(dir, &[]);
    assert!(!ok);
    let f = failed(&v);
    assert!(f.contains(&"protected-files".to_string()), "{v}");
    assert!(f.contains(&"approvals".to_string()), "{v}");
    // A person's spec change still needs a sign-off.
    let (ok, v) = gate(dir, &["--allow-spec-changes"]);
    assert!(!ok);
    assert!(failed(&v).contains(&"approvals".to_string()), "{v}");
    assert!(!failed(&v).contains(&"protected-files".to_string()), "{v}");
    // A spec edited without re-approval.
    git(dir, &["checkout", "-q", "--", "."]);
    // Checkout may have restored CRLF. Change only the predicate.
    edit(
        dir,
        "specs/calc.fcs",
        "@requires(x > 0)",
        "@requires(x > 1)",
    );
    let (ok, v) = gate(dir, &["--allow-spec-changes"]);
    assert!(!ok);
    assert!(failed(&v).contains(&"approvals".to_string()), "{v}");
    // The manifest is protected too.
    git(dir, &["checkout", "-q", "--", "."]);
    edit(dir, "fastc.toml", "version", "description = \"x\"\nversion");
    let (ok, v) = gate(dir, &[]);
    assert!(!ok);
    assert!(failed(&v).contains(&"protected-files".to_string()), "{v}");
}

#[test]
fn switched_off_checks_are_rejected() {
    let cases: [(&str, &str); 6] = [
        // A helper's contract weakened.
        ("@ensures(result >= x)\n", "@ensures(result >= 0)\n"),
        // A precondition strengthened.
        ("@requires(x < 10)\n", "@requires(x < 5)\n"),
        // Verification lowered below the project's level.
        (
            "@implements(calc::inc)\n",
            "@verify(V1)\n@implements(calc::inc)\n",
        ),
        // A finished implementation marked unfinished.
        (
            "@implements(calc::inc)\n",
            "@stub\n@implements(calc::inc)\n",
        ),
        // An implementation unbound.
        ("@implements(calc::inc)\n", ""),
        // Unsafe code added.
        ("pub fn twice(", "pub unsafe fn twice("),
    ];
    for (from, to) in cases {
        let tmp = fixture();
        let dir = tmp.path();
        edit(dir, "src/calc.fc", from, to);
        let (ok, v) = gate(dir, &[]);
        assert!(!ok, "{from:?} -> {to:?}: {v}");
        assert!(
            failed(&v).contains(&"contracts".to_string()),
            "{from:?} -> {to:?}: {v}"
        );
    }
}

#[test]
fn bad_base_is_an_error() {
    let tmp = fixture();
    let (ok, out) = run(tmp.path(), &["merge-gate", "--base", "no-such-ref"], &[]);
    assert!(!ok);
    assert!(out.contains("not a commit"), "{out}");
    let (ok, _) = run(tmp.path(), &["merge-gate", "--base", "--orphan"], &[]);
    assert!(!ok);
}

#[test]
fn plan_lists_claims() {
    let tmp = fixture();
    let (ok, out) = run(tmp.path(), &["plan", "--json"], &[]);
    assert!(ok, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).unwrap();
    assert_eq!(v["orders"][0]["claim"], "order:calc::dec");
    for order in v["orders"].as_array().unwrap() {
        assert_eq!(order["shared_files"], serde_json::json!({}));
    }
    let (ok, out) = run(tmp.path(), &["plan", "--grite"], &[]);
    assert!(ok, "{out}");
    assert_eq!(out.matches("grite issue create").count(), 1, "{out}");
    assert!(out.contains("--label 'order:calc::dec'"), "{out}");
    assert!(out.contains("--label 'spec:"), "{out}");
    let (ok, out) = run(tmp.path(), &["plan", "--apply"], &[]);
    assert!(!ok, "{out}");
}

#[test]
fn plan_flags_shared_files_in_unfinished_work() {
    let tmp = fixture();
    let dir = tmp.path();
    edit(dir, "src/calc.fc", IMPL_INC, &format!("@stub\n{IMPL_INC}"));
    let plan = |args: &[&str]| {
        let (ok, out) = run(dir, args, &[]);
        assert!(ok, "{out}");
        out
    };
    for args in [&["plan"][..], &["plan", "--grite"]] {
        let out = plan(args);
        for peer in ["calc::inc", "calc::dec"] {
            assert!(
                out.contains(&format!("Shared files: src/calc.fc with {peer}")),
                "{out}"
            );
        }
        assert_eq!(out.matches("one fork").count(), 2, "{out}");
        assert!(out.contains("one file per order"), "{out}");
    }
    // Sync builds issues from the verified plan.
    let verified = fastc::plan::verified_orders(dir).unwrap();
    assert_eq!(verified.len(), 2);
    for order in verified {
        assert!(order.body().contains("Shared files: src/calc.fc"));
    }
    // Missing implementations share both suggested paths.
    fs::write(dir.join("src/calc.fc"), "").unwrap();
    let json = |args: &[&str]| {
        let out = plan(args);
        serde_json::from_str::<serde_json::Value>(&out[out.find('{').unwrap()..]).unwrap()
    };
    let v = json(&["plan", "--json"]);
    for (order, peer) in v["orders"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["calc::inc", "calc::dec"])
    {
        assert_eq!(
            order["shared_files"],
            serde_json::json!({
                "src/calc.fc": [peer], "src/main.fc": [peer]
            })
        );
        assert_eq!(order["dependencies"], serde_json::json!([]));
    }
    edit(dir, "specs/calc.fcs", "x > 0", "x > 1");
    write_lock(dir);
    let v = json(&["plan", "--since", "HEAD", "--json"]);
    assert_eq!(v["orders"].as_array().unwrap().len(), 1);
    assert_eq!(v["orders"][0]["shared_files"], serde_json::json!({}));
}

#[cfg(unix)]
#[test]
fn grite_issues_follow_the_orders() {
    if !smt() || Command::new("python3").arg("--version").output().is_err() {
        return;
    }
    let stub =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/parallel-dev/grite_stub.py");
    let stub = stub.to_str().unwrap();
    let tmp = fixture();
    let dir = tmp.path();
    let apply = |want: &[&str]| {
        let (ok, out) = run(
            dir,
            &["plan", "--grite", "--apply"],
            &[("FASTC_GRITE", stub)],
        );
        assert!(ok, "{out}");
        let got: Vec<String> = out
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let action = w
                    .next()
                    .filter(|a| ["created", "kept", "closed", "superseded"].contains(a))?;
                let order = w.nth(1)?;
                Some(format!("{action} {order}"))
            })
            .collect();
        assert_eq!(got, want, "{out}");
    };
    apply(&["created calc::dec"]);
    apply(&["kept calc::dec"]);
    // A new approved version supersedes the issue.
    edit(
        dir,
        "specs/calc.fcs",
        "@requires(x > 0)\n",
        "@requires(x >= 1)\n",
    );
    write_lock(dir);
    apply(&["superseded calc::dec", "created calc::dec"]);
    // Finished: closed.
    edit(dir, "src/calc.fc", STUB_DEC, IMPL_DEC);
    apply(&["closed calc::dec"]);
    apply(&[]);
    let (ok, out) = run(
        dir,
        &["plan", "--grite", "--apply"],
        &[("FASTC_GRITE", "/nonexistent/grite")],
    );
    assert!(!ok);
    assert!(out.contains("could not run grite"), "{out}");
}

#[test]
fn mcp_plan_and_merge_gate() {
    use std::io::Write;
    let tmp = fixture();
    let dir = tmp.path();
    edit(
        dir,
        "specs/calc.fcs",
        "@requires(x > 0)\n",
        "@requires(x > 1)\n",
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("mcp")
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in [
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                "params":{"name":"merge_gate","arguments":{"base":"main"}}}),
            serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
                "params":{"name":"merge_gate","arguments":{}}}),
            serde_json::json!({"jsonrpc":"2.0","id":4,"method":"tools/call",
                "params":{"name":"plan","arguments":{}}}),
        ] {
            writeln!(stdin, "{r}").unwrap();
        }
    }
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    let resps: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let names: Vec<&str> = resps[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"plan") && names.contains(&"merge_gate"));
    // The edited spec fails the gate; the report is the tool error.
    assert_eq!(resps[1]["result"]["isError"], true);
    let text = resps[1]["result"]["content"][0]["text"].as_str().unwrap();
    let report: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(report["passes"], false);
    assert!(failed(&report).contains(&"protected-files".to_string()));
    // `base` is required.
    assert!(resps[2]["error"].is_object(), "{}", resps[2]);
    // The plan refuses an unapproved spec.
    assert_eq!(resps[3]["result"]["isError"], true);
}
