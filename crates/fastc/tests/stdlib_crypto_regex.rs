//! End-to-end tests for the prelude modules added in 1.2: `crypto`
//! (SHA-256, HMAC-SHA-256, constant-time compare, secure random bytes)
//! and `regex` (a Thompson-NFA / Pike-VM engine).
//!
//! Each test compiles a fastC program, builds the generated C with `cc`
//! and, when installed, `clang` at `-std=c11 -Wall -Werror`, runs every
//! binary and checks its stdout. Expected values come from the
//! standards' own test vectors (FIPS 180-4 / NIST CSRC examples for
//! SHA-256, RFC 4231 for HMAC-SHA-256) and, for `regex`, from Python's
//! `re` via `scripts/gen_regex_cases.py`, whose output is committed as
//! `tests/data/regex_cases.txt`.
//!
//! Generated C targets POSIX, so these run on Unix only.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn have(compiler: &str) -> bool {
    Command::new(compiler)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// C compilers to build with: `cc` always, plus `clang` if present.
fn compilers() -> Vec<&'static str> {
    let mut out = vec!["cc"];
    if have("clang") {
        out.push("clang");
    }
    out
}

/// Compile `src` with fastc and build it with every compiler in
/// [`compilers`] (with `extra` C flags); return the binaries.
/// Binaries inside their temporary build directory, which is removed
/// when this is dropped (#140).
struct Built {
    _dir: tempfile::TempDir,
    bins: Vec<PathBuf>,
}

impl std::ops::Deref for Built {
    type Target = Vec<PathBuf>;
    fn deref(&self) -> &Vec<PathBuf> {
        &self.bins
    }
}

fn build(label: &str, src: &str, extra: &[&str]) -> Built {
    let dir_guard = tempfile::Builder::new()
        .prefix(&format!("fastc_crypto_regex_{label}_"))
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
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
    let bins = compilers()
        .into_iter()
        .map(|cc| {
            let bin = dir.join(format!("main_{cc}"));
            let built = Command::new(cc)
                .args(["-std=c11", "-Wall", "-Werror"])
                .args(extra)
                .arg("-I")
                .arg(workspace_root().join("runtime"))
                .arg(&c)
                .arg("-o")
                .arg(&bin)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{cc} failed for {label}:\n{}",
                String::from_utf8_lossy(&built.stderr)
            );
            bin
        })
        .collect();
    Built {
        _dir: dir_guard,
        bins,
    }
}

fn run(bin: &Path, args: &[&str]) -> Output {
    Command::new(bin).args(args).output().unwrap()
}

/// Build, run, require exit 0 and identical output from every
/// compiler, and return that output.
fn stdout_of(label: &str, src: &str) -> String {
    let outs: Vec<Output> = build(label, src, &[]).iter().map(|b| run(b, &[])).collect();
    let first = String::from_utf8(outs[0].stdout.clone()).unwrap();
    for o in &outs {
        assert!(
            o.status.success(),
            "{label} exited with {:?}\nstdout:\n{}\nstderr:\n{}",
            o.status,
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&o.stdout), first, "{label}");
    }
    first
}

fn assert_lines(label: &str, actual: &str, expected: &[&str]) {
    let got: Vec<&str> = actual.lines().collect();
    assert_eq!(got, expected, "{label}: output mismatch");
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Helpers shared by the crypto programs: `bytes_of` decodes a hex
/// literal, `show` prints a byte vector as lowercase hex.
const CRYPTO_HELPERS: &str = r#"
fn bytes_of(h: raw(u8)) -> Vec[u8] {
    let s: Str = str::from_cstr(h);
    if let v = unwrap_checked(hex::decode(addr(s))) {
        return v;
    }
    return vec::new(cast(u8, 0));
}

fn text(c: raw(u8)) -> Vec[u8] {
    let s: Str = str::from_cstr(c);
    return s.data;
}

fn show(v: Vec[u8]) -> void {
    let h: Str = hex::encode(addr(v));
    if (h.data.len == cast(usize, 0)) {
        io::println(cstr("(empty)"));
    } else {
        str::write_line(addr(h));
    }
}

fn repeat_byte(b: u8, n: usize) -> Vec[u8] {
    let v: Vec[u8] = vec::with_capacity(cast(u8, 0), n);
    let i: usize = cast(usize, 0);
    while (i < n) {
        vec::push(addrm(v), b);
        i = (i + cast(usize, 1));
    }
    return v;
}
"#;

// --- crypto: SHA-256 ---

#[test]
fn sha256_nist_vectors() {
    // FIPS 180-4 examples (NIST CSRC "SHA256.pdf", "SHA2_Additional"):
    // the empty string, "abc", the 448-bit two-block message, the
    // 896-bit message and one million 'a's (hashed both in one call and
    // streamed in 1000-byte chunks).
    let src = format!(
        "use crypto::Sha256;\n{CRYPTO_HELPERS}{}",
        r#"
fn main() -> i32 {
    let e: Vec[u8] = text(cstr(""));
    show(crypto::sha256(addr(e)));
    let a: Vec[u8] = text(cstr("abc"));
    show(crypto::sha256(addr(a)));
    let m448: Vec[u8] = text(cstr("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"));
    show(crypto::sha256(addr(m448)));
    let m896: Vec[u8] = text(cstr("abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"));
    show(crypto::sha256(addr(m896)));
    let million: Vec[u8] = repeat_byte(cast(u8, 97), cast(usize, 1000000));
    show(crypto::sha256(addr(million)));
    let chunk: Vec[u8] = repeat_byte(cast(u8, 97), cast(usize, 1000));
    let ctx: Sha256 = crypto::sha256_new();
    let i: i32 = 0;
    while (i < 1000) {
        crypto::sha256_update(addrm(ctx), addr(chunk));
        i = (i + 1);
    }
    show(crypto::sha256_finish(addrm(ctx)));
    return 0;
}
"#
    );
    assert_lines(
        "sha256_nist",
        &stdout_of("sha256_nist", &src),
        &[
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ],
    );
}

#[test]
fn sha256_every_length_and_split_agrees() {
    // Every message length 0..=200 (bytes i % 251), which crosses the
    // 55/56-byte padding boundary and the 64-byte block boundary several
    // times. The program hashes the concatenation of the 201 digests;
    // the expected value is Python's
    //   h = sha256(); for n in range(201):
    //       h.update(sha256(bytes(i % 251 for i in range(n))).digest())
    // It also feeds each message in two parts, split at every offset
    // for n < 140, and checks the streamed digest equals the one-shot one.
    let src = format!(
        "use crypto::Sha256;\n{CRYPTO_HELPERS}{}",
        r#"
fn msg(n: usize) -> Vec[u8] {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    let i: usize = cast(usize, 0);
    while (i < n) {
        vec::push(addrm(v), cast(u8, (i % cast(usize, 251))));
        i = (i + cast(usize, 1));
    }
    return v;
}

fn main() -> i32 {
    let all: Sha256 = crypto::sha256_new();
    let bad: i32 = 0;
    let n: usize = cast(usize, 0);
    while (n <= cast(usize, 200)) {
        let m: Vec[u8] = msg(n);
        let d: Vec[u8] = crypto::sha256(addr(m));
        crypto::sha256_update(addrm(all), addr(d));
        if (n < cast(usize, 140)) {
            let cut: usize = cast(usize, 0);
            while (cut <= n) {
                let a: Vec[u8] = vec::new(cast(u8, 0));
                let b: Vec[u8] = vec::new(cast(u8, 0));
                let i: usize = cast(usize, 0);
                while (i < n) {
                    if (i < cut) {
                        vec::push(addrm(a), vec::get(addr(m), i));
                    } else {
                        vec::push(addrm(b), vec::get(addr(m), i));
                    }
                    i = (i + cast(usize, 1));
                }
                let ctx: Sha256 = crypto::sha256_new();
                crypto::sha256_update(addrm(ctx), addr(a));
                crypto::sha256_update(addrm(ctx), addr(b));
                let d2: Vec[u8] = crypto::sha256_finish(addrm(ctx));
                if (!crypto::constant_time_compare(addr(d), addr(d2))) {
                    bad = (bad + 1);
                }
                cut = (cut + cast(usize, 1));
            }
        }
        n = (n + cast(usize, 1));
    }
    show(crypto::sha256_finish(addrm(all)));
    io::print_int(bad);
    io::put_char(10);
    return 0;
}
"#
    );
    assert_lines(
        "sha256_lengths",
        &stdout_of("sha256_lengths", &src),
        &[
            "64ef7c229fce2408b5336b6a542fea0e078c3a87d2da85cb3fc52e2008b65021",
            "0",
        ],
    );
}

// --- crypto: HMAC-SHA-256 ---

#[test]
fn hmac_sha256_rfc4231_test_cases_1_to_7() {
    // RFC 4231 §4.2-§4.8. Test case 5 is truncated to 128 bits in the
    // RFC; the full tag is checked here and its first 16 bytes are the
    // RFC's value. Keys and data are passed as hex.
    let cases: &[(Vec<u8>, Vec<u8>)] = &[
        (vec![0x0b; 20], b"Hi There".to_vec()),
        (b"Jefe".to_vec(), b"what do ya want for nothing?".to_vec()),
        (vec![0xaa; 20], vec![0xdd; 50]),
        ((1u8..=25).collect(), vec![0xcd; 50]),
        (vec![0x0c; 20], b"Test With Truncation".to_vec()),
        (
            vec![0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First".to_vec(),
        ),
        (
            vec![0xaa; 131],
            b"This is a test using a larger than block-size key and a larger \
than block-size data. The key needs to be hashed before being used by the HMAC algorithm."
                .to_vec(),
        ),
    ];
    let mut body = String::new();
    for (k, d) in cases {
        body.push_str(&format!(
            "    {{\n        let k: Vec[u8] = bytes_of(cstr(\"{}\"));\n        \
             let d: Vec[u8] = bytes_of(cstr(\"{}\"));\n        \
             show(crypto::hmac_sha256(addr(k), addr(d)));\n    }}\n",
            hex(k),
            hex(d)
        ));
    }
    let src = format!("{CRYPTO_HELPERS}\nfn main() -> i32 {{\n{body}    return 0;\n}}\n");
    let out = stdout_of("hmac_rfc4231", &src);
    let got: Vec<&str> = out.lines().collect();
    assert_eq!(got.len(), 7, "{out}");
    let expected = [
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
        "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
        "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b",
        "a3b6167473100ee06e0c796c2955552b", // truncated to 128 bits
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
        "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2",
    ];
    for (i, (g, e)) in got.iter().zip(expected.iter()).enumerate() {
        assert_eq!(g.len(), 64, "test case {} tag length", i + 1);
        assert!(g.starts_with(e), "RFC 4231 test case {}: {g} != {e}", i + 1);
    }
}

#[test]
fn hmac_sha256_every_key_length() {
    // Keys of 0..140 bytes (bytes (7i + 3) % 256) over "message": every
    // key-length branch (shorter than, equal to and longer than the
    // 64-byte block). The digest of the concatenated tags is Python's
    //   h = sha256(); for n in range(140):
    //       h.update(hmac.new(bytes((i*7+3) % 256 for i in range(n)),
    //                         b"message", sha256).digest())
    let src = format!(
        "use crypto::Sha256;\n{CRYPTO_HELPERS}{}",
        r#"
fn main() -> i32 {
    let all: Sha256 = crypto::sha256_new();
    let data: Vec[u8] = text(cstr("message"));
    let n: usize = cast(usize, 0);
    while (n < cast(usize, 140)) {
        let k: Vec[u8] = vec::new(cast(u8, 0));
        let i: usize = cast(usize, 0);
        while (i < n) {
            vec::push(addrm(k), cast(u8, (((i * cast(usize, 7)) + cast(usize, 3)) % cast(usize, 256))));
            i = (i + cast(usize, 1));
        }
        let t: Vec[u8] = crypto::hmac_sha256(addr(k), addr(data));
        crypto::sha256_update(addrm(all), addr(t));
        n = (n + cast(usize, 1));
    }
    show(crypto::sha256_finish(addrm(all)));
    return 0;
}
"#
    );
    assert_lines(
        "hmac_lengths",
        &stdout_of("hmac_lengths", &src),
        &["1a4215429f51d405836f15e8d221526230524be9b59d1c305745f40465792acc"],
    );
}

// --- crypto: constant-time compare ---

#[test]
fn constant_time_compare_is_correct() {
    // Equal and unequal inputs: a difference in the first, a middle and
    // the last byte, in a single bit, different lengths (including a
    // prefix and the empty vector), and every single-byte change of a
    // 64-byte vector.
    let src = format!(
        "{CRYPTO_HELPERS}{}",
        r#"
fn eq(a: raw(u8), b: raw(u8)) -> void {
    let x: Vec[u8] = bytes_of(a);
    let y: Vec[u8] = bytes_of(b);
    if (crypto::constant_time_compare(addr(x), addr(y))) {
        io::println(cstr("equal"));
    } else {
        io::println(cstr("differ"));
    }
}

fn main() -> i32 {
    eq(cstr(""), cstr(""));
    eq(cstr("00"), cstr("00"));
    eq(cstr("deadbeef"), cstr("deadbeef"));
    eq(cstr("deadbeef"), cstr("ceadbeef"));
    eq(cstr("deadbeef"), cstr("deaebeef"));
    eq(cstr("deadbeef"), cstr("deadbeee"));
    eq(cstr("80"), cstr("00"));
    eq(cstr("01"), cstr("00"));
    eq(cstr("deadbeef"), cstr("deadbe"));
    eq(cstr("deadbe"), cstr("deadbeef"));
    eq(cstr(""), cstr("00"));
    eq(cstr("00"), cstr(""));
    // Same bytes, different lengths: zero padding must not make them equal.
    eq(cstr("0000"), cstr("000000"));
    // Every single-byte change of a 64-byte vector.
    let base: Vec[u8] = repeat_byte(cast(u8, 90), cast(usize, 64));
    let equal_count: i32 = 0;
    let i: usize = cast(usize, 0);
    while (i < cast(usize, 64)) {
        let other: Vec[u8] = vec::clone(addr(base));
        let p: rawm(u8) = other.data;
        unsafe {
            at(p, i) = cast(u8, 91);
        }
        if (crypto::constant_time_compare(addr(base), addr(other))) {
            equal_count = (equal_count + 1);
        }
        i = (i + cast(usize, 1));
    }
    io::print_int(equal_count);
    io::put_char(10);
    let same: Vec[u8] = vec::clone(addr(base));
    if (crypto::constant_time_compare(addr(base), addr(same))) {
        io::println(cstr("clone equal"));
    }
    return 0;
}
"#
    );
    assert_lines(
        "ct_compare",
        &stdout_of("ct_compare", &src),
        &[
            "equal",
            "equal",
            "equal",
            "differ",
            "differ",
            "differ",
            "differ",
            "differ",
            "differ",
            "differ",
            "differ",
            "differ",
            "differ",
            "0",
            "clone equal",
        ],
    );
}

/// The body of `crypto::constant_time_compare` in `c_src`, from its
/// definition to the closing brace at column 0.
fn ct_compare_body(c_src: &str) -> &str {
    let start = c_src
        .find("bool crypto__constant_time_compare(const Vec_u8* a, const Vec_u8* b) {")
        .expect("constant_time_compare definition");
    let len = c_src[start..].find("\n}\n").expect("end of function");
    &c_src[start..start + len]
}

#[test]
fn constant_time_compare_emits_no_early_exit() {
    // The generated C of the comparison loop: a single `return` at the
    // end, no `break`, `goto` or `return` inside the loop, and the only
    // conditions are on the index and the lengths, never on the bytes.
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_ct_emit_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    // Only the prelude functions a program reaches are emitted (#43),
    // so the program calls it.
    std::fs::write(
        &fc,
        "fn main() -> i32 {\n\
             let a: Vec[u8] = vec::new(cast(u8, 0));\n\
             if (crypto::constant_time_compare(addr(a), addr(a))) { return 0; }\n\
             return 1;\n\
         }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(out.status.success());
    let c_src = std::fs::read_to_string(&c).unwrap();
    let body = ct_compare_body(&c_src);
    assert_eq!(body.matches("return").count(), 1, "{body}");
    assert!(
        body.trim_end()
            .ends_with("return ((diff == ((uint64_t)0)));"),
        "{body}"
    );
    for bad in ["break", "goto", "continue", "switch", "?"] {
        assert!(!body.contains(bad), "`{bad}` in:\n{body}");
    }
    let conditions: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("if ") || l.starts_with("while "))
        .collect();
    assert_eq!(
        conditions,
        [
            "if (lb > n) {",
            "while (i < n) {",
            "if (i < la) {",
            "if (i < lb) {"
        ],
        "{body}"
    );
    assert!(
        body.contains("diff = ((diff | ((uint64_t)((x ^ y)))));"),
        "{body}"
    );
}

// --- crypto: random bytes ---

#[test]
fn random_bytes_reads_os_entropy_through_caprand() {
    let src = r#"
fn main() -> i32 {
    let bundle: Caps = caps::init();
    let a: Vec[u8] = crypto::random_bytes(addr(bundle.rand), cast(usize, 32));
    let b: Vec[u8] = crypto::random_bytes(addr(bundle.rand), cast(usize, 32));
    let z: Vec[u8] = crypto::random_bytes(addr(bundle.rand), cast(usize, 0));
    let big: Vec[u8] = crypto::random_bytes(addr(bundle.rand), cast(usize, 100000));
    io::print_int(cast(i32, a.len));
    io::put_char(32);
    io::print_int(cast(i32, z.len));
    io::put_char(32);
    io::print_int(cast(i32, big.len));
    io::put_char(10);
    if (crypto::constant_time_compare(addr(a), addr(b))) {
        io::println(cstr("repeat"));
    } else {
        io::println(cstr("distinct"));
    }
    // Not all zero: 100000 bytes of OS entropy contain a non-zero byte.
    let nz: i32 = 0;
    let i: usize = cast(usize, 0);
    while (i < big.len) {
        if (vec::get(addr(big), i) != cast(u8, 0)) {
            nz = 1;
        }
        i = (i + cast(usize, 1));
    }
    io::print_int(nz);
    io::put_char(10);
    let h: Str = hex::encode(addr(a));
    str::write_line(addr(h));
    return 0;
}
"#;
    let bins = build("random", src, &[]);
    let first = run(&bins[0], &[]);
    let second = run(&bins[0], &[]);
    for o in [&first, &second] {
        assert!(o.status.success());
    }
    let a = String::from_utf8_lossy(&first.stdout).to_string();
    let b = String::from_utf8_lossy(&second.stdout).to_string();
    let la: Vec<&str> = a.lines().collect();
    let lb: Vec<&str> = b.lines().collect();
    assert_eq!(&la[..3], &["32 0 100000", "distinct", "1"], "{a}");
    assert_eq!(la[3].len(), 64);
    // Two processes draw different bytes.
    assert_ne!(la[3], lb[3]);
}

#[test]
fn random_bytes_requires_caprand() {
    // Without the capability there is no way to call it: fabricating a
    // `CapRand` is rejected.
    let dir_guard = tempfile::Builder::new()
        .prefix("fastc_ct_cap_")
        .tempdir()
        .unwrap();
    let dir = dir_guard.path();
    let fc = dir.join("main.fc");
    std::fs::write(
        &fc,
        "fn main() -> i32 {\n    let c: CapRand = CapRand {};\n    \
         let v: Vec[u8] = crypto::random_bytes(addr(c), cast(usize, 8));\n    \
         return cast(i32, v.len);\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(dir.join("main.c"))
        .output()
        .unwrap();
    assert!(!out.status.success(), "fabricated CapRand was accepted");
}

// --- regex ---

/// The regex case runner. `run_case` decodes the hex-encoded pattern and
/// text, and prints `M <is_match> <start>,<end> ...` (the `find_all`
/// spans) or `E <code> <pos>`. It also checks that `find` agrees with
/// the first `find_all` span and that `check` accepts what `compile`
/// accepts; a disagreement prints a `!` marker that no expected line
/// contains.
const REGEX_RUNNER: &str = r#"
use regex::Regex;
use regex::Match;
use regex::RegexError;

fn unhex(h: raw(u8)) -> Str {
    let s: Str = str::from_cstr(h);
    if let v = unwrap_checked(hex::decode(addr(s))) {
        return Str { data: v };
    }
    return str::make();
}

fn num(n: usize) -> void {
    io::print_int(cast(i32, n));
}

fn run_case(ph: raw(u8), th: raw(u8)) -> void {
    let p: Str = unhex(ph);
    let t: Str = unhex(th);
    if let re = unwrap_checked(regex::compile(addr(p))) {
        io::put_char(77);
        io::put_char(32);
        if (regex::is_match(addr(re), addr(t))) {
            io::put_char(49);
        } else {
            io::put_char(48);
        }
        let all: Vec[Match] = regex::find_all(addr(re), addr(t));
        let i: usize = cast(usize, 0);
        while (i < all.len) {
            let m: Match = vec::get(addr(all), i);
            io::put_char(32);
            num(m.start);
            io::put_char(44);
            num(m.end);
            i = (i + cast(usize, 1));
        }
        if let f = unwrap_checked(regex::find(addr(re), addr(t))) {
            if (all.len == cast(usize, 0)) {
                io::println(cstr(" !find"));
            } else {
                let m0: Match = vec::get(addr(all), cast(usize, 0));
                if ((m0.start != f.start) || (m0.end != f.end)) {
                    io::put_char(32);
                    io::put_char(33);
                }
            }
        } else {
            if (all.len != cast(usize, 0)) {
                io::put_char(32);
                io::put_char(33);
            }
        }
        let e: RegexError = regex::check(addr(p));
        if (e.code != 0) {
            io::put_char(32);
            io::put_char(33);
        }
        io::put_char(10);
        vec::release(addrm(all));
        regex::release(addrm(re));
    } else {
        let e: RegexError = regex::check(addr(p));
        io::put_char(69);
        io::put_char(32);
        io::print_int(e.code);
        io::put_char(32);
        num(e.pos);
        io::put_char(10);
    }
}
"#;

#[test]
fn regex_matches_python_re_on_the_committed_table() {
    let data = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/regex_cases.txt"),
    )
    .unwrap();
    let cases: Vec<(&str, &str, &str, &str)> = data
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let mut f = l.splitn(4, '\t');
            (
                f.next().unwrap(),
                f.next().unwrap(),
                f.next().unwrap(),
                f.next().unwrap_or(""),
            )
        })
        .collect();
    assert!(cases.len() > 2000, "only {} cases", cases.len());
    assert!(cases.iter().filter(|c| c.2.starts_with('E')).count() > 30);
    // A few programs rather than one, to keep each C file small.
    for (chunk_no, chunk) in cases.chunks(700).enumerate() {
        // Power of 10 rule 4 keeps functions to a page: 40 cases each.
        let mut parts = String::new();
        let mut calls = String::new();
        for (part_no, part) in chunk.chunks(40).enumerate() {
            parts.push_str(&format!("fn part_{part_no}() -> void {{\n"));
            for (p, t, _, _) in part {
                parts.push_str(&format!("    run_case(cstr(\"{p}\"), cstr(\"{t}\"));\n"));
            }
            parts.push_str("}\n\n");
            calls.push_str(&format!("    part_{part_no}();\n"));
        }
        let src = format!("{REGEX_RUNNER}\n{parts}fn main() -> i32 {{\n{calls}    return 0;\n}}\n");
        let label = format!("regex_table_{chunk_no}");
        let out = stdout_of(&label, &src);
        let got: Vec<&str> = out.lines().collect();
        assert_eq!(got.len(), chunk.len(), "{label}: line count");
        let mut failures = Vec::new();
        for (g, (_, _, want, repr)) in got.iter().zip(chunk) {
            if g != want {
                failures.push(format!("{repr}: got `{g}`, want `{want}`"));
            }
        }
        assert!(
            failures.is_empty(),
            "{} mismatches:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}

#[test]
fn regex_error_messages() {
    let src = r#"
use regex::RegexError;

fn main() -> i32 {
    let c: i32 = 0;
    while (c <= 10) {
        let e: RegexError = RegexError { code: c, pos: cast(usize, 0) };
        io::println(regex::error_message(e));
        c = (c + 1);
    }
    let p: Str = str::from_cstr(cstr("ab(c"));
    let e2: RegexError = regex::check(addr(p));
    io::println(regex::error_message(e2));
    return 0;
}
"#;
    assert_lines(
        "regex_errors",
        &stdout_of("regex_errors", src),
        &[
            "no error",
            "unbalanced ')'",
            "missing ')'",
            "nothing to repeat",
            "multiple repeat",
            "unterminated character class",
            "bad character range",
            "unsupported escape",
            "'{' and '}' are not supported",
            "groups nested too deeply",
            "pattern too long",
            "missing ')'",
        ],
    );
}

#[test]
fn regex_find_at_and_usage_example() {
    // The example from the docs, plus `find_at` (which still treats `^`
    // as position 0 of the text, like Python's `pattern.search(text,
    // pos)`).
    let src = r#"
use regex::Regex;
use regex::Match;

fn main() -> i32 {
    let pat: Str = str::from_cstr(cstr("[a-z]+"));
    let text: Str = str::from_cstr(cstr("the quick brown fox"));
    if let re = unwrap_checked(regex::compile(addr(pat))) {
        if let m = unwrap_checked(regex::find(addr(re), addr(text))) {
            io::print_int(cast(i32, m.start));
            io::put_char(32);
            io::print_int(cast(i32, m.end));
            io::put_char(10);
        }
        if let m = unwrap_checked(regex::find_at(addr(re), addr(text), cast(usize, 5))) {
            io::print_int(cast(i32, m.start));
            io::put_char(32);
            io::print_int(cast(i32, m.end));
            io::put_char(10);
        }
        let words: Vec[Match] = regex::find_all(addr(re), addr(text));
        io::print_int(cast(i32, words.len));
        io::put_char(10);
        vec::release(addrm(words));
        regex::release(addrm(re));
    }
    let anchored: Str = str::from_cstr(cstr("^b"));
    let ab: Str = str::from_cstr(cstr("ab"));
    if let re = unwrap_checked(regex::compile(addr(anchored))) {
        if let m = unwrap_checked(regex::find_at(addr(re), addr(ab), cast(usize, 1))) {
            io::print_int(cast(i32, m.start));
        } else {
            io::println(cstr("none"));
        }
        regex::release(addrm(re));
    }
    return 0;
}
"#;
    assert_lines(
        "regex_usage",
        &stdout_of("regex_usage", src),
        &["0 3", "5 9", "4", "none"],
    );
}

/// Pathological patterns for backtracking engines, run on `n` copies
/// of `a` followed by nothing that lets them match. A backtracking
/// engine takes time exponential in `n`; the Pike VM takes O(n * m).
const PATHOLOGICAL: &str = r#"
fn main() -> i32 {
    let n: i32 = cli::flag_int(cstr("n"), 1000);
    let t: Str = str::with_cap(cast(usize, n));
    let i: i32 = 0;
    while (i < n) {
        str::push_byte(addrm(t), cast(u8, 97));
        i = (i + 1);
    }
    let pats: Vec[Str] = vec::new(str::make());
    vec::push(addrm(pats), str::from_cstr(cstr("(a*)*b")));
    vec::push(addrm(pats), str::from_cstr(cstr("(a+)+b")));
    vec::push(addrm(pats), str::from_cstr(cstr("(a|a)*b")));
    vec::push(addrm(pats), str::from_cstr(cstr("(a|aa)*b")));
    let k: usize = cast(usize, 0);
    while (k < cast(usize, 4)) {
        let p: Str = vec::get(addr(pats), k);
        if let re = unwrap_checked(regex::compile(addr(p))) {
            if (regex::is_match(addr(re), addr(t))) {
                io::put_char(49);
            } else {
                io::put_char(48);
            }
            if let m = unwrap_checked(regex::find(addr(re), addr(t))) {
                io::print_int(cast(i32, m.end));
            } else {
                io::put_char(45);
            }
            regex::release(addrm(re));
        } else {
            io::put_char(69);
        }
        k = (k + cast(usize, 1));
    }
    io::put_char(10);
    return 0;
}
"#;

#[test]
fn regex_pathological_patterns_run_in_linear_time() {
    // `(a*)*b` and friends against 100 000 `a`s with no `b`: catastrophic
    // for a backtracking engine (Python's `re` does not finish `(a*)*b`
    // on 30 `a`s in reasonable time), and linear here. The binary is
    // built at -O2, as a user's program would be; the bound is loose so
    // a slow CI machine passes, and the 10x-longer input must not take
    // much more than 10x as long.
    let bins = build("pathological", PATHOLOGICAL, &["-O2"]);
    for bin in bins.iter() {
        let mut times = Vec::new();
        for n in [10_000, 100_000] {
            let started = Instant::now();
            let out = run(bin, &[&format!("--n={n}")]);
            let took = started.elapsed();
            assert!(out.status.success());
            assert_eq!(String::from_utf8_lossy(&out.stdout), "0-0-0-0-\n");
            assert!(
                took < Duration::from_secs(20),
                "n = {n} took {took:?} with {}",
                bin.display()
            );
            times.push(took);
        }
        // Linear, not quadratic: 10x the input costs well under 100x
        // the time (with slack for process start-up noise).
        assert!(
            times[1] < times[0] * 40 + Duration::from_millis(500),
            "{times:?}"
        );
    }
}
