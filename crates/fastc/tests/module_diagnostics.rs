//! Diagnostics and `#line` directives name the file a span belongs to
//! (#42), and the generated C carries only the prelude functions the
//! program reaches, attributed to `<prelude>` (#43).

use std::path::Path;
use std::process::Command;

#[test]
fn distinct_functions_cannot_share_a_flattened_path() {
    for (first, second, left, right) in [
        ("fn a__f() {}", "mod a { pub fn f() {} }", "a__f", "a::f"),
        (
            "mod a { mod b { fn f() {} } }",
            "mod a__b { fn f() {} }",
            "a::b::f",
            "a__b::f",
        ),
        (
            "mod a_ { fn f() {} }",
            "mod a { fn _f() {} }",
            "a_::f",
            "a::_f",
        ),
    ] {
        for source in [format!("{first}\n{second}"), format!("{second}\n{first}")] {
            let error = fastc::compile(&source, "main.fc").unwrap_err().to_string();
            assert!(
                error.contains("share the generated name")
                    && error.contains(left)
                    && error.contains(right),
                "{error}"
            );
        }
    }
    fastc::compile(
        "fn a__g() {} mod a { pub fn f() {} } fn main() -> i32 { a__g(); a::f(); return 0; }",
        "main.fc",
    )
    .unwrap();
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("fastc_moddiag_")
        .tempdir()
        .unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("fastc.toml"),
        "[package]\nname = \"bank\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    for (name, body) in files {
        std::fs::write(dir.path().join(name), body).unwrap();
    }
    dir
}

fn fastc(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const MAIN: &str = "mod account;\n\
                    \n\
                    fn main() -> i32 {\n\
                    \x20   let b: i64 = account::deposit(cast(i64, 100), cast(i64, 50));\n\
                    \x20   return 0;\n\
                    }\n";

const BAD_ACCOUNT: &str = "pub fn deposit(balance: i64, amount: i64) -> i64 {\n\
                           \x20   return ((balance + amount) + true);\n\
                           }\n";

#[test]
fn type_error_in_a_module_file_names_that_file() {
    let dir = project(&[("src/main.fc", MAIN), ("src/account.fc", BAD_ACCOUNT)]);
    let (code, _, stderr) = fastc(dir.path(), &["check", "src/main.fc"]);
    let stderr = stderr.replace('\\', "/");
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("[src/account.fc:2:13]"), "{stderr}");
    assert!(
        stderr.contains("return ((balance + amount) + true);"),
        "the snippet must come from account.fc:\n{stderr}"
    );
    assert!(!stderr.contains("src/main.fc:"), "{stderr}");
}

#[test]
fn type_error_in_a_module_file_json() {
    let dir = project(&[("src/main.fc", MAIN), ("src/account.fc", BAD_ACCOUNT)]);
    let (code, stdout, _) = fastc(
        dir.path(),
        &["check", "src/main.fc", "--output-format", "json"],
    );
    assert_eq!(code, 1);
    // Windows spells the loaded module's path with `\\`.
    insta::assert_snapshot!(stdout.replace("\\\\", "/"));
}

#[test]
fn resolve_and_p10_errors_in_a_module_file_name_that_file() {
    let account = "pub fn deposit(balance: i64, amount: i64) -> i64 {\n\
                   \x20   return (balance + missing);\n\
                   }\n";
    let dir = project(&[("src/main.fc", MAIN), ("src/account.fc", account)]);
    let (_, _, stderr) = fastc(dir.path(), &["build"]);
    assert!(stderr.contains("account.fc:2:23]"), "{stderr}");
    assert!(stderr.contains("undefined name 'missing'"), "{stderr}");
}

#[test]
fn line_directives_name_the_module_file_and_the_prelude() {
    let account = "pub fn deposit(balance: i64, amount: i64) -> i64 {\n\
                   \x20   return (balance + amount);\n\
                   }\n";
    let dir = project(&[("src/main.fc", MAIN), ("src/account.fc", account)]);
    let (code, _, stderr) = fastc(dir.path(), &["build"]);
    assert_eq!(code, 0, "{stderr}");
    let c = std::fs::read_to_string(dir.path().join("build/main.c")).unwrap();
    let deposit = c
        .find("FC_INTERNAL int64_t account__deposit(int64_t balance, int64_t amount) {")
        .expect("deposit definition");
    let before = &c[..deposit];
    let directive = before.lines().last().unwrap();
    assert!(
        directive.starts_with("#line 1 \"") && directive.ends_with("account.fc\""),
        "{directive}"
    );
    for line in c.lines().filter(|l| l.starts_with("#line ")) {
        assert!(
            line.ends_with("main.fc\"")
                || line.ends_with("account.fc\"")
                || line.ends_with("\"<prelude>\""),
            "unexpected #line: {line}"
        );
    }
}

#[test]
fn hello_world_emits_only_reached_prelude_functions() {
    let dir = project(&[(
        "src/main.fc",
        "use io::println;\nfn main() -> i32 {\n    println(cstr(\"hi\"));\n    return 0;\n}\n",
    )]);
    let (code, _, stderr) = fastc(dir.path(), &["build"]);
    assert_eq!(code, 0, "{stderr}");
    let c = std::fs::read_to_string(dir.path().join("build/main.c")).unwrap();
    assert!(c.contains("io__println("), "the reached function stays");
    for unreached in ["regex__compile(", "json__", "fs__read_to_str(", "base64__"] {
        assert!(!c.contains(unreached), "{unreached} should be pruned");
    }
    assert!(
        c.lines().count() < 1000,
        "hello world emitted {} lines of C",
        c.lines().count()
    );
}

#[cfg(unix)]
#[test]
fn reached_prelude_is_clean_under_wextra() {
    // `_c` capability parameters are marked `(void)_c;`, and every
    // remaining prelude warning would name `<prelude>`, never main.fc.
    let src = "fn main() -> i32 {\n\
               \x20   let bundle: Caps = caps::init();\n\
               \x20   let found: i32 = fs::exists(addr(bundle.fs_read), cstr(\"/nonexistent\"));\n\
               \x20   if (found == 1) { return 1; }\n\
               \x20   io::println(cstr(\"none\"));\n\
               \x20   return 0;\n\
               }\n";
    let dir = project(&[("src/main.fc", src)]);
    let (code, _, stderr) = fastc(dir.path(), &["build"]);
    assert_eq!(code, 0, "{stderr}");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime");
    let out = Command::new(&cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-c", "-o"])
        .arg(dir.path().join("main.o"))
        .arg("-I")
        .arg(&runtime)
        .arg(dir.path().join("build/main.c"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{cc}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// #249: the Power of 10 rules apply to functions in module files (and
/// inline `mod` bodies), not only to the entry file's top level, in
/// `fastc build` as in `fastc check`.
#[test]
fn power_of_ten_rules_cover_module_files() {
    let body: String = (0..70).map(|_| "    x = x + 1;\n").collect();
    let long =
        format!("pub fn long_fn() -> i32 {{\n    let x: i32 = 0;\n{body}    return x;\n}}\n");
    let main = "mod util;\n\nfn main() -> i32 {\n    return util::long_fn();\n}\n";
    let dir = project(&[("src/main.fc", main), ("src/util.fc", &long)]);
    for args in [&["build"][..], &["check", "src/main.fc"][..]] {
        let (code, _, stderr) = fastc(dir.path(), args);
        let stderr = stderr.replace('\\', "/");
        assert_ne!(code, 0, "{args:?}: {stderr}");
        assert!(
            stderr.contains("P10-004") && stderr.contains("util::long_fn"),
            "{args:?}: {stderr}"
        );
        assert!(stderr.contains("src/util.fc"), "{args:?}: {stderr}");
    }

    // The same function in an inline module.
    let inline = format!(
        "mod util {{\n{}}}\n\nfn main() -> i32 {{\n    return util::long_fn();\n}}\n",
        long
    );
    let dir = project(&[("src/main.fc", &inline)]);
    let (code, _, stderr) = fastc(dir.path(), &["build"]);
    assert_ne!(code, 0, "{stderr}");
    assert!(stderr.contains("util::long_fn"), "{stderr}");
}
