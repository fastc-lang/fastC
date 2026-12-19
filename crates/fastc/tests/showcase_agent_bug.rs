//! Keeps the agent-bug showcase (`examples/showcase/agent-bug/`) from
//! rotting: runs its `reproduce.sh`, which checks every command's exit
//! code and output against `expected.txt`.
//!
//! Skips when z3, cc or python3 is missing, and on Windows (the script is
//! bash).

#[cfg(unix)]
#[test]
fn agent_bug_showcase_reproduces() {
    use std::path::Path;
    use std::process::Command;

    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    for tool in ["cc", "python3", "bash"] {
        let found = Command::new("sh")
            .args(["-c", &format!("command -v {}", tool)])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !found {
            eprintln!("skipping: {} not on PATH", tool);
            return;
        }
    }

    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/showcase/agent-bug/reproduce.sh");
    let out = Command::new("bash")
        .arg(&script)
        .env("FASTC", env!("CARGO_BIN_EXE_fastc"))
        .env_remove("TRANSCRIPT")
        .output()
        .expect("spawn reproduce.sh");
    assert!(
        out.status.success(),
        "reproduce.sh failed\n--- stdout\n{}\n--- stderr\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
