//! Self-hosting probe (#233): `examples/selfhost-probe/lexer.fc`, a fastC
//! lexer written in fastC with sum types and `match` (RFC 0011), must
//! tokenise source files exactly as the compiler's own Rust lexer does.
//!
//! Both sides print one line per token, `<kind> <start> <end>` (byte
//! offsets; the kind is the token's text for keywords, annotations and
//! punctuation, else `ident`, `int`, `float`, `string` or `comment`),
//! ending with `eof`. The corpus is the prelude, the probe itself, the
//! sum-type examples and a few other examples, plus a file written to
//! hit every token shape.
//!
//! Skipped (with a message) when no C compiler is installed.

mod common;

use fastc::lexer::{Lexer, Token};
use std::path::Path;
use std::process::{Command, Stdio};

/// The token dump of `source` from the Rust lexer.
fn rust_dump(source: &str) -> String {
    let mut out = String::new();
    for t in Lexer::new(source) {
        let kind = match &t.node {
            Token::Ident(_) => "ident".to_string(),
            Token::IntLit(_) | Token::HexLit(_) | Token::BinLit(_) | Token::OctLit(_) => {
                "int".to_string()
            }
            Token::FloatLit(_) => "float".to_string(),
            Token::StringLit(_) => "string".to_string(),
            Token::LineComment(_) | Token::BlockComment(_) => "comment".to_string(),
            Token::Eof => "eof".to_string(),
            other => other.to_string(),
        };
        out.push_str(&format!("{} {} {}\n", kind, t.span.start, t.span.end));
    }
    out
}

/// Every token shape the lexer knows, in one file.
const SHAPES: &str = r#"
// a line comment
/* a block comment, with * and / inside */ /** doc-ish */
/// a doc comment
fn f(x: i32, y: u64) -> res(i32, E) {
    let a: i64 = 0x1F_ff + 0b1010 + 0o17 + 1_000 + 42;
    let b: f64 = 1.5 + 2.0e10 + 3e-2 + 4E+3 + 1.5e;
    let s: slice(u8) = bytes("q\"uo\\te\n");
    @assert(((a >= 0) && (b != 1.0)) || !(a <= 2));
    match e { E_A(p, _) => { break; } _ => {} }
    a = (a << 2) >> 1; a = ((a & 3) | 4) ^ ~5; a = a % 2;
    v.len; m::n; f(...); 1..2; x=>y; @requires @pure @purity @ensures(result)
    unwrap_checked unwrap_or is_some none(T) own rawm fnx _ __ a1 0x 0b2
    untrusted(u8) untrusted_2 @validator @verify @overflow(wrap)
    capture dyn frozen view view_2 dynamic @packed @step @steps @realtime @private
}
"#;

#[test]
fn fastc_lexer_in_fastc_matches_the_rust_lexer() {
    let Some(cc) = common::compilers().into_iter().next() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let root = common::workspace_root();
    let dir = tempfile::tempdir().unwrap();
    let c_file = dir.path().join("lexer.c");
    let level = if fastc::discharge::SmtBackend::detect().is_available() {
        "V3"
    } else {
        "V2"
    };
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile", "--level", level])
        .arg(root.join("examples/selfhost-probe/lexer.fc"))
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "the probe does not compile:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let exe = common::exe_path(dir.path(), "lexer");
    let runtime = root.join("runtime");
    cc.must_build("lexer", &c_file, &[runtime.as_path()], &exe, &["-O2"]);

    let mut corpus: Vec<(String, String)> = vec![
        (
            "<prelude>".to_string(),
            fastc::prelude::PRELUDE_SRC.to_string(),
        ),
        ("<shapes>".to_string(), SHAPES.to_string()),
    ];
    for text in ["", "0", "0x", "1.", "1e+", "/", "/**/", "//", "@steps", "."] {
        corpus.push((format!("<eof {text:?}>"), text.to_string()));
    }
    for rel in [
        "examples/selfhost-probe/lexer.fc",
        "examples/expr_interpreter.fc",
        "examples/sum_types.fc",
        "examples/generic_enums.fc",
        "examples/hello.fc",
        "examples/vec_demo.fc",
        "examples/res_example.fc",
        "examples/advanced/bitflags.fc",
    ] {
        let text = std::fs::read_to_string(root.join(rel)).unwrap();
        corpus.push((rel.to_string(), text));
    }

    let mut problems = Vec::new();
    for (name, text) in &corpus {
        let ours = run_probe(&exe, text);
        let theirs = rust_dump(text);
        if ours != theirs {
            let line = ours
                .lines()
                .zip(theirs.lines())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| ours.lines().count().min(theirs.lines().count()));
            problems.push(format!(
                "{name}: token {line} differs: fastC `{}`, Rust `{}`",
                ours.lines().nth(line).unwrap_or("<end>"),
                theirs.lines().nth(line).unwrap_or("<end>")
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn run_probe(exe: &Path, input: &str) -> String {
    use std::io::Write;
    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "the probe failed: {:?}", out.status);
    String::from_utf8_lossy(&out.stdout).into_owned()
}
