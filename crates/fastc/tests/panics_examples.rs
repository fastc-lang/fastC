//! `@panics(never)` backed by proofs (#179) and spec examples, `@example`
//! (#180).

use std::path::Path;
use std::process::{Command, Output, Stdio};

use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn cc() -> bool {
    Command::new(fastc::build::default_c_compiler())
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
        || cfg!(windows)
}

/// Compile at `level`, enforcing everything a build enforces.
fn build(src: &str, level: VerifyLevel) -> Result<String, String> {
    fastc::compile_verified(
        src,
        "t.fc",
        false,
        fastc::P10Config::standard(),
        &fastc::discharge::DischargeConfig::default(),
        &VerifyPolicy::at(level),
    )
    .map(|(c, _, _)| c)
    .map_err(|e| messages(&e))
}

/// Every message of an error with its help, unwrapped, one per line.
fn messages(e: &fastc::diag::CompileError) -> String {
    use miette::Diagnostic;
    let parts: Vec<&fastc::diag::CompileError> = match e {
        fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
        other => vec![other],
    };
    parts
        .iter()
        .map(|e| {
            let help = e.help().map(|h| h.to_string()).unwrap_or_default();
            format!("{} help: {}", e, help)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The discharge report of a compile that does not enforce anything.
fn report(src: &str) -> fastc::discharge::DischargeReport {
    let cfg = fastc::discharge::DischargeConfig {
        enable: true,
        ..Default::default()
    };
    fastc::compile_with_policy(
        src,
        "t.fc",
        fastc::P10Config::standard(),
        &cfg,
        &VerifyPolicy::default(),
    )
    .expect("compiles")
    .2
}

/// The C definition of `name` in `c`, up to its closing brace.
fn c_fn<'a>(c: &'a str, name: &str) -> &'a str {
    let head = format!(" {}(", name);
    let start = c
        .match_indices(&head)
        .map(|(i, _)| i)
        .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
        .unwrap_or_else(|| panic!("no definition of {} in:\n{}", name, c));
    let end = c[start..].find("\n}").map_or(c.len(), |e| start + e + 2);
    &c[start..end]
}

const UNGUARDED: &str = r#"
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(1, 2);
}
"#;

const GUARDED: &str = r#"
@requires((a >= -1000) && (a <= 1000))
@requires((b >= -1000) && (b <= 1000))
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(1, 2);
}
"#;

#[test]
fn an_unproven_overflow_fails_with_its_id_and_counterexample_at_every_level() {
    for level in [VerifyLevel::V1, VerifyLevel::V2, VerifyLevel::V3] {
        let err = build(UNGUARDED, level).expect_err("an i32 addition can overflow");
        // At V3 the V3 gate stops it first: since 1.6 (RFC 0014) an
        // unproven safety check fails V3 whether or not the function is
        // @panics(never).
        if level == VerifyLevel::V3 {
            assert!(err.contains("not proven at V3"), "{level}: {err}");
        } else {
            assert!(
                err.contains("`add` is @panics(never), but a trap may be reachable"),
                "{level}: {err}"
            );
        }
        assert!(err.contains("overflow `a + b`"), "{level}: {err}");
        let id = report(UNGUARDED).checks[0].id.clone();
        assert!(err.contains(&id), "{level}: no {id} in {err}");
        if z3() {
            assert!(
                err.contains("counterexample a=") || err.contains("for example a="),
                "{level}: {err}"
            );
        }
    }
}

#[test]
fn guarded_by_requires_it_passes_and_the_c_has_no_trap() {
    for level in [VerifyLevel::V1, VerifyLevel::V2, VerifyLevel::V3] {
        let c = build(GUARDED, level).unwrap_or_else(|e| panic!("{level}: {e}"));
        if level >= VerifyLevel::V2 {
            let body = c_fn(&c, "add");
            assert!(
                !body.contains("fc_trap") && !body.contains("fc_contract_fail"),
                "{level}: trap left in\n{body}"
            );
        }
    }
    let r = report(GUARDED);
    assert_eq!(r.panics.len(), 1);
    assert!(r.panics[0].proven, "{:?}", r.panics[0]);
}

#[test]
fn division_shift_and_bounds_are_trap_sites() {
    let src = r#"
@requires(d != 0)
@panics(never)
fn divide(a: i32, d: i32) -> i32 {
    return (a / d);
}

@panics(never)
fn shl(a: u32, n: u32) -> u32 {
    return (a << n);
}

@requires(i < s.len)
@panics(never)
fn pick(s: slice(i32), i: usize) -> i32 {
    return at(s, i);
}

@panics(never)
fn pick_any(s: slice(i32), i: usize) -> i32 {
    return at(s, i);
}

fn main() -> i32 {
    return divide(6, 3) - cast(i32, shl(cast(u32, 1), cast(u32, 2)));
}
"#;
    let err = build(src, VerifyLevel::V2).expect_err("three traps are reachable");
    // `MIN / -1` overflows even with a nonzero divisor.
    assert!(err.contains("div_by_zero `a / d`"), "{err}");
    assert!(err.contains("shift `a << n`"), "{err}");
    assert!(err.contains("`pick_any` is @panics(never)"), "{err}");
    assert!(!err.contains("`pick` is @panics(never)"), "{err}");
    if z3() {
        assert!(err.contains("a=-2147483648 d=-1"), "{err}");
    }
}

#[test]
fn callees_must_be_panics_never_themselves() {
    let src = r#"
fn helper(x: i32) -> i32 {
    return x;
}

@panics(never)
fn f(x: i32) -> i32 {
    return helper(x);
}

fn main() -> i32 {
    return f(1);
}
"#;
    let err = build(src, VerifyLevel::V2).expect_err("helper is not annotated");
    assert!(
        err.contains("callee `helper`: it calls `helper`, which is not @panics(never)"),
        "{err}"
    );
    let ok = src.replace("fn helper", "@panics(never)\nfn helper");
    build(&ok, VerifyLevel::V2).unwrap();

    // A caller's claim rests on its callee's.
    let bad = ok.replace(
        "    return x;\n}\n\n@panics",
        "    return (x + 1);\n}\n\n@panics",
    );
    let r = report(&bad);
    let f = r.panics.iter().find(|v| v.function == "f").unwrap();
    assert!(!f.proven);
    assert_eq!(f.blocking[0].status, "not_proven", "{:?}", f.blocking);
    let err = build(&bad, VerifyLevel::V2).expect_err("helper can overflow");
    assert!(err.contains("overflow `x + 1`"), "{err}");
    assert!(err.contains("whose @panics(never) is not proven"), "{err}");
}

#[test]
fn a_callee_s_precondition_is_a_trap_site() {
    let src = r#"
@requires(x > 0)
@panics(never)
fn g(x: i32) -> i32 {
    return x;
}

@panics(never)
fn f(x: i32) -> i32 {
    return g(x);
}

fn main() -> i32 {
    return f(1);
}
"#;
    let err = build(src, VerifyLevel::V2).expect_err("f may call g with x <= 0");
    assert!(err.contains("call_site `x > 0`"), "{err}");
    let ok = src.replace(
        "@panics(never)\nfn f",
        "@requires(x > 0)\n@panics(never)\nfn f",
    );
    build(&ok, VerifyLevel::V2).unwrap();
}

#[test]
fn string_scan_proves_both_bounds_and_rejects_one_past_the_end() {
    if !z3() {
        return;
    }
    let src = r#"
@panics(never)
fn scan(h: ref(Str), n: ref(Str)) -> bool {
    let hn = str::byte_count(h);
    let nn = str::byte_count(n);
    if nn > hn { return false; }
    let offset = hn - nn;
    let j: usize = 0;
    while j < nn {
        if str::byte_at(h, offset + j) != str::byte_at(n, j) { return false; }
        j += 1;
    }
    return true;
}
fn main() -> i32 { return 0; }
"#;
    build(src, VerifyLevel::V3).unwrap();
    for bad in [
        src.replace("j < nn", "j <= nn"),
        src.replace("offset + j", "offset + (j + 1)"),
    ] {
        let error = build(&bad, VerifyLevel::V3).unwrap_err();
        assert!(
            error.contains("scan::call0->str::byte_at") && error.contains("< h.len"),
            "{error}"
        );
    }
}

#[test]
fn string_byte_at_needs_a_proven_bound_for_never() {
    if !z3() {
        return;
    }
    let src = r#"
@panics(never)
@requires(i < s.len)
fn read(s: ref(Str), i: usize) -> u8 {
    return str::byte_at(s, i);
}
fn main() -> i32 { return 0; }
"#;
    build(src, VerifyLevel::V3).unwrap();
    let bad = src.replace("i < s.len", "i <= s.len");
    for level in [VerifyLevel::V2, VerifyLevel::V3] {
        let error = build(&bad, level).unwrap_err();
        assert!(
            error.contains("call_site") && error.contains("i < s.len"),
            "{error}"
        );
    }
}

#[test]
fn string_read_inherits_the_spec_bound_and_never_claim() {
    if !z3() {
        return;
    }
    let spec = "@requires(i < s.len)\n@panics(never)\nspec fn read(s: ref(Str), i: usize) -> u8;\n";
    let src = "@implements(text::read)\nfn read(s: ref(Str), i: usize) -> u8 { return str::byte_at(s, i); }\nfn main() -> i32 { return 0; }\n";
    let dir = project(&[("specs/text.fcs", spec), ("src/main.fc", src)]);
    let r = fastc::prove::prove_source(
        src,
        &dir.path().join("src/main.fc").display().to_string(),
        &fastc::prove::ProveRequest::default(),
    )
    .unwrap();
    assert_eq!(r.panics.len(), 1);
    assert!(
        r.panics[0].spec_bound && r.panics[0].proven,
        "{:?}",
        r.panics[0]
    );
}

#[test]
fn library_callees_are_judged_by_their_generated_c() {
    // `io::println` reaches only the runtime: trap-free, with the runtime
    // helper listed as an assumption.
    let ok = r#"
use io::println;

@panics(never)
fn hello() -> i32 {
    println(cstr("hi"));
    return 0;
}

fn main() -> i32 {
    return hello();
}
"#;
    build(ok, VerifyLevel::V2).unwrap();
    let r = report(ok);
    assert!(r.panics[0].proven);
    assert!(
        r.panics[0]
            .assumes
            .iter()
            .any(|a| a.starts_with("runtime: ")),
        "{:?}",
        r.panics[0].assumes
    );

    // `math::abs_i32` keeps its overflow check (`abs(MIN)` traps).
    let bad = r#"
@panics(never)
fn magnitude(x: i32) -> i32 {
    return math::abs_i32(x);
}

fn main() -> i32 {
    return magnitude(-1) - 1;
}
"#;
    let err = build(bad, VerifyLevel::V2).expect_err("a prelude function may trap");
    assert!(
        err.contains("callee `math::abs_i32`: it calls `math::abs_i32`, which may trap"),
        "{err}"
    );
}

#[test]
fn an_unmodelled_body_fails_the_claim() {
    let src = r#"
@panics(never)
fn f(x: i32) -> i32 {
    switch (x) {
        case 0: {
            return 1;
        }
        default: {
            return 2;
        }
    }
}

fn main() -> i32 {
    return f(0);
}
"#;
    let err = build(src, VerifyLevel::V2).expect_err("switch is not modelled");
    assert!(err.contains("unmodelled_body"), "{err}");
}

#[test]
fn a_body_that_can_fall_off_its_end_traps_there() {
    let src = r#"
@panics(never)
fn f(x: i32) -> i32 {
    if (x > 0) {
        return 1;
    }
}

fn main() -> i32 {
    return f(1);
}
"#;
    let err = build(src, VerifyLevel::V2).expect_err("f(0) reaches the end");
    assert!(err.contains("missing_return"), "{err}");
    // With an `else`, every path returns.
    let ok = src.replace(
        "        return 1;\n    }\n",
        "        return 1;\n    } else {\n        return 0;\n    }\n",
    );
    build(&ok, VerifyLevel::V2).unwrap();
}

#[test]
fn no_explicit_keeps_the_old_meaning() {
    let src = UNGUARDED.replace("@panics(never)", "@panics(no_explicit)");
    build(&src, VerifyLevel::V2).unwrap();
    let explicit = r#"
extern "C" {
    unsafe fn abort() -> void;
}

@panics(no_explicit)
fn boom() -> i32 {
    unsafe {
        abort();
    }
    return 0;
}

fn main() -> i32 {
    return boom();
}
"#;
    let err = build(explicit, VerifyLevel::V2).expect_err("abort is an explicit trap");
    assert!(
        err.contains("@panics(no_explicit) function 'boom' reaches 'abort'"),
        "{err}"
    );
    // The formatter keeps the new argument.
    let f = fastc::format(&src, "t.fc").unwrap();
    assert!(f.contains("@panics(no_explicit)"), "{f}");
}

#[test]
fn the_report_lists_verdicts_blocking_sites_and_assumptions() {
    let r = report(UNGUARDED);
    let json: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    let p = &json["panics"][0];
    assert_eq!(p["function"], "add");
    assert_eq!(p["status"], "not_proven");
    assert_eq!(p["blocking"][0]["kind"], "overflow");
    assert!(p["blocking"][0]["id"].as_str().unwrap().starts_with("PO-"));
    if z3() {
        assert!(p["blocking"][0]["counterexample"]["a"].is_i64());
    }
    let v = fastc::verify::verdict_json(
        &r,
        VerifyLevel::V2,
        "test",
        &fastc::verify::VerifyPolicy::at(VerifyLevel::V2),
    );
    assert_eq!(v["passes"], false, "{v}");
    assert_eq!(v["panics_blocking"][0]["function"], "add");
    // A file without `@panics(never)` has no `panics` member at all.
    let plain = report("fn main() -> i32 { return 0; }");
    let json: serde_json::Value = serde_json::from_str(&plain.to_json()).unwrap();
    assert!(json.get("panics").is_none());
}

#[test]
fn prove_exits_one_on_an_unproven_claim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.fc");
    std::fs::write(&path, UNGUARDED).unwrap();
    let out = fastc_cli(dir.path(), &["prove", "t.fc"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("@panics(never) add: NOT proven"),
        "{}",
        text(&out)
    );
    std::fs::write(&path, GUARDED).unwrap();
    let out = fastc_cli(dir.path(), &["prove", "t.fc", "--output-format", "json"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["panics"][0]["status"], "proven");
    assert_eq!(v["verdict"]["passes"], true);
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

// ------------------------------------------------------------------
// @example (#180)
// ------------------------------------------------------------------

const WEAK_CLAMP: &str = r#"
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@example(clamp(5, 0, 3) == 3)
@example(clamp(-1, 0, 3) == 0)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

fn main() -> i32 {
    return clamp(1, 0, 3);
}
"#;

const STRONG_ENSURES: &str = "@ensures((result >= lo) && (result <= hi))\n\
     @ensures((x < lo) || ((x > hi) || (result == x)))\n\
     @ensures((x >= lo) || (result == lo))\n\
     @ensures((x <= hi) || (result == hi))";

fn statuses(r: &fastc::discharge::DischargeReport) -> Vec<(String, &'static str)> {
    r.examples
        .iter()
        .map(|e| (e.text.clone(), e.status.as_str()))
        .collect()
}

#[test]
fn a_weak_contract_leaves_an_example_underdetermined() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let r = report(WEAK_CLAMP);
    assert_eq!(
        statuses(&r),
        vec![
            ("clamp(5, 0, 3) == 3".to_string(), "underdetermined"),
            ("clamp(-1, 0, 3) == 0".to_string(), "underdetermined"),
        ]
    );
    // The alternative is a result the contract allows and the example
    // does not: anything in [0, 3] but 3.
    let fastc::examples::ExampleStatus::Underdetermined { alternative } = &r.examples[0].status
    else {
        unreachable!()
    };
    let alt: i32 = alternative.parse().unwrap();
    assert!((0..3).contains(&alt), "{alt}");
    let err = build(WEAK_CLAMP, VerifyLevel::V2).expect_err("examples not entailed");
    assert!(
        err.contains("underdetermined: the contract also allows result ="),
        "{err}"
    );

    let strong = WEAK_CLAMP.replace("@ensures((result >= lo) && (result <= hi))", STRONG_ENSURES);
    let r = report(&strong);
    assert!(
        r.examples.iter().all(|e| e.status.as_str() == "entailed"),
        "{:?}",
        statuses(&r)
    );
    build(&strong, VerifyLevel::V3).unwrap();
}

#[test]
fn every_example_status() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@requires(x >= 0)
@ensures(result == (x + 1))
@example(inc(1) == 2)
@example(inc(1) == 3)
@example(inc(-1) == 0)
@example(inc(2147483647) == 0)
fn inc(x: i32) -> i32 {
    return (x + 1);
}

@ensures(result == !b)
@example(not(true) == false)
fn not(b: bool) -> bool {
    return !b;
}

fn main() -> i32 {
    return inc(1);
}
"#;
    let r = report(src);
    let got = statuses(&r);
    let want = [
        ("inc(1) == 2", "entailed"),
        ("inc(1) == 3", "contradicted"),
        ("inc(-1) == 0", "violates_requires"),
        // `x + 1` overflows here: no result satisfies the clause.
        ("inc(2147483647) == 0", "contradicted"),
        ("not(true) == false", "entailed"),
    ];
    assert_eq!(
        got,
        want.iter()
            .map(|(t, s)| (t.to_string(), *s))
            .collect::<Vec<_>>()
    );
    let json: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(json["examples"][0]["status"], "entailed");
    assert_eq!(json["examples"][1]["status"], "contradicted");
}

#[test]
fn malformed_examples_are_errors_even_in_fastc_check() {
    let src = r#"
@example(inc(y) == 2)
@example(inc(1, 2) == 2)
@example(other(1) == 2)
@example(inc(1) > 2)
fn inc(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return inc(1);
}
"#;
    let err = messages(&fastc::check(src, "t.fc").unwrap_err());
    for want in [
        "malformed @example on 'inc': argument `x`: `y` is not a literal",
        "`inc` takes 1 argument, the example passes 2",
        "an example on `inc` must call `inc`, not `other`",
        "an example is `name(arg, ...) == value`",
    ] {
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn examples_round_trip_through_fmt() {
    let src = "@requires(x >= 0)\n@example(f(1) == 1)\n@example(f((2 + 3)) == 5)\nfn f(x: i32) -> i32 {\n    return x;\n}\n";
    let out = fastc::format(src, "t.fc").unwrap();
    assert_eq!(out, src);
}

/// A project with `files`.
fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

const SPEC: &str = "/// Clamp `x` into `[lo, hi]`.\n\
     @requires(lo <= hi)\n\
     @ensures((result >= lo) && (result <= hi))\n\
     @ensures((x < lo) || ((x > hi) || (result == x)))\n\
     @ensures((x >= lo) || (result == lo))\n\
     @ensures((x <= hi) || (result == hi))\n\
     @example(clamp(5, 0, 3) == 3)\n\
     @example(clamp(-1, 0, 3) == 0)\n\
     @panics(never)\n\
     spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;\n";

const IMPL: &str = r#"
@implements(math::clamp)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

fn main() -> i32 {
    return clamp(1, 0, 3) - 1;
}
"#;

#[test]
fn spec_examples_are_checked_inherited_and_approved() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = project(&[("specs/math.fcs", SPEC), ("src/main.fc", IMPL)]);
    let out = fastc_cli(dir.path(), &["spec", "check", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let ex = &v["specs"][0]["examples"];
    assert_eq!(ex[0]["status"], "entailed", "{v}");
    assert_eq!(ex[1]["status"], "entailed", "{v}");

    // The implementation inherits the examples and @panics(never).
    let r = fastc::prove::prove_source(
        IMPL,
        &dir.path().join("src/main.fc").display().to_string(),
        &fastc::prove::ProveRequest::default(),
    )
    .unwrap();
    assert_eq!(r.examples.len(), 2);
    assert_eq!(r.panics.len(), 1);
    assert!(r.panics[0].proven, "{:?}", r.panics[0]);

    // Approve, then remove an example: the gate flags a weakening.
    let out = fastc_cli(dir.path(), &["spec", "approve", "--yes"]);
    assert!(out.status.success(), "{}", text(&out));
    let out = fastc_cli(dir.path(), &["spec", "check"]);
    assert!(out.status.success(), "{}", text(&out));
    std::fs::write(
        dir.path().join("specs/math.fcs"),
        SPEC.replace("@example(clamp(-1, 0, 3) == 0)\n", ""),
    )
    .unwrap();
    let out = fastc_cli(dir.path(), &["spec", "check", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let item = &v["gate"]["items"][0];
    assert_eq!(item["state"], "weakened", "{v}");
    assert_eq!(item["findings"][0]["kind"], "example-removed", "{v}");

    // Editing one is a change too; dropping @panics(never) a weakening.
    std::fs::write(
        dir.path().join("specs/math.fcs"),
        SPEC.replace("@panics(never)\n", ""),
    )
    .unwrap();
    let out = fastc_cli(dir.path(), &["spec", "check", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["gate"]["items"][0]["state"], "weakened", "{v}");
    assert_eq!(
        v["gate"]["items"][0]["findings"][0]["kind"], "panics-removed",
        "{v}"
    );
}

#[test]
fn an_implementation_cannot_weaken_the_spec_s_panics_never() {
    let dir = project(&[
        ("specs/math.fcs", SPEC),
        (
            "src/main.fc",
            &IMPL.replace("@implements", "@panics(no_explicit)\n@implements"),
        ),
    ]);
    let path = dir.path().join("src/main.fc");
    let src = std::fs::read_to_string(&path).unwrap();
    let err = fastc::check(&src, &path.display().to_string()).unwrap_err();
    let msg = messages(&err);
    assert!(msg.contains("the spec says @panics(never)"), "{msg}");
}

#[test]
fn v3_verified_implementations_pass_their_entailed_examples_when_run() {
    if !z3() || !cc() {
        eprintln!("skipping: needs z3 and a C compiler");
        return;
    }
    // Every implementation that verifies at V3 must return what its
    // entailed examples say: a disagreement would be a soundness bug.
    let dir = project(&[("specs/math.fcs", SPEC), ("src/main.fc", IMPL)]);
    let path = dir.path().join("src/main.fc");
    let file = path.display().to_string();
    let policy = VerifyPolicy::at(VerifyLevel::V3);
    let cfg = fastc::discharge::DischargeConfig {
        enable: true,
        ..Default::default()
    };
    // It verifies at V3, with every example entailed.
    let (_, _, r) = fastc::compile_verified(
        IMPL,
        &file,
        false,
        fastc::P10Config::standard(),
        &cfg,
        &policy,
    )
    .unwrap();
    assert!(r.examples.iter().all(|e| e.status.as_str() == "entailed"));
    let runs =
        fastc::examples::run(IMPL, &file, &cfg, &policy, &dir.path().join("build/ex")).unwrap();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|o| o.outcome == "pass"), "{runs:?}");

    // `fastc spec check --run-examples` runs them too, and catches a body
    // that disagrees (here at V1, where nothing is proven).
    let out = fastc_cli(dir.path(), &["spec", "check", "--run-examples", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["example_runs"][0]["outcome"], "pass", "{v}");
    let wrong = IMPL.replace("        return hi;", "        return (hi - 1);");
    let runs = fastc::examples::run(
        &wrong,
        &file,
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V1),
        &dir.path().join("build/ex2"),
    )
    .unwrap();
    assert_eq!(runs[0].outcome, "trap", "{runs:?}");
}

#[test]
fn hashmap_default_constructors_are_nontrapping() {
    build(
        "@panics(never)
fn make_map() -> HashMap[i32, i32] {
    return hashmap::new_map(0, 0);
}
@panics(never)
fn reserved() -> HashMap[i32, i32] {
    return hashmap::with_cap_map(0, 0, cast(usize, 8));
}
fn main() -> i32 {
    let a: HashMap[i32, i32] = make_map();
    let b: HashMap[i32, i32] = reserved();
    hashmap::release_map(addrm(a));
    hashmap::release_map(addrm(b));
    return 0;
}",
        VerifyLevel::V2,
    )
    .unwrap();
}
