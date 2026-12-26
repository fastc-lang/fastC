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
fn dependency_paths_cross_inline_modules_without_matching_siblings() {
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod ab;\nfn main() -> i32 { return 0; }\n",
        ),
        (
            "src/a.fc",
            "pub mod inline_group { pub mod leaf; }\n@requires(x >= 0)\npub fn f(x: i32) -> i32 { return x; }\n",
        ),
        ("src/leaf.fc", "pub fn g() -> i32 { return 1; }\n"),
        ("src/ab.fc", "pub fn h() -> i32 { return 2; }\n"),
    ]);
    assert!(!p.agree().1.starts_with("error"));
    assert_eq!(p.agree().0, 4);
    p.edit("src/a.fc", "x >= 0", "x >= 1");
    assert_eq!(p.agree().0, 2, "only the entry and ab stay elided");
    p.edit("src/a.fc", "return x;", "return 1;");
    assert_eq!(p.agree().0, 3, "a body edit leaves the leaf elided");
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
fn qualified_literal_proofs_follow_external_field_edits() {
    if !z3_available() {
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a; mod b; fn main() -> i32 { let p = a::Point { x: 3 }; let q = b::Point { x: -3 }; return p.x + q.x; }",
        ),
        (
            "src/a.fc",
            "type Pos = i32 where self > 0; pub struct Point { x: Pos, }",
        ),
        (
            "src/b.fc",
            "type Neg = i32 where self < 0; pub struct Point { x: Neg, }",
        ),
    ]);
    for sign in [">", ">", "<", "<", ">"] {
        p.write(
            "src/a.fc",
            &format!("type Pos = i32 where self {sign} 0; pub struct Point {{ x: Pos, }}"),
        );
        let (_, report) = p.prove_agree();
        let json: serde_json::Value = serde_json::from_str(&report).expect("proof report");
        let goals = json["obligations"].as_array().unwrap();
        for (goal, status) in [
            ("-3 < 0".to_owned(), "proven"),
            (
                format!("3 {sign} 0"),
                if sign == ">" { "proven" } else { "disproved" },
            ),
        ] {
            assert!(
                goals
                    .iter()
                    .any(|o| o["goal"] == goal && o["status"] == status),
                "{report}"
            );
        }
    }
}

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

// Gates over facts a proven-from-record module must still carry (the
// allocation and termination passes read every body, #295, #294): a
// gate that fails on a clean proof fails the same way when the modules
// are proven from their records, and one that passes keeps passing.

impl Project {
    /// The manifest, replaced.
    fn manifest(&self, text: &str) {
        self.write("fastc.toml", text);
    }

    /// `fastc build` of the entry file, enforcing what a build enforces:
    /// `ok`, or the error.
    fn build(&self) -> String {
        let entry = self.path("src/main.fc");
        let source = std::fs::read_to_string(&entry).unwrap();
        let name = entry.display().to_string();
        let policy = fastc::prove::policy_for(&name, None);
        let cfg = fastc::discharge::DischargeConfig {
            cache_root: Some(self.dir.path().to_path_buf()),
            ..Default::default()
        };
        units::set_enabled(Some(true));
        let out = fastc::compile_project_verified(&source, &name, false, Vec::new(), &cfg, &policy);
        units::set_enabled(None);
        match out {
            Ok(_) => "ok".to_string(),
            Err(e) => format!("error: {:?}", e),
        }
    }
}

/// The verdict of a prove JSON report: whether it passes, and the report.
fn verdict(out: &str) -> (bool, serde_json::Value) {
    let v: serde_json::Value = serde_json::from_str(out).unwrap_or_else(|e| panic!("{e}: {out}"));
    (v["verdict"]["passes"].as_bool().expect("passes"), v)
}

const ALLOC_MAIN: &str =
    "mod a;\nmod b;\n\nfn main() -> i32 {\n    return (a::top(1) + a::spare(2)) % 7;\n}\n";

/// `make` allocates (and can trap when memory runs out); `grow` grows a
/// vector in a loop.
const ALLOC_B: &str = r#"pub fn make(n: i32) -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), n);
    let r: i32 = cast(i32, vec::len(addr(v)));
    vec::release(addrm(v));
    return r;
}

pub fn grow(n: i32) -> i32 {
    let v: Vec[i32] = vec::with_capacity(4, 0);
    let i: i32 = 0;
    while (i < n) {
        vec::push(addrm(v), i);
        i = i + 1;
    }
    let r: i32 = cast(i32, vec::len(addr(v)));
    vec::release(addrm(v));
    return r;
}
"#;

const ALLOC_A: &str = r#"@alloc(none)
pub fn top(x: i32) -> i32 {
    return b::make(x);
}

@alloc(bounded)
pub fn spare(x: i32) -> i32 {
    return b::grow(x);
}
"#;

#[test]
fn alloc_claims_fail_the_same_from_records() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        ("src/main.fc", ALLOC_MAIN),
        ("src/a.fc", ALLOC_A),
        ("src/b.fc", ALLOC_B),
    ]);
    let failing = |out: &str| {
        let (passes, v) = verdict(out);
        assert!(!passes, "{out}");
        let blocking = v["verdict"]["alloc_blocking"].to_string();
        assert!(blocking.contains("a__top"), "{blocking}");
        assert!(blocking.contains("a__spare"), "{blocking}");
        // The out-of-memory traps `b` reaches are listed too.
        let ledger = v["verdict"]["assumptions"].to_string();
        assert!(ledger.contains("\"allocation\""), "{ledger}");
    };
    let (elided, first) = p.prove_agree();
    assert_eq!(elided, 0);
    failing(&first);
    let (elided, again) = p.prove_agree();
    assert_eq!(elided, 3, "every module from its record");
    failing(&again);
    assert!(p.build().contains("@alloc(none)"), "{}", p.build());
    assert!(p.build().contains("@alloc(bounded)"), "{}", p.build());

    // `a` re-proven, `b` from its record: `b`'s recorded calls still
    // allocate.
    p.edit("src/a.fc", "return b::make(x);", "return b::make(x + 0);");
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 2);
    failing(&out);

    // `b` no longer allocates: `a`, from its record, now holds.
    p.edit("src/b.fc", ALLOC_B, "pub fn make(n: i32) -> i32 {\n    return n;\n}\n\npub fn grow(n: i32) -> i32 {\n    let v: Vec[i32] = vec::with_capacity(4, 0);\n    let r: i32 = cast(i32, vec::len(addr(v)));\n    vec::release(addrm(v));\n    return r + n;\n}\n");
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 2, "`a` and the entry file from their records");
    let (passes, _) = verdict(&out);
    assert!(passes, "{out}");
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 3);
    assert!(verdict(&out).0, "{out}");
    assert_eq!(p.build(), "ok");
}

const TERM_MAIN: &str = "mod a;\nmod b;\n\nfn main() -> i32 {\n    return a::top(4) % 7;\n}\n";

/// `spin` has a loop with no measure; `f` is recursive with none.
const TERM_B: &str = r#"pub fn spin(n: i32) -> i32 {
    let i: i32 = 0;
    while (i != n) {
        i = i + 1;
    }
    return i;
}

@terminates
pub fn down(n: i32) -> i32 {
    if (n <= 0) {
        return 0;
    }
    return down(n - 1);
}
"#;

const TERM_A: &str = r#"@terminates
pub fn top(x: i32) -> i32 {
    return b::spin(x) + b::down(x);
}
"#;

#[test]
fn termination_claims_fail_the_same_from_records() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        ("src/main.fc", TERM_MAIN),
        ("src/a.fc", TERM_A),
        ("src/b.fc", TERM_B),
    ]);
    let failing = |out: &str| {
        let (passes, v) = verdict(out);
        assert!(!passes, "{out}");
        let blocking = v["verdict"]["termination_blocking"].to_string();
        assert!(blocking.contains("a__top"), "{blocking}");
        assert!(blocking.contains("b__down"), "{blocking}");
        assert!(v["termination"]["verdicts"].is_array(), "{out}");
    };
    let (_, first) = p.prove_agree();
    failing(&first);
    let (elided, again) = p.prove_agree();
    assert_eq!(elided, 3, "every module from its record");
    failing(&again);
    let built = p.build();
    assert!(built.contains("@terminates"), "{built}");

    // `a` re-proven, `b` from its record: its loop and recursion are
    // still unproven.
    p.edit(
        "src/a.fc",
        "b::spin(x) + b::down(x)",
        "b::down(x) + b::spin(x)",
    );
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 2);
    failing(&out);

    // `b`'s loop gets a measure (a body edit): `a`, from its record, is
    // still kept back by `down`.
    p.edit("src/b.fc", "while (i != n) {", "while (i < n) {");
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 2);
    let (passes, v) = verdict(&out);
    assert!(!passes, "{out}");
    let blocking = v["verdict"]["termination_blocking"].to_string();
    assert!(
        blocking.contains("a__top") && !blocking.contains("spin"),
        "{blocking}"
    );
    // And `down` one (its interface): now everything terminates.
    p.edit(
        "src/b.fc",
        "@terminates\npub fn down",
        "@terminates\n@decreases(n)\npub fn down",
    );
    let (elided, out) = p.prove_agree();
    assert_eq!(
        elided, 1,
        "`a` sees `b`'s interface; the entry file does not"
    );
    assert!(verdict(&out).0, "{out}");
    assert!(verdict(&p.prove_agree().1).0);
    assert_eq!(p.build(), "ok");

    // `b` now calls back into `a`: `top`, from its record, is in a new
    // recursive cycle (with no measure). Its record does not hold, and
    // the proof runs again without records.
    p.edit(
        "src/b.fc",
        "    return down(n - 1);",
        "    return down(n - 1) + a::top(0);",
    );
    let (elided, out) = p.prove_agree();
    assert_eq!(elided, 0, "a record that does not hold is not used");
    let (passes, v) = verdict(&out);
    assert!(!passes, "{out}");
    let verdicts = v["termination"]["verdicts"].to_string();
    assert!(verdicts.contains("\"recursive\":true"), "{verdicts}");
    p.prove_agree();
}

#[test]
fn require_termination_fails_the_same_from_records() {
    // `[verification] require_termination` applies at V3, which never
    // proves from records: the second proof fails as the first.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        ("src/main.fc", TERM_MAIN),
        (
            "src/a.fc",
            "pub fn top(x: i32) -> i32 {\n    return b::spin(x);\n}\n",
        ),
        ("src/b.fc", TERM_B),
    ]);
    p.manifest(
        "[package]\nname = \"queries\"\nversion = \"0.1.0\"\ntype = \"binary\"\n\n\
         [verification]\ndefault = \"V3\"\nrequire_termination = true\n",
    );
    for _ in 0..2 {
        let (_, out) = p.prove_agree();
        let (passes, v) = verdict(&out);
        assert!(!passes, "{out}");
        let blocking = v["verdict"]["termination_blocking"].to_string();
        assert!(blocking.contains("a__top"), "{blocking}");
        assert!(p.build().contains("require_termination"), "{}", p.build());
    }
}

#[test]
fn v3_and_panics_never_fail_the_same_from_records() {
    // A `@verify(V3)` function and a `@panics(never)` claim are decided
    // over every body (the generated C): nothing is proven from a
    // record, and the second proof fails as the first.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\n\nfn main() -> i32 {\n    return (a::top(4) + b::half(3)) % 7;\n}\n",
        ),
        (
            "src/a.fc",
            "@verify(V3)\npub fn top(x: i32) -> i32 {\n    return x + 1;\n}\n",
        ),
        (
            "src/b.fc",
            "@panics(never)\npub fn half(x: i32) -> i32 {\n    return 10 / x;\n}\n",
        ),
    ]);
    for _ in 0..2 {
        let (elided, out) = p.prove_agree();
        assert_eq!(elided, 0);
        let (passes, v) = verdict(&out);
        assert!(!passes, "{out}");
        assert!(
            v["verdict"]["blocking"].to_string().contains("a__top"),
            "{out}"
        );
        assert!(
            v["verdict"]["panics_blocking"]
                .to_string()
                .contains("b__half"),
            "{out}"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn stack_claims_fail_the_same_from_records() {
    // `@stack(<= N)` is checked over the generated C: nothing is proven
    // from a record, and the second proof fails as the first.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\n\nfn main() -> i32 {\n    return a::top(4) % 7;\n}\n",
        ),
        (
            "src/a.fc",
            "@stack(<= 1)\npub fn top(x: i32) -> i32 {\n    return b::deep(x);\n}\n",
        ),
        (
            "src/b.fc",
            "pub fn deep(x: i32) -> i32 {\n    if (x <= 0) {\n        return 0;\n    }\n    return deep(x - 1);\n}\n",
        ),
    ]);
    for _ in 0..2 {
        let (elided, out) = p.prove_agree();
        assert_eq!(elided, 0);
        assert!(out.starts_with("error") && out.contains("@stack"), "{out}");
    }
}

#[test]
fn claims_that_hold_keep_holding_from_records() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        ("src/main.fc", TERM_MAIN),
        (
            "src/a.fc",
            "@requires(x >= 0)\n@requires(x <= 100)\n@terminates\n@alloc(none)\npub fn top(x: i32) -> i32 {\n    return b::count(x);\n}\n",
        ),
        (
            "src/b.fc",
            "@requires(n >= 0)\n@requires(n <= 100)\npub fn count(n: i32) -> i32 {\n    let i: i32 = 0;\n    while (i < n) {\n        i = i + 1;\n    }\n    return i;\n}\n",
        ),
    ]);
    let (_, first) = p.prove_agree();
    assert!(verdict(&first).0, "{first}");
    assert!(first.contains("\"disproved\": 0,"), "{first}");
    let (elided, again) = p.prove_agree();
    assert_eq!(elided, 3);
    assert!(verdict(&again).0, "{again}");
    assert_eq!(again, first);
    assert_eq!(p.build(), "ok");
}

#[test]
fn length_accessor_survives_caller_edits_and_invalidates_on_body_change() {
    if !z3_available() {
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\nfn main() -> i32 { return 0; }\n",
        ),
        (
            "src/a.fc",
            "pub fn size(v: ref(Vec[i32])) -> usize { return (deref(v)).len; }\npub fn other() -> i32 { return 1; }\n",
        ),
        (
            "src/b.fc",
            "use a::size;\n@requires((deref(v)).len > 0)\n@ensures(result > 0)\npub fn caller(v: ref(Vec[i32])) -> usize { return size(v); }\n",
        ),
    ]);
    let (_, first) = p.prove_agree();
    assert!(first.contains("\"meets_v3\": true"), "{first}");
    p.edit("src/b.fc", "len > 0", "len > 1");
    let (hits, edited) = p.prove_agree();
    assert!(
        hits > 0 && edited.contains("\"meets_v3\": true"),
        "{edited}"
    );
    p.edit("src/a.fc", "(deref(v)).len", "0");
    let (_, changed) = p.prove_agree();
    assert!(changed.contains("\"meets_v3\": false"), "{changed}");
    assert!(
        changed
            .lines()
            .any(|line| line.contains("\"clause\": \"ensures\"")
                && line.contains("\"runtime_check\": true")),
        "{changed}"
    );
    assert_eq!(p.prove_agree().1, changed);
    p.edit("src/a.fc", "return 0;", "return (deref(v)).len;");
    assert_eq!(p.prove_agree().1, edited);
}

#[test]
fn resident_proof_replaces_decoded_caller_after_effect_change() {
    if !z3_available() {
        return;
    }
    // Memoization is process-wide. Isolate it from the CLI-mode tests.
    const CHILD: &str = "FASTC_TEST_RESIDENT_EFFECTS";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "resident_proof_replaces_decoded_caller_after_effect_change",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    fastc::db::memo::enable();
    // Keep the caller's source offsets unchanged across replacements.
    let write = "if s.len > 0 { at(s, 0) = 1; }";
    let read = format!("{:<width$}", "discard(s);", width = write.len());
    let helper = format!("pub fn touch(s: slice(u8)) {{ {read} }}\n");
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\nfn main() -> i32 { return 0; }\n",
        ),
        ("src/a.fc", &helper),
        (
            "src/b.fc",
            "use a::touch;
@requires(s.len > 0)
@requires(at(s, 0) == 7)
@ensures(result == 7)
pub fn caller(s: slice(u8)) -> i32 {
    touch(s);
    return cast(i32, at(s, 0));
}
",
        ),
    ]);
    let before = p.prove(true);
    assert_eq!(p.prove_agree(), (3, before.clone()));
    for (from, to) in [(read.as_str(), write), (write, read.as_str())] {
        p.edit("src/a.fc", from, to);
        let (_, after) = p.prove_agree();
        assert_eq!(after == before, to == read);
        let (hits, warm) = p.prove_agree();
        assert_eq!(warm, after);
        assert_eq!(hits, 3, "the refreshed caller must be reusable");
    }
}

#[test]
fn cached_slice_proofs_follow_direct_and_transitive_writes() {
    if !z3_available() {
        return;
    }
    for indirect in [false, true] {
        let (import, callee) = if indirect {
            ("b::relay", "relay")
        } else {
            ("a::peek", "peek")
        };
        let caller = format!(
            "use {import};
@requires(s.len > 0)
@requires(at(s, 0) == 7)
@ensures(result == 7)
pub fn caller(s: slice(u8)) -> i32 {{
    discard({callee}(s));
    return cast(i32, at(s, 0));
}}
"
        );
        let p = Project::new(&[
            (
                "src/main.fc",
                "mod a;\nmod b;\nmod c;\nfn main() -> i32 { return 0; }\n",
            ),
            (
                "src/a.fc",
                "pub fn peek(s: slice(u8)) -> i32 {\n    return 0;\n}\n",
            ),
            (
                "src/b.fc",
                "use a::peek;\npub fn relay(s: slice(u8)) -> i32 { return peek(s); }\n",
            ),
            ("src/c.fc", &caller),
        ]);
        let (_, first) = p.prove_agree();
        assert!(first.contains("\"meets_v3\": true"), "{first}");
        let write = "if s.len > 0 { at(s, 0) = 1; }\n    return 0;";
        p.edit("src/a.fc", "return 0;", write);
        let (_, changed) = p.prove_agree();
        assert!(
            changed.lines().any(|line| {
                line.contains("\"function\": \"c__caller\"")
                    && line.contains("\"runtime_check\": true")
            }),
            "{changed}"
        );
        assert_eq!(p.prove_agree().1, changed);
        p.edit("src/c.fc", "result == 7", "result == 8");
        assert!(p.prove_agree().1.contains("\"meets_v3\": false"));
        p.edit("src/c.fc", "result == 8", "result == 7");
        assert_eq!(p.prove_agree().1, changed);
        p.edit("src/a.fc", write, "return 0;");
        assert_eq!(p.prove_agree().1, first);
    }
}

#[test]
fn blank_callee_retains_parameter_mutation_after_spec_inlining() {
    if !z3_available() {
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\npred four(x: i32) = x == 4;\n@ensures(four(result))\nfn main() -> i32 {\n    return a::reset(5);\n}\n",
        ),
        (
            "src/a.fc",
            "@ensures(result == x)\npub fn reset(x: i32) -> i32 {\n    x = 0;\n    return x;\n}\n",
        ),
    ]);
    let (_, first) = p.prove_agree();
    assert!(first.contains("\"meets_v3\": false"), "{first}");
    p.edit("src/main.fc", "reset(5)", "reset(4)");
    let (elided, wrong) = p.prove_agree();
    assert_eq!(elided, 1);
    assert!(wrong.contains("\"meets_v3\": false"), "{wrong}");
    // The callee returns zero. Its postcondition compares against the
    // reassigned x, so it cannot imply four(result) for this call.
    assert!(
        wrong.lines().any(|line| {
            line.contains("\"function\": \"main\"") && line.contains("\"runtime_check\": true")
        }),
        "{wrong}"
    );
    assert_eq!(p.prove_agree().1, wrong);
    p.edit("src/main.fc", "reset(4)", "reset(5)");
    assert_eq!(p.prove_agree().1, first);
}

#[test]
fn blank_callee_keeps_its_contract_when_the_caller_changes() {
    if !z3_available() {
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\n@ensures(result == 4)\nfn main() -> i32 {\n    return a::id(4);\n}\n",
        ),
        (
            "src/a.fc",
            "@requires(x >= 0)\n@ensures(result == x)\npub fn id(x: i32) -> i32 {\n    return x;\n}\n",
        ),
    ]);
    let (_, first) = p.prove_agree();
    assert!(first.contains("\"meets_v3\": true"), "{first}");
    p.edit("src/main.fc", "id(4)", "id(5)");
    let (elided, wrong) = p.prove_agree();
    assert_eq!(elided, 1);
    // Call results cannot be replayed here. Preserve the solver evidence
    // and the caller's runtime check rather than claiming a concrete run.
    assert!(wrong.contains("\"meets_v3\": false"), "{wrong}");
    assert!(
        wrong.lines().any(|line| {
            line.contains("\"function\": \"main\"")
                && line.contains("\"runtime_check\": true")
                && line.contains("\"solver_model\": {\"result\":5}")
        }),
        "{wrong}"
    );
    p.edit("src/main.fc", "id(5)", "id(4)");
    assert_eq!(p.prove_agree().1, first);
}

#[test]
fn generic_instances_of_records_are_proven() {
    // `pick` is generic: its specialisation is asked for by `use_pick`'s
    // body only. With `a` proven from its record (its body blank), the
    // specialisation is still made, proven and reported.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\n\nfn main() -> i32 {\n    return a::use_pick(4) % 7;\n}\n",
        ),
        (
            "src/a.fc",
            "@ensures(result == a)\nfn pick[T](a: T, b: T) -> T {\n    return a;\n}\n\npub fn use_pick(x: i32) -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), x);\n    vec::release(addrm(v));\n    return pick(x, 3);\n}\n",
        ),
    ]);
    let (_, first) = p.prove_agree();
    assert!(first.contains("pick_i32"), "{first}");
    let (elided, again) = p.prove_agree();
    assert_eq!(elided, 2);
    assert_eq!(again, first);
}

#[test]
fn generic_enum_instances_of_records_are_proven() {
    // `Maybe[T]` is a generic enum. Its instances and `keep`'s
    // specialisations at `i64` and at `Maybe[bool]` (an instance as a type
    // argument, recorded by its path `a::Maybe[bool]`) are asked for by
    // `use_keep`'s body only: with `a` proven from its record (its body
    // blank), they are still made, and the proof agrees with a clean one.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\n\nfn main() -> i32 {\n    return a::use_keep(4) % 7;\n}\n",
        ),
        (
            "src/a.fc",
            "pub enum Maybe[T] {\n    Nothing,\n    Just(T),\n}\n\n@ensures(is(result, Maybe_Just))\nfn keep[T](x: T) -> Maybe[T] {\n    return Maybe_Just(x);\n}\n\npub fn use_keep(x: i32) -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), x);\n    vec::release(addrm(v));\n    let m: Maybe[i64] = keep(cast(i64, 2));\n    let n: Maybe[bool] = Maybe_Nothing;\n    if (is(n, Maybe_Just)) {\n        return 0;\n    }\n    let w: Maybe[Maybe[bool]] = keep(Maybe_Just(true));\n    if (!is(w, Maybe_Just)) {\n        return 1;\n    }\n    match m {\n        Maybe_Just(k) => {\n            return cast(i32, k) + x;\n        }\n        Maybe_Nothing => {\n            return x;\n        }\n    }\n}\n",
        ),
    ]);
    let (_, first) = p.prove_agree();
    assert!(first.contains("keep_i64"), "{first}");
    assert!(first.contains("a__keep_a__Maybe_bool"), "{first}");

    let (elided, again) = p.prove_agree();
    assert_eq!(elided, 2, "{again}");
    assert_eq!(again, first);
    assert_eq!(p.build(), "ok");
}
