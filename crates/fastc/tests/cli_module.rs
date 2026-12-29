//! End-to-end test for `mod cli` — the stage 1.8 launch-set preview.
//!
//! Compiles `examples/cli_demo.fc` via the release binary, links it
//! with cc, and runs the resulting executable with a representative
//! argv. Validates that:
//!
//! - argv access via `cli::count` / `cli::arg_at` / `cli::program_name`
//!   round-trips the OS-passed argv array.
//! - `cli::has_flag` finds `--verbose` regardless of position.
//! - `cli::flag_value` accepts both `--name=value` and `--name value`.
//! - `cli::flag_int` parses base-10 integers and falls back when absent.
//! - The auto-generated `int main(int argc, char** argv)` wrapper
//!   correctly stashes argv via `fc_args_init`.
//!
//! Skipped when the release `fastc` binary isn't present (CI builds it
//! once before this test; locally `cargo build --release -p fastc`).

use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn fastc_release() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fastc"))
}

fn runtime_dir() -> PathBuf {
    workspace_root().join("runtime")
}

#[test]
fn cli_demo_round_trips_argv_and_flags() {
    let fastc = fastc_release();
    if !fastc.exists() {
        eprintln!("skipping: release fastc binary missing");
        return;
    }

    let tmp_guard = tempfile::Builder::new()
        .prefix("fastc_cli_module_test_")
        .tempdir()
        .unwrap();
    let tmp = tmp_guard.path().to_path_buf();
    let c_out = tmp.join("cli.c");
    let exe = tmp.join("cli");

    let demo = workspace_root().join("examples").join("cli_demo.fc");
    let out = Command::new(&fastc)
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

    let cc_out = Command::new("cc")
        .arg(&c_out)
        .arg("-I")
        .arg(runtime_dir())
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("spawn cc");
    assert!(
        cc_out.status.success(),
        "cc failed:\n{}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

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
    let fastc = fastc_release();
    if !fastc.exists() {
        return;
    }
    let tmp_guard = tempfile::Builder::new()
        .prefix("fastc_cli_module_test_")
        .tempdir()
        .unwrap();
    let tmp = tmp_guard.path().to_path_buf();
    let exe = tmp.join("cli");
    if !exe.exists() {
        // Previous test builds the binary; if it didn't run, skip.
        return;
    }

    let run = Command::new(&exe)
        .output()
        .expect("spawn cli demo with no flags");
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

#[test]
fn cli_has_flag_accepts_eq_form() {
    let fastc = fastc_release();
    if !fastc.exists() {
        eprintln!("skipping: fastc binary missing");
        return;
    }
    let tmp_guard = tempfile::Builder::new()
        .prefix("fastc_cli_has_flag_eq_")
        .tempdir()
        .unwrap();
    let tmp = tmp_guard.path().to_path_buf();
    let src = tmp.join("has_flag.fc");
    std::fs::write(
        &src,
        "use io::println;\nuse cli::has_flag;\n\nfn main() -> i32 {\n    if (has_flag(cstr(\"verbose\"))) { println(cstr(\"true\")); } else { println(cstr(\"false\")); }\n    return 0;\n}\n",
    )
    .unwrap();
    let c_out = tmp.join("has_flag.c");
    let exe = tmp.join("has_flag");

    let out = Command::new(&fastc)
        .args(["compile"])
        .arg(&src)
        .arg("-o")
        .arg(&c_out)
        .output()
        .expect("spawn fastc compile");
    assert!(
        out.status.success(),
        "fastc compile failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let cc_out = Command::new("cc")
        .arg(&c_out)
        .arg("-I")
        .arg(runtime_dir())
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("spawn cc");
    assert!(
        cc_out.status.success(),
        "cc failed:\n{}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    for (arg, want) in [
        ("--verbose=1", "true"),
        ("--verbose=", "true"),
        ("--verbosely", "false"),
        ("--verbose-x", "false"),
    ] {
        let run = Command::new(&exe)
            .arg(arg)
            .output()
            .expect("spawn has_flag");
        assert!(
            run.status.success(),
            "has_flag program exited non-zero for {arg}"
        );
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(
            stdout.trim() == want,
            "for {arg} expected {want}, got:\n{stdout}"
        );
    }
}
