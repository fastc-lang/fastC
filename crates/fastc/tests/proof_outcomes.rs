//! "What this run guarantees": the summary that ends `fastc prove` and
//! `fastc verify`, and their `guarantees` JSON object
//! (`fastc.guarantees.v1`), checked against golden output.

use std::path::Path;
use std::process::{Command, Output};

const PROGRAM: &str = r#"@requires(n <= 1000)
@ensures(result >= n)
fn bump(n: i32) -> i32 {
    return n + 1;
}

@panics(never)
@requires(d != 0)
@example(ratio(6, 3) == 2)
@ensures(result == (n / d))
fn ratio(n: u32, d: u32) -> u32 {
    return n / d;
}

fn twice(x: i32) -> i32 {
    return x * 2;
}

fn main() -> i32 {
    discard(ratio(6, 3));
    discard(twice(4));
    return bump(1) - 2;
}
"#;

/// `PROGRAM` with `twice`'s overflow ruled out, so V3 holds: since 1.6
/// (RFC 0014) V3 needs every safety check proven.
fn program_v3() -> String {
    PROGRAM.replace(
        "fn twice(x: i32) -> i32 {",
        "@requires(x <= 1000)\n@requires(x >= -1000)\nfn twice(x: i32) -> i32 {",
    )
}

const DOC: &str = "  See https://docs.fastc-lang.com/language/what-proofs-guarantee/\n";

const NEVER: &str = "  - Never covered: termination, allocation failure, stack depth, FFI and \
                     unsafe code, the trusted base, whether the contract says what you meant.\n";

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn have_cc() -> bool {
    Command::new("cc").arg("--version").output().is_ok()
}

/// The summary: from its first line to the end.
fn summary(out: &str) -> &str {
    let at = out
        .find("What this run guarantees")
        .unwrap_or_else(|| panic!("no summary in\n{out}"));
    &out[at..]
}

fn file() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.fc"), PROGRAM).unwrap();
    dir
}

#[test]
fn prove_ends_with_what_the_run_guarantees() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = file();
    let o = fastc(dir.path(), &["prove", "a.fc"]);
    assert!(o.status.success(), "{}", stdout(&o));
    let expected = [
        "What this run guarantees (V2, does not meet V3):\n",
        "  - Contracts: 4 of 4 goals proven; a proven @ensures holds on every return, so \
         callers may rely on it.\n",
        "  - @requires proven at every call site: 2 (no caller passes bad input, entry check removed for this run; header builds keep it).\n",
        "  - Removed from the C as proven (can't fire): 2 contract, 3 safety.\n",
        "  - Runtime checks left: 1 safety; each aborts the program if it fails.\n",
        "  - @panics(never): 1 proven trap-free for inputs meeting @requires, 0 not.\n",
        "  - @example: 1 entailed by the contract (it pins that result down), 0 not.\n",
        "  - Rests on 1 assumption(s) (listed above) and the trusted base.\n",
        NEVER,
        DOC,
    ]
    .concat();
    assert_eq!(summary(&stdout(&o)), expected);
}

#[test]
fn prove_below_v2_says_every_check_stays() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = file();
    let o = fastc(dir.path(), &["prove", "a.fc", "--level", "V1"]);
    let expected = [
        "What this run guarantees (V1, meets V3):\n",
        "  - Contracts: 4 of 4 goals proven; a proven @ensures holds on every return, so \
         callers may rely on it.\n",
        "  - Runtime checks left: 2 contract, 2 entry; each aborts the program if it fails.\n",
        "  - Safety checks (overflow, division, shift, bounds): all kept at V1; nothing is \
         removed below V2.\n",
        "  - @panics(never): 1 proven trap-free for inputs meeting @requires, 0 not.\n",
        "  - @example: 1 entailed by the contract (it pins that result down), 0 not.\n",
        "  - Rests on 3 assumption(s) (listed above) and the trusted base.\n",
        NEVER,
        DOC,
    ]
    .concat();
    assert_eq!(summary(&stdout(&o)), expected);

    let o = fastc(dir.path(), &["prove", "a.fc", "--level", "V0"]);
    let out = stdout(&o);
    let s = summary(&out);
    assert!(
        s.starts_with("What this run guarantees (V0, meets V3):\n"),
        "{s}"
    );
    assert!(
        s.contains("  - Contracts: not checked at V0 (4 clause(s) unchecked);"),
        "{s}"
    );
}

#[test]
fn a_failing_verdict_says_so() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("a.fc"),
        "@ensures(result > n)\nfn same(n: i32) -> i32 {\n    return n;\n}\n\n\
         fn main() -> i32 {\n    return same(0);\n}\n",
    )
    .unwrap();
    let o = fastc(dir.path(), &["prove", "a.fc", "--level", "V3"]);
    assert_eq!(o.status.code(), Some(1));
    let out = stdout(&o);
    let s = summary(&out);
    assert!(
        s.starts_with("What this run guarantees (V3, verification fails):\n"),
        "{s}"
    );
    assert!(
        s.contains("  - Contracts: 0 of 1 goals proven;")
            && s.contains("  - Runtime checks left: 1 contract;"),
        "{s}"
    );
}

#[test]
fn prove_json_has_a_stable_guarantees_object() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = file();
    let o = fastc(dir.path(), &["prove", "a.fc", "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let expected = serde_json::json!({
        "schema": "fastc.guarantees.v1",
        "level": "V2",
        "passes": true,
        "meets_v3": false,
        "level_reached": "V2",
        "contracts": {"proven": 4, "total": 4, "unchecked": 0},
        "requires": {"total": 2, "proven_at_call_sites": 2},
        "checks_removed": {"contract": 2, "entry": 2, "safety": 3, "total": 7},
        "runtime_checks_kept": {"contract": 0, "entry": 0, "safety": 1, "total": 1},
        "panics_never": {"proven": 1, "not_proven": 0},
        "examples": {"entailed": 1, "not_entailed": 0},
        "runtime_checks_allowed": 0,
        "assumptions": 1,
        "not_covered": [
            "termination",
            "allocation failure",
            "stack depth",
            "FFI and unsafe code",
            "the trusted base (compiler, prelude, runtime, C compiler, solver)",
            "whether the contract says what you meant"
        ],
        "doc": "https://docs.fastc-lang.com/language/what-proofs-guarantee/",
    });
    assert_eq!(v["guarantees"], expected);
    // The count agrees with the ledger it summarises.
    assert_eq!(
        v["verdict"]["assumptions"].as_array().unwrap().len(),
        v["guarantees"]["assumptions"].as_u64().unwrap() as usize
    );
}

#[test]
fn verify_ends_with_what_the_run_guarantees() {
    if !have_cc() || !z3_available() {
        eprintln!("skipping: needs cc and z3");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc(dir.path(), &["new", "p", "--no-agent-files"]);
    assert!(o.status.success());
    let root = dir.path().join("p");
    std::fs::write(root.join("src/main.fc"), program_v3()).unwrap();
    let o = fastc(&root, &["verify", "--level", "V3", "--no-run"]);
    let out = stdout(&o);
    assert!(o.status.success(), "{out}");
    let expected = [
        "What this run guarantees (V3, meets V3):\n",
        "  - Contracts: 6 of 6 goals proven; a proven @ensures holds on every return, so \
         callers may rely on it.\n",
        "  - @requires proven at every call site: 4 (no caller passes bad input, entry check removed for this run; header builds keep it).\n",
        "  - Removed from the C as proven (can't fire): 2 contract, 4 safety.\n",
        "  - Runtime checks left: none in the bodies the verifier models.\n",
        "  - @panics(never): 1 proven trap-free for inputs meeting @requires, 0 not.\n",
        "  - @example: 1 entailed by the contract (it pins that result down), 0 not.\n",
        "  - Rests on 1 assumption(s) (`fastc assumptions` lists them) and the trusted base.\n",
        NEVER,
        DOC,
    ]
    .concat();
    assert_eq!(summary(&out), expected);
    assert!(
        out.contains("verify: ok\nWhat this run guarantees"),
        "{out}"
    );

    let o = fastc(&root, &["verify", "--no-run", "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["guarantees"]["schema"], "fastc.guarantees.v1");
    assert_eq!(v["guarantees"]["level"], "V2");
    assert_eq!(v["guarantees"]["level_reached"], "V3");

    // Stopped before the proofs ran: nothing is claimed.
    std::fs::write(
        root.join("src/main.fc"),
        "fn main() -> i32 {\n    let ok: bool = true;\n    return 0;\n}\n",
    )
    .unwrap();
    let o = fastc(&root, &["verify"]);
    let out = stdout(&o);
    assert!(
        out.ends_with(
            "What this run guarantees: nothing yet; it stopped before the proofs ran. See \
             https://docs.fastc-lang.com/language/what-proofs-guarantee/\n"
        ),
        "{out}"
    );
    let o = fastc(&root, &["verify", "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["guarantees"].is_null(), "{v}");
}

#[test]
fn removed_entries_are_not_unresolved_or_counted_as_runtime() {
    if !z3_available() {
        return;
    }
    let dir = file();
    let unresolved = fastc(dir.path(), &["obligations", "a.fc", "--unresolved"]);
    let text = stdout(&unresolved);
    assert!(
        unresolved.status.success() && !text.contains("entry check removed"),
        "{text}"
    );
    let full = stdout(&fastc(dir.path(), &["obligations", "a.fc"]));
    assert!(full.contains("2 proven at call sites, 0 runtime"), "{full}");
}
