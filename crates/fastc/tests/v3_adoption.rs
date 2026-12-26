//! V3 adoption (#285): suggestions are proven before they are offered,
//! `fastc fix --v3` applies only those, and it never weakens a contract.

use std::path::Path;
use std::process::{Command, Output};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn fastc(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir).env("XDG_CACHE_HOME", dir.join("xdg"));
    cmd
}

fn json(out: &Output) -> serde_json::Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "bad JSON ({e}): {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// Demo code of the kind #285 measured: arithmetic on unbounded
/// parameters, a helper whose result the caller computes with, a counting
/// loop. `double` takes an `mref`, so it is not transparent (#285): its
/// caller knows its result only through an `@ensures`.
const DEMO: &str = "\
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn double(value: i32, calls: mref(i32)) -> i32 {
    return value * 2;
}

fn count_to(n: i32) -> i32 {
    let total: i32 = 0;
    for (let i: i32 = 0; i < n; i += 1) {
        total = total + 1;
    }
    return total;
}

fn main() -> i32 {
    let x: i32 = add(2, 3);
    let n: i32 = 0;
    let y: i32 = double(21, addrm(n)) - 42;
    return ((x - 5) + y) + (count_to(3) - 3);
}
";

fn write(dir: &Path, name: &str, src: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, src).unwrap();
    p
}

fn fix(dir: &Path, file: &str, extra: &[&str]) -> serde_json::Value {
    let out = fastc(dir)
        .args(["fix", "--v3", file, "--output-format", "json"])
        .args(extra)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    json(&out)
}

fn passes_v3(dir: &Path, file: &str) -> bool {
    let out = fastc(dir)
        .args([
            "prove",
            file,
            "--level",
            "V3",
            "--no-suggest",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    json(&out)["verdict"]["passes"] == true
}

#[test]
fn migration_checks_the_file_on_disk_and_reports_the_preview() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir(dir.join("src")).unwrap();
    write(
        dir,
        "fastc.toml",
        "[package]\nname = \"migration\"\nversion = \"0.1.0\"\n",
    );
    let source = "fn add(a: i32, b: i32) -> i32 {\n    return a + b;\n}\nfn main() -> i32 {\n    return add(1, 2);\n}\n";
    let source = source.replace('\n', "\r\n");
    let path = write(dir, "src/main.fc", &source);
    let run = |args: &[&str]| {
        fastc(dir)
            .args(["migrate", "--output-format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    let dry = run(&[]);
    assert_eq!(dry.status.code(), Some(1), "{dry:?}");
    let report = json(&dry);
    assert_eq!(report["passes"], false);
    assert_eq!(report["before"]["passes"], false);
    assert_eq!(report["after"]["passes"], true, "{report}");
    assert_eq!(report["written"], false);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    let applied = run(&["--write"]);
    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(json(&applied)["written"], true);
    let edited = std::fs::read_to_string(&path).unwrap();
    assert!(edited.contains("@requires"));
    assert!(!edited.replace("\r\n", "").contains('\n'));
    assert!(passes_v3(dir, "src/main.fc"));
    let again = run(&["--write"]);
    assert!(again.status.success());
    assert_eq!(json(&again)["written"], false);
}

#[test]
fn migration_rejects_a_broken_manifest_before_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(dir, "fastc.toml", "[verification\n");
    let file = write(dir, "demo.fc", DEMO);
    let out = fastc(dir)
        .args(["migrate", "demo.fc", "--write"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("fastc.toml"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), DEMO);
}

#[test]
fn migration_and_fix_count_stubs_even_without_clause_blockers() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let src = "@stub\nfn unfinished() -> i32 {\n    return 0;\n}\nfn main() -> i32 {\n    return unfinished();\n}\n";
    write(dir, "demo.fc", src);
    let out = fastc(dir)
        .args([
            "migrate",
            "demo.fc",
            "--trials",
            "0",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report = json(&out);
    assert_eq!(
        report["after"]["stubs_blocking"][0], "unfinished",
        "{report}"
    );
    assert_eq!(report["passes"], false);
    assert_eq!(fix(dir, "demo.fc", &[])["passes"], false);
}

#[test]
fn switch_return_coverage_requires_a_default_and_no_escape() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let source = include_str!("../../../examples/switch_example.fc");
    write(tmp.path(), "switch.fc", source);
    assert!(passes_v3(tmp.path(), "switch.fc"));
    for replacement in ["break;", "if (x == 2) { break; } return 20;"] {
        let broken = source.replace("return 20;", replacement);
        assert_ne!(broken, source);
        write(tmp.path(), "switch.fc", &broken);
        assert!(!passes_v3(tmp.path(), "switch.fc"));
    }
    let missing = source.replace("default: { return 0; }", "");
    assert_ne!(missing, source);
    write(tmp.path(), "switch.fc", &missing);
    assert!(!passes_v3(tmp.path(), "switch.fc"));
    let nested = include_str!("../../../examples/advanced/state_machine.fc");
    write(tmp.path(), "switch.fc", nested);
    assert!(passes_v3(tmp.path(), "switch.fc"));
    let broken = nested.replacen("return LightState_Green;", "break;", 1);
    assert_ne!(nested, broken);
    write(tmp.path(), "switch.fc", &broken);
    assert!(!passes_v3(tmp.path(), "switch.fc"));
}

#[test]
fn generic_vector_reads_of_named_values_keep_the_index_obligation() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let source = r#"
struct Token { kind: u8, }
enum Event { Start, Stop, }
fn lookup[T](v: ref(Vec[T]), i: usize) -> opt(T) {
    if i < vec::len(v) {
        let x = vec::get(v, i);
        return some(x);
    }
    return none(T);
}
fn token(v: ref(Vec[Token]), i: usize) -> opt(Token) { return lookup(v, i); }
fn event(v: ref(Vec[Event]), i: usize) -> opt(Event) { return lookup(v, i); }
fn main() -> i32 { return 0; }
"#;
    write(tmp.path(), "lookup.fc", source);
    assert!(passes_v3(tmp.path(), "lookup.fc"));
    write(
        tmp.path(),
        "lookup.fc",
        &source.replace("i < vec", "i <= vec"),
    );
    assert!(!passes_v3(tmp.path(), "lookup.fc"));
    write(tmp.path(), "lookup.fc", source);
    assert!(passes_v3(tmp.path(), "lookup.fc"));
}

#[test]
fn scalar_generic_instances_have_independent_proofs() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let source = include_str!("../../../examples/generic_id.fc");
    write(tmp.path(), "generic.fc", source);
    assert!(passes_v3(tmp.path(), "generic.fc"));

    // Same two instantiations, but now the caller really can overflow.
    let overflow = source.replace("id(7)", "id(2147483647)");
    assert_ne!(source, overflow);
    write(tmp.path(), "generic.fc", &overflow);
    assert!(!passes_v3(tmp.path(), "generic.fc"));

    // Reuse the cache and keep the original inputs, but break the contract.
    let wrong = source.replace("result == x", "result != x");
    assert_ne!(source, wrong);
    write(tmp.path(), "generic.fc", &wrong);
    assert!(!passes_v3(tmp.path(), "generic.fc"));
}

#[test]
fn fix_v3_adds_proven_invariants_ensures_and_requires() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let file = write(tmp.path(), "demo.fc", DEMO);
    assert!(!passes_v3(tmp.path(), "demo.fc"));

    // Dry run: nothing written.
    let dry = fix(tmp.path(), "demo.fc", &[]);
    assert_eq!(dry["written"], false);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), DEMO);
    let added = dry["added"].as_array().unwrap();
    let has = |kind: &str, function: &str, clause: &str| {
        added.iter().any(|a| {
            a["kind"] == kind
                && a["function"] == function
                && a["clauses"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c.as_str() == Some(clause))
        })
    };
    assert!(has("invariant", "count_to", "total <= i"), "{dry}");
    assert!(has("ensures", "double", "result == (value * 2)"), "{dry}");
    assert!(
        has(
            "requires",
            "add",
            "((cast(i64, a) + cast(i64, b)) >= -2147483648) && ((cast(i64, a) + cast(i64, b)) <= 2147483647)"
        ),
        "{dry}"
    );
    for a in added {
        assert_eq!(a["proven"], true);
        assert!(!a["unblocks"].as_array().unwrap().is_empty(), "{a}");
    }
    let before = dry["blocking_before"].as_u64().unwrap();
    let after = dry["blocking_after"].as_u64().unwrap();
    assert!(after < before, "{dry}");

    // --write: the same clauses land in the file, and it proves better.
    let wrote = fix(tmp.path(), "demo.fc", &["--write"]);
    assert_eq!(wrote["written"], true);
    assert_eq!(wrote["added"], dry["added"]);
    let fixed = std::fs::read_to_string(&file).unwrap();
    assert!(
        fixed.contains("@invariant(total <= i)\n    for (let i"),
        "{fixed}"
    );
    assert!(
        fixed.contains(
            "@ensures(result == (value * 2))\n\
             @requires((value >= -1073741824) && (value <= 1073741823))\n\
             fn double("
        ),
        "{fixed}"
    );
    // Nothing existing changed: removing the added lines gives the input.
    let without: String = fixed
        .lines()
        .filter(|l| !l.trim_start().starts_with('@'))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(without, DEMO);
    // A second run finds nothing more to add (idempotent).
    let again = fix(tmp.path(), "demo.fc", &["--write"]);
    assert_eq!(again["added"].as_array().unwrap().len(), 0, "{again}");
    assert_eq!(again["blocking_before"], wrote["blocking_after"]);
}

#[test]
fn a_function_with_a_contract_never_gets_a_requires() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // `@ensures(result > x)` is the given contract. The overflow of `x + 1`
    // would disappear with `@requires(x <= 2147483646)`, but that weakens
    // the contract (callers could no longer pass 2147483647), so fix --v3
    // must not add it, and the obligation keeps blocking.
    const CONTRACTED: &str = "\
@ensures(result > x)
fn next(x: i32) -> i32 {
    return x + 1;
}

fn main() -> i32 {
    return next(1) - 2;
}
";
    let tmp = tempfile::tempdir().unwrap();
    let file = write(tmp.path(), "c.fc", CONTRACTED);
    let out = fix(tmp.path(), "c.fc", &["--write"]);
    let fixed = std::fs::read_to_string(&file).unwrap();
    assert!(!fixed.contains("@requires"), "{fixed}");
    for a in out["added"].as_array().unwrap() {
        assert_ne!(a["kind"], "requires", "{out}");
    }
    assert!(!passes_v3(tmp.path(), "c.fc"));
    // `fastc diff --deny-weakening` agrees: nothing weakened.
    let old = write(tmp.path(), "old.fc", CONTRACTED);
    let diff = fastc(tmp.path())
        .args(["diff", "--deny-weakening"])
        .arg(&old)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        diff.status.success(),
        "{}{}",
        String::from_utf8_lossy(&diff.stdout),
        String::from_utf8_lossy(&diff.stderr)
    );
}

#[test]
fn an_unencoded_requires_is_not_suggested_again() {
    // #386: `@requires(n > 0)` would make the `@ensures` hold, but the
    // function already requires it, inside a clause the verifier can't
    // encode. Neither `fastc prove` nor `fastc fix --v3` suggests it again,
    // and the goal keeps blocking V3 (it is not proven).
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const UNENCODED: &str = "\
struct P {
    x: i32,
    y: i32,
}

@requires((n > 0) && (p.x > 0))
@ensures(result > 0)
fn first(p: P, n: i32) -> i32 {
    return n;
}

fn main() -> i32 {
    return 0;
}
";
    let tmp = tempfile::tempdir().unwrap();
    let file = write(tmp.path(), "u.fc", UNENCODED);
    let out = fastc(tmp.path())
        .args(["prove", "u.fc", "--level", "V3", "--output-format", "json"])
        .output()
        .unwrap();
    let v = json(&out);
    assert_eq!(v["verdict"]["passes"], false, "{v:#}");
    let text = v.to_string();
    assert!(!text.contains("\"suggestion\""), "{text}");
    assert!(!text.contains("@requires(n > 0)"), "{text}");
    let out = fix(tmp.path(), "u.fc", &["--write"]);
    assert_eq!(out["added"].as_array().map_or(0, Vec::len), 0, "{out}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), UNENCODED);
    assert!(!passes_v3(tmp.path(), "u.fc"));
}

#[test]
fn requires_are_exactly_the_no_trap_condition() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const DIV: &str = "\
fn ratio(a: i32, b: i32) -> i32 {
    if (b == 0) {
        return 0;
    }
    return a / b;
}

fn main() -> i32 {
    return ratio(10, 2) - 5;
}
";
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "d.fc", DIV);
    let out = fix(tmp.path(), "d.fc", &["--write"]);
    let req: Vec<&serde_json::Value> = out["added"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "requires")
        .collect();
    assert_eq!(req.len(), 1, "{out}");
    // Only `MIN / -1` traps once `b == 0` returned early: the clause rules
    // out exactly that, and says nothing about `b == 0`.
    assert_eq!(
        req[0]["clauses"][0], "(b == 0) || ((a >= -2147483647) || (b != -1))",
        "{out}"
    );
    assert!(passes_v3(tmp.path(), "d.fc"));
}

#[test]
fn prove_lists_suggestions_only_when_v3_fails() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "demo.fc", DEMO);
    let prove = |extra: &[&str]| {
        json(
            &fastc(tmp.path())
                .args(["prove", "demo.fc", "--output-format", "json"])
                .args(extra)
                .output()
                .unwrap(),
        )
    };
    let v3 = prove(&["--level", "V3"]);
    let s = v3["suggestions"].as_array().expect("suggestions at V3");
    assert!(!s.is_empty());
    for x in s {
        assert_eq!(x["proven"], true);
        assert!(x["insert"].as_str().unwrap().contains('@'));
    }
    assert!(
        prove(&["--level", "V3", "--no-suggest"])
            .get("suggestions")
            .is_none()
    );
    assert!(prove(&["--level", "V2"]).get("suggestions").is_none());

    // Text: one line per suggestion, naming the fix command.
    let text = fastc(tmp.path())
        .args(["prove", "demo.fc", "--level", "V3"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("suggestion (proven): add"), "{stdout}");
    assert!(stdout.contains("fastc fix --v3 --write"), "{stdout}");
}

#[test]
fn a_candidate_that_does_not_help_is_not_offered() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // `i <= n` is a true invariant here, but the check that blocks is the
    // `total` accumulator over arbitrary elements: no candidate proves it,
    // so nothing is suggested (and fix --v3 changes nothing).
    const SUM: &str = "\
fn sum(xs: ref(Vec[i32])) -> i32 {
    let total: i32 = 0;
    let n: usize = vec::len(xs);
    for (let i: usize = 0; i < n; i += 1) {
        total = total + vec::get(xs, i);
    }
    return total;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    return sum(addr(v)) - 1;
}
";
    let tmp = tempfile::tempdir().unwrap();
    let file = write(tmp.path(), "s.fc", SUM);
    let out = fix(tmp.path(), "s.fc", &["--write"]);
    for a in out["added"].as_array().unwrap() {
        assert!(!a["unblocks"].as_array().unwrap().is_empty(), "{out}");
    }
    let fixed = std::fs::read_to_string(&file).unwrap();
    assert!(!fixed.contains("@requires"), "{fixed}");
    assert!(!passes_v3(tmp.path(), "s.fc"));
}

#[test]
fn parameter_reads_get_solver_checked_bounds() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = write(
        tmp.path(),
        "reads.fc",
        "fn get(s: slice(i32), i: usize) -> i32 { return at(s, i); }\nfn read(v: ref(Vec[i32]), i: usize) -> i32 { return vec::get(v, i); }\n",
    );
    let out = fix(tmp.path(), "reads.fc", &["--write"]);
    assert_eq!(out["blocking_before"], 2, "{out}");
    assert_eq!(out["blocking_after"], 0, "{out}");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("@requires(i < s.len)"), "{text}");
    assert!(text.contains("@requires(i < v.len)"), "{text}");
    assert!(passes_v3(tmp.path(), "reads.fc"));
}

#[test]
fn prove_attributes_assert_cast_to_its_clause() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "casts.fc",
        "fn f(y: i8) -> i8 {
    if (y >= cast(i8, 0)) {
        @assert(((y / cast(i8, 2)) * cast(i8, 2)) <= y);
    }
    @assert(cast(i8, cast(u32, y)) == y);
    return y;
}
",
    );
    let run = |extra: &[&str]| {
        fastc(tmp.path())
            .args(["prove", "casts.fc", "--level", "V3", "--no-suggest"])
            .args(extra)
            .output()
            .unwrap()
    };
    let out = run(&[]);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for expected in [
        "cast(i8, cast(u32, y)) in @assert(",
        "may not fit",
        "at line 5",
        "y=-",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(!text.contains("DISPROVED"), "{text}");
    let report = json(&run(&["--output-format", "json"]));
    let obs = report["obligations"].as_array().unwrap();
    assert_eq!(obs.len(), 2, "{report}");
    assert_eq!(obs[0]["status"], "runtime", "{report}");
    assert_eq!(obs[1]["status"], "disproved", "{report}");
    assert!(obs[0]["solver_model"]["y"].as_i64().unwrap() < 0);
    assert!(obs[1]["counterexample"]["y"].as_i64().unwrap() < 0);
    for ob in obs {
        assert_eq!(ob["runtime_check"], true, "{ob}");
        assert!(ob["reason"].as_str().unwrap().contains("at line 5"), "{ob}");
    }
    assert!(!report.to_string().contains("condition false"), "{report}");
}

#[test]
fn prove_keeps_a_real_assert_failure_with_a_guarded_cast() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "guard.fc",
        "fn f(y: i8) -> i8 {
    @assert((y < cast(i8, 0)) || (cast(i8, cast(u32, y)) != y));
    return y;
}
",
    );
    let out = fastc(tmp.path())
        .args([
            "prove",
            "guard.fc",
            "--level",
            "V3",
            "--no-suggest",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    let report = json(&out);
    let ob = &report["obligations"][0];
    assert_eq!(ob["status"], "disproved", "{report}");
    assert!(ob["counterexample"]["y"].as_i64().unwrap() >= 0);
    assert!(
        ob["reason"].as_str().unwrap().contains("condition false"),
        "{ob}"
    );
    assert!(
        !ob["reason"].as_str().unwrap().contains("may not fit"),
        "{ob}"
    );
}

#[test]
fn prove_explains_loop_models_and_attributes_cast_to_its_invariant() {
    if !z3_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "loop.fc",
        "fn count(n: usize) -> i64 {
    let i: usize = 0;
    let words: i64 = 0;
    @invariant(i <= n)
    @invariant(words <= cast(i64, i))
    while (i < n) {
        words = words + cast(i64, 1);
        i += 1;
    }
    return words;
}
",
    );
    let out = fastc(tmp.path())
        .args(["prove", "loop.fc", "--level", "V3", "--no-suggest"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for expected in [
        "loop.fc:7:17: PO-",
        "overflow `words + cast(i64, 1)`",
        "loop.words=",
        "may not be reachable",
        "wider type",
        "cast(i64, i) in this invariant may not fit",
        "bound i or use matching types",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(
        text.lines()
            .any(|l| l.contains("invariant_preserved i <= n") && l.contains("proven")),
        "{text}"
    );
    let report = fastc(tmp.path())
        .args([
            "prove",
            "loop.fc",
            "--level",
            "V3",
            "--no-suggest",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    let report = json(&report);
    let check = &report["checks"][0];
    assert_eq!(check["status"], "runtime");
    assert!(check["solver_model"]["loop.words"].is_number(), "{check}");
    assert!(check["help"].as_str().unwrap().contains("wider type"));
    assert!(check.get("counterexample").is_none());
}

/// The verdict of `fastc prove --level V3` on `src`, and the clauses of
/// its blocking obligations.
fn v3_blocking(src: &str) -> (bool, Vec<String>) {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "m.fc", src);
    let out = fastc(tmp.path())
        .args([
            "prove",
            "m.fc",
            "--level",
            "V3",
            "--no-suggest",
            "--output-format",
            "json",
        ])
        .output()
        .unwrap();
    let v = json(&out);
    let clauses = v["verdict"]["blocking"]
        .as_array()
        .map(|b| {
            b.iter()
                .map(|o| format!("{} {}", o["clause"].as_str().unwrap_or("?"), o["goal"]))
                .collect()
        })
        .unwrap_or_default();
    (v["verdict"]["passes"] == true, clauses)
}

/// #285: the result of a transparent helper (short, loop-free, reads
/// only its arguments) is its body's value at the call, without an
/// `@ensures`; and a check that really fires on that value still fails.
#[test]
fn transparent_helpers_model_their_results_exactly() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const HELPERS: &str = "\
fn smaller(a: i32, b: i32) -> i32 {
    if (a < b) {
        return a;
    }
    return b;
}

fn is_small(x: i32) -> bool {
    return x < 10;
}

fn main() -> i32 {
    let m: i32 = smaller(3, 7);
    if (is_small(m)) {
        return m - 3;
    }
    return 1;
}
";
    let (passes, blocking) = v3_blocking(HELPERS);
    assert!(passes, "{blocking:?}");
    // `smaller(3, 7) - 3` is 0: dividing by it traps, and V3 says so.
    let bad = HELPERS.replace("return m - 3;", "return 100 / (m - 3);");
    let (passes, blocking) = v3_blocking(&bad);
    assert!(!passes, "a division by zero passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // A helper that writes through a reference is not transparent: its
    // caller doesn't know what it returns.
    let writes = "\
fn bump(c: mref(i32)) -> i32 {
    deref(c) = 1;
    return 3;
}

fn main() -> i32 {
    let n: i32 = 0;
    return 100 / (bump(addrm(n)) - 2);
}
";
    let (passes, _) = v3_blocking(writes);
    assert!(!passes, "the result of a non-transparent call was assumed");
}

/// #285: the elements of a local `Vec` changed only through the prelude's
/// value operations are known exactly; an unmodelled reordering forgets
/// them, and a vector handed to anything else is not tracked.
#[test]
fn local_vec_elements_are_tracked_soundly() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let prog = |body: &str| {
        format!(
            "fn main() -> i32 {{\n\
             let v: Vec[i32] = vec::new(0);\n\
             vec::push(addrm(v), 5);\n\
             vec::push(addrm(v), 1);\n\
             {body}\n\
             }}\n"
        )
    };
    // Exact after two pushes, and through `vec::set`.
    let (passes, blocking) = v3_blocking(&prog(
        "let r: i32 = vec::get(addr(v), cast(usize, 1)) - 1;\n\
         vec::set(addrm(v), cast(usize, 0), 9);\n\
         let s: i32 = vec::get(addr(v), cast(usize, 0)) - 9;\n\
         vec::release(addrm(v));\n\
         return r + s;",
    ));
    assert!(passes, "{blocking:?}");
    // Replacement updates exactly one slot. Its returned old value is
    // still unknown, so callers cannot confuse it with the new value.
    let replaced = prog(
        "let old = vec::replace(addrm(v), 0, 9);\n\
         let n = vec::len(addr(v));\n\
         let first = vec::get(addr(v), cast(usize, 0));\n\
         let second = vec::get(addr(v), cast(usize, 1));\n\
         @assert(n == cast(usize, 2));\n\
         @assert(first == 9);\n\
         @assert(second == 1);\n\
         vec::release(addrm(v));\n\
         return old;",
    );
    let (passes, blocking) = v3_blocking(&replaced);
    assert!(passes, "{blocking:?}");
    for bad in [
        replaced.replace("== 9", "== 5"),
        replaced.replace("== 1", "== 9"),
        replaced.replace("addrm(v), 0, 9", "addrm(v), 2, 9"),
        replaced.replace("return old;", "@assert(old == 9); return old;"),
    ] {
        assert!(!v3_blocking(&bad).0, "{bad}");
    }
    let swapped = prog(
        "vec::swap(addrm(v), 0, 1);\n\
         vec::swap(addrm(v), 1, 1);\n\
         let a = vec::get(addr(v), 0);\n\
         let b = vec::get(addr(v), 1);\n\
         @assert(a == 1);\n\
         @assert(b == 5);\n\
         vec::release(addrm(v));\n\
         return 0;",
    );
    let (passes, blocking) = v3_blocking(&swapped);
    assert!(passes, "{blocking:?}");
    for bad in [
        swapped.replace("a == 1", "a == 5"),
        swapped.replace("b == 5", "b == 1"),
        swapped.replace("0, 1);", "0, 2);"),
    ] {
        assert!(!v3_blocking(&bad).0, "{bad}");
    }
    // A real trap on the second element is still found.
    let (passes, blocking) = v3_blocking(&prog(
        "let d: i32 = vec::get(addr(v), cast(usize, 1)) - 1;\n\
         vec::release(addrm(v));\n\
         return 100 / d;",
    ));
    assert!(!passes, "a division by zero passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // After `vec::sort` the first element is 1, not 5: what was known is
    // forgotten (the fault `lower-local-vec-elems-kept` keeps it, and this
    // division would pass).
    let (passes, blocking) = v3_blocking(&prog(
        "vec::sort(addrm(v));\n\
         let d: i32 = vec::get(addr(v), cast(usize, 0)) - 1;\n\
         vec::release(addrm(v));\n\
         return 100 / d;",
    ));
    assert!(!passes, "elements were kept across vec::sort");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // Lent to a user function by `addrm`: not tracked at all.
    let lent = "\
fn zero_first(v: mref(Vec[i32])) -> void {
    if (vec::len(v) > cast(usize, 0)) {
        vec::set(v, cast(usize, 0), 0);
    }
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 5);
    zero_first(addrm(v));
    let d: i32 = vec::get(addr(v), cast(usize, 0));
    vec::release(addrm(v));
    return 100 / d;
}
";
    let (passes, _) = v3_blocking(lent);
    assert!(!passes, "elements were kept across a user function's write");
}

/// #285: `math::min`, `max` and `clamp` on integers are their exact
/// values.
#[test]
fn integer_min_max_clamp_are_exact() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let (passes, blocking) = v3_blocking(
        "fn main() -> i32 {\n\
         let lo: i32 = math::min(7, 35);\n\
         let hi: i32 = math::max(7, 35);\n\
         let c: i32 = math::clamp(50, lo, hi);\n\
         return ((lo + hi) + c) - 77;\n\
         }\n",
    );
    assert!(passes, "{blocking:?}");
    let (passes, blocking) = v3_blocking(
        "fn main() -> i32 {\n\
         let c: i32 = math::clamp(50, 7, 35);\n\
         return 100 / (c - 35);\n\
         }\n",
    );
    assert!(!passes, "a division by zero passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
}

/// #285: the fields of a local struct initialised by a literal are known,
/// through assignments; a struct lent by `addrm` is not tracked.
#[test]
fn local_struct_fields_are_tracked_soundly() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const POINT: &str = "struct Point {\n    x: i32,\n    y: i32,\n}\n\n";
    let prog = |body: &str| {
        format!(
            "{POINT}fn main() -> i32 {{\n\
             let p: Point = Point {{ x: 10, y: 20 }};\n\
             {body}\n\
             }}\n"
        )
    };
    let (passes, blocking) = v3_blocking(&prog(
        "p.y = p.y + 1;\n\
         return (p.x - 10) + (p.y - 21);",
    ));
    assert!(passes, "{blocking:?}");
    let (passes, blocking) = v3_blocking(&prog(
        "p.x = 0;\n\
         return 100 / p.x;",
    ));
    assert!(!passes, "a division by zero passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    let (passes, _) = v3_blocking(&prog(
        "p = Point { x: 0, y: 1 };\n\
         return 100 / p.x;",
    ));
    assert!(!passes, "a whole assignment kept the old fields");
    let lent = format!(
        "{POINT}fn zero(q: mref(Point)) -> void {{\n    deref(q).x = 0;\n}}\n\n\
         fn main() -> i32 {{\n\
         let p: Point = Point {{ x: 10, y: 20 }};\n\
         zero(addrm(p));\n\
         return 100 / p.x;\n\
         }}\n"
    );
    let (passes, _) = v3_blocking(&lent);
    assert!(!passes, "fields were kept across an addrm call");
}

/// #285: the prelude promises the ranges of the values its readers
/// return (`fs::size_bytes >= -1`, `cli::count() >= 0`, the lengths of
/// `Str16` / `Latin1` / `HashSet` at most `isize::MAX`), so arithmetic a
/// caller does within them is proven; a check outside them still fails.
#[test]
fn prelude_readers_promise_their_ranges() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let prog = |body: &str| {
        format!(
            "use caps::init;\nuse unicode::Str16;\n\n\
             fn main() -> i32 {{\n\
             let caps: Caps = init();\n\
             let n: i64 = fs::size_bytes(addr(caps.fs_read), cstr(\"/etc/hostname\"));\n\
             let argc: i32 = cli::count();\n\
             let s: Str16 = str16::make();\n\
             let units: i64 = cast(i64, str16::unit_count(addr(s)));\n\
             str16::dispose(addrm(s));\n\
             {body}\n\
             }}\n"
        )
    };
    let (passes, blocking) = v3_blocking(&prog(
        "let a: i64 = n - 9223372036854775807;\n\
         let b: i32 = argc - 2147483647;\n\
         let c: i64 = units - 9223372036854775807;\n\
         if ((a > 0) || (b > 0) || (c > 0)) { return 1; }\n\
         return 0;",
    ));
    assert!(passes, "{blocking:?}");
    // `size_bytes` may return -1: subtracting MAX - 1 more overflows.
    let (passes, blocking) = v3_blocking(&prog(
        "let a: i64 = n - 9223372036854775807;\n\
         let b: i64 = a - 2;\n\
         if (b > 0) { return 1; }\n\
         return 0;",
    ));
    assert!(!passes, "an overflow below size_bytes' range passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("overflow")),
        "{blocking:?}"
    );
    // `argc` may be 0, and any length up to `isize::MAX`: adding one to it
    // is fine, adding two to the `i64` length may overflow.
    let (passes, blocking) = v3_blocking(&prog(
        "let c: i64 = units + 1;\n\
         let d: i64 = c + 1;\n\
         if ((d > 0) && (argc < 0)) { return 1; }\n\
         return 0;",
    ));
    assert!(!passes, "an overflow past isize::MAX passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("overflow")),
        "{blocking:?}"
    );
}

/// #285: the payload of an `opt` / `res` is modelled: through `some(v)`,
/// variables, `if let`, `match`, `unwrap_or`, transparent helpers that
/// take or return one, and a callee's `@ensures` over
/// `unwrap_or(result, d)`; and a check that really fires on a payload
/// still fails.
#[test]
fn opt_res_payloads_are_modelled_soundly() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const HELPERS: &str = "\
@requires(is_some(o))
fn get(o: opt(i32)) -> i32 {
    return unwrap_or(o, 0);
}

fn first(r: res(i32, i32)) -> i32 {
    match r {
        ok(v) => {
            return v;
        }
        err(_) => {
            return 0;
        }
    }
}

fn halve(x: i32) -> opt(i32) {
    if ((x % 2) != 0) {
        return none(i32);
    }
    return some(x / 2);
}

@ensures(unwrap_or(result, cast(u32, 0)) < 8)
fn tab(b: u32) -> opt(u32) {
    let i: i32 = 0;
    while (i < 1) {
        i = i + 1;
    }
    if (b >= cast(u32, 8)) {
        return none(u32);
    }
    return some(b);
}

";
    let prog = |body: &str| format!("{HELPERS}fn main() -> i32 {{\n{body}\n}}\n");
    // Exact through helpers, `if let`, `match` and `unwrap_or`, and within
    // the range an `@ensures` gives.
    let (passes, blocking) = v3_blocking(&prog(
        "let a: i32 = get(some(7)) - 7;\n\
         let b: i32 = first(ok(4)) - 4;\n\
         let h: opt(i32) = halve(10);\n\
         let c: i32 = unwrap_or(h, 0) - 5;\n\
         let n: opt(i32) = some(3);\n\
         n = none(i32);\n\
         let d: i32 = unwrap_or(n, 1) - 1;\n\
         if let some(t) = tab(cast(u32, 3)) {\n\
             return ((a + b) + (c + d)) + (cast(i32, t) + 2147483640);\n\
         }\n\
         return (a + b) + (c + d);",
    ));
    assert!(passes, "{blocking:?}");
    // A real division by a payload that is 0.
    let (passes, blocking) = v3_blocking(&prog(
        "let h: opt(i32) = halve(0);\n\
         if let some(v) = h {\n\
             return 100 / v;\n\
         }\n\
         return 1;",
    ));
    assert!(!passes, "a division by a zero payload passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // `unwrap_or` of `none` is the default, not an old payload (the fault
    // `lower-unwrap-or-ignores-variant` reads the payload, 5 here).
    let (passes, blocking) = v3_blocking(&prog(
        "let o: opt(i32) = some(5);\n\
         o = none(i32);\n\
         return 100 / unwrap_or(o, 0);",
    ));
    assert!(!passes, "unwrap_or of none read a stale payload");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // An `@ensures` bounds the payload, no more: past it, the overflow is
    // found.
    let (passes, blocking) = v3_blocking(&prog(
        "if let some(t) = tab(cast(u32, 7)) {\n\
             return cast(i32, t) + 2147483641;\n\
         }\n\
         return 1;",
    ));
    assert!(
        !passes,
        "an overflow past an ensured payload range passed V3"
    );
    assert!(
        blocking.iter().any(|b| b.starts_with("overflow")),
        "{blocking:?}"
    );
    // A payload the program can't know is unknown: from a call that is not
    // modelled, and after the `opt` is lent by `addrm` (the fault
    // `lower-payload-kept-after-addrm` keeps 5).
    let unknown = format!(
        "{HELPERS}fn loops(x: i32) -> i32 {{\n\
             let i: i32 = 0;\n\
             while (i < x) {{\n\
                 i = i + 1;\n\
             }}\n\
             return i;\n\
         }}\n\n\
         fn main() -> i32 {{\n\
             let o: opt(i32) = some(5);\n\
             o = some(loops(0));\n\
             if let some(v) = o {{\n\
                 return 100 / v;\n\
             }}\n\
             return 1;\n\
         }}\n"
    );
    let (passes, _) = v3_blocking(&unknown);
    assert!(!passes, "an unknown payload kept its old value");
    let lent = format!(
        "{HELPERS}fn set_zero(o: mref(opt(i32))) -> void {{\n\
             deref(o) = some(0);\n\
         }}\n\n\
         fn main() -> i32 {{\n\
             let o: opt(i32) = some(5);\n\
             set_zero(addrm(o));\n\
             if let some(v) = o {{\n\
                 return 100 / v;\n\
             }}\n\
             return 1;\n\
         }}\n"
    );
    let (passes, _) = v3_blocking(&lent);
    assert!(!passes, "a payload was kept across an addrm call");
    // A function taking an `opt`: its payload is an input, any value.
    let (passes, blocking) = v3_blocking(
        "fn twice(o: opt(i32)) -> i32 {\n\
             if let some(v) = o {\n\
                 return v * 2;\n\
             }\n\
             return 0;\n\
         }\n\n\
         fn main() -> i32 {\n\
             return twice(some(4)) - 8;\n\
         }\n",
    );
    assert!(!passes, "an overflow on a parameter's payload passed V3");
    assert!(
        blocking.iter().any(|b| b.starts_with("overflow")),
        "{blocking:?}"
    );
}

/// #285: `fastc fix --v3` states a precondition over an `opt` parameter's
/// payload (`unwrap_or(o, 0)`), exact (it rejects no input that ran), and
/// the exact result of a helper that returns an `opt`.
#[test]
fn fix_v3_states_payload_contracts() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "p.fc",
        "fn twice(o: opt(i32)) -> i32 {\n\
             if let some(v) = o {\n\
                 return v * 2;\n\
             }\n\
             return 0;\n\
         }\n\n\
         @ensures(is_some(result) == ((c >= 48) && (c <= 57)))\n\
         fn digit(c: i32) -> opt(i32) {\n\
             if ((c >= 48) && (c <= 57)) {\n\
                 return some(c - 48);\n\
             }\n\
             return none(i32);\n\
         }\n\n\
         fn main() -> i32 {\n\
             if let some(d) = digit(55) {\n\
                 return twice(some(4)) - (d + 1);\n\
             }\n\
             return 1;\n\
         }\n",
    );
    assert!(!passes_v3(tmp.path(), "p.fc"));
    let v = fix(tmp.path(), "p.fc", &["--write"]);
    let clauses: Vec<String> = v["added"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|a| a["clauses"].as_array().unwrap().clone())
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert!(
        clauses.contains(
            &"(unwrap_or(o, 0) >= -1073741824) && (unwrap_or(o, 0) <= 1073741823)".to_string()
        ),
        "{clauses:?}"
    );
    assert!(
        clauses
            .iter()
            .any(|c| c.contains("unwrap_or(result, 0) == (c - 48)")),
        "{clauses:?}"
    );
    assert!(passes_v3(tmp.path(), "p.fc"));
}

/// #285: `fastc fix --v3` bounds a counter of another integer type than
/// its loop index through a cast, and an accumulator of narrower terms by
/// the index times the terms' range; an accumulator whose count has no
/// bound still blocks (its overflow is real for a long enough input).
#[test]
fn fix_v3_bounds_typed_counters_and_accumulators() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "l.fc",
        "fn sum4(a: ref(arr(i32, 4))) -> i64 {\n\
             let total: i64 = 0;\n\
             for (let i: usize = cast(usize, 0); i < cast(usize, 4); i = i + cast(usize, 1)) {\n\
                 total = total + cast(i64, at(deref(a), i));\n\
             }\n\
             return total;\n\
         }\n\n\
         fn bytes_sum(s: slice(u8)) -> i32 {\n\
             let total: i32 = 0;\n\
             let i: usize = cast(usize, 0);\n\
             while (i < s.len) {\n\
                 total = total + cast(i32, at(s, i));\n\
                 i = i + cast(usize, 1);\n\
             }\n\
             return total;\n\
         }\n\n\
         fn main() -> i32 {\n\
             let s: slice(u8) = bytes(\"a b c\");\n\
             let spaces: i32 = 0;\n\
             let i: usize = 0;\n\
             while (i < s.len) {\n\
                 if (at(s, i) == cast(u8, 32)) {\n\
                     spaces = spaces + 1;\n\
                 }\n\
                 i = i + cast(usize, 1);\n\
             }\n\
             let t: i32 = bytes_sum(s);\n\
             discard(t);\n\
             return spaces - 2;\n\
         }\n",
    );
    let v = fix(tmp.path(), "l.fc", &["--write"]);
    let clauses: Vec<String> = v["added"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|a| a["clauses"].as_array().unwrap().clone())
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert!(
        clauses.contains(&"cast(usize, spaces) <= i".to_string()),
        "{clauses:?}"
    );
    assert!(
        clauses.contains(&"total <= (cast(i64, i) * 2147483647)".to_string()),
        "{clauses:?}"
    );
    // `bytes_sum` may add up more than 2^31 / 255 bytes: still blocked.
    let (passes, blocking) =
        v3_blocking(&std::fs::read_to_string(tmp.path().join("l.fc")).unwrap());
    assert!(!passes, "an unbounded accumulator passed V3");
    assert!(
        blocking.iter().all(|b| b.contains("total + cast(i32")),
        "{blocking:?}"
    );
}

/// #285: a call to a transparent procedure (returns nothing, writes only
/// through its `mref` parameters to scalars or structs) gives the
/// caller's places the values its body leaves there; what the program
/// can't know stays unknown.
#[test]
fn transparent_procedures_write_their_out_parameters_soundly() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const PROCS: &str = "\
struct Point {
    x: i32,
    y: i32,
}

@requires(deref(x) < 2147483647)
fn increment(x: mref(i32)) -> void {
    deref(x) = deref(x) + 1;
}

fn reset(x: mref(i32), to_zero: bool) -> void {
    if (to_zero) {
        deref(x) = 0;
    }
}

fn swap_xy(p: mref(Point)) -> void {
    let t: i32 = p.x;
    p.x = p.y;
    p.y = t;
}

fn zap(p: mref(Point)) -> void {
    let i: i32 = 0;
    while (i < 3) {
        p.x = 0;
        i = i + 1;
    }
}

";
    let prog = |body: &str| format!("{PROCS}fn main() -> i32 {{\n{body}\n}}\n");
    let (passes, blocking) = v3_blocking(&prog(
        "let v: i32 = 10;\n\
         increment(addrm(v));\n\
         reset(addrm(v), false);\n\
         let p: Point = Point { x: 1, y: 2 };\n\
         swap_xy(addrm(p));\n\
         return ((v - 11) + (p.x - 2)) + (p.y - 1);",
    ));
    assert!(passes, "{blocking:?}");
    // The values are the body's: a zero it writes is a zero.
    let (passes, blocking) = v3_blocking(&prog(
        "let v: i32 = 5;\n\
         reset(addrm(v), true);\n\
         return 100 / v;",
    ));
    assert!(
        !passes,
        "a division by a zero written through addrm passed V3"
    );
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // Both writes of `swap_xy` read the values before the call (the fault
    // `lower-procedure-writes-in-place` gives `p.y` the new `p.x`, 2).
    let (passes, blocking) = v3_blocking(&prog(
        "let p: Point = Point { x: 1, y: 2 };\n\
         swap_xy(addrm(p));\n\
         return 100 / (p.y - 1);",
    ));
    assert!(!passes, "swap_xy's writes fed each other");
    assert!(
        blocking.iter().any(|b| b.starts_with("div_by_zero")),
        "{blocking:?}"
    );
    // A procedure with a loop is not transparent: the struct it gets is
    // unknown after the call (the fault `lower-lent-struct-fields-kept`
    // keeps `p.x == 5`, and the division would pass).
    let (passes, _) = v3_blocking(&prog(
        "let p: Point = Point { x: 5, y: 2 };\n\
         zap(addrm(p));\n\
         return 100 / p.x;",
    ));
    assert!(!passes, "a struct lent to an opaque callee kept its fields");
    // Two `mref(i32)` parameters may alias as far as VIR knows: such a
    // procedure is not transparent, and its writes are unknown.
    let two = "fn both(a: mref(i32), b: mref(i32)) -> void {\n\
                   deref(a) = 1;\n\
                   deref(b) = 1;\n\
               }\n\n\
               fn main() -> i32 {\n\
                   let v: i32 = 0;\n\
                   let w: i32 = 0;\n\
                   both(addrm(v), addrm(w));\n\
                   return 100 / v;\n\
               }\n";
    let (passes, _) = v3_blocking(two);
    assert!(!passes, "an untracked procedure's write was assumed");
}

/// #285: `fastc fix --v3` states a precondition over a place behind a
/// reference parameter (`deref(x) <= 2147483646`), and one per field a
/// procedure computes with, each reading its entry value.
#[test]
fn fix_v3_states_place_preconditions() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "m.fc",
        "struct Point {\n    x: i32,\n    y: i32,\n}\n\n\
         fn increment(x: mref(i32)) -> void {\n\
             deref(x) = deref(x) + 1;\n\
         }\n\n\
         fn move_point(p: mref(Point), dx: i32, dy: i32) -> void {\n\
             deref(p).x = deref(p).x + dx;\n\
             p.y = p.y + dy;\n\
         }\n\n\
         fn main() -> i32 {\n\
             let v: i32 = 10;\n\
             increment(addrm(v));\n\
             let p: Point = Point { x: 10, y: 20 };\n\
             move_point(addrm(p), 1, 2);\n\
             return ((v - 11) + (p.x - 11)) + (p.y - 22);\n\
         }\n",
    );
    assert!(!passes_v3(tmp.path(), "m.fc"));
    let v = fix(tmp.path(), "m.fc", &["--write"]);
    let clauses: Vec<String> = v["added"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|a| a["clauses"].as_array().unwrap().clone())
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert!(
        clauses.contains(&"deref(x) <= 2147483646".to_string()),
        "{clauses:?}"
    );
    assert!(
        clauses.iter().any(|c| c.contains("cast(i64, p.y)")),
        "{clauses:?}"
    );
    assert!(passes_v3(tmp.path(), "m.fc"));
}
