//! Signed arithmetic traps on overflow instead of reaching C undefined
//! behaviour. Unsigned arithmetic wraps (documented in docs/safety.md).

use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

/// Compile `src` to a binary and return its exit status.
fn run(label: &str, src: &str) -> std::process::ExitStatus {
    let tmp = tempfile::Builder::new()
        .prefix(&format!("fastc_overflow_{label}_"))
        .tempdir()
        .unwrap();
    let dir = tmp.path();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    let bin = dir.join("main");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile"])
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cc = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Werror", "-I"])
        .arg(workspace_root().join("runtime"))
        .arg(&c)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    Command::new(&bin).status().unwrap()
}

#[cfg(unix)]
fn aborted(status: std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(6) // SIGABRT from fc_trap()
}

#[cfg(unix)]
#[test]
fn signed_negation_of_min_traps() {
    let status = run(
        "neg",
        "fn neg(x: i32) -> i32 { return -x; }\n\
         fn main() -> i32 {\n    let m: i32 = -2147483647 - 1;\n    return neg(m);\n}\n",
    );
    assert!(aborted(status), "-INT32_MIN must trap, got {:?}", status);
}

#[cfg(unix)]
#[test]
fn signed_negation_in_range_is_fine() {
    let status = run(
        "neg_ok",
        "fn neg(x: i32) -> i32 { return -x; }\nfn main() -> i32 { return neg(-7) - 7; }\n",
    );
    assert_eq!(status.code(), Some(0));
}
