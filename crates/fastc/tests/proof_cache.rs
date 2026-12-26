//! Function-level proof cache (#26).
//!
//! Each test discharges a file twice against the same cache directory and
//! checks, by counting function-cache misses and Z3 processes, that only
//! the functions affected by an edit are proven again, and that the cached
//! report is identical to a fresh, uncached one.

use std::path::PathBuf;

use fastc::discharge::{CacheStats, DischargeConfig, DischargeReport, cache_stats};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// A fresh cache directory, removed when dropped (#140).
fn fresh_dir(name: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("fastc_fncache_{name}_"))
        .tempdir()
        .unwrap()
}

fn cfg(root: Option<PathBuf>) -> DischargeConfig {
    DischargeConfig {
        enable: true,
        syntactic: true,
        smt_budget_ms: 2000,
        smt_rlimit: fastc::discharge::DEFAULT_SMT_RLIMIT,
        smt_rlimit_max: None,
        cache_root: root,
        lint_smt: false,
        ..Default::default()
    }
}

/// Compile `src` through the real pipeline (typecheck, mono, discharge
/// with the type table VIR needs) and return the discharge report.
fn discharge(src: &str, cfg: &DischargeConfig) -> DischargeReport {
    let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", src);
    let (_c, _h, report) = fastc::compile_with_p10_and_discharge(
        &src,
        "test.fc",
        false,
        fastc::P10Config::standard(),
        cfg,
    )
    .expect("compile");
    report
}

/// Discharge `src` and return the report plus what the caches did.
fn run(src: &str, root: Option<PathBuf>) -> (DischargeReport, CacheStats) {
    let before = cache_stats();
    let report = discharge(src, &cfg(root));
    let after = cache_stats();
    (
        report,
        CacheStats {
            function_hits: after.function_hits - before.function_hits,
            function_misses: after.function_misses - before.function_misses,
            z3_runs: after.z3_runs - before.z3_runs,
        },
    )
}

/// Everything a consumer of the report can see, spans included.
fn snapshot(r: &DischargeReport) -> String {
    let spans: Vec<String> = r
        .obligations
        .iter()
        .map(|o| format!("{}:{:?}", o.id, o.span))
        .collect();
    format!("{}\n{}", r.to_json(), spans.join("\n"))
}

/// The cached report must equal what an uncached run produces now.
fn assert_matches_uncached(src: &str, cached: &DischargeReport) {
    let (fresh, _) = run(src, None);
    assert_eq!(snapshot(cached), snapshot(&fresh), "cached report is stale");
}

#[test]
fn operand_order_edits_do_not_reuse_a_proof_for_a_later_read() {
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("operand_order");
    let after = r#"
@ensures(result == 0)
@ensures(deref(dst) == 2)
fn reset(dst: mref(i32)) -> i32 {
    deref(dst) = 2;
    return 0;
}
@ensures(result == 2)
fn read_value() -> i32 {
    let x: i32 = 1;
    return reset(addrm(x)) + x;
}
"#;
    let before = after.replace("reset(addrm(x)) + x", "x + reset(addrm(x))");
    for (text, proven) in [(after, true), (before.as_str(), false), (after, true)] {
        let (report, _) = run(text, Some(dir.path().to_owned()));
        assert_matches_uncached(text, &report);
        let post = report
            .obligations
            .iter()
            .find(|o| {
                o.function == "read_value" && o.kind == fastc::discharge::ObligationKind::Ensures
            })
            .unwrap();
        assert_eq!(
            matches!(post.status, fastc::discharge::Status::Proven { .. }),
            proven
        );
    }
}

#[test]
fn reordered_fields_do_not_reuse_pre_mutation_refinements() {
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("field_order");
    let before = r#"
type Pos = i32 where self > 0;
struct Pair { a: i32, b: Pos, }
@ensures(deref(p) == 0)
fn reset(p: mref(i32)) -> i32 { deref(p) = 0; return 1; }
fn read_value() -> i32 {
    let x: i32 = 1;
    let pair = Pair { b: x, a: reset(addrm(x)) };
    return pair.b;
}
"#;
    let after = before.replace("b: x, a: reset(addrm(x))", "a: reset(addrm(x)), b: x");
    for (text, safe) in [(before, true), (after.as_str(), false), (before, true)] {
        let (report, _) = run(text, Some(dir.path().to_owned()));
        assert_matches_uncached(text, &report);
        let field = report
            .obligations
            .iter()
            .find(|o| {
                o.function == "read_value" && o.kind == fastc::discharge::ObligationKind::Refinement
            })
            .unwrap();
        assert_eq!(
            matches!(field.status, fastc::discharge::Status::Proven { .. }),
            safe
        );
    }
}

#[test]
fn copied_length_changes_invalidate_the_range_proof() {
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("copy_range");
    let src = r#"
fn copy() -> usize {
    let v: Vec[u8] = vec::from_slice(bytes("abc"));
    let part: Vec[u8] = vec::copy_range(addr(v), 1, 3);
    let n = vec::len(addr(part));
    vec::release(addrm(part));
    vec::release(addrm(v));
    return n;
}
"#;
    let shorter = src.replace("abc", "ab");
    for (text, safe) in [(src, true), (shorter.as_str(), false), (src, true)] {
        let (r, _) = run(text, Some(dir.path().to_owned()));
        assert_matches_uncached(text, &r);
        let bounds: Vec<_> = r
            .obligations
            .iter()
            .filter(|o| o.function.contains("->vec__copy_range"))
            .collect();
        assert!(!bounds.is_empty());
        assert_eq!(
            bounds
                .iter()
                .all(|o| matches!(o.status, fastc::discharge::Status::Proven { .. })),
            safe
        );
    }
}

const BASE: &str = r#"
@ensures(result > x)
fn inc(x: i32) -> i32 {
    return x + 1;
}

@requires(x < 1000)
fn use_inc(x: i32) -> i32 {
    return inc(x);
}

@ensures(result >= 0)
fn clamp_pos(x: i32) -> i32 {
    return x;
}

@requires(a >= 0)
@requires(b >= 0)
@requires(a < 1000)
@requires(b < 1000)
@ensures(result >= a)
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}
"#;

#[test]
fn warm_run_skips_z3_and_matches_cold_run() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = fresh_dir("warm");
    let (cold, s1) = run(BASE, Some(dir.path().to_path_buf()));
    assert_eq!(s1.function_misses, 4);
    assert_eq!(s1.function_hits, 0);
    assert!(s1.z3_runs > 0, "cold run should call z3");

    let (warm, s2) = run(BASE, Some(dir.path().to_path_buf()));
    assert_eq!(s2.function_hits, 4);
    assert_eq!(s2.function_misses, 0);
    assert_eq!(s2.z3_runs, 0, "a warm run must not call z3");
    assert_eq!(snapshot(&cold), snapshot(&warm));

    // The disproved clause keeps its counterexample and suggestion.
    let json = warm.to_json();
    assert!(json.contains("\"counterexample\""), "{}", json);
    assert!(json.contains("\"suggestion\""), "{}", json);
}

#[test]
fn editing_a_body_reproves_only_that_function() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = fresh_dir("body");
    run(BASE, Some(dir.path().to_path_buf()));

    // New body, same contracts: callers keep their records.
    let edited = BASE.replace("return a + b;", "return b + a;");
    let (report, s) = run(&edited, Some(dir.path().to_path_buf()));
    assert_eq!(s.function_misses, 1, "only `add` is re-proven");
    assert_eq!(s.function_hits, 3);
    assert_eq!(s.z3_runs, 1, "one new query: add's @ensures");
    assert_matches_uncached(&edited, &report);
}

#[test]
fn changing_a_callee_ensures_invalidates_its_callers() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = fresh_dir("ensures");
    run(BASE, Some(dir.path().to_path_buf()));

    let edited = BASE.replace("@ensures(result > x)", "@ensures(result >= x)");
    let (report, s) = run(&edited, Some(dir.path().to_path_buf()));
    assert_eq!(
        s.function_misses, 2,
        "`inc` and its caller `use_inc` are re-proven"
    );
    assert_eq!(s.function_hits, 2, "`clamp_pos` and `add` are untouched");
    assert_matches_uncached(&edited, &report);
}

#[test]
fn changing_a_callee_requires_updates_call_site_verdicts() {
    let dir = fresh_dir("requires");
    let src = r#"
@requires(x > 0)
fn need_pos(x: i32) -> i32 {
    return x;
}

fn call_it() -> i32 {
    return need_pos(5);
}
"#;
    let (before, _) = run(src, Some(dir.path().to_path_buf()));
    assert_eq!(before.disproved_count(), 0);

    // The call site `need_pos(5)` stops being safe. A stale record from
    // the first run would still say it is proven.
    let edited = src.replace("@requires(x > 0)", "@requires(x > 10)");
    let (after, s) = run(&edited, Some(dir.path().to_path_buf()));
    assert_eq!(s.function_misses, 2);
    assert_matches_uncached(&edited, &after);
    let site = after
        .obligations
        .iter()
        .find(|o| o.function.contains("->need_pos"))
        .expect("call-site obligation");
    assert!(
        !matches!(site.status, fastc::discharge::Status::Proven { .. }),
        "{:?}",
        site.status
    );
}

#[test]
fn moving_code_keeps_hits_and_reports_current_spans() {
    let dir = fresh_dir("spans");
    run(BASE, Some(dir.path().to_path_buf()));

    // Shift every function down and reformat one; nothing semantic changes.
    let moved = format!(
        "// a comment\n\n\n{}",
        BASE.replace("return x + 1;", "return   x + 1 ;")
    );
    let (report, s) = run(&moved, Some(dir.path().to_path_buf()));
    assert_eq!(s.function_misses, 0);
    assert_eq!(s.function_hits, 4);
    assert_eq!(s.z3_runs, 0);
    assert_matches_uncached(&moved, &report);
}

#[test]
fn solver_config_is_part_of_the_key() {
    let dir = fresh_dir("config");
    run(BASE, Some(dir.path().to_path_buf()));
    // Z3's resource limit decides verdicts (#141), so it is in the key.
    let before = cache_stats();
    let _ = discharge(
        BASE,
        &DischargeConfig {
            smt_rlimit: 1_234_567,
            smt_rlimit_max: None,
            ..cfg(Some(dir.path().to_path_buf()))
        },
    );
    let s = cache_stats();
    assert_eq!(s.function_hits - before.function_hits, 0);
    assert_eq!(s.function_misses - before.function_misses, 4);
    // The wall-clock safety net does not: a record is only stored when
    // no query hit it, and then it changed nothing.
    let before = cache_stats();
    let _ = discharge(
        BASE,
        &DischargeConfig {
            smt_budget_ms: 54_321,
            ..cfg(Some(dir.path().to_path_buf()))
        },
    );
    let s = cache_stats();
    assert_eq!(s.function_hits - before.function_hits, 4);
    assert_eq!(s.function_misses - before.function_misses, 0);
}

#[test]
fn a_type_change_elsewhere_reproves_an_unchanged_function() {
    // `get`'s text is the same in both versions, but `p.x` changes type,
    // and so does what its contract means. A hit keyed on the text alone
    // would serve the old verdict.
    let dir = fresh_dir("types");
    let src = r#"
struct P { x: i32 }

@ensures(result >= 0)
fn get(p: P) -> i64 {
    return cast(i64, p.x);
}
"#;
    run(src, Some(dir.path().to_path_buf()));
    let (_, again) = run(src, Some(dir.path().to_path_buf()));
    assert_eq!(again.function_misses, 0);

    let edited = src.replace("struct P { x: i32 }", "struct P { x: u32 }");
    let (report, s) = run(&edited, Some(dir.path().to_path_buf()));
    assert_eq!(s.function_misses, 1, "`get` is re-proven");
    assert_eq!(s.function_hits, 0);
    assert_matches_uncached(&edited, &report);
}

/// Two modules with the same function names, and a third calling into
/// the first by path (#231).
const MODULES: &str = r#"
mod a {
    @requires(x > 0)
    pub fn need_pos(x: i32) -> i32 {
        return x;
    }

    pub fn call_it() -> i32 {
        return need_pos(5);
    }
}

mod b {
    @requires(x > 0)
    pub fn need_pos(x: i32) -> i32 {
        return x;
    }

    pub fn call_it() -> i32 {
        return need_pos(5);
    }
}

mod c {
    pub fn call_a() -> i32 {
        return a::need_pos(5);
    }
}

fn call_root() -> i32 {
    return b::need_pos(5);
}
"#;

#[test]
fn a_contract_edit_leaves_same_named_functions_of_other_modules_cached() {
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("modules");
    let (before, _) = run(MODULES, Some(dir.path().to_path_buf()));
    assert_eq!(before.disproved_count(), 0);

    // `a::need_pos(5)` stops being safe, in `a::call_it` and in
    // `c::call_a`; `b` and the root caller of `b::need_pos` are untouched.
    let edited = MODULES.replacen("@requires(x > 0)", "@requires(x > 10)", 1);
    let (after, s) = run(&edited, Some(dir.path().to_path_buf()));
    assert_eq!(
        s.function_misses, 3,
        "a::need_pos, a::call_it and c::call_a are re-proven"
    );
    assert_eq!(
        s.function_hits, 3,
        "b::need_pos, b::call_it and call_root stay cached"
    );
    assert_matches_uncached(&edited, &after);
    for caller in ["a::call_it", "c::call_a"] {
        let site = after
            .obligations
            .iter()
            .find(|o| o.function.starts_with(&format!("{caller}::")) && o.function.contains("->"))
            .unwrap_or_else(|| panic!("call-site obligation of {caller}"));
        assert!(
            !matches!(site.status, fastc::discharge::Status::Proven { .. }),
            "{caller}: {:?}",
            site.status
        );
    }
}

#[test]
fn a_contract_edit_reaches_a_caller_in_the_root_module() {
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("modules_root");
    run(MODULES, Some(dir.path().to_path_buf()));
    // The second `@requires(x > 0)` is `b::need_pos`'s.
    let edited = MODULES
        .replacen("@requires(x > 0)", "@requires(x > 1)", 1)
        .replacen("@requires(x > 0)", "@requires(x > 10)", 1);
    let (after, _) = run(&edited, Some(dir.path().to_path_buf()));
    assert_matches_uncached(&edited, &after);
    let site = after
        .obligations
        .iter()
        .find(|o| o.function.starts_with("call_root::") && o.function.contains("->"))
        .expect("call-site obligation of call_root");
    assert!(
        !matches!(site.status, fastc::discharge::Status::Proven { .. }),
        "{:?}",
        site.status
    );
}

#[test]
fn a_proof_bundle_records_every_query_of_a_parallel_discharge() {
    if !z3_available() {
        return;
    }
    // Enough functions for the discharge to use several proof threads,
    // each with an `@ensures` only the SMT tier proves.
    let src: String = (0..24)
        .map(|i| {
            format!(
                "@requires((x >= 0) && (x <= 1000))\n@ensures(result == (x * 2))\nfn twice{i}(x: i32) -> i32 {{\n    return (x + x);\n}}\n\n"
            )
        })
        .collect();
    let dir = fresh_dir("bundle");
    // Warm caches: recording must still see every query (#184).
    run(&src, Some(dir.path().to_path_buf()));
    fastc::discharge::start_recording();
    let (report, _) = run(&src, Some(dir.path().to_path_buf()));
    let queries = fastc::discharge::stop_recording();
    let smt: Vec<_> = report
        .obligations
        .iter()
        .filter(|o| {
            matches!(
                o.status,
                fastc::discharge::Status::Proven {
                    tier: fastc::discharge::Tier::Smt
                }
            )
        })
        .collect();
    assert!(smt.len() >= 24, "{} obligations proven by SMT", smt.len());
    for o in smt {
        assert!(
            queries.iter().any(|q| q.obligations.contains(&o.id)),
            "{} ({}) has no recorded query",
            o.id,
            o.function
        );
    }
}

/// A call keeps the caller's slice elements only when the callee never
/// writes memory (RFC 0012), a property of the callee's body, not its
/// signature: a callee that starts writing re-proves its callers.
#[test]
fn a_callee_that_starts_writing_a_slice_reproves_its_callers() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const PURE: &str = r#"
fn peek(s: slice(u8)) -> i32 {
    return 0;
}

@requires(s.len > cast(usize, 0))
@requires(at(s, cast(usize, 0)) == cast(u8, 7))
@ensures(result == 7)
fn caller(s: slice(u8)) -> i32 {
    let r: i32 = peek(s);
    return cast(i32, at(s, cast(usize, 0)));
}
"#;
    let ensures_proven = |r: &DischargeReport| {
        r.obligations
            .iter()
            .find(|o| o.function == "caller" && o.kind == fastc::discharge::ObligationKind::Ensures)
            .map(|o| matches!(o.status, fastc::discharge::Status::Proven { .. }))
            .expect("caller's @ensures")
    };
    let dir = fresh_dir("writes");
    let (first, _) = run(PURE, Some(dir.path().to_path_buf()));
    assert!(ensures_proven(&first), "{}", first.to_json());

    let writes = PURE.replace(
        "    return 0;\n",
        "    if (s.len > cast(usize, 0)) {\n        at(s, cast(usize, 0)) = cast(u8, 1);\n    }\n    return 0;\n",
    );
    let (report, s) = run(&writes, Some(dir.path().to_path_buf()));
    assert_eq!(s.function_misses, 2, "`peek` and its caller are re-proven");
    assert!(!ensures_proven(&report), "{}", report.to_json());
    assert_matches_uncached(&writes, &report);
}

#[test]
fn length_accessor_body_is_part_of_the_callee_interface() {
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("length_accessor");
    for body in ["(deref(v)).len", "0", "(deref(v)).len"] {
        let src = format!(
            "fn size(v: ref(Vec[i32])) -> usize {{ return {body}; }}
@requires((deref(v)).len > 0)
@ensures(result > 0)
fn caller(v: ref(Vec[i32])) -> usize {{ return size(v); }}
"
        );
        let (report, _) = run(&src, Some(dir.path().to_path_buf()));
        assert_matches_uncached(&src, &report);
        let o = report
            .obligations
            .iter()
            .find(|o| o.function == "caller" && o.kind == fastc::discharge::ObligationKind::Ensures)
            .unwrap();
        assert_eq!(
            matches!(o.status, fastc::discharge::Status::Proven { .. }),
            body != "0"
        );
    }
}

#[test]
fn changing_range_inclusivity_invalidates_the_proof() {
    use fastc::discharge::{ObligationKind, Status};
    if !z3_available() {
        return;
    }
    let dir = fresh_dir("membership");
    for (range, inclusive) in [("0..=3", true), ("0.. 3", false), ("0..=3", true)] {
        let src = format!("@ensures(result in {range}) fn pick() -> i32 {{ return 3; }}");
        let (report, _) = run(&src, Some(dir.path().to_path_buf()));
        assert_matches_uncached(&src, &report);
        let goal = report
            .obligations
            .iter()
            .find(|o| o.function == "pick" && o.kind == ObligationKind::Ensures)
            .expect("membership postcondition");
        assert!(matches!(
            (inclusive, &goal.status),
            (true, Status::Proven { .. }) | (false, Status::Disproved { .. })
        ));
    }
}

/// Adding a variant to an enum with payloads changes what `is(..)` means
/// for its last variant (RFC 0011), without changing the function's text:
/// the function cache must miss, and the verdict must follow the enum.
#[test]
fn enum_variants_are_in_the_key() {
    if !z3_available() {
        eprintln!("skipping: z3 not available");
        return;
    }
    let dir = fresh_dir("enum_variants");
    let root = Some(dir.path().to_path_buf());
    let body = "@ensures(is(result, E_A) || is(result, E_B))\nfn pass(e: E) -> E { return e; }\n";
    let two = format!("enum E {{ A(i32), B, }}\n{body}");
    let three = format!("enum E {{ A(i32), B, C, }}\n{body}");
    let proven = |r: &DischargeReport| {
        r.obligations
            .iter()
            .find(|o| o.function == "pass")
            .map(|o| matches!(o.status, fastc::discharge::Status::Proven { .. }))
            .expect("an obligation for pass")
    };
    let (r, _) = run(&two, root.clone());
    assert!(proven(&r), "two variants: proven");
    let (r, _) = run(&two, root.clone());
    assert!(proven(&r), "two variants again: proven");
    let (r, stats) = run(&three, root.clone());
    assert!(!proven(&r), "three variants: not proven");
    assert_eq!(stats.function_hits, 0, "a stale hit for pass");
}
