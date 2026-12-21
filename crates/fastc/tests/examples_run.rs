//! Every example program runs the same everywhere (#95).
//!
//! Each `examples/**/*.fc` with a `main` is compiled (at `standard`, else
//! `relaxed`), built with every C compiler `tests/common` finds, and run
//! in an empty directory with empty stdin. Its exit status and stdout
//! must match `tests/data/examples_run.txt`, which was recorded on Linux:
//! so on Windows (MSVC, clang-cl) the programs must behave exactly as
//! they do there. Exit codes are compared as POSIX reports them (the low
//! 8 bits), a trap is `trap` (SIGABRT on POSIX, status 3 on Windows), and
//! stdout is compared byte for byte (through a hash, to keep the file
//! small) once the binary's path is replaced by `<bin>`.
//!
//! `FASTC_BLESS=1 cargo test --test examples_run` rewrites the file.

mod common;

use common::{compilers, exe_path, workspace_root};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Examples not run, with the reason.
const SKIP: &[(&str, &str)] = &[
    (
        "examples/http_demo.fc",
        "needs the network (tests/http_module.rs covers it)",
    ),
    (
        "examples/ffi_wrappers/format_int.fc",
        "links examples/ffi_wrappers/c/tinyfmt.c (tests/ffi_wrappers.rs covers it)",
    ),
    (
        "examples/tcp_echo_server.fc",
        "serves TCP until killed (tests/stdlib_net_csv.rs runs it against clients)",
    ),
    (
        "examples/dir_walk_demo.fc",
        "lists its working directory, which holds the binary (tests/stdlib_io.rs covers it)",
    ),
];

const GOLDEN: &str = "crates/fastc/tests/data/examples_run.txt";

/// Every `.fc` under `dir`, recursively, sorted.
fn fc_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            fc_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "fc") {
            out.push(p);
        }
    }
}

/// 64-bit FNV-1a.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}

/// Run `bin` in `cwd` with empty stdin; `None` if it runs past the limit.
fn run(bin: &Path, cwd: &Path) -> Option<std::process::Output> {
    let mut child = Command::new(bin)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn example");
    let start = Instant::now();
    loop {
        if child.try_wait().expect("wait").is_some() {
            return Some(child.wait_with_output().expect("output"));
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `exit=<code> stdout=<bytes>:<hash>`, or `exit=trap ...`. The
/// binary's own path (`argv[0]`, which some examples print) reads as
/// `<bin>`.
fn outcome(out: &std::process::Output, bin: &Path) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout)
        .replace(&bin.display().to_string(), "<bin>")
        .into_bytes();
    let exit = if common::is_trap(&out.status) {
        "trap".to_string()
    } else {
        (out.status.code().expect("exited") & 0xFF).to_string()
    };
    format!(
        "exit={} stdout={}:{:016x}",
        exit,
        stdout.len(),
        fnv(&stdout)
    )
}

fn fastc_compile(src: &Path, c: &Path, safety: &str) -> bool {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(src)
        .arg("-o")
        .arg(c)
        .args(["--safety-level", safety])
        .output()
        .expect("run fastc")
        .status
        .success()
}

#[test]
fn examples_run_the_same_everywhere() {
    let ccs = compilers();
    if ccs.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let root = workspace_root();
    let runtime = root.join("runtime");
    let mut files = Vec::new();
    fc_files(&root.join("examples"), &mut files);
    let scratch = tempfile::tempdir().unwrap();

    let mut got: BTreeMap<String, String> = BTreeMap::new();
    let mut problems = Vec::new();
    for (i, path) in files.iter().enumerate() {
        let name = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if SKIP.iter().any(|(s, _)| *s == name) {
            continue;
        }
        let dir = scratch.path().join(format!("e{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        let c = dir.join("main.c");
        if !fastc_compile(path, &c, "standard") && !fastc_compile(path, &c, "relaxed") {
            continue; // rejected: accepted_emits_valid_c lists these
        }
        if !std::fs::read_to_string(&c)
            .unwrap()
            .contains("int main(int argc")
        {
            continue; // a library
        }
        let mut seen: Option<(String, String)> = None;
        for cc in &ccs {
            let bin = exe_path(&dir, &format!("main_{}", cc.name));
            let built = cc.build_exe(&c, &[&runtime], &bin, &[]);
            if !built.status.success() {
                problems.push(format!(
                    "{name}: {} failed:\n{}{}",
                    cc.name,
                    String::from_utf8_lossy(&built.stdout),
                    String::from_utf8_lossy(&built.stderr)
                ));
                continue;
            }
            let cwd = dir.join(format!("run_{}", cc.name));
            std::fs::create_dir_all(&cwd).unwrap();
            let Some(out) = run(&bin, &cwd) else {
                problems.push(format!("{name}: {} build timed out", cc.name));
                continue;
            };
            let o = outcome(&out, &bin);
            match &seen {
                Some((first_cc, first)) if *first != o => problems.push(format!(
                    "{name}: {first_cc} gives `{first}`, {} gives `{o}`",
                    cc.name
                )),
                Some(_) => {}
                None => seen = Some((cc.name.clone(), o)),
            }
        }
        if let Some((_, o)) = seen {
            got.insert(name, o);
        }
    }

    let golden_path = root.join(GOLDEN);
    let rendered: String = got.iter().map(|(n, o)| format!("{n} {o}\n")).collect();
    if std::env::var_os("FASTC_BLESS").is_some() {
        std::fs::write(&golden_path, &rendered).unwrap();
        eprintln!("wrote {}", golden_path.display());
        return;
    }
    let golden = std::fs::read_to_string(&golden_path).expect("golden file");
    let want: BTreeMap<&str, &str> = golden.lines().filter_map(|l| l.split_once(' ')).collect();
    for (name, o) in &got {
        match want.get(name.as_str()) {
            Some(w) if *w == o => {}
            Some(w) => problems.push(format!("{name}: expected `{w}`, got `{o}`")),
            None => problems.push(format!("{name}: not in {GOLDEN}; rerun with FASTC_BLESS=1")),
        }
    }
    for name in want.keys() {
        if !got.contains_key(*name) {
            problems.push(format!("{name}: in {GOLDEN} but no longer run"));
        }
    }
    assert!(
        problems.is_empty(),
        "{} problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
    assert!(got.len() >= 80, "only {} examples ran", got.len());
    eprintln!(
        "{} examples run alike with {}",
        got.len(),
        ccs.iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
}
