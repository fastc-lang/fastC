//! Runtime regressions: programs that once compiled to C that was
//! invalid or had undefined behaviour, built under
//! `-fsanitize=undefined` (aborting on the first report) with every
//! available C compiler and run, checking their output. MSVC and
//! clang-cl (Windows) build them without the sanitizer.
//!
//! - #151: generic struct literals typed from non-literal fields.
//! - #153: pointers to arrays, arrays of arrays, array copies.
//! - #154: integer parsing in `cli`, `json`, `toml` and `io` at the
//!   edges of each width (MIN, MAX, one past each, too many digits).
//!
//! Skipped (with a message) when no C compiler is installed.

mod common;

use common::{exe_path, workspace_root};
use std::path::{Path, PathBuf};
use std::process::Command;

/// UBSan, aborting on the first report. Not with mingw gcc, which has
/// no UBSan runtime.
fn sanitizer_flags() -> &'static [&'static str] {
    if cfg!(windows) {
        &[]
    } else {
        &["-fsanitize=undefined", "-fno-sanitize-recover=all"]
    }
}

/// Compile `source` with fastc, then with each C compiler under UBSan.
/// Returns one binary per compiler.
fn build(name: &str, source: &str, dir: &Path) -> Vec<PathBuf> {
    build_with(name, source, dir, &[])
}

/// [`build`], linking with `libs` too (GNU-style drivers only: the C
/// runtime has libm on Windows).
fn build_with(name: &str, source: &str, dir: &Path, libs: &[&str]) -> Vec<PathBuf> {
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
    assert!(
        out.status.success(),
        "fastc compile {name} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut bins = Vec::new();
    let runtime = workspace_root().join("runtime");
    for cc in common::compilers() {
        let bin = exe_path(dir, &format!("{name}_{}", cc.name));
        let mut flags: Vec<&str> = sanitizer_flags().to_vec();
        if !cc.is_msvc_like() {
            flags.extend_from_slice(libs);
        }
        cc.must_build(name, &c_file, &[&runtime], &bin, &flags);
        bins.push(bin);
    }
    bins
}

/// Run `bin` with `args`: (exit code, stdout). Fails on any UBSan report.
fn run(bin: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(bin).args(args).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("runtime error"),
        "{} {:?}: UBSan report:\n{stderr}",
        bin.display(),
        args
    );
    // POSIX keeps the low 8 bits of `main`'s return value; Windows keeps
    // all 32. Compare what POSIX sees.
    (
        out.status.code().expect("exited normally") & 0xFF,
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn skip_without_cc() -> bool {
    if common::compilers().is_empty() {
        eprintln!("skipping: no C compiler");
        return true;
    }
    false
}

/// #151: each literal's `w` gets the type its context fixes, and the
/// program sums them: 1+3+2+4+5+6+10+12+12+9+3+'h'(104)+8 = 179.
#[test]
fn generic_struct_literals_take_their_context_type() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
struct Box[T] { w: T, extra: i32, }
struct Pair[A, B] { a: A, b: B, }
struct Outer { inner: Box[i64], n: i32, }
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i64 { return cast(i64, self.x); }
}
mod m {
    pub struct G[T] { v: T, }
    pub fn mk(x: u16) -> G[u16] { return G { v: x }; }
}
use m::G;
fn get() -> i64 { return cast(i64, 3); }
fn take(b: Box[u8]) -> i32 { return cast(i32, b.w); }
fn from_param(x: i64) -> Box[i64] { return Box { w: x, extra: 7 }; }
fn from_local() -> Box[u32] {
    let y: u32 = cast(u32, 2);
    let b: Box[u32] = Box { w: y, extra: 1 };
    return b;
}
fn from_call() -> Box[i64] { return Box { w: get(), extra: 7 }; }
fn generic[T](x: T) -> Box[T] { return Box { w: x, extra: 1 }; }
fn nested(x: i64, f: f32) -> opt(Pair[Box[i64], f32]) {
    return some(Pair { a: Box { w: x, extra: 0 }, b: f });
}
fn in_field(x: i64) -> Outer { return Outer { inner: Box { w: x, extra: 2 }, n: 1 }; }
fn as_arg(c: u8) -> i32 { return take(Box { w: c, extra: 0 }); }
fn method(p: ref(P)) -> i64 { let b: Box[i64] = Box { w: p.get(), extra: 0 }; return b.w; }
fn no_context(x: i64) -> i64 { return (Box { w: x, extra: 0 }).w; }
fn literals() -> i32 { return (Box { w: (1 + 2), extra: 0 }).w; }
fn text() -> u8 { let s: slice(u8) = (Box { w: bytes("hi"), extra: 0 }).w; return at(s, cast(usize, 0)); }
fn assign(x: i64) -> i64 {
    let b: Box[i64] = from_param(x);
    b = Box { w: (x + cast(i64, 1)), extra: 0 };
    return b.w;
}
fn main() -> i32 {
    let b: Box[i64] = from_param(cast(i64, 1));
    let g: Box[i16] = generic(cast(i16, 4));
    let p: P = P { x: 5 };
    let o: Outer = in_field(cast(i64, 6));
    let n: opt(Pair[Box[i64], f32]) = nested(cast(i64, 8), cast(f32, 1.0));
    let mg: G[u16] = m::mk(cast(u16, 9));
    let t: i64 = ((b.w + from_call().w) + (cast(i64, from_local().w) + cast(i64, g.w)));
    let u: i64 = ((method(addr(p)) + o.inner.w) + (no_context(cast(i64, 10)) + assign(cast(i64, 11))));
    let v: i32 = ((as_arg(cast(u8, 12)) + cast(i32, mg.v)) + (literals() + cast(i32, text())));
    if let q = unwrap_checked(n) { return cast(i32, ((t + u) + (cast(i64, v) + q.a.w))); }
    return 0;
}
"#;
    for bin in build("generic_literals", src, dir.path()) {
        assert_eq!(run(&bin, &[]).0, 179, "{}", bin.display());
    }
}

/// #151 with constructor inference: `ok`/`err`/`some`/`none` fields of
/// generic struct literals typed from context: 4+10+5+100+9+7+1000.
#[test]
fn generic_struct_literals_with_constructor_fields() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
enum E { Bad, Worse, }
struct Box[T] { w: T, extra: i32, }
struct Two[A, B] { a: A, b: B, }
fn mk(x: i64) -> Box[res(i64, E)] { return Box { w: ok(x), extra: 1 }; }
fn bad() -> Box[res(i64, E)] { return Box { w: err(E_Worse), extra: 2 }; }
fn maybe(x: u8) -> Box[opt(u8)] {
    if (x > cast(u8, 3)) { return Box { w: some(x), extra: 0 }; }
    return Box { w: none(u8), extra: 0 };
}
fn two(x: i64) -> Two[opt(i64), res(u16, E)] { return Two { a: some(x), b: err(E_Bad) }; }
fn main() -> i32 {
    let b: Box[res(i64, E)] = mk(cast(i64, 4));
    let c: Box[res(i64, E)] = bad();
    let l: Box[opt(i32)] = Box { w: some(5), extra: 0 };
    let r: Box[res(i32, E)] = Box { w: err(E_Bad), extra: 0 };
    let t: Two[opt(i64), res(u16, E)] = two(cast(i64, 7));
    let total: i64 = unwrap_or(b.w, cast(i64, 0));
    if let err(e) = c.w { total = (total + cast(i64, 10)); }
    total = (total + cast(i64, unwrap_or(l.w, 0)));
    if (is_err(r.w)) { total = (total + cast(i64, 100)); }
    total = (total + cast(i64, unwrap_or(maybe(cast(u8, 9)).w, cast(u8, 0))));
    total = (total + unwrap_or(t.a, cast(i64, 0)));
    if (is_err(t.b)) { total = (total + cast(i64, 1000)); }
    return cast(i32, total);
}
"#;
    for bin in build("generic_constructors", src, dir.path()) {
        assert_eq!(run(&bin, &[]).0, 1135 % 256, "{}", bin.display());
    }
}

/// #153: reads and writes through `ref`/`mref` to arrays and arrays of
/// arrays, and arrays copied by value: a callee's write to its array
/// parameter stays local. The program prints the values it computed.
#[test]
fn arrays_behind_refs_and_by_value() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
struct H { a: arr(i32, 4), m: arr(arr(i32, 3), 2), n: i32, }
struct R { p: ref(arr(i32, 4)), }
fn sum(a: ref(arr(i32, 4))) -> i32 {
    return (at(deref(a), cast(usize, 0)) + at(deref(a), cast(usize, 3)));
}
fn set(a: mref(arr(i32, 4)), i: usize, v: i32) -> void { at(deref(a), i) = v; }
fn fill(a: mref(arr(i32, 4)), b: ref(arr(i32, 4))) -> void { deref(a) = deref(b); }
fn row(h: ref(H), i: usize) -> ref(arr(i32, 3)) { return addr(at(h.m, i)); }
fn rowm(h: mref(H)) -> mref(arr(i32, 3)) { return addrm(at(h.m, cast(usize, 1))); }
fn grid(g: ref(arr(arr(i32, 3), 2))) -> i32 {
    return at(at(deref(g), cast(usize, 1)), cast(usize, 2));
}
fn byval(a: arr(i32, 4)) -> i32 { at(a, cast(usize, 0)) = 100; return sum(addr(a)); }
fn mk(a: arr(i32, 4), m: arr(arr(i32, 3), 2)) -> H { return H { a: a, m: m, n: 1 }; }
fn via(r: ref(R)) -> i32 { return sum(r.p); }
fn apply(f: fn(ref(arr(i32, 4))) -> i32, a: ref(arr(i32, 4))) -> i32 { return f(a); }
fn show(x: i32) -> void { io::print_int(x); io::println(cstr("")); }
fn main() -> i32 {
    unsafe {
        let p: rawm(u8) = mem::alloc(cast(usize, 64));
        let q: rawm(H) = cast(rawm(H), p);
        let h: mref(H) = addrm(deref(q));
        let i: usize = cast(usize, 0);
        while (i < cast(usize, 4)) {
            set(addrm(h.a), i, (cast(i32, i) + 1));
            i = (i + cast(usize, 1));
        }
        at(deref(rowm(h)), cast(usize, 2)) = 7;
        at(at(h.m, cast(usize, 0)), cast(usize, 0)) = 5;
        let copy: arr(i32, 4) = h.a;
        show(sum(addr(copy)));
        show(byval(copy));
        show(sum(addr(copy)));
        let h2: H = mk(copy, h.m);
        set(addrm(h.a), cast(usize, 3), 40);
        show(sum(addr(h2.a)));
        fill(addrm(h2.a), addr(h.a));
        show(sum(addr(h2.a)));
        let rr: R = R { p: addr(h2.a) };
        show(grid(addr(h2.m)));
        show(at(deref(row(addr(h2), cast(usize, 0))), cast(usize, 0)));
        show(via(addr(rr)));
        show(apply(sum, addr(copy)));
        mem::free_bytes(p);
    }
    return 0;
}
"#;
    for bin in build("arrays", src, dir.path()) {
        let (code, out) = run(&bin, &[]);
        assert_eq!(code, 0, "{}", bin.display());
        assert_eq!(
            out.lines().collect::<Vec<_>>(),
            ["5", "104", "5", "5", "41", "7", "5", "41", "5"],
            "{}",
            bin.display()
        );
    }
}

/// #154: `cli::flag_int` (i32), `json::find_int` and `toml::find_int`
/// (i64) parse each width's MIN and MAX and fall back (42) one past
/// either end and on too many digits, with no signed overflow; printing
/// and JSON-encoding i32::MIN / i64::MIN doesn't overflow either.
#[test]
fn integer_parsing_at_the_edges_of_each_width() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
fn main() -> i32 {
    let v: i32 = cli::flag_int(cstr("v"), 42);
    io::print_int(v);
    io::println(cstr(""));
    let j: i64 = json::find_int(cli::flag_value(cstr("j")), cstr("n"), cast(i64, 42));
    io::print_i64(j);
    io::println(cstr(""));
    io::print_i64(toml::find_int(cli::flag_value(cstr("t")), cstr("n"), cast(i64, 42)));
    io::println(cstr(""));
    let b: JsonBuilder = json::new_builder();
    json::int_value(addrm(b), v);
    io::print_str(addr(b.out));
    io::println(cstr(""));
    json::release_builder(addrm(b));
    return 0;
}
"#;
    let cases: &[(&str, &str)] = &[
        ("-2147483648", "-2147483648"),
        ("2147483647", "2147483647"),
        ("-2147483647", "-2147483647"),
        ("2147483648", "42"),
        ("-2147483649", "42"),
        ("99999999999999999999999", "42"),
        ("0", "0"),
        ("-0", "0"),
        ("-7", "-7"),
        ("12x", "12"),
        ("-", "42"),
        ("x", "42"),
    ];
    let wide: &[(&str, &str)] = &[
        ("-9223372036854775808", "-9223372036854775808"),
        ("9223372036854775807", "9223372036854775807"),
        ("-9223372036854775807", "-9223372036854775807"),
        ("9223372036854775808", "42"),
        ("-9223372036854775809", "42"),
        ("18446744073709551616", "42"),
        ("99999999999999999999", "42"),
        ("000000000000000000001", "42"),
        ("00000000000000000001", "1"),
        ("-12", "-12"),
        ("x", "42"),
    ];
    let bins = build("int_parsing", src, dir.path());
    for bin in &bins {
        for (i, (input, want)) in cases.iter().enumerate() {
            let (w_in, w_want) = wide[i % wide.len()];
            let args = [
                format!("--v={input}"),
                format!("--j={{\"a\": 1, \"n\": {w_in}}}"),
                format!("--t=n = {w_in}"),
            ];
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let (code, out) = run(bin, &args);
            assert_eq!(code, 0, "{} {args:?}", bin.display());
            assert_eq!(
                out.lines().collect::<Vec<_>>(),
                [*want, w_want, w_want, *want],
                "{} {args:?}",
                bin.display()
            );
        }
    }
}

/// #393: `json::find_int` skips a string value whose text equals the
/// requested key instead of returning the fallback when no `:` follows.
#[test]
fn json_find_int_skips_matching_string_values() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
fn main() -> i32 {
    io::print_i64(json::find_int(cli::flag_value(cstr("j")), cli::flag_value(cstr("k")), cast(i64, 99)));
    io::println(cstr(""));
    return 0;
}
"#;
    let bins = build("json_val_match", src, dir.path());
    let cases: &[(&str, &str, &str)] = &[
        (r#"{"a": "b", "b": 5}"#, "b", "5"),
        (r#"{"type": "id", "id": 42}"#, "id", "42"),
        (r#"{"a": "b"}"#, "b", "99"),
    ];
    for bin in &bins {
        for (j, k, want) in cases {
            let args = [format!("--j={j}"), format!("--k={k}")];
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let (code, out) = run(bin, &args);
            assert_eq!(code, 0, "{} {args:?}", bin.display());
            assert_eq!(out.trim(), *want, "{} {args:?}", bin.display());
        }
    }
}

/// #158: `io::read_i64` and `io::read_int` parse stdin without
/// `scanf("%lld")` (undefined out of range): a value outside the type is
/// consumed whole and reads as 0, and the next read starts after it.
#[test]
fn stdin_integer_reads_at_the_edges() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
fn main() -> i32 {
    let i: i32 = 0;
    while (i < 8) {
        io::print_i64(io::read_i64());
        io::println(cstr(""));
        i = (i + 1);
    }
    let j: i32 = 0;
    while (j < 6) {
        io::print_int(io::read_int());
        io::println(cstr(""));
        j = (j + 1);
    }
    return 0;
}
"#;
    let input = "9223372036854775807 -9223372036854775808\n9223372036854775808 \
                 -9223372036854775809 99999999999999999999999 +5 -0 7\n\
                 2147483647 -2147483648 2147483648\t-2147483649 12";
    let want = [
        "9223372036854775807",
        "-9223372036854775808",
        "0",
        "0",
        "0",
        "5",
        "0",
        "7",
        "2147483647",
        "-2147483648",
        "0",
        "0",
        "12",
        "0",
    ];
    for bin in build("stdin_ints", src, dir.path()) {
        let mut child = Command::new(&bin)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            let mut pipe = child.stdin.take().unwrap();
            pipe.write_all(input.as_bytes()).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("runtime error"), "UBSan report:\n{stderr}");
        assert!(out.status.success(), "{} {:?}", bin.display(), out.status);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            stdout.lines().collect::<Vec<_>>(),
            want,
            "{}",
            bin.display()
        );
    }
}

/// #308: bugs found by rbrowse, built under UBSan and run.
/// - (1) a `return` in several cases of a `switch` in a function with an
///   `@ensures`, and two returns on one line, check each return;
/// - (3) `@ensures(result == result)` on an `f64` is checked at run time
///   (it is false for NaN), not reported as a tautology and dropped;
/// - (6) `math::floor` / `ceil` / `round` / `trunc` / `fmod` and libm
///   externs.
#[test]
fn rbrowse_switch_ensures_and_libm() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
extern "C" {
    /// C's `floor`, declared by <math.h>.
    fn floor(x: f64) -> f64;
}
@ensures(result >= 0)
fn pick(k: i32) -> i32 {
    switch (k) {
        case 1: return 10;
        case 2:
            let t: i32 = 20;
            return t;
        case 3:
            let u: i32 = (0 - 1);
            return u;
        default: return 0;
    }
}
@ensures(result > 0)
fn two(c: bool) -> i32 {
    if (c) { return 1; } return 2;
}
@ensures(result == result)
fn same(x: f64) -> f64 {
    return x;
}
fn main() -> i32 {
    let mode: i32 = cli::count();
    if (mode == 2) {
        return pick(3);
    }
    if (mode == 3) {
        let nan: f64 = math::fmod(1.0, 0.0);
        let s: f64 = same(nan);
        return 1;
    }
    let f: f64 = 0.0;
    unsafe { f = floor(2.5); }
    let good: bool = (((math::floor(-2.5) == -3.0) && (math::ceil(-2.5) == -2.0)) && ((math::round(2.5) == 3.0) && (math::trunc(-2.7) == -2.0)));
    let n: f64 = math::fmod(1.0, 0.0);
    if ((good && (math::fmod(-7.5, 2.0) == -1.5)) && ((n != n) && (f == 2.0))) {
        return ((pick(1) + pick(2)) + two(false));
    }
    return 1;
}
"#;
    for bin in build_with("rbrowse_308", src, dir.path(), &["-lm"]) {
        assert_eq!(run(&bin, &[]).0, 32, "{}", bin.display());
        let out = Command::new(&bin).arg("x").output().unwrap();
        assert!(
            !out.status.success(),
            "pick(3) returns -1: its @ensures fails"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("@ensures(result >= 0) in pick"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = Command::new(&bin).args(["x", "y"]).output().unwrap();
        assert!(!out.status.success(), "same(NaN) fails `result == result`");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("@ensures(result == result) in same"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Build `source` with the C compilers that take GNU-style flags (cc,
/// gcc, clang), under UBSan, adding `extra` (more sources, `-D`s).
fn build_gnu(name: &str, source: &str, dir: &Path, extra: &[&str]) -> Vec<PathBuf> {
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
    assert!(
        out.status.success(),
        "fastc compile {name} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let runtime = workspace_root().join("runtime");
    let mut bins = Vec::new();
    for cc in common::compilers()
        .into_iter()
        .filter(|c| !c.is_msvc_like())
    {
        let bin = exe_path(dir, &format!("{name}_{}", cc.name));
        let mut flags: Vec<&str> = sanitizer_flags().to_vec();
        flags.extend_from_slice(extra);
        cc.must_build(name, &c_file, &[&runtime], &bin, &flags);
        bins.push(bin);
    }
    bins
}

/// Run `bin` with `args`, expecting a runtime trap (a non-zero exit with
/// fastC's message), never a UBSan report.
fn traps(bin: &Path, args: &[&str]) {
    let out = Command::new(bin).args(args).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("runtime error"),
        "{args:?}: UBSan report:\n{stderr}"
    );
    assert!(!out.status.success(), "{args:?}: no trap");
    assert!(
        stderr.contains("runtime safety check failed"),
        "{args:?}: {stderr}"
    );
}

/// #403: the last digit of 4294967296 used to wrap the accumulator to
/// zero. Exercise the emitted code on Windows as well as UBSan hosts.
#[test]
fn unsigned_decimal_accumulator_checks_the_last_digit() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
fn decimal(digits: slice(u8)) -> u32 {
    let n: u32 = 0;
    for (let i: usize = 0; i < digits.len; i += 1) {
        let digit: u32 = cast(u32, at(digits, i)) - 48;
        n = (n * 10) + digit;
    }
    return n;
}
fn main() -> i32 {
    if cli::count() == 2 { return cast(i32, decimal(bytes("4294967296"))); }
    if cli::count() == 3 { return cast(i32, decimal(bytes("5000000000"))); }
    io::print_i64(cast(i64, decimal(bytes("4294967295"))));
    return 0;
}
"#;
    for bin in build("decimal_limit", src, dir.path()) {
        assert_eq!(run(&bin, &[]), (0, "4294967295".to_owned()));
        traps(&bin, &["add"]);
        traps(&bin, &["mul", "ten"]);
    }
}

/// #336 (2): signed arithmetic in an `unsafe` block is checked like
/// safe code: overflow, `MIN / -1`, division by zero and a bad shift
/// count trap instead of being undefined behaviour in C, also inside a
/// `match` arm.
#[test]
fn unsafe_signed_arithmetic_is_checked() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
fn add(a: i32, b: i32) -> i32 { let r: i32 = 0; unsafe { r = (a + b); } return r; }
fn mul(a: i64, b: i64) -> i64 { let r: i64 = 0; unsafe { r = (a * b); } return r; }
fn neg(a: i16) -> i16 { let r: i16 = 0; unsafe { r = -a; } return r; }
fn div(a: i32, b: i32) -> i32 { let r: i32 = 0; unsafe { r = (a / b); } return r; }
fn shl(a: i32, n: i32) -> i32 { let r: i32 = 0; unsafe { r = (a << n); } return r; }
enum Num { Big(i32), Zero, }
fn arm(n: Num) -> i32 { let r: i32 = 0; unsafe { match n { Num_Big(x) => { r = (x + 1); } Num_Zero => { r = 0; } } } return r; }
fn main() -> i32 {
    let mode: i32 = cli::count();
    if (mode == 2) { return add(2147483647, 1); }
    if (mode == 3) { return cast(i32, mul(cast(i64, 4611686018427387904), cast(i64, 2))); }
    if (mode == 4) { return cast(i32, neg(cast(i16, -32768))); }
    if (mode == 5) { return div((0 - 2147483647) - 1, -1); }
    if (mode == 6) { return div(1, mode - 6); }
    if (mode == 7) { return shl(1, 32); }
    if (mode == 8) { return arm(Num_Big(2147483647)); }
    return ((((add(40, 2) + cast(i32, mul(cast(i64, 3), cast(i64, -4)))) + (cast(i32, neg(cast(i16, 5))) + div(7, 2))) + shl(1, 4)) - 46) + arm(Num_Zero);
}
"#;
    for bin in build("unsafe_arith", src, dir.path()) {
        // 42 - 12 - 5 + 3 + 16 - 46 + 0 = -2: exits 254.
        assert_eq!(run(&bin, &[]).0, 254, "{}", bin.display());
        // Mode 8: the overflow is in a `match` arm (RFC 0011) in `unsafe`.
        for n in 1..=7 {
            let args: Vec<&str> = std::iter::repeat_n("x", n).collect();
            traps(&bin, &args);
        }
    }
}

/// #336 (3): `-DFC_CUSTOM_ALLOC` routes every allocation of the runtime
/// and the prelude through the program's `fc_custom_malloc` /
/// `fc_custom_realloc` / `fc_custom_free`.
#[test]
fn custom_allocator_hook() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let alloc = dir.path().join("alloc.c");
    std::fs::write(
        &alloc,
        r#"#include <stdio.h>
#include <stdlib.h>
static long live, calls;
static void report(void) { fprintf(stderr, "custom: calls=%ld live=%ld\n", calls, live); }
void* fc_custom_malloc(size_t n) {
    if (calls++ == 0) atexit(report);
    live++;
    return malloc(n);
}
void* fc_custom_realloc(void* p, size_t n) {
    if (calls++ == 0) atexit(report);
    if (p == NULL) live++;
    return realloc(p, n);
}
void fc_custom_free(void* p) {
    if (p != NULL) live--;
    free(p);
}
"#,
    )
    .unwrap();
    let src = r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    for (let i: i32 = 0; (i < 100); i = (i + 1)) {
        vec::push(addrm(v), i);
    }
    let s: Str = str::from_bytes(bytes("hello"));
    str::push_bytes(addrm(s), bytes(", world"));
    return cast(i32, (vec::len(addr(v)) + str::byte_count(addr(s))));
}
"#;
    let alloc_s = alloc.display().to_string();
    for bin in build_gnu(
        "custom_alloc",
        src,
        dir.path(),
        &["-DFC_CUSTOM_ALLOC", &alloc_s],
    ) {
        let out = Command::new(&bin).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(112), "{stderr}");
        assert!(stderr.contains("custom: calls="), "{stderr}");
        // The `Vec` grew and the `Str` was built through the hook.
        assert!(!stderr.contains("calls=0 "), "{stderr}");
    }
}

/// #392: `json::find_int`, `toml::find_int` and `toml::find_bool` return
/// the fallback for values with trailing text (`1.5`, `1e3`, `3.9`,
/// `80abc`, `trueish`) while ordinary values still parse.
#[test]
fn json_toml_parsers_reject_trailing_value_text() {
    if skip_without_cc() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = r#"
fn main() -> i32 {
    let j: i64 = json::find_int(cli::flag_value(cstr("j")), cli::flag_value(cstr("k")), cast(i64, 99));
    io::print_i64(j);
    io::println(cstr(""));
    let t: i64 = toml::find_int(cli::flag_value(cstr("t")), cli::flag_value(cstr("k")), cast(i64, -1));
    io::print_i64(t);
    io::println(cstr(""));
    if (toml::find_bool(cli::flag_value(cstr("b")), cli::flag_value(cstr("k")), false)) {
        io::println(cstr("T"));
    } else {
        io::println(cstr("F"));
    }
    return 0;
}
"#;
    let cases: &[(&str, &str, &str, &str)] = &[
        (r#"{"k": 1.5}"#, "k = 3.9", "k = trueish", "99\n-1\nF"),
        (r#"{"k": 1e3}"#, "k = 80abc", "k = true", "99\n-1\nT"),
        (r#"{"k": 1}"#, "k = 3 # comment", "k = true\r\n", "1\n3\nT"),
        (r#"{"k": 1 }"#, "k = 3", "k = false", "1\n3\nF"),
        (
            r#"{"a": 1, "k": 1, "b": 2}"#,
            "k = 3\n",
            "k = false # comment",
            "1\n3\nF",
        ),
        (r#"{"k": -7}"#, "k = -12", "k = false\r\n", "-7\n-12\nF"),
    ];
    let bins = build("json_toml_trailing", src, dir.path());
    for bin in &bins {
        for (j, t, b, want) in cases {
            let args = [
                format!("--j={j}"),
                format!("--t={t}"),
                format!("--b={b}"),
                "--k=k".to_string(),
            ];
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let (code, out) = run(bin, &args);
            assert_eq!(code, 0, "{} {args:?}", bin.display());
            let got = out.lines().collect::<Vec<_>>().join("\n");
            assert_eq!(got, *want, "{} {args:?}", bin.display());
        }
    }
}
