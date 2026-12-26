//! The FFI wrapper examples in `examples/ffi_wrappers/` (#80) must
//! build with `-Wall -Werror`, run and print what the guide at
//! `documentation/docs/c-interop/safe-wrappers.md` says, and every
//! fastC block on that page must be a verbatim excerpt of one of them.
//!
//! The build-and-run tests are skipped (with a message) when no C
//! compiler is on PATH. Generated C targets POSIX, so Windows CI doesn't
//! run integration tests.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn examples() -> PathBuf {
    repo_root().join("examples/ffi_wrappers")
}

fn find_cc() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|c| {
        Command::new(c)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// Compile `src` (fastC source text) as `<name>.fc` in `work`, build it
/// with `extra_c` files from the examples directory and run it there.
fn build_and_run(cc: &str, work: &Path, name: &str, src: &str, extra_c: &[&str]) -> Output {
    let fc = work.join(format!("{name}.fc"));
    std::fs::write(&fc, src).unwrap();
    let c = work.join(format!("{name}.c"));
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .expect("run fastc");
    assert!(
        out.status.success(),
        "fastc compile {name}.fc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let exe = work.join(name);
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c11", "-Wall", "-Werror"]).arg(&c);
    for f in extra_c {
        cmd.arg(examples().join(f));
    }
    let out = cmd.arg("-o").arg(&exe).output().expect("run cc");
    assert!(
        out.status.success(),
        "{cc} {name}.c failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Command::new(&exe)
        .current_dir(work)
        .output()
        .expect("run example")
}

fn example(name: &str) -> String {
    std::fs::read_to_string(examples().join(format!("{name}.fc"))).unwrap()
}

fn check_stdout(name: &str, extra_c: &[&str], want: &str) {
    let Some(cc) = find_cc() else {
        eprintln!("skipping: no C compiler on PATH");
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let run = build_and_run(cc, work.path(), name, &example(name), extra_c);
    assert!(
        run.status.success(),
        "{name} failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), want, "{name} stdout");
}

#[test]
fn parse_int_is_total() {
    check_stdout(
        "parse_int",
        &[],
        "\"42\" 42\n\
         \"-9007199254740993\" -9007199254740993\n\
         \"999999999999999999\" 999999999999999999\n\
         \"9223372036854775806\" 9223372036854775806\n\
         \"9999999999999999999\" none\n\
         \"12abc\" none\n\
         \" 7\" none\n\
         \"-\" none\n\
         \"\" none\n",
    );
}

#[test]
fn format_int_clamps_to_cap() {
    check_stdout(
        "format_int",
        &["c/tinyfmt.c"],
        "\"-2147483647\"\n\"123\"\n\"\"\n",
    );
}

#[test]
fn format_int_stops_an_oversized_cap_before_c_runs() {
    let Some(cc) = find_cc() else {
        eprintln!("skipping: no C compiler on PATH");
        return;
    };
    let src = example("format_int");
    // Mutate the call *after* format_and_show's guard. Changing the
    // public example's input would exercise only its early return.
    let call = "tinyfmt::format_i32(buf, cap, value)";
    assert_eq!(src.matches(call).count(), 1, "format_int.fc changed");
    let bad = src.replace(call, "tinyfmt::format_i32(buf, cast(usize, 32), value)");
    let work = tempfile::tempdir().unwrap();
    let run = build_and_run(cc, work.path(), "format_int", &bad, &["c/tinyfmt.c"]);
    assert!(!run.status.success(), "an oversized cap must abort");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains(
            "contract violated: PO-7f070a76a7: @requires(cap <= out.len) in tinyfmt::format_i32"
        ),
        "stderr: {stderr}"
    );
}

#[test]
fn format_and_show_rejects_invalid_cap_without_calling_the_wrapper() {
    let Some(cc) = find_cc() else {
        eprintln!("skipping: no C compiler on PATH");
        return;
    };
    let src = example("format_int");
    let call = "format_and_show(addrm(buf), cast(usize, 16), -2147483647)";
    assert_eq!(src.matches(call).count(), 1, "format_int.fc changed");
    for cap in ["0", "32"] {
        let bad = src.replace(call, &call.replace("16", cap));
        let work = tempfile::tempdir().unwrap();
        let run = build_and_run(cc, work.path(), "format_int", &bad, &["c/tinyfmt.c"]);
        assert_eq!(run.status.code(), Some(1), "cap={cap}: {run:?}");
        assert!(run.stdout.is_empty() && run.stderr.is_empty(), "{run:?}");
    }
}

#[test]
fn snprintf_is_called_directly_through_a_variadic_extern() {
    check_stdout("snprintf", &[], "\"-90071992547409\"\n\"123\"\n\"\"\n");
}

/// The snprintf wrapper's buffer-length preconditions are proven at
/// every call, so the whole example passes V3 (#181).
#[test]
fn snprintf_wrapper_passes_v3() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["prove", "--level", "V3"])
        .arg(examples().join("snprintf.fc"))
        .output()
        .expect("run fastc prove");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let entry = |f: &str| {
        text.lines().any(|l| {
            l.contains(f) && l.contains("cap <= out.len") && l.contains("proven at every call site")
        })
    };
    assert!(
        entry("cfmt::format_i64") && entry("cfmt::raw_format"),
        "{text}"
    );
}

#[test]
fn file_io_checks_both_read_limits_and_the_foreign_count() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file_io.fc");
    let src = example("file_io");
    for (from, to, expected) in [
        ("", "", "proven at every call site"),
        (
            "max = buf.len;",
            "max = cast(usize, 65);",
            "->cfile::read_into",
        ),
        ("n > buf.len", "n > 65", "vec::get"),
    ] {
        std::fs::write(&path, src.replace(from, to)).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(["prove", "--level", "V3"])
            .arg(&path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            out.status.success(),
            from.is_empty(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            text.lines().any(|line| line.contains(expected)
                && (from.is_empty() || line.contains("runtime") || line.contains("disproved"))),
            "{text}"
        );
    }
}

#[test]
fn file_io_round_trips_through_stdio() {
    check_stdout(
        "file_io",
        &[],
        "hello from fastC via stdio\n26 bytes read back\nmissing file: none\n",
    );
}

#[test]
fn caps_report_lists_the_extern_functions() {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["caps", "--output-format", "markdown"])
        .arg(examples().join("file_io.fc"))
        .output()
        .expect("run fastc caps");
    assert!(out.status.success());
    let report = String::from_utf8_lossy(&out.stdout);
    assert!(
        report.contains(
            "Extern (FFI) functions: `cfile::fclose`, `cfile::fopen`, `cfile::fread`, \
             `cfile::fwrite`"
        ),
        "{report}"
    );
    assert!(report.contains("| `cfile::read_into` | yes | CapFsRead |"));
    assert!(report.contains("| `cfile::write_all` | yes | CapFsWrite |"));
}

/// Every unmarked or `verdicts` fastC block in the guide is copied
/// from an example file, so the page can't drift from what CI runs.
#[test]
fn guide_embeds_current_sources() {
    let page =
        std::fs::read_to_string(repo_root().join("documentation/docs/c-interop/safe-wrappers.md"))
            .unwrap();
    let sources: Vec<String> = ["parse_int", "format_int", "file_io", "snprintf"]
        .iter()
        // `page.lines()` removes CRLF. Compare the same line endings on
        // Windows while preserving all other bytes of each example.
        .map(|n| example(n).replace("\r\n", "\n"))
        .collect();
    let mut prev = "";
    let mut checked = 0;
    let mut lines = page.lines();
    while let Some(line) = lines.next() {
        if line.trim() == "```fastc" {
            let mut block = String::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                block.push_str(l);
                block.push('\n');
            }
            if !prev.contains("expect-error") {
                assert!(
                    sources.iter().any(|s| s.contains(&block)),
                    "safe-wrappers.md block is not in examples/ffi_wrappers:\n{block}"
                );
                checked += 1;
            }
        }
        prev = line;
    }
    assert_eq!(checked, 4, "expected the four worked examples on the page");
}
