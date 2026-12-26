//! End-to-end test for `mod cli` — the stage 1.8 launch-set preview.
//!
//! Compiles `examples/cli_demo.fc` via Cargo's test binary, links it
//! with the selected C compiler, and runs it with a representative
//! argv. Validates that:
//!
//! - argv access via `cli::count` / `cli::arg_at` / `cli::program_name`
//!   round-trips the OS-passed argv array.
//! - `cli::has_flag` finds `--verbose` regardless of position.
//! - `cli::flag_value` accepts both `--name=value` and `--name value`.
//! - `cli::flag_int` parses base-10 integers and falls back when absent.
//! - The auto-generated `int main(int argc, char** argv)` wrapper
//!   correctly stashes argv via `fc_args_init`.

mod common;

use std::path::PathBuf;
use std::process::Command;

fn build_demo(tmp: &std::path::Path) -> PathBuf {
    let cc = common::compilers().into_iter().next().expect("C compiler");
    let c_out = tmp.join("cli.c");
    let exe = common::exe_path(tmp, "cli");

    let demo = common::workspace_root().join("examples/cli_demo.fc");
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile"])
        .arg(&demo)
        .arg("-o")
        .arg(&c_out)
        .output()
        .expect("spawn fastc compile");
    assert!(
        out.status.success(),
        "fastc compile failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    cc.must_build(
        "cli_demo",
        &c_out,
        &[&common::workspace_root().join("runtime")],
        &exe,
        &[],
    );
    exe
}

#[test]
fn cli_demo_round_trips_argv_and_flags() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = build_demo(tmp.path());
    let run = Command::new(&exe)
        .args(["--name=Dipankar", "--count", "42", "--verbose", "trailing"])
        .output()
        .expect("spawn cli demo");
    assert!(
        run.status.success(),
        "cli demo exited non-zero:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.contains("argc: 6"),
        "expected argc=6, got:\n{}",
        stdout
    );
    assert!(
        stdout.contains("--verbose? yes"),
        "expected --verbose detected:\n{}",
        stdout
    );
    assert!(
        stdout.contains("--name = Dipankar"),
        "expected --name=Dipankar parsed:\n{}",
        stdout
    );
    assert!(
        stdout.contains("--count = 42"),
        "expected --count=42 parsed:\n{}",
        stdout
    );
    assert!(
        stdout.contains("argv[5] = trailing"),
        "expected positional argv[5]:\n{}",
        stdout
    );
}

#[test]
fn cli_demo_uses_fallback_when_flag_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = build_demo(tmp.path());
    let run = Command::new(&exe)
        .output()
        .expect("spawn cli demo with no flags");
    assert!(run.status.success(), "{run:?}");
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.contains("--verbose? no"),
        "expected --verbose absent:\n{}",
        stdout
    );
    assert!(
        stdout.contains("--name = <absent>"),
        "expected --name absent:\n{}",
        stdout
    );
    assert!(
        stdout.contains("--count = 1"),
        "expected --count fallback=1:\n{}",
        stdout
    );
}
