//! Every fastC code block in the guide pages must do what the page says.
//!
//! This is a first step towards issue #78 (a doc-example check for the
//! whole site): it covers the guide pages listed in `PAGES` only.
//!
//! A block is a fence whose info string is exactly `fastc`. By default
//! it must compile with `fastc compile`, and when a C compiler is on
//! PATH the generated C must build with `-std=c11 -Wall -Werror`.
//!
//! An HTML comment on the line before the fence changes that. It holds
//! space-separated markers:
//!
//! - `<!-- doc-test: expect-error -->`: `fastc compile` must reject it.
//! - `<!-- doc-test: expect-cc-error -->`: fastC accepts it, but the C
//!   compiler must reject the generated C.
//! - `<!-- doc-test: verdicts -->`: compile with `--prove`; the next
//!   `text` fence must list the discharge verdicts, one obligation per
//!   line, as `function clause[index] status [tier]`. Checked only when
//!   `z3` is on PATH.
//! - `<!-- doc-test: run-stderr -->`: build and run the program; the
//!   next `text` fence (after the verdicts fence, if any) must equal
//!   what it writes to stderr. Checked only when a C compiler is found.
//!
//! The convention is documented in `documentation/docs/language/contracts-cookbook.md`.

use std::path::{Path, PathBuf};
use std::process::Command;

const PAGES: &[&str] = &[
    "documentation/docs/language/contracts-cookbook.md",
    "documentation/docs/examples/porting-c-utility.md",
    "documentation/docs/language/capability-audit.md",
    "documentation/docs/language/refinements.md",
    "documentation/docs/language/results.md",
    "documentation/docs/language/optionals.md",
    "documentation/docs/language/control-flow.md",
];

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

#[derive(Debug, Default)]
struct Block {
    page: String,
    line: usize,
    code: String,
    expect_error: bool,
    expect_cc_error: bool,
    verdicts: Option<String>,
    stderr: Option<String>,
}

/// Fences in `src`: (info string, first line number, body).
fn fences(src: &str) -> Vec<(String, usize, String, Option<String>)> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_start();
        if let Some(info) = line.strip_prefix("```") {
            let info = info.trim().to_string();
            let start = i + 1;
            let mut body = String::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                body.push_str(lines[i]);
                body.push('\n');
                i += 1;
            }
            let marker = start
                .checked_sub(2)
                .map(|j| lines[j].trim())
                .and_then(|l| l.strip_prefix("<!-- doc-test:"))
                .and_then(|l| l.strip_suffix("-->"))
                .map(|l| l.trim().to_string());
            out.push((info, start, body, marker));
        }
        i += 1;
    }
    out
}

fn blocks() -> Vec<Block> {
    let root = repo_root();
    let mut out = Vec::new();
    for page in PAGES {
        let src =
            std::fs::read_to_string(root.join(page)).unwrap_or_else(|e| panic!("read {page}: {e}"));
        let fences = fences(&src);
        let mut found = 0;
        for (k, (info, line, body, marker)) in fences.iter().enumerate() {
            if info != "fastc" {
                continue;
            }
            found += 1;
            let markers: Vec<&str> = marker
                .as_deref()
                .map(|m| m.split_whitespace().collect())
                .unwrap_or_default();
            for m in &markers {
                assert!(
                    matches!(
                        *m,
                        "expect-error" | "expect-cc-error" | "verdicts" | "run-stderr"
                    ),
                    "{page}:{line}: unknown doc-test marker `{m}`"
                );
            }
            // Expected outputs come from the following `text` fences.
            let mut texts = fences[k + 1..]
                .iter()
                .take_while(|(i, ..)| i != "fastc")
                .filter(|(i, ..)| i == "text")
                .map(|(_, _, b, _)| b.trim_end().to_string());
            let verdicts = markers.contains(&"verdicts").then(|| {
                texts
                    .next()
                    .unwrap_or_else(|| panic!("{page}:{line}: `verdicts` needs a text fence"))
            });
            let stderr = markers.contains(&"run-stderr").then(|| {
                texts
                    .next()
                    .unwrap_or_else(|| panic!("{page}:{line}: `run-stderr` needs a text fence"))
            });
            out.push(Block {
                page: page.to_string(),
                line: *line,
                code: body.clone(),
                expect_error: markers.contains(&"expect-error"),
                expect_cc_error: markers.contains(&"expect-cc-error"),
                verdicts,
                stderr,
            });
        }
        // Guard against the extractor silently matching nothing.
        assert!(found > 0, "{page}: no fastc blocks found");
    }
    out
}

fn verdict_lines(report: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(report).expect("discharge.json");
    let mut lines = Vec::new();
    for ob in v["obligations"].as_array().expect("obligations") {
        let mut line = format!(
            "{} {}[{}] {}",
            ob["function"].as_str().unwrap_or("?"),
            ob["clause"].as_str().unwrap_or("?"),
            ob["index"],
            ob["status"].as_str().unwrap_or("?"),
        );
        if let Some(tier) = ob["tier"].as_str() {
            line.push(' ');
            line.push_str(tier);
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// Check one block; return a failure description, if any.
fn check(b: &Block, work: &Path, cc: Option<&str>, z3: bool) -> Option<String> {
    let at = format!("{}:{}", b.page, b.line);
    let src = work.join("main.fc");
    std::fs::write(&src, &b.code).unwrap();
    let c_file = work.join("main.c");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(work)
        .args(["compile", "main.fc", "-o", "main.c"]);
    let prove = b.verdicts.is_some() && z3;
    if prove {
        cmd.args(["--prove", "--discharge-output=discharge.json"]);
    }
    let out = cmd.output().expect("run fastc");
    let accepted = out.status.success();
    if b.expect_error {
        return accepted.then(|| format!("{at}: marked expect-error but fastc accepted it"));
    }
    if !accepted {
        return Some(format!(
            "{at}: fastc rejected the block:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    if prove {
        let report = std::fs::read_to_string(work.join("discharge.json")).unwrap();
        let got = verdict_lines(&report);
        let want = b.verdicts.as_deref().unwrap_or_default();
        if got != want {
            return Some(format!(
                "{at}: discharge verdicts differ\n--- page ---\n{want}\n--- actual ---\n{got}"
            ));
        }
    }
    let cc = cc?;
    let exe = work.join("main");
    let built = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Werror"])
        .arg(&c_file)
        .arg("-o")
        .arg(&exe)
        .arg("-lm")
        .output()
        .expect("run C compiler");
    if b.expect_cc_error {
        return built
            .status
            .success()
            .then(|| format!("{at}: marked expect-cc-error but {cc} accepted the C"));
    }
    if !built.status.success() {
        return Some(format!(
            "{at}: {cc} rejected the generated C:\n{}",
            String::from_utf8_lossy(&built.stderr)
        ));
    }
    if let Some(want) = &b.stderr {
        let run = Command::new(&exe)
            .current_dir(work)
            .output()
            .expect("run program");
        let got = String::from_utf8_lossy(&run.stderr);
        if got.trim_end() != want {
            return Some(format!(
                "{at}: stderr differs\n--- page ---\n{want}\n--- actual ---\n{got}"
            ));
        }
    }
    None
}

#[test]
fn guide_code_blocks_compile() {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| on_path(c));
    let z3 = on_path("z3");
    if cc.is_none() {
        eprintln!("note: no C compiler on PATH; checking fastc acceptance only");
    }
    if !z3 {
        eprintln!("note: z3 not on PATH; discharge verdicts are not checked");
    }
    let all = blocks();
    let mut failures = Vec::new();
    for (i, b) in all.iter().enumerate() {
        let work = tempfile::tempdir().unwrap();
        let dir = work.path().join(format!("block{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(f) = check(b, &dir, cc, z3) {
            failures.push(f);
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} guide blocks failed:\n\n{}",
        failures.len(),
        all.len(),
        failures.join("\n\n")
    );
}
