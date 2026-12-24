//! Per-module checking (RFC 0015 phase 1, #231): after a successful
//! `fastc check`, a module file whose own text and whose dependencies'
//! interfaces are unchanged is checked from its record, its function
//! bodies elided. These tests run a sequence of edits on a small project
//! and compare every per-module check with a clean one (per-module
//! checking off): same lints, same errors, and the expected modules
//! elided.

use std::path::{Path, PathBuf};

use fastc::P10Config;
use fastc::db::units;

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("fastc_module_queries_")
            .tempdir()
            .expect("tempdir");
        std::fs::write(
            dir.path().join("fastc.toml"),
            "[package]\nname = \"queries\"\nversion = \"0.1.0\"\ntype = \"binary\"\n",
        )
        .expect("manifest");
        let p = Self { dir };
        for (rel, text) in files {
            p.write(rel, text);
        }
        p
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn edit(&self, rel: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.path(rel)).unwrap();
        assert!(text.contains(from), "{rel} does not contain {from:?}");
        self.write(rel, &text.replacen(from, to, 1));
    }

    /// `fastc check` of the entry file, per module (`incremental`) or
    /// clean: the lints, or the error, as text.
    fn check(&self, incremental: bool) -> String {
        let entry = self.path("src/main.fc");
        let source = std::fs::read_to_string(&entry).unwrap();
        units::set_enabled(Some(incremental));
        let out =
            fastc::check_with_lints(&source, &entry.display().to_string(), P10Config::standard());
        units::set_enabled(None);
        match out {
            Ok(lints) => lints
                .iter()
                .map(|l| format!("{} {:?}\n", l.render(), l.span))
                .collect(),
            Err(e) => format!("error: {:?}", e),
        }
    }

    /// Check per module and clean; they must agree. Returns the number of
    /// module files the per-module check elided and the output.
    fn agree(&self) -> (usize, String) {
        let inc = self.check(true);
        let elided = units::last_plan().0;
        let clean = self.check(false);
        assert_eq!(inc, clean, "per-module check differs from a clean one");
        // The plain check (the language server's) agrees too.
        let entry = self.path("src/main.fc");
        let source = std::fs::read_to_string(&entry).unwrap();
        let name = entry.display().to_string();
        units::set_enabled(Some(true));
        let a = format!("{:?}", fastc::check(&source, &name));
        units::set_enabled(Some(false));
        let b = format!("{:?}", fastc::check(&source, &name));
        units::set_enabled(None);
        assert_eq!(a, b, "per-module plain check differs from a clean one");
        (elided, inc)
    }
}

const MAIN: &str = "mod a;\nmod b;\nmod c;\n\nfn main() -> i32 {\n    let x: i32 = a::top(3);\n    return (x + b::helper(2)) % 7;\n}\n";

const A: &str = r#"@requires(x >= 0)
@requires(x <= 100)
@ensures(x >= 0)
pub fn top(x: i32) -> i32 {
    return b::helper(x) + c::twice(x);
}

@noalloc
pub fn quiet(x: i32) -> i32 {
    return b::helper(x);
}

@purity(pure)
pub fn calm(x: u32) -> u32 {
    return b::count(x);
}

@ensures(result == result)
pub fn same(x: i32) -> i32 {
    let p: i32 = c::pick(x, 2, true);
    return p;
}

test "top is small" {
    let t: i32 = top(1);
    @assert(t > 0);
}
"#;

const B: &str = r#"pub struct Counter {
    n: i32,
}

impl Counter {
    fn bump(self: ref(Counter)) -> i32 {
        return self.n + 1;
    }
}

@requires(x >= 0)
@requires(x <= 1000)
pub fn helper(x: i32) -> i32 {
    let c: Counter = Counter { n: x };
    return c.bump();
}

pub fn count(x: u32) -> u32 {
    return x + cast(u32, 1);
}
"#;

const C: &str = r#"pub fn pick[T](a: T, b: T, first: bool) -> T {
    if (first) {
        return a;
    }
    return b;
}

@requires(x >= 0)
@requires(x <= 1000)
pub fn twice(x: i32) -> i32 {
    let f: fn(i32) -> i32 = |y: i32| -> i32 { return y * 2; };
    return f(x);
}
"#;

fn project() -> Project {
    Project::new(&[
        ("src/main.fc", MAIN),
        ("src/a.fc", A),
        ("src/b.fc", B),
        ("src/c.fc", C),
    ])
}

#[test]
fn edits_check_like_a_clean_check() {
    let p = project();
    let (elided, first) = p.agree();
    assert_eq!(elided, 0, "a cold check elides nothing");
    assert!(first.contains("MC003"), "the project has lints: {first}");
    // `a`, `b` and the entry file are recorded; `c` holds a closure.
    assert_eq!(p.agree().0, 3);

    // A body edit re-checks only its module.
    p.edit("src/b.fc", "return self.n + 1;", "return self.n + 2;");
    assert_eq!(p.agree().0, 2);
    assert_eq!(p.agree().0, 3);

    // A body edit that makes a call-graph check fail in another module,
    // whose body is elided: its call edges come from the record.
    p.edit(
        "src/b.fc",
        "    return c.bump();",
        "    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), x);\n    vec::release(addrm(v));\n    return c.bump();",
    );
    let (elided, out) = p.agree();
    assert_eq!(elided, 2, "only `b` changed");
    assert!(out.contains("@noalloc"), "{out}");
    p.write("src/b.fc", B);
    assert!(!p.agree().1.contains("error"));

    p.edit(
        "src/b.fc",
        "return x + cast(u32, 1);",
        "io::println(cstr(\"hi\"));\n    return x;",
    );
    let out = p.agree().1;
    assert!(out.contains("@purity(pure)"), "{out}");
    p.write("src/b.fc", B);
    p.agree();

    // A contract edit re-checks the modules that may call the function.
    p.edit("src/b.fc", "@requires(x <= 1000)", "@requires(x <= 999)");
    assert_eq!(p.agree().0, 0, "`a` and the entry file call into `b`");
    assert_eq!(p.agree().0, 3);

    // An error in an elided module's neighbour, then its fix.
    p.edit("src/a.fc", "return p;", "return true;");
    let out = p.agree().1;
    assert!(out.starts_with("error"), "{out}");
    p.edit("src/a.fc", "return true;", "return p;");
    p.agree();

    // A type changes: every module sees types, so none is elided.
    p.edit("src/b.fc", "    n: i32,", "    n: i32,\n    m: i64,");
    p.edit(
        "src/b.fc",
        "Counter { n: x }",
        "Counter { n: x, m: cast(i64, 0) }",
    );
    assert_eq!(p.agree().0, 0);
    p.agree();

    // A lint appears and disappears in a module whose neighbours stay
    // elided.
    p.edit(
        "src/a.fc",
        "@ensures(result == result)",
        "@ensures(result >= 0)",
    );
    let (elided, out) = p.agree();
    assert_eq!(elided, 1);
    assert!(!out.contains("MC003"), "{out}");
    p.edit(
        "src/a.fc",
        "@ensures(result >= 0)",
        "@ensures(result == result)",
    );
    assert!(p.agree().1.contains("MC003"));

    // The entry file and the closure module.
    p.edit("src/main.fc", "% 7", "% 5");
    assert_eq!(p.agree().0, 2, "`a` and `b`");
    p.edit("src/c.fc", "y * 2", "y * 3");
    p.agree();
    p.edit("src/c.fc", "return f(x);", "return f(x) + undefined_name;");
    assert!(p.agree().1.starts_with("error"));
}

#[test]
fn module_files_are_elided_from_their_records_only() {
    let p = project();
    p.agree();
    p.agree();
    // Deleting the records makes the next check clean again.
    std::fs::remove_dir_all(p.path(".fastc/cache/queries/modules")).unwrap();
    assert_eq!(p.agree().0, 0);
    assert_eq!(p.agree().0, 3);
    // A record that does not parse is a miss.
    for e in std::fs::read_dir(p.path(".fastc/cache/queries/modules")).unwrap() {
        std::fs::write(e.unwrap().path(), "garbage").unwrap();
    }
    assert_eq!(p.agree().0, 0);
}

#[test]
fn nested_module_files_and_mentions() {
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod outer;\nmod other;\n\nfn main() -> i32 {\n    return outer::inner::f(1) + other::g(1);\n}\n",
        ),
        (
            "src/outer.fc",
            "pub mod inner;\n\npub fn h(x: i32) -> i32 {\n    return x;\n}\n",
        ),
        (
            "src/inner.fc",
            "@requires(x >= 0)\n@requires(x <= 10)\npub fn f(x: i32) -> i32 {\n    return x + 1;\n}\n",
        ),
        (
            "src/other.fc",
            "@requires(x >= 0)\n@requires(x <= 10)\npub fn g(x: i32) -> i32 {\n    return outer::inner::f(x);\n}\n",
        ),
    ]);
    p.agree();
    assert_eq!(p.agree().0, 4);
    // `other` and the entry file call `outer::inner::f`: a contract edit
    // there re-checks them.
    p.edit("src/inner.fc", "@requires(x <= 10)", "@requires(x <= 9)");
    assert_eq!(p.agree().0, 1, "only `outer` stays elided");
    // A body edit in `inner` leaves the others elided.
    p.edit("src/inner.fc", "return x + 1;", "return x + 2;");
    assert_eq!(p.agree().0, 3);
    p.edit("src/inner.fc", "return x + 2;", "return x + false;");
    assert!(p.agree().1.starts_with("error"));
}

#[test]
fn a_blanked_parse_keeps_positions() {
    // An error in a module after an elided one points at the same line
    // and column as in a clean check (spans are absolute offsets).
    let p = project();
    p.agree();
    p.edit("src/c.fc", "return f(x);", "return f(x) + 1.5;");
    let out = p.agree().1;
    assert!(out.starts_with("error"), "{out}");
    let _ = Path::new("");
}

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

impl Project {
    /// `fastc prove` of the entry file, module by module with the
    /// project's caches (`incremental`), or clean: no caches, nothing
    /// elided. The report and verdict as JSON.
    fn prove(&self, incremental: bool) -> String {
        let entry = self.path("src/main.fc");
        let source = std::fs::read_to_string(&entry).unwrap();
        let name = entry.display().to_string();
        let req = fastc::prove::ProveRequest {
            cache_root: incremental.then(|| self.dir.path().to_path_buf()),
            ..Default::default()
        };
        units::set_enabled(Some(incremental));
        let out = fastc::prove::prove_source(&source, &name, &req);
        units::set_enabled(None);
        match out {
            Ok(r) => fastc::prove::report_json_with_verdict(&r, &name, None),
            Err(e) => format!("error: {:?}", e),
        }
    }

    /// Prove per module and clean; they must agree. Returns the number of
    /// module files proven from their records, and the report.
    fn prove_agree(&self) -> (usize, String) {
        let inc = self.prove(true);
        let elided = units::last_plan().0;
        let clean = self.prove(false);
        assert_eq!(inc, clean, "per-module proof differs from a clean one");
        (elided, inc)
    }
}

const GROW: &str = r#"@requires(x >= 0)
@requires(x <= 1000)
@ensures(result > x)
pub fn grow(x: i32) -> i32 {
    return x + 1;
}

@requires(x >= 0)
@requires(x <= 10)
pub fn small(x: i32) -> i32 {
    return x * 2;
}
"#;

const USER: &str = r#"@requires(x >= 0)
@requires(x <= 100)
pub fn use_it(x: i32) -> i32 {
    let y: i32 = b::grow(x);
    @assert(y > x);
    return y + b::small(3);
}

@requires(x >= 0)
@requires(x <= 100)
pub fn other(x: i32) -> i32 {
    return b::small(x);
}
"#;

#[test]
fn proofs_from_records_match_clean_proofs() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\n\nfn main() -> i32 {\n    return a::use_it(3) % 7;\n}\n",
        ),
        ("src/a.fc", USER),
        ("src/b.fc", GROW),
    ]);
    let (elided, first) = p.prove_agree();
    assert_eq!(elided, 0);
    // `other` passes an unbounded `x` to `small`: disproved.
    assert!(!first.contains("\"disproved\": 0,"), "{first}");
    assert_eq!(
        p.prove_agree().0,
        3,
        "both modules and the entry file from their records"
    );

    // A body edit in `b`: `a` stays proven from its record.
    p.edit("src/b.fc", "return x * 2;", "return x + x;");
    assert_eq!(p.prove_agree().0, 2);

    // `grow` now assigns its parameter: callers may no longer assume its
    // `@ensures`, so `a`'s `@assert` is not proven any more, although
    // nothing `a` sees through its interface changed. The record of `a`
    // does not hold; the proof runs again without it.
    let before = p.prove(false);
    p.edit(
        "src/b.fc",
        "    return x + 1;",
        "    x = x + 1;\n    return x;",
    );
    let (_, after) = p.prove_agree();
    assert_ne!(before, after, "the edit changes `a`'s verdicts");
    // And back.
    p.edit(
        "src/b.fc",
        "    x = x + 1;\n    return x;",
        "    return x + 1;",
    );
    let (_, back) = p.prove_agree();
    assert_eq!(back, before);

    // A contract edit in `b` re-proves `a`'s calls.
    p.edit("src/b.fc", "@requires(x <= 10)", "@requires(x <= 200)");
    let (elided, out) = p.prove_agree();
    assert_eq!(
        elided, 1,
        "`a` calls `b::small`; the entry file calls only `a`"
    );
    assert!(out.contains("\"disproved\": 0,"), "{out}");
    assert_eq!(p.prove_agree().0, 3);

    // An error, then its fix.
    p.edit("src/a.fc", "return b::small(x);", "return b::small(true);");
    assert!(p.prove_agree().1.starts_with("error"));
    p.edit("src/a.fc", "return b::small(true);", "return b::small(x);");
    p.prove_agree();
}

#[test]
fn proofs_with_panics_never_elide_nothing() {
    // `@panics(never)` is proven over the generated C, which needs every
    // body: no module is proven from its record.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\n\nfn main() -> i32 {\n    return a::use_it(3) % 7;\n}\n",
        ),
        ("src/a.fc", USER),
        (
            "src/b.fc",
            &GROW.replace("pub fn small", "@panics(never)\npub fn small"),
        ),
    ]);
    p.prove_agree();
    assert_eq!(p.prove_agree().0, 0);
}

const LIMIT: &str = r#"@purity(pure)
pub fn limit(x: i32) -> i32 {
    return x + 1;
}

@requires(x >= 0)
@requires(x <= 10)
pub fn small(x: i32) -> i32 {
    return x * 2;
}
"#;

const BOUNDED: &str = r#"@requires(x >= 0)
@requires(x <= 100)
@ensures(result < b::limit(x))
pub fn bounded(x: i32) -> i32 {
    return x;
}
"#;

#[test]
fn a_pure_function_called_in_a_contract_keeps_its_body() {
    // RFC 0023: `a`'s `@ensures` calls `b::limit`, so verification
    // inlines its body. A pure function is never elided and its body is
    // part of `b`'s interface: an edit to it re-proves `a`, and a check
    // with `b` from its record still sees the body.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\n\nfn main() -> i32 {\n    return a::bounded(3) % 7;\n}\n",
        ),
        ("src/a.fc", BOUNDED),
        ("src/b.fc", LIMIT),
    ]);
    // Checks: `b` from its record keeps `limit`'s body.
    p.agree();
    assert_eq!(p.agree().0, 3);
    p.edit("src/a.fc", "return x;", "return x + 0;");
    assert_eq!(p.agree().0, 2);

    // Proofs.
    let (_, first) = p.prove_agree();
    assert!(first.contains("\"disproved\": 0,"), "{first}");
    assert_eq!(p.prove_agree().0, 3);

    // A body edit in `a` only: `b` is proven from its record, and
    // `limit`'s body is still there to inline.
    p.edit("src/a.fc", "return x + 0;", "return x;");
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 2);
    assert!(out.contains("\"disproved\": 0,"), "{out}");

    // `limit`'s body is weakened: `a`'s `@ensures` no longer holds, and
    // `a` is not proven from its record.
    p.edit("src/b.fc", "return x + 1;", "return x;");
    let (_, out) = p.prove_agree();
    assert!(!out.contains("\"disproved\": 0,"), "{out}");
    p.agree();
}
