//! Stage 1.3 module-level header tests.
//!
//! Tests the lenient enforcement mode (default for back-compat):
//! - `mod foo { ... }` without `//!` parses fine.
//! - `mod foo { ... }` with `//!` must have the complete required-key set.
//! - Cross-module: `@owns` uniqueness, `@depends` exhaustiveness,
//!   `@arch` layering.

use fastc::compile;

#[test]
fn legacy_module_without_header_compiles() {
    // A bare `mod foo { ... }` block with no `//!` lines is a v1.x
    // legacy module — parses and compiles untouched.
    let src = r#"
        mod legacy {
            pub fn helper(x: i32) -> i32 {
                return (x + 1);
            }
        }
        fn main() -> i32 {
            return legacy::helper(0);
        }
    "#;
    let r = compile(src, "legacy.fc");
    assert!(r.is_ok(), "legacy module rejected: {:?}", r.unwrap_err());
}

#[test]
fn complete_module_header_compiles() {
    let src = r#"
        mod tested {
            //! @module = "tested"
            //! @owns = "tested"
            //! @arch = "core"
            //! @depends = ""
            //! @threading = "single"
            //! @invariants = "non-negative"
            pub fn double(x: i32) -> i32 {
                return (x + x);
            }
        }
        fn main() -> i32 {
            return tested::double(3);
        }
    "#;
    let r = compile(src, "complete.fc");
    assert!(
        r.is_ok(),
        "complete module header rejected: {:?}",
        r.unwrap_err()
    );
}

#[test]
fn partial_header_is_rejected() {
    // Module has a `//!` line but is missing required keys.
    let src = r#"
        mod partial {
            //! @module = "partial"
            //! @owns = "partial"
            pub fn id(x: i32) -> i32 { return x; }
        }
        fn main() -> i32 {
            return partial::id(0);
        }
    "#;
    let err = compile(src, "partial.fc").unwrap_err();
    let msg = format!("{:?}", err);
    assert!(
        msg.contains("partial header") || msg.contains("missing"),
        "expected partial-header diagnostic, got: {}",
        msg
    );
}

#[test]
fn duplicate_owns_namespace_is_rejected() {
    let src = r#"
        mod alpha {
            //! @module = "alpha"
            //! @owns = "shared"
            //! @arch = "core"
            //! @depends = ""
            //! @threading = "single"
            //! @invariants = "ok"
            pub fn one() -> i32 { return 1; }
        }
        mod beta {
            //! @module = "beta"
            //! @owns = "shared"
            //! @arch = "core"
            //! @depends = ""
            //! @threading = "single"
            //! @invariants = "ok"
            pub fn two() -> i32 { return 2; }
        }
        fn main() -> i32 {
            return ((alpha::one()) + (beta::two()));
        }
    "#;
    let err = compile(src, "dup_owns.fc").unwrap_err();
    let msg = format!("{:?}", err);
    assert!(
        msg.contains("@owns") && msg.contains("shared"),
        "expected @owns/'shared' duplicate diagnostic, got: {}",
        msg
    );
}

#[test]
fn arch_layering_rejects_low_to_high() {
    // bottom is declared first → rank 0. top is declared second →
    // rank 1. bottom depends on top — a lower layer depending on a
    // higher one violates the DAG rule.
    let src = r#"
        mod bottom {
            //! @module = "bottom"
            //! @owns = "bottom"
            //! @arch = "lower"
            //! @depends = "top"
            //! @threading = "single"
            //! @invariants = "ok"
            use top::ping;
            pub fn call_top() -> i32 { return ping(); }
        }
        mod top {
            //! @module = "top"
            //! @owns = "top"
            //! @arch = "upper"
            //! @depends = ""
            //! @threading = "single"
            //! @invariants = "ok"
            pub fn ping() -> i32 { return 1; }
        }
        fn main() -> i32 {
            return bottom::call_top();
        }
    "#;
    let err = compile(src, "arch_layers.fc").unwrap_err();
    let msg = format!("{:?}", err);
    assert!(
        msg.contains("layering"),
        "expected arch-layering diagnostic, got: {}",
        msg
    );
}

// ---- #170: a header value is exactly one quoted string ----

fn two_modules(beta_owns_line: &str, beta_arch_line: &str) -> String {
    format!(
        "mod alpha {{\n    //! @module = \"alpha\"\n    //! @owns = \"shared\"\n    \
         //! @arch = \"core\"\n    //! @depends = \"\"\n    //! @threading = \"single\"\n    \
         //! @invariants = \"ok\"\n    pub fn one() -> i32 {{ return 1; }}\n}}\n\
         mod beta {{\n    //! @module = \"beta\"\n    {beta_owns_line}\n    {beta_arch_line}\n    \
         //! @depends = \"\"\n    //! @threading = \"single\"\n    //! @invariants = \"ok\"\n    \
         pub fn two() -> i32 {{ return 2; }}\n}}\n\
         fn main() -> i32 {{ return (alpha::one() - 1); }}\n"
    )
}

#[test]
fn trailing_comment_after_a_header_value_is_rejected() {
    // It used to become part of the value ("\"shared\"   // dup"), so
    // the duplicate @owns below went unnoticed.
    let src = two_modules("//! @owns = \"shared\"   // dup", "//! @arch = \"core\"");
    let err = format!("{:?}", compile(&src, "dup.fc").unwrap_err());
    assert!(
        err.contains("unexpected text `// dup` after the value of module header '@owns'"),
        "{err}"
    );
    let src = two_modules("//! @owns = \"b\"", "//! @arch = \"core\" // rank 0");
    let err = format!("{:?}", compile(&src, "arch.fc").unwrap_err());
    assert!(err.contains("module header '@arch'"), "{err}");
}

#[test]
fn without_the_trailing_comment_the_duplicate_owns_is_reported() {
    let src = two_modules("//! @owns = \"shared\"   ", "//! @arch = \"core\"");
    let err = format!("{:?}", compile(&src, "dup.fc").unwrap_err());
    assert!(
        err.contains("@owns namespace 'shared' is claimed by both 'alpha' and 'beta'"),
        "{err}"
    );
}

#[test]
fn unquoted_or_unterminated_header_values_are_rejected() {
    let src = two_modules("//! @owns = shared", "//! @arch = \"core\"");
    let err = format!("{:?}", compile(&src, "unquoted.fc").unwrap_err());
    assert!(err.contains("must be a quoted string"), "{err}");
    let src = two_modules("//! @owns = \"shared", "//! @arch = \"core\"");
    let err = format!("{:?}", compile(&src, "open.fc").unwrap_err());
    assert!(err.contains("missing its closing quote"), "{err}");
}

// ---- #171: `[package] strict_modules = true` ----

const HEADER: &str = "    //! @module = \"m\"\n    //! @owns = \"m\"\n    //! @arch = \"core\"\n    \
                      //! @depends = \"\"\n    //! @threading = \"single\"\n    //! @invariants = \"ok\"\n";

/// A project with `strict` in its manifest, `src/main.fc` = `main`, and
/// `src/util.fc` (loaded with `mod util;`, which has no header).
fn strict_project(strict: Option<bool>, main: &str) -> tempfile::TempDir {
    let tmp = tempfile::Builder::new()
        .prefix("fastc_strict_modules_")
        .tempdir()
        .unwrap();
    let flag = match strict {
        Some(b) => format!("strict_modules = {b}\n"),
        None => String::new(),
    };
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    std::fs::write(
        tmp.path().join("fastc.toml"),
        format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{flag}"),
    )
    .unwrap();
    std::fs::write(tmp.path().join("src/main.fc"), main).unwrap();
    std::fs::write(
        tmp.path().join("src/util.fc"),
        "pub fn two() -> i32 {\n    return 2;\n}\n",
    )
    .unwrap();
    tmp
}

fn fastc_in(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join(".home"))
        .env("XDG_CACHE_HOME", dir.join(".home/cache"))
        .output()
        .expect("spawn fastc")
}

fn headerless_main() -> String {
    "mod util;\nmod m {\n    pub fn one() -> i32 { return 1; }\n}\n\
     fn main() -> i32 { return (m::one() + (util::two() - 3)); }\n"
        .to_string()
}

#[test]
fn strict_modules_rejects_an_inline_mod_without_a_header() {
    let tmp = strict_project(Some(true), &headerless_main());
    for args in [
        &["build"][..],
        &["check", "src/main.fc"][..],
        &["compile", "src/main.fc", "-o", "out.c"][..],
    ] {
        let out = fastc_in(tmp.path(), args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "fastc {args:?} accepted it:\n{err}");
        assert!(
            err.contains("module 'm' is missing the mandatory `//!` header"),
            "fastc {args:?}:\n{err}"
        );
        // `mod util;` (a module file) and the prelude are not required
        // to have a header.
        assert!(!err.contains("module 'util'"), "{err}");
        assert!(!err.contains("module 'io'"), "{err}");
    }
}

#[test]
fn strict_modules_accepts_inline_mods_with_headers() {
    let main = format!(
        "mod util;\nmod m {{\n{HEADER}    pub fn one() -> i32 {{ return 1; }}\n}}\n\
         fn main() -> i32 {{ return (m::one() + (util::two() - 3)); }}\n"
    );
    let tmp = strict_project(Some(true), &main);
    let out = fastc_in(tmp.path(), &["build"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn strict_modules_off_or_absent_keeps_lenient_mode() {
    for strict in [Some(false), None] {
        let tmp = strict_project(strict, &headerless_main());
        let out = fastc_in(tmp.path(), &["build"]);
        assert!(
            out.status.success(),
            "{strict:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
