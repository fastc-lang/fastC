//! Regressions for holes in safe fastC closed in 1.4: programs that
//! compiled and read or wrote out of bounds, silently used a value the
//! program never stated, called C without `unsafe`, or skipped checking.
//!
//! - #197: `vec::get` / `vec::swap` index past the end of the buffer.
//!   Their `@requires(i < len)` traps; built with AddressSanitizer and
//!   UBSan, an out-of-range index stops the program with the contract
//!   message and no sanitizer report.
//! - #191: a struct literal that leaves out a field.
//! - #167: a plain `fn` in an `extern` block called without `unsafe`.
//! - #192: a closure capturing a binding's initial literal after the
//!   binding was reassigned.
//! - #172: enum variants that carry data (supported since 1.6, RFC 0011).
//! - #190: `@test` functions and `test { }` blocks not type-checked.
//!
//! The runtime tests are skipped (with a message) when no C compiler
//! with AddressSanitizer is installed. Generated C targets POSIX, so
//! Windows CI doesn't run integration tests.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// `fastc compile` `source`: the C, or the diagnostics.
fn compile(dir: &Path, name: &str, source: &str) -> Result<PathBuf, String> {
    let src = dir.join(format!("{name}.fc"));
    let c_file = dir.join(format!("{name}.c"));
    std::fs::write(&src, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(c_file)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn rejected(name: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    match compile(dir.path(), name, source) {
        Ok(_) => panic!("{name} was accepted; expected `{expected}`"),
        Err(e) => assert!(
            e.contains(expected),
            "{name} rejected without `{expected}`:\n{e}"
        ),
    }
}

/// The C compilers (`gcc`, `clang`) that build and run a program with
/// `-fsanitize=address,undefined`.
fn sanitizing_compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    ["gcc", "clang"]
        .into_iter()
        .filter(|cc| {
            let bin = dir.join(format!("probe_{cc}"));
            Command::new(cc)
                .args(["-fsanitize=address,undefined"])
                .arg(&probe)
                .arg("-o")
                .arg(&bin)
                .output()
                .is_ok_and(|o| o.status.success())
                && Command::new(&bin)
                    .output()
                    .is_ok_and(|o| o.status.success())
        })
        .map(String::from)
        .collect()
}

/// Compile `source` and run it, built by each sanitizing C compiler with
/// `-Wall -Werror`: `(compiler, exit code, stderr)` per build. `None`
/// when there is no such compiler.
fn run_sanitized(name: &str, source: &str) -> Option<Vec<(String, Option<i32>, String)>> {
    let dir = tempfile::tempdir().unwrap();
    let ccs = sanitizing_compilers(dir.path());
    if ccs.is_empty() {
        eprintln!("skipping {name}: no C compiler with -fsanitize=address,undefined");
        return None;
    }
    let c_file = compile(dir.path(), name, source).unwrap_or_else(|e| panic!("{name}:\n{e}"));
    let mut runs = Vec::new();
    for cc in ccs {
        let bin = dir.path().join(format!("{name}_{cc}"));
        let out = Command::new(&cc)
            .args(["-std=c11", "-Wall", "-Werror", "-g", "-I"])
            .arg(workspace_root().join("runtime"))
            .args([
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
                "-fno-omit-frame-pointer",
            ])
            .arg(&c_file)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{cc} {name}.c failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = Command::new(&bin)
            .env("ASAN_OPTIONS", "detect_leaks=0")
            .output()
            .unwrap();
        runs.push((
            cc,
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Some(runs)
}

fn assert_no_sanitizer_report(cc: &str, stderr: &str) {
    assert!(
        !stderr.contains("AddressSanitizer") && !stderr.contains("runtime error"),
        "{cc}: sanitizer report:\n{stderr}"
    );
}

/// The program stops on a violated contract whose message contains
/// `clause`, before any out-of-bounds access.
fn assert_traps(name: &str, source: &str, clause: &str) {
    for (cc, code, stderr) in run_sanitized(name, source).into_iter().flatten() {
        assert_no_sanitizer_report(&cc, &stderr);
        assert!(
            stderr.contains("contract violated") && stderr.contains(clause),
            "{cc}: {name} did not stop on `{clause}` (exit {code:?}):\n{stderr}"
        );
        assert_ne!(code, Some(0), "{cc}: {name} exited 0");
    }
}

/// The program runs cleanly and exits with `expected`.
fn assert_exits(name: &str, source: &str, expected: i32) {
    for (cc, code, stderr) in run_sanitized(name, source).into_iter().flatten() {
        assert_no_sanitizer_report(&cc, &stderr);
        assert_eq!(code, Some(expected), "{cc}: {name}:\n{stderr}");
    }
}

// --- #197: vec::get and vec::swap ---

#[test]
fn vec_get_past_the_end_traps() {
    assert_traps(
        "vec_get_oob",
        r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 7);
    return vec::get(addr(v), cast(usize, 5));
}
"#,
        "vec::get_i32",
    );
}

#[test]
fn vec_get_at_len_traps() {
    // One past the last element: the classic off-by-one.
    assert_traps(
        "vec_get_at_len",
        r#"
fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), cast(u8, 1));
    vec::push(addrm(v), cast(u8, 2));
    let n: usize = vec::len(addr(v));
    return cast(i32, vec::get(addr(v), n));
}
"#,
        "@requires(i < (deref(v)).len)",
    );
}

#[test]
fn vec_get_on_an_empty_vec_traps() {
    assert_traps(
        "vec_get_empty",
        r#"
fn main() -> i32 {
    let v: Vec[i64] = vec::new(cast(i64, 0));
    return cast(i32, vec::get(addr(v), cast(usize, 0)));
}
"#,
        "vec::get_i64",
    );
}

#[test]
fn vec_swap_past_the_end_traps() {
    for (name, i, j, clause) in [
        ("vec_swap_oob_i", "3", "0", "@requires(i < (deref(v)).len)"),
        ("vec_swap_oob_j", "0", "2", "@requires(j < (deref(v)).len)"),
    ] {
        let src = format!(
            r#"
fn main() -> i32 {{
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::swap(addrm(v), cast(usize, {i}), cast(usize, {j}));
    return vec::get(addr(v), cast(usize, 0));
}}
"#
        );
        assert_traps(name, &src, clause);
    }
}

#[test]
fn vec_get_and_swap_in_range_run_cleanly() {
    assert_exits(
        "vec_in_range",
        r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let i: i32 = 0;
    while (i < 10) {
        vec::push(addrm(v), (i * 3));
        i = (i + 1);
    }
    vec::swap(addrm(v), cast(usize, 0), cast(usize, 9));
    let total: i32 = 0;
    let k: usize = cast(usize, 0);
    while (k < vec::len(addr(v))) {
        total = (total + vec::get(addr(v), k));
        k = (k + cast(usize, 1));
    }
    let first: i32 = vec::get(addr(v), cast(usize, 0));
    vec::release(addrm(v));
    return ((total - 135) + first);
}
"#,
        27,
    );
}

// --- #191: struct literals ---

#[test]
fn struct_literal_with_missing_fields_is_rejected() {
    rejected(
        "missing_one",
        r#"
struct Point { x: f64, y: f64 }
fn main() -> i32 {
    let p: Point = Point { x: 1.0 };
    return cast(i32, p.y);
}
"#,
        "missing field `y` in struct literal of `Point`",
    );
    rejected(
        "missing_two",
        r#"
struct P3 { x: i32, y: i32, z: i32 }
fn main() -> i32 { let p: P3 = P3 { y: 1 }; return p.y; }
"#,
        "missing fields `x`, `z` in struct literal of `P3`",
    );
    // A generic struct, typed from its context.
    rejected(
        "missing_generic",
        r#"
struct Box[T] { w: T, extra: i32, }
fn main() -> i32 { let b: Box[i64] = Box { w: cast(i64, 1) }; return b.extra; }
"#,
        "missing field `extra` in struct literal of `Box`",
    );
}

#[test]
fn struct_literal_with_a_repeated_field_is_rejected() {
    rejected(
        "repeated",
        r#"
struct P { x: i32, y: i32 }
fn main() -> i32 { let p: P = P { x: 1, y: 2, x: 3 }; return p.x; }
"#,
        "field `x` is given more than once in `P`",
    );
}

#[test]
fn complete_struct_literals_still_compile() {
    assert_exits(
        "complete_literal",
        r#"
struct P { x: i32, y: i32 }
fn main() -> i32 { let p: P = P { y: 2, x: 40 }; return (p.x + p.y); }
"#,
        42,
    );
}

// --- #167: extern functions ---

#[test]
fn plain_extern_fn_requires_unsafe() {
    rejected(
        "extern_plain",
        r#"
extern "C" {
    fn strlen(s: raw(u8)) -> usize;
}
fn main() -> i32 {
    let n: usize = strlen(cstr("hi"));
    return cast(i32, n);
}
"#,
        "call to unsafe function requires unsafe block",
    );
    // Through a module's extern block too.
    rejected(
        "extern_plain_mod",
        r#"
mod c {
    extern "C" {
        fn abs(x: i32) -> i32;
    }
    pub fn f(x: i32) -> i32 { return abs(x); }
}
fn main() -> i32 { return c::f(-3); }
"#,
        "call to unsafe function requires unsafe block",
    );
}

#[test]
fn plain_extern_fn_is_not_a_safe_fn_value() {
    // Its type is an unsafe fn type, so it cannot be passed where a
    // safe function pointer is expected and then called from safe code.
    let dir = tempfile::tempdir().unwrap();
    let r = compile(
        dir.path(),
        "extern_as_value",
        r#"
extern "C" {
    fn abs(x: i32) -> i32;
}
fn apply(f: fn(i32) -> i32, x: i32) -> i32 { return f(x); }
fn main() -> i32 { return apply(abs, -3); }
"#,
    );
    assert!(r.is_err(), "an extern fn was accepted as a safe fn value");
}

#[test]
fn plain_extern_fn_in_unsafe_block_runs() {
    assert_exits(
        "extern_in_unsafe",
        r#"
extern "C" {
    fn strlen(s: raw(u8)) -> usize;
}
fn main() -> i32 {
    unsafe {
        return cast(i32, strlen(cstr("four")));
    }
}
"#,
        4,
    );
}

// --- #192: closure captures ---

#[test]
fn closure_capture_of_a_reassigned_binding_is_rejected() {
    let cases = [
        (
            "reassigned_before",
            r#"
fn main() -> i32 {
    let step: i32 = 10;
    step = 11;
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + step); };
    return f(0);
}
"#,
        ),
        (
            "reassigned_after",
            r#"
fn main() -> i32 {
    let step: i32 = 10;
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + step); };
    step = 11;
    return f(0);
}
"#,
        ),
        (
            "reassigned_in_loop",
            r#"
fn main() -> i32 {
    let step: i32 = 10;
    let total: i32 = 0;
    let i: i32 = 0;
    while (i < 3) {
        let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + step); };
        total = (total + f(0));
        step = (step + 1);
        i = (i + 1);
    }
    return total;
}
"#,
        ),
        (
            "mutably_borrowed",
            r#"
fn bump(p: mref(i32)) -> void { deref(p) = 11; }
fn main() -> i32 {
    let step: i32 = 10;
    bump(addrm(step));
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + step); };
    return f(0);
}
"#,
        ),
        (
            "for_step",
            r#"
fn main() -> i32 {
    let k: i32 = 0;
    for (k = 0; k < 3; k = (k + 1)) { }
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + k); };
    return f(0);
}
"#,
        ),
        (
            // An inner non-literal `let` shadows an outer literal one.
            "shadowed_by_non_literal",
            r#"
fn seven() -> i32 { return 7; }
fn main() -> i32 {
    let k: i32 = 3;
    if (true) {
        let k: i32 = seven();
        let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + k); };
        return f(0);
    }
    return k;
}
"#,
        ),
    ];
    for (name, src) in cases {
        rejected(name, src, "a closure can only refer to an");
    }
}

#[test]
fn closure_capture_of_a_constant_binding_still_works() {
    // `step` is never assigned, so its literal is inlined. The closure's
    // own `let n` shadows the outer `n`, and its parameter `m` shadows
    // the outer `m`: neither is replaced by the outer literal.
    assert_exits(
        "constant_capture",
        r#"
fn apply(f: fn(i32) -> i32, x: i32) -> i32 { return f(x); }
fn main() -> i32 {
    let step: i32 = 10;
    let n: i32 = 1000;
    let m: i32 = 2000;
    let f: fn(i32) -> i32 = |x: i32| -> i32 { return (x + step); };
    let g: fn(i32) -> i32 = |x: i32| -> i32 { let n: i32 = (x * 2); return n; };
    let h: fn(i32) -> i32 = |m: i32| -> i32 { return (m + 1); };
    return ((apply(f, 1) + apply(g, 5)) + apply(h, 9));
}
"#,
        31,
    );
}

// --- #172: enum variants with data ---

#[test]
fn enum_variant_with_data_compiles_and_runs() {
    // Since 1.6 (RFC 0011) the program of #172 compiles to valid C and a
    // payload is read back by `match`.
    assert_exits(
        "payload_enum",
        r#"
enum Message { Text(i32), Empty, }
fn len(m: Message) -> i32 {
    match m {
        Message_Text(n) => { return n; }
        Message_Empty => { return 0; }
    }
}
fn main() -> i32 { let m: Message = Message_Empty; discard(m); return len(Message_Text(7)) - 7; }
"#,
        0,
    );
    // A payload variant used without its payload is still an error.
    rejected(
        "payload_enum_no_payload",
        r#"
mod m { pub enum Shape { Circle(f64), Rect(f64, f64), } }
use m::{Shape, Shape_Circle};
fn main() -> i32 { let s: Shape = Shape_Circle; discard(s); return 0; }
"#,
        "carries data",
    );
}

#[test]
fn unit_enums_still_compile() {
    assert_exits(
        "unit_enum",
        r#"
enum Light { Red, Green, }
fn secs(l: Light) -> i32 {
    switch (l) {
        case Light_Red: { return 30; }
        case Light_Green: { return 25; }
    }
}
fn main() -> i32 { return secs(Light_Green); }
"#,
        25,
    );
}

// --- #190: test functions ---

#[test]
fn test_functions_are_type_checked() {
    rejected(
        "test_attr_undefined",
        r#"
@test
fn t() -> void {
    nonsense(1);
}
fn main() -> i32 { return 0; }
"#,
        "undefined name 'nonsense'",
    );
    rejected(
        "test_block_undefined",
        r#"
test {
    fn u() -> i32 {
        return undefined_thing;
    }
}
fn main() -> i32 { return 0; }
"#,
        "undefined name 'undefined_thing'",
    );
    rejected(
        "test_type_error",
        r#"
fn isqrt(n: i32) -> i32 { return n; }
@test
fn bad() -> bool { return isqrt(true); }
fn main() -> i32 { return 0; }
"#,
        "type mismatch",
    );
    rejected(
        "test_method",
        r#"
struct P { x: i32 }
impl P {
    @test
    fn check(self: ref(Self)) -> i32 { return missing; }
}
fn main() -> i32 { return 0; }
"#,
        "undefined name 'missing'",
    );
}

#[test]
fn test_functions_are_checked_by_fastc_check() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("t.fc");
    std::fs::write(
        &src,
        "@test\nfn t() -> i32 { return nope; }\nfn main() -> i32 { return 0; }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("check")
        .arg(&src)
        .output()
        .unwrap();
    assert!(!out.status.success(), "fastc check accepted a broken test");
    assert!(String::from_utf8_lossy(&out.stderr).contains("undefined name 'nope'"));
}

#[test]
fn valid_test_functions_are_left_out_of_the_c() {
    let dir = tempfile::tempdir().unwrap();
    let c = compile(
        dir.path(),
        "tests_ok",
        r#"
fn isqrt(n: i32) -> i32 {
    let r: i32 = 0;
    while (((r + 1) * (r + 1)) <= n) {
        r = (r + 1);
    }
    return r;
}
@test
fn isqrt_zero_is_zero() -> bool {
    return (isqrt(0) == 0);
}
test {
    fn isqrt_of_nine() -> bool {
        let f: fn(i32) -> i32 = |x: i32| -> i32 { return isqrt(x); };
        return (f(9) == 3);
    }
}
fn main() -> i32 { return isqrt(16); }
"#,
    )
    .unwrap();
    let c = std::fs::read_to_string(c).unwrap();
    for name in ["isqrt_zero_is_zero", "isqrt_of_nine", "__lambda_"] {
        assert!(!c.contains(name), "`{name}` leaked into the C:\n{c}");
    }
    assert_exits(
        "tests_ok_run",
        r#"
fn isqrt(n: i32) -> i32 {
    let r: i32 = 0;
    while (((r + 1) * (r + 1)) <= n) {
        r = (r + 1);
    }
    return r;
}
test {
    fn isqrt_of_nine() -> bool {
        let f: fn(i32) -> i32 = |x: i32| -> i32 { return isqrt(x); };
        return (f(9) == 3);
    }
}
fn main() -> i32 { return isqrt(16); }
"#,
        4,
    );
}
