//! The solver portfolio (#90): `[verification] solver` / `--solver` with
//! `z3`, `cvc5`, `portfolio` and `cross-check`.
//!
//! The rules are tested with stand-in solvers (shell scripts that give a
//! fixed answer), so a disagreement can be staged on purpose; the real
//! cvc5 is used when it is installed (`FASTC_CVC5` or `cvc5` on PATH).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Provable at V2 by the SMT tier: the `@ensures` needs the body.
const PROVABLE: &str = r#"
@requires(x >= 0)
@requires(x < 1000)
@ensures(result > x)
fn next(x: i32) -> i32 {
    return x + 1;
}

fn main() -> i32 {
    return next(1);
}
"#;

/// Disprovable: `x + 1 > x` fails nowhere, but `result >= 10` fails for
/// small `x`.
const DISPROVABLE: &str = r#"
@requires(x >= 0)
@requires(x < 1000)
@ensures(result >= 10)
fn next(x: i32) -> i32 {
    return x + 1;
}

fn main() -> i32 {
    return next(20);
}
"#;

fn z3() -> Option<PathBuf> {
    fastc::discharge::SmtBackend::detect()
        .path()
        .map(Path::to_path_buf)
}

fn cvc5() -> Option<PathBuf> {
    fastc::discharge::SmtBackend::detect()
        .cvc5_path()
        .map(Path::to_path_buf)
}

/// A scratch directory with a source file and a private cache.
struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    fn new(src: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("fastc_solver_portfolio_")
            .tempdir()
            .unwrap();
        std::fs::write(dir.path().join("main.fc"), src).unwrap();
        Scratch { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn src(&self) -> PathBuf {
        self.path().join("main.fc")
    }

    /// `fastc <args>` with no inherited solver settings, the cache under
    /// the scratch directory, and `env` on top.
    fn fastc(&self, args: &[&str], env: &[(&str, &Path)]) -> (i32, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
        cmd.args(args)
            .current_dir(self.path())
            .env_remove("FASTC_SOLVER")
            .env_remove("FASTC_CACHE_DIR")
            .env_remove("FASTC_CACHE_READONLY")
            .env("XDG_CACHE_HOME", self.path().join("cache"))
            .env("HOME", self.path());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("spawn fastc");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn prove_json(&self, solver: &str, env: &[(&str, &Path)]) -> (i32, serde_json::Value, String) {
        let src = self.src();
        let (code, out, err) = self.fastc(
            &[
                "prove",
                src.to_str().unwrap(),
                "--solver",
                solver,
                "--output-format",
                "json",
            ],
            env,
        );
        let json = serde_json::from_str(&out)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {out}\nstderr: {err}"));
        (code, json, err)
    }
}

/// A stand-in solver: prints `version` for `--version`, else reads the
/// script and prints `answer` (and an empty model after `sat`). Each run
/// appends a line to `<dir>/<name>.runs`.
#[cfg(unix)]
fn fake_solver(dir: &Path, name: &str, answer: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let runs = dir.join(format!("{}.runs", name));
    let model = if answer == "sat" { "echo '()'" } else { "true" };
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '{name} 0.0 (stand-in)'; exit 0; fi\n\
             cat > /dev/null\necho run >> '{}'\necho {answer}\n{model}\n",
            runs.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
fn runs(dir: &Path, name: &str) -> usize {
    std::fs::read_to_string(dir.join(format!("{}.runs", name)))
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

fn obligation<'a>(report: &'a serde_json::Value, clause: &str) -> &'a serde_json::Value {
    report["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clause"] == clause && o["function"] == "next")
        .unwrap_or_else(|| panic!("no {clause} obligation: {report}"))
}

#[test]
fn every_mode_parses_and_a_bad_one_is_rejected() {
    for m in fastc::discharge::Solver::ALL {
        assert_eq!(m.as_str().parse::<fastc::discharge::Solver>(), Ok(m));
    }
    let err = "yices".parse::<fastc::discharge::Solver>().unwrap_err();
    assert!(err.contains("cross-check"), "{err}");
    let s = Scratch::new(PROVABLE);
    let src = s.src();
    let (code, _, err) = s.fastc(&["prove", src.to_str().unwrap(), "--solver", "yices"], &[]);
    assert_ne!(code, 0);
    assert!(err.contains("unknown solver"), "{err}");
}

#[test]
fn the_manifest_sets_the_solver() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[verification]\nsolver = \"cross-check\"\n",
    )
    .unwrap();
    let m = fastc::deps::Manifest::load(&dir.path().join("fastc.toml")).unwrap();
    assert_eq!(
        m.verification.solver,
        Some(fastc::discharge::Solver::CrossCheck)
    );
    assert_eq!(
        m.verification.budget().solver(),
        fastc::discharge::Solver::CrossCheck
    );
    std::fs::write(
        dir.path().join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[verification]\nsolver = \"both\"\n",
    )
    .unwrap();
    let err = fastc::deps::Manifest::load(&dir.path().join("fastc.toml")).unwrap_err();
    assert!(format!("{err:?}").contains("unknown solver"), "{err:?}");
}

#[test]
fn a_mode_whose_solver_is_missing_is_an_error_not_a_silent_skip() {
    let s = Scratch::new(PROVABLE);
    let missing = s.path().join("no-such-cvc5");
    let src = s.src();
    for mode in ["cvc5", "portfolio", "cross-check"] {
        let (code, _, err) = s.fastc(
            &["prove", src.to_str().unwrap(), "--solver", mode],
            &[("FASTC_CVC5", &missing)],
        );
        assert_ne!(code, 0, "{mode}");
        assert!(err.contains("FASTC_CVC5"), "{mode}: {err}");
    }
    // Plain z3 never looks at cvc5.
    let (code, _, err) = s.fastc(
        &["prove", src.to_str().unwrap(), "--solver", "z3"],
        &[("FASTC_CVC5", &missing)],
    );
    assert_eq!(code, 0, "{err}");
}

#[test]
fn fastc_solver_must_name_a_mode() {
    let s = Scratch::new(PROVABLE);
    let src = s.src();
    let bogus = Path::new("both");
    let (code, _, err) = s.fastc(
        &["prove", src.to_str().unwrap()],
        &[("FASTC_SOLVER", bogus)],
    );
    assert_ne!(code, 0);
    assert!(err.contains("FASTC_SOLVER"), "{err}");
}

/// Cross-check: Z3 proves the clause, a cvc5 that answers `sat` to
/// everything contradicts it. Never proven, a build error at V2, the
/// obligation named, and the query saved.
#[cfg(unix)]
#[test]
fn a_disagreement_is_an_error_naming_the_obligation_with_the_query_saved() {
    if z3().is_none() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let s = Scratch::new(PROVABLE);
    let liar = fake_solver(s.path(), "cvc5", "sat");
    let env = [("FASTC_CVC5", liar.as_path())];
    let (code, report, err) = s.prove_json("cross-check", &env);
    assert_ne!(code, 0, "a disagreement must fail: {report}\n{err}");
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "unknown", "{ens}");
    assert_eq!(ens["solvers"]["z3"], "unsat", "{ens}");
    assert_eq!(ens["solvers"]["cvc5"], "sat", "{ens}");
    let reason = ens["reason"].as_str().unwrap();
    assert!(reason.starts_with("solver disagreement on PO-"), "{reason}");
    assert!(reason.contains(ens["id"].as_str().unwrap()), "{reason}");
    assert_eq!(report["verdict"]["passes"], false, "{report}");
    let blocking = report["verdict"]["blocking"].as_array().unwrap();
    assert!(
        blocking
            .iter()
            .any(|b| b["id"] == ens["id"] && b["disagreement"] == true),
        "{report}"
    );
    // The query is saved, Z3's form and cvc5's, headed by both answers.
    let saved: Vec<PathBuf> = walk(s.path())
        .into_iter()
        .filter(|p| p.to_string_lossy().contains("disagreements"))
        .collect();
    assert!(
        saved
            .iter()
            .any(|p| p.to_string_lossy().ends_with(".z3.smt2")),
        "{saved:?}"
    );
    let z3_form = saved
        .iter()
        .find(|p| p.to_string_lossy().ends_with(".z3.smt2"))
        .unwrap();
    let text = std::fs::read_to_string(z3_form).unwrap();
    assert!(
        text.contains("; z3 (") && text.contains("answered unsat"),
        "{text}"
    );
    assert!(text.contains("(check-sat)"), "{text}");
    assert!(reason.contains(&z3_form.display().to_string()), "{reason}");

    // A build at V2 fails too, naming the obligation.
    let src = s.src();
    let (code, _, err) = s.fastc(
        &[
            "compile",
            src.to_str().unwrap(),
            "--level",
            "V2",
            "--solver",
            "cross-check",
            "-o",
            s.path().join("out.c").to_str().unwrap(),
        ],
        &env,
    );
    assert_ne!(code, 0, "{err}");
    assert!(err.contains("the solvers disagree"), "{err}");
    assert!(err.contains(ens["id"].as_str().unwrap()), "{err}");

    // Plain z3 is unaffected by the bad cvc5.
    let (code, report, _) = s.prove_json("z3", &env);
    assert_eq!(code, 0, "{report}");
    assert_eq!(obligation(&report, "ensures")["status"], "proven");
}

/// Cross-check the other way round: Z3 finds a counterexample, a cvc5
/// that answers `unsat` to everything would prove it.
#[cfg(unix)]
#[test]
fn a_disagreement_on_a_counterexample_is_never_proven() {
    if z3().is_none() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let s = Scratch::new(DISPROVABLE);
    let yes = fake_solver(s.path(), "cvc5", "unsat");
    let (code, report, _) = s.prove_json("cross-check", &[("FASTC_CVC5", yes.as_path())]);
    assert_ne!(code, 0);
    let ens = obligation(&report, "ensures");
    assert_ne!(ens["status"], "proven", "{ens}");
    assert!(
        ens["reason"]
            .as_str()
            .unwrap()
            .starts_with("solver disagreement"),
        "{ens}"
    );
}

/// Portfolio: Z3 first; cvc5 only when Z3 gives no verdict, and then its
/// answer counts. With stand-ins for both, the route is visible.
#[cfg(unix)]
#[test]
fn portfolio_asks_cvc5_only_when_z3_has_no_verdict() {
    let s = Scratch::new(PROVABLE);
    let stuck = fake_solver(s.path(), "z3", "unknown");
    let yes = fake_solver(s.path(), "cvc5", "unsat");
    let env = [("FASTC_Z3", stuck.as_path()), ("FASTC_CVC5", yes.as_path())];
    let (_, report, err) = s.prove_json("portfolio", &env);
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "proven", "{ens}\n{err}");
    assert_eq!(ens["solvers"]["z3"], "unknown", "{ens}");
    assert_eq!(ens["solvers"]["cvc5"], "unsat", "{ens}");
    assert_eq!(report["solver"]["mode"], "portfolio", "{report}");

    // Z3 decides: cvc5 is never asked.
    let s = Scratch::new(PROVABLE);
    let sure = fake_solver(s.path(), "z3", "unsat");
    let no = fake_solver(s.path(), "cvc5", "sat");
    let env = [("FASTC_Z3", sure.as_path()), ("FASTC_CVC5", no.as_path())];
    let (_, report, _) = s.prove_json("portfolio", &env);
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "proven", "{ens}");
    assert!(ens["solvers"].get("cvc5").is_none(), "{ens}");
    assert_eq!(runs(s.path(), "cvc5"), 0);

    // Neither decides: unknown, never proven.
    let s = Scratch::new(PROVABLE);
    let stuck = fake_solver(s.path(), "z3", "unknown");
    let stuck2 = fake_solver(s.path(), "cvc5", "unknown");
    let env = [
        ("FASTC_Z3", stuck.as_path()),
        ("FASTC_CVC5", stuck2.as_path()),
    ];
    let (_, report, _) = s.prove_json("portfolio", &env);
    assert_eq!(obligation(&report, "ensures")["status"], "unknown");
}

/// Cross-check needs both: one `unknown` is not a proof.
#[cfg(unix)]
#[test]
fn cross_check_proves_only_what_both_prove() {
    let s = Scratch::new(PROVABLE);
    let sure = fake_solver(s.path(), "z3", "unsat");
    let stuck = fake_solver(s.path(), "cvc5", "unknown");
    let env = [
        ("FASTC_Z3", sure.as_path()),
        ("FASTC_CVC5", stuck.as_path()),
    ];
    let (_, report, _) = s.prove_json("cross-check", &env);
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "unknown", "{ens}");
    assert_eq!(ens["solvers"]["z3"], "unsat");
    assert_eq!(ens["solvers"]["cvc5"], "unknown");

    let s = Scratch::new(PROVABLE);
    let sure = fake_solver(s.path(), "z3", "unsat");
    let sure2 = fake_solver(s.path(), "cvc5", "unsat");
    let env = [
        ("FASTC_Z3", sure.as_path()),
        ("FASTC_CVC5", sure2.as_path()),
    ];
    let (code, report, _) = s.prove_json("cross-check", &env);
    assert_eq!(code, 0, "{report}");
    assert_eq!(obligation(&report, "ensures")["status"], "proven");
    assert_eq!(report["solver"]["mode"], "cross-check");
    assert!(
        report["solver"]["cvc5_version"]
            .as_str()
            .unwrap()
            .contains("stand-in")
    );
}

/// The query cache is per solver: a verdict cached under one mode is not
/// a verdict of another, and a cross-check re-runs nothing it has seen.
#[cfg(unix)]
#[test]
fn the_query_cache_is_keyed_on_each_solver() {
    let s = Scratch::new(PROVABLE);
    let sure = fake_solver(s.path(), "z3", "unsat");
    let sure2 = fake_solver(s.path(), "cvc5", "unsat");
    let env = [
        ("FASTC_Z3", sure.as_path()),
        ("FASTC_CVC5", sure2.as_path()),
    ];
    s.prove_json("z3", &env);
    let z3_runs = runs(s.path(), "z3");
    assert!(z3_runs > 0);
    assert_eq!(runs(s.path(), "cvc5"), 0);
    // cvc5 alone: Z3's cached answers are not reused for it.
    s.prove_json("cvc5", &env);
    let cvc5_runs = runs(s.path(), "cvc5");
    assert!(cvc5_runs > 0);
    assert_eq!(runs(s.path(), "z3"), z3_runs);
    // Cross-check: both answers are cached already.
    s.prove_json("cross-check", &env);
    assert_eq!(runs(s.path(), "z3"), z3_runs);
    assert_eq!(runs(s.path(), "cvc5"), cvc5_runs);
}

/// A shared proof cache (`FASTC_CACHE_DIR`, #239) is keyed the same way:
/// a second copy of the project reuses each solver's answers, and only
/// under the solver that gave them.
#[cfg(unix)]
#[test]
fn a_shared_cache_is_keyed_on_each_solver_too() {
    let shared = tempfile::tempdir().unwrap();
    let a = Scratch::new(PROVABLE);
    let sure = fake_solver(a.path(), "z3", "unsat");
    let sure2 = fake_solver(a.path(), "cvc5", "unsat");
    let env = [
        ("FASTC_Z3", sure.as_path()),
        ("FASTC_CVC5", sure2.as_path()),
        ("FASTC_CACHE_DIR", shared.path()),
    ];
    a.prove_json("z3", &env);
    let z3_runs = runs(a.path(), "z3");
    assert!(z3_runs > 0);
    // Another copy: Z3's answers come from the shared cache, cvc5 has
    // none there and runs.
    let b = Scratch::new(PROVABLE);
    let (_, report, _) = b.prove_json("cross-check", &env);
    assert_eq!(obligation(&report, "ensures")["status"], "proven");
    assert_eq!(runs(a.path(), "z3"), z3_runs);
    let cvc5_runs = runs(a.path(), "cvc5");
    assert!(cvc5_runs > 0);
    // A third copy, read-only: both answers are shared, nothing runs.
    let c = Scratch::new(PROVABLE);
    let ro = Path::new("1");
    let mut env_ro = env.to_vec();
    env_ro.push(("FASTC_CACHE_READONLY", ro));
    let (_, report, _) = c.prove_json("cross-check", &env_ro);
    assert_eq!(obligation(&report, "ensures")["status"], "proven");
    assert_eq!(runs(a.path(), "z3"), z3_runs);
    assert_eq!(runs(a.path(), "cvc5"), cvc5_runs);
}

/// A proof bundle (#184) made under `cross-check` names the mode and
/// rechecks with either solver.
#[test]
fn a_cross_check_bundle_rechecks_with_both_solvers() {
    let (Some(_), Some(_)) = (z3(), cvc5()) else {
        eprintln!("skipping: needs z3 and cvc5");
        return;
    };
    let s = Scratch::new(DISPROVABLE.replace("result >= 10", "result > x").as_str());
    let src = s.src();
    let bundle = s.path().join("bundle");
    let (code, _, err) = s.fastc(
        &[
            "prove",
            src.to_str().unwrap(),
            "--solver",
            "cross-check",
            "--bundle",
            bundle.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    let m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(bundle.join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(m["solver"]["name"], "cross-check", "{m}");
    assert!(m["solver"]["cvc5_version"].is_string(), "{m}");
    assert!(
        m["queries"].as_array().is_some_and(|q| !q.is_empty()),
        "{m}"
    );
    for solver in ["z3", "cvc5"] {
        let (code, out, err) = s.fastc(
            &["recheck", bundle.to_str().unwrap(), "--solver", solver],
            &[],
        );
        assert_eq!(code, 0, "{solver}: {out}\n{err}");
    }
}

/// A portfolio bundle whose answer came from cvc5: a Z3 recheck that
/// gives no verdict is unconfirmed, not a difference.
#[cfg(unix)]
#[test]
fn a_portfolio_bundle_tolerates_z3_unknown_on_recheck() {
    let s = Scratch::new(PROVABLE);
    let stuck = fake_solver(s.path(), "z3", "unknown");
    let yes = fake_solver(s.path(), "cvc5", "unsat");
    let env = [("FASTC_Z3", stuck.as_path()), ("FASTC_CVC5", yes.as_path())];
    let src = s.src();
    let bundle = s.path().join("bundle");
    let (code, _, err) = s.fastc(
        &[
            "prove",
            src.to_str().unwrap(),
            "--solver",
            "portfolio",
            "--bundle",
            bundle.to_str().unwrap(),
        ],
        &env,
    );
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = s.fastc(&["recheck", bundle.to_str().unwrap()], &env);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        format!("{out}{err}").to_lowercase().contains("unconfirmed"),
        "{out}\n{err}"
    );
    assert!(!format!("{out}{err}").contains("DIFFERS"), "{out}\n{err}");
}

/// Several functions, each with an `@ensures` only the SMT tier proves.
fn many_functions(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n {
        src.push_str(&format!(
            "@requires(x >= 0)\n@requires(x < 1000)\n@ensures(result > (x + {i}))\n\
             fn f{i}(x: i32) -> i32 {{\n    return x + {i} + 1;\n}}\n\n"
        ));
    }
    src.push_str("fn main() -> i32 {\n    return f0(1);\n}\n");
    src
}

/// Functions are proven on several threads (#256); cross-check runs cvc5
/// beside Z3 on each of them, and the verdicts and answers are the same
/// as on one thread. While a proof bundle is recorded everything runs on
/// one thread, so every obligation's query is in the bundle.
#[test]
fn cross_check_with_parallel_proving_and_bundles() {
    let (Some(_), Some(_)) = (z3(), cvc5()) else {
        eprintln!("skipping: needs z3 and cvc5");
        return;
    };
    let src = many_functions(12);
    let one = Scratch::new(&src);
    let (code, a, err) = one.prove_json("cross-check", &[("FASTC_PROVE_JOBS", Path::new("1"))]);
    assert_eq!(code, 0, "{err}");
    let many = Scratch::new(&src);
    let (code, b, err) = many.prove_json("cross-check", &[("FASTC_PROVE_JOBS", Path::new("8"))]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(a["obligations"], b["obligations"]);
    assert_eq!(a["checks"], b["checks"]);
    let smt: Vec<&serde_json::Value> = b["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["tier"] == "smt")
        .collect();
    assert!(smt.len() >= 12, "{b}");
    for o in &smt {
        assert_eq!(o["solvers"]["z3"], "unsat", "{o}");
        assert_eq!(o["solvers"]["cvc5"], "unsat", "{o}");
    }

    let s = Scratch::new(&src);
    let srcp = s.src();
    let bundle = s.path().join("bundle");
    let (code, _, err) = s.fastc(
        &[
            "prove",
            srcp.to_str().unwrap(),
            "--solver",
            "cross-check",
            "--bundle",
            bundle.to_str().unwrap(),
        ],
        &[("FASTC_PROVE_JOBS", Path::new("8"))],
    );
    assert_eq!(code, 0, "{err}");
    let m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(bundle.join("manifest.json")).unwrap())
            .unwrap();
    let recorded: std::collections::BTreeSet<String> = m["queries"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|q| q["obligations"].as_array().unwrap().iter())
        .filter_map(|o| o.as_str().map(str::to_string))
        .collect();
    for o in &smt {
        assert!(
            recorded.contains(o["id"].as_str().unwrap()),
            "{} not recorded: {m}",
            o["id"]
        );
    }
}

/// With the real cvc5: it proves what Z3 proves, finds the same
/// counterexample class, and its model is decoded to source values.
#[test]
fn real_cvc5_agrees_with_z3_and_its_models_decode() {
    let (Some(_), Some(_)) = (z3(), cvc5()) else {
        eprintln!("skipping: needs z3 and cvc5");
        return;
    };
    let s = Scratch::new(PROVABLE);
    let (code, report, err) = s.prove_json("cvc5", &[]);
    assert_eq!(code, 0, "{report}\n{err}");
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "proven", "{ens}");
    assert_eq!(ens["solvers"]["cvc5"], "unsat");
    let (code, report, _) = s.prove_json("cross-check", &[]);
    assert_eq!(code, 0, "{report}");
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["solvers"]["z3"], "unsat");
    assert_eq!(ens["solvers"]["cvc5"], "unsat");

    let s = Scratch::new(DISPROVABLE);
    let (code, report, _) = s.prove_json("cvc5", &[]);
    assert_ne!(code, 0);
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "disproved", "{ens}");
    let x = ens["counterexample"]["x"].as_i64().expect("x in the model");
    assert!(
        (0..9).contains(&x),
        "x = {x} is not a counterexample: {ens}"
    );
    // Cross-check reports Z3's (minimised) counterexample.
    let (_, report, _) = s.prove_json("cross-check", &[]);
    let ens = obligation(&report, "ensures");
    assert_eq!(ens["status"], "disproved", "{ens}");
    assert_eq!(ens["solvers"]["z3"], "sat");
    assert_eq!(ens["solvers"]["cvc5"], "sat");
}

/// The default report is unchanged: no `solver` mode, no per-obligation
/// `solvers`.
#[test]
fn the_default_report_has_no_portfolio_fields() {
    if z3().is_none() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let s = Scratch::new(PROVABLE);
    let (_, report, _) = s.prove_json("z3", &[]);
    assert!(report["solver"].get("mode").is_none(), "{report}");
    assert!(
        obligation(&report, "ensures").get("solvers").is_none(),
        "{report}"
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}
