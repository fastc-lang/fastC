//! The self-hosted front end (#233, RFC 0034): `selfhost/`, a lexer,
//! parser and pretty-printer for fastC written in fastC, must agree with
//! the compiler's own Rust lexer and parser.
//!
//! The fastC program is built with `fastc` and a C compiler, then run on
//! a corpus: every `.fc` file under `examples/`, the prelude, the
//! self-hosted sources themselves, `selfhost/tests/syntax.fc` (every
//! syntax form), the parse-error fixtures of `tests/errors/`, every
//! ```` ```fastc ```` block of the documentation, and the lexer and parser
//! edge cases below. For each input:
//!
//! 1. its token stream (`--tokens`) is byte-identical to
//!    `fastc::syntax_dump::dump_tokens`, comments included;
//! 2. its syntax tree with spans (the default output) is byte-identical
//!    to `fastc::syntax_dump::dump_ast`, or both say `error`;
//! 3. on rejection, `--diagnostic` reports the same first rule and byte span;
//! 4. when it parses, the source printed back (`--pretty`) parses (with
//!    the Rust parser) to the same tree, spans aside, and printing it
//!    again gives the same text.
//!
//! `.fcs` spec files are compared at the token and syntax-tree levels.
//! The test prints the share of the corpus
//! that matched and fails on any difference, naming the first one.
//!
//! When the Rust lexer or parser changes, port the change to `selfhost/`
//! (and the dump format to `selfhost/src/dump.fc`) in the same pull
//! request. Skipped (with a message) when no C compiler is installed.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fastc::syntax_dump::{dump_ast, dump_spec_ast, dump_tokens};

/// Build `selfhost/` into an executable in `dir`.
fn build_selfhost(cc: &common::Cc, root: &Path, dir: &Path, level: &str) -> PathBuf {
    let c_file = dir.join("selfhost.c");
    // Keep the default Power of 10 profile at both verification levels.
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile", "--level", level])
        .arg(root.join("selfhost/src/main.fc"))
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "selfhost/ does not compile:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The malformed-input fixture puts selfhost/src under dir. On Unix
    // there is no .exe suffix to distinguish the binary from that directory.
    let exe = common::exe_path(dir, "selfhost-test");
    let runtime = common::workspace_root().join("runtime");
    cc.must_build("selfhost", &c_file, &[runtime.as_path()], &exe, &["-O2"]);
    exe
}

fn run(exe: &Path, flag: Option<&str>, input: &str) -> String {
    run_flags(exe, flag.as_slice(), input)
}

fn run_flags(exe: &Path, flags: &[&str], input: &str) -> String {
    run_in(exe, flags, input, None)
}

fn run_in(exe: &Path, flags: &[&str], input: &str, cwd: Option<&Path>) -> String {
    use std::io::Write;
    let mut cmd = Command::new(exe);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.args(flags);
    let mut child = cmd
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
    assert!(
        out.status.success(),
        "the self-hosted front end failed ({:?}) on input starting {:?}",
        out.status,
        input.chars().take(80).collect::<String>()
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn diagnostic(error: &fastc::diag::CompileError) -> String {
    let errors = fastc::diag::json::flatten_compile_error(error, "<dump>");
    fastc::fixit::registry::clear();
    let first = &errors[0];
    let span = first.span.as_ref().expect("parser diagnostic without span");
    format!("{} {} {}\n", first.rule_id, span.start, span.end)
}

/// Where two dumps first differ: the line, and each side's text of it.
fn first_difference(ours: &str, theirs: &str) -> String {
    let line = ours
        .lines()
        .zip(theirs.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| ours.lines().count().min(theirs.lines().count()));
    format!(
        "line {}: fastC `{}`, Rust `{}`",
        line + 1,
        ours.lines().nth(line).unwrap_or("<end>"),
        theirs.lines().nth(line).unwrap_or("<end>")
    )
}

fn files_under(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_under(&path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext) {
            out.push(path);
        }
    }
}

/// The ```` ```fastc ```` blocks of the Markdown files under `dir`.
fn doc_blocks(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let mut mds = Vec::new();
    files_under(dir, "md", &mut mds);
    for md in mds {
        // A Windows checkout may have CRLF line endings.
        let text = std::fs::read_to_string(&md).unwrap().replace("\r\n", "\n");
        let rel = md.strip_prefix(root).unwrap_or(&md).display().to_string();
        let mut rest = text.as_str();
        let mut n = 0;
        while let Some(start) = rest.find("```fastc\n") {
            let body = &rest[start + "```fastc\n".len()..];
            let Some(end) = body.find("```") else {
                break;
            };
            n += 1;
            out.push((format!("{rel} (block {n})"), body[..end].to_string()));
            rest = &body[end..];
        }
    }
}

/// Edge cases the corpus doesn't hold: unterminated literals and
/// comments, stray bytes, every literal shape, and programs each parser
/// must reject (or accept) the same way.
const EDGE_CASES: &[&str] = &[
    "// λ\r\nfn f() { let mut x = 1; }",
    "fn f() { @requires((x + 1) > 0); }",
    "fn f() { @requires((true)",
    "fn f() { match(x); let mut y = 0; }",
    "fn f() { let x = 'ab'; let y = \"\\q\"; }",
    "fn broken( { } fn reserved(view: u8) {}",
    "capture dyn frozen view",
    "@private @packed @align @bits @depends @globals @declassify @always @eventually @realtime @draft @step @steps",
    "type CapAlloc = u32;",
    "enum CapLocalIpc { Open, Closed }",
    "trait CapSignalWatch {}",
    "fn id[Handle](x: Handle) -> Handle { return x; }",
    "fn Handle(CapThread: i32) -> i32 { return CapThread; }",
    "a \"x\\\ny\" b",
    "a 'xy b\n c",
    "a /* b \n c",
    "a $ \u{e9} b \u{b}",
    "a '\\\n'",
    "'' 'ab' '\\q' '\\u{D800}' '\\u{110000}' '\\u{}' '\\u41' 'a",
    "\"\\xff\" \"a\\qb\" \"ok\\n\\r\\t\\0\\\\\\\"\"",
    "0x 0b2 0o8 1.5e 1e5 1E+3 2.0e-1 1..2 0x1F_ff 1_000.000_5 18446744073709551616",
    "@requires @requiresx @pure @purity @ @foo a@b",
    "... .. . -> => :: <<= >>= << >> <= >= == != && || += -= *= /= %= &= |= ^=",
    "fnx _ __ a1 untrusted_2 f32ieee i8 true false",
    "//// four\n/// three\n//! inner\n// two",
    "/**/ /*/ x */ /* * / */",
    "",
    "   \n\t",
    "fn f() { int x = 1; }",
    "fn f() { let mut x = 1; }",
    "fn f() { @requires(x) }",
    "fn f() { if p == P { x: 1 } { } }",
    "fn f() { if (p == P { x: 1 }) { } }",
    "fn f() { match x { } }",
    "fn f() { x += g(); }",
    "fn f() { x += ; }",
    "fn f() { a + b * c; }",
    "fn f() { a - b - c; }",
    "fn f() { a && b && c || d; }",
    "@requires(a + b + c) fn f() {}",
    "@requires((a + b) + c) fn f() {}",
    "@requires(x > 0 ==> y > 0 ==> z == 1) fn f() {}",
    "@requires(x in 0..=3 ==> y in {0, 1, 2, 3}) fn f() {}",
    "pred space(x: u8) = x in {0x09, 10, 32};",
    "@requires(x in {0}) fn f() {}",
    "@requires(x in {}) fn f() {}",
    "@requires(x in 0..3) fn f() {}",
    "fn f() { return x in {1}; }",
    "pred guarded(a: bool, b: bool) = a && b && a ==> (b ==> a);",
    "fn f() { @assert((a ==> b) ==> c); }",
    "fn f() { return a ==> b; }",
    "@requires(a == > b) fn f() {}",
    "fn f(...) {}",
    "fn f(a: i32, ...) {}",
    "extern \"C\" { fn f(a: i32, ..., b: i32); }",
    "struct S { /// d\n }",
    "/// outer\nstruct S { /// inner\nx: i32, }\n/// choice\nenum E { /// variant\nA, }",
    "/// trait\ntrait T { /// method\nfn f(); }\n/// impl\nimpl T for S { /// body\nfn f() {} }",
    "extern \"C\" { /// handle\nopaque Handle;\n/// call\nfn close(h: ref(Handle)) -> i32; }",
    "/// number\ntype N = i32;\n/// constant\nconst K: i32 = 1;\n/// check\npred positive(x: N) = x > 0;",
    "test { /// first\nfn a() {} /// second\nfn b() {} }",
    "test { struct NotATest { n: i32, } }",
    "enum E { A, /// d\n }",
    "fn f() { switch x { case 1: } }",
    "fn f() { switch x { case 1: {} case 2: return; } }",
    "pred f[T](x: T) = true;",
    "@pure pred f(x: i32) = true;",
    "pred f(x: i32) -> bool { return true; }",
    "pred fn(x: i32) = true;",
    "fn f() -> opt(void) {}",
    "fn f() -> own(i32) {}",
    "fn f() -> res(void, i32) {}",
    "type T = untrusted(void);",
    "type T = [u8; 4];",
    "fn f() { if let _ = x {} }",
    "fn f() { if let E_V(a) = x {} else if y {} }",
    "fn f() { match x { some(a) => {} } }",
    "fn f() { match x { none => {}, some(a) => {}, } }",
    "fn f() { match x { err(e) => { match y { none => {} _ => {} } }, ok(a) => {} } }",
    "fn f() { match x { ok(a) => {} _ => {} err(e) => {} } }",
    "fn f() { match x { some(a) => {} E_V(b) => {} } }",
    "fn f() { match x { some(a) => {} none => {} _ => {} } }",
    "fn f() { match x { _ => {} some(a) => {} } }",
    "fn f() { match x { some(a) => {} ok(b) => {} } }",
    "fn f() { match x { some(a) => {} some(b) => {} } }",
    "fn f() { match x { E_V(a) => {} some(b) => {} } }",
    "fn f() { match x { E_V() => {} } }",
    "fn f() { match x { E_V(a(b)) => {} } }",
    "fn f() { match x { none(a) => {} } }",
    "fn f() { match x { some => {} } }",
    "fn f() { match x { E_V => 1, } }",
    "fn f() { at(s, ..2); }",
    "fn f() { at(s, 1..); }",
    "fn f() { let a = []; }",
    "test \"t\" (x in 3..1) {}",
    "test \"t\" (x in 0..2, x in 0..2) {}",
    "fn f(x: i32) {} test \"a\" (x in 0..2) {} test \"b\" (x in 0..2) {}",
    "test \"t\" (x in 0..70000) {}",
    "test \"limit\" (x in -128..128, y in 0..256) {}",
    "test \"over\" (x in -128..128, y in 0..257) {}",
    "test \"wide\" (x in -2147483648..2147483647) {}",
    "test \"min\" (x in -2147483648..-2147483647) {}",
    "use a::b::c::d; use aa::bb::{cc,dd}; use e::f::*;",
    "test { struct S {} }",
    "@stack(<= 1) struct S {}",
    "@stack(<= 1) @stack(<= 2) fn f() {}",
    "fn f() { become; }",
    "mod m { //! @bogus = \"x\"\n }",
    "mod m { //! @module = \"x\" extra\n }",
    "mod m { //! @module = x\n }",
    "mod m { //! @module \"x\"\n }",
    "mod m { //! @module = \"unterminated\n }",
    "mod m { //! @owns = \" , a, b , ,c, \"\n//! @depends = \"\"\n }",
    "mod m { //! @module = \"m\"\n//! @invariants = \"one\"\n//! @invariants = \"two\"\n }",
    "@verify(v3) fn f() -> u64 { return 0xFF_FF; }",
    "@verify(V03) fn f() {}",
    "fn f() { let a = 0b101; let b = 0o77; let c = 18446744073709551616; }",
    "fn f() { let a = 18446744073709551615; let b = 0x1_0000_0000_0000_0000; }",
    "const BIG: u64 = 170141183460469231731687303715884105727;",
    "fn f() { let a = 0x7fff_ffff_ffff_ffff_ffff_ffff_ffff_ffff; }",
    "fn f() { let a = 0o2000000000000000000000; let b = 0b10000000000000000000000000000000000000000000000000000000000000000; }",
    "170141183460469231731687303715884105728 0x80000000000000000000000000000000",
    "@stack(<= 18446744073709551615) fn f() {}",
    "@stack(<= 18446744073709551616) fn f() {}",
    "fn f() { let x = 'ab'; }",
    "fn f() { let s = \"\\q\"; }",
    "fn f() { cstr(1); }",
    "fn f() { \"bare\"; }",
    "fn f() { unwrap(x); }",
    "fn f() { let x = 1 }",
    "fn f() { if let ok(v) = r {} else ok(w) {} }",
    "fn f() { if let some(v) = r {} else err(w) {} }",
    "fn f() { ghost let g = 1; }",
    "fn f() { @invariant(true) if x {} }",
    "fn f() { @decreases(a) @decreases(b) while x {} }",
    "fn f() { @decreases() while x {} }",
    "@alloc(lots) fn f() {}",
    "@overflow(wrap) pub fn f(x: u32) -> u32 { return x + 1; }",
    "impl T { @overflow(wrap) @overflow(wrap) fn f() {} }",
    "@overflow(checked) fn f() {}",
    "@overflow fn f() {}",
    "@verify(V4) fn f() {}",
    "@implements(one) fn f() {}",
    "@mem(pool = x) fn f() {}",
    "@panics(sometimes) fn f() {}",
    "@purity(clean) fn f() {}",
    "@complexity(O(n^1)) fn f() {}",
    "@complexity(O(log)) fn f() {}",
    "@complexity(Q(n)) fn f() {}",
    "@purity(pure) @purity(io) fn f() {}",
    "@verify(V1) pub @verify(V2) fn f() {}",
    "impl T { struct S {} }",
    "trait T { fn f() {} }",
    "unsafe struct S {}",
    "int main() {}",
    "def f(): pass",
    "fn f() { null(x); null(raw(u8)); forall(i in 0..n, true); exists(x); }",
    "fn f() { match(x); match = 1; match.y = 2; match::z(); }",
    "fn f() { let x = |a: i32| a; }",
    "fn f() { let x = |a| -> i32 { return a; }; }",
    "fn f() { for (let i = 0; i < 3; f()) {} }",
    "fn f() { for (x += 1; ; ) {} }",
    "fn f(a: i32,) -> Pair[i32, u8,] { return Pair { a: 1, }; }",
];

#[test]
fn malformed_arena_handles_discard_partial_output() {
    let Some(cc) = common::compilers().into_iter().next() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("selfhost/src");
    std::fs::create_dir_all(&src).unwrap();
    for file in std::fs::read_dir(common::workspace_root().join("selfhost/src")).unwrap() {
        let file = file.unwrap();
        if file.path().extension().is_some_and(|ext| ext == "fc") {
            std::fs::copy(file.path(), src.join(file.file_name())).unwrap();
        }
    }
    let main = src.join("main.fc");
    let original = std::fs::read_to_string(&main).unwrap();
    let parse = "parser::parse_file(addrm(p));";
    assert_eq!(original.matches(parse).count(), 1);
    let broken = original.replace(
        parse,
        r#"parser::parse_file(addrm(p));
        if p.ast.root.len == 1 {
            p.ast.root.off = ~cast(usize, 0);
        } else if p.ast.root.len == 2 {
            vec::set(addrm(p.ast.lists), p.ast.root.off + 1, ~cast(usize, 0));
        }"#,
    );
    std::fs::write(main, broken).unwrap();
    // The deliberate corrupting write has no proof; exercise its runtime checks.
    let exe = build_selfhost(&cc, dir.path(), dir.path(), "V2");
    for flag in [None, Some("--pretty")] {
        assert_eq!(run(&exe, flag, "fn a() {}"), "error\n");
        assert_eq!(run(&exe, flag, "fn a() {} fn b() {}"), "error\n");
        assert_ne!(run(&exe, flag, "fn a() {} fn b() {} fn c() {}"), "error\n");
    }
}

fn local_files(exe: &Path, project: &Path, source: &str) {
    let src = project.join("src");
    let mut ast = fastc::parse(source, "main.fc").unwrap();
    let mut loader = fastc::deps::ModuleLoader::new(project);
    let failed = loader.expand_modules(&mut ast, &src).is_err();
    let expected = if failed {
        "error\n".to_string()
    } else {
        loader
            .files()
            .iter()
            .map(|file| {
                let path = Path::new(&file.path).strip_prefix(&src).unwrap();
                format!("{}\n", path.to_string_lossy().replace('\\', "/"))
            })
            .collect()
    };
    assert_eq!(
        run_in(exe, &["--load"], source, Some(&src)),
        expected,
        "{source}"
    );
    let ranges = if failed {
        "error\n".to_owned()
    } else {
        loader
            .files()
            .iter()
            .map(|f| {
                let path = Path::new(&f.path).strip_prefix(&src).unwrap();
                format!(
                    "{}:{} {}\n",
                    f.base,
                    f.base + f.text.len(),
                    path.to_string_lossy().replace('\\', "/")
                )
            })
            .collect()
    };
    assert_eq!(
        run_in(exe, &["--load", "--spans"], source, Some(&src)),
        ranges
    );
    for spans in [false, true] {
        let flags: &[&str] = if spans {
            &["--expand"]
        } else {
            &["--expand", "--no-spans"]
        };
        let tree = if failed {
            "error\n".to_string()
        } else {
            fastc::syntax_dump::dump_file(&ast, spans)
        };
        let actual = run_in(exe, flags, source, Some(&src));
        if actual != tree {
            let at = actual
                .bytes()
                .zip(tree.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let context = |s: &str| {
                String::from_utf8_lossy(&s.as_bytes()[at.saturating_sub(50)..s.len().min(at + 90)])
                    .into_owned()
            };
            panic!(
                "module tree differs at {at} ({flags:?}): Rust {:?}, selfhost {:?}",
                context(&tree),
                context(&actual)
            );
        }
    }
}

fn module_loading(exe: &Path, root: &Path) {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("nested")).unwrap();
    std::fs::create_dir_all(src.join("a")).unwrap();
    for (path, text) in [
        ("nested/mod.fc", "mod child; mod common;"),
        ("nested/child.fc", "fn nested() {}"),
        ("child.fc", "invalid"),
        ("common.fc", "pub fn common() {}"),
        ("a.fc", "mod common;"),
        ("a/mod.fc", "invalid"),
        ("cycle.fc", "mod other;"),
        ("other.fc", "mod cycle;"),
        ("broken.fc", "mod broken {"),
        ("blank.fc", ""),
        ("unicode.fc", "// café 🦀\r\nfn hello() {}\r\n"),
    ] {
        std::fs::write(src.join(path), text).unwrap();
    }
    std::fs::write(src.join("invalid.fc"), [0xff]).unwrap();
    for source in [
        "fn main() {}",
        "pub mod a;",
        "mod nested;",
        "mod unicode; mod blank; mod common;",
        "mod inline_mod { mod a; }",
        "fn before() {} pub mod outer { mod blank; pub mod nested; fn inner() {} } fn after() {}",
        "mod a; mod missing;",
        "mod cycle;",
        "mod common; mod common;",
        "mod nested; mod a;",
        "mod broken;",
        "mod invalid;",
    ] {
        local_files(exe, tmp.path(), source);
    }
    // 3276 + 1 + floor(3276 / 4) exactly fills a 4096-byte slot.
    // Grow and undo it, checking offsets of the following declaration.
    for size in [3276, 3277, 3276] {
        std::fs::write(src.join("padded.fc"), " ".repeat(size)).unwrap();
        local_files(exe, tmp.path(), "mod padded; mod common;");
    }
    // The probe has an explicit depth budget. A failure after loading
    // the first 64 files must discard the whole list.
    for i in 0..64 {
        std::fs::write(
            src.join(format!("unit{i}.fc")),
            format!("mod unit{};", i + 1),
        )
        .unwrap();
    }
    std::fs::write(src.join("unit64.fc"), "").unwrap();
    let paths: String = (1..=64).map(|i| format!("unit{i}.fc\n")).collect();
    assert_eq!(run_in(exe, &["--load"], "mod unit1;", Some(&src)), paths);
    for input in ["mod unit0;", "mod common; /*"] {
        assert_eq!(run_in(exe, &["--load"], input, Some(&src)), "error\n");
        assert_eq!(run_in(exe, &["--expand"], input, Some(&src)), "error\n");
    }
    let project = root.join("selfhost");
    local_files(
        exe,
        &project,
        &std::fs::read_to_string(project.join("src/main.fc")).unwrap(),
    );
}

fn module_headers(exe: &Path) {
    let module = |name: &str, owns: &str, layer: &str, deps: &str, body: &str| {
        format!(
            "mod {name} {{\n//! @module = \"{name}\"\n//! @owns = \"{owns}\"\n\
             //! @arch = \"{layer}\"\n//! @depends = \"{deps}\"\n\
             //! @threading = \"single\"\n//! @invariants = \"valid\"\n{body}\n}}\n"
        )
    };
    let base = module("base", "a,b", "low", "", "use base::x;");
    let ui = module("ui", "c", "high", "base", "use base::{x, y};");
    let mut cases = vec![
        "mod legacy {} mod external;".to_string(),
        "mod external;".to_string(),
        "mod parent { mod child {} }".to_string(),
        base.clone(),
        format!("{base}{ui}"),
        format!("{ui}{base}"),
        format!("{base}{}", ui.replace("\"c\"", "\"b\"")),
        base.replace("a,b", "a,a"),
        ui.replace("base::{x, y}", "other::*"),
        module("parent", "p", "high", "base", &base),
        module("parent", "p", "high", "", &base),
        format!("{base}{ui}{}", module("other", "z", "low", "ui", "")),
    ];
    for key in [
        "module",
        "owns",
        "arch",
        "depends",
        "threading",
        "invariants",
    ] {
        cases.push(
            base.lines()
                .filter(|line| !line.starts_with(&format!("//! @{key} ")))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    for source in cases {
        compare_modules(exe, &source, &source);
    }
    assert_eq!(run(exe, Some("--modules"), "mod broken {"), "error\n");
}

fn compare_modules(exe: &Path, name: &str, source: &str) {
    let file = fastc::parse(source, "header.fc").unwrap();
    for strict in [false, true] {
        let accepted = fastc::module_graph::validate(&file, source).is_ok()
            && (!strict || fastc::module_graph::check_strict(&file, source, &|_| true).is_ok());
        let flags: &[&str] = if strict {
            &["--modules", "--strict"]
        } else {
            &["--modules"]
        };
        assert_eq!(
            run_flags(exe, flags, source),
            if accepted { "ok\n" } else { "error\n" },
            "{name} strict={strict}"
        );
    }
}

/// Remove each token once, including delimiters and operators. Some edits
/// remain valid; compare their trees too, without assuming rejection.
fn deletion_cases(exe: &Path, problems: &mut Vec<String>) {
    let mut total = 0;
    for (spec, source) in [
        (
            false,
            "mod a { pub struct Pair[T] { left: T, right: T, } } use a::Pair;",
        ),
        (
            false,
            "fn f(x: opt(i32)) -> i32 { match x { some(v) => { return v; }, none => { return 0; } } }",
        ),
        (
            false,
            "@requires(n > 0) fn f(n: i32) -> i32 { let i = 0; while i < n { i += 1; } return i; }",
        ),
        (
            false,
            "enum Color { Red, Blue(u8), } test \"sample\"(i in -1..3) { @assert(i < 3); }",
        ),
        (
            true,
            "type Store; @requires(x > 0) @ensures(result == x) spec fn get(s: ref(Store), x: i32) -> i32;",
        ),
        (
            true,
            "type Pos = i32 where self > 0; pred positive(x: i32) = x > 0;",
        ),
    ] {
        let parse = |text: &str| {
            if spec {
                fastc::specfile::parse(text, "<dump>")
            } else {
                fastc::parse(text, "<dump>")
            }
        };
        assert!(parse(source).is_ok(), "{source}");
        for token in fastc::lexer::Lexer::new(source) {
            if token.span.is_empty() {
                continue;
            }
            total += 1;
            let mut text = source.to_string();
            text.replace_range(token.span.clone(), "");
            let flags: &[&str] = if spec { &["--spec"] } else { &[] };
            let expected = if spec {
                dump_spec_ast(&text, true)
            } else {
                dump_ast(&text, true)
            };
            let actual = run_flags(exe, flags, &text);
            if actual != expected {
                problems.push(format!(
                    "delete {:?}: {}: {text}",
                    token.node,
                    first_difference(&actual, &expected)
                ));
            } else if let Err(error) = parse(&text) {
                let flags: &[&str] = if spec {
                    &["--spec", "--diagnostic"]
                } else {
                    &["--diagnostic"]
                };
                let expected = diagnostic(&error);
                let actual = run_flags(exe, flags, &text);
                if actual != expected {
                    problems.push(format!(
                        "delete {:?}: {} vs {}: {error}: {text}",
                        token.node,
                        actual.trim(),
                        expected.trim()
                    ));
                }
            }
        }
    }
    eprintln!("compared {total} single-token deletions");
}

#[test]
fn fastc_front_end_in_fastc_matches_the_rust_front_end() {
    let Some(cc) = common::compilers().into_iter().next() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let root = common::workspace_root();
    let dir = tempfile::tempdir().unwrap();
    let level = if z3() { "V3" } else { "V2" };
    eprintln!("self-hosted differential test: {level}");
    let exe = build_selfhost(&cc, &root, dir.path(), level);
    module_headers(&exe);
    module_loading(&exe, &root);

    // Syntax dumps normalize values. Compare the printed bytes too, so
    // decimalizing a mask or an escaped character cannot go unnoticed.
    for literal in ["0xFF_00", "0b1010_0011", "0o755", "1_000", "'a'", r"'\n'"] {
        for src in [
            format!("const MASK: i32 = {literal};"),
            format!("fn value() -> i32 {{ return {literal}; }}"),
        ] {
            let expected = fastc::fmt::format(&src, "literal.fc").unwrap();
            assert!(expected.contains(literal), "{expected}");
            assert_eq!(run(&exe, Some("--pretty"), &src), expected, "{src}");
        }
    }

    // Visibility and omitted return types are not always present in
    // normalized syntax dumps. Check their source spelling directly.
    for src in [
        "// Header\n// continuation\n\nfn f() { return; // tail\n}",
        "//// ordinary\n/// Docs\nfn f() {}",
        "// Only a comment\n",
        "fn f() { // first\nlet x = 1; // tail\n// second\n\nreturn;\n// end\n}",
        "fn f() { if x { // empty\n} else {\n// nested\nreturn; } }",
        "fn f() { let x = bytes(\"//\"); // literal\n}",
        "pub struct Point { x: i32, }",
        "use a::b; use a::c;\n\nuse d::e;",
        "const A: i32 = 1;\r\npub const B: i32 = 2;\r\n \t\r\nconst C: i32 = 3;",
        "opaque A; opaque B; type C = i32; type D = i64;",
        "pred yes(x: bool) = x; pred no(x: bool) = !x;",
        "mod m { use a::b; use a::c; const A: i32 = 1; const B: i32 = 2; }",
        "pub enum E { A, B, }",
        "pub type Count = i32;",
        "pub const X: i32 = 3;",
        "pub use a::b;",
        "pub trait Show { fn show(x: i32); }",
        "pub opaque Data;",
        "fn f() { if x {} while (x) {} }",
        "fn f() -> void { if ((x)) {} else if y {} }",
        "fn f() { if (p == P { x: 1 }) {} }",
    ] {
        let expected = fastc::fmt::format(src, "surface.fc").unwrap();
        assert_eq!(run(&exe, Some("--pretty"), src), expected, "{src}");
    }

    for src in [
        "@requires(true)\n// about the result\n@ensures(result) spec fn valid() -> bool;",
        "@ensures(true) // first\n// second\n@ensures((result || true)) spec fn valid() -> bool;",
    ] {
        let expected = fastc::fmt::format_spec(src, "comments.fcs").unwrap();
        assert_eq!(run_flags(&exe, &["--spec", "--pretty"], src), expected);
    }
    for width in [99, 100, 101] {
        let suffix = "(input: slice(u8), count: usize) -> bool;";
        let name = "f".repeat(width - "spec fn ".len() - suffix.len());
        let src = format!("spec fn {name}{suffix}");
        let expected = fastc::fmt::format_spec(&src, "width.fcs").unwrap();
        assert_eq!(expected.contains("(\n"), width > 100);
        assert_eq!(run_flags(&exe, &["--spec", "--pretty"], &src), expected);
        for src in [
            format!(
                "mod m {{ fn {name}(input: slice(u8), count: usize) -> bool {{ return true; }} }}"
            ),
            format!("pred {name}(input: slice(u8), count: usize) = true;"),
            format!("extern \"C\" {{ fn {name}(input: slice(u8), count: usize, ...) -> bool; }}"),
        ] {
            let expected = fastc::fmt::format(&src, "width.fc").unwrap();
            assert_eq!(run(&exe, Some("--pretty"), &src), expected, "{src}");
        }
    }

    for op in ["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>"] {
        let src = format!("fn change() -> void {{ x {op}= 2; x = (x {op} 2); }}");
        let expected = fastc::fmt::format(&src, "assign.fc").unwrap();
        assert_eq!(run(&exe, Some("--pretty"), &src), expected, "{src}");
    }
    for op in ["+", "*", "&", "|", "^", "&&", "||"] {
        let src = format!(
            "fn group() -> void {{ x = a {op} b {op} c; y = (a {op} b) {op} c; x += a {op} b; }}"
        );
        let expected = fastc::fmt::format(&src, "group.fc").unwrap();
        assert_eq!(run(&exe, Some("--pretty"), &src), expected, "{src}");
    }
    for condition in [
        "x in {0}",
        "x in {0x09, 10, 32}",
        "x in 1..=9 ==> y in {1, 3} ==> z",
        "x in 0..9 ==> y in 0..=8",
        "(x ==> y) ==> z",
        "!(x) || (y)",
        "(x == 1) || (x == 2)",
        "(x >= 0) && (x <= 9)",
    ] {
        let src = format!("pred guard(x: i32) = {condition};");
        let expected = fastc::fmt::format(&src, "guard.fc").unwrap();
        assert_eq!(run(&exe, Some("--pretty"), &src), expected, "{src}");
    }
    for src in [
        "fn a() {} // end\n// next\nfn b() {}\n// footer\n",
        "fn a() {}\n// next\n@requires(x > 0)\nfn b(x: i32) {}",
        "const A: i32 = 1; // trailing\n// next\nconst B: i32 = 2;",
        "mod foo { fn a() {}\n// next\nfn b() {} }",
        "extern \"C\" {\n// first\nunsafe fn f(x: i32) -> i32;\n}",
        "//! Header\n\n/// Docs\nenum E { A,\n// second\nB, }",
        "//! Header\n\n/* one */\n/** two */\n/// Docs\nfn f() {}",
        "test { fn a() {} @pure fn b() {} } test { fn c() {} }",
        "test \"cases\"(x in -1..3) { @assert(x < 3); }",
        "fn f() { let a = || {}; let b = |x: i32| -> void {}; }",
        "extern \"C\" { fn tick(); struct S { x: i32, } opaque O; }",
        "fn a() {}\n// section\n\n/// documentation\npub fn b() {}",
        "fn a() {}\n// next\nfn b() { discard(bytes(\"//\")); }",
        "struct Pair {\n// first\nx: i32,\n// second\ny: i32,\n}",
        "@verify(V3)\n@requires(x > 0)\nfn f(x: i32) {}",
        "@overflow(wrap)\n@verify(V3)\n@ensures(result > x)\nfn f(x: u32) -> u32 { return x; }",
        "@requires(x > 0)\n@verify(V2)\nfn f(x: i32) {}",
        "@requires(x > 0)\n// @ensures(result > x)\nfn f(x: i32) -> i32 { return x; }",
        "@verify(V3)\n@panics(never)\n@ensures(result > 0)\nfn f() -> i32 { return 1; }",
        "@purity(pure)\n@requires(x > 0)\n@noalloc\nfn f(x: i32) {}",
        "@implements(math::clamp)\n@stub\nfn clamp(x: i32) -> i32 { return x; }",
        "@verify(V3)\n@ensures(result > x)\n@requires(x < 100)\nfn f(x: i32) -> i32 { return x + 1; }",
        "@requires(x > 0)\n@ensures(result > 0)\n// upper\n@requires(x < 100)\n@ensures(result < 100)\nfn f(x: i32) -> i32 { return x; }",
    ] {
        let expected = fastc::fmt::format(src, "comments.fc").unwrap();
        let printed = run(&exe, Some("--pretty"), src);
        assert_eq!(printed, expected, "{src}");
        assert_eq!(run(&exe, Some("--pretty"), &printed), printed);
    }
    for len in [8, 22, 25, 52] {
        let values = vec!["-12"; len].join(", ");
        let calls = vec!["f(123)"; len].join(", ");
        for src in [
            format!("const A: arr(i32, {len}) = [{values}];"),
            format!("fn f() {{ return [{values}]; }}"),
            format!("fn f() {{ return [{calls}]; }}"),
            format!("fn f() {{ return [0; {len}]; }}"),
        ] {
            let expected = fastc::fmt::format(&src, "array.fc").unwrap();
            let printed = run(&exe, Some("--pretty"), &src);
            assert_eq!(printed, expected, "{src}");
            assert_eq!(run(&exe, Some("--pretty"), &printed), printed);
        }
    }
    for len in 74..=92 {
        let value = "x".repeat(len);
        for expr in [
            format!("call(a, {value})"),
            format!("Point {{ x: a, y: {value} }}"),
            format!("call(inner(a, {value}), b)"),
            format!("call(bytes(\"é\"), {value})"),
        ] {
            let src = format!("fn f() {{ return {expr}; }}");
            let expected = fastc::fmt::format(&src, "list.fc").unwrap();
            assert_eq!(run(&exe, Some("--pretty"), &src), expected, "{src}");
        }
    }
    let loop_src = "fn step() { for (i += 1; i < 10; i += 2) { x += (i + 1); } }";
    let printed = run(&exe, Some("--pretty"), loop_src);
    assert!(
        printed.contains("for (i += 1; i < 10; i += 2)"),
        "{printed}"
    );
    assert!(printed.contains("x += (i + 1);"), "{printed}");
    assert_eq!(run(&exe, Some("--pretty"), &printed), printed);

    let mut corpus: Vec<(String, String)> = vec![(
        "<prelude>".to_string(),
        fastc::prelude::PRELUDE_SRC.to_string(),
    )];
    let mut paths = Vec::new();
    files_under(&root.join("examples"), "fc", &mut paths);
    files_under(&root.join("selfhost"), "fc", &mut paths);
    files_under(&root.join("crates/fastc/tests/errors"), "fc", &mut paths);
    for path in &paths {
        let rel = path.strip_prefix(&root).unwrap().display().to_string();
        corpus.push((rel, std::fs::read_to_string(path).unwrap()));
    }
    let files = corpus.len();
    doc_blocks(&root, &root.join("documentation/docs"), &mut corpus);
    let blocks = corpus.len() - files;
    for (i, case) in EDGE_CASES.iter().enumerate() {
        corpus.push((format!("<edge case {i}: {case:?}>"), case.to_string()));
    }
    let mut specs = Vec::new();
    files_under(&root.join("examples"), "fcs", &mut specs);
    files_under(&root.join("benchmarks"), "fcs", &mut specs);
    files_under(
        &root.join("crates/fastc/tests/adversarial"),
        "fcs",
        &mut specs,
    );

    let mut problems = Vec::new();
    deletion_cases(&exe, &mut problems);
    let mut diagnostics = 0;
    assert_eq!(run(&exe, Some("--diagnostic"), "fn ok_fn() {}"), "ok\n");
    let (mut tokens_same, mut trees_same, mut parsed, mut printed) = (0, 0, 0, 0);
    for (name, text) in &corpus {
        let ours = run(&exe, Some("--tokens"), text);
        let theirs = dump_tokens(text);
        if ours == theirs {
            tokens_same += 1;
        } else {
            let at = first_difference(&ours, &theirs);
            problems.push(format!("{name}: tokens differ at {at}"));
        }
        let ours = run(&exe, None, text);
        let theirs = dump_ast(text, true);
        if ours == theirs {
            trees_same += 1;
        } else {
            let at = first_difference(&ours, &theirs);
            problems.push(format!("{name}: syntax trees differ at {at}"));
            continue;
        }
        if theirs == "error\n" {
            let err = fastc::parse(text, "<dump>").err().unwrap();
            let expected = diagnostic(&err);
            let actual = run(&exe, Some("--diagnostic"), text);
            diagnostics += 1;
            if actual != expected {
                problems.push(format!(
                    "{name}: {} vs {}: {err}: {:?}",
                    actual.trim(),
                    expected.trim(),
                    text.chars().take(90).collect::<String>()
                ));
            }
            continue;
        }
        parsed += 1;
        if theirs.contains("(mod@") {
            compare_modules(&exe, name, text);
        }
        let pretty = run(&exe, Some("--pretty"), text);
        let reparsed = dump_ast(&pretty, false);
        let again = run(&exe, Some("--pretty"), &pretty);
        if reparsed != dump_ast(text, false) {
            let at = first_difference(&reparsed, &dump_ast(text, false));
            problems.push(format!(
                "{name}: the pretty-printed source parses to another tree at {at}"
            ));
        } else if again != pretty {
            let at = first_difference(&again, &pretty);
            problems.push(format!("{name}: pretty-printing is not a fixpoint at {at}"));
        } else {
            printed += 1;
        }
    }
    let check_spec_print = |text: &str| {
        let pretty = run_flags(&exe, &["--spec", "--pretty"], text);
        let tree = dump_spec_ast(text, false);
        if tree == "error\n" {
            assert_eq!(pretty, "error\n", "{text}");
        } else {
            assert_eq!(
                dump_spec_ast(&pretty, false),
                tree,
                "{text}\nprinted: {pretty}"
            );
            assert_eq!(
                run_flags(&exe, &["--spec", "--pretty"], &pretty),
                pretty,
                "{text}"
            );
        }
    };
    let mut spec_tokens_same = 0;
    for (valid, text) in [
        (true, "/// Handle\ntype Store; spec fn open() -> Store;"),
        (
            true,
            "@ensures(x > 0 ==> result > 0) spec fn id(x: i32) -> i32;",
        ),
        (true, "@ensures(result in 0..3) spec fn pick() -> i32;"),
        (
            true,
            "pred guard(a: bool, b: bool) = a ==> b; @requires(guard(x, y)) spec fn f(x: bool, y: bool) -> void;",
        ),
        (
            true,
            "/// limit\nconst K: i32 = 1;\n/// predicate\npred positive(x: i32) = x > 0;\n/// signature\nspec fn get() -> i32;",
        ),
        (true, "type N = i32 where self >= 0; const MAX: i32 = 9;"),
        (
            true,
            "pred positive(x: i32) = x > 0; @requires(positive(x)) spec fn f(x: i32) -> void;",
        ),
        (
            true,
            "@validator @verify(V3) @panics(never) spec fn valid(x: u8) -> bool;",
        ),
        (
            true,
            "@example(id(1) == 1) @ensures(result == x) spec fn id(x: i32) -> i32;",
        ),
        (false, "spec fn bad[T](x: T) -> T;"),
        (true, "spec fn empty[]() -> void;"),
        (false, "spec fn variadic(x: i32, ...) -> void;"),
        (false, "@stack(<= 64) spec fn bad() -> void;"),
        (false, "spec fn bad() -> void {}"),
        (false, "spec fn bad();"),
        (false, "spec fn bad() -> i32"),
        (false, "fn bad() {}"),
        (false, "mod other;"),
        (false, "use other::*;"),
        (false, "@requires(true) type Store;"),
        (false, "@implements(a::b) spec fn bad() -> void;"),
        (false, "@test spec fn bad() -> void;"),
        (false, "@requires(a && b && c) spec fn bad() -> void;"),
    ] {
        let expected = dump_spec_ast(text, true);
        assert_eq!(expected != "error\n", valid, "Rust spec parser: {text}");
        assert_eq!(run(&exe, Some("--spec"), text), expected, "{text}");
        check_spec_print(text);
        let expected = fastc::specfile::parse(text, "<dump>")
            .err()
            .map_or_else(|| "ok\n".into(), |e| diagnostic(&e));
        let actual = run_flags(&exe, &["--spec", "--diagnostic"], text);
        if actual != expected {
            problems.push(format!(
                "spec: {} vs {}: {text}",
                actual.trim(),
                expected.trim()
            ));
        }
    }
    let mut spec_trees_same = 0;
    for path in &specs {
        let text = std::fs::read_to_string(path).unwrap();
        let tree = run(&exe, Some("--spec"), &text);
        check_spec_print(&text);
        let expected = dump_spec_ast(&text, true);
        if tree == expected {
            spec_trees_same += 1;
        } else {
            let at = first_difference(&tree, &expected);
            problems.push(format!("{}: spec trees differ at {at}", path.display()));
        }
        let ours = run(&exe, Some("--tokens"), &text);
        if ours == dump_tokens(&text) {
            spec_tokens_same += 1;
        } else {
            let at = first_difference(&ours, &dump_tokens(&text));
            problems.push(format!("{}: tokens differ at {at}", path.display()));
        }
    }

    let total = corpus.len();
    eprintln!("compared {diagnostics} first source diagnostics");
    assert!(diagnostics > 100);
    let pct = |n: usize, d: usize| {
        if d == 0 {
            100.0
        } else {
            100.0 * n as f64 / d as f64
        }
    };
    eprintln!(
        "self-hosted front end: {files} files, {blocks} documentation blocks and {} edge cases; \
         tokens identical \
         {tokens_same}/{total} ({:.1}%), syntax trees identical {trees_same}/{total} ({:.1}%), \
         pretty-printer round trip {printed}/{parsed} ({:.1}%), spec-file tokens identical \
          {spec_tokens_same}/{}, spec trees identical {spec_trees_same}/{}",
        EDGE_CASES.len(),
        pct(tokens_same, total),
        pct(trees_same, total),
        pct(printed, parsed),
        specs.len(),
        specs.len()
    );
    assert!(
        problems.is_empty(),
        "{} difference(s) between the self-hosted and the Rust front end:\n{}",
        problems.len(),
        problems.join("\n")
    );
    // The corpus must actually exercise the parser.
    assert!(parsed > 400, "only {parsed} files parsed");
}

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// Check cursor arithmetic in isolation for focused proof diagnostics.
#[test]
fn token_cursor_arithmetic_is_proven() {
    if !z3() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = common::workspace_root().join("selfhost/src");
    for name in ["tokens.fc", "lexer.fc", "ast.fc"] {
        std::fs::copy(src.join(name), dir.path().join(name)).unwrap();
    }
    let ast = dir.path().join("ast.fc");
    let source = std::fs::read_to_string(&ast).unwrap();
    std::fs::write(
        &ast,
        source.replace("pub fn nested(", "@verify(V3)\npub fn nested("),
    )
    .unwrap();
    let parser = std::fs::read_to_string(src.join("parser.fc")).unwrap();
    let (cursor, _) = parser.split_once("fn is_int_tok(").unwrap();
    let mut cursor = cursor.to_owned();
    let functions = [
        "peek",
        "peek_is",
        "prev_end",
        "prev_kind",
        "advance",
        "equal_spans",
        "int_value",
    ];
    for name in functions {
        let visibility = if matches!(name, "int_value" | "equal_spans") {
            "pub "
        } else {
            ""
        };
        let signature = format!("{visibility}fn {name}(");
        assert_eq!(cursor.matches(&signature).count(), 1);
        cursor = cursor.replace(&signature, &format!("@verify(V3)\n{signature}"));
    }
    std::fs::write(dir.path().join("parser.fc"), cursor).unwrap();
    let main = dir.path().join("main.fc");
    std::fs::write(
        &main,
        "mod tokens;\nmod lexer;\nmod ast;\nmod parser;\nfn main() -> i32 { return 0; }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["prove", "--no-suggest", "--output-format", "json"])
        .arg(main)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    for target in functions
        .into_iter()
        .map(|name| format!("parser::{name}"))
        .chain(["ast::nested".to_owned()])
    {
        let checks: Vec<_> = report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["display_function"] == target)
            .collect();
        assert!(!checks.is_empty(), "{target}");
        for check in checks {
            assert_eq!(check["status"], "proven", "{check}");
            assert_eq!(check["level"], "V3", "{check}");
        }
    }
}

/// V3 must discharge both token table lookups, including the one
/// passed straight to another function as a slice argument.
#[test]
fn self_hosted_lexer_is_proven_at_v3() {
    if !z3() {
        eprintln!("skipping: no z3");
        return;
    }
    let root = common::workspace_root();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    for f in ["tokens.fc", "lexer.fc"] {
        std::fs::copy(root.join("selfhost/src").join(f), src.join(f)).unwrap();
    }
    std::fs::write(
        src.join("main.fc"),
        "mod tokens;\n\nmod lexer;\n\n\
         fn count(src: slice(u8)) -> usize {\n\
             let toks = lexer::lex(src);\n\
             let n = vec::len(addr(toks));\n\
             vec::release(addrm(toks));\n\
             return n;\n\
         }\n\n\
         fn main() -> i32 {\n\
             let s = str::make();\n\
             str::push_bytes(addrm(s), bytes(\"fn f() {}\"));\n\
             let n = count(str::as_bytes(addrm(s)));\n\
             str::dispose(addrm(s));\n\
             if n == 7 {\n\
                 return 0;\n\
             }\n\
             return 1;\n\
         }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg("--level")
        .arg("V3")
        .arg(src.join("main.fc"))
        .arg("-o")
        .arg(dir.path().join("main.c"))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    assert!(dir.path().join("main.c").is_file());
}

#[test]
fn slice_table_lookup_requires_a_strict_bound() {
    if !z3() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("main.fc");
    std::fs::write(
        dir.path().join("words.fc"),
        "pub const WORDS: arr(slice(u8), 2) = [bytes(\"ab\"), bytes(\"c\")];\n",
    )
    .unwrap();
    for op in ["<", "<="] {
        std::fs::write(
            &src,
            format!(
                r#"
mod words;
use words::WORDS;
@requires(i {op} 2)
fn lookup(i: usize) -> slice(u8) {{ return at(WORDS, i); }}
fn main() -> i32 {{ return 0; }}
"#
            ),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args([
                "prove",
                "--level",
                "V3",
                "--no-suggest",
                "--output-format",
                "json",
            ])
            .arg(&src)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["verdict"]["passes"], op == "<", "{report}");
        let checks = report["checks"].as_array().unwrap();
        assert!(
            checks.iter().any(|c| c["function"] == "lookup"
                && c["kind"] == "bounds"
                && c["check_removed"] == (op == "<")
                && if op == "<" {
                    c["status"] == "proven"
                } else {
                    c["status"] == "runtime" && c["solver_model"]["i"] == 2
                }),
            "{checks:?}"
        );
    }
}
