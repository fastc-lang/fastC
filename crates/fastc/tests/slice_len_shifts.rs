//! Slice lengths (#155), shifts and bitwise operators in the verifier,
//! constant evaluation and shifts of unknown type (#163), since 1.4.
//!
//! - `s.len` is a slice's length, a read-only `usize`, in code and in
//!   contracts; the verifier models it, so `if (i < s.len) { at(s, i) }`
//!   proves the bounds check (`check_elimination.rs` shows the removal).
//! - A `const` initializer is evaluated by fastC with the body's rules: one
//!   that would trap is a compile-time error, and the C gets the value.
//! - A shift whose operand type lowering can't see is checked by the
//!   runtime's `fc_shl` / `fc_shr`.
//!
//! Programs run under UBSan with every C compiler available, at `-O0` and
//! `-O2`, with `-Wall -Werror`.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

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

fn emit_at(src: &str, level: VerifyLevel) -> String {
    let (c, _, _) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    c
}

fn error(src: &str) -> String {
    match fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &DischargeConfig::default(),
        &VerifyPolicy::default(),
    ) {
        Ok(_) => panic!("accepted:\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

#[derive(Debug, PartialEq)]
enum End {
    Exit(i32),
    Trap,
    Contract,
}

/// Run `src`, compiled at `level`, with every UBSan-capable compiler; each
/// run must end in `want`, with no undefined behaviour.
fn check_at(src: &str, level: VerifyLevel, want: End) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ccs = compilers(dir);
    if ccs.is_empty() || cfg!(windows) {
        eprintln!("skipping: no C compiler with UBSan");
        return;
    }
    let c = dir.join("t.c");
    std::fs::write(&c, emit_at(src, level)).unwrap();
    for cc in &ccs {
        for opt in ["-O0", "-O2"] {
            let bin = dir.join(format!("t_{}{}", cc, opt));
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
            assert!(
                !stderr.contains("runtime error"),
                "{} {}: {}\n{}",
                cc,
                opt,
                stderr,
                src
            );
            let end = if stderr.contains("contract violated") {
                End::Contract
            } else if stderr.contains("runtime safety check failed") {
                End::Trap
            } else {
                End::Exit(out.status.code().unwrap_or(-1))
            };
            assert_eq!(end, want, "{} {}\n{}\n{}", cc, opt, stderr, src);
        }
    }
}

fn check(src: &str, want: End) {
    check_at(src, VerifyLevel::V2, want);
}

// ---------------------------------------------------------------------
// #155: `s.len`
// ---------------------------------------------------------------------

#[test]
fn slice_length_reads_in_code_and_contracts() {
    let src = r#"
@requires(i < s.len)
@ensures(result <= s.len)
fn count_from(s: slice(u8), i: usize) -> usize {
    return s.len - i;
}
fn total(p: ref(slice(u8))) -> usize {
    return p.len + deref(p).len;
}
@ensures(result.len == s.len)
fn same(s: slice(u8)) -> slice(u8) {
    return s;
}
const GREETING: slice(u8) = bytes("hello");
fn main() -> i32 {
    let b: slice(u8) = bytes("abcdef");
    if (count_from(b, cast(usize, 2)) != cast(usize, 4)) { return 1; }
    if (total(addr(b)) != cast(usize, 12)) { return 2; }
    if (same(GREETING).len != cast(usize, 5)) { return 3; }
    let i: usize = b.len;
    return cast(i32, i);
}
"#;
    check(src, End::Exit(6));
}

#[test]
fn a_violated_slice_length_precondition_stops_the_program() {
    let src = r#"
@requires(i < s.len)
fn get(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}
fn main() -> i32 {
    let i: usize = cast(usize, cli::flag_int(cstr("i"), 7));
    return cast(i32, get(bytes("abc"), i));
}
"#;
    // V1 keeps every check; at V2 the call site isn't proven, so the
    // entry check stays too.
    check_at(src, VerifyLevel::V1, End::Contract);
    check(src, End::Contract);
}

#[test]
fn slice_length_is_read_only_and_alone() {
    let assign = r#"
fn f(s: slice(u8)) -> void {
    s.len = cast(usize, 3);
}
fn main() -> i32 { return 0; }
"#;
    assert!(error(assign).contains("read-only"), "{}", error(assign));
    let borrow = r#"
fn f(s: slice(u8)) -> usize {
    let p: mref(usize) = addrm(s.len);
    return deref(p);
}
fn main() -> i32 { return 0; }
"#;
    assert!(error(borrow).contains("read-only"), "{}", error(borrow));
    let through = r#"
fn f(p: mref(slice(u8))) -> void {
    p.len = cast(usize, 0);
}
fn main() -> i32 { return 0; }
"#;
    assert!(error(through).contains("read-only"), "{}", error(through));
    let data = r#"
fn f(s: slice(u8)) -> usize {
    return s.data;
}
fn main() -> i32 { return 0; }
"#;
    assert!(
        error(data).contains("no field 'data' on a slice"),
        "{}",
        error(data)
    );
    let call = r#"
@requires(len(s) > 0)
fn f(s: slice(u8)) -> u8 {
    return at(s, cast(usize, 0));
}
fn main() -> i32 { return 0; }
"#;
    assert!(
        error(call).contains("`s.len` for a slice"),
        "{}",
        error(call)
    );
}

#[test]
fn slice_length_counterexamples_name_the_length() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let report_of = |src: &str| {
        let (_, _, report) = fastc::compile_with_policy(
            src,
            "t.fc",
            P10Config::relaxed(),
            &DischargeConfig {
                enable: true,
                ..DischargeConfig::default()
            },
            &VerifyPolicy::at(VerifyLevel::V2),
        )
        .unwrap();
        report
    };
    // `s.len - 1` below zero traps (RFC 0033): the @ensures holds on every
    // run that returns, and the overflow check's counterexample names the
    // length.
    let report = report_of(
        r#"
@ensures(result < s.len)
fn last_index(s: slice(u8)) -> usize {
    return s.len - cast(usize, 1);
}
fn main() -> i32 { return 0; }
"#,
    );
    let ens = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    assert!(
        matches!(ens.status, Status::Proven { .. }),
        "{:?}",
        ens.status
    );
    let check = report
        .checks
        .iter()
        .find(|o| o.kind == ObligationKind::Overflow)
        .expect("the overflow check of `s.len - 1`");
    let Status::Runtime { reason } = &check.status else {
        panic!("{:?}", check.status);
    };
    assert!(reason.contains("s.len=0"), "{}", reason);
    // Wrapping, the @ensures is about the wrapped value, and false there.
    let report = report_of(
        r#"
@overflow(wrap)
@ensures(result < s.len)
fn last_index(s: slice(u8)) -> usize {
    return s.len - cast(usize, 1);
}
fn main() -> i32 { return 0; }
"#,
    );
    let ob = report
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .unwrap();
    let Status::Disproved { model, .. } = &ob.status else {
        panic!("{:?}", ob.status);
    };
    assert_eq!(
        model.get("s.len").map(String::as_str),
        Some("0"),
        "{:?}",
        model
    );
}

/// #168: every bounds check the C performs on a slice is listed under
/// `checks` and counted, proven or kept, including on parameters and
/// through a reference, whose length the verifier can't name.
#[test]
fn every_slice_bounds_check_is_reported() {
    let src = r#"
fn local(i: usize) -> u8 {
    let s: slice(u8) = bytes("abcd");
    return at(s, i);
}
fn param(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}
fn guarded(s: slice(u8), i: usize) -> u8 {
    if (i < s.len) {
        return at(s, i);
    }
    return cast(u8, 0);
}
fn through(p: ref(slice(u8)), i: usize) -> u8 {
    return at(deref(p), i);
}
fn store(p: mref(slice(u8)), i: usize) -> void {
    at(deref(p), i) = cast(u8, 0);
}
fn main() -> i32 { return 0; }
"#;
    let (_, _, report) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap();
    let bounds = |f: &str| -> Vec<bool> {
        report
            .checks
            .iter()
            .filter(|o| o.function == f && o.kind == ObligationKind::Bounds)
            .map(|o| matches!(o.status, Status::Proven { .. }))
            .collect()
    };
    for f in ["local", "param", "through", "store"] {
        assert_eq!(bounds(f), vec![false], "{}: {}", f, report.to_json());
    }
    assert_eq!(bounds("guarded"), vec![true], "{}", report.to_json());
    assert!(
        report
            .to_json()
            .contains(r#""safety_checks": {"removed": 1, "kept": 4}"#),
        "{}",
        report.to_json()
    );
}

/// A store through a slice made by `bytes("...")` writes its own static
/// buffer; before 1.4 the slice pointed into a C string literal, and the
/// store crashed (found by the soundness harness once it stored through
/// slices).
#[test]
fn byte_literal_slices_can_be_stored_through() {
    let src = r#"
const GREETING: slice(u8) = bytes("hello");
fn poke(s: slice(u8), i: usize, v: u8) -> void {
    if (i < s.len) {
        at(s, i) = v;
    }
}
fn main() -> i32 {
    let b: slice(u8) = bytes("abc");
    poke(b, cast(usize, 1), cast(u8, 120));
    poke(GREETING, cast(usize, 0), cast(u8, 72));
    if (at(b, cast(usize, 1)) != cast(u8, 120)) { return 1; }
    if (at(GREETING, cast(usize, 0)) != cast(u8, 72)) { return 2; }
    poke(bytes("xyz"), cast(usize, 2), cast(u8, 0));
    return 0;
}
"#;
    check_at(src, VerifyLevel::V1, End::Exit(0));
    check(src, End::Exit(0));
}

/// A slice from C (FFI) carries the length C gave it: the verifier
/// assumes nothing about it, and a check against it is as good as the
/// length.
#[test]
fn ffi_slices_are_checked_against_their_own_length() {
    let src = r#"
extern "C" {
    fn fc_test_buffer() -> slice(u8);
}
fn buffer() -> slice(u8) {
    unsafe {
        return fc_test_buffer();
    }
}
fn first(i: usize) -> u8 {
    let b: slice(u8) = buffer();
    if (i < b.len) {
        return at(b, i);
    }
    return cast(u8, 0);
}
fn any(i: usize) -> u8 {
    let b: slice(u8) = buffer();
    return at(b, i);
}
fn main() -> i32 { return 0; }
"#;
    let c = match fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &DischargeConfig {
            enable: true,
            ..DischargeConfig::default()
        },
        &VerifyPolicy::at(VerifyLevel::V2),
    ) {
        Ok((c, _, _)) => c,
        Err(e) => panic!("{:?}", e),
    };
    let body = |name: &str| -> String {
        let start = c.find(&format!("uint8_t {}(size_t i) {{", name)).unwrap();
        let rest = &c[start..];
        rest[..rest.find("\n}\n").unwrap()].to_string()
    };
    assert!(!body("first").contains("fc_trap"), "{}", body("first"));
    assert!(body("any").contains("fc_trap"), "{}", body("any"));
}

// ---------------------------------------------------------------------
// #163: constants
// ---------------------------------------------------------------------

#[test]
fn constants_that_would_trap_are_rejected() {
    for (decl, why) in [
        ("const X: i32 = (2147483647 * 2) - 2147483647;", "overflows"),
        ("const X: i32 = 1 << 31;", "overflows"),
        ("const X: u32 = 1 << 32;", "shift count 32"),
        ("const X: u8 = cast(u8, 1) << cast(u8, 8);", "shift count 8"),
        ("const X: i16 = 1 / 0;", "divides by zero"),
        ("const X: i8 = cast(i8, -128) / cast(i8, -1);", "overflows"),
        (
            "const M: i32 = -2147483648;\nconst X: i32 = -M;",
            "overflows",
        ),
        (
            "const A: i32 = 2147483647;\nconst X: i32 = A + 1;",
            "overflows",
        ),
        ("const X: usize = 1 << 40;", "32-bit"),
    ] {
        let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", decl);
        let e = error(&src);
        assert!(e.contains(why), "{}: {}", decl, e);
    }
}

#[test]
fn constants_are_evaluated_with_the_body_s_rules() {
    let src = r#"
const BIG: u64 = 1 << 40;
const WRAP: u32 = cast(u32, 65536) * cast(u32, 65535);
const MIN: i32 = -1 << 31;
const NOT: u8 = ~1;
const MASK: u16 = (cast(u16, 1) << cast(u16, 12)) - cast(u16, 1);
const SAR: i64 = cast(i64, -16) >> cast(i64, 2);
const BOTH: bool = (BIG > 0) && (WRAP == 4294901760);
fn main() -> i32 {
    if (BIG != cast(u64, 1099511627776)) { return 1; }
    if (WRAP != cast(u32, 4294901760)) { return 2; }
    if (MIN != -2147483648) { return 3; }
    if (NOT != cast(u8, 254)) { return 4; }
    if (MASK != cast(u16, 4095)) { return 5; }
    if (SAR != cast(i64, -4)) { return 6; }
    if (!BOTH) { return 7; }
    return 0;
}
"#;
    check(src, End::Exit(0));
    // The C gets the values, never C arithmetic on them.
    let c = emit_at(src, VerifyLevel::V2);
    assert!(c.contains("1099511627776LL"), "{}", c);
    assert!(!c.contains("1 << 40"), "{}", c);
}

// ---------------------------------------------------------------------
// #163: shifts lowering can't type
// ---------------------------------------------------------------------

#[test]
fn shifts_of_unknown_type_are_checked() {
    let ok = r#"
fn h(x: u32) -> u32 { return x; }
fn f(n: u32) -> u32 {
    let g: fn(u32) -> u32 = h;
    return g(cast(u32, 1)) << g(n);
}
fn main() -> i32 {
    return cast(i32, f(cast(u32, 4)));
}
"#;
    check(ok, End::Exit(16));
    assert!(emit_at(ok, VerifyLevel::V2).contains("fc_shl("));
    for (n, op) in [("32", "<<"), ("40", ">>")] {
        let bad = ok
            .replace("cast(u32, 4)", &format!("cast(u32, {})", n))
            .replace("<< g(n)", &format!("{} g(n)", op));
        check(&bad, End::Trap);
    }
    let signed = r#"
fn h(x: i32) -> i32 { return x; }
fn f(n: i32) -> i32 {
    let g: fn(i32) -> i32 = h;
    return g(1073741824) << g(n);
}
fn main() -> i32 {
    return f(cli::flag_int(cstr("n"), 1));
}
"#;
    check(signed, End::Trap);
}
