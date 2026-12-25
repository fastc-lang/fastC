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
/// loop.
const DEMO: &str = "\
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn double(value: i32) -> i32 {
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
    let y: i32 = double(21) - 42;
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
