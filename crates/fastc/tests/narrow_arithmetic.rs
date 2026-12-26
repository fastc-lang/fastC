//! Narrow integer arithmetic (#148, #149).
//!
//! fastC arithmetic on `u8` / `u16` / `i8` / `i16` is at the type's own
//! width, like `u32` / `i32`: unsigned results wrap, everywhere (an
//! intermediate in a comparison or a contract as much as a stored value),
//! and signed ones trap when they don't fit. C promotes narrow operands to
//! `int`, so the generated C converts each narrow result back to its type,
//! and computes a `u16` product in `uint32_t` (`65535 * 65535` overflows
//! `int`, which is undefined).
//!
//! Signed division and remainder trap on `MIN / -1` at every width, and a
//! shift traps on a count outside the type's width and, signed, when the
//! shifted value doesn't fit.
//!
//! Each program runs under UBSan (`-fsanitize=undefined
//! -fno-sanitize-recover=all`) with every C compiler available (`cc`,
//! `gcc`, `clang`), so undefined behaviour fails the test.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

/// C compilers on PATH that link UBSan.
fn compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    let mut out: Vec<String> = Vec::new();
    for cc in ["cc", "gcc", "clang"] {
        let ok = Command::new(cc)
            .args(["-fsanitize=undefined", "-o"])
            .arg(dir.join("probe"))
            .arg(&probe)
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            out.push(cc.to_string());
        }
    }
    out
}

/// Compile `src` and return its C.
fn emit(src: &str) -> String {
    let (c, _, _) = fastc::compile_with_policy(
        src,
        "narrow.fc",
        fastc::P10Config::relaxed(),
        &fastc::discharge::DischargeConfig::default(),
        &fastc::verify::VerifyPolicy::default(),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    c
}

/// How a program ended under one compiler.
#[derive(Debug, PartialEq)]
enum End {
    Exit(i32),
    Trap,
    /// UBSan's report.
    Ub(String),
}

/// Run `src` with every UBSan-capable compiler; each must end in `want`.
fn check(src: &str, want: End) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ccs = compilers(dir);
    if ccs.is_empty() {
        eprintln!("skipping: no C compiler with UBSan");
        return;
    }
    let c = dir.join("narrow.c");
    std::fs::write(&c, emit(src)).unwrap();
    for cc in &ccs {
        for opt in ["-O0", "-O2"] {
            let bin = dir.join(format!("narrow_{}{}", cc, opt));
            let built = Command::new(cc)
                .args([
                    "-std=c11",
                    opt,
                    "-Wall",
                    "-Werror",
                    "-fsanitize=undefined",
                    "-fno-sanitize-recover=all",
                    "-I",
                ])
                .arg(workspace_root().join("runtime"))
                .arg(&c)
                .arg("-o")
                .arg(&bin)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{} {}: {}",
                cc,
                opt,
                String::from_utf8_lossy(&built.stderr)
            );
            let out = Command::new(&bin).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            let end = if stderr.contains("runtime error") {
                End::Ub(stderr.to_string())
            } else if trapped(&out.status) && stderr.contains("fastc: runtime safety check failed")
            {
                End::Trap
            } else {
                End::Exit(out.status.code().unwrap_or(-1))
            };
            assert_eq!(end, want, "{} {}\n{}", cc, opt, src);
        }
    }
}

#[cfg(unix)]
fn trapped(status: &std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(6) // SIGABRT from fc_trap()
}

#[cfg(windows)]
fn trapped(status: &std::process::ExitStatus) -> bool {
    status.code() == Some(3) // fc_abort uses _Exit(3) on Windows.
}

#[cfg(not(any(unix, windows)))]
fn trapped(_: &std::process::ExitStatus) -> bool {
    false
}

/// #148: `u16 * u16` and chains of `u8 *` overflowed C `int`. Since 1.6
/// (RFC 0033) only an `@overflow(wrap)` function wraps.
#[test]
fn narrow_unsigned_products_are_defined_and_wrap() {
    let src = r#"
@overflow(wrap)
fn f(a: u16, b: u16) -> u16 {
    return a * b;
}

@overflow(wrap)
fn g(a: u8, b: u8, c: u8, d: u8) -> u8 {
    return ((a * b) * c) * d;
}

fn main() -> i32 {
    if (f(cast(u16, 50236), cast(u16, 50229)) != cast(u16, 36972)) { return 1; }
    if (f(cast(u16, 65535), cast(u16, 65535)) != cast(u16, 1)) { return 2; }
    if (g(cast(u8, 255), cast(u8, 255), cast(u8, 255), cast(u8, 255)) != cast(u8, 1)) { return 3; }
    if (g(cast(u8, 16), cast(u8, 16), cast(u8, 3), cast(u8, 1)) != cast(u8, 0)) { return 4; }
    return 0;
}
"#;
    check(src, End::Exit(0));
    let c = emit(src);
    assert!(
        c.contains("((uint16_t)(((uint32_t)a) * ((uint32_t)b)))"),
        "{}",
        c
    );
}

/// #149: the same expression had different values in a comparison and
/// when stored. Since 1.6 (RFC 0033) only an `@overflow(wrap)` function
/// wraps.
#[test]
fn narrow_unsigned_intermediates_wrap_where_they_are_used() {
    let src = r#"
@overflow(wrap)
fn direct(a: u8, b: u8) -> bool {
    return (a + b) < a;
}

@overflow(wrap)
fn stored(a: u8, b: u8) -> bool {
    let c: u8 = a + b;
    return c < a;
}

@overflow(wrap)
@ensures(result == (a - b))
fn diff(a: u8, b: u8) -> u8 {
    return a - b;
}

@overflow(wrap)
fn below(a: u16, b: u16) -> bool {
    return (a - b) > a;
}

@overflow(wrap)
fn neg(a: u8) -> u8 {
    return -a;
}

fn inv(a: u16) -> bool {
    return (~a) == cast(u16, 65280);
}

fn shl(a: u8, n: u8) -> bool {
    return (a << n) == cast(u8, 128);
}

@overflow(wrap)
fn main() -> i32 {
    if (!direct(cast(u8, 200), cast(u8, 100))) { return 1; }
    if (!stored(cast(u8, 200), cast(u8, 100))) { return 2; }
    if (diff(cast(u8, 1), cast(u8, 2)) != cast(u8, 255)) { return 3; }
    if (!below(cast(u16, 1), cast(u16, 2))) { return 4; }
    if (neg(cast(u8, 1)) != cast(u8, 255)) { return 5; }
    if (!inv(cast(u16, 255))) { return 6; }
    if (!shl(cast(u8, 255), cast(u8, 7))) { return 7; }
    if ((cast(u8, 0) - cast(u8, 1)) != cast(u8, 255)) { return 8; }
    return 0;
}
"#;
    check(src, End::Exit(0));
}

/// Narrow unsigned `+ - *` and `-x` trap at their own width outside
/// `@overflow(wrap)` (RFC 0033), and in range they don't.
#[test]
fn narrow_unsigned_arithmetic_traps_at_its_width() {
    for (ty, body, args) in [
        ("u8", "return a + b;", "cast(u8, 200), cast(u8, 56)"),
        ("u8", "return a - b;", "cast(u8, 1), cast(u8, 2)"),
        ("u8", "return a * b;", "cast(u8, 16), cast(u8, 16)"),
        ("u8", "return -a;", "cast(u8, 1), cast(u8, 0)"),
        ("u16", "return a * b;", "cast(u16, 65535), cast(u16, 65535)"),
        ("u16", "return a + b;", "cast(u16, 65535), cast(u16, 1)"),
        ("u32", "return a * b;", "cast(u32, 65536), cast(u32, 65536)"),
        ("u64", "return a - b;", "cast(u64, 0), cast(u64, 1)"),
        ("usize", "return a - b;", "cast(usize, 3), cast(usize, 4)"),
    ] {
        let src = format!(
            "fn f(a: {ty}, b: {ty}) -> {ty} {{ discard(b); {} }}\n\
             fn main() -> i32 {{ return cast(i32, f({})); }}\n",
            body, args
        );
        check(&src, End::Trap);
    }
    let src = r#"
fn f(a: u8, b: u8) -> u8 {
    return a + b;
}
fn g(a: u16, b: u16) -> u16 {
    return a * b;
}
fn main() -> i32 {
    if (f(cast(u8, 200), cast(u8, 55)) != cast(u8, 255)) { return 1; }
    if (g(cast(u16, 255), cast(u16, 257)) != cast(u16, 65535)) { return 2; }
    return 0;
}
"#;
    check(src, End::Exit(0));
}

/// Narrow signed arithmetic traps at its own width.
#[test]
fn narrow_signed_arithmetic_traps_at_its_width() {
    for (body, args) in [
        ("return a + b;", "cast(i8, 100), cast(i8, 100)"),
        ("return a - b;", "cast(i8, -100), cast(i8, 100)"),
        ("return a * b;", "cast(i8, 16), cast(i8, 8)"),
        ("return a / b;", "cast(i8, -128), cast(i8, -1)"),
        ("return a % b;", "cast(i8, -128), cast(i8, -1)"),
        ("return a << b;", "cast(i8, 64), cast(i8, 1)"),
        ("return a << b;", "cast(i8, -65), cast(i8, 1)"),
        ("return a << b;", "cast(i8, 1), cast(i8, 8)"),
        ("return a >> b;", "cast(i8, 1), cast(i8, -1)"),
    ] {
        let src = format!(
            "fn f(a: i8, b: i8) -> i8 {{ {} }}\n\
             fn main() -> i32 {{ return cast(i32, f({})); }}\n",
            body, args
        );
        check(&src, End::Trap);
    }
    // In range: no trap.
    let src = r#"
fn f(a: i8, b: i8) -> i8 {
    return a << b;
}
fn main() -> i32 {
    if (f(cast(i8, -64), cast(i8, 1)) != cast(i8, -128)) { return 1; }
    if (f(cast(i8, 63), cast(i8, 1)) != cast(i8, 126)) { return 2; }
    if ((cast(i8, -128) / cast(i8, 2)) != cast(i8, -64)) { return 3; }
    return 0;
}
"#;
    check(src, End::Exit(0));
}

/// `MIN / -1` and `MIN % -1` trap at every width (C leaves them undefined
/// from `int` up); a shift count outside the width traps.
#[test]
fn min_by_minus_one_and_wide_shift_counts_trap() {
    for (t, min) in [
        ("i16", "cast(i16, -32768)"),
        ("i32", "(-2147483647 - 1)"),
        ("i64", "(cast(i64, -9223372036854775807) - cast(i64, 1))"),
    ] {
        for op in ["/", "%"] {
            let src = format!(
                "fn f(a: {t}, b: {t}) -> {t} {{ return a {op} b; }}\n\
                 fn main() -> i32 {{ discard(f({min}, cast({t}, -1))); return 0; }}\n"
            );
            check(&src, End::Trap);
        }
    }
    for (t, n) in [
        ("u8", "8"),
        ("u16", "16"),
        ("u32", "32"),
        ("u64", "64"),
        ("usize", "200"),
        ("i32", "32"),
    ] {
        for op in ["<<", ">>"] {
            let src = format!(
                "fn f(a: {t}, b: {t}) -> {t} {{ return a {op} b; }}\n\
                 fn main() -> i32 {{ discard(f(cast({t}, 1), cast({t}, {n}))); return 0; }}\n"
            );
            check(&src, End::Trap);
        }
    }
    let src = r#"
fn f(a: i32, b: i32) -> i32 {
    return a << b;
}
fn main() -> i32 {
    if (f(-1, 31) != (-2147483647 - 1)) { return 1; }
    discard(f(1, 31));
    return 0;
}
"#;
    check(src, End::Trap);
}

/// `const` initializers and `case` labels follow the same rule: since 1.6
/// (RFC 0033) a narrow unsigned constant that doesn't fit its width is an
/// error, like a signed one, and one that fits is exact.
#[test]
fn narrow_constants_fit_their_width() {
    let src = r#"
const A: u8 = 100;
const B: u8 = A + A;
const H: u8 = (A + A) / cast(u8, 2);
const C: u16 = 250;
const D: u16 = C * C;
const F: bool = (A + A) < A;

fn main() -> i32 {
    if (B != cast(u8, 200)) { return 1; }
    if (H != cast(u8, 100)) { return 2; }
    if (D != cast(u16, 62500)) { return 3; }
    if (F) { return 4; }
    let x: u8 = cast(u8, 200);
    switch (x) {
        case A + A: { return 0; }
        default: { return 5; }
    }
    return 6;
}
"#;
    check(src, End::Exit(0));
    for bad in [
        "const A: u8 = 200;\nconst B: u8 = A + A;\nfn main() -> i32 { return cast(i32, B); }\n",
        "const C: u16 = 60000;\nconst D: u16 = C * C;\nfn main() -> i32 { return cast(i32, D); }\n",
        "const A: u8 = 1;\nconst B: u8 = A - cast(u8, 2);\nfn main() -> i32 { return cast(i32, B); }\n",
    ] {
        let r = fastc::compile_with_policy(
            bad,
            "narrow.fc",
            fastc::P10Config::relaxed(),
            &fastc::discharge::DischargeConfig::default(),
            &fastc::verify::VerifyPolicy::default(),
        );
        assert!(r.is_err(), "{}", bad);
    }
}
