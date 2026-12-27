use fastc::{fmt, parse};

#[test]
fn syntax_and_round_trip() {
    let src = "@stack(<=256)\n@panics(never)\nfn leaf() -> i32 { return 3; }";
    let formatted = fmt::format(src, "test.fc").unwrap();
    assert!(formatted.contains("@stack(<= 256)"));
    assert_eq!(fmt::format(&formatted, "test.fc").unwrap(), formatted);
    for annotation in [
        "@stack(3)",
        "@stack(<= -1)",
        "@stack(<= 2) @stack(<= 3)",
        "@stack(<= 18446744073709551616)",
    ] {
        assert!(parse(&format!("{annotation} fn f() {{}}"), "test.fc").is_err());
    }
}

#[cfg(all(any(target_os = "linux", windows), target_arch = "x86_64"))]
mod native {
    use fastc::{compile, stack_report};
    use std::process::Command;

    const PROGRAM: &str = "fn leaf() -> i32 { return 3; }\nfn entry() -> i32 { return leaf(); }\nfn main() -> i32 { return entry(); }";

    #[test]
    fn checks_main_and_callees() {
        let report = stack_report(PROGRAM, "test.fc").unwrap();
        let entry = report["entry"].bytes.unwrap();
        assert!(entry > report["leaf"].bytes.unwrap());
        let target = if cfg!(windows) {
            // The Windows startup wrapper calls the CRT and GetCommandLineW.
            assert!(report["main"].bytes.is_none());
            assert!(
                report["main"]
                    .reason
                    .as_deref()
                    .unwrap()
                    .contains("unresolved call")
            );
            let bad = PROGRAM.replace("fn main", "@stack(<= 999999) fn main");
            assert!(compile(&bad, "test.fc").is_err());
            "fn entry"
        } else {
            assert!(report["main"].bytes.unwrap() > entry);
            "fn main"
        };
        let limit = report[target.trim_start_matches("fn ")].bytes.unwrap();
        let claim = |n| PROGRAM.replace(target, &format!("@stack(<= {n}) {target}"));
        compile(&claim(limit), "test.fc").unwrap();
        assert!(
            compile(&claim(limit - 1), "test.fc")
                .unwrap_err()
                .to_string()
                .contains("@stack")
        );
        assert!(compile(&format!("@stack(<= 0) {PROGRAM}"), "test.fc").is_err());
    }

    #[test]
    fn proven_unsigned_recursion_has_a_finite_depth() {
        if !Command::new("z3")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return;
        }
        let src = "@decreases(n)
fn down(n: u8) -> i32 {
    if (n == 0) { return 0; }
    return down(n - 1);
}
fn entry() -> i32 { return down(255); }
fn main() -> i32 { return entry(); }";
        let report = stack_report(src, "test.fc").unwrap();
        let peak = report["down"].bytes.unwrap_or_else(|| panic!("{report:?}"));
        assert!(peak >= 256 * 8 && peak.is_multiple_of(256));
        assert!(report["entry"].bytes.unwrap() > peak);
        let claim = |n| format!("@stack(<= {n}) {src}");
        stack_report(&claim(peak), "test.fc").unwrap();
        assert!(stack_report(&claim(peak - 1), "test.fc").is_err());
        for bad in [src.replace("@decreases(n)", ""), src.replace("n - 1", "n")] {
            let report = stack_report(&bad, "test.fc").unwrap();
            assert!(report["down"].bytes.is_none());
            assert!(report["entry"].bytes.is_none());
        }
    }

    #[test]
    fn recursion_propagates_to_callers() {
        let src = "fn again() -> i32 { return again(); } fn main() -> i32 { return again(); }";
        let report = stack_report(src, "test.fc").unwrap();
        assert!(report["again"].bytes.is_none());
        assert!(report["main"].bytes.is_none());
        assert!(compile(&format!("@stack(<= 999999) {src}"), "test.fc").is_err());
    }

    #[test]
    fn cli_and_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("entry.fc");
        std::fs::write(&file, format!("@stack(<= 256) @panics(never) {PROGRAM}")).unwrap();
        let run = |args: &[&str]| {
            let output = Command::new(env!("CARGO_BIN_EXE_fastc"))
                .args(args)
                .arg(&file)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        let report: serde_json::Value =
            serde_json::from_str(&run(&["stack", "--output-format", "json"])).unwrap();
        assert_eq!(report["leaf"]["limit"], 256);
        assert!(report["entry"]["bytes"].is_number());
        assert_eq!(report["main"]["bytes"].is_number(), !cfg!(windows));
        let ledger = run(&["assumptions"]);
        // Neither function has a loop or recursion, so both are proven to
        // terminate (#294) and the claim assumes nothing about it either.
        assert!(!ledger.contains("termination"));
        assert!(!ledger.contains("\"stack\""));
        std::fs::write(&file, format!("@panics(never) {PROGRAM}")).unwrap();
        assert!(run(&["assumptions"]).contains("\"stack\""));
    }
}
