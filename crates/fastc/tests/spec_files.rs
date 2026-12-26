//! Spec files (`specs/*.fcs`) and `@implements` (#24), and the
//! spec-change approval gate (`specs.lock`, `fastc spec`, #62).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use miette::Diagnostic;
use tempfile::TempDir;

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

const MANIFEST: &str = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n";

/// A project with `files` (paths relative to the root) and a fastc.toml.
fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fastc.toml"), MANIFEST).unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn write(dir: &Path, rel: &str, text: &str) {
    std::fs::write(dir.join(rel), text).unwrap();
}

#[test]
fn specifications_cannot_take_the_prelude_slot() {
    use fastc::diag::files::{PRELUDE_BASE, SourceFiles};
    let dir = project(&[("specs/math.fcs", "")]);
    let mut files = SourceFiles::default();
    files.add(PRELUDE_BASE - 4096, "last.fc", "");
    let error = fastc::specfile::SpecSet::load(dir.path(), &mut files).unwrap_err();
    assert!(error.to_string().contains("source span range"), "{error}");
    assert_eq!(files.iter().count(), 1);
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

/// Run `fastc args...` in `dir` with a private cache and no terminal.
fn fastc(dir: &Path, args: &[&str]) -> Output {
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

/// `fastc::check` on the project's entry file.
fn check(dir: &Path) -> Result<(), fastc::diag::CompileError> {
    let path = dir.join("src/main.fc");
    let source = std::fs::read_to_string(&path).unwrap();
    fastc::check(&source, &path.display().to_string())
}

/// Every message of an error, with its help, one block each, and paths
/// made relative so snapshots are stable.
fn render(e: &fastc::diag::CompileError, dir: &Path) -> String {
    let parts: Vec<&fastc::diag::CompileError> = match e {
        fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
        other => vec![other],
    };
    parts
        .iter()
        .map(|e| {
            let help = e.help().map(|h| h.to_string()).unwrap_or_default();
            format!("{}\nhelp: {}", e, help)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
        .replace(&dir.display().to_string(), "<project>")
}

const MATH_FCS: &str = r#"// The math spec.

/// `x` limited to `[lo, hi]`.
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@ensures(((x >= lo) && (x <= hi)) == (result == x))
spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;

/// A positive number.
type Pos = i32 where self > 0;

@ensures(result >= x)
spec fn grow(x: Pos) -> Pos;
"#;

const CLAMP_A: &str = r#"@implements(math::clamp)
fn clamp_a(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}
"#;

const IMPLS_FC: &str = r#"@implements(math::clamp)
@ensures(result <= hi)
pub fn clamp_b(x: i32, lo: i32, hi: i32) -> i32 {
    if (x > hi) {
        return hi;
    }
    if (x < lo) {
        return lo;
    }
    return x;
}

@implements(math::grow)
pub fn grow(x: i32) -> i32 {
    if (x < 1000) {
        return (x + 1);
    }
    return x;
}
"#;

fn main_with(clamp_a: &str) -> String {
    format!(
        "mod impls;\n\n{}\nfn main() -> i32 {{\n    return (clamp_a(5, 0, 10) - impls::clamp_b(5, 0, 10));\n}}\n",
        clamp_a
    )
}

/// The two-implementation project used by most tests.
fn math_project() -> TempDir {
    project(&[
        ("specs/math.fcs", MATH_FCS),
        ("src/main.fc", &main_with(CLAMP_A)),
        ("src/impls.fc", IMPLS_FC),
    ])
}

// ---- parsing and formatting ---------------------------------------------

#[test]
fn spec_files_round_trip_through_fmt() {
    let formatted = fastc::fmt::format_spec(MATH_FCS, "math.fcs").expect("format");
    assert_eq!(formatted, MATH_FCS, "canonical spec file changed by fmt");
    assert!(fastc::fmt::check_formatted(MATH_FCS, "specs/math.fcs").unwrap());

    // Messy layout is normalized, comments and doc comments are kept, and
    // the result is a fixed point.
    let messy = "// header\n/// doc\n@ensures( result >= x )   @requires(x>0)\n\
                 spec fn f( x : i32 ) -> i32 ;\ntype T = u8 where self<10;\n";
    let once = fastc::fmt::format_spec(messy, "m.fcs").unwrap();
    assert_eq!(
        once,
        "// header\n/// doc\n@ensures(result >= x)\n@requires(x > 0)\nspec fn f(x: i32) -> i32;\n\n\
         type T = u8 where self < 10;\n"
    );
    assert_eq!(fastc::fmt::format_spec(&once, "m.fcs").unwrap(), once);
    // `@verify` on a spec survives.
    let v = "@verify(V3)\n@ensures(result >= 0)\nspec fn g(x: u8) -> i32;\n";
    assert_eq!(fastc::fmt::format_spec(v, "v.fcs").unwrap(), v);
}

#[test]
fn fmt_keeps_verify_and_implements_on_functions() {
    // `fastc fmt` used to drop `@verify(..)`, silently lowering the level.
    let src = "@implements(math::clamp)\n@requires(x > 0)\n@verify(V3)\nfn f(x: i32, lo: i32, hi: i32) -> i32 {\n    return x;\n}\n";
    let out = fastc::format(src, "f.fc").unwrap();
    assert_eq!(out, src);
    let reordered = "@verify(V3) @implements(a::b) fn f(x: i32) -> i32 { return x; }\n";
    let out = fastc::format(reordered, "f.fc").unwrap();
    assert!(
        out.contains("@verify(V3)\n@implements(a::b)\nfn f"),
        "{}",
        out
    );
}

#[test]
fn spec_file_syntax_errors() {
    let cases = [
        (
            "use io::println;\nspec fn f(x: i32) -> i32;\n",
            "spec files cannot import",
        ),
        ("mod other;\n", "spec files cannot import"),
        (
            "spec fn f(x: i32) -> i32 { return x; }\n",
            "a spec fn has no body",
        ),
        (
            "fn f(x: i32) -> i32 { return x; }\n",
            "expected `spec fn` in a spec file",
        ),
        (
            "struct S { x: i32, }\n",
            "expected `spec fn`, `type`, `const` or `pred`",
        ),
        ("spec fn f[T](x: T) -> T;\n", "a spec fn cannot be generic"),
        (
            "@implements(a::b)\nspec fn f(x: i32) -> i32;\n",
            "'@implements' is not allowed on a spec fn",
        ),
        (
            "@panics(always)\nspec fn f(x: i32) -> i32;\n",
            "only '@requires', '@ensures', '@example', '@panics(never)', '@validator' and \
             '@verify' may annotate a spec fn",
        ),
        (
            "@pure\nspec fn f(x: i32) -> i32;\n",
            "only '@requires', '@ensures', '@example', '@panics(never)', '@validator' and \
             '@verify' may annotate a spec fn",
        ),
    ];
    for (src, want) in cases {
        let err = fastc::specfile::parse(src, "s.fcs").expect_err(src);
        assert!(err.to_string().contains(want), "{}: {}", src, err);
    }
}

#[test]
fn a_spec_importing_or_naming_src_is_rejected() {
    // An import is a parse error...
    let p = project(&[
        (
            "specs/a.fcs",
            "use helpers::Point;\nspec fn f(x: i32) -> i32;\n",
        ),
        (
            "src/main.fc",
            "@implements(a::f)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return f(0); }\n",
        ),
    ]);
    let e = check(p.path()).unwrap_err();
    assert!(
        render(&e, p.path()).contains("spec files cannot import"),
        "{}",
        render(&e, p.path())
    );
    // ...and so is a type the spec file does not declare (it would come
    // from src/).
    let p = project(&[
        ("specs/a.fcs", "spec fn f(p: ref(Point)) -> i32;\n"),
        (
            "src/main.fc",
            "struct Point { x: i32, }\n@implements(a::f)\nfn f(p: ref(Point)) -> i32 { return p.x; }\nfn main() -> i32 { return 0; }\n",
        ),
    ]);
    let e = check(p.path()).unwrap_err();
    let r = render(&e, p.path());
    assert!(
        r.contains("`Point` is not a type declared in this spec file"),
        "{}",
        r
    );
    assert!(r.contains("specs cannot depend on src/"), "{}", r);
    assert_eq!(e.file(), Some("specs/a.fcs"), "{:?}", e);
}

// ---- binding --------------------------------------------------------------

#[test]
fn two_implementations_of_one_spec_both_verify() {
    let p = math_project();
    check(p.path()).expect("binds and checks");

    let entry = p.path().join("src/main.fc");
    let source = read(p.path(), "src/main.fc");
    let bindings = fastc::spec_bindings(&source, &entry.display().to_string()).unwrap();
    let pairs: Vec<(String, String, String)> = bindings
        .iter()
        .map(|b| (b.function.clone(), b.spec.clone(), b.spec_file.clone()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (
                "clamp_a".into(),
                "math::clamp".into(),
                "specs/math.fcs".into()
            ),
            (
                "impls::clamp_b".into(),
                "math::clamp".into(),
                "specs/math.fcs".into()
            ),
            (
                "impls::grow".into(),
                "math::grow".into(),
                "specs/math.fcs".into()
            ),
        ]
    );

    // The spec's clauses are the implementations' contracts, the refined
    // alias included (`x > 0` in, `result > 0` out), spec clauses first.
    let file = fastc::parse_with_modules(&source, &entry.display().to_string()).unwrap();
    let ens = |f: &fastc::ast::FnDecl| -> Vec<String> {
        f.ensures.iter().map(fastc::fmt::expr_to_source).collect()
    };
    let req = |f: &fastc::ast::FnDecl| -> Vec<String> {
        f.requires.iter().map(fastc::fmt::expr_to_source).collect()
    };
    let mut fns = Vec::new();
    for item in &file.items {
        match item {
            fastc::ast::Item::Fn(f) => fns.push(f.clone()),
            fastc::ast::Item::Mod(m) => {
                for i in m.body.as_deref().unwrap_or(&[]) {
                    if let fastc::ast::Item::Fn(f) = i {
                        fns.push(f.clone());
                    }
                }
            }
            _ => {}
        }
    }
    let get = |n: &str| fns.iter().find(|f| f.name == n).unwrap().clone();
    assert_eq!(req(&get("clamp_a")), vec!["lo <= hi"]);
    assert_eq!(
        ens(&get("clamp_b")),
        vec![
            "(result >= lo) && (result <= hi)",
            "((x >= lo) && (x <= hi)) == (result == x)",
            "result <= hi"
        ]
    );
    assert_eq!(req(&get("grow")), vec!["x > 0"]);
    assert_eq!(ens(&get("grow")), vec!["result >= x", "result > 0"]);

    if !z3() {
        eprintln!("skipping the V3 proof: z3 not on PATH");
        return;
    }
    let o = fastc(p.path(), &["prove", "--level", "V3"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(p.path(), &["spec", "check", "--level", "V3", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    let impls = &v["specs"][0]["implementations"];
    assert_eq!(v["specs"][0]["name"], "math::clamp");
    assert_eq!(impls.as_array().unwrap().len(), 2, "{}", v);
    for i in impls.as_array().unwrap() {
        assert_eq!(i["status"], "proven", "{}", v);
        assert_eq!(i["level"], "V3");
    }
}

#[test]
fn the_spec_contract_is_checked_at_runtime_when_unproven() {
    // At V1 nothing is proven: the spec's clauses become runtime checks in
    // each implementation.
    let p = math_project();
    let entry = p.path().join("src/main.fc");
    let (c, _, _) = fastc::compile_verified(
        &read(p.path(), "src/main.fc"),
        &entry.display().to_string(),
        false,
        fastc::P10Config::standard(),
        &fastc::discharge::DischargeConfig {
            enable: false,
            ..Default::default()
        },
        &fastc::verify::VerifyPolicy {
            level: fastc::verify::VerifyLevel::V1,
            allow_unknown: false,
            allow_runtime_checks: false,
            require_termination: false,
        },
    )
    .expect("compiles");
    assert!(
        c.contains("@requires(lo <= hi) in clamp_a"),
        "spec @requires missing from the C"
    );
    assert!(
        c.contains("@ensures(((x >= lo) && (x <= hi)) == (result == x)) in impls::clamp_b"),
        "spec @ensures missing from the C"
    );
}

#[test]
fn signature_mismatches_are_errors() {
    let cases = [
        (
            "count",
            "@implements(math::clamp)\nfn clamp_a(x: i32, lo: i32) -> i32 { return x; }\n",
        ),
        (
            "name",
            "@implements(math::clamp)\nfn clamp_a(v: i32, lo: i32, hi: i32) -> i32 { return v; }\n",
        ),
        (
            "param_type",
            "@implements(math::clamp)\nfn clamp_a(x: i64, lo: i32, hi: i32) -> i32 { return lo; }\n",
        ),
        (
            "return_type",
            "@implements(math::clamp)\nfn clamp_a(x: i32, lo: i32, hi: i32) -> i64 { return cast(i64, x); }\n",
        ),
        (
            "refined_alias_needs_base_type",
            "@implements(math::grow)\nfn clamp_a(x: u8) -> i32 { return 1; }\n",
        ),
    ];
    let mut out = String::new();
    for (name, imp) in cases {
        let p = project(&[
            ("specs/math.fcs", MATH_FCS),
            (
                "src/main.fc",
                &format!("{}fn main() -> i32 {{ return 0; }}\n", imp),
            ),
        ]);
        let e = check(p.path()).expect_err(name);
        assert!(
            matches!(e, fastc::diag::CompileError::Type { .. }),
            "{}: {:?}",
            name,
            e
        );
        out.push_str(&format!("== {}\n{}\n\n", name, render(&e, p.path())));
    }
    insta::assert_snapshot!("signature_mismatches", out);
}

#[test]
fn unknown_specs_and_misplaced_implements_are_errors() {
    // Unknown spec, with the known ones in the hint.
    let p = project(&[
        ("specs/math.fcs", MATH_FCS),
        (
            "src/main.fc",
            "@implements(math::clmap)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n",
        ),
    ]);
    let r = render(&check(p.path()).unwrap_err(), p.path());
    assert!(r.contains("unknown spec `math::clmap`"), "{}", r);
    assert!(r.contains("known specs: math::clamp, math::grow"), "{}", r);

    // Outside a project there are no specs.
    let src = "@implements(math::clamp)\nfn f(x: i32, lo: i32, hi: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loose.fc");
    let r = render(
        &fastc::check(src, &path.display().to_string()).unwrap_err(),
        dir.path(),
    );
    assert!(r.contains("not in a project"), "{}", r);

    // Only free functions implement specs; one spec per function; a path.
    let p = project(&[
        ("specs/math.fcs", MATH_FCS),
        (
            "src/main.fc",
            "struct S { v: i32, }\nimpl S {\n    @implements(math::clamp)\n    fn clamp(self: ref(Self), x: i32, lo: i32, hi: i32) -> i32 { return x; }\n}\nfn main() -> i32 { return 0; }\n",
        ),
    ]);
    let r = render(&check(p.path()).unwrap_err(), p.path());
    assert!(r.contains("only allowed on free functions"), "{}", r);
    for (src, want) in [
        (
            "@implements(math::clamp)\n@implements(math::grow)\nfn f(x: i32) -> i32 { return x; }\n",
            "duplicate '@implements'",
        ),
        (
            "@implements(clamp)\nfn f(x: i32) -> i32 { return x; }\n",
            "needs the spec file's module",
        ),
    ] {
        let e = fastc::parse(src, "x.fc").unwrap_err();
        assert!(e.to_string().contains(want), "{}", e);
    }
}

#[test]
fn an_implementation_weaker_than_its_spec_is_rejected() {
    // A @requires the spec does not imply would reject inputs the spec
    // accepts: a binding error, whatever the body does.
    let strengthened = CLAMP_A.replace(
        "@implements(math::clamp)\n",
        "@implements(math::clamp)\n@requires(x > 0)\n",
    );
    let p = project(&[
        ("specs/math.fcs", MATH_FCS),
        ("src/main.fc", &main_with(&strengthened)),
        ("src/impls.fc", IMPLS_FC),
    ]);
    let e = check(p.path()).unwrap_err();
    let r = render(&e, p.path());
    assert!(
        r.contains("`clamp_a` strengthens the precondition of spec `math::clamp`"),
        "{}",
        r
    );
    assert!(matches!(e, fastc::diag::CompileError::Verification { .. }));

    // A @requires that only restates the spec's is fine (with Z3, also one
    // written differently).
    let restated = CLAMP_A.replace(
        "@implements(math::clamp)\n",
        "@implements(math::clamp)\n@requires(lo <= hi)\n",
    );
    let p = project(&[
        ("specs/math.fcs", MATH_FCS),
        ("src/main.fc", &main_with(&restated)),
        ("src/impls.fc", IMPLS_FC),
    ]);
    check(p.path()).expect("a restated @requires is allowed");
    if z3() {
        let rewritten = CLAMP_A.replace(
            "@implements(math::clamp)\n",
            "@implements(math::clamp)\n@requires(hi >= lo)\n",
        );
        write(p.path(), "src/main.fc", &main_with(&rewritten));
        check(p.path()).expect("Z3 shows `hi >= lo` follows from the spec");
    }

    if !z3() {
        eprintln!("skipping the proof part: z3 not on PATH");
        return;
    }
    // A body that does not meet the spec's @ensures is disproved, and
    // `fastc spec check` fails on it.
    let wrong = CLAMP_A.replace("        return hi;\n", "        return (hi + 1);\n");
    write(p.path(), "src/main.fc", &main_with(&wrong));
    let o = fastc(p.path(), &["prove", "--function", "clamp_a"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("DISPROVED"), "{}", text(&o));
    fastc(p.path(), &["spec", "approve", "--yes"]);
    let o = fastc(p.path(), &["spec", "check", "--json"]);
    assert!(!o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let clamp = &v["specs"][0];
    let a = clamp["implementations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["function"] == "clamp_a")
        .unwrap();
    assert_eq!(a["status"], "failing", "{}", v);
    assert_eq!(a["blocking"][0]["status"], "disproved", "{}", v);
}

#[test]
fn spec_verify_level_raises_every_implementation() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // The spec demands V3; the implementation's @ensures can't be proven
    // (a loop without an invariant), so even a V2 build fails.
    let p = project(&[
        (
            "specs/s.fcs",
            "@verify(V3)\n@requires(n >= 0)\n@ensures(result == n)\nspec fn count(n: i32) -> i32;\n",
        ),
        (
            "src/main.fc",
            "@implements(s::count)\nfn count(n: i32) -> i32 {\n    let i: i32 = 0;\n    let c: i32 = 0;\n    while (i < n) {\n        c = (c + 1);\n        i = (i + 1);\n    }\n    return c;\n}\nfn main() -> i32 { return count(3); }\n",
        ),
    ]);
    let o = fastc(p.path(), &["prove", "--level", "V2"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("[V3]"), "{}", text(&o));
}

// ---- the approval gate ------------------------------------------------------

/// A math project with its specs approved.
fn approved_project() -> TempDir {
    let p = math_project();
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    p
}

#[test]
fn draft_specs_are_reported_but_never_bound_or_approved() {
    let p = approved_project();
    let root = p.path();
    let lock = read(root, "specs.lock");
    std::fs::create_dir_all(root.join("spec-drafts/ui")).unwrap();
    write(
        root,
        "spec-drafts/ui/layout.fcs",
        "pred valid(n: i32) = n > 0; @requires(valid(n)) spec fn width(n: i32) -> i32;",
    );
    write(root, "spec-drafts/broken.fcs", "spec fn unfinished(");
    write(root, "spec-drafts/notes.txt", "not a spec");
    let o = fastc(root, &["spec", "check", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["passes"], true);
    let drafts = v["drafts"].as_array().unwrap();
    assert_eq!(drafts.len(), 2);
    assert_eq!(drafts[0]["path"], "spec-drafts/broken.fcs");
    assert!(drafts[0]["error"].is_string());
    assert_eq!(drafts[1]["path"], "spec-drafts/ui/layout.fcs");
    assert_eq!(drafts[1]["functions"], serde_json::json!(["width"]));
    assert!(drafts[1]["error"].is_null());
    let o = fastc(root, &["spec", "check"]);
    assert!(
        o.status.success() && text(&o).contains("spec-drafts/ui/layout.fcs"),
        "{}",
        text(&o)
    );
    let o = fastc(root, &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(read(root, "specs.lock"), lock);
    let active = fastc::specfile::SpecSet::load_detached(root).unwrap();
    assert!(
        active
            .find(&["ui".into(), "layout".into(), "width".into()])
            .is_none()
    );
    std::fs::create_dir_all(root.join("specs/ui")).unwrap();
    std::fs::rename(
        root.join("spec-drafts/ui/layout.fcs"),
        root.join("specs/ui/layout.fcs"),
    )
    .unwrap();
    assert!(!gate(root).passes(&Default::default()));
    assert!(!fastc(root, &["build"]).status.success());
    assert_eq!(read(root, "specs.lock"), lock);
}

fn gate(dir: &Path) -> fastc::specgate::GateReport {
    let specs = fastc::specfile::SpecSet::load_detached(dir).unwrap();
    fastc::specgate::check(dir, &specs, true).unwrap()
}

fn states(r: &fastc::specgate::GateReport) -> Vec<(String, &'static str)> {
    r.items
        .iter()
        .map(|i| (i.name.clone(), i.state.as_str()))
        .collect()
}

#[test]
fn approve_writes_a_lock_and_the_gate_passes() {
    let p = math_project();
    // No lock: nothing is approved, and that fails by default.
    let r = gate(p.path());
    assert!(!r.lock_found);
    assert!(states(&r).iter().all(|(_, s)| *s == "unlocked"));
    assert!(!r.passes(&Default::default()));
    let o = fastc(p.path(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("spec changes need approval"),
        "{}",
        text(&o)
    );

    // Approval needs a person at a terminal...
    let o = fastc(p.path(), &["spec", "approve"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("spec approval is a human step: run it in a terminal"));
    // The refusal names no flag that would get a script further.
    for flag in ["--yes", "--key", "--as"] {
        assert!(!text(&o).contains(flag), "{flag}: {}", text(&o));
    }
    assert!(!p.path().join("specs.lock").exists());
    // ...or an explicit --yes.
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let lock = read(p.path(), "specs.lock");
    assert!(lock.contains("name = \"math::clamp\""), "{}", lock);
    assert!(lock.contains("Coding agents must never run"), "{}", lock);
    let parsed = fastc::specgate::Lock::parse(&lock).unwrap();
    assert_eq!(parsed.render(), lock, "the lock renders deterministically");
    assert_eq!(parsed.entries.len(), 3);

    let r = gate(p.path());
    assert!(
        states(&r).iter().all(|(_, s)| *s == "approved"),
        "{:?}",
        states(&r)
    );
    assert!(r.passes(&Default::default()));
    let o = fastc(p.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(text(&o).contains("Nothing to approve"), "{}", text(&o));
}

#[test]
fn a_weakened_spec_is_caught() {
    let p = approved_project();
    let weakened = MATH_FCS.replace(
        "@ensures((result >= lo) && (result <= hi))",
        "@ensures(result >= lo)",
    );
    write(p.path(), "specs/math.fcs", &weakened);
    let r = gate(p.path());
    let clamp = r.items.iter().find(|i| i.name == "math::clamp").unwrap();
    assert_eq!(clamp.state, fastc::specgate::State::Weakened);
    assert_eq!(clamp.findings.len(), 1, "{:?}", clamp.findings);
    assert_eq!(clamp.findings[0].clause, "(result >= lo) && (result <= hi)");
    if z3() {
        assert_eq!(clamp.findings[0].method, fastc::spec_diff::Method::Smt);
        assert!(clamp.findings[0].counterexample.is_some());
    }
    // The build refuses; so does `fastc spec check`.
    let o = fastc(p.path(), &["build"]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("spec changes need approval"),
        "{}",
        text(&o)
    );
    assert!(text(&o).contains("math::clamp"), "{}", text(&o));
    let o = fastc(p.path(), &["spec", "check", "--json"]);
    assert!(!o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["gate"]["passes"], false);
    let item = v["gate"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "math::clamp")
        .unwrap();
    assert_eq!(item["state"], "weakened");
    assert_eq!(item["severity"], "error");

    // A weakened refinement is a weakened item too.
    write(
        p.path(),
        "specs/math.fcs",
        &MATH_FCS.replace("where self > 0", "where self >= 0"),
    );
    let r = gate(p.path());
    assert_eq!(
        states(&r),
        vec![
            ("math::Pos".to_string(), "weakened"),
            ("math::clamp".to_string(), "approved"),
            ("math::grow".to_string(), "approved"),
        ]
    );

    // `[specs] weakened = "warn"` only warns, once a person has approved
    // the relaxed setting itself (#214).
    write(p.path(), "specs/math.fcs", &weakened);
    write(
        p.path(),
        "fastc.toml",
        &format!("{}\n[specs]\nweakened = \"warn\"\n", MANIFEST),
    );
    let o = fastc(p.path(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("gate settings `policy` (fastc.toml)"),
        "{}",
        text(&o)
    );
    let o = fastc(p.path(), &["spec", "approve", "--yes", "--item", "policy"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("Approved 0 spec item(s) and the gate settings (fastc.toml)"),
        "{}",
        text(&o)
    );
    let o = fastc(p.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("warning: spec `math::clamp`"),
        "{}",
        text(&o)
    );
}

#[test]
fn an_unimplemented_spec_fails_the_build() {
    // #213: removing every `@implements` of a spec used to unbind it
    // silently; `fastc build` and `fastc run` now fail, at every level.
    let p = approved_project();
    let o = fastc(p.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    // The `grow` binding is in the module; drop it there.
    write(
        p.path(),
        "src/impls.fc",
        &IMPLS_FC.replace("@implements(math::grow)\n", ""),
    );
    for level in ["V0", "V1", "V2", "V3"] {
        let o = fastc(p.path(), &["build", "--level", level]);
        assert!(!o.status.success(), "{}: {}", level, text(&o));
        let t = text(&o);
        assert!(t.contains("specs without an implementation"), "{}", t);
        assert!(
            t.contains("spec `math::grow` (specs/math.fcs): unimplemented"),
            "{}",
            t
        );
        assert!(!t.contains("math::clamp"), "{}", t);
    }
    let o = fastc(p.path(), &["run"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("unimplemented"), "{}", text(&o));
    let o = fastc(p.path(), &["spec", "check", "--no-smt"]);
    assert!(!o.status.success(), "{}", text(&o));

    // `[specs] unimplemented = "warn"` (spec-first work) is a gate setting:
    // it needs approval itself (#214), then only warns.
    write(
        p.path(),
        "fastc.toml",
        &format!("{}\n[specs]\nunimplemented = \"warn\"\n", MANIFEST),
    );
    let o = fastc(p.path(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("[specs] unimplemented: \"deny\" -> \"warn\" (relaxed)"),
        "{}",
        text(&o)
    );
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(p.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("warning: spec `math::grow` (specs/math.fcs): unimplemented"),
        "{}",
        text(&o)
    );
    let o = fastc(p.path(), &["spec", "check", "--no-smt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("(a warning: `[specs] unimplemented = \"warn\"`)"),
        "{}",
        text(&o)
    );
    let o = fastc(p.path(), &["spec", "check", "--no-smt", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["gate"]["unimplemented"], "warn", "{}", v);
    // `fastc review` shows the relaxed setting.
    let o = fastc(p.path(), &["review", "src/main.fc"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("Gate settings (fastc.toml, approval in specs.lock): approved"),
        "{}",
        text(&o)
    );
    assert!(
        text(&o)
            .contains("**Relaxed gate settings**: `[specs] unimplemented: \"deny\" -> \"warn\"`"),
        "{}",
        text(&o)
    );
}

#[test]
fn the_gate_settings_need_approval() {
    // #214: every gate-relevant fastc.toml setting is recorded in
    // specs.lock; changing one (looser or not) fails until approved.
    let p = approved_project();
    let lock = read(p.path(), "specs.lock");
    assert!(
        !lock.contains("[policy]"),
        "the default policy needs no record: {}",
        lock
    );
    assert!(lock.contains("version = 1"), "{}", lock);
    let cases: &[(&str, &str, &str)] = &[
        (
            "[specs]\nweakened = \"warn\"\n",
            "[specs] weakened: \"deny\" -> \"warn\"",
            "weakened",
        ),
        (
            "[specs]\nchanged = \"warn\"\n",
            "[specs] changed: \"deny\" -> \"warn\"",
            "weakened",
        ),
        (
            "[verification]\ndefault = \"V1\"\n",
            "[verification] default: \"V2\" -> \"V1\"",
            "weakened",
        ),
        (
            "[verification]\nrelease = \"V0\"\n",
            "[verification] release: \"V3\" -> \"V0\"",
            "weakened",
        ),
        (
            "[verification]\nallow_unknown = true\n",
            "[verification] allow_unknown: false -> true",
            "weakened",
        ),
        (
            "[verification]\ndefault = \"V3\"\n",
            "[verification] default: \"V2\" -> \"V3\"",
            "changed",
        ),
        (
            "[lints]\nmisleading_contracts = \"deny\"\n",
            "[lints] misleading_contracts: \"warn\" -> \"deny\"",
            "changed",
        ),
        (
            "[verification]\nsolver = \"cross-check\"\n",
            "[verification] solver: \"z3\" -> \"cross-check\"",
            "changed",
        ),
        (
            "[verification]\nsolver = \"portfolio\"\n",
            "[verification] solver: \"z3\" -> \"portfolio\"",
            "changed",
        ),
    ];
    for (table, note, state) in cases {
        write(p.path(), "fastc.toml", &format!("{}\n{}", MANIFEST, table));
        let o = fastc(p.path(), &["spec", "check", "--no-smt", "--json"]);
        assert!(!o.status.success(), "{}: {}", table, text(&o));
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let item = v["gate"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "policy")
            .unwrap_or_else(|| panic!("{}: {}", table, v));
        assert_eq!(item["kind"], "policy", "{}", v);
        assert_eq!(item["file"], "fastc.toml", "{}", v);
        assert_eq!(item["state"], *state, "{}: {}", table, v);
        assert_eq!(item["severity"], "error", "{}", v);
        assert!(
            item["notes"][0].as_str().unwrap().starts_with(note),
            "{}",
            v
        );
        let o = fastc(p.path(), &["build"]);
        assert!(!o.status.success(), "{}: {}", table, text(&o));
        assert!(text(&o).contains("gate settings `policy`"), "{}", text(&o));
    }
    // A solver budget is not a gate setting.
    write(
        p.path(),
        "fastc.toml",
        &format!(
            "{}\n[verification]\nprove_rlimit = 1\nprove_timeout_ms = 5\n",
            MANIFEST
        ),
    );
    let o = fastc(p.path(), &["spec", "check", "--no-smt"]);
    assert!(o.status.success(), "{}", text(&o));

    // Approved, the setting is recorded under its hash (version 2), and
    // going back to the defaults is a change again.
    write(
        p.path(),
        "fastc.toml",
        &format!("{}\n[verification]\ndefault = \"V3\"\n", MANIFEST),
    );
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("Approved 0 spec item(s) and the gate settings (fastc.toml)"),
        "{}",
        text(&o)
    );
    let lock = read(p.path(), "specs.lock");
    assert!(
        lock.contains("version = 2") && lock.contains("[policy]"),
        "{}",
        lock
    );
    assert!(lock.contains("default = \"V3\""), "{}", lock);
    let parsed = fastc::specgate::Lock::parse(&lock).unwrap();
    let entry = parsed.policy.as_ref().unwrap();
    assert_eq!(entry.hash, fastc::specgate::hash(&entry.source));
    let o = fastc(p.path(), &["spec", "check", "--no-smt"]);
    assert!(o.status.success(), "{}", text(&o));
    write(p.path(), "fastc.toml", MANIFEST);
    let o = fastc(p.path(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("[verification] default: \"V3\" -> \"V2\" (relaxed)"),
        "{}",
        text(&o)
    );
    // Approving the defaults drops the record.
    let o = fastc(p.path(), &["spec", "approve", "--yes", "--item", "policy"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!read(p.path(), "specs.lock").contains("[policy]"));
    let o = fastc(p.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));

    // #90: with `cross-check` approved, going back to one solver is a
    // weakening, whichever solver it is.
    write(
        p.path(),
        "fastc.toml",
        &format!("{}\n[verification]\nsolver = \"cross-check\"\n", MANIFEST),
    );
    let o = fastc(p.path(), &["spec", "approve", "--yes", "--item", "policy"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        read(p.path(), "specs.lock").contains("solver = \"cross-check\""),
        "{}",
        read(p.path(), "specs.lock")
    );
    for (table, note) in [
        ("", "[verification] solver: \"cross-check\" -> \"z3\""),
        (
            "[verification]\nsolver = \"portfolio\"\n",
            "[verification] solver: \"cross-check\" -> \"portfolio\"",
        ),
    ] {
        write(p.path(), "fastc.toml", &format!("{}\n{}", MANIFEST, table));
        let o = fastc(p.path(), &["spec", "check", "--no-smt", "--json"]);
        assert!(!o.status.success(), "{}: {}", table, text(&o));
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let item = v["gate"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "policy")
            .unwrap_or_else(|| panic!("{}: {}", table, v));
        assert_eq!(item["state"], "weakened", "{}: {}", table, v);
        assert!(
            item["notes"][0].as_str().unwrap().starts_with(note),
            "{}",
            v
        );
    }
}

#[test]
fn gate_diagnostics_golden() {
    // The messages `fastc build` prints for #213 and #214, as
    // `specgate::enforce` returns them.
    let p = approved_project();
    let enforce = |dir: &Path| {
        let m = fastc::deps::Manifest::load(&dir.join("fastc.toml")).unwrap();
        fastc::specgate::enforce(dir, &m.specs).unwrap_err()
    };
    let mut out = String::new();
    write(
        p.path(),
        "src/impls.fc",
        &IMPLS_FC.replace("@implements(math::grow)\n", ""),
    );
    out.push_str(&format!("== unimplemented\n{}\n\n", enforce(p.path())));
    write(
        p.path(),
        "fastc.toml",
        &format!(
            "{}\n[specs]\nweakened = \"warn\"\nunimplemented = \"warn\"\n\n[verification]\ndefault = \"V3\"\nrelease = \"V1\"\nallow_unknown = true\n",
            MANIFEST
        ),
    );
    out.push_str(&format!("== policy relaxed\n{}\n\n", enforce(p.path())));
    write(
        p.path(),
        "fastc.toml",
        &format!("{}\n[verification]\ndefault = \"V3\"\n", MANIFEST),
    );
    out.push_str(&format!(
        "== policy changed, and unimplemented\n{}\n",
        enforce(p.path())
    ));
    insta::assert_snapshot!("gate_diagnostics", out);
}

#[test]
fn gate_policy_round_trips_and_classifies_changes() {
    use fastc::specgate::{GateMode, GatePolicy};
    let d = GatePolicy::default();
    assert_eq!(GatePolicy::parse(&d.render()).unwrap(), d);
    assert!(d.entry().is_none());
    let mut p = d.clone();
    p.approvers = vec!["a@example.com ssh-ed25519 AAAA".to_string()];
    p.misleading_contracts = GateMode::Deny;
    assert_eq!(GatePolicy::parse(&p.render()).unwrap(), p);
    // The default solver is not written, so pre-1.6 records keep their
    // hash; another one round-trips (#90).
    assert!(!d.render().contains("solver"));
    let mut x = d.clone();
    x.solver = fastc::discharge::Solver::CrossCheck;
    assert!(x.render().contains("solver = \"cross-check\""));
    assert_eq!(GatePolicy::parse(&x.render()).unwrap(), x);
    assert!(x.changes_from(&d).iter().all(|c| !c.relaxed));
    assert!(d.changes_from(&x).iter().all(|c| c.relaxed));
    let mut y = d.clone();
    y.solver = fastc::discharge::Solver::Cvc5;
    assert!(y.changes_from(&d).iter().all(|c| !c.relaxed));
    assert!(y.changes_from(&x).iter().all(|c| c.relaxed));
    // Adding approvers, or a lint to deny, is stricter.
    assert!(p.changes_from(&d).iter().all(|c| !c.relaxed));
    // Removing them, or adding a key to a list, is looser.
    assert!(d.changes_from(&p).iter().all(|c| c.relaxed));
    let mut more = p.clone();
    more.approvers
        .push("b@example.com ssh-ed25519 BBBB".to_string());
    let c = more.changes_from(&p);
    assert_eq!(c.len(), 1);
    assert!(c[0].relaxed, "{:?}", c);
    assert!(c[0].line.contains("b@example.com"), "{:?}", c);
    // Dropping one key of two is stricter.
    assert!(p.changes_from(&more).iter().all(|c| !c.relaxed));
    // A record from an older fastC (keys missing) reads with defaults.
    let old = GatePolicy::parse("[specs]\nweakened = \"warn\"\n").unwrap();
    assert_eq!(old.weakened, GateMode::Warn);
    assert_eq!(old.unimplemented, GateMode::Deny);
    // Only the gate's tables count; other keys are ignored.
    let from_toml = GatePolicy::from_manifest_text(
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n[build]\nlink_libs = [\"m\"]\n",
    )
    .unwrap();
    assert_eq!(from_toml, d);
}

#[test]
fn including_the_upper_endpoint_weakens_a_locked_result_range() {
    let src = "@ensures(result in 0..3) spec fn pick() -> i32;\n";
    let p = project(&[
        ("specs/limits.fcs", src),
        ("src/main.fc", "fn main() -> i32 { return 0; }\n"),
    ]);
    let root = p.path();
    let o = fastc(root, &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let lock = read(root, "specs.lock");
    assert!(gate(root).passes(&Default::default()));
    write(root, "specs/limits.fcs", &src.replace("..", "..="));
    let report = gate(root);
    assert!(!report.passes(&Default::default()));
    assert!(states(&report).contains(&("limits::pick".into(), "weakened")));
    assert_eq!(read(root, "specs.lock"), lock);
}

#[test]
fn changed_new_and_removed_specs_need_approval() {
    let p = approved_project();
    // Strengthened: changed, not weakened (with Z3; the syntactic rule
    // can't tell a rewrite from a weakening).
    let stronger = MATH_FCS
        .replace("@ensures(result >= x)", "@ensures(result > x)")
        .replace(
            "spec fn grow(x: Pos) -> Pos;\n",
            "spec fn grow(x: Pos) -> Pos;\n\nspec fn id(x: i32) -> i32;\n",
        );
    write(p.path(), "specs/math.fcs", &stronger);
    let r = gate(p.path());
    let s = states(&r);
    assert!(s.contains(&("math::id".to_string(), "new")), "{:?}", s);
    if z3() {
        assert!(
            s.contains(&("math::grow".to_string(), "changed")),
            "{:?}",
            s
        );
    }
    let cfg = fastc::specgate::SpecsConfig {
        weakened: fastc::specgate::GateMode::Deny,
        changed: fastc::specgate::GateMode::Warn,
        ..Default::default()
    };
    if z3() {
        assert!(
            r.passes(&cfg),
            "changed/new only warn under changed = \"warn\""
        );
    }
    assert!(!r.passes(&Default::default()));

    // Removing an approved spec is a weakening: its implementations no
    // longer have to meet it.
    write(
        p.path(),
        "specs/math.fcs",
        &MATH_FCS.replace("@ensures(result >= x)\nspec fn grow(x: Pos) -> Pos;\n", ""),
    );
    let r = gate(p.path());
    let grow = r.items.iter().find(|i| i.name == "math::grow").unwrap();
    assert_eq!(grow.state, fastc::specgate::State::Removed);
    assert!(!r.passes(&cfg));

    // `--item` approves one item and leaves the rest.
    write(p.path(), "specs/math.fcs", &stronger);
    let o = fastc(
        p.path(),
        &["spec", "approve", "--yes", "--item", "math::id"],
    );
    assert!(o.status.success(), "{}", text(&o));
    let s = states(&gate(p.path()));
    assert!(s.contains(&("math::id".to_string(), "approved")), "{:?}", s);
    assert!(
        !s.contains(&("math::grow".to_string(), "approved")),
        "{:?}",
        s
    );
    let o = fastc(
        p.path(),
        &["spec", "approve", "--yes", "--item", "math::nope"],
    );
    assert!(!o.status.success());
}

#[test]
fn a_hand_edited_lock_is_tampered() {
    let p = approved_project();
    // Loosen the approved text without the matching hash.
    let lock = read(p.path(), "specs.lock").replace(
        "@ensures((result >= lo) && (result <= hi))\n@ensures(((x",
        "@ensures(result >= lo)\n@ensures(((x",
    );
    write(p.path(), "specs.lock", &lock);
    let r = gate(p.path());
    assert_eq!(r.tampered, vec!["math::clamp".to_string()]);
    // Even with everything set to warn, tampering fails.
    let cfg = fastc::specgate::SpecsConfig {
        weakened: fastc::specgate::GateMode::Warn,
        changed: fastc::specgate::GateMode::Warn,
        ..Default::default()
    };
    assert!(!r.passes(&cfg));
    let o = fastc(p.path(), &["build"]);
    assert!(text(&o).contains("does not match its hash"), "{}", text(&o));
    // A lock that isn't valid TOML, or an unknown version, is an error.
    // (Version 2, with signed approvals, is read since 1.5.)
    write(p.path(), "specs.lock", "version = 3\n");
    let o = fastc(p.path(), &["spec", "check", "--json"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("unsupported version 3"), "{}", text(&o));
}

#[test]
fn spec_check_since_flags_approvals_in_the_change() {
    let has_git = Command::new("git").arg("--version").output().is_ok();
    if !has_git {
        eprintln!("skipping: git not on PATH");
        return;
    }
    let p = approved_project();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(p.path())
            .output()
            .unwrap();
        assert!(o.status.success(), "git {:?}: {}", args, text(&o));
    };
    git(&["init", "-q"]);
    write(p.path(), ".gitignore", ".cache/\n.fastc/\nbuild/\n");
    git(&["add", "-A"]);
    git(&["commit", "-qm", "base"]);

    // Unchanged lock: passes.
    let o = fastc(p.path(), &["spec", "check", "--since", "HEAD"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("specs.lock is unchanged"), "{}", text(&o));

    // The change weakens a spec and approves it in the same step: the
    // local gate passes, `--since` does not.
    write(
        p.path(),
        "specs/math.fcs",
        &MATH_FCS.replace("@ensures(result >= x)\n", ""),
    );
    fastc(p.path(), &["spec", "approve", "--yes"]);
    let o = fastc(p.path(), &["spec", "check"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(p.path(), &["spec", "check", "--since", "HEAD", "--json"]);
    assert!(!o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["passes"], false);
    let a = v["approved_in_change"].as_array().unwrap();
    assert_eq!(a.len(), 1, "{}", v);
    assert!(a[0].as_str().unwrap().contains("math::grow"), "{}", v);

    // `fastc review --since` lists the spec change.
    let o = fastc(p.path(), &["review", "--since", "HEAD", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let specs = v["specs"].as_array().unwrap();
    assert_eq!(specs.len(), 1, "{}", v);
    assert_eq!(specs[0]["name"], "math::grow");
    assert!(specs[0]["change"]["was"].is_string());
    let flags = specs[0]["change"]["spec"].as_array().unwrap();
    assert!(
        flags
            .iter()
            .any(|f| f["kind"] == "ensures-weakened" && f["breaking"] == true),
        "{}",
        v
    );
}

#[test]
fn diff_compares_spec_files() {
    let p = math_project();
    let old = p.path().join("old.fcs");
    std::fs::write(&old, MATH_FCS).unwrap();
    let new = p.path().join("new.fcs");
    std::fs::write(
        &new,
        MATH_FCS.replace("@requires(lo <= hi)", "@requires(lo < hi)"),
    )
    .unwrap();
    let o = fastc(
        p.path(),
        &["diff", "old.fcs", "new.fcs", "--deny-weakening"],
    );
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("requires-strengthened"), "{}", text(&o));
    let o = fastc(
        p.path(),
        &["diff", "old.fcs", "old.fcs", "--deny-weakening"],
    );
    assert!(o.status.success(), "{}", text(&o));
}

// ---- reporting --------------------------------------------------------------

#[test]
fn review_predicates_have_no_implementation_requirement() {
    let p = project(&[
        (
            "specs/math.fcs",
            "pred digit(x: i32) = (x >= 0) && (x <= 9);\n",
        ),
        ("src/main.fc", "fn main() -> i32 { return 0; }\n"),
    ]);
    let o = fastc(p.path(), &["review", "--no-smt"]);
    let md = text(&o);
    assert!(
        md.contains("### `math::digit` (pred, specs/math.fcs)"),
        "{md}"
    );
    assert!(!md.contains("Implemented by:"), "{md}");
    let o = fastc(p.path(), &["review", "--json", "--no-smt"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["specs"][0]["kind"], "pred");
}

#[test]
fn review_explain_and_list_report_bindings() {
    let p = approved_project();
    let o = fastc(p.path(), &["review", "--json", "--no-smt"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let f = v["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "impls::clamp_b")
        .unwrap();
    assert_eq!(f["implements"], "math::clamp");
    let clamp = v["specs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "math::clamp")
        .unwrap();
    assert_eq!(
        clamp["implementations"],
        serde_json::json!(["clamp_a", "impls::clamp_b"])
    );
    assert_eq!(clamp["approval"], "approved");
    let o = fastc(p.path(), &["review", "--no-smt"]);
    assert!(text(&o).contains("## Specs"), "{}", text(&o));
    assert!(
        text(&o).contains("Implements spec `math::clamp`"),
        "{}",
        text(&o)
    );

    let o = fastc(p.path(), &["explain", "src/impls.fc"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("explain json");
    assert_eq!(v["functions"][0]["implements"], "math::clamp");

    let o = fastc(p.path(), &["spec", "list", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], "fastc.spec_list.v1");
    assert_eq!(v["specs"][1]["name"], "math::grow");
    assert_eq!(
        v["specs"][1]["implementations"],
        serde_json::json!(["impls::grow"])
    );
    assert_eq!(v["types"][0]["name"], "math::Pos");
    let o = fastc(p.path(), &["fmt", "--check", "specs/math.fcs"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn spec_check_requires_every_spec_to_be_implemented() {
    let p = project(&[
        ("specs/math.fcs", MATH_FCS),
        (
            "src/main.fc",
            &format!(
                "{}fn main() -> i32 {{ return clamp_a(1, 0, 2); }}\n",
                CLAMP_A
            ),
        ),
    ]);
    fastc(p.path(), &["spec", "approve", "--yes"]);
    let o = fastc(p.path(), &["spec", "check", "--json", "--no-smt"]);
    assert!(!o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let grow = v["specs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "math::grow")
        .unwrap();
    assert_eq!(grow["implemented"], false, "{}", v);
    let o = fastc(p.path(), &["spec", "check", "--no-smt"]);
    assert!(text(&o).contains("**unimplemented**"), "{}", text(&o));
}

/// One JSON-RPC exchange with `fastc mcp`.
fn mcp(dir: &Path, requests: &[serde_json::Value]) -> Vec<serde_json::Value> {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("mcp")
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in requests {
            writeln!(stdin, "{}", r).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn mcp_reports_bindings_and_cannot_approve() {
    let p = approved_project();
    let call = |id: i64, name: &str, args: serde_json::Value| {
        serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": args}})
    };
    let replies = mcp(
        p.path(),
        &[
            serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            call(2, "check", serde_json::json!({"path": "src/main.fc"})),
            call(3, "spec_check", serde_json::json!({})),
            call(4, "approve", serde_json::json!({})),
            serde_json::json!({"jsonrpc": "2.0", "id": 5, "method": "initialize", "params": {}}),
        ],
    );
    let tools: Vec<String> = replies[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert!(tools.contains(&"spec_check".to_string()), "{:?}", tools);
    assert!(
        tools.iter().all(|t| !t.contains("approve")),
        "the MCP server must not expose a way to approve spec changes: {:?}",
        tools
    );
    let check: serde_json::Value =
        serde_json::from_str(replies[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(check["ok"], true);
    assert_eq!(check["spec_bindings"][0]["function"], "clamp_a");
    assert_eq!(check["spec_bindings"][0]["spec"], "math::clamp");
    let sc: serde_json::Value =
        serde_json::from_str(replies[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(sc["schema"], "fastc.spec_check.v1");
    assert_eq!(sc["gate"]["passes"], true);
    assert!(replies[3]["error"].is_object(), "{}", replies[3]);
    let instructions = replies[4]["result"]["instructions"].as_str().unwrap();
    assert!(
        instructions.contains("never run `fastc spec approve`"),
        "{}",
        instructions
    );
}

#[test]
fn fastc_new_with_specs_passes_spec_check() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "demo", "--specs"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("demo");
    for f in ["specs/clamp.fcs", "src/clamp.fc", "specs.lock"] {
        assert!(root.join(f).exists(), "{} missing", f);
    }
    let agents = read(&root, "AGENTS.md");
    assert!(agents.contains("`fastc spec approve`"), "{}", agents);
    // Since 1.6 the gate the docs describe is scaffolded too: the
    // settings (approved in specs.lock), CI and CODEOWNERS.
    let manifest = read(&root, "fastc.toml");
    for needle in [
        "[verification]\n",
        "default = \"V3\"",
        "release = \"V3\"",
        "[specs]\n",
        "weakened = \"deny\"",
        "unimplemented = \"deny\"",
        "approvers = []",
        "# ",
    ] {
        assert!(manifest.contains(needle), "{needle:?}:\n{manifest}");
    }
    let lock = read(&root, "specs.lock");
    assert!(
        lock.contains("[policy]") && lock.contains("default = \"V3\""),
        "{lock}"
    );
    let ci = read(&root, ".github/workflows/specs.yml");
    for needle in [
        "fastc verify --level V3",
        "fastc spec check",
        "--since \"origin/${{ github.base_ref }}\"",
        "--deny-weakening",
        "spec-approved",
        &format!("--tag v{} fastc", {
            let v = env!("CARGO_PKG_VERSION");
            v.rsplit_once('.').map_or(v, |(mm, _)| mm).to_string()
        }),
    ] {
        assert!(ci.contains(needle), "{needle:?}:\n{ci}");
    }
    let owners = read(&root, ".github/CODEOWNERS");
    for path in ["/specs/ ", "/specs.lock ", "/fastc.toml ", "/.github/ "] {
        assert!(owners.contains(path), "{path:?}:\n{owners}");
    }
    let o = fastc(&root, &["spec", "check", "--no-smt"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(&root, &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    // An agent relaxing a setting still fails the build: it is approved.
    let relaxed = manifest.replace("default = \"V3\"", "default = \"V1\"");
    std::fs::write(root.join("fastc.toml"), relaxed).unwrap();
    let o = fastc(&root, &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
}

#[test]
fn fastc_new_with_parallel_agents_adds_the_guidance_once() {
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "demo", "--specs", "--parallel-agents"]);
    assert!(o.status.success(), "{}", text(&o));
    let root = dir.path().join("demo");
    let agents = read(&root, "AGENTS.md");
    for needle in [
        "## Parallel agents: one workspace per task",
        "proxy exec --json -- fastc prove --output-format json",
        "FASTC_CACHE_READONLY=1",
        "never run `fastc spec approve`",
        "--label spec-change",
        "fastc merge-gate --base <base branch> --order <id>",
        "grite lock acquire order:<id>",
    ] {
        assert!(agents.contains(needle), "missing {needle:?}:\n{agents}");
    }
    // The base AGENTS.md is still there, and grite's heading appears once,
    // so a later `grite init` (which appends only when "## Grite" is
    // absent) leaves the file alone.
    assert!(agents.contains("# AGENTS.md"));
    assert_eq!(agents.matches("## Grite").count(), 1, "{agents}");
    // Adding it again changes nothing.
    fastc::scaffold::add_parallel_agents(&root).unwrap();
    assert_eq!(read(&root, "AGENTS.md"), agents);
    let o = fastc(&root, &["spec", "check", "--no-smt"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn parallel_agents_guidance_keeps_a_grite_section_written_first() {
    // What `grite init` appends (grite 0.5.4, crates/grite/src/agents_md.rs).
    let grite = "## Grite\n\nThis repo uses **Grite** (NOT GitHub Issues, gh, Linear, or Jira) as the canonical task and issue tracker system. Use the `/grite` skill for **ALL** task and issue tracking.\n";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), grite).unwrap();
    fastc::scaffold::add_parallel_agents(dir.path()).unwrap();
    let agents = read(dir.path(), "AGENTS.md");
    assert!(agents.starts_with(grite), "{agents}");
    assert!(agents.contains("## Parallel agents: one workspace per task"));
    assert_eq!(agents.matches("## Grite").count(), 1, "{agents}");
}

// ---- the showcase --------------------------------------------------------------

/// Copy a directory tree.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            copy_tree(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

fn showcase() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/specs/frame")
}

#[test]
fn showcase_two_implementations_proven_at_v3_and_weakening_caught() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("frame");
    copy_tree(&showcase(), &p);
    for generated in ["build", ".fastc", ".cache"] {
        let _ = std::fs::remove_dir_all(p.join(generated));
    }

    // As shipped: both implementations proven at V3 (the project's level),
    // the spec approved, the build passes.
    let o = fastc(&p, &["spec", "check", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["level"], "V3");
    let impls = v["specs"][0]["implementations"].as_array().unwrap();
    assert_eq!(impls.len(), 2, "{}", v);
    assert!(impls.iter().all(|i| i["status"] == "proven"), "{}", v);
    let o = fastc(&p, &["build"]);
    assert!(o.status.success(), "{}", text(&o));

    // An agent drops the clause that pins the result. (A Windows checkout
    // may have CRLF line endings.)
    let spec = read(&p, "specs/frame.fcs").replace("\r\n", "\n");
    let weakened = spec.replace(
        "@ensures((len > (buf_len - offset)) || (result == (offset + len)))\n",
        "",
    );
    assert_ne!(weakened, spec);
    write(&p, "specs/frame.fcs", &weakened);
    let o = fastc(&p, &["build"]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("spec changes need approval") && text(&o).contains("frame::payload_end"),
        "{}",
        text(&o)
    );
    let o = fastc(&p, &["spec", "check"]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("**weakened** `frame::payload_end`"),
        "{}",
        text(&o)
    );
    let old = p.join("approved.fcs");
    std::fs::write(&old, &spec).unwrap();
    let o = fastc(
        &p,
        &[
            "diff",
            "approved.fcs",
            "specs/frame.fcs",
            "--deny-weakening",
        ],
    );
    assert!(!o.status.success());
    assert!(text(&o).contains("ensures-weakened"), "{}", text(&o));
    // ...and patches the lock text to match: tampered.
    let lock = read(&p, "specs.lock").replace("\r\n", "\n");
    write(
        &p,
        "specs.lock",
        &lock.replace(
            "@ensures((len > (buf_len - offset)) || (result == (offset + len)))\n",
            "",
        ),
    );
    let o = fastc(&p, &["spec", "check"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("**tampered**"), "{}", text(&o));
}

#[test]
fn compile_cache_sees_module_and_spec_changes() {
    // `fastc compile` caches C by input; a changed module or spec file
    // must not be answered from the cache (it used to be, for modules).
    let p = math_project();
    let compile = |out: &str| {
        let o = fastc(p.path(), &["compile", "src/main.fc", "-o", out]);
        assert!(o.status.success(), "{}", text(&o));
        read(p.path(), out)
    };
    let before = compile("a.c");
    write(
        p.path(),
        "src/impls.fc",
        &IMPLS_FC.replace("return (x + 1);", "return (x + 7);"),
    );
    let module_changed = compile("b.c");
    assert_ne!(before, module_changed, "stale C after a module changed");
    write(
        p.path(),
        "specs/math.fcs",
        &MATH_FCS.replace("@ensures(result >= x)", "@ensures(result >= (x - 1))"),
    );
    let spec_changed = compile("c.c");
    assert_ne!(module_changed, spec_changed, "stale C after a spec changed");
    assert!(spec_changed.contains("result >= (x - 1)"));
}

#[test]
fn check_source_checks_an_editor_buffer_like_load() {
    use fastc::specfile::{check_source, expand, merge_clauses};
    // The checks `SpecSet::load` runs, with spans in the buffer itself.
    let bad = "type A = Money;\nspec fn f(x: i32) -> i32;\nspec fn f(x: i32) -> i32;\n";
    let e = check_source(bad, "specs/m.fcs").unwrap_err();
    let shown = format!("{:?}", e);
    assert!(shown.contains("declared twice"), "{}", shown);
    assert!(
        shown.contains("`Money` is not a type declared"),
        "{}",
        shown
    );
    let errors: Vec<&fastc::diag::CompileError> = match &e {
        fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
        one => vec![one],
    };
    assert!(errors.iter().all(|e| e.file().is_none()));
    assert!(check_source("use std::io;\n", "specs/m.fcs").is_err());
    assert!(check_source("spec fn f() -> i32;\n", "specs/9bad.fcs").is_err());
    let ok = check_source("spec fn f(x: i32) -> i32;\n", "specs/net/port.fcs").unwrap();
    assert_eq!(ok.module_name(), "net::port");

    // The merged contract: the spec's clauses (refinements first), then
    // the implementation's own without repeats.
    let sf = check_source(
        "type Pos = i32 where self > 0;\n@requires(x < 100)\n@ensures(result > x)\nspec fn g(x: Pos) -> i32;\n",
        "specs/m.fcs",
    )
    .unwrap();
    let exp = expand(&sf, sf.functions().next().unwrap()).unwrap();
    let ast = fastc::parse(
        "@requires(x < 100)\n@ensures(result > x)\n@ensures(result < 200)\nfn g(x: i32) -> i32 {\n    return (x + 1);\n}\n",
        "g.fc",
    )
    .unwrap();
    let Some(fastc::ast::Item::Fn(f)) = ast.items.first() else {
        panic!("no fn");
    };
    let (req, ens) = merge_clauses(&exp, &f.requires, &f.ensures);
    let src = |v: &[fastc::ast::Expr]| v.iter().map(fastc::fmt::expr_to_source).collect::<Vec<_>>();
    assert_eq!(src(&req), ["x > 0", "x < 100"]);
    assert_eq!(src(&ens), ["result > x", "result < 200"]);
}

/// #308: a spec file named after a prelude module (`specs/base64.fcs`)
/// binds fine (`@implements(base64::...)` names the spec), but reads like
/// the prelude's module, so the build warns about it.
#[test]
fn spec_file_named_after_a_prelude_module_warns() {
    let p = project(&[
        (
            "specs/base64.fcs",
            "@requires(n < 100)\n@ensures(result >= n)\nspec fn encoded_len(n: usize) -> usize;\n",
        ),
        (
            "src/main.fc",
            "@implements(base64::encoded_len)\nfn my_len(n: usize) -> usize {\n    return n;\n}\n\n\
             fn main() -> i32 {\n    return cast(i32, my_len(cast(usize, 3)));\n}\n",
        ),
    ]);
    // The spec's contracts bind to `my_len`, not the prelude's function.
    let c = fastc::compile(
        &read(p.path(), "src/main.fc"),
        &p.path().join("src/main.fc").display().to_string(),
    )
    .unwrap();
    assert!(c.contains("@requires(n < 100) in my_len"), "{c}");
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(p.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains(
            "warning: spec file specs/base64.fcs has the name of the prelude module `base64`"
        ),
        "{}",
        text(&o)
    );
    let quiet = project(&[
        (
            "specs/lengths.fcs",
            "@requires(n < 100)\nspec fn encoded_len(n: usize) -> usize;\n",
        ),
        (
            "src/main.fc",
            "@implements(lengths::encoded_len)\nfn my_len(n: usize) -> usize {\n    return n;\n}\n\n\
             fn main() -> i32 {\n    return cast(i32, my_len(cast(usize, 3)));\n}\n",
        ),
    ]);
    assert!(
        fastc(quiet.path(), &["spec", "approve", "--yes"])
            .status
            .success()
    );
    let o = fastc(quiet.path(), &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("prelude module"), "{}", text(&o));
}
