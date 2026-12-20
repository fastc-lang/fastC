//! End-to-end test for `mod http::get_status` against a local server.
//!
//! Spins up a Python `http.server` on a chosen port, compiles
//! `examples/http_demo.fc`, links and runs it, and verifies that the
//! status code 200 is returned and parsed correctly.
//!
//! Skipped when:
//! - the release `fastc` binary isn't present.
//! - `python3` isn't on PATH.
//! - the chosen port can't be bound (CI / sandbox).

mod common;

use common::{exe_path, workspace_root};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

fn fastc_release() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fastc"))
}

/// `python3`, or `python` (Windows installs only the latter).
fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn wait_for_port(port: u16) -> bool {
    for _ in 0..40 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn http_demo_gets_200_from_local_python_server() {
    let fastc = fastc_release();
    if !fastc.exists() {
        eprintln!("skipping: release fastc binary missing");
        return;
    }
    let Some(python) = python() else {
        eprintln!("skipping: python3 not on PATH");
        return;
    };

    // Compile + link the demo first so we don't waste server time.
    let tmp_guard = tempfile::Builder::new()
        .prefix("fastc_http_module_test_")
        .tempdir()
        .unwrap();
    let tmp = tmp_guard.path().to_path_buf();
    let c_out = tmp.join("http.c");

    let demo = workspace_root().join("examples").join("http_demo.fc");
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

    let runtime = workspace_root().join("runtime");
    let exes: Vec<PathBuf> = common::compilers()
        .into_iter()
        .map(|cc| {
            let exe = exe_path(&tmp, &format!("http_{}", cc.name));
            cc.must_build("http_demo", &c_out, &[&runtime], &exe, &[]);
            exe
        })
        .collect();

    let _server = KillOnDrop(
        Command::new(python)
            .args(["-m", "http.server", "8088", "--bind", "127.0.0.1"])
            .current_dir(&tmp)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn python3 http.server"),
    );

    if !wait_for_port(8088) {
        eprintln!("skipping: couldn't bind 127.0.0.1:8088");
        return;
    }

    for exe in &exes {
        let run = Command::new(exe).output().expect("spawn http demo");
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(
            stdout.contains("status:") && stdout.contains("200"),
            "{}: expected status 200, got:\n{}",
            exe.display(),
            stdout
        );
        assert_eq!(
            run.status.code(),
            Some(0),
            "{}: expected exit 0 for 2xx, got {:?}",
            exe.display(),
            run.status.code()
        );
    }
}

/// Kills and reaps the helper server on every exit path, including panics.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
