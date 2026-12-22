//! End-to-end tests for the prelude modules added in 1.1: `base64`,
//! `base32`, `hex` (RFC 4648), `uuid` (RFC 4122) and the `time`
//! additions (`now_ms`, `monotonic_ns`, `Duration`, ISO 8601).
//!
//! Each test compiles a fastC program that uses the module, builds the
//! generated C with every C compiler `tests/common` finds (`cc` and
//! `clang` on Unix; MSVC, clang-cl, ... on Windows), warnings as errors,
//! runs every binary and checks its stdout.
//! Expected values come from the RFCs' own test vectors where they
//! exist (RFC 4648 §10, the RFC 4122 example UUID) and from Python's
//! `datetime` for the calendar cases.

mod common;

use common::{compilers, exe_path, workspace_root};
use std::path::Path;
use std::process::{Command, Output};

/// Compile `src` with fastc, then with every compiler in
/// [`compilers`], run each binary and return the outputs (one per
/// compiler).
fn build_and_run(label: &str, src: &str) -> Vec<Output> {
    let dir = tempfile::Builder::new()
        .prefix("fastc_stdlib_")
        .tempdir()
        .unwrap();
    build_and_run_in(dir.path(), label, src)
}

/// [`build_and_run`] in `dir`, which keeps the binaries (`main_<cc>`).
fn build_and_run_in(dir: &Path, label: &str, src: &str) -> Vec<Output> {
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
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
            let bin = exe_path(dir, &format!("main_{}", cc.name));
            cc.must_build(label, &c, &[&runtime], &bin, &[]);
            run(&bin)
        })
        .collect()
}

fn run(bin: &Path) -> Output {
    Command::new(bin).output().unwrap()
}

/// Build, run, require exit 0 and identical output from every
/// compiler, and return that output.
fn stdout_of(label: &str, src: &str) -> String {
    let outs = build_and_run(label, src);
    let first = String::from_utf8(outs[0].stdout.clone()).unwrap();
    for o in &outs {
        assert!(
            o.status.success(),
            "{label} exited with {:?}\nstdout:\n{}",
            o.status,
            String::from_utf8_lossy(&o.stdout)
        );
        assert_eq!(String::from_utf8_lossy(&o.stdout), first, "{label}");
    }
    first
}

fn assert_lines(label: &str, actual: &str, expected: &[&str]) {
    let got: Vec<&str> = actual.lines().collect();
    assert_eq!(got, expected, "{label}: output mismatch");
}

/// Helpers shared by the codec programs. `show_opt` prints decoded
/// bytes as lowercase hex (so binary output stays printable), or
/// `none`.
const CODEC_HELPERS: &str = r#"
fn text(c: raw(u8)) -> Str {
    return str::from_cstr(c);
}

fn same(a: Vec[u8], b: ref(Vec[u8])) -> bool {
    let x: Str = Str { data: a };
    // `deref(b)` would be a second owner of `b`'s buffer (#217).
    let y: Str = Str { data: vec::clone(b) };
    let eq: bool = str::eq(addr(x), addr(y));
    str::dispose(addrm(x));
    str::dispose(addrm(y));
    return eq;
}

fn show_opt(o: opt(Vec[u8])) -> void {
    if let v = unwrap_checked(o) {
        let h: Str = hex::encode(addr(v));
        if (h.data.len == cast(usize, 0)) {
            io::println(cstr("(empty)"));
        } else {
            str::write_line(addr(h));
        }
    } else {
        io::println(cstr("none"));
    }
}
"#;

/// RFC 4648 §10 inputs, in order.
const RFC_INPUTS: &[&str] = &["", "f", "fo", "foo", "foob", "fooba", "foobar"];

fn hex_of(s: &str) -> String {
    if s.is_empty() {
        return "(empty)".to_string();
    }
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Expand one line per RFC input: encode with `enc`, print, decode
/// the printed form with `dec`, print the decoded bytes.
fn vector_program(enc: &str, dec: &str) -> String {
    let mut body = String::new();
    for input in RFC_INPUTS {
        body.push_str(&format!(
            "    {{\n        let s: Str = text(cstr(\"{input}\"));\n        \
             let e: Str = {enc}(addr(s.data));\n        str::write_line(addr(e));\n        \
             show_opt({dec}(addr(e)));\n    }}\n"
        ));
    }
    format!("{CODEC_HELPERS}\nfn main() -> i32 {{\n{body}    return 0;\n}}\n")
}

fn expected_vectors(encoded: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for (input, enc) in RFC_INPUTS.iter().zip(encoded) {
        out.push(enc.to_string());
        out.push(hex_of(input));
    }
    out
}

fn check_vectors(label: &str, enc: &str, dec: &str, encoded: &[&str]) {
    let out = stdout_of(label, &vector_program(enc, dec));
    let expected = expected_vectors(encoded);
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_lines(label, &out, &expected);
}

#[test]
fn base64_rfc4648_vectors() {
    check_vectors(
        "b64",
        "base64::encode",
        "base64::decode",
        &[
            "", "Zg==", "Zm8=", "Zm9v", "Zm9vYg==", "Zm9vYmE=", "Zm9vYmFy",
        ],
    );
}

#[test]
fn base64_url_vectors_are_unpadded() {
    check_vectors(
        "b64url",
        "base64::encode_url",
        "base64::decode_url",
        &["", "Zg", "Zm8", "Zm9v", "Zm9vYg", "Zm9vYmE", "Zm9vYmFy"],
    );
}

#[test]
fn base32_rfc4648_vectors() {
    check_vectors(
        "b32",
        "base32::encode",
        "base32::decode",
        &[
            "",
            "MY======",
            "MZXQ====",
            "MZXW6===",
            "MZXW6YQ=",
            "MZXW6YTB",
            "MZXW6YTBOI======",
        ],
    );
}

#[test]
fn base32_unpadded_vectors() {
    check_vectors(
        "b32np",
        "base32::encode_unpadded",
        "base32::decode",
        &[
            "",
            "MY",
            "MZXQ",
            "MZXW6",
            "MZXW6YQ",
            "MZXW6YTB",
            "MZXW6YTBOI",
        ],
    );
}

#[test]
fn base32hex_rfc4648_vectors() {
    check_vectors(
        "b32hex",
        "base32::encode_hex",
        "base32::decode_hex",
        &[
            "",
            "CO======",
            "CPNG====",
            "CPNMU===",
            "CPNMUOG=",
            "CPNMUOJ1",
            "CPNMUOJ1E8======",
        ],
    );
}

#[test]
fn base32hex_unpadded_vectors() {
    check_vectors(
        "b32hexnp",
        "base32::encode_hex_unpadded",
        "base32::decode_hex",
        &[
            "",
            "CO",
            "CPNG",
            "CPNMU",
            "CPNMUOG",
            "CPNMUOJ1",
            "CPNMUOJ1E8",
        ],
    );
}

#[test]
fn base16_rfc4648_vectors() {
    check_vectors(
        "b16",
        "hex::encode_upper",
        "hex::decode",
        &[
            "",
            "66",
            "666F",
            "666F6F",
            "666F6F62",
            "666F6F6261",
            "666F6F626172",
        ],
    );
}

#[test]
fn hex_lowercase_vectors() {
    check_vectors(
        "hexlower",
        "hex::encode",
        "hex::decode",
        &[
            "",
            "66",
            "666f",
            "666f6f",
            "666f6f62",
            "666f6f6261",
            "666f6f626172",
        ],
    );
}

/// Bytes that exercise symbols 62 and 63, where the standard and
/// URL-safe alphabets differ, plus every byte value round-tripping.
#[test]
fn base64_alphabets_differ_in_symbols_62_and_63() {
    let src = format!(
        r#"{CODEC_HELPERS}
fn main() -> i32 {{
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), cast(u8, 251));
    vec::push(addrm(v), cast(u8, 255));
    let s: Str = base64::encode(addr(v));
    let u: Str = base64::encode_url(addr(v));
    str::write_line(addr(s));
    str::write_line(addr(u));
    show_opt(base64::decode(addr(s)));
    show_opt(base64::decode_url(addr(u)));
    // The other alphabet's symbols are rejected.
    show_opt(base64::decode_url(addr(s)));
    show_opt(base64::decode(addr(u)));
    // All 256 byte values survive every codec.
    let all: Vec[u8] = vec::new(cast(u8, 0));
    let i: i32 = 0;
    while (i < 256) {{
        vec::push(addrm(all), cast(u8, i));
        i = (i + 1);
    }}
    let good: i32 = 0;
    let e1: Str = base64::encode(addr(all));
    if let d = unwrap_checked(base64::decode(addr(e1))) {{
        if (same(d, addr(all))) {{ good = (good + 1); }}
    }}
    let e2: Str = base64::encode_url(addr(all));
    if let d = unwrap_checked(base64::decode_url(addr(e2))) {{
        if (same(d, addr(all))) {{ good = (good + 1); }}
    }}
    let e3: Str = base32::encode(addr(all));
    if let d = unwrap_checked(base32::decode(addr(e3))) {{
        if (same(d, addr(all))) {{ good = (good + 1); }}
    }}
    let e4: Str = base32::encode_hex(addr(all));
    if let d = unwrap_checked(base32::decode_hex(addr(e4))) {{
        if (same(d, addr(all))) {{ good = (good + 1); }}
    }}
    let e5: Str = hex::encode(addr(all));
    if let d = unwrap_checked(hex::decode(addr(e5))) {{
        if (same(d, addr(all))) {{ good = (good + 1); }}
    }}
    io::print_int(good);
    io::put_char(10);
    return 0;
}}
"#
    );
    let out = stdout_of("b64alpha", &src);
    assert_lines(
        "b64alpha",
        &out,
        &["+/8=", "-_8", "fbff", "fbff", "none", "none", "5"],
    );
}

/// One `decode` call per input; prints `none` or the decoded hex.
fn decode_program(dec: &str, inputs: &[&str]) -> String {
    let mut body = String::new();
    for input in inputs {
        body.push_str(&format!(
            "    {{\n        let s: Str = text(cstr(\"{input}\"));\n        \
             show_opt({dec}(addr(s)));\n    }}\n"
        ));
    }
    format!("{CODEC_HELPERS}\nfn main() -> i32 {{\n{body}    return 0;\n}}\n")
}

fn check_decodes(label: &str, dec: &str, cases: &[(&str, &str)]) {
    let inputs: Vec<&str> = cases.iter().map(|c| c.0).collect();
    let expected: Vec<&str> = cases.iter().map(|c| c.1).collect();
    let out = stdout_of(label, &decode_program(dec, &inputs));
    assert_lines(label, &out, &expected);
}

#[test]
fn base64_decode_rejects_invalid_input() {
    check_decodes(
        "b64bad",
        "base64::decode",
        &[
            ("Zg==", "66"),
            ("Zg", "none"),        // padding is required
            ("Zg=", "none"),       // wrong amount of padding
            ("Zg===", "none"),     // too much padding
            ("Z===", "none"),      // a lone symbol is a truncated quantum
            ("Zh==", "none"),      // non-zero trailing pad bits
            ("Zm9v====", "none"),  // padding after a full quantum
            ("Zg==Zg==", "none"),  // padding in the middle
            ("Zm9v!A==", "none"),  // byte outside the alphabet
            ("Zm9v YmFy", "none"), // whitespace is not skipped
            ("Zm9-", "none"),      // URL-safe symbol
            ("=", "none"),
            ("====", "none"),
            ("", "(empty)"),
        ],
    );
}

#[test]
fn base64_url_decode_padding_is_optional_but_checked() {
    check_decodes(
        "b64urlbad",
        "base64::decode_url",
        &[
            ("Zg", "66"),
            ("Zg==", "66"),
            ("Zg=", "none"),
            ("Z", "none"),
            ("Zh", "none"),
            ("-_8", "fbff"),
            ("+/8", "none"),
        ],
    );
}

#[test]
fn base32_decode_rejects_invalid_input() {
    check_decodes(
        "b32bad",
        "base32::decode",
        &[
            ("MY======", "66"),
            ("MY", "66"),
            ("MY=====", "none"),    // wrong amount of padding
            ("M=======", "none"),   // truncated quantum
            ("MZX=====", "none"),   // 3 symbols is never a valid tail
            ("MZ======", "none"),   // non-zero trailing pad bits
            ("my======", "none"),   // the alphabet is upper case
            ("MY======MY", "none"), // padding in the middle
            ("MZXW1===", "none"),   // '1' is not in the alphabet
        ],
    );
}

#[test]
fn hex_decode_accepts_both_cases_and_rejects_the_rest() {
    check_decodes(
        "hexbad",
        "hex::decode",
        &[
            ("666F6F", "666f6f"),
            ("666f6f", "666f6f"),
            ("DeadBeef", "deadbeef"),
            ("666", "none"),
            ("6g", "none"),
            ("66=", "none"),
            ("0x66", "none"),
        ],
    );
}

#[test]
fn encoded_len_matches_rfc_formula() {
    let src = r#"
fn main() -> i32 {
    let n: usize = cast(usize, 0);
    while (n < cast(usize, 10)) {
        io::print_int(cast(i32, base64::encoded_len(n)));
        io::put_char(32);
        n = (n + cast(usize, 1));
    }
    io::put_char(10);
    return 0;
}
"#;
    let out = stdout_of("enclen", src);
    assert_eq!(out, "0 4 4 4 8 8 8 12 12 12 \n");
}

// --- uuid ---

#[test]
fn uuid_parse_and_format_round_trip() {
    let src = r#"
fn show(o: opt(Uuid)) -> void {
    if let u = unwrap_checked(o) {
        let s: Str = uuid::format(u);
        str::write_line(addr(s));
    } else {
        io::println(cstr("none"));
    }
}

fn p(c: raw(u8)) -> opt(Uuid) {
    let s: Str = str::from_cstr(c);
    return uuid::parse(addr(s));
}

fn main() -> i32 {
    // The example UUID from RFC 4122 §3 (a version 1 UUID).
    show(p(cstr("f81d4fae-7dec-11d0-a765-00a0c91e6bf6")));
    show(p(cstr("F81D4FAE-7DEC-11D0-A765-00A0C91E6BF6")));
    if let u = unwrap_checked(p(cstr("f81d4fae-7dec-11d0-a765-00a0c91e6bf6"))) {
        io::print_int(uuid::version(u));
        io::put_char(10);
    }
    let z: Str = uuid::format(uuid::nil());
    str::write_line(addr(z));
    if (uuid::is_nil(uuid::nil())) { io::println(cstr("nil")); }
    show(p(cstr("ffffffff-ffff-ffff-ffff-ffffffffffff")));
    show(p(cstr("f81d4fae-7dec-11d0-a765-00a0c91e6bf")));
    show(p(cstr("f81d4fae-7dec-11d0-a765-00a0c91e6bf6a")));
    show(p(cstr("f81d4fae7dec-11d0-a765-00a0c91e6bf6-")));
    show(p(cstr("f81d4fae-7dec-11d0-a765_00a0c91e6bf6")));
    show(p(cstr("g81d4fae-7dec-11d0-a765-00a0c91e6bf6")));
    show(p(cstr("{f81d4fae-7dec-11d0-a765-00a0c91e6bf6}")));
    show(p(cstr("f81d4fae7dec11d0a76500a0c91e6bf6")));
    show(p(cstr("urn:uuid:f81d4fae-7dec-11d0-a765-00a0c91e6bf6")));
    show(p(cstr(" f81d4fae-7dec-11d0-a765-00a0c91e6bf")));
    show(p(cstr("")));
    return 0;
}
"#;
    let out = stdout_of("uuid_parse", src);
    assert_lines(
        "uuid_parse",
        &out,
        &[
            "f81d4fae-7dec-11d0-a765-00a0c91e6bf6",
            "f81d4fae-7dec-11d0-a765-00a0c91e6bf6",
            "1",
            "00000000-0000-0000-0000-000000000000",
            "nil",
            "ffffffff-ffff-ffff-ffff-ffffffffffff",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
        ],
    );
}

fn is_canonical_v4(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    for (i, &c) in b.iter().enumerate() {
        let ok = match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        };
        if !ok {
            return false;
        }
    }
    // Version nibble 4; variant bits 10 => 8, 9, a or b.
    b[14] == b'4' && matches!(b[19], b'8' | b'9' | b'a' | b'b')
}

#[test]
fn uuid_v4_sets_version_and_variant_and_round_trips() {
    let src = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    let i: i32 = 0;
    let bad: i32 = 0;
    while (i < 200) {
        let u: Uuid = uuid::v4(addr(bundle.rand));
        if (uuid::version(u) != 4) { bad = (bad + 1); }
        let s: Str = uuid::format(u);
        if let back = unwrap_checked(uuid::parse(addr(s))) {
            if (!uuid::equal(back, u)) { bad = (bad + 1); }
        } else {
            bad = (bad + 1);
        }
        str::write_line(addr(s));
        str::dispose(addrm(s));
        i = (i + 1);
    }
    return bad;
}
"#;
    // Every run draws fresh entropy, so check each binary on its own.
    for o in build_and_run("uuid_v4", src) {
        assert!(o.status.success(), "uuid_v4 exited with {:?}", o.status);
        let out = String::from_utf8(o.stdout).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 200);
        for l in &lines {
            assert!(is_canonical_v4(l), "not a canonical v4 UUID: {l:?}");
        }
        let unique: std::collections::BTreeSet<&&str> = lines.iter().collect();
        assert_eq!(unique.len(), 200, "v4 UUIDs repeated within one run");
    }
}

/// Run every built binary twice; return the stdout of each run.
fn two_runs_each(label: &str, src: &str) -> Vec<(String, String)> {
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_stdlib_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
    build_and_run_in(dir, label, src)
        .into_iter()
        .zip(compilers())
        .map(|(first, cc)| {
            assert!(first.status.success(), "{label}: {:?}", first.status);
            let second = run(&exe_path(dir, &format!("main_{}", cc.name)));
            assert!(second.status.success(), "{label}: {:?}", second.status);
            (
                String::from_utf8(first.stdout).unwrap(),
                String::from_utf8(second.stdout).unwrap(),
            )
        })
        .collect()
}

#[test]
fn uuid_v4_differs_between_processes() {
    // v4 reads OS entropy, so two runs of the same binary produce
    // different UUIDs; both keep the version and variant bits.
    let src = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    let s: Str = uuid::format(uuid::v4(addr(bundle.rand)));
    str::write_line(addr(s));
    return 0;
}
"#;
    for (a, b) in two_runs_each("uuid_procs", src) {
        let (a, b) = (a.trim(), b.trim());
        assert!(is_canonical_v4(a), "{a}");
        assert!(is_canonical_v4(b), "{b}");
        assert_ne!(a, b, "two processes produced the same v4 UUID");
    }
}

#[test]
fn seed_makes_next_u32_reproducible_but_not_v4() {
    let src = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    let c: ref(CapRand) = addr(bundle.rand);
    rand::seed(c, cast(u32, 42));
    let x1: u32 = rand::next_u32(c);
    let a: Uuid = uuid::v4(c);
    rand::seed(c, cast(u32, 42));
    let x2: u32 = rand::next_u32(c);
    let b: Uuid = uuid::v4(c);
    io::print_i64(cast(i64, x1));
    io::put_char(10);
    io::print_i64(cast(i64, x2));
    io::put_char(10);
    // Re-seeding replays next_u32 but never a UUID.
    if (uuid::equal(a, b)) { return 1; }
    let r: Vec[u8] = rand::random_bytes(c, cast(usize, 32));
    let q: Vec[u8] = rand::random_bytes(c, cast(usize, 32));
    let rs: Str = hex::encode(addr(r));
    let qs: Str = hex::encode(addr(q));
    str::write_line(addr(rs));
    if (str::eq(addr(rs), addr(qs))) { return 2; }
    return 0;
}
"#;
    for (first, second) in two_runs_each("rand_seed", src) {
        let l1: Vec<&str> = first.lines().collect();
        let l2: Vec<&str> = second.lines().collect();
        // LCG from seed 42: 42 * 1664525 + 1013904223 mod 2^32.
        assert_eq!(&l1[..2], &["1083814273", "1083814273"]);
        assert_eq!(&l1[..2], &l2[..2], "seeded stream must be reproducible");
        assert_eq!(l1[2].len(), 64, "random_bytes(32) as hex");
        assert_ne!(l1[2], l2[2], "random_bytes repeated across processes");
    }
}

#[test]
fn unseeded_next_u32_differs_between_processes() {
    let src = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    io::print_i64(cast(i64, rand::next_u32(addr(bundle.rand))));
    io::put_char(10);
    io::print_i64(cast(i64, rand::next_u32(addr(bundle.rand))));
    io::put_char(10);
    return 0;
}
"#;
    for (a, b) in two_runs_each("rand_unseeded", src) {
        assert_ne!(a, b, "unseeded next_u32 repeated across processes");
    }
}

#[test]
fn uuid_v4_without_the_capability_is_rejected() {
    // A function that does not receive `CapRand` cannot fabricate one.
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_stdlib_uuid_nocap_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
    let fc = dir.join("main.fc");
    std::fs::write(
        &fc,
        "fn sneaky() -> Uuid {\n    let c: CapRand = CapRand {};\n    return uuid::v4(addr(c));\n}\n\
         fn main() -> i32 {\n    let u: Uuid = sneaky();\n    return uuid::version(u);\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(dir.join("main.c"))
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "fabricating CapRand outside main must be rejected"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("capability fabrication"), "{stderr}");
}

#[test]
fn prelude_contracts_stay_out_of_the_user_discharge_report() {
    // The new prelude functions carry @requires/@ensures. Their runtime
    // checks are in the generated C, but the report lists only the
    // user's own obligations.
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_stdlib_report_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    std::fs::write(
        &fc,
        "@requires(n > 0)\n\
         fn half(n: i32) -> i32 { return (n / 2); }\n\
         fn main() -> i32 {\n    \
         let s: Str = str::from_cstr(cstr(\"hi\"));\n    \
         let e: Str = base64::encode(addr(s.data));\n    \
         return (half(4) - cast(i32, e.data.len)) + 2;\n\
         }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        // Without z3 on PATH `--prove` degrades to tier 1, which is
        // all this test needs.
        .arg("--prove")
        .arg("--discharge-output=-")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = String::from_utf8_lossy(&out.stderr);
    assert!(report.contains("\"function\": \"half\""), "{report}");
    for prelude_fn in ["base64__", "base32__", "hex__", "uuid__", "time__"] {
        assert!(
            !report.contains(prelude_fn),
            "{prelude_fn} in report:\n{report}"
        );
    }
    let c_src = std::fs::read_to_string(&c).unwrap();
    assert!(
        c_src.contains("in base64::encode"),
        "the prelude's runtime contract checks must stay in the C"
    );
}

fn z3_on_path() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// `fastc compile --level V3 --discharge-output=-` on `src`; returns
/// the output and the generated C. With `allow_runtime_checks`, `src`
/// sits in a project whose `fastc.toml` sets it (RFC 0014).
fn compile_v3(label: &str, src: &str, allow_runtime_checks: bool) -> (Output, String) {
    let dir_guard = tempfile::Builder::new()
        .prefix(&format!("fastc_stdlib_v3_{label}_"))
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    std::fs::write(&fc, src).unwrap();
    if allow_runtime_checks {
        std::fs::write(
            dir.join("fastc.toml"),
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[verification]\n\
             allow_runtime_checks = true\n",
        )
        .unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .args(["--level", "V3", "--discharge-output=-"])
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .unwrap();
    let c_src = std::fs::read_to_string(&c).unwrap_or_default();
    (out, c_src)
}

const USES_BASE64_AND_UUID: &str = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    let s: Str = str::from_cstr(cstr("hi"));
    let e: Str = base64::encode(addr(s.data));
    let h: Str = hex::encode(addr(s.data));
    let u: Uuid = uuid::v4(addr(bundle.rand));
    let t: Str = uuid::format(u);
    str::write_line(addr(e));
    str::write_line(addr(h));
    if (t.data.len != cast(usize, 36)) {
        return 1;
    }
    return 0;
}
"#;

#[test]
fn v3_build_needs_prelude_calls_proven_or_allowed() {
    // Since 1.6 (RFC 0014) a call into the prelude whose precondition is
    // left to the prelude's entry check is a runtime trap, and fails V3:
    // `s.data`'s length is not known, so `base64::encode`'s bound on it
    // can't be proven.
    let (out, _) = compile_v3("strict", USES_BASE64_AND_UUID, false);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "V3 build passed:\n{err}");
    assert!(
        err.contains("main::call0->base64::encode") && err.contains("allow_runtime_checks"),
        "{err}"
    );

    // The prelude's @ensures (base64 output length, uuid version bits)
    // are not the user's obligations: with `allow_runtime_checks`, a V3
    // build of a program that uses them, with no contracts of its own,
    // needs no proof (and no z3), and the prelude's runtime checks stay
    // in the C.
    let (out, c_src) = compile_v3("plain", USES_BASE64_AND_UUID, true);
    assert!(
        out.status.success(),
        "V3 build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The calls into the prelude are reported (#169: never dropped), as
    // `runtime`: the prelude's entry checks always stay, and
    // `allow_runtime_checks` accepts them. Nothing else is.
    let report = String::from_utf8_lossy(&out.stderr);
    let v: serde_json::Value =
        serde_json::from_str(&report[report.find('{').unwrap()..]).expect("discharge JSON");
    for o in v["obligations"].as_array().unwrap() {
        assert_eq!(o["clause"], "call_site", "{report}");
        assert_eq!(o["prelude_callee"], true, "{report}");
    }
    for check in ["in base64::encode", "in hex::encode", "in uuid::v4"] {
        assert!(c_src.contains(check), "missing runtime check `{check}`");
    }
    let outs = build_and_run("v3_plain", USES_BASE64_AND_UUID);
    for o in outs {
        assert!(o.status.success(), "exited with {:?}", o.status);
        assert_eq!(String::from_utf8_lossy(&o.stdout), "aGk=\n6869\n");
    }
}

#[test]
fn v3_build_with_user_contracts_reports_only_the_users_obligations() {
    if !z3_on_path() {
        eprintln!("skipping: z3 not on PATH (V3 needs it to prove `next`)");
        return;
    }
    let src = USES_BASE64_AND_UUID.replacen(
        "fn main() -> i32 {",
        "@requires(n >= 0)\n@requires(n < 1000)\n@ensures(result > n)\n\
         fn next(n: i32) -> i32 {\n    if (n > 500) {\n        return n + 1;\n    }\n    \
         return n + 2;\n}\n\nfn main() -> i32 {\n    if (next(3) != 5) {\n        return 2;\n    }",
        1,
    );
    let (out, c_src) = compile_v3("contracts", &src, true);
    let report = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "V3 build failed:\n{report}");
    let v: serde_json::Value =
        serde_json::from_str(&report[report.find('{').unwrap()..]).expect("discharge JSON");
    let fns: Vec<&str> = v["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["function"].as_str().unwrap())
        .collect();
    assert!(fns.contains(&"next"), "{fns:?}");
    // The user's obligations, and the user's calls into the prelude
    // (#169), which `allow_runtime_checks` accepts: the prelude checks
    // its own entry.
    assert!(
        v["obligations"].as_array().unwrap().iter().all(|o| {
            let f = o["function"].as_str().unwrap();
            f == "next" || f.ends_with("->next") || o["prelude_callee"] == true
        }),
        "only the user's obligations are reported: {fns:?}"
    );
    assert!(c_src.contains("in base64::encode"));
}

// --- time ---

#[test]
fn format_iso8601_known_instants() {
    let cases: &[(i64, &str)] = &[
        (0, "1970-01-01T00:00:00Z"),
        (-1, "1969-12-31T23:59:59Z"),
        (-31536000, "1969-01-01T00:00:00Z"),
        (951782400, "2000-02-29T00:00:00Z"),
        (4107542400, "2100-03-01T00:00:00Z"),
        (1700000000, "2023-11-14T22:13:20Z"),
        (-62135596800, "0001-01-01T00:00:00Z"),
        (-62167219200, "0000-01-01T00:00:00Z"),
        (253402300799, "9999-12-31T23:59:59Z"),
    ];
    let mut body = String::new();
    for (t, _) in cases {
        body.push_str(&format!(
            "    {{\n        let s: Str = time::format_iso8601(cast(i64, {t}));\n        \
             str::write_line(addr(s));\n        \
             if let back = unwrap_checked(time::parse_iso8601(addr(s))) {{\n            \
             if (back != cast(i64, {t})) {{ return 1; }}\n        }} else {{\n            \
             return 2;\n        }}\n    }}\n"
        ));
    }
    let src = format!("fn main() -> i32 {{\n{body}    return 0;\n}}\n");
    let out = stdout_of("iso_fmt", &src);
    let expected: Vec<&str> = cases.iter().map(|c| c.1).collect();
    assert_lines("iso_fmt", &out, &expected);
}

#[test]
fn format_iso8601_traps_outside_four_digit_years() {
    for (label, t) in [("iso_hi", "253402300800"), ("iso_lo", "-62167219201")] {
        let src = format!(
            "fn main() -> i32 {{\n    let s: Str = time::format_iso8601(cast(i64, {t}));\n    \
             str::write_line(addr(s));\n    return 0;\n}}\n"
        );
        for o in build_and_run(label, &src) {
            assert!(
                common::is_trap(&o.status),
                "{label}: the @requires range check must trap, got {:?}",
                o.status
            );
        }
    }
}

#[test]
fn parse_iso8601_offsets_fractions_and_rejections() {
    let cases: &[(&str, &str)] = &[
        ("1970-01-01T00:00:00Z", "0"),
        ("1970-01-01t00:00:00z", "0"),
        ("2000-02-29T05:30:00+05:30", "951782400"),
        ("2000-02-28T19:00:00-05:00", "951782400"),
        ("1970-01-01T00:00:00+00:00", "0"),
        ("1970-01-01T00:00:00-00:00", "0"),
        ("1970-01-01T00:00:00.999Z", "0"),
        ("1969-12-31T23:59:59.5Z", "-1"),
        ("2100-03-01T00:00:00Z", "4107542400"),
        // Rejected:
        ("2023-02-29T00:00:00Z", "none"),
        ("2100-02-29T00:00:00Z", "none"),
        ("2000-13-01T00:00:00Z", "none"),
        ("2000-00-10T00:00:00Z", "none"),
        ("2000-04-31T00:00:00Z", "none"),
        ("2000-01-01T24:00:00Z", "none"),
        ("2000-01-01T00:60:00Z", "none"),
        ("2000-01-01T00:00:60Z", "none"),
        ("2000-01-01T00:00:00", "none"),
        ("2000-01-01 00:00:00Z", "none"),
        ("2000-01-01T00:00:00Zjunk", "none"),
        ("2000-01-01T00:00:00.Z", "none"),
        ("2000-01-01T00:00:00+05:3", "none"),
        ("2000-01-01T00:00:00+0530", "none"),
        ("2000-01-01T00:00:00+24:00", "none"),
        ("20000101T000000Z", "none"),
        ("2000-1-01T00:00:00Z", "none"),
        ("", "none"),
    ];
    let mut body = String::new();
    for (input, _) in cases {
        body.push_str(&format!("    show(str::from_cstr(cstr(\"{input}\")));\n"));
    }
    let src = format!(
        r#"
fn show(s: Str) -> void {{
    if let t = unwrap_checked(time::parse_iso8601(addr(s))) {{
        io::print_i64(t);
        io::put_char(10);
    }} else {{
        io::println(cstr("none"));
    }}
}}

fn main() -> i32 {{
{body}    return 0;
}}
"#
    );
    let out = stdout_of("iso_parse", &src);
    let expected: Vec<&str> = cases.iter().map(|c| c.1).collect();
    assert_lines("iso_parse", &out, &expected);
}

#[test]
fn now_ms_monotonic_ns_and_duration() {
    let src = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    let c: ref(CapTimeRead) = addr(bundle.time_read);
    let secs: i64 = time::now(c);
    let ms: i64 = time::now_ms(c);
    io::print_i64(secs);
    io::put_char(10);
    io::print_i64(ms);
    io::put_char(10);
    // now and now_ms agree to within a couple of seconds.
    let diff: i64 = ((ms / cast(i64, 1000)) - secs);
    if ((diff < cast(i64, -2)) || (diff > cast(i64, 2))) { return 1; }
    // The monotonic clock never goes backwards.
    let prev: u64 = time::monotonic_ns(c);
    let i: i32 = 0;
    while (i < 10000) {
        let cur: u64 = time::monotonic_ns(c);
        if (cur < prev) { return 2; }
        prev = cur;
        i = (i + 1);
    }
    let d: Duration = time::from_secs(cast(i64, 3));
    io::print_i64(time::as_millis(d));
    io::put_char(10);
    io::print_i64(time::as_secs(time::from_millis(cast(i64, -1500))));
    io::put_char(10);
    let sum: Duration = time::duration_add(d, time::from_millis(cast(i64, 250)));
    io::print_i64(time::as_millis(sum));
    io::put_char(10);
    io::print_i64(time::as_millis(time::duration_sub(time::from_millis(cast(i64, 250)), d)));
    io::put_char(10);
    io::print_i64(time::as_millis(time::between(cast(i64, 1000), cast(i64, 4500))));
    io::put_char(10);
    return 0;
}
"#;
    // Clock readings differ between runs, so check each binary alone.
    for o in build_and_run("time_now", src) {
        let out = String::from_utf8(o.stdout).unwrap();
        assert!(o.status.success(), "exited with {:?}: {out}", o.status);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 7, "{out}");
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let ms: i64 = lines[1].parse().unwrap();
        assert!(
            (wall - ms).abs() < 60_000,
            "now_ms {ms} far from the host clock {wall}"
        );
        assert_eq!(&lines[2..], &["3000", "-1", "3250", "-2750", "3500"]);
    }
}
