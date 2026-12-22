//! Misleading-contract lints (#182): each lint fires on a contract that
//! says less than it appears to, and stays quiet on a near miss that says
//! what it means. The syntactic lints (`fastc check`) need no solver; the
//! others run in `fastc prove` with Z3 and are skipped without it.

use std::process::Command;

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// `fastc <args>` in a fresh directory holding `src` as `l.fc`.
fn run(args: &[&str], src: &str) -> (i32, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("l.fc"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir.path())
        .env("XDG_CACHE_HOME", dir.path().join("cache"))
        .output()
        .expect("run fastc");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

/// The lint codes `fastc prove --output-format json` reports, as
/// `CODE function`.
fn prove_lints(src: &str) -> Vec<String> {
    let (_, out) = run(&["prove", "l.fc", "--output-format", "json"], src);
    let v: serde_json::Value =
        serde_json::from_str(&out[out.find('{').expect(&out)..]).expect(&out);
    v["lints"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|l| {
                    format!(
                        "{} {}",
                        l["code"].as_str().unwrap(),
                        l["function"].as_str().unwrap()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The lint codes `fastc check --output-format json` reports.
fn check_lints(src: &str) -> Vec<String> {
    let (code, out) = run(&["check", "l.fc", "--output-format", "json"], src);
    assert_eq!(code, 0, "{}", out);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect(&out);
    v["lints"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|l| {
                    format!(
                        "{} {}",
                        l["code"].as_str().unwrap(),
                        l["function"].as_str().unwrap()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

const MAIN: &str = "\nfn main() -> i32 {\n    return 0;\n}\n";

fn with_main(body: &str) -> String {
    format!("{}{}", body, MAIN)
}

// ---------------------------------------------------------------------
// Syntactic lints (no solver): positive and negative cases.
// ---------------------------------------------------------------------

#[test]
fn mc002_unsigned_nonneg() {
    let bad = with_main(
        "@requires(n >= 0)\n@ensures(result >= 0)\nfn f(n: u32) -> u32 {\n    return n;\n}\n",
    );
    assert_eq!(check_lints(&bad), ["MC002 f", "MC002 f"]);
    // The same clauses on signed types say something.
    let ok = with_main(
        "@requires(n >= 0)\n@ensures(result >= 0)\nfn f(n: i32) -> i32 {\n    return n;\n}\n",
    );
    assert!(check_lints(&ok).is_empty());
}

#[test]
fn mc003_tautology() {
    let bad = with_main("@ensures(result >= result)\nfn f(x: i32) -> i32 {\n    return x;\n}\n");
    assert_eq!(check_lints(&bad), ["MC003 f"]);
    let bad = with_main("@ensures(true)\nfn f(x: i32) -> i32 {\n    return x;\n}\n");
    assert!(check_lints(&bad).contains(&"MC003 f".to_string()));
    let ok = with_main("@ensures(result >= x)\nfn f(x: i32) -> i32 {\n    return x;\n}\n");
    assert!(check_lints(&ok).is_empty());
}

/// #308: `result == result` is false for a NaN `f64`, so it is no
/// tautology for a float, and its runtime check stays.
#[test]
fn mc003_not_for_float_self_comparison() {
    for clause in [
        "result == result",
        "result >= result",
        "(x == x) || (result > x)",
    ] {
        let src = with_main(&format!(
            "@ensures({clause})\nfn f(x: f64) -> f64 {{\n    return x;\n}}\n"
        ));
        let lints = check_lints(&src);
        assert!(
            !lints.contains(&"MC003 f".to_string()),
            "{clause}: {lints:?}"
        );
    }
    let c = fastc::compile(
        &with_main("@ensures(result == result)\nfn f(x: f64) -> f64 {\n    return x;\n}\n"),
        "l.fc",
    )
    .unwrap();
    assert!(c.contains("__ensures_result == __ensures_result"), "{c}");
}

#[test]
fn mc004_constrains_nothing() {
    let bad = with_main(
        "@requires(x > 0)\n@ensures(x > 0)\n@ensures(result == 1)\nfn f(x: i32) -> i32 {\n    return 1;\n}\n",
    );
    assert_eq!(check_lints(&bad), ["MC004 f"]);
    let ok = with_main(
        "@requires(x > 0)\n@ensures(result > 0)\nfn f(x: i32) -> i32 {\n    return x;\n}\n",
    );
    assert!(check_lints(&ok).is_empty());
}

#[test]
fn mc005_unconstrained_outputs() {
    // A struct result with one field left out (the rattle#369 shape).
    let bad = with_main(
        "struct Snap { count: u32, total: u32 }\n\
         @ensures(result.count >= cast(u32, 1))\n\
         fn snap(n: u32) -> Snap {\n    return Snap { count: cast(u32, 1), total: n };\n}\n",
    );
    assert_eq!(check_lints(&bad), ["MC005 snap"]);
    let ok = with_main(
        "struct Snap { count: u32, total: u32 }\n\
         @ensures(result.count >= cast(u32, 1))\n@ensures(result.total == n)\n\
         fn snap(n: u32) -> Snap {\n    return Snap { count: cast(u32, 1), total: n };\n}\n",
    );
    assert!(check_lints(&ok).is_empty());
    // An mref parameter the body writes and no @ensures mentions.
    let bad = with_main(
        "struct Acc { total: i64 }\n\
         @requires(amount >= 0)\n@ensures(result >= 0)\n\
         fn add(acc: mref(Acc), amount: i64) -> i64 {\n    deref(acc).total = amount;\n    return amount;\n}\n",
    );
    assert_eq!(check_lints(&bad), ["MC005 add"]);
    // A function with no @ensures is not linted: it promises nothing,
    // visibly.
    let ok = with_main("fn f(x: i32) -> i32 {\n    return x;\n}\n");
    assert!(check_lints(&ok).is_empty());
}

// ---------------------------------------------------------------------
// Z3 lints.
// ---------------------------------------------------------------------

#[test]
fn mc001_unsatisfiable_requires() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let bad = with_main(
        "@requires(x > 10)\n@requires(x < 5)\n@ensures(result > 100)\nfn f(x: i32) -> i32 {\n    return x;\n}\n",
    );
    assert_eq!(prove_lints(&bad), ["MC001 f"]);
    let ok = with_main(
        "@requires(x > 10)\n@requires(x < 50)\n@ensures(result > 10)\nfn f(x: i32) -> i32 {\n    return x;\n}\n",
    );
    assert!(prove_lints(&ok).is_empty());
}

#[test]
fn mc002_type_implied_ensures() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let bad = with_main("@ensures(result <= 255)\nfn f(x: u8) -> u8 {\n    return x;\n}\n");
    assert_eq!(prove_lints(&bad), ["MC002 f"]);
    // Implied by the @requires and the types, not by the body.
    let bad = with_main(
        "@requires(x < 10)\n@ensures(result <= 4294967295)\nfn f(x: u32) -> u32 {\n    return x;\n}\n",
    );
    assert_eq!(prove_lints(&bad), ["MC002 f"]);
    let ok = with_main(
        "@ensures(result <= 200)\nfn f(x: u8) -> u8 {\n    if (x > cast(u8, 200)) {\n        return cast(u8, 200);\n    }\n    return x;\n}\n",
    );
    assert!(prove_lints(&ok).is_empty());
}

#[test]
fn mc006_wrapping_arithmetic() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let bad = with_main(
        "@ensures(result == (a - b))\nfn f(a: u32, b: u32) -> u32 {\n    return a - b;\n}\n",
    );
    assert_eq!(prove_lints(&bad), ["MC006 f"]);
    let ok = with_main(
        "@requires(a >= b)\n@ensures(result == (a - b))\nfn f(a: u32, b: u32) -> u32 {\n    return a - b;\n}\n",
    );
    assert!(prove_lints(&ok).is_empty());
    // Guarded by the left of `&&`: not reported.
    let ok = with_main(
        "@ensures((a < b) || (result == (a - b)))\nfn f(a: u32, b: u32) -> u32 {\n    if (a < b) {\n        return cast(u32, 0);\n    }\n    return a - b;\n}\n",
    );
    assert!(prove_lints(&ok).is_empty(), "{:?}", prove_lints(&ok));
}

#[test]
fn mc007_refinement_implied_by_base() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let bad = with_main("type Byte = u8 where self <= 255;\n");
    assert_eq!(prove_lints(&bad), ["MC007 Byte"]);
    let ok = with_main("type Port = u16 where self > 0;\n");
    assert!(prove_lints(&ok).is_empty());
}

// ---------------------------------------------------------------------
// Configuration, review, golden output.
// ---------------------------------------------------------------------

#[test]
fn deny_fails_the_build_and_warn_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["new", "p"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(st.status.success());
    let p = dir.path().join("p");
    std::fs::write(
        p.join("src/main.fc"),
        with_main("@ensures(result >= result)\nfn f(x: i32) -> i32 {\n    return x;\n}\n"),
    )
    .unwrap();
    let build = || {
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(["build"])
            .current_dir(&p)
            .env("XDG_CACHE_HOME", dir.path().join("cache"))
            .output()
            .unwrap()
    };
    let out = build();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("warning[MC003] f"));
    let toml = std::fs::read_to_string(p.join("fastc.toml")).unwrap();
    std::fs::write(
        p.join("fastc.toml"),
        format!("{}\n[lints]\nmisleading_contracts = \"deny\"\n", toml),
    )
    .unwrap();
    let out = build();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("misleading_contracts = \"deny\""));
}

#[test]
fn review_has_a_strength_block() {
    let src = with_main(
        "struct Snap { count: u32, total: u32 }\n\
         @ensures(result.count >= cast(u32, 1))\n\
         fn snap(n: u32) -> Snap {\n    return Snap { count: cast(u32, 1), total: n };\n}\n",
    );
    let (_, out) = run(&["review", "l.fc", "--no-smt", "--json"], &src);
    let v: serde_json::Value = serde_json::from_str(&out).expect(&out);
    let snap = v["functions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "snap")
        .unwrap();
    assert_eq!(
        snap["strength"]["unconstrained_outputs"],
        serde_json::json!(["result.total"])
    );
    assert_eq!(snap["strength"]["lints"][0]["code"], "MC005");
    assert_eq!(snap["strength"]["mutation"], serde_json::Value::Null);
    let (_, md) = run(&["review", "l.fc", "--no-smt"], &src);
    assert!(md.contains("## Contracts that mislead"), "{}", md);
    assert!(md.contains("- Spec strength: "), "{}", md);
}

/// The syntactic lints of a file that has one of each, as `fastc check`
/// prints them: the stable codes, names and messages.
#[test]
fn golden_check_output() {
    let src = with_main(
        "struct Snap { count: u32, total: u32 }\n\n\
         @requires(n >= 0)\n@ensures(result >= result)\nfn taut(n: u32) -> u32 {\n    return n;\n}\n\n\
         @requires(x > 0)\n@ensures(x > 0)\nfn nothing(x: i32) -> i32 {\n    return 1;\n}\n\n\
         @ensures(result.count >= cast(u32, 1))\nfn snap(n: u32) -> Snap {\n    return Snap { count: cast(u32, 1), total: n };\n}\n",
    );
    let (_, out) = run(&["check", "l.fc", "--output-format", "json"], &src);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect(&out);
    insta::assert_snapshot!(
        "check_lints",
        serde_json::to_string_pretty(&v["lints"]).unwrap()
    );
}

#[test]
fn mc006_leaves_the_wrap_test_idiom_alone() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // `a + b >= a` tests for wrapping on purpose (fastc's own suggested
    // @requires for the agent-bug showcase has this shape).
    let ok = with_main(
        "@requires((a + b) >= a)\n@ensures(result >= a)\nfn f(a: u32, b: u32) -> u32 {\n    return a + b;\n}\n",
    );
    assert!(prove_lints(&ok).is_empty(), "{:?}", prove_lints(&ok));
}

#[test]
fn review_since_lists_gained_and_lost_guarantees() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    let old = with_main(
        "@requires(x > 0)\n@ensures(result > 0)\n@ensures(result >= x)\nfn f(x: i32) -> i32 {\n    return x;\n}\n",
    );
    std::fs::write(dir.path().join("l.fc"), &old).unwrap();
    git(&["add", "l.fc"]);
    git(&["commit", "-qm", "base"]);
    let new = with_main(
        "@requires(x > 0)\n@ensures(result > 0)\nfn f(x: i32) -> i32 {\n    return x;\n}\n\n\
         @ensures(result >= 0)\nfn g(x: i32) -> i32 {\n    if (x < 0) {\n        return 0;\n    }\n    return x;\n}\n",
    );
    std::fs::write(dir.path().join("l.fc"), &new).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["review", "l.fc", "--since", "HEAD", "--json"])
        .current_dir(dir.path())
        .env("XDG_CACHE_HOME", dir.path().join("cache"))
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stdout)));
    let f = |name: &str| {
        v["functions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap()["strength"]
            .clone()
    };
    assert_eq!(f("f")["lost"], serde_json::json!(["ensures result >= x"]));
    assert_eq!(f("g")["gained"], serde_json::json!(["ensures result >= 0"]));
}
