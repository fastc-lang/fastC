//! Every fastC code block in the documentation must do what the page
//! says (#78).
//!
//! Every `.md` file under `documentation/docs/` and `docs/` is scanned.
//! A block is a fence whose info string is exactly `fastc`. By default
//! it must compile with `fastc compile`, and when a C compiler is on
//! PATH the generated C must build with `-std=c11 -Wall -Werror` (and
//! link, when the block has a `main`).
//!
//! An HTML comment on the line before the fence changes that. It holds
//! space-separated markers; a marker's argument is a double-quoted
//! string that follows it:
//!
//! - `<!-- doc-test: expect-error "text" -->`: `fastc compile` must
//!   reject the block, and its diagnostic must contain `text`
//!   (whitespace is normalised before comparing).
//! - `<!-- doc-test: expect-cc-error -->`: fastC accepts it, but the C
//!   compiler must reject the generated C.
//! - `<!-- doc-test: stack -->`: compile normally on hosts that can
//!   measure stack frames; elsewhere require the unsupported-host error.
//! - `<!-- doc-test: fragment -->`: the block is a sequence of
//!   statements. It is compiled as the body of
//!   `fn main() -> i32 { ... return 0; }`; leading `use` lines stay at
//!   the top level.
//! - `<!-- doc-test: level "V3" -->`: compile with `--level V3`.
//! - `<!-- doc-test: spec "math" -->` (before a fence of any language):
//!   the fence holds spec-file source; it is appended to `specs/math.fcs`
//!   for the page's `project` blocks.
//! - `<!-- doc-test: project -->`: compile the block as `src/main.fc`
//!   of a minimal project (`fastc.toml` plus every `spec` fence on the
//!   page), so `@implements` binds.
//! - `<!-- doc-test: file "src/util.fc" -->` (before a fence of any
//!   language): like `spec`, for any file of the page's project, e.g. a
//!   module that `mod util;` in a `project` block loads.
//! - `<!-- doc-test: verdicts -->`: compile with `--prove`; the next
//!   `text` fence must list the discharge verdicts, one obligation per
//!   line, as `function clause[index] status [tier]`. Checked only when
//!   `z3` is on PATH.
//! - `<!-- doc-test: tests -->`: also run `fastc test` on the block
//!   (since 1.5); it must find at least one test, and every test must
//!   pass. Checked only when a C compiler is found.
//! - `<!-- doc-test: run-stdout -->` / `<!-- doc-test: run-stderr -->`:
//!   build and run the program; the next `text` fence (after the
//!   verdicts fence, if any; stdout before stderr) must equal what it
//!   writes there. Checked only when a C compiler is found.
//!
//! fastC code must not hide in another fence: a ```c or
//! unlabelled fence with a line that looks like fastC (`fn f(`, `let x:`,
//! `let x =`, `@requires(`) is an error. Generated C, shell sessions
//! and grammar sketches use `c`, `bash` and `text`.
//!
//! The convention is documented in `documentation/docs/language/contracts-cookbook.md`
//! (section "How this page is tested").

use std::path::{Path, PathBuf};
use std::process::Command;

/// Directories scanned for `.md` files, relative to the repository root.
const ROOTS: &[&str] = &["documentation/docs", "docs"];

/// Fence languages that must not contain fastC code.
const NOT_FASTC: &[&str] = &["c", "", "fc"];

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
    expect_error: Option<String>,
    expect_cc_error: bool,
    fragment: bool,
    /// Compile inside a minimal project holding the page's `file` and
    /// `spec` fences (path relative to the project root, contents).
    project: Option<Vec<(String, String)>>,
    level: Option<String>,
    verdicts: Option<String>,
    stdout: Option<String>,
    stderr: Option<String>,
    /// Run `fastc test`; every test must pass.
    tests: bool,
}

struct Fence {
    info: String,
    line: usize,
    body: String,
    marker: Option<String>,
}

/// Fences in `src`, with the `doc-test` marker on the line before each.
fn fences(src: &str) -> Vec<Fence> {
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
            out.push(Fence {
                info,
                line: start,
                body,
                marker,
            });
        }
        i += 1;
    }
    out
}

/// Split a marker into words; a double-quoted string is one word, kept
/// with its opening quote so it can't be mistaken for a marker name.
fn marker_words(m: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = m.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let s: String = chars.by_ref().take_while(|&c| c != '"').collect();
            out.push(format!("\"{s}"));
        } else {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                s.push(c);
                chars.next();
            }
            out.push(s);
        }
    }
    out
}

/// Does this line look like fastC rather than C, Rust or prose?
fn looks_like_fastc(line: &str) -> bool {
    let l = line.trim_start();
    let ident_then = |rest: &str, next: char| {
        let n = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        n > 0 && rest[n..].starts_with(next)
    };
    let fn_sig = |rest: &str| ident_then(rest, '(');
    l.strip_prefix("fn ").is_some_and(fn_sig)
        || l.strip_prefix("pub fn ").is_some_and(fn_sig)
        || l.strip_prefix("let ")
            .is_some_and(|r| ident_then(r, ':') || ident_then(r, ' '))
        || l.starts_with("@requires(")
        || l.starts_with("@ensures(")
}

fn md_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            md_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            out.push(p);
        }
    }
}

/// The quoted argument after marker `name`.
fn quoted(arg: Option<&String>, at: &str, name: &str, lint: &mut Vec<String>) -> String {
    match arg {
        Some(s) if s.starts_with('"') => s[1..].to_string(),
        _ => {
            lint.push(format!("{at}: marker `{name}` needs a \"quoted\" argument"));
            String::new()
        }
    }
}

/// All fastC blocks, plus lint failures for fastC code in other fences.
fn blocks() -> (Vec<Block>, Vec<String>) {
    let root = repo_root();
    let mut files = Vec::new();
    for r in ROOTS {
        md_files(&root.join(r), &mut files);
    }
    // `DOC_TEST_PAGES=language/types` checks only pages whose path
    // contains that text (a debugging aid; CI checks every page).
    let only = std::env::var("DOC_TEST_PAGES").ok();
    let mut out = Vec::new();
    let mut lint = Vec::new();
    for path in files {
        let page = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if only.as_deref().is_some_and(|o| !page.contains(o)) {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {page}: {e}"));
        let fences = fences(&src);
        // Project files declared on this page, appended in order per file.
        let mut specs: Vec<(String, String)> = Vec::new();
        let is_file = |f: &Fence| {
            f.marker
                .as_deref()
                .is_some_and(|m| m.starts_with("spec ") || m.starts_with("file "))
        };
        for f in fences.iter().filter(|f| is_file(f)) {
            let words = f.marker.as_deref().map(marker_words).unwrap_or_default();
            let at = format!("{page}:{}", f.line);
            let arg = quoted(words.get(1), &at, &words[0], &mut lint);
            let name = if words[0] == "spec" {
                format!("specs/{arg}.fcs")
            } else {
                arg
            };
            {
                match specs.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, body)) => body.push_str(&f.body),
                    None => specs.push((name, f.body.clone())),
                }
            }
        }
        for (k, f) in fences.iter().enumerate() {
            let at = format!("{page}:{}", f.line);
            let is_spec = is_file(f);
            if f.info != "fastc" || is_spec {
                if NOT_FASTC.contains(&f.info.as_str()) && f.body.lines().any(looks_like_fastc) {
                    lint.push(format!(
                        "{at}: fastC code in a ```{} fence; fence it as ```fastc \
                         (and make it compile, or mark it; see doc_guides.rs)",
                        f.info
                    ));
                }
                if f.marker.is_some() && !is_spec {
                    lint.push(format!(
                        "{at}: doc-test marker before a ```{} fence",
                        f.info
                    ));
                }
                continue;
            }
            let words = f.marker.as_deref().map(marker_words).unwrap_or_default();
            let mut b = Block {
                page: page.clone(),
                line: f.line,
                code: f.body.clone(),
                ..Block::default()
            };
            let (mut verdicts, mut run_out, mut run_err) = (false, false, false);
            let mut w = words.iter();
            while let Some(m) = w.next() {
                match m.as_str() {
                    "expect-error" => b.expect_error = Some(quoted(w.next(), &at, m, &mut lint)),
                    "expect-cc-error" => b.expect_cc_error = true,
                    "stack" => {
                        if !cfg!(all(
                            target_arch = "x86_64",
                            any(target_os = "linux", windows)
                        )) {
                            b.expect_error = Some("stack analysis requires x86-64".into());
                        }
                    }
                    "fragment" => b.fragment = true,
                    "project" => b.project = Some(specs.clone()),
                    "level" => b.level = Some(quoted(w.next(), &at, m, &mut lint)),
                    "verdicts" => verdicts = true,
                    "run-stdout" => run_out = true,
                    "run-stderr" => run_err = true,
                    "tests" => b.tests = true,
                    other => lint.push(format!("{at}: unknown doc-test marker `{other}`")),
                }
            }
            // Expected outputs come from the following `text` fences.
            let mut texts = fences[k + 1..]
                .iter()
                .take_while(|g| g.info != "fastc")
                .filter(|g| g.info == "text")
                .map(|g| g.body.trim_end().to_string());
            let mut next = |what: &str| {
                texts.next().unwrap_or_else(|| {
                    lint.push(format!("{at}: `{what}` needs a text fence"));
                    String::new()
                })
            };
            b.verdicts = verdicts.then(|| next("verdicts"));
            b.stdout = run_out.then(|| next("run-stdout"));
            b.stderr = run_err.then(|| next("run-stderr"));
            out.push(b);
        }
    }
    (out, lint)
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

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The source actually compiled for a block.
fn source(b: &Block) -> String {
    if !b.fragment {
        return b.code.clone();
    }
    let mut uses = String::new();
    let mut body = String::new();
    let mut in_uses = true;
    for l in b.code.lines() {
        if in_uses && (l.trim_start().starts_with("use ") || l.trim().is_empty()) {
            uses.push_str(l);
            uses.push('\n');
        } else {
            in_uses = false;
            body.push_str("    ");
            body.push_str(l);
            body.push('\n');
        }
    }
    format!("{uses}fn main() -> i32 {{\n{body}    return 0;\n}}\n")
}

/// Check one block; return a failure description, if any.
fn check(b: &Block, work: &Path, cc: Option<&str>, z3: bool) -> Option<String> {
    let at = format!("{}:{}", b.page, b.line);
    let code = source(b);
    let input = match &b.project {
        Some(specs) => {
            std::fs::write(
                work.join("fastc.toml"),
                "[package]\nname = \"doc\"\nversion = \"0.1.0\"\n",
            )
            .unwrap();
            for (name, body) in specs {
                let path = work.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, body).unwrap();
            }
            std::fs::create_dir_all(work.join("src")).unwrap();
            "src/main.fc"
        }
        None => "main.fc",
    };
    std::fs::write(work.join(input), &code).unwrap();
    let c_file = work.join("main.c");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(work)
        .env("NO_COLOR", "1")
        .args(["compile", input, "-o", "main.c"]);
    match b.level.as_deref() {
        // V3 needs Z3 unless the syntactic tier proves everything;
        // without it, only check that the block is accepted at V2.
        Some("V3") if !z3 => {
            cmd.args(["--level", "V2"]);
        }
        Some(level) => {
            cmd.args(["--level", level]);
        }
        None => {}
    }
    let prove = b.verdicts.is_some() && z3;
    if prove {
        cmd.args(["--prove", "--discharge-output=discharge.json"]);
    }
    let out = cmd.output().expect("run fastc");
    let accepted = out.status.success();
    if let Some(want) = &b.expect_error {
        if accepted {
            return Some(format!(
                "{at}: expected `{want}` but fastc accepted the block"
            ));
        }
        let got = squash(&String::from_utf8_lossy(&out.stderr));
        return (!got.contains(&squash(want)))
            .then(|| format!("{at}: expected a diagnostic containing `{want}`, got:\n{got}"));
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
    if b.tests
        && let Some(failure) = run_tests(b, work, input, cc, z3)
    {
        return Some(failure);
    }
    let has_main = code.lines().any(|l| l.trim_start().starts_with("fn main("));
    let exe = work.join("main");
    let mut cc_cmd = Command::new(cc);
    cc_cmd.args(["-std=c11", "-Wall", "-Werror"]).arg(&c_file);
    if has_main {
        cc_cmd.arg("-o").arg(&exe);
        // The MSVC CRT includes math; clang targeting it cannot link m.lib.
        if !cfg!(target_env = "msvc") {
            cc_cmd.arg("-lm");
        }
    } else {
        cc_cmd.arg("-c").arg("-o").arg(work.join("main.o"));
    }
    let built = cc_cmd.output().expect("run C compiler");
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
    if b.stdout.is_none() && b.stderr.is_none() {
        return None;
    }
    if !has_main {
        return Some(format!("{at}: run-stdout/run-stderr needs a `fn main`"));
    }
    let run = Command::new(&exe)
        .current_dir(work)
        .output()
        .expect("run program");
    for (want, got, what) in [
        (&b.stdout, &run.stdout, "stdout"),
        (&b.stderr, &run.stderr, "stderr"),
    ] {
        let Some(want) = want else { continue };
        let got = String::from_utf8_lossy(got);
        if got.trim_end() != want {
            return Some(format!(
                "{at}: {what} differs\n--- page ---\n{want}\n--- actual ---\n{got}"
            ));
        }
    }
    None
}

/// `fastc test` on a block marked `tests`: at least one test, all passing.
fn run_tests(b: &Block, work: &Path, input: &str, cc: &str, z3: bool) -> Option<String> {
    let at = format!("{}:{}", b.page, b.line);
    if !z3 && b.code.contains("@verify(V3)") {
        // V3 needs Z3; the block was still compiled above.
        return None;
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(work).env("NO_COLOR", "1").args([
        "test",
        input,
        "--compiler",
        cc,
        "--output-format",
        "json",
    ]);
    match b.level.as_deref() {
        Some("V3") if !z3 => {}
        Some(level) => {
            cmd.args(["--level", level]);
        }
        None => {}
    }
    let out = cmd.output().expect("run fastc test");
    let report: serde_json::Value = match serde_json::from_slice(&out.stdout) {
        Ok(v) => v,
        Err(_) => {
            return Some(format!(
                "{at}: fastc test printed no report:\n{}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    };
    let ran = report["summary"]["selected"].as_u64().unwrap_or(0);
    (!out.status.success() || ran == 0).then(|| {
        format!(
            "{at}: marked `tests`, but fastc test did not pass ({ran} test(s) run):\n{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        )
    })
}

#[test]
fn doc_code_blocks_compile() {
    // `CC` picks the C compiler (e.g. CC=clang to check what macOS CI sees).
    let env_cc = std::env::var("CC").ok().filter(|c| on_path(c));
    let cc = env_cc
        .as_deref()
        .or_else(|| ["cc", "gcc", "clang"].into_iter().find(|c| on_path(c)));
    let z3 = on_path("z3");
    if cc.is_none() {
        eprintln!("note: no C compiler on PATH; checking fastc acceptance only");
    }
    if !z3 {
        eprintln!("note: z3 not on PATH; discharge verdicts are not checked");
    }
    let (all, mut failures) = blocks();
    // Guard against the extractor silently matching nothing.
    if std::env::var_os("DOC_TEST_PAGES").is_none() {
        assert!(all.len() > 100, "only {} fastc blocks found", all.len());
    }
    let work = tempfile::tempdir().unwrap();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut results: Vec<(usize, Option<String>)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let all = &all;
                let work = work.path();
                s.spawn(move || {
                    (t..all.len())
                        .step_by(threads)
                        .map(|i| {
                            let dir = work.join(format!("block{i}"));
                            std::fs::create_dir_all(&dir).unwrap();
                            (i, check(&all[i], &dir, cc, z3))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    results.sort_by_key(|(i, _)| *i);
    failures.extend(results.into_iter().filter_map(|(_, f)| f));
    assert!(
        failures.is_empty(),
        "{} problems in {} documentation blocks:\n\n{}",
        failures.len(),
        all.len(),
        failures.join("\n\n")
    );
}

#[test]
fn marker_words_split_quotes() {
    assert_eq!(
        marker_words(r#"expect-error "expected '->'" fragment"#),
        vec!["expect-error", "\"expected '->'", "fragment"]
    );
}

#[test]
fn fastc_lines_are_recognised() {
    assert!(looks_like_fastc("fn add(a: i32) -> i32 {"));
    assert!(looks_like_fastc("    let x: i32 = 5;"));
    assert!(looks_like_fastc("@requires(n > 0)"));
    assert!(!looks_like_fastc("int add(int a) {"));
    assert!(looks_like_fastc("let x = 5;"));
    assert!(!looks_like_fastc("let's see"));
}
