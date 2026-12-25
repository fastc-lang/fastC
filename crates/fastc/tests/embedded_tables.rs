//! Embedded data tables (#319, RFC 0026).
//!
//! `const T: slice(E) = embed("name");` includes the file `fastc.toml`
//! declares as `[embed] name = "..."`, decoded at compile time into a C
//! array. These tests build projects with such tables and check: the
//! values (little-endian, signed, records) at run time with every C
//! compiler found, a large table built warning-free (MSVC included on
//! the Windows runners), proven indexing at V3 (the verifier knows the
//! length), the hash in `fastc.lock` and tamper detection, the size
//! limit and the path rules, the type rules, read-only constants, the
//! SBOM entry, `fastc fmt`, and that the C is the same on every run.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const MANIFEST: &str = "[package]\nname = \"tables\"\nversion = \"0.1.0\"\n";

fn project(embed: &str, files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("fastc.toml"),
        format!("{}\n[embed]\n{}\n", MANIFEST, embed),
    )
    .unwrap();
    for (rel, bytes) in files {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    dir
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("HOME", dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .expect("run fastc")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// `s` with diagnostics' line wrapping undone.
fn squash(s: &str) -> String {
    s.replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Compile `src/main.fc` of `dir` to C; panics with the output on failure.
fn compile_c(dir: &Path) -> PathBuf {
    let out = fastc(dir, &["compile", "src/main.fc", "-o", "main.c"]);
    assert!(out.status.success(), "{}", text(&out));
    dir.join("main.c")
}

/// Build `c_file` with every C compiler found, run it, and return each
/// compiler's exit status.
fn run_everywhere(dir: &Path, c_file: &Path) -> Vec<(String, Option<i32>)> {
    let runtime = common::workspace_root().join("runtime");
    common::compilers()
        .into_iter()
        .map(|cc| {
            let exe = common::exe_path(dir, &format!("main_{}", cc.name));
            cc.must_build("embedded table", c_file, &[&runtime], &exe, &[]);
            let status = Command::new(&exe).status().unwrap();
            (cc.name.clone(), status.code())
        })
        .collect()
}

fn le_u16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

const LOOKUP: &str = r#"
const WIDTHS: slice(u16) = embed("widths");

/// The width of code point class `i`, 0 past the table.
fn width(i: usize) -> u16 {
    if i < WIDTHS.len {
        return at(WIDTHS, i);
    }
    return 0;
}

fn main() -> i32 {
    // 300 + 2 + 0, and the length, 4.
    return cast(i32, width(1) + width(3) + width(9)) + cast(i32, WIDTHS.len);
}
"#;

/// A `u16` table: its values are decoded little-endian, its length is
/// `.len`, and it runs the same with every C compiler.
#[test]
fn a_table_is_decoded_and_indexed() {
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/main.fc", LOOKUP.as_bytes()),
        ],
    );
    let c_file = compile_c(dir.path());
    let c = std::fs::read_to_string(&c_file).unwrap();
    assert!(c.contains("static uint16_t fc_embed_0[4] = {"), "{}", c);
    assert!(c.contains("1, 300, 7, 2,"), "{}", c);
    for (cc, code) in run_everywhere(dir.path(), &c_file) {
        // (302 + 4) & 0xff on POSIX; the whole status elsewhere.
        assert!(
            code == Some(306) || code == Some(306 % 256),
            "{}: {:?}",
            cc,
            code
        );
    }
}

/// Records: a struct of integers per element, signed values sign-extended,
/// the extremes of every width.
#[test]
fn records_and_signed_values() {
    let mut data = Vec::new();
    for (a, b, c) in [
        (-1i8, 65_535u16, i64::MIN),
        (127, 7, i64::MAX),
        (-128, 0, -5),
    ] {
        data.extend(a.to_le_bytes());
        data.extend(b.to_le_bytes());
        data.extend(c.to_le_bytes());
    }
    let src = r#"
struct Rec {
    a: i8,
    b: u16,
    c: i64,
}

const RECS: slice(Rec) = embed("recs");

fn main() -> i32 {
    let r0: Rec = at(RECS, 0);
    let r1: Rec = at(RECS, 1);
    let r2: Rec = at(RECS, 2);
    if r0.a != -1 { return 1; }
    if r0.b != 65535 { return 2; }
    if r0.c >= -9223372036854775807 { return 3; }
    if r1.a != 127 { return 4; }
    if r1.c != 9223372036854775807 { return 5; }
    if r2.a != -128 { return 6; }
    if r2.c != -5 { return 7; }
    return cast(i32, RECS.len);
}
"#;
    let dir = project(
        "recs = \"data/recs.bin\"",
        &[("data/recs.bin", &data), ("src/main.fc", src.as_bytes())],
    );
    let c_file = compile_c(dir.path());
    for (cc, code) in run_everywhere(dir.path(), &c_file) {
        assert_eq!(code, Some(3), "{}", cc);
    }
}

/// A large table (1 MiB of bytes, 256 Ki `u32`) builds warning-free with
/// every C compiler found (`cl`, `clang-cl` and `gcc` on the Windows
/// runners) and reads back.
#[test]
fn a_large_table_builds_with_every_c_compiler() {
    let bytes: Vec<u8> = (0..1_048_576u32).map(|i| (i * 7 % 251) as u8).collect();
    let words: Vec<u8> = (0..262_144u32)
        .flat_map(|i| (i.wrapping_mul(2_654_435_761)).to_le_bytes())
        .collect();
    let src = r#"
const BYTES: slice(u8) = embed("bytes");
const WORDS: slice(u32) = embed("words");

fn main() -> i32 {
    let i: usize = 1048575;
    let j: usize = 262143;
    if (BYTES.len != 1048576) || (WORDS.len != 262144) {
        return 1;
    }
    if at(BYTES, i) != 32 {
        return 2;
    }
    if at(WORDS, j) != math::mul_wrap_u32(cast(u32, 262143), 2654435761) {
        return 3;
    }
    return 0;
}
"#;
    let dir = project(
        "bytes = \"data/bytes.bin\"\nwords = \"data/words.bin\"",
        &[
            ("data/bytes.bin", &bytes),
            ("data/words.bin", &words),
            ("src/main.fc", src.as_bytes()),
        ],
    );
    let c_file = compile_c(dir.path());
    for (cc, code) in run_everywhere(dir.path(), &c_file) {
        assert_eq!(code, Some(0), "{}", cc);
    }
}

/// The verifier knows the table's length: an index below it is a proven
/// access at V3, one that can reach it is not.
#[test]
fn indexing_is_proven_against_the_known_length() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
const WIDTHS: slice(u16) = embed("widths");

@requires(i < 4)
fn width(i: usize) -> u16 {
    return at(WIDTHS, i);
}

fn main() -> i32 {
    return cast(i32, width(3));
}
"#;
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/main.fc", src.as_bytes()),
        ],
    );
    let out = fastc(dir.path(), &["prove", "src/main.fc", "--level", "V3"]);
    assert!(out.status.success(), "{}", text(&out));
    // One element fewer: `width(3)` reads past the end.
    std::fs::write(dir.path().join("data/widths.bin"), le_u16(&[1, 300, 7])).unwrap();
    let out = fastc(dir.path(), &["prove", "src/main.fc", "--level", "V3"]);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("bounds"), "{}", text(&out));
}

/// A module file whose text is unchanged is proven from its record
/// (RFC 0015 phase 2), but a changed data file is not in its text: the
/// record must not hold for the new table.
#[test]
fn a_changed_table_is_not_proven_from_a_stale_record() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tbl = r#"
const WIDTHS: slice(u16) = embed("widths");

@requires(i < 4)
pub fn width(i: usize) -> u16 {
    return at(WIDTHS, i);
}
"#;
    let main = "mod tbl;\n\nfn main() -> i32 {\n    return cast(i32, tbl::width(3));\n}\n";
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/tbl.fc", tbl.as_bytes()),
            ("src/main.fc", main.as_bytes()),
        ],
    );
    let safety = |o: &Output| {
        let t = text(o);
        assert!(o.status.success(), "{}", t);
        t.lines()
            .find(|l| l.contains("safety checks"))
            .unwrap_or_else(|| panic!("no safety line: {}", t))
            .to_string()
    };
    for _ in 0..2 {
        let out = fastc(dir.path(), &["prove", "src/main.fc"]);
        assert!(
            safety(&out).contains("1 removed as proven"),
            "{}",
            text(&out)
        );
    }
    // One element fewer: the bounds check of `at(WIDTHS, i)` must stay.
    std::fs::write(dir.path().join("data/widths.bin"), le_u16(&[1, 300, 7])).unwrap();
    let out = fastc(dir.path(), &["prove", "src/main.fc"]);
    assert!(safety(&out).contains("1 kept"), "{}", text(&out));
}

/// The first build records the file's hash in fastc.lock; a later change
/// fails every build and check until `fastc lock --force` accepts it.
#[test]
fn the_hash_is_locked_and_a_change_is_detected() {
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/main.fc", LOOKUP.as_bytes()),
        ],
    );
    let root = dir.path();
    let out = fastc(root, &["build"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("Recorded embedded data `widths`"),
        "{}",
        text(&out)
    );
    let lock = std::fs::read_to_string(root.join("fastc.lock")).unwrap();
    let sha = fastc::embed::sha256_hex(&le_u16(&[1, 300, 7, 2]));
    assert!(lock.contains("[[embed]]"), "{}", lock);
    assert!(lock.contains("name = \"widths\""), "{}", lock);
    assert!(lock.contains("path = \"data/widths.bin\""), "{}", lock);
    assert!(lock.contains("size = 8"), "{}", lock);
    assert!(lock.contains(&format!("sha256 = \"{}\"", sha)), "{}", lock);

    // Tampered data: the same length, one value changed.
    std::fs::write(root.join("data/widths.bin"), le_u16(&[1, 999, 7, 2])).unwrap();
    for args in [&["build"][..], &["check", "src/main.fc"], &["lock"]] {
        let out = fastc(root, args);
        assert!(!out.status.success(), "{:?}: {}", args, text(&out));
        assert!(
            squash(&text(&out)).contains("embedded data `widths` (data/widths.bin) changed"),
            "{:?}: {}",
            args,
            text(&out)
        );
    }
    // The lock is unchanged until the change is accepted.
    assert_eq!(
        std::fs::read_to_string(root.join("fastc.lock")).unwrap(),
        lock
    );
    let out = fastc(root, &["lock", "--force"]);
    assert!(out.status.success(), "{}", text(&out));
    let relocked = std::fs::read_to_string(root.join("fastc.lock")).unwrap();
    assert!(relocked.contains(&fastc::embed::sha256_hex(&le_u16(&[1, 999, 7, 2]))));
    let out = fastc(root, &["build"]);
    assert!(out.status.success(), "{}", text(&out));
}

/// One rejected table: the `[embed]` entries, the program, the data
/// files and what the error must say.
type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a [u8])], &'a str);

/// A table indexed inside `match` arms (RFC 0011): an index a binder
/// supplies is proven only where the arm bounds it, the other arm keeps
/// its check and traps at run time, and an index inside a variant
/// constructor's payload is checked too.
#[test]
fn indexing_inside_match_arms() {
    let src = r#"
const WIDTHS: slice(u16) = embed("widths");
enum Q { Idx(usize), Clamp(usize), Nothing, }

fn pick(q: Q) -> u16 {
    match q {
        Q_Idx(i) => { return at(WIDTHS, i); }
        Q_Clamp(i) => { if i < WIDTHS.len { return at(WIDTHS, i); } return 0; }
        Q_Nothing => { return 0; }
    }
}

fn main() -> i32 {
    if pick(Q_Clamp(9)) != 0 { return 2; }
    if is(Q_Idx(cast(usize, at(WIDTHS, 0))), Q_Idx) {
        if pick(Q_Idx(9)) == 12345 { return 1; }
    }
    return 0;
}
"#;
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/main.fc", src.as_bytes()),
        ],
    );
    // `pick(Q_Idx(9))` reads past the end: every compiler's build traps.
    let c_file = compile_c(dir.path());
    for (cc, code) in run_everywhere(dir.path(), &c_file) {
        assert!(
            code != Some(0) && code != Some(1) && code != Some(2),
            "{}: the out-of-range read in a match arm did not trap ({:?})",
            cc,
            code
        );
    }
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping the proofs: z3 not on PATH");
        return;
    }
    let out = fastc(dir.path(), &["prove", "src/main.fc", "--level", "V3"]);
    let t = squash(&text(&out));
    assert!(!out.status.success(), "{}", t);
    // The `Q_Idx` arm's read is the one left; the guarded `Q_Clamp` one
    // and the constant index in the constructor's payload are proven.
    assert!(
        t.contains("fn `pick` bounds `at(WIDTHS, i)`") && !t.contains("fn `main` bounds"),
        "{}",
        t
    );
    let guarded = src.replace(
        "Q_Idx(i) => { return at(WIDTHS, i); }",
        "Q_Idx(i) => { if i < 4 { return at(WIDTHS, i); } return 0; }",
    );
    std::fs::write(dir.path().join("src/main.fc"), guarded).unwrap();
    let out = fastc(dir.path(), &["prove", "src/main.fc", "--level", "V3"]);
    assert!(out.status.success(), "{}", text(&out));
}

/// A `match` binder or a local named like a table shadows it: writing
/// through it is not a write into the table, and the table's known length
/// is not the binder's.
#[test]
fn a_binder_shadows_a_table() {
    let src = r#"
const WIDTHS: slice(u16) = embed("widths");
enum Q { S(slice(u16)), Nothing, }

fn f(q: Q) -> u16 {
    match q {
        Q_S(WIDTHS) => { at(WIDTHS, 0) = 5; return at(WIDTHS, 3); }
        Q_Nothing => { return 0; }
    }
}

fn main() -> i32 { return cast(i32, at(WIDTHS, 1)); }
"#;
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/main.fc", src.as_bytes()),
        ],
    );
    let out = fastc(dir.path(), &["check", "src/main.fc"]);
    assert!(out.status.success(), "{}", text(&out));
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping the proofs: z3 not on PATH");
        return;
    }
    // The binder's length is unknown, so its reads are not proven by the
    // table's length of 4.
    let out = fastc(dir.path(), &["prove", "src/main.fc", "--level", "V3"]);
    let t = squash(&text(&out));
    assert!(!out.status.success(), "{}", t);
    assert!(t.contains("fn `f` bounds `at(WIDTHS, 3)`"), "{}", t);
}

/// What can't be embedded, and how the compiler says so.
#[test]
fn bad_tables_are_rejected_with_a_reason() {
    let cases: &[Case] = &[
        (
            "widths = \"data/w.bin\"",
            "const W: slice(u32) = embed(\"widths\");\nfn main() -> i32 { return cast(i32, W.len); }",
            &[("data/w.bin", &[1, 2, 3, 4, 5, 6])],
            "is 6 bytes, not a whole number of `u32` elements (4 bytes each)",
        ),
        (
            "widths = \"data/w.bin\"",
            "const W: slice(usize) = embed(\"widths\");\nfn main() -> i32 { return 0; }",
            &[("data/w.bin", &[0; 8])],
            "`usize` has a different width on different targets",
        ),
        (
            "widths = \"data/w.bin\"",
            "const W: u32 = embed(\"widths\");\nfn main() -> i32 { return 0; }",
            &[("data/w.bin", &[0; 4])],
            "its type must be a slice",
        ),
        (
            "widths = \"data/w.bin\"",
            "const W: slice(u8) = embed(\"heights\");\nfn main() -> i32 { return 0; }",
            &[("data/w.bin", &[0; 4])],
            "no embedded data file `heights` in fastc.toml",
        ),
        (
            "widths = \"../outside.bin\"",
            "const W: slice(u8) = embed(\"widths\");\nfn main() -> i32 { return 0; }",
            &[],
            "must be a path inside the project",
        ),
        (
            "widths = { path = \"data/w.bin\", max_bytes = 4 }",
            "const W: slice(u8) = embed(\"widths\");\nfn main() -> i32 { return 0; }",
            &[("data/w.bin", &[0; 5])],
            "is 5 bytes, more than its limit of 4 bytes",
        ),
        (
            "widths = { path = \"data/w.bin\", max_bytes = 999999999999 }",
            "const W: slice(u8) = embed(\"widths\");\nfn main() -> i32 { return 0; }",
            &[("data/w.bin", &[0; 5])],
            "is above the limit of 268435456 bytes",
        ),
        (
            "widths = \"data/w.bin\"",
            "const W: slice(u8) = embed(\"widths\");\n\
             fn main() -> i32 { at(W, 0) = 1; return 0; }",
            &[("data/w.bin", &[0; 4])],
            "`W` is embedded data: it is read-only",
        ),
        (
            "widths = \"data/w.bin\"",
            "const W: slice(u8) = embed(\"widths\");\n\
             enum Q { I(usize), N, }\n\
             fn f(q: Q) -> i32 { match q { Q_I(i) => { at(W, i) = 1; return 0; } \
             Q_N => { return 0; } } }\n\
             fn main() -> i32 { return f(Q_I(0)); }",
            &[("data/w.bin", &[0; 4])],
            "`W` is embedded data: it is read-only",
        ),
        (
            "widths = \"data/w.bin\"",
            "const W: slice(u8) = embed(\"widths\");\n\
             enum Q { I(usize), N, }\n\
             fn f(q: Q) -> i32 { match q { Q_I(i) => { let p: mref(u8) = addrm(at(W, i)); \
             deref(p) = 1; return 0; } Q_N => { return 0; } } }\n\
             fn main() -> i32 { return f(Q_I(0)); }",
            &[("data/w.bin", &[0; 4])],
            "`W` is embedded data: it is read-only",
        ),
    ];
    for (embed, src, data, want) in cases {
        let mut files: Vec<(&str, &[u8])> = data.to_vec();
        files.push(("src/main.fc", src.as_bytes()));
        let dir = project(embed, &files);
        let out = fastc(dir.path(), &["check", "src/main.fc"]);
        assert!(!out.status.success(), "{}: accepted", want);
        assert!(
            squash(&text(&out)).contains(want),
            "want `{}`, got:\n{}",
            want,
            text(&out)
        );
    }
    // Outside a project there is no [embed] table.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("t.fc"),
        "const W: slice(u8) = embed(\"w\");\nfn main() -> i32 { return 0; }",
    )
    .unwrap();
    let out = fastc(dir.path(), &["check", "t.fc"]);
    assert!(!out.status.success());
    assert!(
        squash(&text(&out)).contains("`embed(\"w\")` needs a project"),
        "{}",
        text(&out)
    );
}

/// `fastc sbom` lists each embedded file with its hash, and the C is the
/// same on every run (no paths, no timestamps), and `fastc fmt` keeps
/// `embed(...)`.
#[test]
fn sbom_determinism_and_fmt() {
    let dir = project(
        "widths = \"data/widths.bin\"",
        &[
            ("data/widths.bin", &le_u16(&[1, 300, 7, 2])),
            ("src/main.fc", LOOKUP.as_bytes()),
        ],
    );
    let root = dir.path();
    let sha = fastc::embed::sha256_hex(&le_u16(&[1, 300, 7, 2]));
    let out = fastc(root, &["sbom"]);
    assert!(out.status.success(), "{}", text(&out));
    let bom: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let data = bom["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "data")
        .unwrap_or_else(|| panic!("no data component:\n{}", bom));
    assert_eq!(data["name"], "data/widths.bin");
    assert_eq!(data["hashes"][0]["content"], sha.as_str());
    let out = fastc(root, &["sbom", "--format", "spdx"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains(&sha));

    let first = std::fs::read_to_string(compile_c(root)).unwrap();
    let second = std::fs::read_to_string(compile_c(root)).unwrap();
    assert_eq!(first, second);
    assert!(!first.contains("widths.bin"), "the C names no path");

    let out = fastc(root, &["fmt", "src/main.fc", "-o", "-"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("const WIDTHS: slice(u16) = embed(\"widths\");")
    );
}
