//! Guidance for coding agents in the compiler (since 1.6): `fastc guide`,
//! `fastc verify`, the agent files `fastc new` writes, fix hints on the
//! common errors and the pointer to the guide after a compile error.

use std::path::Path;
use std::process::{Command, Output};

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn have_cc() -> bool {
    Command::new("cc").arg("--version").output().is_ok()
}

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

#[test]
fn guide_prints_the_overview_and_every_topic() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["guide"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(out, fastc::guide::topic("overview").unwrap());
    assert!(out.contains("fastc verify"));
    assert!(!out.contains("<!--"), "comment markers leak: {out}");

    let o = fastc(dir.path(), &["guide", "--list"]);
    let names: Vec<String> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(names, fastc::guide::topic_names());
    for name in &names {
        let o = fastc(dir.path(), &["guide", name]);
        assert!(o.status.success(), "{name}: {}", text(&o));
        assert!(!o.stdout.is_empty());
    }

    let o = fastc(dir.path(), &["guide", "no-such-topic"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("topics: overview"), "{}", text(&o));
}

#[test]
fn new_writes_agent_files_and_installs_the_skill() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "demo"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("demo");
    for skill in [".claude/skills/fastc", ".agents/skills/fastc"] {
        for (rel, body) in fastc::guide::SKILL_FILES {
            let got = std::fs::read_to_string(root.join(skill).join(rel)).unwrap();
            assert_eq!(&got, body, "{skill}/{rel}");
        }
    }
    let agents = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
    let claude = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap();
    for f in [&agents, &claude] {
        assert!(f.contains("fastc guide"), "{f}");
        assert!(f.contains("fastc verify"), "{f}");
        assert!(f.contains("fastc spec approve"), "{f}");
        // Loaded on every turn: keep them short.
        assert!(f.len() < 2000, "{} bytes", f.len());
    }
    // Permissions are opt-in.
    assert!(!root.join(".claude/settings.json").exists());
    // The new project still builds and verifies.
    let o = fastc(&root, &["check"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn new_agent_file_flags() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "bare", "--no-agent-files"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("bare");
    assert!(root.join("AGENTS.md").exists());
    assert!(!root.join("CLAUDE.md").exists());
    assert!(!root.join(".claude").exists());
    assert!(!root.join(".agents").exists());

    let o = fastc(dir.path(), &["new", "perm", "--claude-permissions"]);
    assert!(o.status.success(), "{}", text(&o));
    let settings: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("perm/.claude/settings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        settings["permissions"]["allow"],
        serde_json::json!(["Bash(fastc *)"])
    );
    assert_eq!(
        settings["permissions"]["deny"],
        serde_json::json!(["Bash(fastc spec approve*)"])
    );

    // `fastc init` keeps an existing CLAUDE.md.
    let existing = dir.path().join("existing");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("CLAUDE.md"), "mine\n").unwrap();
    let o = fastc(&existing, &["init"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(
        std::fs::read_to_string(existing.join("CLAUDE.md")).unwrap(),
        "mine\n"
    );
    assert!(existing.join(".claude/skills/fastc/SKILL.md").exists());
}

#[test]
fn common_mistakes_get_the_fix_and_a_pointer_to_the_guide() {
    let dir = tempfile::tempdir().unwrap();
    let cases: &[(&str, &str)] = &[
        (
            "fn main() -> i32 {\n    let ok: bool = true;\n    return 0;\n}\n",
            "`ok` is a reserved word",
        ),
        (
            "fn main() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(mut_addr(v), 1);\n    return 0;\n}\n",
            "addrm(x)",
        ),
        (
            "fn main() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addr(v), 1);\n    return 0;\n}\n",
            "pass `addrm(x)` instead of `addr(x)`",
        ),
        (
            "fn main() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    return v[0];\n}\n",
            "vec::get(addr(v), i)",
        ),
        (
            "fn main() -> i32 {\n    let v: Vec[u8] = vec::new(0);\n    return 0;\n}\n",
            "vec::new(cast(u8, 0))",
        ),
        (
            "fn g(x: i32) -> i32 { return x; }\nfn main() -> i32 {\n    @assert(g(2) == 2);\n    return 0;\n}\n",
            "bind the call to a local first",
        ),
        (
            "fn f(n: i32) -> opt(i32) {\n    return none;\n}\nfn main() -> i32 { return 0; }\n",
            "none(i32)",
        ),
        (
            "fn main() -> i32 {\n    let i = 0;\n    i++;\n    return i;\n}\n",
            "i += 1",
        ),
        (
            "fn main() -> i32 {\n    let x = 1;\n    assert(x == 1);\n    return 0;\n}\n",
            "`@assert(x == 1);`",
        ),
        (
            "fn main() -> i32 {\n    printf(cstr(\"hi\"));\n    return 0;\n}\n",
            "io::println(cstr(\"text\"))",
        ),
    ];
    for (i, (src, fix)) in cases.iter().enumerate() {
        let file = format!("case{i}.fc");
        std::fs::write(dir.path().join(&file), src).unwrap();
        let o = fastc(dir.path(), &["check", &file]);
        assert_eq!(o.status.code(), Some(1), "{src}");
        let out = text(&o);
        // miette wraps help text: compare with whitespace collapsed.
        let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(flat.contains(fix), "case {i}: expected {fix:?} in\n{out}");
        // The last line names the guide topic to read (or the guide).
        assert!(
            out.contains("hint: read `fastc guide ")
                || out.contains("hint: new to fastC? `fastc guide`"),
            "{out}"
        );
        let o = fastc(dir.path(), &["check", &file, "--output-format", "json"]);
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        assert!(
            v["diagnostics"][0]["hint"].as_str().unwrap().contains(fix),
            "{v}"
        );
        assert!(v["hint"].as_str().unwrap().contains("fastc guide"), "{v}");
    }
}

#[test]
fn cflags_take_a_leading_hyphen() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "p"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("p");
    // Parsed as the value of --cflags, not as an unknown flag `-W`.
    let o = fastc(&root, &["build", "--cc", "--cflags", "-Wall"]);
    if have_cc() {
        assert!(o.status.success(), "{}", text(&o));
    } else {
        assert!(!text(&o).contains("unexpected argument"), "{}", text(&o));
    }
}

#[test]
fn verify_runs_every_step_and_reports_only_what_needs_action() {
    if !have_cc() || !z3_available() {
        eprintln!("skipping: needs cc and z3");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "p", "--no-agent-files"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("p");
    std::fs::write(
        root.join("src/main.fc"),
        r#"@requires(n <= 1000)
@ensures(result >= n)
fn bump(n: i32) -> i32 {
    return n + 1;
}

test "bumps" {
    let r = bump(2);
    @assert(r == 3);
}

fn main() -> i32 {
    return bump(1) - 2;
}
"#,
    )
    .unwrap();
    let o = fastc(&root, &["verify", "--level", "V3"]);
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    for line in [
        "check: ok",
        "V3 passes",
        "build: ok (V3)",
        "test: 1 passed, 0 failed",
        "run: exit 0",
        "verify: ok",
    ] {
        assert!(out.contains(line), "{line:?} missing in\n{out}");
    }

    // A disproved @ensures: the counterexample and suggestion, nothing more.
    std::fs::write(
        root.join("src/main.fc"),
        r#"@ensures(result > n)
fn bump(n: i32) -> i32 {
    return n;
}

fn main() -> i32 {
    return bump(1) - 1;
}
"#,
    )
    .unwrap();
    let o = fastc(&root, &["verify", "--output-format", "json"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["ok"], false);
    let steps = v["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "stops after prove: {v}");
    let item = &steps[1]["items"][0];
    assert_eq!(item["status"], "disproved");
    assert!(item.get("counterexample").is_some(), "{v}");
    assert!(item.get("reason").is_none(), "{v}");

    // A compile error: file relative to the project, with the fix.
    std::fs::write(
        root.join("src/main.fc"),
        "fn main() -> i32 {\n    let ok: bool = true;\n    return 0;\n}\n",
    )
    .unwrap();
    let o = fastc(&root, &["verify"]);
    let out = text(&o);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(
        out.contains("src/main.fc:2:9: expected identifier"),
        "{out}"
    );
    assert!(out.contains("reserved word"), "{out}");

    // A failing main, built with the sanitizers.
    std::fs::write(
        root.join("src/main.fc"),
        "fn main() -> i32 {\n    return 3;\n}\n",
    )
    .unwrap();
    // AddressSanitizer is not available with the Windows toolchains.
    let sanitize: &[&str] = if cfg!(windows) {
        &["verify"]
    } else {
        &["verify", "--sanitize"]
    };
    let o = fastc(&root, sanitize);
    let out = text(&o);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(out.contains("run: exit 3"), "{out}");
    assert!(out.contains("verify: failed at run"), "{out}");
    let o = fastc(&root, &["verify", "--no-run"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn verify_outside_a_project_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["verify"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("runs in a fastC project"), "{}", text(&o));
}

/// `fastc verify --sanitize` runs without LeakSanitizer unless the caller
/// set `ASAN_OPTIONS`: a `Vec` a `main` never releases is not a
/// memory-safety bug, and LeakSanitizer aborts every run under a
/// ptrace-based sandbox (agents then reran with `detect_leaks=0` by hand,
/// benchmarks/agent-tasks-hard). A heap overflow still fails the run.
#[test]
fn library_template_exports_add_and_verifies_at_v3() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "-t", "library", "mathlib"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("mathlib");
    let src = std::fs::read_to_string(root.join("src/lib.fc")).unwrap();
    assert!(src.contains("pub fn add("));
    let manifest = std::fs::read_to_string(root.join("fastc.toml")).unwrap();
    assert!(manifest.contains("fastc add json"));
    assert!(manifest.contains("--path packages/json"));
    if z3_available() {
        let o = fastc(&root, &["verify", "--level", "V3"]);
        assert!(o.status.success(), "{}", text(&o));
    }
}

#[test]
fn syntax_guide_verifies_and_runs_at_v3() {
    if !have_cc() || !z3_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "demo"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("demo");
    let guide = fastc::guide::topic("syntax").unwrap();
    let (_, block) = guide.split_once("```fastc\n").unwrap();
    let (src, _) = block.split_once("```").unwrap();
    std::fs::write(root.join("src/main.fc"), src).unwrap();
    let o = fastc(&root, &["verify", "--level", "V3"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn plan_without_specs_points_to_setup() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "demo"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(&dir.path().join("demo"), &["plan"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("fastc new --specs"), "{}", text(&o));
    assert!(text(&o).contains("/language/spec-files/"), "{}", text(&o));
}

#[test]
fn verify_sanitize_ignores_leaks_unless_asked() {
    if !have_cc() || cfg!(windows) || cfg!(target_os = "macos") {
        eprintln!("skipping: needs cc with LeakSanitizer");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "leaky", "--no-agent-files"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("leaky");
    std::fs::write(
        root.join("src/main.fc"),
        "fn main() -> i32 {\n    let v: Vec[u8] = vec::new(cast(u8, 0));\n    vec::push(addrm(v), 1);\n    return cast(i32, vec::get(addr(v), 0)) - 1;\n}\n",
    )
    .unwrap();
    let run = |asan: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
        cmd.args(["verify", "--sanitize"])
            .current_dir(&root)
            .env("NO_COLOR", "1")
            .env_remove("ASAN_OPTIONS");
        if let Some(a) = asan {
            cmd.env("ASAN_OPTIONS", a);
        }
        cmd.output().unwrap()
    };
    let o = run(None);
    assert!(o.status.success(), "{}", text(&o));
    // Asked for: the leak is reported.
    let o = run(Some("detect_leaks=1"));
    let out = text(&o);
    if out.contains("LeakSanitizer does not work under ptrace") {
        eprintln!("skipping the detect_leaks=1 half: running under ptrace");
        return;
    }
    assert!(!o.status.success(), "{out}");
    assert!(out.contains("LeakSanitizer"), "{out}");
}

#[test]
fn verify_runs_cached_binary_and_forwards_main_args() {
    if !have_cc() || !z3_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "cached", "--no-agent-files"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("cached");
    let main = root.join("src/main.fc");
    for args in [
        &["verify", "--level", "V3"][..],
        &["verify", "--level", "V2"],
    ] {
        let o = fastc(&root, args);
        assert!(
            o.status.success() && text(&o).contains("run: exit 0"),
            "{}",
            text(&o)
        );
    }
    let source = std::fs::read_to_string(&main).unwrap();
    std::fs::write(&main, format!("{source}\n// comment only\n")).unwrap();
    let o = fastc(&root, &["verify"]);
    assert!(
        o.status.success() && text(&o).contains("run: exit 0"),
        "{}",
        text(&o)
    );

    std::fs::write(
        main,
        "fn main() -> i32 { if (cli::count() == 3) { return 0; } return 1; }\n",
    )
    .unwrap();
    for args in [
        &["verify", "--", "--flag", "two words"][..],
        &["run", "--level", "V2", "--", "--flag", "two words"],
    ] {
        let o = fastc(&root, args);
        assert!(o.status.success(), "{}", text(&o));
    }
}

#[test]
fn fmt_and_fix_default_to_project_sources_from_subdirectories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let nested = root.join("src/sub");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        root.join("fastc.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let files = [root.join("src/main.fc"), nested.join("more.fc")];
    let outside = root.join("ignored.fc");
    let raw = "fn f()->i32{return 0;}\n";
    std::fs::write(&outside, raw).unwrap();
    for cmd in ["fmt", "fix"] {
        for file in &files {
            std::fs::write(file, raw).unwrap();
        }
        assert!(!fastc(&nested, &["fmt", "--check"]).status.success());
        let o = fastc(&nested, &[cmd]);
        assert!(o.status.success(), "{}", text(&o));
        for file in &files {
            assert_ne!(std::fs::read_to_string(file).unwrap(), raw);
        }
        assert!(fastc(&nested, &["fmt", "--check"]).status.success());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), raw);
    }
    if z3_available() {
        let o = fastc(
            &nested,
            &["fix", "--v3", "--write", "--output-format", "json"],
        );
        assert!(o.status.success(), "{}", text(&o));
        let reports: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(reports.as_array().unwrap().len(), 2);
    }
}
