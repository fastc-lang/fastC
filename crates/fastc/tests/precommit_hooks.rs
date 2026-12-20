//! `.pre-commit-hooks.yaml` (#85) and the CLI behaviour its hooks rely
//! on: `fastc fmt --check` with several files, `fastc check` without a
//! file inside a project. `scripts/test_precommit_hooks.py` runs the
//! hooks themselves through `pre-commit try-repo` in CI.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("HOME", dir.join(".cache"))
        .output()
        .expect("spawn fastc")
}

/// `(id, entry, pass_filenames)` for each hook. The file is a flat list
/// of maps, so a line scanner is enough (no YAML dependency).
fn hooks() -> Vec<(String, String, bool)> {
    let text = std::fs::read_to_string(repo().join(".pre-commit-hooks.yaml")).unwrap();
    let mut out: Vec<(String, String, bool)> = Vec::new();
    for line in text.lines() {
        if let Some(id) = line.strip_prefix("- id: ") {
            out.push((id.trim().to_string(), String::new(), true));
        } else if let Some(entry) = line.trim().strip_prefix("entry: ") {
            out.last_mut().unwrap().1 = entry.trim().to_string();
        } else if line.trim() == "pass_filenames: false" {
            out.last_mut().unwrap().2 = false;
        } else if line.trim().starts_with("language: ") {
            assert_eq!(
                line.trim(),
                "language: system",
                "hooks use the installed fastc"
            );
        }
    }
    out
}

#[test]
fn every_hook_runs_a_real_fastc_command() {
    let hooks = hooks();
    let ids: Vec<&str> = hooks.iter().map(|h| h.0.as_str()).collect();
    assert_eq!(
        ids,
        [
            "fastc-fmt",
            "fastc-fmt-write",
            "fastc-check",
            "fastc-spec-check",
            "fastc-prove"
        ]
    );
    let tmp = tempfile::tempdir().unwrap();
    for (id, entry, _) in &hooks {
        let words: Vec<&str> = entry.split_whitespace().collect();
        assert_eq!(words[0], "fastc", "{}", id);
        // Every subcommand and flag in the entry must be accepted.
        let mut args = words[1..].to_vec();
        args.push("--help");
        let o = fastc(tmp.path(), &args);
        assert!(
            o.status.success(),
            "hook {}: `{} --help` failed: {}",
            id,
            entry,
            String::from_utf8_lossy(&o.stderr)
        );
    }
    // Project-wide hooks don't take file names; fmt hooks do.
    assert!(
        hooks
            .iter()
            .all(|(id, _, pass)| *pass == id.starts_with("fastc-fmt"))
    );
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

#[test]
fn fmt_check_takes_many_files_and_names_the_unformatted_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    write(&d.join("a.fc"), "fn a() -> i32 {\n    return 1;\n}\n");
    write(&d.join("b.fc"), "fn  b( )->i32{return 2;}\n");
    write(&d.join("c.fc"), "fn  c( )->i32{return 3;}\n");

    let o = fastc(d, &["fmt", "--check", "a.fc", "b.fc", "c.fc"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}", err);
    assert!(err.contains("2 file(s) not formatted"), "{}", err);
    assert!(
        err.contains("  b.fc\n") && err.contains("  c.fc\n"),
        "{}",
        err
    );
    assert!(!err.contains("  a.fc\n"), "{}", err);

    // Without --check, every file is formatted in place.
    let o = fastc(d, &["fmt", "a.fc", "b.fc", "c.fc"]);
    assert!(o.status.success());
    let o = fastc(d, &["fmt", "--check", "a.fc", "b.fc", "c.fc"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    // A parse error fails the run but the other files are still checked.
    write(&d.join("bad.fc"), "fn {\n");
    let o = fastc(d, &["fmt", "--check", "bad.fc", "a.fc"]);
    assert_eq!(o.status.code(), Some(1));

    // Spec files (.fcs) are formatted as specs.
    write(
        &d.join("clamp.fcs"),
        "@requires(lo <= hi)\nspec fn clamp(x: i32, lo: i32, hi: i32) -> i32;\n",
    );
    write(
        &d.join("messy.fcs"),
        "@requires(lo<=hi)\nspec  fn clamp(x:i32,lo:i32,hi:i32)->i32;\n",
    );
    let o = fastc(d, &["fmt", "--check", "clamp.fcs", "messy.fcs", "a.fc"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}", err);
    assert!(
        err.contains("1 file(s) not formatted") && err.contains("  messy.fcs\n"),
        "{}",
        err
    );
    assert!(
        fastc(d, &["fmt", "messy.fcs", "clamp.fcs"])
            .status
            .success()
    );
    assert!(
        fastc(d, &["fmt", "--check", "messy.fcs", "clamp.fcs"])
            .status
            .success()
    );

    // -o and JSON output take one file.
    let o = fastc(d, &["fmt", "-o", "-", "a.fc", "b.fc"]);
    assert!(!o.status.success());
}

#[test]
fn check_without_a_file_checks_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    write(
        &d.join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    );
    write(
        &d.join("src/main.fc"),
        "mod util;\n\nfn main() -> i32 {\n    return util::two();\n}\n",
    );
    write(
        &d.join("src/util.fc"),
        "pub fn two() -> i32 {\n    return 2;\n}\n",
    );
    let o = fastc(d, &["check"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // From a subdirectory too, as pre-commit may run it.
    let o = fastc(&d.join("src"), &["check"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    write(
        &d.join("src/util.fc"),
        "pub fn two() -> i32 {\n    return true;\n}\n",
    );
    assert!(!fastc(d, &["check"]).status.success());

    let empty = tempfile::tempdir().unwrap();
    let o = fastc(empty.path(), &["check"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no input file"));
}
