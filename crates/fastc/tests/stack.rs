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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod native {
    use fastc::{compile, stack_report};
    use std::process::Command;

    const PROGRAM: &str = "fn leaf() -> i32 { return 3; }\nfn main() -> i32 { return leaf(); }";

    #[test]
    fn checks_main_and_callees() {
        let report = stack_report(PROGRAM, "test.fc").unwrap();
        let main = report["main"].bytes.unwrap();
        assert!(main > report["leaf"].bytes.unwrap());
        let claim = |n| PROGRAM.replace("fn main", &format!("@stack(<= {n}) fn main"));
        compile(&claim(main), "test.fc").unwrap();
        assert!(
            compile(&claim(main - 1), "test.fc")
                .unwrap_err()
                .to_string()
                .contains("@stack")
        );
        assert!(compile(&format!("@stack(<= 0) {PROGRAM}"), "test.fc").is_err());
    }

    #[test]
    fn recursion_propagates_to_callers() {
        let src = "fn again() -> i32 { return again(); } fn main() -> i32 { return again(); }";
        let report = stack_report(src, "test.fc").unwrap();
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
        assert!(report["main"]["bytes"].is_number());
        let ledger = run(&["assumptions"]);
        // Neither function has a loop or recursion, so both are proven to
        // terminate (#294) and the claim assumes nothing about it either.
        assert!(!ledger.contains("termination"));
        assert!(!ledger.contains("\"stack\""));
        std::fs::write(&file, format!("@panics(never) {PROGRAM}")).unwrap();
        assert!(run(&["assumptions"]).contains("\"stack\""));
    }
}
