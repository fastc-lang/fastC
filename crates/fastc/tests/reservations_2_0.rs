//! The 2.0 reservations (RFC 0031, #326): the words, annotations and type
//! names a 2.x minor could otherwise take from a program.
//!
//! - `capture`, `dyn`, `frozen` and `view` are hard keywords with no
//!   production yet: any use is an error that names the 2.1 feature, and
//!   `fastc fix` renames identifiers spelled like one (`view_2`).
//! - 13 annotations are reserved: each is an error that says so.
//! - 7 capability type names and `Handle` (for `Handle[T]`) can't be
//!   defined by a program.
//! - The contextual forms 2.1 will give a meaning (postfix `?`, `for x in`,
//!   `old(x)` in a postcondition, `machine Name {`, ...) are rejected
//!   today, while the words in them stay ordinary names.

use std::path::Path;
use std::process::{Command, Output, Stdio};

fn rejected(src: &str) -> String {
    match fastc::compile(src, "reserved.fc") {
        Ok(_) => panic!("expected fastc to reject:\n{src}"),
        Err(e) => render(&e),
    }
}

fn accepted(src: &str) {
    if let Err(e) = fastc::compile(src, "reserved.fc") {
        panic!("fastc rejected:\n{src}\n{}", render(&e));
    }
}

/// Every message of an error, with its help.
fn render(e: &fastc::diag::CompileError) -> String {
    use miette::Diagnostic;
    let parts: Vec<&fastc::diag::CompileError> = match e {
        fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
        other => vec![other],
    };
    parts
        .iter()
        .map(|e| {
            let help = e.help().map(|h| h.to_string()).unwrap_or_default();
            format!("{e}\nhelp: {help}")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn fastc_cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("HOME", dir)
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

const KEYWORDS: &[(&str, &str)] = &[
    ("capture", "capturing closures"),
    ("dyn", "trait objects"),
    ("frozen", "frozen values"),
    ("view", "views and iteration"),
];

#[test]
fn the_tables_match_the_rfc() {
    use fastc::lexer::token::{RESERVED_ANNOTATIONS, RESERVED_KEYWORDS, RESERVED_TYPE_NAMES};
    assert_eq!(RESERVED_KEYWORDS, KEYWORDS);
    let annotations: Vec<&str> = RESERVED_ANNOTATIONS.iter().map(|(a, _)| *a).collect();
    assert_eq!(annotations, ANNOTATIONS);
    let types: Vec<&str> = RESERVED_TYPE_NAMES.iter().map(|(t, _)| *t).collect();
    assert_eq!(types, TYPE_NAMES);
}

#[test]
fn reserved_keywords_are_errors_wherever_they_are_written() {
    for (word, feature) in KEYWORDS {
        let message =
            format!("`{word}` is reserved for 2.1 ({feature}); rename it \u{2014} `fastc fix` can");
        for shape in [
            "fn W() {}",
            "fn f() { let W: i32 = 1; }",
            "fn f(W: i32) {}",
            "struct S { W: i32, }",
            "fn f(s: S) -> i32 { return s.W; }",
            "mod W {}",
            "enum E { W, }",
            "type W = i32;",
            "const W: i32 = 1;",
            "fn f(x: W) {}",
            "fn f(x: W(u8)) {}",
            "fn f(x: W Renderer) {}",
            "fn f() -> i32 { return W(1); }",
            "fn f() -> i32 { return W::share(1); }",
            "use W::*;",
            "fn f() { let g = W[n] |x: i32| -> i32 { return x; }; }",
            "@requires(W > 0) fn f(x: i32) {}",
            // Later in a file than another error: still the first one reported.
            "fn f() { let x: i32 = ; } fn W() {}",
        ] {
            let src = shape.replace('W', word);
            let error = rejected(&src);
            assert!(error.contains(&message), "{src}: {error}");
            assert!(error.contains(&format!("`{word}_2`")), "{src}: {error}");
        }
        // In a spec file too.
        let spec = format!("spec fn f({word}: i32) -> i32;");
        let error = render(&fastc::specfile::parse(&spec, "s.fcs").unwrap_err());
        assert!(error.contains(&message), "{spec}: {error}");
    }
}

#[test]
fn reserved_keywords_in_comments_strings_and_longer_names_are_fine() {
    accepted(
        r#"
// capture dyn frozen view, and /* view */
fn viewer(views: i32, frozen_2: i32, dynamic: i32, captured: i32) -> i32 {
    return views + frozen_2 + dynamic + captured;
}
fn main() -> i32 {
    let s: slice(u8) = bytes("view dyn capture frozen");
    return viewer(cast(i32, s.len), 0, 0, 0) - 23;
}
"#,
    );
}

const ANNOTATIONS: &[&str] = &[
    "private",
    "packed",
    "align",
    "bits",
    "depends",
    "globals",
    "declassify",
    "always",
    "eventually",
    "realtime",
    "draft",
    "step",
    "steps",
];

#[test]
fn reserved_annotations_say_they_are_reserved() {
    for name in ANNOTATIONS {
        for shape in [
            "@A fn f() {}",
            "@A(x) fn f(x: i32) {}",
            "struct S { @A x: i32, }",
            "@A struct S { x: i32, }",
            "fn f() { @A(1); }",
        ] {
            let src = shape.replace('A', name);
            let error = rejected(&src);
            assert!(
                error.contains(&format!("`@{name}` is reserved for a later release (")),
                "{src}: {error}"
            );
            assert!(
                error.contains(&format!("fastC does not implement `@{name}` yet")),
                "{src}: {error}"
            );
        }
    }
    // The module header key `//! @depends = "..."` is a comment.
    accepted("//! @depends = \"\"\nfn main() -> i32 { return 0; }\n");
}

const TYPE_NAMES: &[&str] = &[
    "CapThread",
    "CapAlloc",
    "CapMemoryPressure",
    "CapLocalIpc",
    "CapHandleTransfer",
    "CapSignalWatch",
    "CapExecMemory",
    "Handle",
];

#[test]
fn reserved_type_names_cannot_be_defined() {
    for name in TYPE_NAMES {
        for shape in [
            "struct T { x: i32, }",
            "struct T[U] { x: U, }",
            "enum T { A, }",
            "opaque T;",
            "pub opaque T;",
            "extern \"C\" { opaque T; }",
            "type T = i32;",
            "trait T { fn f(self: ref(Self)) -> i32; }",
            "fn f[T](x: T) -> T { return x; }",
            "struct S[T] { x: T, }",
            "mod m { struct T { x: i32, } }",
        ] {
            let src = shape.replace('T', name);
            let error = rejected(&src);
            assert!(
                error.contains(&format!("`{name}` is reserved for a later release (")),
                "{src}: {error}"
            );
            assert!(
                error.contains("a program can't define a type with this name"),
                "{src}: {error}"
            );
            assert!(error.contains(&format!("`{name}_2`")), "{src}: {error}");
        }
    }
    // Only the type binding is reserved: values and longer names are fine.
    accepted(
        r#"
struct HandleTable { n: i32, }
opaque CapThreadPool;
fn Handle(x: i32) -> i32 { return x; }
fn main() -> i32 {
    let CapThread: i32 = 1;
    let t: HandleTable = HandleTable { n: Handle(CapThread) };
    return t.n - 1;
}
"#,
    );
}

#[test]
fn implication_is_available_only_in_contracts() {
    accepted("@requires((x > 0) ==> (x > 1)) fn f(x: i32) -> i32 { return x; }");
    rejected("fn f(a: bool, b: bool) -> bool { return a ==> b; }");
}

/// The remaining forms RFC 0031 reserves without a keyword: each is a parse or
/// resolve error today, so a 2.x minor can give it a meaning.
#[test]
fn contextual_reservations_are_rejected_today() {
    for (what, src) in [
        (
            "postfix `?`",
            "fn f(x: opt(i32)) -> opt(i32) { let y: i32 = x?; return some(y); }",
        ),
        (
            "`?[path]`",
            "fn g(e: i32) -> i32 { return e; } \
             fn f(x: res(i32, i32)) -> res(i32, i32) { let y: i32 = x?[g]; return ok(y); }",
        ),
        (
            "`in` and `..=` in a contract",
            "@ensures(result in 0..=3) fn f(x: i32) -> i32 { return 0; }",
        ),
        (
            "`in` in a contract",
            "@ensures(result in 0..3) fn f(x: i32) -> i32 { return 0; }",
        ),
        (
            "`old(x)` in a postcondition",
            "@pure fn old(x: i32) -> i32 { return x; } \
             @ensures(result == old(x)) fn f(x: i32) -> i32 { return x; }",
        ),
        ("`for x in`", "fn f(n: i32) { for x in n { } }"),
        ("`for (x in ...)`", "fn f(n: i32) { for (x in n) { } }"),
        (
            "`labelled(T, L)`",
            "struct L { x: i32, } fn f(x: labelled(u32, L)) {}",
        ),
        ("`secret(T)`", "fn f(x: secret(u32)) {}"),
        ("`perm(T, p)`", "fn f(x: perm(u8, p)) {}"),
        ("`caged(T)`", "fn f(x: caged(u8)) {}"),
        ("`machine Name {`", "machine Fetch { }"),
        ("`session Name {`", "session Chat { }"),
        (
            "`ascii \"...\"` in a match",
            "fn f(s: slice(u8)) -> i32 { match s { ascii \"GET\" => { return 1; } _ => { return 0; } } }",
        ),
        (
            "`ascii \"...\"` in a switch",
            "fn f(s: i32) -> i32 { switch (s) { case ascii \"G\": return 1; default: return 0; } }",
        ),
        (
            "`use spec path::{...}`",
            "use spec utf8::{lead}; fn main() -> i32 { return 0; }",
        ),
        (
            "`use spec(pkg) path::{...}`",
            "use spec(codec) utf8::{lead}; fn main() -> i32 { return 0; }",
        ),
        (
            "`spec pred` in a source file",
            "spec pred lead(b: u8) -> bool { return true; }",
        ),
        (
            "`extern \"C\" isolated(...)`",
            "extern \"C\" isolated(policy = p) { fn puts(s: raw(u8)) -> i32; }",
        ),
    ] {
        rejected(src);
        let _ = what;
    }
    for src in [
        "spec pred lead(b: u8) -> bool;",
        "spec const N: i32 = 3;",
        "spec type T = i32;",
        "use spec utf8::{lead};",
    ] {
        assert!(
            fastc::specfile::parse(src, "s.fcs").is_err(),
            "a spec file accepted {src}"
        );
    }
}

/// The words in the contextual forms, and the ones RFC 0031 leaves
/// ordinary, stay names (`match(x)` and `use spec::x;` keep working).
#[test]
fn contextual_words_stay_ordinary_names() {
    accepted(
        r#"
mod spec { pub fn x() -> i32 { return 1; } }
use spec::x;
fn old(n: i32) -> i32 { return n; }
fn machine(n: i32) -> i32 { return n; }
fn session(n: i32) -> i32 { return n; }
fn ascii(n: i32) -> i32 { return n; }
fn labelled(n: i32) -> i32 { return n; }
fn secret(n: i32) -> i32 { return n; }
fn perm(n: i32) -> i32 { return n; }
fn caged(n: i32) -> i32 { return n; }
fn isolated(n: i32) -> i32 { return n; }
fn pred(n: i32) -> i32 { return n; }
fn match(n: i32) -> i32 { return n; }
struct Words { async: i32, await: i32, spawn: i32, join: i32, atomic: i32, par_for: i32,
    try: i32, share: i32, freeze: i32, next: i32, priv: i32, thread: i32, }
fn main() -> i32 {
    let w: Words = Words { async: 0, await: 0, spawn: 0, join: 0, atomic: 0, par_for: 0,
        try: 0, share: 0, freeze: 0, next: 0, priv: 0, thread: 0 };
    let a: i32 = old(1) + machine(1) + session(1) + ascii(1) + labelled(1);
    let b: i32 = secret(1) + perm(1) + caged(1) + isolated(1) + pred(1);
    return (a + b + match(x()) + w.next + w.share) - 11;
}
"#,
    );
}

#[test]
fn fix_renames_reserved_keywords_and_keeps_comments_strings_and_types() {
    for (taken, view_name) in [("", "view_2"), ("const view_2: i32 = 2;", "view_3")] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.fc");
        let source = format!(
            r#"{taken}
// view, dyn, capture and frozen stay in comments
mod frozen {{
    pub fn dyn(capture: i32) -> i32 {{ return capture; }}
}}
fn untrusted(x: i32) -> i32 {{ return x; }}
fn pass(x: untrusted(i32)) -> untrusted(i32) {{ return x; }}
fn main() -> i32 {{
    let view: i32 = frozen::dyn(1);
    let s: slice(u8) = bytes("view");
    return (view + untrusted(cast(i32, s.len))) - 5;
}}
"#
        );
        std::fs::write(&path, &source).unwrap();
        let dry = fastc_cli(dir.path(), &["fix", "main.fc", "--dry-run"]);
        assert!(
            dry.status.success() && text(&dry).contains(&format!("rename `view` to `{view_name}`")),
            "{}",
            text(&dry)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        let fix = || {
            let out = fastc_cli(dir.path(), &["fix", "main.fc"]);
            assert!(out.status.success(), "{}", text(&out));
            std::fs::read_to_string(&path).unwrap()
        };
        let fixed = fix();
        let expected = source
            .replace("mod frozen {", "mod frozen_2 {")
            .replace(
                "fn dyn(capture: i32) -> i32 { return capture; }",
                "fn dyn_2(capture_2: i32) -> i32 { return capture_2; }",
            )
            .replace("fn untrusted(x", "fn untrusted_2(x")
            .replace(
                "let view: i32 = frozen::dyn(1);",
                &format!("let {view_name}: i32 = frozen_2::dyn_2(1);"),
            )
            .replace(
                "return (view + untrusted(cast",
                &format!("return ({view_name} + untrusted_2(cast"),
            );
        assert_eq!(fixed, fastc::format(&expected, "main.fc").unwrap());
        accepted(&fixed);
        // A second run does nothing.
        assert_eq!(fix(), fixed);
    }
}

#[test]
fn fix_renames_reserved_keywords_in_spec_files() {
    use fastc::fixit::{apply_all, rename_keywords};
    let spec = "spec fn echo(view: untrusted(i32), untrusted: i32) -> i32;";
    assert_eq!(
        apply_all(spec, rename_keywords(spec, "echo.fcs")),
        "spec fn echo(view_2: untrusted(i32), untrusted_2: i32) -> i32;"
    );
    // A file that does not parse once renamed gets no partial edits.
    assert!(rename_keywords("fn view() -> void {", "broken.fc").is_empty());
}
