//! Standard-library names agents looked for (benchmarks/agent-tasks-hard,
//! #281): `vec::dispose` (as `str::dispose`), `vec::from_slice`, and
//! checked arithmetic. Each runs, under the sanitizers.

use std::process::Command;

fn fastc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
}

const PROGRAM: &str = r#"
fn mul_or(a: i64, b: i64) -> i64 {
    if let some(x) = math::checked_mul_i64(a, b) {
        return x;
    }
    return 7;
}

fn main() -> i32 {
    let v = vec::from_slice(bytes("abc"));
    let n = vec::len(addr(v));
    let c = vec::get(addr(v), 2);
    vec::dispose(addrm(v));
    let e = vec::from_slice(bytes(""));
    let m = vec::len(addr(e));
    vec::release(addrm(e));
    let bad = 0;
    if n != 3 { bad += 1; }
    if c != 99 { bad += 1; }
    if m != 0 { bad += 1; }
    if is_some(math::checked_add_u64(18446744073709551615, 1)) { bad += 1; }
    if is_none(math::checked_mul_u64(4294967296, 4294967295)) { bad += 1; }
    if is_some(math::checked_mul_u64(4294967296, 4294967296)) { bad += 1; }
    if mul_or(-9223372036854775807 - 1, -1) != 7 { bad += 1; }
    if mul_or(-1, 5) != -5 { bad += 1; }
    if mul_or(3037000499, 3037000499) != 9223372030926249001 { bad += 1; }
    if mul_or(3037000500, 3037000500) != 7 { bad += 1; }
    if mul_or(-3037000500, 3037000499) != -9223372033963249500 { bad += 1; }
    if mul_or(-4611686018427387904, 2) != (-9223372036854775807 - 1) { bad += 1; }
    if mul_or(4611686018427387904, 2) != 7 { bad += 1; }
    if mul_or(4611686018427387904, -2) != (-9223372036854775807 - 1) { bad += 1; }
    if is_some(math::checked_add_i64(9223372036854775807, 1)) { bad += 1; }
    if is_some(math::checked_add_i64(-9223372036854775807 - 1, -1)) { bad += 1; }
    if unwrap_or(math::checked_add_i64(-5, 3), 0) != -2 { bad += 1; }
    return bad;
}
"#;

#[test]
fn guessed_names_exist_and_work() {
    if Command::new("cc").arg("--version").output().is_err() || cfg!(windows) {
        eprintln!("skipping: needs cc with the sanitizers");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc()
        .args(["new", "p", "--no-agent-files"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success());
    let root = dir.path().join("p");
    std::fs::write(root.join("src/main.fc"), PROGRAM).unwrap();
    let o = fastc()
        .args(["verify", "--sanitize"])
        .current_dir(&root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
}
