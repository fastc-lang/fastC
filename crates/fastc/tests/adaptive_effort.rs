//! Adaptive solver effort: an obligation Z3 answers `unknown` at the
//! configured resource limit is retried at 4x the limit, then 4x again, up
//! to a ceiling (`prove_rlimit_max`, default 16x). The verdict stays
//! deterministic, the effort used is reported, and each step is cached.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fastc::discharge::{
    CacheStats, DEFAULT_EFFORT_FACTOR, DischargeConfig, DischargeReport, Status, cache_stats,
    effective_rlimit_max, effort_steps,
};

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// Proven with Z3 5.5.0 at about 1 million units, `unknown` at 100,000:
/// in reach of the default ceiling from a limit of 100,000 (1.6 million).
const MIDPOINT: &str = "\
@requires((lo >= 0) && (lo <= hi))
@ensures((result >= lo) && (result <= hi))
fn midpoint(lo: i32, hi: i32) -> i32 {
    return (lo + ((hi - lo) / 2));
}
";

/// Not provable at any limit worth trying (factoring a prime).
const FACTOR: &str = "\
@requires((a > cast(i64, 1)) && (a < cast(i64, 2147483647)))
@requires((b > cast(i64, 1)) && (b < cast(i64, 2147483647)))
@ensures(result != cast(i64, 1000000007))
fn product(a: i64, b: i64) -> i64 {
    return (a * b);
}
";

#[test]
fn steps_grow_by_four_up_to_the_ceiling() {
    assert_eq!(
        effort_steps(10_000_000, 160_000_000),
        vec![10_000_000, 40_000_000, 160_000_000]
    );
    // The last step is capped at the ceiling.
    assert_eq!(
        effort_steps(10_000_000, 100_000_000),
        vec![10_000_000, 40_000_000, 100_000_000]
    );
    // A ceiling at the limit turns escalation off.
    assert_eq!(effort_steps(10_000_000, 10_000_000), vec![10_000_000]);
    // The default ceiling is a multiple of the limit, and a configured
    // ceiling below the limit is the limit.
    assert_eq!(
        effective_rlimit_max(1_000, None),
        1_000 * DEFAULT_EFFORT_FACTOR
    );
    assert_eq!(effective_rlimit_max(1_000, Some(10)), 1_000);
    assert_eq!(effective_rlimit_max(u64::MAX, None), u64::MAX);
}

fn cfg(rlimit: u64, max: Option<u64>, root: Option<PathBuf>) -> DischargeConfig {
    DischargeConfig {
        enable: true,
        smt_budget_ms: 60_000,
        smt_rlimit: rlimit,
        smt_rlimit_max: max,
        cache_root: root,
        ..DischargeConfig::default()
    }
}

fn discharge(src: &str, cfg: &DischargeConfig) -> (DischargeReport, CacheStats) {
    let src = format!("{}\nfn main() -> i32 {{ return 0; }}\n", src);
    let before = cache_stats();
    let (_c, _h, report) = fastc::compile_with_p10_and_discharge(
        &src,
        "effort.fc",
        false,
        fastc::P10Config::standard(),
        cfg,
    )
    .expect("compile");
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

fn ensures<'a>(r: &'a DischargeReport, function: &str) -> &'a fastc::discharge::ContractObligation {
    r.obligations
        .iter()
        .find(|o| o.function == function && o.kind == fastc::discharge::ObligationKind::Ensures)
        .unwrap_or_else(|| panic!("no @ensures of {function}: {}", r.to_json()))
}

#[test]
fn an_unknown_is_retried_at_a_higher_limit_and_the_effort_reported() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // Without escalation: unknown at the limit.
    let (off, _) = discharge(MIDPOINT, &cfg(100_000, Some(100_000), None));
    let ob = ensures(&off, "midpoint");
    assert!(
        matches!(ob.status, Status::Unknown { .. }),
        "{:?}",
        ob.status
    );
    assert_eq!(ob.effort, None);

    // With the default ceiling (16x): proven, at more than the limit.
    let (on, _) = discharge(MIDPOINT, &cfg(100_000, None, None));
    let ob = ensures(&on, "midpoint");
    assert!(
        matches!(ob.status, Status::Proven { .. }),
        "{:?}",
        ob.status
    );
    let effort = ob.effort.expect("effort reported");
    assert_eq!(effort.base, 100_000);
    assert!(
        effort.rlimit == 400_000 || effort.rlimit == 1_600_000,
        "{effort:?}"
    );
    // The report says so, and names the obligation as expensive.
    let json: serde_json::Value = serde_json::from_str(&on.to_json()).unwrap();
    let o = json["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["function"] == "midpoint" && o["clause"] == "ensures")
        .unwrap();
    assert_eq!(o["effort"]["base"], 100_000);
    assert_eq!(o["effort"]["rlimit"], effort.rlimit);
    let hint = o["expensive"].as_str().unwrap();
    assert!(hint.contains("midpoint"), "{hint}");
    assert!(hint.contains("@ensures"), "{hint}");

    // An obligation answered at the limit reports no effort.
    let (easy, _) = discharge(MIDPOINT, &cfg(10_000_000, None, None));
    assert_eq!(ensures(&easy, "midpoint").effort, None);
}

#[test]
fn an_unknown_at_the_ceiling_names_the_ceiling() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let (r, _) = discharge(FACTOR, &cfg(20_000, Some(80_000), None));
    let ob = ensures(&r, "product");
    let Status::Unknown { reason, timed_out } = &ob.status else {
        panic!("{:?}", ob.status);
    };
    assert!(!timed_out);
    assert!(reason.contains("rlimit 80000"), "{reason}");
    assert_eq!(ob.effort.map(|e| e.rlimit), Some(80_000));
    let hint = ob.effort_hint().unwrap();
    assert!(hint.contains("prove_rlimit_max"), "{hint}");
    assert!(hint.contains("product"), "{hint}");
}

#[test]
fn escalation_is_deterministic_and_cached() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let c = cfg(100_000, None, Some(dir.path().to_path_buf()));
    let (first, s1) = discharge(MIDPOINT, &c);
    assert!(s1.z3_runs > 0);
    let (second, s2) = discharge(MIDPOINT, &c);
    assert_eq!(s2.z3_runs, 0, "every step answered from the cache");
    assert_eq!(first.to_json(), second.to_json());
    // The per-query cache alone (a fresh function cache) replays every
    // step too: same verdict, same effort, no solver.
    let fresh = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(dir.path().join(".fastc/cache/discharge")).unwrap() {
        let entry = entry.unwrap();
        let to = fresh.path().join(".fastc/cache/discharge");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
    let (third, s3) = discharge(
        MIDPOINT,
        &cfg(100_000, None, Some(fresh.path().to_path_buf())),
    );
    assert_eq!(s3.z3_runs, 0);
    assert_eq!(first.to_json(), third.to_json());
    // Another ceiling is another key: no stale verdict is reused.
    let (off, _) = discharge(
        MIDPOINT,
        &cfg(100_000, Some(100_000), Some(dir.path().to_path_buf())),
    );
    assert!(matches!(
        ensures(&off, "midpoint").status,
        Status::Unknown { .. }
    ));
}

fn fastc(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.current_dir(dir).env("XDG_CACHE_HOME", dir.join("xdg"));
    cmd
}

fn midpoint_ensures(out: &Output) -> serde_json::Value {
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "bad JSON ({e}): {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    report["obligations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["function"] == "midpoint" && o["clause"] == "ensures")
        .cloned()
        .unwrap()
}

#[test]
fn the_ceiling_comes_from_the_flag_or_fastc_toml() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("m.fc");
    std::fs::write(
        &file,
        format!("{MIDPOINT}\nfn main() -> i32 {{ return midpoint(2, 8); }}\n"),
    )
    .unwrap();
    let prove = |extra: &[&str]| {
        fastc(tmp.path())
            .args(["prove", "m.fc", "--output-format", "json"])
            .args(["--prove-rlimit", "100000"])
            .args(extra)
            .output()
            .unwrap()
    };
    let on = midpoint_ensures(&prove(&[]));
    assert_eq!(on["status"], "proven", "{on}");
    assert_eq!(on["effort"]["base"], 100000, "{on}");
    let off = midpoint_ensures(&prove(&["--prove-rlimit-max", "100000"]));
    assert_eq!(off["status"], "unknown", "{off}");
    assert!(off.get("effort").is_none(), "{off}");

    // In a project, `[verification] prove_rlimit_max` sets it.
    let proj = tmp.path().join("p");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(
        proj.join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[verification]\n\
         prove_rlimit = 100000\nprove_rlimit_max = 100000\n",
    )
    .unwrap();
    std::fs::copy(&file, proj.join("src/main.fc")).unwrap();
    let out = fastc(&proj)
        .args(["prove", "--output-format", "json"])
        .output()
        .unwrap();
    assert_eq!(midpoint_ensures(&out)["status"], "unknown");
    let out = fastc(&proj)
        .args([
            "prove",
            "--output-format",
            "json",
            "--prove-rlimit-max",
            "1600000",
        ])
        .output()
        .unwrap();
    assert_eq!(midpoint_ensures(&out)["status"], "proven");
}

#[test]
fn the_ceiling_is_a_gate_setting() {
    use fastc::specgate::GatePolicy;
    let base = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n";
    let default = GatePolicy::from_manifest_text(base).unwrap();
    assert_eq!(default, GatePolicy::default());
    // Unset, the rendered policy is the one recorded before 1.6.
    assert!(!default.render().contains("prove_rlimit_max"));
    let raised = GatePolicy::from_manifest_text(&format!(
        "{base}\n[verification]\nprove_rlimit_max = 1000000000\n"
    ))
    .unwrap();
    let changes = raised.changes_from(&default);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(
        changes[0]
            .line
            .contains("prove_rlimit_max: default -> 1000000000"),
        "{changes:?}"
    );
    assert!(!changes[0].relaxed);
    // It is recorded, and read back.
    let entry = raised.entry().expect("a non-default policy is recorded");
    assert_eq!(GatePolicy::parse(&entry.source).unwrap(), raised);
}
