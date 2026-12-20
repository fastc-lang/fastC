//! The verify-a-parser tutorial (#76) must stay true.
//!
//! `documentation/docs/examples/verify-a-parser.md` walks the files in
//! `examples/tutorials/verify_parser/` from runtime checks to V3. This
//! test re-runs what the page shows:
//!
//! - Every ```text block on the page that starts with `$ ` is a
//!   transcript: each `$ command` line is run with `sh -c` in a copy of
//!   the example directory (with this build's `fastc` first on PATH),
//!   and the lines up to the next `$ ` must equal its stdout followed by
//!   its stderr. `$ echo $?` prints the previous command's exit status.
//! - Every ```fastc block on the page is a verbatim excerpt of a step
//!   file, so the page and the files can't drift apart.
//! - Each step's `fastc prove --output-format json` summary (statuses,
//!   tiers and safety checks, not counterexamples) equals
//!   `expected/<step>.json`.
//! - The final step passes at V3, and the only traps left in its
//!   parser functions are the two slice bounds checks.
//!
//! Without `z3` on PATH, transcripts that prove, mutate or build the V3
//! step are skipped. Set `FASTC_BLESS=1` to rewrite the transcripts and
//! the expected files from real runs.

#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const STEPS: &[&str] = &[
    "step1_runtime",
    "step2_prove",
    "step3a_bound",
    "step3_requires",
    "step4_loops",
    "step5_mutate",
    "step6_v3",
];

const PAGE: &str = "documentation/docs/examples/verify-a-parser.md";
const DIR: &str = "examples/tutorials/verify_parser";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn on_path(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn bless() -> bool {
    std::env::var_os("FASTC_BLESS").is_some()
}

/// A copy of the example directory, and a PATH with this `fastc` first.
fn workdir() -> (tempfile::TempDir, String) {
    let tmp = tempfile::tempdir().unwrap();
    for e in std::fs::read_dir(repo_root().join(DIR)).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "fc") {
            std::fs::copy(&p, tmp.path().join(p.file_name().unwrap())).unwrap();
        }
    }
    let bin = Path::new(env!("CARGO_BIN_EXE_fastc")).parent().unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    (tmp, path)
}

/// Run one transcript command; return (output, exit status).
fn run(cmd: &str, dir: &Path, path: &str, last: i32) -> (String, i32) {
    if cmd == "echo $?" {
        return (format!("{last}\n"), 0);
    }
    // `exec` a single program, so that the shell doesn't add its own
    // "Aborted" line when the program stops on a trap.
    let simple = !cmd.contains(['|', '&', ';', '>']);
    let script = if simple {
        format!("exec {cmd}")
    } else {
        cmd.to_string()
    };
    let out = Command::new("sh")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .env("PATH", path)
        .env("NO_COLOR", "1")
        .output()
        .expect("run sh");
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    let status = out
        .status
        .code()
        .or_else(|| out.status.signal().map(|n| 128 + n))
        .unwrap_or(-1);
    (s, status)
}

/// Counterexamples (and the repairs derived from them) may differ
/// between Z3 versions; everything else must match exactly.
fn without_models(s: &str) -> String {
    s.lines()
        .map(|l| {
            for key in ["DISPROVED", "counterexample", "help: add `@requires"] {
                if let Some(i) = l.find(key) {
                    return l[..i + key.len()].to_string();
                }
            }
            l.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn needs_z3(cmd: &str) -> bool {
    cmd.contains("fastc prove") || cmd.contains("fastc mutate") || cmd.contains("step6")
}

#[test]
fn transcripts_match_real_runs() {
    if !on_path("cc") {
        eprintln!("note: no cc on PATH; skipping the tutorial transcripts");
        return;
    }
    let z3 = on_path("z3");
    let page_path = repo_root().join(PAGE);
    let page = std::fs::read_to_string(&page_path).unwrap();
    let (tmp, path) = workdir();
    let lines: Vec<&str> = page.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut failures = Vec::new();
    let mut transcripts = 0;
    let mut i = 0;
    while i < lines.len() {
        out.push(lines[i].to_string());
        let starts =
            lines[i].trim() == "```text" && lines.get(i + 1).is_some_and(|l| l.starts_with("$ "));
        i += 1;
        if !starts {
            continue;
        }
        transcripts += 1;
        let mut last = 0;
        // Once a command is skipped, so is the rest of its transcript.
        let mut skipping = false;
        while i < lines.len() && lines[i].trim() != "```" {
            let cmd = lines[i]
                .strip_prefix("$ ")
                .expect("command line")
                .to_string();
            let line_no = i + 1;
            out.push(lines[i].to_string());
            i += 1;
            let mut want = String::new();
            while i < lines.len() && lines[i].trim() != "```" && !lines[i].starts_with("$ ") {
                want.push_str(lines[i]);
                want.push('\n');
                i += 1;
            }
            skipping |= needs_z3(&cmd) && !z3;
            if skipping {
                out.push(want.trim_end_matches('\n').to_string());
                continue;
            }
            let (got, status) = run(&cmd, tmp.path(), &path, last);
            last = status;
            let got = got.trim_end().to_string();
            if !got.is_empty() {
                out.push(got.clone());
            }
            let want = want.trim_end();
            if got != want && without_models(&got) != without_models(want) {
                failures.push(format!(
                    "{PAGE}:{line_no}: `{cmd}`\n--- page ---\n{want}\n--- actual ---\n{got}"
                ));
            }
        }
    }
    assert!(transcripts >= 8, "only {transcripts} transcripts on {PAGE}");
    if bless() {
        let mut s = out.join("\n");
        s.push('\n');
        std::fs::write(&page_path, s).unwrap();
        return;
    }
    assert!(
        failures.is_empty(),
        "{} transcripts differ (FASTC_BLESS=1 rewrites them from real runs):\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn page_code_is_excerpted_from_the_step_files() {
    let page = std::fs::read_to_string(repo_root().join(PAGE)).unwrap();
    let files: Vec<String> = STEPS
        .iter()
        .map(|s| std::fs::read_to_string(repo_root().join(DIR).join(format!("{s}.fc"))).unwrap())
        .collect();
    let mut blocks = 0;
    let mut rest = page.as_str();
    while let Some(start) = rest.find("```fastc\n") {
        let body = &rest[start + "```fastc\n".len()..];
        let end = body.find("```").expect("closed fence");
        let code = &body[..end];
        blocks += 1;
        assert!(
            files.iter().any(|f| f.contains(code)),
            "this block on {PAGE} is not an excerpt of any step file:\n{code}"
        );
        rest = &body[end..];
    }
    assert!(blocks >= 4, "only {blocks} fastc blocks on {PAGE}");
}

/// The stable part of a `fastc prove --output-format json` report.
fn summary(report: &str) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(report).expect("prove json");
    let keep = |o: &serde_json::Value, keys: &[&str]| {
        let mut m = serde_json::Map::new();
        for k in keys {
            if let Some(x) = o.get(*k) {
                m.insert((*k).to_string(), x.clone());
            }
        }
        serde_json::Value::Object(m)
    };
    let list = |key: &str, keys: &[&str]| -> serde_json::Value {
        v[key]
            .as_array()
            .map(|a| a.iter().map(|o| keep(o, keys)).collect())
            .unwrap_or_default()
    };
    serde_json::json!({
        "proven": v["proven"],
        "runtime": v["runtime"],
        "unknown": v["unknown"],
        "disproved": v["disproved"],
        "tiers": v["tiers"],
        "safety_checks": v["safety_checks"],
        "passes": v["verdict"]["passes"],
        "obligations": list(
            "obligations",
            &["id", "function", "clause", "status", "tier", "runtime_check"]
        ),
        "checks": list("checks", &["function", "kind", "goal", "status", "check_removed"]),
    })
}

#[test]
fn prove_summaries_match_expected() {
    if !on_path("z3") {
        eprintln!("note: z3 not on PATH; skipping the prove summaries");
        return;
    }
    let (tmp, path) = workdir();
    let mut failures = Vec::new();
    for step in STEPS {
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(["prove", "--output-format", "json", &format!("{step}.fc")])
            .current_dir(tmp.path())
            .env("PATH", &path)
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&out.stdout);
        let got = serde_json::to_string_pretty(&summary(&report)).unwrap() + "\n";
        let file = repo_root()
            .join(DIR)
            .join("expected")
            .join(format!("{step}.json"));
        if bless() {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, &got).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&file)
            .unwrap_or_else(|_| panic!("missing {}; run with FASTC_BLESS=1", file.display()));
        if got != want {
            failures.push(format!(
                "{step}:\n--- expected ---\n{want}\n--- actual ---\n{got}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "prove summaries differ (FASTC_BLESS=1 rewrites them):\n\n{}",
        failures.join("\n\n")
    );
}

/// The body of the C function `name` in `c`.
fn c_body<'a>(c: &'a str, name: &str) -> &'a str {
    let start = c
        .lines()
        .position(|l| l.contains(&format!(" {name}(")) && l.ends_with('{'))
        .unwrap_or_else(|| panic!("no definition of {name}"));
    let from = c.lines().take(start).map(|l| l.len() + 1).sum::<usize>();
    let rest = &c[from..];
    &rest[..rest.find("\n}\n").expect("end of function") + 3]
}

#[test]
fn final_step_is_v3_with_only_slice_bounds_checks_left() {
    if !on_path("z3") {
        eprintln!("note: z3 not on PATH; skipping the V3 step");
        return;
    }
    let (tmp, path) = workdir();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile", "step6_v3.fc", "-o", "step6_v3.c"])
        .current_dir(tmp.path())
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "step6_v3.fc must build at V3:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = std::fs::read_to_string(tmp.path().join("step6_v3.c")).unwrap();
    let mut traps = 0;
    for f in ["push_digit", "parse_port", "find_eq", "port_setting"] {
        let body = c_body(&c, f);
        assert!(
            !body.contains("fc_contract_fail"),
            "{f} kept a contract check:\n{body}"
        );
        let lines: Vec<&str> = body.lines().collect();
        for (k, l) in lines.iter().enumerate() {
            if l.contains("fc_trap") {
                traps += 1;
                assert!(
                    lines[k - 1].contains("if (i >= s.len) {"),
                    "{f}: a trap other than a slice bounds check:\n{body}"
                );
            }
        }
    }
    assert_eq!(traps, 2, "expected the two slice bounds checks:\n{c}");
}
