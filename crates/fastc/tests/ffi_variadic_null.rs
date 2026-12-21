//! Variadic C functions in `extern` blocks (#181) and typed null raw
//! pointers, `null(raw(T))` / `null(rawm(T))` (#176), since 1.4. RFC:
//! `docs/rfcs/0004-ffi-variadic-null.md`.
//!
//! - Arguments past a variadic extern's named parameters are cast to the
//!   C type they are passed as (`int`, `long long`, `double`, `char *`,
//!   `void *`, ...), so `printf` / `snprintf` format them as the table in
//!   the RFC says on every target.
//! - Only promotable scalars and raw pointers go through `...`; only
//!   extern prototypes are variadic; a variadic extern is never a value.
//! - `null(T)` is a null pointer of a raw pointer type, in code and in
//!   contracts. The verifier doesn't model pointers: a clause about one
//!   keeps its runtime check and is never proven or disproved.
//!
//! Programs run under ASan and UBSan with every C compiler that links
//! them, at `-O0` and `-O2`, with `-Wall -Wpedantic -Werror`.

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

/// C compilers on PATH that link ASan and UBSan.
fn compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    let mut out: Vec<String> = Vec::new();
    for cc in ["cc", "gcc", "clang"] {
        let ok = Command::new(cc)
            .args(["-fsanitize=address,undefined", "-o"])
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

fn emit(src: &str, level: VerifyLevel) -> String {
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
    Contract,
}

/// Run `src` at `level` with every sanitizer-capable compiler; each run
/// must end in `want` and print `stdout`, with no ASan or UBSan report.
fn check_at(src: &str, level: VerifyLevel, want: End, stdout: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ccs = compilers(dir);
    if ccs.is_empty() || cfg!(windows) {
        eprintln!("skipping: no C compiler with ASan and UBSan");
        return;
    }
    let c = dir.join("t.c");
    std::fs::write(&c, emit(src, level)).unwrap();
    for cc in &ccs {
        for opt in ["-O0", "-O2"] {
            let bin = dir.join(format!("t_{}{}", cc, opt));
            let built = Command::new(cc)
                .args([
                    "-std=c11",
                    opt,
                    "-Wall",
                    "-Wpedantic",
                    "-Werror",
                    "-fsanitize=address,undefined",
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
            let out = Command::new(&bin).current_dir(dir).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !stderr.contains("runtime error") && !stderr.contains("AddressSanitizer"),
                "{} {}: {}\n{}",
                cc,
                opt,
                stderr,
                src
            );
            let end = if stderr.contains("contract violated") {
                End::Contract
            } else {
                End::Exit(out.status.code().unwrap_or(-1))
            };
            assert_eq!(end, want, "{} {}\n{}\n{}", cc, opt, stderr, src);
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                stdout,
                "{} {}",
                cc,
                opt
            );
        }
    }
}

fn check(src: &str, want: End, stdout: &str) {
    check_at(src, VerifyLevel::V2, want, stdout);
}

// ---------------------------------------------------------------------
// #181: variadic externs
// ---------------------------------------------------------------------

#[test]
fn printf_formats_every_promotable_argument_type() {
    let src = r#"
extern "C" {
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
}
fn main() -> i32 {
    let a: i8 = cast(i8, -128);
    let b: i16 = cast(i16, -32768);
    let c: i32 = -2147483647;
    let d: i64 = cast(i64, -9223372036854775807);
    let e: u8 = cast(u8, 255);
    let f: u16 = cast(u16, 65535);
    let g: u32 = cast(u32, 4294967295);
    let h: u64 = (cast(u64, 0) - cast(u64, 1));
    let i: usize = cast(usize, 12);
    let j: isize = cast(isize, -12);
    let k: f32 = cast(f32, 0.25);
    let l: f64 = 1.5;
    let t: bool = true;
    let n: i32 = 0;
    unsafe {
        n = printf(cstr("%d %d %d %lld %d %d %u %llu %zu %td %.2f %.1f %d %s|%c\n"),
            a, b, c, d, e, f, g, h, i, j, k, l, t, cstr("str"), cast(u8, 65));
    }
    return (n - 111);
}
"#;
    check(
        src,
        End::Exit(0),
        "-128 -32768 -2147483647 -9223372036854775807 255 65535 4294967295 \
         18446744073709551615 12 -12 0.25 1.5 1 str|A\n",
    );
}

#[test]
fn snprintf_truncates_and_terminates_inside_the_buffer() {
    let src = r#"
extern "C" {
    unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
}
@requires(cap > 0)
@requires(cap <= out.len)
fn fmt_pair(out: slice(u8), cap: usize, a: i64, b: u32) -> i32 {
    unsafe {
        let p: rawm(u8) = cast(rawm(u8), addrm(at(out, cast(usize, 0))));
        return snprintf(p, cap, cstr("%lld:%u"), a, b);
    }
}
// Values from the command line (absent: the fallback), so the C
// compiler can't see the truncation coming (-Wformat-truncation).
fn arg(name: raw(u8), fallback: i32) -> i32 {
    return cli::flag_int(name, fallback);
}
fn main() -> i32 {
    let buf: slice(u8) = bytes("........");
    let p: raw(u8) = null(raw(u8));
    unsafe {
        p = cast(raw(u8), addr(at(buf, cast(usize, 0))));
    }
    let n: i32 = fmt_pair(buf, cast(usize, 8), cast(i64, arg(cstr("a"), -12)), cast(u32, arg(cstr("b"), 345)));
    unsafe {
        discard(printf(cstr("%d [%s]\n"), n, p));
    }
    // Needs 12 bytes: cut to 7 and a NUL.
    n = fmt_pair(buf, cast(usize, 8), cast(i64, arg(cstr("c"), 1234567)), cast(u32, arg(cstr("d"), 89)));
    unsafe {
        discard(printf(cstr("%d [%s]\n"), n, p));
    }
    // cap 1 writes only the NUL.
    n = fmt_pair(buf, cast(usize, arg(cstr("cap"), 1)), cast(i64, arg(cstr("e"), 5)), cast(u32, arg(cstr("f"), 6)));
    unsafe {
        discard(printf(cstr("%d [%s] %c\n"), n, p, at(buf, cast(usize, 1))));
    }
    return 0;
}
"#;
    check(src, End::Exit(0), "7 [-12:345]\n10 [1234567]\n3 [] 2\n");
}

#[test]
fn a_cap_past_the_buffer_is_stopped_before_snprintf_runs() {
    let src = r#"
extern "C" {
    unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;
}
@requires(cap <= out.len)
fn fmt_into(out: slice(u8), cap: usize, v: i32) -> i32 {
    unsafe {
        let p: rawm(u8) = cast(rawm(u8), addrm(at(out, cast(usize, 0))));
        return snprintf(p, cap, cstr("%d"), v);
    }
}
fn main() -> i32 {
    let buf: slice(u8) = bytes("....");
    let cap: usize = cast(usize, cli::flag_int(cstr("cap"), 64));
    return fmt_into(buf, cap, cli::flag_int(cstr("v"), 123456789));
}
"#;
    check_at(src, VerifyLevel::V1, End::Contract, "");
    check(src, End::Contract, "");
}

#[test]
fn variadic_arguments_are_cast_to_their_promoted_c_types() {
    let src = r#"
struct P { x: i32, }
extern "C" {
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
    unsafe fn my_log(level: i32, fmt: raw(u8), ...) -> void;
}
fn main() -> i32 {
    let p: P = P { x: 1 };
    let w: rawm(u8) = null(rawm(u8));
    unsafe {
        let q: raw(P) = cast(raw(P), addr(p));
        discard(printf(cstr("%d %lld %llu %u %f %p %s %d\n"), cast(i16, 1), cast(i64, 2),
            cast(u64, 3), cast(u32, 4), cast(f32, 5.0), q, w, true));
        my_log(1, cstr("%d"), cast(u8, 2));
    }
    return 0;
}
"#;
    let c = emit(src, VerifyLevel::V2);
    for want in [
        "((int)",
        "((long long)",
        "((unsigned long long)",
        "((unsigned int)",
        "((double)",
        "((void*)q)",
        "((char*)w)",
        "((int)true)",
        // A variadic extern no header declares gets a `...` prototype.
        "void my_log(int32_t level, const uint8_t* fmt, ...);",
    ] {
        assert!(c.contains(want), "missing `{want}` in:\n{c}");
    }
}

#[test]
fn variadic_misuse_is_rejected() {
    let fastc_fn = "fn f(a: i32, ...) -> i32 { return a; }\nfn main() -> i32 { return 0; }";
    assert!(
        error(fastc_fn).contains("only allowed on C functions declared in an `extern` block"),
        "{}",
        error(fastc_fn)
    );
    let trait_fn = "trait T { fn f(self: ref(Self), ...) -> i32; }\nfn main() -> i32 { return 0; }";
    assert!(
        error(trait_fn).contains("only allowed on C functions"),
        "{}",
        error(trait_fn)
    );
    let no_named = "extern \"C\" { unsafe fn f(...) -> i32; }\nfn main() -> i32 { return 0; }";
    assert!(
        error(no_named).contains("at least one named parameter"),
        "{}",
        error(no_named)
    );
    let not_last =
        "extern \"C\" { unsafe fn f(a: i32, ..., b: i32) -> i32; }\nfn main() -> i32 { return 0; }";
    assert!(
        error(not_last).contains("`...` must be the last parameter"),
        "{}",
        error(not_last)
    );
    let decl = "extern \"C\" { unsafe fn printf(fmt: raw(u8), ...) -> i32; }\n";
    for (body, want) in [
        (
            "let s: slice(u8) = bytes(\"x\");\nunsafe { discard(printf(cstr(\"%d\"), s)); }",
            "argument 2 has type `slice(u8)`, which can't be passed through `...`",
        ),
        (
            "let x: i32 = 1;\nunsafe { discard(printf(cstr(\"%d\"), addr(x))); }",
            "argument 2 has type `ref(i32)`",
        ),
        (
            "unsafe { discard(printf(cstr(\"%d\"), some(1))); }",
            "argument 2 has type `opt(i32)`",
        ),
        (
            "unsafe { discard(printf()); }",
            "'printf' takes at least 1 argument but 0 were given",
        ),
        (
            "discard(printf(cstr(\"x\"), 1));",
            "call to unsafe function requires unsafe block",
        ),
        (
            "let f: unsafe fn(raw(u8)) -> i32 = printf;\ndiscard(f);",
            "variadic extern function 'printf' can only be called, not used as a value",
        ),
    ] {
        let src = format!("{decl}fn main() -> i32 {{\n{body}\nreturn 0;\n}}\n");
        let e = error(&src);
        assert!(e.contains(want), "want `{want}` for\n{src}\ngot {e}");
    }
}

#[test]
fn variadic_externs_round_trip_through_fmt() {
    let src = "extern \"C\" {\n    unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;\n}\n\nfn f(p: raw(u8)) -> bool {\n    return (p == null(raw(u8)));\n}\n";
    let formatted = fastc::format(src, "t.fc").expect("formats");
    assert_eq!(formatted, src);
}

// ---------------------------------------------------------------------
// #176: null(T)
// ---------------------------------------------------------------------

#[test]
fn null_compares_and_passes_for_any_raw_pointer_type() {
    let src = r#"
opaque FILE;
struct P { x: i32, }
extern "C" {
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn strtol(s: raw(u8), endp: rawm(rawm(u8)), base: i32) -> i64;
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
}
fn is_missing(f: rawm(FILE)) -> bool {
    return (f == null(rawm(FILE)));
}
fn main() -> i32 {
    let p: P = P { x: 3 };
    let a: raw(P) = null(raw(P));
    let b: rawm(P) = null(rawm(P));
    let n: i64 = cast(i64, 0);
    let missing: bool = false;
    unsafe {
        b = cast(rawm(P), addrm(p));
        missing = is_missing(fopen(cstr("/nonexistent/fastc/test"), cstr("rb")));
        n = strtol(cstr("41"), null(rawm(rawm(u8))), 10);
    }
    if (!missing) { return 1; }
    if (a != null(raw(P))) { return 2; }
    if (b == null(rawm(P))) { return 3; }
    let null: i32 = 1;
    unsafe {
        discard(printf(cstr("%lld\n"), n + cast(i64, null)));
    }
    return 0;
}
"#;
    check(src, End::Exit(0), "42\n");
}

#[test]
fn a_null_precondition_is_checked_at_runtime_and_never_proven() {
    let src = r#"
@requires(p != null(raw(u8)))
fn first(p: raw(u8)) -> u8 {
    unsafe {
        return deref(p);
    }
}
@ensures(result != null(rawm(i32)))
fn pick(p: rawm(i32), q: rawm(i32)) -> rawm(i32) {
    if (p == null(rawm(i32))) {
        return q;
    }
    return p;
}
fn main() -> i32 {
    let s: raw(u8) = cstr("A");
    if (cli::flag_int(cstr("null"), 1) == 1) {
        s = null(raw(u8));
    }
    let b: u8 = first(s);
    return cast(i32, b);
}
"#;
    check_at(src, VerifyLevel::V1, End::Contract, "");
    check(src, End::Contract, "");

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
    for (f, kind) in [
        ("first", ObligationKind::Requires),
        ("pick", ObligationKind::Ensures),
    ] {
        let ob = report
            .obligations
            .iter()
            .find(|o| o.function == f && o.kind == kind)
            .unwrap_or_else(|| panic!("no {kind:?} obligation for {f}"));
        assert!(
            matches!(ob.status, Status::Runtime { .. } | Status::Unknown { .. }),
            "{f}: a clause about a pointer must keep its check: {:?}",
            ob.status
        );
    }
    // No obligation mentioning a null pointer is ever proven or disproved.
    let mentions_null =
        |o: &&fastc::discharge::ContractObligation| format!("{:?}", o.expr).contains("Null {");
    let null_obligations: Vec<_> = report.obligations.iter().filter(mentions_null).collect();
    assert!(null_obligations.len() >= 2, "{:?}", report.obligations);
    for ob in null_obligations {
        assert!(
            !matches!(ob.status, Status::Proven { .. } | Status::Disproved { .. }),
            "{}: {:?}",
            ob.id,
            ob.status
        );
    }
    // The C still checks the precondition at V2.
    let c = emit(src, VerifyLevel::V2);
    assert!(c.contains("(p != ((const uint8_t*)0))"), "{c}");
}

#[test]
fn null_needs_a_raw_pointer_type() {
    for (ty, shown) in [
        ("i32", "i32"),
        ("ref(i32)", "ref(i32)"),
        ("slice(u8)", "slice(u8)"),
    ] {
        let src =
            format!("fn main() -> i32 {{\n    let x: {ty} = null({ty});\n    return 0;\n}}\n");
        let e = error(&src);
        assert!(
            e.contains(&format!("`null` needs a raw pointer type, got `{shown}`")),
            "{src}\n{e}"
        );
    }
    let named =
        "opaque FILE;\nfn main() -> i32 {\n    let f: rawm(FILE) = null(FILE);\n    return 0;\n}\n";
    assert!(
        error(named).contains("`null(rawm(FILE))`"),
        "{}",
        error(named)
    );
}

#[test]
fn null_is_not_a_keyword() {
    let src = r#"
struct S { null: i32, }
fn null(x: i32) -> i32 { return (x + 1); }
fn main() -> i32 {
    let s: S = S { null: 2 };
    let n: i32 = null(s.null);
    return (n - 3);
}
"#;
    check(src, End::Exit(0), "");
}
