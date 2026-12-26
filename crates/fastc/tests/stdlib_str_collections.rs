//! End-to-end tests for the 1.5 prelude additions to `str` (#70: integer
//! formatting and parsing, `push_str`, `push_padded`, `from_bytes`) and
//! the collections (#71: `HashSet`, `Deque`, and `vec::insert_at`,
//! `remove_at`, `truncate`, `binary_search`, `dedup`, `copy_range`,
//! `reserve`).
//!
//! Each test compiles a fastC program, builds the generated C with every
//! C compiler `tests/common` finds, warnings as errors, and on Unix under
//! AddressSanitizer and UndefinedBehaviorSanitizer (aborting on the first
//! report), runs every binary and checks its stdout. MSVC, clang-cl and
//! mingw (Windows) build without the sanitizers. Edge values: `i64` and
//! `u64` minimum and maximum, one past each, empty and single-element
//! collections, ring-buffer wrap-around and growth.

mod common;

use common::{compilers, exe_path, workspace_root};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// ASan and UBSan, aborting on the first report. Not on Windows: mingw
/// gcc has no sanitizer runtime and cl / clang-cl drop GNU flags.
fn sanitizer_flags() -> &'static [&'static str] {
    if cfg!(windows) {
        &[]
    } else {
        &[
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=all",
            "-fno-omit-frame-pointer",
        ]
    }
}

/// Compile `src` with fastc, then with every compiler; one binary each.
fn build(dir: &Path, label: &str, src: &str) -> Vec<PathBuf> {
    let fc = dir.join(format!("{label}.fc"));
    let c = dir.join(format!("{label}.c"));
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "fastc compile failed for {label}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let runtime = workspace_root().join("runtime");
    compilers()
        .into_iter()
        .map(|cc| {
            let bin = exe_path(dir, &format!("{label}_{}", cc.name));
            cc.must_build(label, &c, &[&runtime], &bin, sanitizer_flags());
            bin
        })
        .collect()
}

/// Run `bin`, failing on any sanitizer report. Leak detection is off:
/// the `seed` value that fixes `T` (`vec::new(str::make())`) is dropped
/// without being freed, by design of the seed idiom, not a memory error.
fn run(bin: &Path) -> Output {
    let out = Command::new(bin)
        .env("ASAN_OPTIONS", "detect_leaks=0")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("runtime error") && !stderr.contains("AddressSanitizer"),
        "{}: sanitizer report:\n{stderr}",
        bin.display()
    );
    out
}

/// Build and run `src`; every binary must exit 0 with the same stdout,
/// which is returned (`None` when no C compiler is installed).
fn stdout_of(label: &str, src: &str) -> Option<String> {
    if compilers().is_empty() {
        eprintln!("skipping {label}: no C compiler");
        return None;
    }
    let dir = tempfile::Builder::new()
        .prefix("fastc_str_coll_")
        .tempdir()
        .unwrap();
    let src = format!("{HELPERS}\n{src}");
    let mut first: Option<String> = None;
    for bin in build(dir.path(), label, &src) {
        let out = run(&bin);
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success(),
            "{label}: {} exited with {:?}\nstdout:\n{text}\nstderr:\n{}",
            bin.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        match &first {
            Some(f) => assert_eq!(&text, f, "{label}: compilers disagree"),
            None => first = Some(text),
        }
    }
    first
}

#[test]
fn subslices_specialize_nested_generic_calls() {
    let source = r#"
fn size[T](s: slice(T)) -> usize { return s.len; }
fn copy(names: mref(Vec[Vec[u8]]), src: slice(u8)) {
    if src.len >= 3 {
        vec::push(names, vec::from_slice(at(src, 1..3)));
    }
}
fn main() -> i32 {
    let names = vec::new(vec::new(cast(u8, 0)));
    copy(addrm(names), bytes("abc"));
    if let some(v) = vec::pop(addrm(names)) {
        io::put_char(cast(i32, vec::get(addr(v), 0)));
        io::put_char(cast(i32, vec::get(addr(v), 1)));
        vec::release(addrm(v));
    }
    vec::release(addrm(names));
    let a: arr(i32, 3) = [10, 20, 30];
    io::print_int(cast(i32, size(at(a, 1..3))));
    io::print_int(cast(i32, size(at(a, 2..2))));
    return 0;
}
"#;
    if let Some(out) = stdout_of("subslice_generic", source) {
        assert_eq!(out, "bc20");
    }
}

#[test]
fn trim_keeps_binary_contents_and_independent_storage() {
    let _ = stdout_of(
        "trim_binary",
        r#"
fn same(actual: ref(Str), expected: slice(u8)) -> bool {
    let want = str::from_bytes(expected);
    let matches = str::eq(actual, addr(want));
    str::dispose(addrm(want));
    return matches;
}
fn main() -> i32 {
    let src = str::from_bytes(bytes(" \t\0a b\0\r\n"));
    let left = str::trim_start(addr(src));
    let right = str::trim_end(addr(src));
    let both = str::trim(addr(src));
    if !same(addr(src), bytes(" \t\0a b\0\r\n")) { return 1; }
    str::dispose(addrm(src));
    if !same(addr(left), bytes("\0a b\0\r\n")) { return 2; }
    if !same(addr(right), bytes(" \t\0a b\0")) { return 3; }
    if !same(addr(both), bytes("\0a b\0")) { return 4; }
    str::dispose(addrm(left));
    str::dispose(addrm(right));
    str::dispose(addrm(both));
    let ws = str::from_bytes(bytes("\t\r\n "));
    let empty = str::trim(addr(ws));
    let again = str::trim(addr(empty));
    if str::byte_count(addr(empty)) != 0 { return 5; }
    str::push_byte(addrm(again), 65);
    if !same(addr(again), bytes("A")) { return 6; }
    str::dispose(addrm(again));
    str::dispose(addrm(empty));
    str::dispose(addrm(ws));
    return 0;
}
"#,
    );
}

fn assert_lines(label: &str, actual: &str, expected: &[&str]) {
    let got: Vec<&str> = actual.lines().collect();
    assert_eq!(got, expected, "{label}: output mismatch");
}

/// `main` must stop at a failed contract: a trap with the clause on
/// stderr, from every compiler.
fn assert_traps(label: &str, src: &str, clause: &str) {
    if compilers().is_empty() {
        eprintln!("skipping {label}: no C compiler");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for bin in build(dir.path(), label, src) {
        let out = Command::new(&bin)
            .env("ASAN_OPTIONS", "detect_leaks=0")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            common::is_trap(&out.status),
            "{label}: {} should trap, got {:?}\n{stderr}",
            bin.display(),
            out.status
        );
        assert!(
            stderr.contains("contract violated") && stderr.contains(clause),
            "{label}: expected a failed `{clause}`, stderr:\n{stderr}"
        );
    }
}

#[test]
fn string_read_distinguishes_zero_missing_and_trapping_access() {
    let src = r#"
fn main() -> i32 {
    let s: Str = str::make();
    defer { str::dispose(addrm(s)); }
    if (is_some(str::get_byte(addr(s), 0))) { return 1; }
    str::push_byte(addrm(s), cast(u8, 0));
    str::push_byte(addrm(s), cast(u8, 255));
    if (unwrap_or(str::get_byte(addr(s), 0), cast(u8, 1)) != 0) { return 2; }
    if (unwrap_or(str::get_byte(addr(s), 1), cast(u8, 0)) != 255) { return 3; }
    if (is_some(str::get_byte(addr(s), 2))) { return 4; }
    if (is_some(str::get_byte(addr(s), ~cast(usize, 0)))) { return 5; }
    return 0;
}
"#;
    if let Some(text) = stdout_of("get_byte", src) {
        assert!(text.is_empty());
    }
    assert_traps(
        "byte_at_end",
        "fn main() -> i32 {\n    let s: Str = str::make();\n    return cast(i32, str::byte_at(addr(s), 0));\n}\n",
        "i < s.len",
    );
}

const HELPERS: &str = r#"
fn flag(b: bool) -> i32 {
    if (b) {
        return 1;
    }
    return 0;
}

fn nl() -> void {
    io::put_char(10);
}

fn say(c: raw(u8)) -> void {
    let t: Str = str::from_cstr(c);
    io::print_str(addr(t));
    str::dispose(addrm(t));
}

fn say_error(e: ParseIntError) -> void {
    if (e == ParseIntError_Empty) { say(cstr("empty")); }
    if (e == ParseIntError_InvalidDigit) { say(cstr("invalid")); }
    if (e == ParseIntError_Overflow) { say(cstr("overflow")); }
}

fn show_i64(r: res(i64, ParseIntError)) -> void {
    if let ok(v) = r {
        io::print_i64(v);
    } else err(e) {
        say_error(e);
    }
    nl();
}

fn show_u64(r: res(u64, ParseIntError)) -> void {
    if let ok(v) = r {
        let s: Str = str::make();
        str::push_u64(addrm(s), v);
        io::print_str(addr(s));
        str::dispose(addrm(s));
    } else err(e) {
        say_error(e);
    }
    nl();
}
"#;

#[test]
fn integers_format_at_the_edges() {
    let src = r#"
fn line_i64(n: i64) -> void {
    let s: Str = str::make();
    str::push_i64(addrm(s), n);
    str::write_line(addr(s));
    str::dispose(addrm(s));
}

fn line_u64(n: u64) -> void {
    let s: Str = str::make();
    str::push_u64(addrm(s), n);
    str::write_line(addr(s));
    str::dispose(addrm(s));
}

fn line_hex(n: u64, w: usize) -> void {
    let s: Str = str::make();
    str::push_hex_u64(addrm(s), n, w);
    str::write_line(addr(s));
    str::dispose(addrm(s));
}

fn main() -> i32 {
    let min: i64 = (cast(i64, -9223372036854775807) - cast(i64, 1));
    line_i64(min);
    line_i64((min + cast(i64, 1)));
    line_i64(cast(i64, 9223372036854775807));
    line_i64(cast(i64, 0));
    line_i64(cast(i64, -1));
    line_i64(cast(i64, 10));
    line_i64(cast(i64, -100));
    line_u64(cast(u64, 0));
    line_u64(cast(u64, 18446744073709551615));
    line_u64(cast(u64, 10000000000000000000));
    line_u64(cast(u64, 9));
    line_hex(cast(u64, 0), cast(usize, 0));
    line_hex(cast(u64, 0), cast(usize, 1));
    line_hex(cast(u64, 255), cast(usize, 4));
    line_hex(cast(u64, 16), cast(usize, 0));
    line_hex(cast(u64, 18446744073709551615), cast(usize, 0));
    line_hex(cast(u64, 1), cast(usize, 20));
    line_hex(cast(u64, 11259375), cast(usize, 2));
    let f: Str = str::from_i64(min);
    str::write_line(addr(f));
    str::dispose(addrm(f));
    // JSON's integer values go through push_i64 too.
    let b: JsonBuilder = json::new_builder();
    json::arr_start(addrm(b));
    json::int_value(addrm(b), (-2147483647 - 1));
    json::i64_value(addrm(b), min);
    json::arr_end(addrm(b));
    str::write_line(addr(b.out));
    json::release_builder(addrm(b));
    return 0;
}
"#;
    let Some(out) = stdout_of("int_format", src) else {
        return;
    };
    assert_lines(
        "int_format",
        &out,
        &[
            "-9223372036854775808",
            "-9223372036854775807",
            "9223372036854775807",
            "0",
            "-1",
            "10",
            "-100",
            "0",
            "18446744073709551615",
            "10000000000000000000",
            "9",
            "0",
            "0",
            "00ff",
            "10",
            "ffffffffffffffff",
            "00000000000000000001",
            "abcdef",
            "-9223372036854775808",
            "[-2147483648,-9223372036854775808]",
        ],
    );
}

/// Each (input, i64 result, u64 result).
const PARSE_CASES: &[(&str, &str, &str)] = &[
    ("", "empty", "empty"),
    ("0", "0", "0"),
    ("-0", "0", "invalid"),
    ("+0", "0", "0"),
    ("7", "7", "7"),
    ("-7", "-7", "invalid"),
    ("+42", "42", "42"),
    ("007", "7", "7"),
    ("-", "invalid", "invalid"),
    ("+", "invalid", "invalid"),
    ("--1", "invalid", "invalid"),
    ("+-1", "invalid", "invalid"),
    (" 1", "invalid", "invalid"),
    ("1 ", "invalid", "invalid"),
    ("12x", "invalid", "invalid"),
    ("0x10", "invalid", "invalid"),
    ("1_000", "invalid", "invalid"),
    (
        "9223372036854775807",
        "9223372036854775807",
        "9223372036854775807",
    ),
    ("9223372036854775808", "overflow", "9223372036854775808"),
    ("-9223372036854775808", "-9223372036854775808", "invalid"),
    ("-9223372036854775809", "overflow", "invalid"),
    ("18446744073709551615", "overflow", "18446744073709551615"),
    ("18446744073709551616", "overflow", "overflow"),
    ("99999999999999999999999", "overflow", "overflow"),
    ("99999999999999999999999x", "invalid", "invalid"),
    ("0000000000000000000000000000001", "1", "1"),
    (
        "-00000000000000000000000009223372036854775808",
        "-9223372036854775808",
        "invalid",
    ),
];

#[test]
fn integers_parse_exactly() {
    let mut fns = String::new();
    let mut body = String::new();
    for (i, (input, _, _)) in PARSE_CASES.iter().enumerate() {
        fns.push_str(&format!(
            "fn case_{i}() -> void {{\n    let s: Str = str::from_cstr(cstr(\"{input}\"));\n    \
             show_i64(str::parse_i64(addr(s)));\n    show_u64(str::parse_u64(addr(s)));\n    \
             str::dispose(addrm(s));\n}}\n"
        ));
        body.push_str(&format!("    case_{i}();\n"));
    }
    let src = format!("{fns}\nfn main() -> i32 {{\n{body}    return 0;\n}}\n");
    let Some(out) = stdout_of("int_parse", &src) else {
        return;
    };
    let mut expected = Vec::new();
    for (_, i, u) in PARSE_CASES {
        expected.push(*i);
        expected.push(*u);
    }
    assert_lines("int_parse", &out, &expected);
}

/// `parse(push(x)) == x` for the edges and a spread of values in between.
#[test]
fn integers_round_trip() {
    let src = r#"
fn rt_i64(n: i64) -> bool {
    let s: Str = str::from_i64(n);
    let back: i64 = unwrap_or(str::parse_i64(addr(s)), cast(i64, 0));
    let ok_flag: bool = is_ok(str::parse_i64(addr(s)));
    str::dispose(addrm(s));
    return (ok_flag && (back == n));
}

fn rt_u64(n: u64) -> bool {
    let s: Str = str::make();
    str::push_u64(addrm(s), n);
    let r: res(u64, ParseIntError) = str::parse_u64(addr(s));
    str::dispose(addrm(s));
    if let ok(v) = r {
        return (v == n);
    }
    return false;
}

fn main() -> i32 {
    let min: i64 = (cast(i64, -9223372036854775807) - cast(i64, 1));
    let max: i64 = cast(i64, 9223372036854775807);
    let bad: i32 = 0;
    if (!rt_i64(min)) { bad = (bad + 1); }
    if (!rt_i64(max)) { bad = (bad + 1); }
    if (!rt_i64(cast(i64, 0))) { bad = (bad + 1); }
    if (!rt_u64(cast(u64, 0))) { bad = (bad + 1); }
    if (!rt_u64(cast(u64, 18446744073709551615))) { bad = (bad + 1); }
    // Walk the range by a step that visits every digit count, both signs.
    let x: i64 = max;
    let count: i32 = 0;
    while (x > cast(i64, 0)) {
        if (!rt_i64(x)) { bad = (bad + 1); }
        if (!rt_i64((cast(i64, 0) - x))) { bad = (bad + 1); }
        if (!rt_u64((cast(u64, x) * cast(u64, 2)))) { bad = (bad + 1); }
        x = (x / cast(i64, 3));
        count = (count + 1);
    }
    io::print_int(count);
    io::put_char(10);
    io::print_int(bad);
    io::put_char(10);
    return bad;
}
"#;
    let Some(out) = stdout_of("int_round_trip", src) else {
        return;
    };
    assert_lines("int_round_trip", &out, &["40", "0"]);
}

#[test]
fn extend_keeps_struct_elements_in_order_across_growth() {
    let src = r#"
struct Row { x: i32, y: u8 }
fn main() -> i32 {
    let seed = Row { x: 0, y: cast(u8, 0) };
    let src: Vec[Row] = vec::new(seed);
    let dst: Vec[Row] = vec::new(seed);
    vec::push(addrm(dst), seed);
    vec::extend(addrm(dst), addr(src));
    let i: usize = 0;
    while i < 37 {
        vec::push(addrm(src), Row { x: cast(i32, i), y: cast(u8, 255 - i) });
        i += 1;
    }
    vec::extend(addrm(dst), addr(src));
    vec::extend(addrm(dst), addr(src));
    if (vec::len(addr(src)) != 37) || (vec::len(addr(dst)) != 75) { return 1; }
    let copied: Vec[Row] = vec::clone(addr(src));
    let joined: Vec[Row] = vec::concat(addr(src), addr(copied));
    vec::release(addrm(copied));
    vec::release(addrm(src));
    if vec::len(addr(joined)) != 74 { return 4; }
    if vec::get(addr(dst), 0).y != 0 { return 2; }
    let j: usize = 0;
    while j < 74 {
        let row = vec::get(addr(dst), j + 1);
        let other = vec::get(addr(joined), j);
        if (row.x != other.x) || (row.y != other.y) { return 5; }
        let k = j % 37;
        if (row.x != cast(i32, k)) || (row.y != cast(u8, 255 - k)) { return 3; }
        j += 1;
    }
    vec::release(addrm(joined));
    vec::release(addrm(dst));
    return 0;
}
"#;
    stdout_of("extend_rows", src);
}

#[test]
fn string_copies_are_packed_and_independent() {
    stdout_of(
        "packed_strings",
        r#"
fn main() -> i32 {
    let a = str::from_bytes(bytes("a\0"));
    let b = str::from_bytes(bytes("BCD"));
    let empty = str::make();
    let zero = str::concat_str(addr(empty), addr(empty));
    let copy = str::clone_str(addr(a));
    let ab = str::concat_str(addr(a), addr(b));
    let aa = str::concat_str(addr(a), addr(a));
    let tail = str::concat_str(addr(empty), addr(b));
    str::dispose(addrm(empty));
    str::dispose(addrm(a));
    str::dispose(addrm(b));
    if (zero.data.cap != 0) || (zero.data.len != 0) { return 1; }
    if (copy.data.cap != 2) || (str::byte_at(addr(copy), 1) != 0) { return 2; }
    if (ab.data.cap != 5) || (ab.data.len != 5) { return 3; }
    if (aa.data.cap != 4) || (str::byte_at(addr(aa), 2) != 97) { return 4; }
    if (tail.data.cap != 3) || (str::byte_at(addr(tail), 0) != 66) { return 5; }
    str::push_byte(addrm(copy), 90);
    str::push_byte(addrm(zero), 42);
    let i: usize = 0;
    while i < 5 {
        if str::byte_at(addr(ab), i) != at(bytes("a\0BCD"), i) { return 6; }
        i += 1;
    }
    str::dispose(addrm(zero));
    str::dispose(addrm(copy));
    str::dispose(addrm(ab));
    str::dispose(addrm(aa));
    str::dispose(addrm(tail));
    return 0;
}
"#,
    );
}

#[test]
fn repeat_keeps_binary_data_and_short_circuits_empty_strings() {
    let src = r#"
fn main() -> i32 {
    let s = str::make();
    let empty = str::repeat(addr(s), ~cast(usize, 0));
    str::dispose(addrm(s));
    if str::byte_count(addr(empty)) != 0 { return 1; }
    str::dispose(addrm(empty));
    let seed = str::from_bytes(bytes("x\0z"));
    let zero = str::repeat(addr(seed), 0);
    let many = str::repeat(addr(seed), 4097);
    str::dispose(addrm(seed));
    if str::byte_count(addr(zero)) != 0 { return 2; }
    str::dispose(addrm(zero));
    if str::byte_count(addr(many)) != 12291 { return 3; }
    let i: usize = 0;
    while i < 12291 {
        if str::byte_at(addr(many), i) != at(bytes("x\0z"), i % 3) { return 4; }
        i += 1;
    }
    str::dispose(addrm(many));
    return 0;
}
"#;
    stdout_of("repeat_binary", src);
    let dir = tempfile::tempdir().unwrap();
    for bin in build(
        dir.path(),
        "repeat_too_large",
        r#"
fn main() -> i32 {
    let seed = str::from_bytes(bytes("ab"));
    let huge = str::repeat(addr(seed), ~cast(usize, 0));
    str::dispose(addrm(huge));
    str::dispose(addrm(seed));
    return 0;
}
"#,
    ) {
        let out = run(&bin);
        assert!(common::is_trap(&out.status), "{out:?}");
    }
}

#[test]
fn write_line_preserves_binary_bytes_and_empty_lines() {
    let src = r#"
fn main() -> i32 {
    let s = str::make();
    str::write_line(addr(s));
    str::push_bytes(addrm(s), bytes("a\0b\n"));
    str::push_byte(addrm(s), 255);
    str::write_line(addr(s));
    io::put_char(33);
    str::dispose(addrm(s));
    return 0;
}
"#;
    let dir = tempfile::tempdir().unwrap();
    for bin in build(dir.path(), "binary_lines", src) {
        let out = run(&bin);
        assert!(out.status.success());
        assert_eq!(out.stdout, b"\na\0b\n\xff\n!");
    }
}

#[test]
fn str_push_padded_and_copies() {
    let src = r#"
fn main() -> i32 {
    let s: Str = str::make();
    let n: Str = str::from_i64(cast(i64, 42));
    str::push_padded(addrm(s), addr(n), cast(usize, 6), cast(u8, 32), true);
    str::push_byte(addrm(s), cast(u8, 124));
    str::push_padded(addrm(s), addr(n), cast(usize, 6), cast(u8, 46), false);
    str::push_byte(addrm(s), cast(u8, 124));
    str::push_padded(addrm(s), addr(n), cast(usize, 1), cast(u8, 46), true);
    str::push_byte(addrm(s), cast(u8, 124));
    str::push_padded(addrm(s), addr(n), cast(usize, 0), cast(u8, 46), false);
    str::write_line(addr(s));

    // Since 1.6 the source can't be the destination (an `mref` is
    // exclusive, #286): append a copy.
    let a: Str = str::from_cstr(cstr("ab"));
    let a1: Str = str::clone_str(addr(a));
    str::push_str(addrm(a), addr(a1));
    let a2: Str = str::clone_str(addr(a));
    str::push_str(addrm(a), addr(a2));
    str::write_line(addr(a));
    let b: Str = str::from_cstr(cstr("xy"));
    let b1: Str = str::clone_str(addr(b));
    str::push_padded(addrm(b), addr(b1), cast(usize, 5), cast(u8, 45), true);
    str::write_line(addr(b));
    let c: Str = str::from_cstr(cstr("xy"));
    let c1: Str = str::clone_str(addr(c));
    str::push_padded(addrm(c), addr(c1), cast(usize, 5), cast(u8, 45), false);
    str::write_line(addr(c));
    str::dispose(addrm(a1));
    str::dispose(addrm(a2));
    str::dispose(addrm(b1));
    str::dispose(addrm(c1));

    // Embedded NUL bytes survive from_bytes / push_bytes.
    let d: Str = str::from_bytes(bytes("a\0b"));
    str::push_bytes(addrm(d), bytes(""));
    str::push_bytes(addrm(d), bytes("cd"));
    io::print_int(cast(i32, d.data.len));
    io::put_char(10);
    io::print_int(cast(i32, str::byte_at(addr(d), cast(usize, 1))));
    io::put_char(10);

    str::dispose(addrm(s));
    str::dispose(addrm(n));
    str::dispose(addrm(a));
    str::dispose(addrm(b));
    str::dispose(addrm(c));
    str::dispose(addrm(d));
    return 0;
}
"#;
    let Some(out) = stdout_of("str_padded", src) else {
        return;
    };
    assert_lines(
        "str_padded",
        &out,
        &[
            "    42|42....|42|42",
            "abababab",
            "xy---xy",
            "xyxy---",
            "5",
            "0",
        ],
    );
}

#[test]
fn vec_editing_operations() {
    let src = r#"
fn show(v: ref(Vec[i32])) -> void {
    io::put_char(91);
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        if (i > cast(usize, 0)) { io::put_char(44); }
        io::print_int(vec::get(v, i));
        i = (i + cast(usize, 1));
    }
    io::put_char(93);
    io::put_char(10);
}

fn search(v: ref(Vec[i32]), x: i32) -> void {
    let r: res(usize, usize) = vec::binary_search(v, addr(x));
    if let ok(i) = r {
        io::put_char(111);
        io::print_int(cast(i32, i));
    } else err(i) {
        io::put_char(101);
        io::print_int(cast(i32, i));
    }
    io::put_char(10);
}

fn edit(v: mref(Vec[i32])) -> void {
    vec::insert_at(v, cast(usize, 0), 5);          // [5]
    vec::insert_at(v, cast(usize, 0), 1);          // [1,5]
    vec::insert_at(v, cast(usize, 2), 9);          // [1,5,9]
    vec::insert_at(v, cast(usize, 1), 3);          // [1,3,5,9]
    show(addr(deref(v)));
    io::print_int(vec::remove_at(v, cast(usize, 3)));   // 9
    io::print_int(vec::remove_at(v, cast(usize, 0)));   // 1
    io::put_char(10);
    show(addr(deref(v)));                                       // [3,5]
    vec::truncate(v, cast(usize, 10));
    show(addr(deref(v)));
    vec::truncate(v, cast(usize, 1));
    show(addr(deref(v)));                                       // [3]
    io::print_int(vec::remove_at(v, cast(usize, 0)));
    io::put_char(10);
    show(addr(deref(v)));                                       // []
    vec::truncate(v, cast(usize, 0));
}

// binary_search: empty, single, duplicates, before/after/between.
fn searches(v: mref(Vec[i32])) -> void {
    search(addr(deref(v)), 4);
    vec::push(v, 4);
    search(addr(deref(v)), 4);
    search(addr(deref(v)), 3);
    search(addr(deref(v)), 5);
    vec::clear(v);
    let k: i32 = 0;
    while (k < 10) { vec::push(v, (k * 2)); k = (k + 1); }   // 0..18 even
    search(addr(deref(v)), 0);
    search(addr(deref(v)), 18);
    search(addr(deref(v)), 7);
    search(addr(deref(v)), -1);
    search(addr(deref(v)), 19);
}

// dedup: empty, single, runs, all equal.
fn dedups() -> void {
    let d: Vec[i32] = vec::new(0);
    vec::dedup(addrm(d));
    show(addr(d));
    vec::push(addrm(d), 1);
    vec::dedup(addrm(d));
    show(addr(d));
    vec::push(addrm(d), 1); vec::push(addrm(d), 2); vec::push(addrm(d), 2);
    vec::push(addrm(d), 2); vec::push(addrm(d), 1); vec::push(addrm(d), 3); vec::push(addrm(d), 3);
    vec::dedup(addrm(d));
    show(addr(d));                                          // [1,2,1,3]
    vec::clear(addrm(d));
    let k: i32 = 0;
    while (k < 5) { vec::push(addrm(d), 7); k = (k + 1); }
    vec::dedup(addrm(d));
    show(addr(d));                                          // [7]
    vec::release(addrm(d));
}

// copy_range: empty, middle, all; reserve; Str elements.
fn ranges(v: ref(Vec[i32])) -> void {
    let r0: Vec[i32] = vec::copy_range(v, cast(usize, 3), cast(usize, 3));
    let r1: Vec[i32] = vec::copy_range(v, cast(usize, 2), cast(usize, 5));
    let r2: Vec[i32] = vec::copy_range(v, cast(usize, 0), vec::len(v));
    show(addr(r0));
    show(addr(r1));
    io::print_int(cast(i32, vec::len(addr(r2))));
    io::put_char(10);

    // reserve: no reallocation needed for the next pushes; contents kept.
    let w: Vec[i64] = vec::new(cast(i64, 0));
    vec::push(addrm(w), cast(i64, 11));
    vec::reserve(addrm(w), cast(usize, 100));
    io::print_int(flag((w.cap >= cast(usize, 101))));
    io::print_i64(vec::get(addr(w), cast(usize, 0)));
    io::put_char(10);

    // Str elements move, they are not copied.
    let names: Vec[Str] = vec::new(str::make());
    vec::push(addrm(names), str::from_cstr(cstr("b")));
    vec::insert_at(addrm(names), cast(usize, 0), str::from_cstr(cstr("a")));
    let first: Str = vec::remove_at(addrm(names), cast(usize, 0));
    str::write_line(addr(first));
    str::dispose(addrm(first));
    let rest: Str = vec::remove_at(addrm(names), cast(usize, 0));
    str::dispose(addrm(rest));

    vec::release(addrm(names));
    vec::release(addrm(w));
    vec::release(addrm(r0));
    vec::release(addrm(r1));
    vec::release(addrm(r2));
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    edit(addrm(v));
    searches(addrm(v));
    dedups();
    ranges(addr(v));
    vec::release(addrm(v));
    return 0;
}
"#;
    let Some(out) = stdout_of("vec_edit", src) else {
        return;
    };
    assert_lines(
        "vec_edit",
        &out,
        &[
            "[1,3,5,9]",
            "91",
            "[3,5]",
            "[3,5]",
            "[3]",
            "3",
            "[]",
            "e0",
            "o0",
            "e0",
            "e1",
            "o0",
            "o9",
            "e4",
            "e0",
            "e10",
            "[]",
            "[1]",
            "[1,2,1,3]",
            "[7]",
            "[]",
            "[4,6,8]",
            "10",
            "111",
            "a",
        ],
    );
}

#[test]
fn vec_reverse_preserves_empty_odd_and_even_lengths() {
    let src = r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let n: i32 = 0;
    while (n <= 6) {
        vec::reverse(addrm(v));
        let i: usize = 0;
        while (i < vec::len(addr(v))) {
            io::print_int(vec::get(addr(v), i));
            i += 1;
        }
        io::put_char(10);
        vec::reverse(addrm(v));
        n += 1;
        vec::push(addrm(v), n);
    }
    vec::release(addrm(v));
    return 0;
}
"#;
    if let Some(out) = stdout_of("vec_reverse", src) {
        assert_lines(
            "vec_reverse",
            &out,
            &["", "1", "21", "321", "4321", "54321", "654321"],
        );
    }
    let owned = r#"
fn main() -> i32 {
    let v: Vec[Str] = vec::new(str::make());
    vec::push(addrm(v), str::from_bytes(bytes("left")));
    vec::push(addrm(v), str::from_bytes(bytes("middle")));
    vec::push(addrm(v), str::from_bytes(bytes("right")));
    vec::reverse(addrm(v));
    vec::swap(addrm(v), 0, 1);
    vec::swap(addrm(v), 2, 2);
    while (vec::len(addr(v)) > 0) {
        let s = vec::remove_at(addrm(v), 0);
        str::write_line(addr(s));
        str::dispose(addrm(s));
    }
    vec::release(addrm(v));
    return 0;
}
"#;
    if let Some(out) = stdout_of("vec_permute_owned", owned) {
        assert_lines("vec_permute_owned", &out, &["middle", "right", "left"]);
    }
}

#[test]
fn truncate_keeps_capacity_and_reuses_the_suffix() {
    let src = r#"
fn main() -> i32 {
    let v = vec::with_capacity(0, 2);
    vec::push_within(addrm(v), 1);
    vec::push_within(addrm(v), 2);
    vec::truncate(addrm(v), 3);
    io::print_int(vec::get(addr(v), 1));
    vec::truncate(addrm(v), 1);
    vec::push_within(addrm(v), 3);
    io::print_int(vec::get(addr(v), 0));
    io::print_int(vec::get(addr(v), 1));
    vec::release(addrm(v));
    return 0;
}
"#;
    if let Some(output) = stdout_of("truncate_reuse", src) {
        assert_eq!(output, "213");
    }
}

/// #250: `vec::set` overwrites an element in place; `vec::replace` moves
/// a new one in and the old one out, so it works for `Str` elements too;
/// an index past the end fails the `@requires`.
#[test]
fn vec_set_and_replace() {
    let src = r#"
fn show(v: ref(Vec[i32])) -> void {
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        io::print_int(vec::get(v, i));
        i = (i + cast(usize, 1));
    }
    io::put_char(10);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::push(addrm(v), 3);
    vec::set(addrm(v), cast(usize, 1), 7);
    show(addr(v));
    let old: i32 = vec::replace(addrm(v), cast(usize, 2), 9);
    io::print_int(old);
    io::put_char(10);
    show(addr(v));

    let names: Vec[Str] = vec::new(str::make());
    vec::push(addrm(names), str::from_cstr(cstr("a")));
    let was: Str = vec::replace(addrm(names), cast(usize, 0), str::from_cstr(cstr("b")));
    str::write_line(addr(was));
    str::dispose(addrm(was));
    let now: Str = vec::remove_at(addrm(names), cast(usize, 0));
    str::write_line(addr(now));
    str::dispose(addrm(now));
    vec::release(addrm(names));
    vec::release(addrm(v));
    return 0;
}
"#;
    if let Some(out) = stdout_of("vec_set", src) {
        assert_lines("vec_set", &out, &["173", "3", "179", "a", "b"]);
    }
    assert_traps(
        "vec_set_past_end",
        "fn main() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), 1);\n    \
         vec::set(addrm(v), cast(usize, 1), 5);\n    vec::release(addrm(v));\n    return 0;\n}\n",
        "i < (deref(v)).len",
    );
    // `set` would leak an owning element: rejected, with `replace` named.
    let err = fastc::check(
        "fn main() -> i32 {\n    let s: Vec[Str] = vec::new(str::make());\n    \
         vec::push(addrm(s), str::make());\n    \
         vec::set(addrm(s), cast(usize, 0), str::make());\n    \
         vec::release_with(addrm(s), str::dispose);\n    return 0;\n}\n",
        "set_str.fc",
    )
    .expect_err("vec::set of a Str");
    let msg = format!("{err:?}");
    assert!(msg.contains("vec::replace"), "{msg}");
}

#[test]
fn hashset_operations() {
    let src = r#"
fn print_it(x: i32) -> void {
    io::print_int(x);
    io::put_char(32);
}

fn main() -> i32 {
    let s: HashSet[i32] = hashset::new_set(0);
    io::print_int(cast(i32, hashset::count(addr(s))));
    io::print_int(flag(hashset::is_empty(addr(s))));
    let x: i32 = 4;
    io::print_int(flag(hashset::has(addr(s), addr(x))));
    io::print_int(flag(hashset::remove(addrm(s), addr(x))));
    io::put_char(10);

    io::print_int(flag(hashset::insert(addrm(s), 4)));
    io::print_int(flag(hashset::insert(addrm(s), 4)));
    io::print_int(cast(i32, hashset::count(addr(s))));
    io::print_int(flag(hashset::has(addr(s), addr(x))));
    hashset::for_each(addr(s), print_it);
    io::print_int(flag(hashset::remove(addrm(s), addr(x))));
    io::print_int(flag(hashset::has(addr(s), addr(x))));
    io::print_int(cast(i32, hashset::count(addr(s))));
    io::put_char(10);

    // Grow well past the initial capacity, with removals in between.
    let i: i32 = -500;
    while (i < 500) {
        discard(hashset::insert(addrm(s), i));
        discard(hashset::insert(addrm(s), i));
        i = (i + 1);
    }
    i = 0;
    while (i < 500) {
        discard(hashset::remove(addrm(s), addr(i)));
        i = (i + 2);
    }
    io::print_int(cast(i32, hashset::count(addr(s))));
    io::put_char(10);
    let all: Vec[i32] = hashset::to_vec(addr(s), 0);
    vec::sort(addrm(all));
    io::print_int(vec::get(addr(all), cast(usize, 0)));
    io::put_char(32);
    io::print_int(vec::get(addr(all), (vec::len(addr(all)) - cast(usize, 1))));
    io::put_char(32);
    io::print_int(cast(i32, vec::len(addr(all))));
    io::put_char(10);
    vec::release(addrm(all));

    // Str values: equal text is one element.
    let words: HashSet[Str] = hashset::new_set(str::make());
    io::print_int(flag(hashset::insert(addrm(words), str::from_cstr(cstr("fast")))));
    let dup: Str = str::from_cstr(cstr("fast"));
    let probe: Str = str::clone_str(addr(dup));
    // `insert` takes `dup` (a `Str` has one owner, #217).
    io::print_int(flag(hashset::insert(addrm(words), dup)));
    io::print_int(flag(hashset::has(addr(words), addr(probe))));
    io::print_int(cast(i32, hashset::count(addr(words))));
    io::put_char(10);
    str::dispose(addrm(probe));
    hashset::release_with(addrm(words), str::dispose);
    hashset::release(addrm(s));
    return 0;
}
"#;
    let Some(out) = stdout_of("hashset", src) else {
        return;
    };
    assert_lines(
        "hashset",
        &out,
        &["0100", "10114 100", "750", "-500 499 750", "1011"],
    );
}

#[test]
fn deque_operations() {
    let src = r#"
fn show(d: ref(Deque[i32])) -> void {
    io::put_char(91);
    let i: usize = cast(usize, 0);
    while (i < deque::len(d)) {
        if (i > cast(usize, 0)) { io::put_char(44); }
        io::print_int(deque::get(d, i));
        i = (i + cast(usize, 1));
    }
    io::put_char(93);
    io::put_char(10);
}

fn main() -> i32 {
    let d: Deque[i32] = deque::new(0);
    show(addr(d));
    io::print_int(flag(deque::is_empty(addr(d))));
    io::print_int(unwrap_or(deque::pop_front(addrm(d)), -1));
    io::print_int(unwrap_or(deque::pop_back(addrm(d)), -1));
    io::print_int(unwrap_or(deque::front(addr(d)), -1));
    io::print_int(unwrap_or(deque::back(addr(d)), -1));
    io::put_char(10);

    deque::push_back(addrm(d), 1);
    show(addr(d));
    io::print_int(unwrap_or(deque::front(addr(d)), -1));
    io::print_int(unwrap_or(deque::back(addr(d)), -1));
    io::print_int(unwrap_or(deque::pop_front(addrm(d)), -1));
    io::print_int(cast(i32, deque::len(addr(d))));
    io::put_char(10);

    deque::push_front(addrm(d), 2);
    deque::push_front(addrm(d), 1);
    deque::push_back(addrm(d), 3);
    deque::push_back(addrm(d), 4);
    deque::push_front(addrm(d), 0);   // grows from 4 to 8 while wrapped
    show(addr(d));
    io::print_int(unwrap_or(deque::pop_back(addrm(d)), -1));
    io::print_int(unwrap_or(deque::pop_front(addrm(d)), -1));
    io::put_char(10);
    show(addr(d));

    // A queue that wraps around its buffer many times.
    deque::clear(addrm(d));
    let total: i64 = cast(i64, 0);
    let i: i32 = 0;
    while (i < 1000) {
        deque::push_back(addrm(d), i);
        deque::push_back(addrm(d), (i + 1));
        total = (total + cast(i64, unwrap_or(deque::pop_front(addrm(d)), 0)));
        i = (i + 1);
    }
    io::print_i64(total);
    io::put_char(32);
    io::print_int(cast(i32, deque::len(addr(d))));
    io::put_char(32);
    io::print_int(unwrap_or(deque::front(addr(d)), -1));
    io::put_char(32);
    io::print_int(unwrap_or(deque::back(addr(d)), -1));
    io::put_char(10);
    deque::release(addrm(d));

    // Str elements.
    let q: Deque[Str] = deque::new(str::make());
    deque::push_back(addrm(q), str::from_cstr(cstr("b")));
    deque::push_front(addrm(q), str::from_cstr(cstr("a")));
    while (!deque::is_empty(addr(q))) {
        if let some(s) = deque::pop_front(addrm(q)) {
            str::write_line(addr(s));
            str::dispose(addrm(s));
        }
    }
    deque::release(addrm(q));
    return 0;
}
"#;
    let Some(out) = stdout_of("deque", src) else {
        return;
    };
    assert_lines(
        "deque",
        &out,
        &[
            "[]",
            "1-1-1-1-1",
            "[1]",
            "1110",
            "[0,1,2,3,4]",
            "40",
            "[1,2,3]",
            "250000 1000 500 1000",
            "a",
            "b",
        ],
    );
}

#[test]
fn out_of_range_indices_fail_their_contracts() {
    assert_traps(
        "vec_full",
        r#"
fn main() -> i32 {
    let v = vec::with_capacity(0, 1);
    vec::push_within(addrm(v), 42);
    vec::truncate(addrm(v), 2);
    vec::push_within(addrm(v), 43);
    vec::release(addrm(v));
    return 0;
}
"#,
        "push_within",
    );
    assert_traps(
        "str_full",
        r#"
fn main() -> i32 {
    let s = str::make();
    str::push_byte_within(addrm(s), 65);
    str::dispose(addrm(s));
    return 0;
}
"#,
        "push_byte_within",
    );
    assert_traps(
        "vec_insert_oob",
        r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::insert_at(addrm(v), cast(usize, 1), 5);
    return 0;
}
"#,
        "insert_at",
    );
    assert_traps(
        "vec_remove_oob",
        r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    discard(vec::remove_at(addrm(v), cast(usize, 0)));
    return 0;
}
"#,
        "remove_at",
    );
    assert_traps(
        "vec_copy_range_oob",
        r#"
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    let w: Vec[i32] = vec::copy_range(addr(v), cast(usize, 0), cast(usize, 2));
    discard(w);
    return 0;
}
"#,
        "copy_range",
    );
    assert_traps(
        "deque_get_oob",
        r#"
fn main() -> i32 {
    let d: Deque[i32] = deque::new(0);
    deque::push_back(addrm(d), 1);
    return deque::get(addr(d), cast(usize, 1));
}
"#,
        "get",
    );
}

fn have_z3() -> bool {
    Command::new("z3")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The 1.5 functions the CHANGELOG lists as trap-free in their generated
/// C can be called from `@panics(never)` code (#179); one that keeps a
/// check (`str::parse_i64`'s runtime `@ensures`) is rejected. Needs Z3.
#[test]
fn trap_free_additions_are_callable_from_panics_never_code() {
    if !have_z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let compile = |name: &str, src: &str| {
        let fc = dir.path().join(format!("{name}.fc"));
        std::fs::write(&fc, src).unwrap();
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .arg("compile")
            .arg(&fc)
            .arg("-o")
            .arg(dir.path().join(format!("{name}.c")))
            .output()
            .unwrap()
    };
    let ok = r#"
@panics(never)
fn text(s: mref(Str), t: ref(Str), n: i64) -> void {
    str::push_i64(s, n);
    str::push_u64(s, cast(u64, n));
    str::push_hex_u64(s, cast(u64, n), cast(usize, 4));
    str::push_str(s, t);
    str::push_bytes(s, bytes("a\0b"));
    discard(str::byte_search(t, 0));
    discard(str::eq(t, t));
    discard(str::starts_with(t, t));
    discard(str::ends_with(t, t));
    discard(str::find(t, t));
    discard(str::contains_str(t, t));
    str::push_padded(s, t, cast(usize, 8), cast(u8, 32), true);
}
@panics(never)
fn number(n: i64) -> Str {
    return str::from_i64(n);
}
@panics(never)
fn queue(d: mref(Deque[i32])) -> opt(i32) {
    deque::push_back(d, 1);
    deque::push_front(d, 2);
    discard(deque::pop_back(d));
    return deque::pop_front(d);
}
@panics(never)
fn first(d: ref(Deque[i32])) -> opt(i32) {
    return deque::front(d);
}
@panics(never)
fn last(d: ref(Deque[i32])) -> opt(i32) {
    return deque::back(d);
}
@panics(never)
fn append(v: mref(Vec[i32]), src: ref(Vec[i32])) -> void {
    vec::extend(v, src);
}
@panics(never)
fn copies(src: ref(Vec[i32])) -> Vec[i32] {
    let copied: Vec[i32] = vec::clone(src);
    let joined: Vec[i32] = vec::concat(src, addr(copied));
    vec::release(addrm(copied));
    return joined;
}
@panics(never)
fn edit(v: mref(Vec[i32])) -> void {
    vec::reserve(v, cast(usize, 4));
    vec::dedup(v);
    vec::truncate(v, cast(usize, 3));
}
@panics(never)
fn search(v: ref(Vec[i32]), x: ref(i32)) -> bool {
    return is_ok(vec::binary_search(v, x));
}
@panics(never)
fn fresh() -> Deque[i32] {
    return deque::new(0);
}
fn main() -> i32 {
    return 0;
}
"#;
    let out = compile("ok", ok);
    assert!(
        out.status.success(),
        "rejected:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bad = r#"
@panics(never)
fn parse(s: ref(Str)) -> bool {
    return is_ok(str::parse_i64(s));
}
fn main() -> i32 {
    return 0;
}
"#;
    let out = compile("bad", bad);
    let err = String::from_utf8_lossy(&out.stderr);
    let flat = err.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        !out.status.success() && flat.contains("is @panics(never), but a trap may be"),
        "expected a rejected @panics(never):\n{err}"
    );
}

/// A prelude function proven when fastC is built is proven at the
/// element types fastC's tests use; the `Eq` / `Ord` impl a
/// specialisation calls is the program's, and its traps still count:
/// `vec::binary_search` over a type whose `less_than` can overflow can't
/// be called from `@panics(never)` code, over one whose can't, it can.
/// Needs Z3.
#[test]
fn binary_search_is_judged_with_the_ord_impl_it_calls() {
    if !have_z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = |cmp: &str| {
        format!(
            r#"
struct Key {{
    k: i32,
}}
impl Ord for Key {{
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {{
        return {cmp};
    }}
}}
@panics(never)
fn search(v: ref(Vec[Key]), x: ref(Key)) -> bool {{
    return is_ok(vec::binary_search(v, x));
}}
fn main() -> i32 {{
    return 0;
}}
"#
        )
    };
    let dir = tempfile::tempdir().unwrap();
    let compile = |name: &str, src: &str| {
        let fc = dir.path().join(format!("{name}.fc"));
        std::fs::write(&fc, src).unwrap();
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .arg("compile")
            .arg(&fc)
            .arg("-o")
            .arg(dir.path().join(format!("{name}.c")))
            .output()
            .unwrap()
    };
    let out = compile("safe", &src("(self.k < other.k)"));
    assert!(
        out.status.success(),
        "rejected:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = compile("overflow", &src("((self.k + 1) < other.k)"));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success()
            && err.contains("is @panics(never), but a trap may be")
            && err.contains("`Key_less_than`"),
        "expected a rejected @panics(never):\n{err}"
    );
}

/// The functions `fastc-core.md` documents as trap-free compile to C
/// with no overflow check and no trap at all, unsigned index and length
/// arithmetic included (RFC 0033): they are proven when fastC is built
/// (`@verify(V3)`; `text_codecs.rs`,
/// `prelude_proven_by_build_functions_are_proven_at_v3`), so lowering
/// leaves their checks out. Growing a container past `isize::MAX`
/// elements calls `mem::capacity_overflow`, an allocation failure.
#[test]
fn trap_free_additions_have_no_checks_in_their_c() {
    let src = r#"
fn main() -> i32 {
    let s: Str = str::make();
    let t: Str = str::from_i64(cast(i64, -5));
    str::push_i64(addrm(s), cast(i64, -1));
    str::push_u64(addrm(s), cast(u64, 1));
    str::push_hex_u64(addrm(s), cast(u64, 1), cast(usize, 4));
    str::push_str(addrm(s), addr(t));
    str::push_bytes(addrm(s), bytes("a\0b"));
    str::push_padded(addrm(s), addr(t), cast(usize, 8), cast(u8, 32), true);
    let d: Deque[i32] = deque::new(0);
    deque::push_back(addrm(d), 1);
    deque::push_front(addrm(d), 2);
    discard(deque::pop_back(addrm(d)));
    discard(deque::pop_front(addrm(d)));
    discard(deque::front(addr(d)));
    discard(deque::back(addr(d)));
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 3);
    vec::reserve(addrm(v), cast(usize, 4));
    let copied: Vec[i32] = vec::clone(addr(v));
    let part: Vec[i32] = vec::copy_range(addr(v), 0, 1);
    vec::release(addrm(part));
    let joined: Vec[i32] = vec::concat(addr(v), addr(copied));
    vec::release(addrm(copied));
    vec::release(addrm(joined));
    discard(vec::try_push(addrm(v), 4));
    discard(vec::try_reserve(addrm(v), cast(usize, 4)));
    vec::dedup(addrm(v));
    vec::truncate(addrm(v), cast(usize, 3));
    let x: i32 = 3;
    discard(vec::binary_search(addr(v), addr(x)));
    str::dispose(addrm(s));
    str::dispose(addrm(t));
    deque::release(addrm(d));
    vec::release(addrm(v));
    return 0;
}
"#;
    let c = fastc::compile(src, "t.fc").unwrap_or_else(|e| panic!("{:?}", e));
    let body = |name: &str| -> String {
        let head = c
            .lines()
            .find(|l| l.contains(&format!(" {name}(")) && l.trim_end().ends_with('{'))
            .unwrap_or_else(|| panic!("no definition of {name}"));
        let start = c.find(head).unwrap() + head.len();
        let end = c[start..].find("\n}\n").unwrap() + start;
        c[start..end].to_string()
    };
    for f in [
        "str__push_i64",
        "str__push_u64",
        "str__push_hex_u64",
        "str__push_str",
        "str__push_bytes",
        "str__push_padded",
        "str__from_i64",
        "str__push_byte",
        "vec__push_u8",
        "vec__reserve_u8",
        "vec__extend_u8",
        "vec__next_cap",
        "vec__with_capacity_u8",
        "deque__push_back_i32",
        "deque__push_front_i32",
        "deque__pop_back_i32",
        "deque__pop_front_i32",
        "deque__front_i32",
        "deque__back_i32",
        "deque__grow_i32",
        "deque__slot_i32",
        "vec__push_i32",
        "vec__reserve_i32",
        "vec__clone_i32",
        "vec__concat_i32",
        "vec__dedup_i32",
        "vec__truncate_i32",
        "vec__binary_search_i32",
        "vec__try_push_i32",
        "vec__try_reserve_i32",
    ] {
        // `mem::capacity_overflow` is the allocation failure, not a check.
        let b = body(f).replace("mem__capacity_overflow(", "");
        for trap in [
            "_overflow(",
            "fc_trap",
            "fc_contract_fail",
            "fc_shl",
            "fc_shr",
        ] {
            assert!(!b.contains(trap), "{f} has `{trap}`:\n{b}");
        }
    }
    // Growth past the limit is an allocation failure, not a trap.
    assert!(body("vec__push_i32").contains("mem__capacity_overflow()"));
    // A verified implementation still checks both range limits on entry.
    let range = body("vec__copy_range_i32");
    assert_eq!(range.matches("fc_contract_fail(").count(), 2, "{range}");
    assert!(
        !range.contains("@ensures") && !range.contains("_overflow("),
        "{range}"
    );
}

/// The `test "..." { }` blocks in the four 1.5 examples (one per type,
/// with empty and single-element cases) pass under `fastc test`, with
/// each C compiler and, on Unix, ASan and UBSan.
#[test]
fn example_test_blocks_pass() {
    if cfg!(windows) {
        eprintln!("skipping: fastc test's sanitizer flags are GNU-style");
        return;
    }
    let cache = tempfile::tempdir().unwrap();
    for cc in compilers() {
        for example in [
            "str_format_demo",
            "vec_edit_demo",
            "hashset_demo",
            "deque_demo",
        ] {
            let path = workspace_root()
                .join("examples")
                .join(format!("{example}.fc"));
            let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
                .arg("test")
                .arg(&path)
                .arg("--compiler")
                .arg(&cc.name)
                .arg(format!("--cflags={}", sanitizer_flags().join(" ")))
                .env("XDG_CACHE_HOME", cache.path())
                .env("ASAN_OPTIONS", "detect_leaks=0")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout.contains(" 0 failed"),
                "{example} with {}:\n{stdout}\n{}",
                cc.name,
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}
