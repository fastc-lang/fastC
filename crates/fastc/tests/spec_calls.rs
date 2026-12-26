//! Calls in specifications, named predicates, and constants and
//! predicates in spec files (#324, RFC 0023, since 1.6).
//!
//! - `pred name(args) = e;` parses, formats and type-checks as a
//!   specification, in source and in spec files;
//! - a contract may call a `@purity(pure)` function that only reads its
//!   arguments, has no loop, no `unsafe` and no recursion, and calls only
//!   such functions; anything else is a compile error at the call;
//! - at runtime the call runs (and the callee's own `@requires` is checked
//!   on its entry, which is never removed);
//! - the verifier inlines the callee exactly: what holds is proven, and a
//!   call that could trap (the callee's `@requires`, an argument, the
//!   body) is never proven not to;
//! - spec-file constants and predicates are expanded, approved like spec
//!   items, and a change to one is weighed by the specs it weakens.
//!
//! Each soundness rule is guarded by a planted fault (`src/fault.rs`,
//! layer `spec-calls`) that a test here kills.

mod common;

use std::path::Path;
use std::process::{Command, Output, Stdio};

use fastc::P10Config;
use fastc::discharge::{ContractObligation, DischargeConfig, DischargeReport, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    let ok = fastc::discharge::SmtBackend::detect().is_available();
    if !ok {
        eprintln!("skipping: z3 not on PATH");
    }
    ok
}

fn compile_at(src: &str, level: VerifyLevel) -> (String, DischargeReport) {
    let cfg = DischargeConfig {
        enable: true,
        smt_budget_ms: 20_000,
        ..DischargeConfig::default()
    };
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "spec_calls.fc",
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("rejected: {:?}\n{}", e, src));
    (c, report)
}

fn report(src: &str) -> DischargeReport {
    compile_at(src, VerifyLevel::V2).1
}

fn rejected(src: &str) -> String {
    match fastc::check(src, "spec_calls.fc") {
        Ok(()) => panic!("accepted:\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

fn obligation<'r>(r: &'r DischargeReport, function: &str, index: usize) -> &'r ContractObligation {
    r.obligations
        .iter()
        .find(|o| o.function == function && o.index == index)
        .unwrap_or_else(|| {
            panic!(
                "no obligation {}[{}] in {:#?}",
                function,
                index,
                r.obligations
                    .iter()
                    .map(|o| (&o.function, o.kind, o.index))
                    .collect::<Vec<_>>()
            )
        })
}

fn proven(o: &ContractObligation) -> bool {
    matches!(o.status, Status::Proven { .. })
}

fn ensures<'r>(r: &'r DischargeReport, function: &str) -> &'r ContractObligation {
    r.obligations
        .iter()
        .find(|o| o.function == function && o.kind == fastc::discharge::ObligationKind::Ensures)
        .unwrap_or_else(|| panic!("no @ensures obligation for {}", function))
}

/// Build `c` with every C compiler and run it: the exit statuses.
fn run(label: &str, c: &str) -> Vec<std::process::ExitStatus> {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("main.c");
    std::fs::write(&src, c).unwrap();
    let runtime = common::workspace_root().join("runtime");
    let mut out = Vec::new();
    for cc in common::compilers() {
        let exe = common::exe_path(dir.path(), &format!("main_{}", cc.name));
        cc.must_build(label, &src, &[runtime.as_path()], &exe, &[]);
        out.push(Command::new(&exe).output().unwrap().status);
    }
    out
}

const PREDS: &str = r#"
/// A code point in a range.
pub pred in_range(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);
pred all_pos(s: slice(i32)) = forall(i in 0..s.len, at(s, i) > 0);
pred has(s: slice(i32), v: i32) = exists(i in 0..s.len, at(s, i) == v);

@purity(pure)
@requires(d != 0)
fn quot(x: i32, d: i32) -> i32 {
    if (x < 0) {
        return 0;
    }
    let q: i32 = x / d;
    return q;
}

@requires(in_range(cp, 0, 1114111))
@ensures(in_range(result, 0, 1114111))
fn push(cp: u32) -> u32 {
    return cp;
}

@requires(all_pos(s))
@requires(s.len > 0)
@ensures(result > 0)
fn first(s: slice(i32)) -> i32 {
    return at(s, 0);
}

@requires(all_pos(s))
@requires(s.len > 2)
@ensures(has(s, result))
fn second(s: slice(i32)) -> i32 {
    return at(s, 1);
}

@requires(quot(x, 2) > 3)
@ensures(result > 7)
fn big(x: i32) -> i32 {
    return x;
}

fn caller(n: u32) -> u32 {
    if (n < 100) {
        return push(n);
    }
    return 0;
}

fn unchecked(n: u32) -> u32 {
    return push(n);
}

fn main() -> i32 {
    let a: u32 = caller(5);
    let b: i32 = big(9);
    if (in_range(a, 0, 10)) {
        return b - 9;
    }
    return 1;
}
"#;

#[test]
fn predicates_round_trip_through_fmt() {
    let once = fastc::format(PREDS, "p.fc").unwrap();
    assert!(
        once.contains("/// A code point in a range.\npub pred in_range(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);\npred all_pos("),
        "{}",
        once
    );
    assert_eq!(
        fastc::format(&once, "p.fc").unwrap(),
        once,
        "fmt is idempotent"
    );
}

#[test]
fn a_predicate_is_a_pure_function_at_runtime() {
    let (c, _) = compile_at(PREDS, VerifyLevel::V1);
    assert!(
        c.contains("bool in_range(uint32_t x, uint32_t lo, uint32_t hi)"),
        "{}",
        c
    );
    // The contract calls it; `main` calls it as code.
    assert!(c.contains("in_range(cp, 0, 1114111)"), "{}", c);
    for status in run("preds", &c) {
        assert_eq!(status.code(), Some(0), "{:?}", status);
    }
}

#[test]
fn a_violated_contract_with_a_call_traps() {
    let src = PREDS.replace(
        "let a: u32 = caller(5);",
        "let a: u32 = unchecked(2000000);",
    );
    let (c, _) = compile_at(&src, VerifyLevel::V1);
    for status in run("violated", &c) {
        assert!(common::is_trap(&status), "{:?}", status);
    }
}

#[test]
fn the_callees_own_precondition_is_checked_when_the_contract_calls_it() {
    let src = r#"
@purity(pure)
@requires(x < 10)
fn lt10(x: i32) -> bool {
    return true;
}

@requires(lt10(x))
fn h(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return h(50);
}
"#;
    let (c, _) = compile_at(src, VerifyLevel::V2);
    for status in run("callee_requires", &c) {
        assert!(common::is_trap(&status), "{:?}", status);
    }
}

#[test]
fn calls_in_specifications_are_proven_by_inlining() {
    if !z3() {
        return;
    }
    let r = report(PREDS);
    assert!(proven(ensures(&r, "push")));
    assert!(proven(ensures(&r, "first")));
    assert!(proven(ensures(&r, "second")));
    assert!(proven(ensures(&r, "big")), "{:?}", ensures(&r, "big"));
    assert!(proven(obligation(&r, "caller::call0->push", 0)));
    assert!(proven(obligation(&r, "main::call0->big", 0)));
    assert!(!proven(obligation(&r, "unchecked::call0->push", 0)));
}

/// The inlined call is exact about traps: the callee's `@requires`, an
/// argument that overflows and a body that divides by zero all keep a
/// goal from being proven, while a short circuit that skips the call
/// does not.
#[test]
fn a_call_that_could_trap_is_never_proven() {
    if !z3() {
        return;
    }
    let src = r#"
pred small(v: i32) = v < 10;
pred ignore(v: i32, b: bool) = b || (v > 0);

@purity(pure)
@requires(x < 10)
fn lt10(x: i32) -> bool {
    return true;
}

@purity(pure)
fn quot(x: i32, d: i32) -> i32 {
    return x / d;
}

@requires(lt10(x))
fn h1(x: i32) -> i32 { return x; }

@requires(small(x + 1))
fn h2(x: i32) -> i32 { return x; }

@requires(b || small(x + 1))
fn h3(b: bool, x: i32) -> i32 { return x; }

@requires(ignore(x + 1, true))
fn h4(x: i32) -> i32 { return x; }

@requires(quot(x, d) >= 0)
fn h5(x: i32, d: i32) -> i32 { return x; }

fn c1() -> i32 { return h1(50); }
fn c2() -> i32 { return h1(5); }
fn c3() -> i32 { return h2(2147483647); }
fn c4() -> i32 { return h3(true, 2147483647); }
fn c5() -> i32 { return h4(2147483647); }
fn c6() -> i32 { return h4(5); }
fn c7() -> i32 { return h5(5, 0); }
fn c8() -> i32 { return h5(5, 1); }

fn main() -> i32 { return 0; }
"#;
    let r = report(src);
    let site = |f: &str, callee: &str| proven(obligation(&r, &format!("{f}::call0->{callee}"), 0));
    assert!(
        !site("c1", "h1"),
        "the callee's @requires is part of the call"
    );
    assert!(site("c2", "h1"));
    assert!(!site("c3", "h2"), "an argument that overflows traps");
    assert!(site("c4", "h3"), "`||` skips the call");
    assert!(
        !site("c5", "h4"),
        "an argument is evaluated even when unused"
    );
    assert!(site("c6", "h4"));
    assert!(!site("c7", "h5"), "the callee's body divides by zero");
    assert!(site("c8", "h5"));
}

/// A callee at V0 checks nothing on entry, so its `@requires` is not
/// assumed after a call to it.
#[test]
fn a_v0_callees_precondition_is_not_assumed() {
    if !z3() {
        return;
    }
    let src = r#"
@purity(pure)
@requires(x > 0)
fn pos(x: i32) -> bool {
    return true;
}

@verify(V2)
@requires(pos(x))
@ensures(result > 0)
fn f(x: i32) -> i32 {
    return x;
}

fn main() -> i32 { return 0; }
"#;
    let (_, r) = compile_at(src, VerifyLevel::V0);
    assert!(!proven(ensures(&r, "f")), "{:?}", ensures(&r, "f"));
    let (_, r) = compile_at(src, VerifyLevel::V1);
    assert!(proven(ensures(&r, "f")), "{:?}", ensures(&r, "f"));
}

/// A function a specification calls keeps its entry checks, even when
/// every direct call proves them (#87).
#[test]
fn a_function_called_in_a_specification_keeps_its_entry_check() {
    if !z3() {
        return;
    }
    let src = r#"
@purity(pure)
@requires(x < 10)
fn lt10(x: i32) -> bool {
    return x < 5;
}

@requires(lt10(x))
fn h(x: i32) -> i32 { return x; }

fn main() -> i32 {
    let a: bool = lt10(3);
    if (a) {
        return h(1);
    }
    return 0;
}
"#;
    let (c, r) = compile_at(src, VerifyLevel::V2);
    assert!(proven(obligation(&r, "main::call0->lt10", 0)));
    assert!(
        !r.entry_checks_removed.iter().any(|(f, _)| f == "lt10"),
        "{:?}",
        r.entry_checks_removed
    );
    assert!(c.contains("@requires(x < 10) in lt10"), "{}", c);
}

#[test]
fn only_pure_terminating_functions_can_be_called() {
    let cases: &[(&str, &str)] = &[
        (
            "@purity(pure)\nfn loops(n: u32) -> bool {\n    let i: u32 = 0;\n    while (i < n) { i = i + 1; }\n    return true;\n}\n@requires(loops(n))\nfn f(n: u32) -> u32 { return n; }\n",
            "it has a loop",
        ),
        (
            "@purity(pure)\nfn rec(n: u32) -> bool {\n    if (n == 0) { return true; }\n    return rec(n - 1);\n}\n@requires(rec(n))\nfn f(n: u32) -> u32 { return n; }\n",
            "it is recursive (`rec` -> `rec`)",
        ),
        (
            "@purity(pure)\n@ensures(odd(x))\nfn even(x: u32) -> bool { return true; }\n@purity(pure)\n@ensures(even(x))\nfn odd(x: u32) -> bool { return true; }\n@requires(even(n))\nfn f(n: u32) -> u32 { return n; }\n",
            "it is recursive",
        ),
        (
            "fn plain(n: u32) -> bool { return n > 0; }\n@requires(plain(n))\nfn f(n: u32) -> u32 { return n; }\n",
            "it is not `@purity(pure)`",
        ),
        (
            "@purity(pure)\nfn w(p: mref(u32)) -> bool { return true; }\n@requires(w(addrm(n)))\nfn f(n: u32) -> u32 { return n; }\n",
            "only read its arguments",
        ),
        (
            "@purity(pure)\nfn w(s: slice(u8)) -> bool {\n    at(s, 0) = cast(u8, 1);\n    return true;\n}\n@requires(w(s))\nfn f(s: slice(u8)) -> u32 { return 0; }\n",
            "it writes memory",
        ),
        (
            "@purity(pure)\nfn v(n: u32) -> void { return; }\n@ensures(v(n) == v(n))\nfn f(n: u32) -> u32 { return n; }\n",
            "it returns nothing",
        ),
        (
            "@purity(pure)\nfn inner(n: u32) -> bool {\n    let i: u32 = 0;\n    while (i < n) { i = i + 1; }\n    return true;\n}\n@purity(pure)\nfn outer(n: u32) -> bool { return inner(n); }\n@requires(outer(n))\nfn f(n: u32) -> u32 { return n; }\n",
            "it calls `inner`, and that has a loop",
        ),
    ];
    for (src, want) in cases {
        let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", src);
        let e = rejected(&src);
        assert!(e.contains(want), "want `{}` in\n{}\nfor\n{}", want, e, src);
    }
}

#[test]
fn calls_stay_out_of_refinements_and_ghost_code() {
    let e = rejected(
        "pred p(x: i32) = x > 0;\ntype Pos = i32 where p(self);\nfn main() -> i32 { return 0; }\n",
    );
    assert!(
        e.contains("function calls are not allowed in a refinement predicate"),
        "{}",
        e
    );
    let e = rejected(
        "pred p(x: i32) = x > 0;\nfn main() -> i32 {\n    ghost let g: bool = p(1);\n    return 0;\n}\n",
    );
    assert!(e.contains("a ghost initializer may only use"), "{}", e);
    let e = rejected(
        "fn f(g: fn(i32) -> bool, x: i32) -> i32 {\n    @assert(g(x));\n    return x;\n}\nfn main() -> i32 { return 0; }\n",
    );
    assert!(
        e.contains("is a variable: only functions can be called"),
        "{}",
        e
    );
}

#[test]
fn predicate_syntax_errors() {
    let e = format!(
        "{:?}",
        fastc::parse("pred p(x: i32) -> bool = x > 0;\n", "t.fc").unwrap_err()
    );
    assert!(
        e.contains("a predicate has no return type and no body"),
        "{}",
        e
    );
    let e = format!(
        "{:?}",
        fastc::parse("@verify(V3)\npred p(x: i32) = x > 0;\n", "t.fc").unwrap_err()
    );
    assert!(e.contains("a predicate takes no annotations"), "{}", e);
    // `pred` is contextual: still a name.
    fastc::check(
        "fn pred(x: i32) -> i32 { let pred: i32 = x; return pred; }\nfn main() -> i32 { return pred(0); }\n",
        "t.fc",
    )
    .unwrap();
    let e = rejected("pred p(x: i32) = x + 1;\nfn main() -> i32 { return 0; }\n");
    assert!(e.contains("must be a bool condition"), "{}", e);
    let e = rejected("pred p(x: u8) = x < 300;\nfn main() -> i32 { return 0; }\n");
    assert!(e.contains("does not fit u8"), "{}", e);
}

// --- Spec files --------------------------------------------------------

const MANIFEST: &str = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n";

const TEXT_FCS: &str = r#"/// The largest code point.
const MAX_CP: u32 = 0x10FFFF;

/// A Unicode scalar value.
pred scalar(cp: u32) = (cp <= MAX_CP) && !in(cp, 0xD800, 0xDFFF);
pred in(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);
pred all_scalar(s: slice(u32)) = forall(i in 0..s.len, scalar(at(s, i)));

@requires(scalar(cp))
@ensures(scalar(result))
spec fn keep(cp: u32) -> u32;

@requires(all_scalar(s))
@requires(s.len > 0)
@ensures(scalar(result))
spec fn head(s: slice(u32)) -> u32;
"#;

const TEXT_MAIN: &str = r#"@implements(text::keep)
fn keep(cp: u32) -> u32 {
    return cp;
}

@implements(text::head)
fn head(s: slice(u32)) -> u32 {
    return at(s, 0);
}

fn main() -> i32 {
    let r: u32 = keep(65);
    return cast(i32, r) - 65;
}
"#;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fastc.toml"), MANIFEST).unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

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

#[test]
fn spec_predicate_implication_expands_and_rechecks_edits() {
    let spec = "pred guard(a: bool, b: bool) = a ==> b;\n\n\
                @ensures(guard(x, result))\nspec fn keep(x: bool) -> bool;\n";
    let main = "@implements(m::keep)\nfn keep(x: bool) -> bool { return x; }\n\
                fn main() -> i32 { return 0; }\n";
    let p = project(&[("specs/m.fcs", spec), ("src/main.fc", main)]);
    for args in [
        &["fmt", "--check", "specs/m.fcs"][..],
        &["check", "src/main.fc"],
    ] {
        let o = fastc(p.path(), args);
        assert!(o.status.success(), "{}", text(&o));
    }
    if !z3() {
        return;
    }
    for (expr, valid) in [("a ==> b", true), ("a ==> !b", false), ("a ==> b", true)] {
        std::fs::write(p.path().join("specs/m.fcs"), spec.replace("a ==> b", expr)).unwrap();
        let o = fastc(p.path(), &["prove", "--level", "V3", "src/main.fc"]);
        assert_eq!(o.status.success(), valid, "{}", text(&o));
        if !valid {
            assert!(text(&o).contains("disproved"), "{}", text(&o));
        }
    }
}

#[test]
fn spec_constants_and_predicates_are_expanded_and_proven() {
    let p = project(&[("specs/text.fcs", TEXT_FCS), ("src/main.fc", TEXT_MAIN)]);
    let o = fastc(p.path(), &["fmt", "--check", "specs/text.fcs"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let lock = std::fs::read_to_string(p.path().join("specs.lock")).unwrap();
    assert!(
        lock.contains("name = \"text::MAX_CP\"\nkind = \"const\""),
        "{}",
        lock
    );
    assert!(
        lock.contains("name = \"text::scalar\"\nkind = \"pred\""),
        "{}",
        lock
    );
    assert!(
        !lock.contains("The largest code point"),
        "doc comments are not approved"
    );
    let o = fastc(p.path(), &["spec", "list", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let defs: Vec<&str> = v["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        defs,
        [
            "text::MAX_CP",
            "text::all_scalar",
            "text::in",
            "text::scalar"
        ]
    );
    let o = fastc(p.path(), &["run"]);
    assert!(o.status.success(), "{}", text(&o));
    if z3() {
        let o = fastc(p.path(), &["spec", "check", "--json"]);
        assert!(o.status.success(), "{}", text(&o));
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        for s in v["specs"].as_array().unwrap() {
            for i in s["implementations"].as_array().unwrap() {
                assert_eq!(i["status"], "proven", "{}", s);
            }
        }
    }
}

/// A change to a constant or a predicate is weighed by the specs it
/// changes: weakening one weakens every spec that uses it.
#[test]
fn a_weakened_predicate_or_constant_is_caught() {
    if !z3() {
        return;
    }
    let p = project(&[("specs/text.fcs", TEXT_FCS), ("src/main.fc", TEXT_MAIN)]);
    let o = fastc(p.path(), &["spec", "approve", "--yes"]);
    assert!(o.status.success(), "{}", text(&o));
    let gate = |dir: &Path| {
        let specs = fastc::specfile::SpecSet::load_detached(dir).unwrap();
        fastc::specgate::check(dir, &specs, true).unwrap()
    };
    let state = |r: &fastc::specgate::GateReport, name: &str| {
        r.items
            .iter()
            .find(|i| i.name == name)
            .map(|i| i.state.as_str())
            .unwrap()
    };
    // A wider scalar: `@ensures(scalar(result))` promises less.
    let wider = TEXT_FCS.replace("!in(cp, 0xD800, 0xDFFF)", "!in(cp, 0xD800, 0xDBFF)");
    std::fs::write(p.path().join("specs/text.fcs"), &wider).unwrap();
    let r = gate(p.path());
    assert_eq!(state(&r, "text::scalar"), "weakened");
    assert_eq!(state(&r, "text::keep"), "approved");
    let o = fastc(p.path(), &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("text::scalar"), "{}", text(&o));
    // So is a larger constant.
    let larger = TEXT_FCS.replace("0x10FFFF", "0x1FFFFF");
    std::fs::write(p.path().join("specs/text.fcs"), &larger).unwrap();
    assert_eq!(state(&gate(p.path()), "text::MAX_CP"), "weakened");
    // An equivalent predicate is only a change.
    let same = TEXT_FCS.replace("(x >= lo) && (x <= hi)", "(x <= hi) && (x >= lo)");
    std::fs::write(p.path().join("specs/text.fcs"), &same).unwrap();
    let r = gate(p.path());
    assert_eq!(state(&r, "text::in"), "changed", "{:?}", r.items);
}

#[test]
fn spec_file_definition_errors() {
    let cases: &[(&str, &str)] = &[
        (
            "pred p(x: u32) = q(x);\npred q(x: u32) = p(x);\n@requires(p(x))\nspec fn f(x: u32) -> u32;\n",
            "predicate `m::p` uses itself: p -> q -> p",
        ),
        (
            "const K: f64 = 1.5;\n@requires(x > 0)\nspec fn f(x: u32) -> u32;\n",
            "is not an integer or bool",
        ),
        (
            "const K: u8 = 300;\n@requires(x > 0)\nspec fn f(x: u32) -> u32;\n",
            "in constant `m::K`",
        ),
        (
            "pred small(x: u8) = x < 10;\n@requires(small(x))\nspec fn f(x: u32) -> u32;\n",
            "in specs/m.fcs",
        ),
        (
            "type Pos = i32 where self > 0;\npred p(x: Pos) = x > 1;\n@requires(p(x))\nspec fn f(x: i32) -> i32;\n",
            "can only be a whole parameter or return type",
        ),
    ];
    for (fcs, want) in cases {
        let e = match fastc::specfile::check_source(fcs, "specs/m.fcs") {
            Ok(_) => panic!("accepted:\n{}", fcs),
            Err(e) => format!("{:?}", e),
        };
        assert!(e.contains(want), "want `{}` in\n{}\nfor\n{}", want, e, fcs);
    }
}

/// A predicate's quantifier variable never captures an argument: the
/// expansion renames it first.
#[test]
fn spec_predicates_do_not_capture_arguments() {
    let fcs = r#"pred above(s: slice(u32), v: u32) = forall(i in 0..s.len, at(s, i) > v);

@requires(forall(i in 0..t.len, above(s, at(t, i))))
@requires(t.len > 0)
@requires(s.len > 0)
@ensures(result > at(t, 0))
spec fn pick(s: slice(u32), t: slice(u32)) -> u32;
"#;
    let main = r#"@implements(m::pick)
fn pick(s: slice(u32), t: slice(u32)) -> u32 {
    return at(s, 0);
}

fn main() -> i32 {
    return 0;
}
"#;
    let p = project(&[("specs/m.fcs", fcs), ("src/main.fc", main)]);
    let o = fastc(p.path(), &["check", "src/main.fc"]);
    assert!(o.status.success(), "{}", text(&o));
    if z3() {
        let o = fastc(
            p.path(),
            &["prove", "src/main.fc", "--output-format", "json"],
        );
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let ens = v["obligations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["function"] == "pick" && o["clause"] == "ensures")
            .unwrap();
        assert_eq!(ens["status"], "proven", "{}", ens);
    }
}

/// A spec file with an opaque type (RFC 0017, #287) and a constant or a
/// predicate (RFC 0023, #371): the file is type-checked as fastC source
/// with a struct standing in for the opaque type (integration of #287
/// with #371).
#[test]
fn spec_predicates_work_beside_opaque_types() {
    let fcs = r#"type Store;

const LIMIT: u32 = 64;

pred small(n: u32) = n < LIMIT;

@requires(small(n))
@ensures(small(result))
spec fn keep(s: ref(Store), n: u32) -> u32;
"#;
    let main = r#"struct Table {
    count: u32,
}

@implements(m::keep)
fn keep(s: ref(Table), n: u32) -> u32 {
    discard(s);
    return n;
}

fn main() -> i32 {
    let t = Table { count: 0 };
    return cast(i32, keep(addr(t), 3)) - 3;
}
"#;
    let p = project(&[("specs/m.fcs", fcs), ("src/main.fc", main)]);
    let o = fastc(p.path(), &["check", "src/main.fc"]);
    assert!(o.status.success(), "{}", text(&o));
    // A predicate's argument of the wrong type is still caught.
    let bad = fcs.replace("@requires(small(n))", "@requires(small(s))");
    let p = project(&[("specs/m.fcs", &bad), ("src/main.fc", main)]);
    let o = fastc(p.path(), &["check", "src/main.fc"]);
    assert!(!o.status.success(), "accepted:\n{}", text(&o));
}

/// Editing a predicate re-proves the functions whose clauses call it.
#[test]
fn the_proof_cache_keys_on_inlined_callees() {
    if !z3() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = |bound: &str| {
        format!(
            "pred fine(x: i32) = x < {bound};\n\n@requires(fine(x))\n@ensures(result < 10)\nfn f(x: i32) -> i32 {{\n    return x;\n}}\n\nfn main() -> i32 {{ return 0; }}\n"
        )
    };
    let prove = |text: &str| {
        let cfg = DischargeConfig {
            enable: true,
            cache_root: Some(dir.path().to_path_buf()),
            ..DischargeConfig::default()
        };
        let (_, _, r) = fastc::compile_with_policy(
            text,
            "cache.fc",
            P10Config::relaxed(),
            &cfg,
            &VerifyPolicy::at(VerifyLevel::V2),
        )
        .unwrap();
        proven(ensures(&r, "f"))
    };
    assert!(prove(&src("10")));
    assert!(!prove(&src("11")), "a stale proof was reused");
}

/// A predicate as a function (RFC 0023): its expression gets one
/// obligation, that it never traps; once proven its C keeps no check
/// (so V3 accepts it), and until then every check stays.
#[test]
fn a_predicate_loses_its_checks_only_when_it_never_traps() {
    if !z3() {
        return;
    }
    let src = r#"
pred all_pos(s: slice(u8)) = forall(i in 0..s.len, at(s, i) > 0);
pred head_pos(s: slice(u8)) = at(s, 0) > 0;

fn main() -> i32 {
    let s: slice(u8) = bytes("");
    if (all_pos(s)) {
        if (head_pos(s)) {
            return 1;
        }
    }
    return 0;
}
"#;
    let (c, r) = compile_at(src, VerifyLevel::V2);
    let assert_of = |f: &str| {
        r.obligations
            .iter()
            .find(|o| o.function == f && o.kind == fastc::discharge::ObligationKind::Assert)
            .unwrap_or_else(|| panic!("no assert obligation for {}", f))
    };
    assert!(proven(assert_of("all_pos")));
    assert!(!proven(assert_of("head_pos")));
    let body = |name: &str| {
        let start = c
            .match_indices(&format!("bool {}(", name))
            .map(|(i, _)| i)
            .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
            .unwrap();
        let end = start + c[start..].find("\n}").unwrap();
        c[start..end].to_string()
    };
    assert!(!body("all_pos").contains("fc_trap"), "{}", body("all_pos"));
    assert!(body("head_pos").contains("fc_trap"), "{}", body("head_pos"));
    for status in run("pred_checks", &c) {
        assert!(
            common::is_trap(&status),
            "an empty slice's head is out of bounds: {:?}",
            status
        );
    }
}

/// `examples/spec_calls_demo.fc` passes V3: every contract with a call is
/// proven, a code call to a pure function gives its exact result, and the
/// quantified predicate keeps no check (RFC 0014).
#[test]
fn the_example_meets_v3() {
    if !z3() {
        return;
    }
    let path = common::workspace_root().join("examples/spec_calls_demo.fc");
    let src = std::fs::read_to_string(&path).unwrap();
    let cfg = DischargeConfig {
        enable: true,
        smt_budget_ms: 20_000,
        ..DischargeConfig::default()
    };
    let out = fastc::compile_verified(
        &src,
        "spec_calls_demo.fc",
        false,
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V3),
    );
    if let Err(e) = out {
        panic!("{:?}", e);
    }
}

/// The Pancake backend (#234) keeps calls in specifications out of its
/// fragment, a predicate's included: refused with a reason, never a
/// crash. A predicate without calls or quantifiers is ordinary code.
#[test]
fn the_pancake_backend_refuses_calls_in_specifications() {
    let refused = |src: &str| match fastc::compile_pancake(src, "p.fc", VerifyLevel::V1) {
        Ok(_) => panic!("accepted:\n{}", src),
        Err(e) => format!("{:?}", e),
    };
    let e = refused(
        "pred small(x: i32) = x < 10;\npred tiny(x: i32) = small(x) && (x < 5);\nfn main() -> i32 {\n    if (tiny(3)) {\n        return 0;\n    }\n    return 1;\n}\n",
    );
    assert!(e.contains("a call in a contract clause"), "{}", e);
    let e = refused(
        "pred small(x: i32) = x < 10;\n@requires(small(x))\nfn f(x: i32) -> i32 {\n    return x;\n}\nfn main() -> i32 {\n    return f(1) - 1;\n}\n",
    );
    assert!(e.contains("a call in a contract clause"), "{}", e);
    fastc::compile_pancake(
        "pred small(x: i32) = x < 10;\nfn main() -> i32 {\n    if (small(3)) {\n        return 0;\n    }\n    return 1;\n}\n",
        "p.fc",
        VerifyLevel::V1,
    )
    .unwrap();
}

const SHAPE: &str = "enum Shape { Circle(i32), Rect(i32, i32), Empty, }\n";

/// Sum types (RFC 0011) in a function a specification calls: the purity
/// and termination checks walk a `match`'s scrutinee and arms (and an
/// `if let`'s), and a `match` binder or a local that holds a function is
/// not the function of that name, so a contract can't reach an impure
/// function through one.
#[test]
fn sum_types_in_specification_functions_are_checked() {
    let cases: &[(&str, String, &str)] = &[
        (
            "a loop in an arm",
            format!(
                "{SHAPE}@purity(pure)\nfn area(s: Shape) -> i32 {{\n    match s {{\n        \
                 Shape_Circle(r) => {{ let i: i32 = 0; while (i < r) {{ i = i + 1; }} return i; }}\n        \
                 _ => {{ return 0; }}\n    }}\n}}\n@requires(area(s) > 0)\nfn f(s: Shape) -> i32 {{ return 1; }}\n"
            ),
            "it has a loop",
        ),
        (
            "recursion in an arm",
            format!(
                "{SHAPE}@purity(pure)\nfn rec(s: Shape) -> bool {{\n    match s {{\n        \
                 Shape_Circle(r) => {{ return rec(Shape_Circle(r - 1)); }}\n        \
                 _ => {{ return true; }}\n    }}\n}}\n@requires(rec(s))\nfn f(s: Shape) -> i32 {{ return 1; }}\n"
            ),
            "it is recursive (`rec` -> `rec`)",
        ),
        (
            "an unsafe block in an arm",
            format!(
                "{SHAPE}@purity(pure)\nfn u(s: Shape) -> bool {{\n    match s {{\n        \
                 Shape_Empty => {{ unsafe {{ }} return true; }}\n        \
                 _ => {{ return false; }}\n    }}\n}}\n@requires(u(s))\nfn f(s: Shape) -> i32 {{ return 1; }}\n"
            ),
            "it has an `unsafe` block",
        ),
        (
            "a store through a binder",
            "enum Slot { W(mref(i32)), N, }\n@purity(pure)\nfn w(s: Slot) -> bool {\n    match s {\n        \
             Slot_W(q) => { deref(q) = 1; return true; }\n        Slot_N => { return false; }\n    }\n}\n\
             @requires(w(s))\nfn f(s: Slot) -> i32 { return 1; }\n"
                .to_string(),
            "it writes memory (`deref(q) = ...`)",
        ),
        (
            "a binder that holds a function named like a pure one",
            "@purity(pure)\nfn g(x: i32) -> i32 { return x; }\n\
             enum Op { Apply(fn(i32) -> i32), Id, }\n@purity(pure)\nfn run(o: Op) -> i32 {\n    match o {\n        \
             Op_Apply(g) => { return g(1); }\n        Op_Id => { return 0; }\n    }\n}\n\
             @requires(run(o) > 0)\nfn f(o: Op) -> i32 { return 1; }\n"
                .to_string(),
            "it calls `g`, not a function named directly",
        ),
        (
            "an if let binder that holds a function named like a pure one",
            "@purity(pure)\nfn g(x: i32) -> i32 { return x; }\n\
             enum Op { Apply(fn(i32) -> i32), Id, }\n@purity(pure)\nfn run(o: Op) -> i32 {\n    \
             if let Op_Apply(g) = o { return g(1); }\n    return 0;\n}\n\
             @requires(run(o) > 0)\nfn f(o: Op) -> i32 { return 1; }\n"
                .to_string(),
            "it calls `g`, not a function named directly",
        ),
        (
            "a local that holds a function named like a pure one",
            "@purity(pure)\nfn g(x: i32) -> i32 { return x; }\nfn noisy(x: i32) -> i32 { return x; }\n\
             @purity(pure)\nfn run(x: i32) -> i32 {\n    let g: fn(i32) -> i32 = noisy;\n    return g(x);\n}\n\
             @requires(run(x) > 0)\nfn f(x: i32) -> i32 { return 1; }\n"
                .to_string(),
            "it calls `g`, not a function named directly",
        ),
    ];
    for (what, src, want) in cases {
        let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", src);
        let e = rejected(&src);
        assert!(
            e.contains(want),
            "{}: want `{}` in\n{}\nfor\n{}",
            what,
            want,
            e,
            src
        );
    }
}

/// A function a specification calls may build an enum value, `match` on
/// it and test it with `is`. The verifier inlines a body that reads only
/// tags (no binder) and proves what holds, never what doesn't; a body
/// that reads a payload is not inlined, and an enum value passed into a
/// clause's call is not modelled, so such a contract stays a runtime
/// check, and the check runs.
#[test]
fn sum_types_in_specification_functions_are_proven_or_checked() {
    let src = format!(
        "{SHAPE}
@purity(pure)
fn round(s: Shape) -> bool {{
    match s {{
        Shape_Circle(_) => {{ return true; }}
        _ => {{ return false; }}
    }}
}}

@purity(pure)
fn circle_of(r: i32) -> bool {{
    let s: Shape = Shape_Circle(r);
    return is(s, Shape_Circle);
}}

@purity(pure)
fn positive(x: i32) -> bool {{
    let s: Shape = Shape_Empty;
    if (x > 0) {{
        s = Shape_Circle(x);
    }}
    match s {{
        Shape_Circle(_) => {{ return true; }}
        Shape_Rect(_, _) => {{ return true; }}
        Shape_Empty => {{ return false; }}
    }}
}}

@purity(pure)
fn radius(s: Shape) -> i32 {{
    if let Shape_Circle(r) = s {{ return r; }}
    return 0;
}}

@ensures(circle_of(x))
fn keep(x: i32) -> i32 {{ return x; }}

@requires(x > 5)
@ensures(positive(x))
fn above(x: i32) -> i32 {{ return x; }}

@ensures(positive(x))
fn any(x: i32) -> i32 {{ return x; }}

@ensures(round(result))
fn wrong() -> Shape {{ return Shape_Empty; }}

@ensures(radius(result) == 4)
fn three() -> Shape {{ return Shape_Circle(3); }}

@requires(round(s))
fn need_round(s: Shape) -> i32 {{ return 1; }}

fn good_caller() -> i32 {{ return need_round(Shape_Circle(2)); }}
fn bad_caller() -> i32 {{ return need_round(Shape_Rect(1, 2)); }}

fn main() -> i32 {{
    discard(keep(2));
    discard(above(6));
    return good_caller() - 1;
}}
"
    );
    if z3() {
        let r = report(&src);
        assert!(proven(ensures(&r, "keep")), "{:?}", ensures(&r, "keep"));
        assert!(proven(ensures(&r, "above")), "{:?}", ensures(&r, "above"));
        assert!(!proven(ensures(&r, "any")), "{:?}", ensures(&r, "any"));
        assert!(!proven(ensures(&r, "wrong")), "{:?}", ensures(&r, "wrong"));
        // `radius` reads a payload: not inlined, so never proven (here
        // it is false), and the report says why.
        let three = ensures(&r, "three");
        assert!(!proven(three), "{:?}", three);
        assert!(
            format!("{:?}", three.status).contains("`radius` is not inlined"),
            "{:?}",
            three
        );
        assert!(!proven(obligation(&r, "bad_caller::call0->need_round", 0)));
    }
    let (c, _) = compile_at(&src, VerifyLevel::V1);
    for status in run("sum_types_ok", &c) {
        assert_eq!(status.code(), Some(0), "{:?}", status);
    }
    // The payload check runs: `three` returns a circle of radius 3.
    let violated = src.replace(
        "discard(keep(2));",
        "discard(keep(2));\n    discard(three());",
    );
    let (c, _) = compile_at(&violated, VerifyLevel::V1);
    for status in run("sum_types_violated", &c) {
        assert!(common::is_trap(&status), "{:?}", status);
    }
}

/// Floats in specification functions (RFC 0020 with RFC 0023): the float
/// builtins are not calls, a callee is inlined with its float operations
/// encoded as IEEE 754, and a NaN keeps `x == x` from being proven.
const FLOAT_PREDS: &str = r#"
pred eq(x: f64ieee) = x == x;
pred finite(x: f64ieee) = is_finite(x);
pred negative(x: f64ieee) = signbit(x);
pred nan(x: f64ieee) = is_nan(x);

@purity(pure)
fn bits_of(x: f64ieee) -> u64 {
    return bit_cast(u64, x);
}

@purity(pure)
fn pos_sum(x: f64ieee, y: f64ieee) -> bool {
    let s: f64ieee = x + y;
    return s > 0.0;
}

@purity(pure)
fn over_one(x: f64, y: f64) -> bool {
    return (x / y) > 1.0;
}

@purity(pure)
fn truncated(x: f64) -> i32 {
    return cast(i32, x);
}

@ensures(eq(result))
fn ident(x: f64ieee) -> f64ieee {
    return x;
}

@requires(!nan(x))
@ensures(eq(result))
fn ident_not_nan(x: f64ieee) -> f64ieee {
    return x;
}

@requires(finite(x))
@ensures(eq(result))
fn ident_finite(x: f64ieee) -> f64ieee {
    return x;
}

@requires(eq(x))
@ensures(!nan(result))
fn ident_eq(x: f64ieee) -> f64ieee {
    return x;
}

@purity(pure)
fn sign_clear(x: f64ieee) -> bool {
    if (is_nan(x)) {
        return true;
    }
    return !signbit(x);
}

@ensures(sign_clear(result))
fn absf(x: f64ieee) -> f64ieee {
    if (signbit(x)) {
        return -x;
    }
    return x;
}

@ensures(sign_clear(result))
fn absf_wrong(x: f64ieee) -> f64ieee {
    if (x < 0.0) {
        return -x;
    }
    return x;
}

@ensures(negative(result) != negative(x))
fn negate(x: f64ieee) -> f64ieee {
    return -x;
}

@ensures(bits_of(result) == (bits_of(x) ^ 0x8000000000000000))
fn negate_bits(x: f64ieee) -> f64ieee {
    return -x;
}

@ensures(bits_of(result) == bits_of(x))
fn negate_bits_wrong(x: f64ieee) -> f64ieee {
    return -x;
}

@requires(pos_sum(a, b))
@ensures(result > 0.0)
fn sum(a: f64ieee, b: f64ieee) -> f64ieee {
    return a + b;
}

@requires(pos_sum(a, b))
@ensures(result > a)
fn sum_wrong(a: f64ieee, b: f64ieee) -> f64ieee {
    return a + b;
}

@requires(over_one(a, b))
fn h(a: f64, b: f64) -> f64 {
    return a;
}

@requires(truncated(a) > 0)
fn t(a: f64) -> f64 {
    return a;
}

fn c1() -> f64 { return h(1.0, 0.0); }
fn c2() -> f64 { return h(4.0, 2.0); }
fn c3() -> f64 { return t(10000000000.0); }
fn c4() -> f64 { return t(3.5); }

fn main() -> i32 { return 0; }
"#;

#[test]
fn float_specification_functions_are_inlined_exactly() {
    if !z3() {
        return;
    }
    let r = report(FLOAT_PREDS);
    let status = |f: &str| format!("{:?}", ensures(&r, f).status);
    assert!(
        !proven(ensures(&r, "ident")),
        "`x == x` is false for a NaN: {}",
        status("ident")
    );
    assert!(
        matches!(ensures(&r, "ident").status, Status::Disproved { .. }),
        "{}",
        status("ident")
    );
    assert!(
        proven(ensures(&r, "ident_not_nan")),
        "{}",
        status("ident_not_nan")
    );
    assert!(
        proven(ensures(&r, "ident_finite")),
        "{}",
        status("ident_finite")
    );
    assert!(proven(ensures(&r, "ident_eq")), "{}", status("ident_eq"));
    // A branch on a float in the callee. `-0.0 < 0.0` is false, so
    // `absf_wrong` returns `-0.0` for `-0.0`.
    assert!(proven(ensures(&r, "absf")), "{}", status("absf"));
    assert!(
        matches!(ensures(&r, "absf_wrong").status, Status::Disproved { .. }),
        "{}",
        status("absf_wrong")
    );
    assert!(proven(ensures(&r, "negate")), "{}", status("negate"));
    assert!(
        proven(ensures(&r, "negate_bits")),
        "{}",
        status("negate_bits")
    );
    assert!(!proven(ensures(&r, "negate_bits_wrong")));
    // Float arithmetic in an inlined body.
    assert!(proven(ensures(&r, "sum")), "{}", status("sum"));
    assert!(!proven(ensures(&r, "sum_wrong")), "{}", status("sum_wrong"));
    // A trapping `f64` division or conversion in the callee is part of
    // the call.
    let site = |f: &str, callee: &str| proven(obligation(&r, &format!("{f}::call0->{callee}"), 0));
    assert!(!site("c1", "h"), "the callee divides by zero");
    assert!(site("c2", "h"));
    assert!(!site("c3", "t"), "the conversion overflows");
    assert!(site("c4", "t"));
}

#[test]
fn float_builtins_are_not_calls_but_calls_inside_them_are_checked() {
    // Accepted: `is_nan`, `is_finite`, `signbit` and `bit_cast` are
    // operators, not calls.
    fastc::check(&format!("{}\n", FLOAT_PREDS), "spec_calls.fc")
        .unwrap_or_else(|e| panic!("rejected: {:?}", e));
    // A call hidden in a float builtin's operand is still a call: a cycle
    // through it is recursion, an impure callee is refused.
    let cases: &[(&str, &str)] = &[
        (
            "@purity(pure)\nfn r(x: f64ieee) -> bool { return is_nan(f(x)); }\n@purity(pure)\nfn f(x: f64ieee) -> f64ieee {\n    if (r(x)) { return x; }\n    return x;\n}\n@requires(r(x))\nfn g(x: f64ieee) -> f64ieee { return x; }\n",
            "it is recursive",
        ),
        (
            "fn imp(x: f64ieee) -> f64ieee { return x; }\npred p(x: f64ieee) = signbit(imp(x));\n@requires(p(x))\nfn g(x: f64ieee) -> f64ieee { return x; }\n",
            "it is not `@purity(pure)`",
        ),
        (
            "fn imp(x: f64ieee) -> u64 { return bit_cast(u64, x); }\n@requires(bit_cast(f64ieee, imp(x)) == x)\nfn g(x: f64ieee) -> f64ieee { return x; }\n",
            "it is not `@purity(pure)`",
        ),
    ];
    for (src, want) in cases {
        let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", src);
        let e = rejected(&src);
        assert!(e.contains(want), "want `{}` in\n{}\nfor\n{}", want, e, src);
    }
}

#[test]
fn a_call_in_an_inlined_body_is_inlined() {
    // A specification function whose body returns (or binds) a call to
    // another one: the callee is inlined there too, not havocked, so the
    // body is a function of its arguments and its callers' contracts can
    // be proven (and assumed).
    if !z3() {
        return;
    }
    let src = "@purity(pure)\nfn lt10(x: i32) -> bool { return x < 10; }\n\
               @purity(pure)\nfn small(x: i32) -> bool {\n    return lt10(x);\n}\n\
               @purity(pure)\nfn tiny(x: i32) -> bool {\n    let s: bool = small(x + 5);\n    return s;\n}\n\
               @requires(small(x))\n@ensures(result < 10)\nfn f(x: i32) -> i32 { return x; }\n\
               @ensures(tiny(result))\nfn g() -> i32 { return 4; }\n\
               @ensures(tiny(result))\nfn h() -> i32 { return 5; }\n\
               fn main() -> i32 { return f(g()) - 4; }\n";
    let r = report(src);
    assert!(proven(ensures(&r, "f")), "{:#?}", ensures(&r, "f"));
    assert!(proven(ensures(&r, "g")), "{:#?}", ensures(&r, "g"));
    assert!(!proven(ensures(&r, "h")), "{:#?}", ensures(&r, "h"));
    assert!(proven(obligation(&r, "main::call0->f", 0)));
}

/// Does this compiler have `become` and integer `bit_cast` (RFC 0024)? The
/// tests of how they meet calls in specifications skip when it does not.
fn has_library_boundaries() -> bool {
    let probe = "fn down(n: u32) -> u32 {\n    if (n == 0) { return 0; }\n    become down(n - 1);\n}\n\
                 fn main() -> i32 { return bit_cast(i32, down(3)); }\n";
    let ok = fastc::check(probe, "probe.fc").is_ok();
    if !ok {
        eprintln!("skipping: no `become` / integer `bit_cast` (RFC 0024)");
    }
    ok
}

#[test]
fn become_in_a_function_a_specification_calls() {
    // `become` returns the call's result: to another specification
    // function it is a `return` of the call, inlined like one. To the
    // function itself it is recursion, which a specification function may
    // not have (RFC 0023: without a termination proof a call in a
    // contract must return).
    if !has_library_boundaries() {
        return;
    }
    let e = rejected(
        "@purity(pure)\nfn down(n: u32) -> bool {\n    if (n == 0) { return true; }\n    become down(n - 1);\n}\n\
         @requires(down(n))\nfn f(n: u32) -> u32 { return n; }\nfn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("it is recursive (`down` -> `down`)"), "{e}");
    let e = rejected(
        "@purity(pure)\nfn even(n: u32) -> bool {\n    if (n == 0) { return true; }\n    become odd(n - 1);\n}\n\
         @purity(pure)\nfn odd(n: u32) -> bool {\n    if (n == 0) { return false; }\n    become even(n - 1);\n}\n\
         @requires(even(n))\nfn f(n: u32) -> u32 { return n; }\nfn main() -> i32 { return 0; }\n",
    );
    assert!(e.contains("it is recursive"), "{e}");

    if !z3() {
        return;
    }
    let src = "@purity(pure)\nfn lt10(x: i32) -> bool { return x < 10; }\n\
               @purity(pure)\nfn small(x: i32) -> bool {\n    become lt10(x);\n}\n\
               @requires(small(x))\n@ensures(result < 10)\nfn f(x: i32) -> i32 { return x; }\n\
               @ensures(small(result))\nfn g() -> i32 { return 3; }\n\
               @ensures(small(result))\nfn h() -> i32 { return 30; }\n\
               fn main() -> i32 { return f(g()) - 3; }\n";
    let r = report(src);
    assert!(proven(ensures(&r, "f")), "{:#?}", ensures(&r, "f"));
    assert!(proven(ensures(&r, "g")), "{:#?}", ensures(&r, "g"));
    assert!(!proven(ensures(&r, "h")), "{:#?}", ensures(&r, "h"));
}

#[test]
fn integer_bit_cast_in_a_function_a_specification_calls() {
    // `bit_cast` is an operator: pure, it never traps, and the verifier
    // inlines it with the rest of the body. The callee's parameter is
    // named like the caller's other parameter: the inlined copy is
    // renamed apart, `bit_cast` included, or `x` below would be the
    // caller's unconstrained `x` and nothing would be proven.
    if !has_library_boundaries() || !z3() {
        return;
    }
    let src = "@purity(pure)\nfn as_signed(x: u32) -> i32 { return bit_cast(i32, x); }\n\
               @requires(y <= 100)\n@ensures(as_signed(result) >= 0)\nfn f(x: u32, y: u32) -> u32 { return y; }\n\
               @ensures(as_signed(result) >= 0)\nfn g(x: u32, y: u32) -> u32 { return y; }\n\
               fn main() -> i32 { return cast(i32, f(0, 7)) - 7; }\n";
    let r = report(src);
    assert!(proven(ensures(&r, "f")), "{:#?}", ensures(&r, "f"));
    assert!(!proven(ensures(&r, "g")), "{:#?}", ensures(&r, "g"));
}
