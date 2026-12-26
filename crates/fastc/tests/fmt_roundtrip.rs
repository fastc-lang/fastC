//! `fastc fmt` must never change what a program means.
//!
//! For every FastC source in the repository (examples, benchmarks, demo
//! sources and the built-in prelude) this checks:
//!
//! 1. `parse(fmt(src)) == parse(src)`, comparing the ASTs with every span
//!    erased. This covers contracts, annotations, generics, module
//!    headers, doc comments and `test { }` blocks, because all of them
//!    live in the AST.
//! 2. Comments, which are not in the AST, survive: the multiset of
//!    comment texts is unchanged.
//! 3. The code tokens are unchanged (modulo trailing commas). This
//!    catches syntax the AST does not record, such as attribute order,
//!    `pub` on functions and `test { }` grouping.
//! 4. Formatting is idempotent: `fmt(fmt(src)) == fmt(src)`, and the
//!    output passes `check_formatted`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fastc::lexer::{Lexer, Token, doc_comment_text, inner_doc_text, is_doc_comment, is_inner_doc};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn collect_fc(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(
                name,
                "target" | "node_modules" | ".git" | "build" | "vendor"
            ) {
                continue;
            }
            collect_fc(&path, out);
        } else if path.extension().is_some_and(|e| e == "fc") {
            out.push(path);
        }
    }
}

/// Every `.fc` file in the repo that is meant to be valid source.
fn corpus() -> Vec<(String, String)> {
    let root = repo_root();
    let mut paths = Vec::new();
    for dir in [
        "examples",
        "benchmarks",
        "assets",
        "demo",
        "documentation",
        "selfhost",
    ] {
        collect_fc(&root.join(dir), &mut paths);
    }
    let mut out: Vec<(String, String)> = paths
        .into_iter()
        .map(|p| {
            let src = std::fs::read_to_string(&p).expect("read .fc");
            let name = p.strip_prefix(&root).unwrap_or(&p).display().to_string();
            (name, src)
        })
        .collect();
    out.push((
        "<prelude>".to_string(),
        fastc::prelude::PRELUDE_SRC.to_string(),
    ));
    out
}

/// Debug rendering of the AST with every `start..end` span erased.
fn ast_fingerprint(src: &str, name: &str) -> Result<String, String> {
    let file = fastc::parse(src, name).map_err(|e| format!("{e:?}"))?;
    Ok(strip_spans(&format!("{file:#?}")))
}

fn strip_spans(debug: &str) -> String {
    let bytes = debug.as_bytes();
    let mut out = String::with_capacity(debug.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if debug[j..].starts_with("..") {
                let mut k = j + 2;
                let digits_start = k;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > digits_start {
                    out.push_str("<span>");
                    i = k;
                    continue;
                }
            }
            out.push_str(&debug[i..j]);
            i = j;
            continue;
        }
        let ch = debug[i..].chars().next().expect("char");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Every comment in the source, normalized the way the formatter is
/// allowed to normalize it (doc-comment spacing, trailing whitespace).
fn comments(src: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for tok in Lexer::new(src) {
        let text = match tok.node {
            Token::LineComment(t) if is_doc_comment(&t) => format!("///{}", doc_comment_text(&t)),
            Token::LineComment(t) if is_inner_doc(&t) => format!("//!{}", inner_doc_text(&t)),
            Token::LineComment(t) => t.trim_end().to_string(),
            Token::BlockComment(t) => t,
            Token::Eof => break,
            _ => continue,
        };
        *out.entry(text.trim_end().to_string()).or_insert(0) += 1;
    }
    out
}

/// Code tokens (no comments), with trailing commas before a closing
/// delimiter dropped since the formatter normalizes those.
fn code_tokens(src: &str) -> Vec<Token> {
    let toks: Vec<Token> = Lexer::new(src)
        .map(|t| t.node)
        .filter(|t| !matches!(t, Token::LineComment(_) | Token::BlockComment(_)))
        .collect();
    let mut out = Vec::with_capacity(toks.len());
    for (i, t) in toks.iter().enumerate() {
        if matches!(t, Token::Comma)
            && matches!(
                toks.get(i + 1),
                Some(Token::RBrace | Token::RParen | Token::RBracket)
            )
        {
            continue;
        }
        out.push(t.clone());
    }
    out
}

/// Assert the round-trip properties for one source text.
fn assert_round_trip(name: &str, src: &str) -> Result<(), String> {
    let before = ast_fingerprint(src, name)?;
    let formatted = fastc::format(src, name).map_err(|e| format!("fmt failed: {e:?}"))?;
    let after = ast_fingerprint(&formatted, name).map_err(|e| {
        format!("formatted output does not parse: {e}\n--- output ---\n{formatted}")
    })?;
    if before != after {
        let diff_at = before
            .lines()
            .zip(after.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        let ctx = |s: &str| {
            s.lines()
                .skip(diff_at.saturating_sub(8))
                .take(16)
                .collect::<Vec<_>>()
                .join("\n")
        };
        return Err(format!(
            "AST changed by fmt (first difference at line {diff_at}):\n--- before ---\n{}\n--- after ---\n{}",
            ctx(&before),
            ctx(&after)
        ));
    }
    let (t_before, t_after) = (code_tokens(src), code_tokens(&formatted));
    if t_before != t_after {
        let at = t_before
            .iter()
            .zip(&t_after)
            .position(|(a, b)| a != b)
            .unwrap_or(t_before.len().min(t_after.len()));
        let window = |v: &[Token]| {
            v.iter()
                .skip(at.saturating_sub(6))
                .take(12)
                .map(|t| format!("{t:?}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        return Err(format!(
            "code tokens changed by fmt at token {at}:\n  before: {}\n  after:  {}",
            window(&t_before),
            window(&t_after)
        ));
    }
    let (c_before, c_after) = (comments(src), comments(&formatted));
    if c_before != c_after {
        let lost: Vec<_> = c_before
            .iter()
            .filter(|(k, n)| c_after.get(*k) != Some(n))
            .map(|(k, _)| k.clone())
            .collect();
        let gained: Vec<_> = c_after
            .iter()
            .filter(|(k, n)| c_before.get(*k) != Some(n))
            .map(|(k, _)| k.clone())
            .collect();
        return Err(format!(
            "comments changed by fmt\n  lost: {lost:?}\n  gained: {gained:?}"
        ));
    }
    let twice = fastc::format(&formatted, name).map_err(|e| format!("second fmt failed: {e:?}"))?;
    if twice != formatted {
        return Err(format!(
            "fmt is not idempotent\n--- fmt(src) ---\n{formatted}\n--- fmt(fmt(src)) ---\n{twice}"
        ));
    }
    if !fastc::check_formatted(&formatted, name).map_err(|e| format!("{e:?}"))? {
        return Err("check_formatted rejects fmt output".to_string());
    }
    Ok(())
}

#[test]
fn compact_conditions_keep_required_struct_and_operand_grouping() {
    let src = "fn f() { if (((a))) {} while (((x + y) > z)) {} if (((P { x: 1 }.x == 1))) {} }";
    let compact = fastc::fmt::format_compact(src, "groups.fc").unwrap();
    for expected in ["if a {", "while (x + y) > z {", "if (P { x: 1 }.x == 1) {"] {
        assert!(compact.contains(expected), "{compact}");
    }
    assert_eq!(
        fastc::fmt::format_compact(&compact, "groups.fc").unwrap(),
        compact
    );
    assert!(
        fastc::format(src, "groups.fc")
            .unwrap()
            .contains("if (((a)))")
    );
}

#[test]
fn compact_trial_is_a_fixpoint_across_the_source_corpus() {
    let mut checked = 0;
    let mut changed = 0;
    let mut before = 0;
    let mut after = 0;
    let mut failures = Vec::new();
    for (name, src) in corpus() {
        let lf = src.replace("\r\n", "\n");
        if fastc::parse(&lf, &name).is_err() {
            continue;
        }
        let ordinary = fastc::format(&lf, &name).unwrap();
        let compact = fastc::fmt::format_compact(&lf, &name).unwrap();
        checked += 1;
        changed += usize::from(ordinary != compact);
        before += code_tokens(&ordinary).len();
        after += code_tokens(&compact).len();
        if comments(&lf) != comments(&compact) {
            failures.push(format!("{name}: comments changed"));
        }
        if fastc::fmt::format_compact(&compact, &name).as_deref().ok() != Some(&compact) {
            failures.push(format!("{name}: second pass differs or fails"));
        }
        let windows = lf.replace('\n', "\r\n");
        let expected = compact.replace('\n', "\r\n");
        if fastc::fmt::format_compact(&windows, &name).as_deref().ok() != Some(&expected) {
            failures.push(format!("{name}: CRLF output differs"));
        }
    }
    eprintln!(
        "compact trial: {checked} parsed, {changed} changed, code tokens {before} -> {after}"
    );
    assert!(checked >= 200 && changed > 0);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn fmt_round_trips_every_repo_source() {
    let corpus = corpus();
    let mut checked = 0;
    let mut skipped = Vec::new();
    let mut failures = Vec::new();
    for (name, src) in &corpus {
        if fastc::parse(src, name).is_err() {
            // Deliberately broken or not-yet-supported sources are not
            // the formatter's concern.
            skipped.push(name.clone());
            continue;
        }
        checked += 1;
        if let Err(e) = assert_round_trip(name, src) {
            failures.push(format!("== {name} ==\n{e}"));
        }
    }
    assert!(
        checked >= 80,
        "expected the corpus to contain at least 80 parseable sources, found {checked} (skipped: {skipped:?})"
    );
    assert!(
        failures.is_empty(),
        "{} of {checked} sources failed the fmt round trip:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

/// The exact reproducer from the bug report: contracts and `@panics`
/// were deleted.
#[test]
fn fmt_keeps_contracts_on_reproducer() {
    let src = "@requires(x > 0)\n@ensures(result > 0)\n@panics(never)\nfn f(x: i32) -> i32 {\n    return x;\n}\n\nfn main() -> i32 { return 0; }\n";
    let out = fastc::format(src, "p.fc").expect("fmt");
    assert_eq!(
        out,
        "@requires(x > 0)\n@ensures(result > 0)\n@panics(never)\nfn f(x: i32) -> i32 {\n    return x;\n}\n\nfn main() -> i32 {\n    return 0;\n}\n"
    );
    assert_round_trip("p.fc", src).unwrap();
}

/// Every attribute the parser accepts, in a deliberately unusual order,
/// on free functions, functions in `mod` blocks, impl methods and test
/// blocks. Order must be preserved verbatim.
const ALL_ATTRS: &str = r#"// leading comment
//! file-level inner doc

/// A struct with generics.
@repr(C)
struct Pair[T] {
    a: T, // trailing field comment
    b: T,
}

/// Enum docs.
@repr(u8)
enum Color {
    Red,
    Green,
}

/// Const docs.
const LIMIT: i32 = 10;
const RATIO: f64 = 1.0;

/// Trait docs.
trait Shape {
    fn area(self: ref(Self)) -> i32;
}

/// Impl docs.
impl Shape for Pair {
    @requires(true)
    @pure
    fn area(self: ref(Self)) -> i32 {
        return 1;
    }
}

@ensures(result >= 0)
@noalloc
@requires(x >= 0)
@nodiverg
@mem(arena = scratch)
@purity(pure)
@complexity(O(n log n))
@panics(on = x > 100)
@requires(x < 1000)
fn f(x: i32) -> i32 {
    // inside
    return x; // trailing
}

@complexity(O(n^2))
@panics(always)
@purity(effect)
unsafe fn g[T: Shape + Copy](p: T) -> void {
    /* block
       comment */
    return;
}

@complexity(O(1))
@purity(io)
fn h() -> void {}

@complexity(O(log n))
fn i1() -> void {}

@complexity(O(2^n))
fn i2() -> void {}

@complexity(O(n))
fn i3() -> void {}

pub mod inner {
    //! @module = "inner"
    //! @owns = "inner"
    //! @arch = "core"
    //! @depends = ""
    //! @threading = "single"
    //! @invariants = "none"

    /// Inner docs.
    @requires(a > 0)
    @ensures(result == a)
    @panics(never)
    fn id(a: i32) -> i32 {
        return a;
    }
}

mod ext;

@test
fn standalone_test() -> void {}

test {
    // comment in test block
    @requires(true)
    fn t1() -> void {}

    fn t2() -> void {}
}

fn main() -> i32 {
    return 0;
}
"#;

#[test]
fn fmt_preserves_every_attribute_kind_verbatim() {
    let out = fastc::format(ALL_ATTRS, "all.fc").expect("fmt");
    assert_eq!(out, ALL_ATTRS, "canonical source must be a fixed point");
    assert_round_trip("all.fc", ALL_ATTRS).unwrap();
}

/// Comments and literal spellings in awkward places: inside expressions,
/// between attributes, in empty blocks, after `else`, at the end of `mod`
/// and `test` bodies, plus `pub` on every item kind, numeric literal
/// spellings, root-level `//!` lines and docs the parser discards.
const TRICKY: &str = r#"//! root header line
//!
/* file block comment */

/// docs on a use are not kept by the parser
use io::println; // trailing on use
pub use io::put_char;

const MASK: u32 = 0xFF; // hex
const BITS: u32 = 0b1010;
const BIG: i64 = 1_000_000;
const SMALL: f64 = 1e-7;

pub const LIMIT: i32 = 0o17;
pub struct P { x: i32, /* after x */ y: i32 }
enum E { A, // a
  B(i32, u8) }
pub opaque LibHandle;
extern "C" {
    // libc
    unsafe fn puts(s: raw(u8)) -> i32; // trailing proto
    opaque FILE;
}

impl P {
    unsafe @requires(true) @pure fn m(self: ref(Self)) -> i32 { return 0; }
    // between methods
    fn n(self: ref(Self)) -> i32 {
        // only a comment
    }
}

@requires(a > 0) // why
/* before ensures */ @ensures(result > 0)
pub unsafe fn f(a: i32) -> i32 {
    let x: i32 = foo(a, // first arg
        0x10);
    if (x > 0 /* positive */) {
        x = 1;
    } // end if
    else {
        // else
    }
    switch (x) {
        // before case
        case 0x1:
            return 1;
        default:
            // in default
            break;
    }
    let g: fn(i32) -> i32 = |v: i32| -> i32 {
        // in closure
        return v;
    };
    while (true) { } // spin

    // blank above
    return x;
}

mod m {
    //! @module = "m"
    // plain comment after header
    /// doc
    pub fn g() -> void {}
    const A: i32 = 1;

    const B: i32 = 2;
    // last in mod
}

test {
    fn t() -> void {}
    // end of test block
}
// eof comment
"#;

#[test]
fn comments_stay_with_their_declaration_block_or_closure() {
    let src = "@requires(x > 0)\n// inactive contract\nfn f(x: i32) {\n\
               if x > 1 { return; } // outer\n\
               let a = map(x, |n: i32| -> i32 { return n; // inner\n});\n}";
    let formatted = fastc::fmt::format(src, "ownership.fc").unwrap();
    assert!(
        formatted.contains("// inactive contract\nfn f"),
        "{formatted}"
    );
    assert!(formatted.contains("} // outer"), "{formatted}");
    assert!(formatted.contains("return n; // inner"), "{formatted}");
    assert_eq!(
        fastc::fmt::format(&formatted, "ownership.fc").unwrap(),
        formatted
    );
}

#[test]
fn fmt_round_trips_comments_and_layout_in_awkward_places() {
    assert_round_trip("tricky.fc", TRICKY).unwrap();
    let out = fastc::format(TRICKY, "tricky.fc").expect("fmt");
    for needle in [
        "//! root header line\n",
        "/// docs on a use are not kept by the parser\nuse io::println; // trailing on use\npub use io::put_char;\n",
        "const MASK: u32 = 0xFF; // hex\n",
        "const BITS: u32 = 0b1010;\n",
        "const BIG: i64 = 1_000_000;\n",
        "const SMALL: f64 = 1e-7;\n",
        "pub const LIMIT: i32 = 0o17;\n",
        "pub struct P {\n",
        "pub opaque LibHandle;\n",
        "    unsafe @requires(true)\n    @pure\n    fn m(",
        "@requires(a > 0) // why\n/* before ensures */\n@ensures(result > 0)\npub unsafe fn f(",
        "foo(a, 0x10)",
        "        case 0x1:\n",
        "    //! @module = \"m\"\n",
        "test {\n    fn t() -> void {}\n    // end of test block\n}\n",
    ] {
        assert!(out.contains(needle), "missing {needle:?} in:\n{out}");
    }
}

/// `fastc fix` runs the formatter; it must not delete specs either.
#[test]
fn fix_keeps_contracts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("p.fc");
    let src = "@requires(x > 0)\n@ensures(result > 0)\n@panics(never)\nfn f(x: i32) -> i32 {\n  return x;\n}\n\nfn main() -> i32 { return f(1); }\n";
    std::fs::write(&path, src).expect("write");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("fix")
        .arg(&path)
        .output()
        .expect("spawn fastc fix");
    assert!(
        out.status.success(),
        "fastc fix failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let fixed = std::fs::read_to_string(&path).expect("read");
    assert_eq!(
        fixed,
        "@requires(x > 0)\n@ensures(result > 0)\n@panics(never)\nfn f(x: i32) -> i32 {\n    return x;\n}\n\nfn main() -> i32 {\n    return f(1);\n}\n"
    );
}

/// `fastc fmt` (in place) and `fastc fmt --check` go through the same
/// library formatter.
#[test]
fn fmt_cli_and_check_keep_contracts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("p.fc");
    let src = "@requires(x > 0)\n@ensures(result > 0)\n@panics(never)\nfn f(x: i32) -> i32 { return x; }\n";
    std::fs::write(&path, src).expect("write");
    let bin = env!("CARGO_BIN_EXE_fastc");

    let check = std::process::Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&path)
        .output()
        .expect("spawn");
    assert!(!check.status.success(), "unformatted file passed --check");

    let fmt = std::process::Command::new(bin)
        .arg("fmt")
        .arg(&path)
        .output()
        .expect("spawn");
    assert!(fmt.status.success());
    let formatted = std::fs::read_to_string(&path).expect("read");
    assert!(formatted.starts_with("@requires(x > 0)\n@ensures(result > 0)\n@panics(never)\nfn f"));

    let check = std::process::Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&path)
        .output()
        .expect("spawn");
    assert!(check.status.success(), "formatted file failed --check");
}

/// Issue #122: on Windows, git checks files out with CRLF, and `fmt
/// --check` reported every file as unformatted. CRLF and LF format the
/// same, and the file keeps its line-ending style.
#[test]
fn crlf_sources_format_like_lf_and_keep_crlf() {
    let mut checked = 0;
    for (name, src) in corpus() {
        if fastc::parse(&src, &name).is_err() {
            continue;
        }
        // A Windows checkout can already contain CRLF. Construct both
        // inputs from LF to avoid expecting doubled carriage returns.
        let src = src.replace("\r\n", "\n");
        let lf = fastc::format(&src, &name).expect("fmt");
        let crlf_src = src.replace('\n', "\r\n");
        let crlf = fastc::format(&crlf_src, &name).expect("fmt crlf");
        assert_eq!(
            crlf,
            lf.replace('\n', "\r\n"),
            "{name}: CRLF formats differently"
        );
        assert!(
            fastc::check_formatted(&crlf, &name).expect("check"),
            "{name}: formatted CRLF source fails the check"
        );
        assert_eq!(
            fastc::check_formatted(&crlf_src, &name).expect("check"),
            fastc::check_formatted(&src, &name).expect("check"),
            "{name}: the check disagrees between CRLF and LF"
        );
        checked += 1;
    }
    assert!(checked >= 80, "only {checked} sources checked");

    // Mixed endings follow the first line's.
    let mixed = "fn main() -> i32 {\r\n    return 0;\n}\n";
    assert_eq!(
        fastc::format(mixed, "m.fc").unwrap(),
        "fn main() -> i32 {\r\n    return 0;\r\n}\r\n"
    );
    assert!(!fastc::check_formatted(mixed, "m.fc").unwrap());
}

#[test]
fn fmt_cli_accepts_and_keeps_crlf() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("w.fc");
    let bin = env!("CARGO_BIN_EXE_fastc");
    let run = |args: &[&str]| {
        std::process::Command::new(bin)
            .args(args)
            .arg(&path)
            .output()
            .expect("spawn")
    };

    // A formatted file, checked out with CRLF.
    let formatted = "// comment\r\nfn main() -> i32 {\r\n    return 0;\r\n}\r\n";
    std::fs::write(&path, formatted).unwrap();
    let check = run(&["fmt", "--check"]);
    assert!(
        check.status.success(),
        "a formatted CRLF file failed --check: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    // Formatting an unformatted CRLF file writes CRLF.
    std::fs::write(&path, "// comment\r\nfn main()->i32{return 0;}\r\n").unwrap();
    assert!(!run(&["fmt", "--check"]).status.success());
    assert!(run(&["fmt"]).status.success());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), formatted);
    assert!(run(&["fmt", "--check"]).status.success());
}

/// #220: `} else if let ...` (each pattern, with and without the `else`
/// binding) is printed as written, and formatting is a fixed point.
#[test]
fn fmt_keeps_else_if_let_chains() {
    let src = "enum E {\n    Bad,\n}\n\nfn f(a: opt(i32), b: res(i32, E), c: i32) -> i32 {\n    if (c > 0) {\n        return 1;\n    } else if let some(x) = a {\n        return x;\n    }\n    if (c > 1) {\n        return 2;\n    } else if (c > 2) {\n        return 3;\n    } else if let ok(y) = b {\n        return y;\n    } else err(e) {\n        return 4;\n    }\n    if (c > 3) {\n        return 5;\n    } else if let z = unwrap_checked(a) {\n        return z;\n    } else {\n        return 6;\n    }\n}\n\nfn main() -> i32 {\n    return f(none(i32), ok(3), 0);\n}\n";
    let out = fastc::format(src, "eil.fc").expect("fmt");
    assert_eq!(out, src, "canonical source must be a fixed point");
    fastc::compile(&out, "eil.fc").expect("formatted source compiles");
}
