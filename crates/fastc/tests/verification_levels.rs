//! Verification levels V0-V3: `[verification]` in fastc.toml, `--level`
//! on compile / build / prove, and per-function `@verify(V3)`.
//!
//! Tests that need a real proof shell out to `z3` and skip when it is not
//! on PATH; tests about the no-z3 behaviour hide it by running fastc with
//! an empty PATH.

use std::path::Path;
use std::process::Command;

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// A per-test directory under the system temp dir, removed when it is
/// dropped, so test runs leave nothing behind (#140).
struct TestDir(tempfile::TempDir);

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        self.0.path()
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        self.0.path()
    }
}

fn unique_dir(label: &str) -> TestDir {
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_levels_{label}_"))
        .tempdir()
        .expect("tempdir");
    std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
    TestDir(dir)
}

fn project(label: &str, manifest_extra: &str, main: &str) -> TestDir {
    let dir = unique_dir(label);
    std::fs::write(
        dir.join("fastc.toml"),
        format!(
            "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n{}",
            manifest_extra
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.fc"), main).unwrap();
    dir
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Run fastc in `dir` with an isolated build cache. `no_z3` hides z3 by
/// emptying PATH (fastc itself is spawned by absolute path).
fn fastc(dir: &Path, args: &[&str], no_z3: bool) -> Out {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fastc"));
    cmd.args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env("NO_COLOR", "1");
    if no_z3 {
        cmd.env_remove("FASTC_Z3")
            .env("PATH", dir.join("empty-path"));
    }
    let out = cmd.output().expect("spawn fastc");
    Out {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// Return the C body of `name`'s definition (not its prototype).
fn fn_body<'a>(c: &'a str, name: &str) -> &'a str {
    let needle = format!(" {}(", name);
    let start = c
        .lines()
        .scan(0usize, |off, line| {
            let at = *off;
            *off += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, line)| line.contains(&needle) && line.trim_end().ends_with('{'))
        .map(|(at, _)| at)
        .unwrap_or_else(|| panic!("definition of {} not found", name));
    let end = c[start..].find("\n}").map(|j| start + j).unwrap_or(c.len());
    &c[start..end]
}

/// `transfer`'s postcondition fails when `amount > balance`; Z3 suggests
/// `@requires(amount <= balance)`.
const TRANSFER: &str = r#"
@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
fn transfer(balance: i64, amount: i64) -> i64 {
    return balance - amount;
}

fn main() -> i32 {
    return 0;
}
"#;

#[test]
fn v3_build_fails_with_suggestion_then_passes_once_it_is_applied() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = project("v3_fix", "\n[verification]\nrelease = \"V3\"\n", TRANSFER);

    // V2 (the default) builds: the failing clause just keeps its check.
    let dev = fastc(&dir, &["build"], false);
    assert_eq!(dev.code, 0, "{}", dev.stderr);

    // V3 (opted into via `release = "V3"`) must not reuse the V2 build cache,
    // and fails naming the obligation, its function, goal, status,
    // counterexample and the suggested fix.
    let rel = fastc(&dir, &["build", "--release"], false);
    assert_ne!(rel.code, 0, "V3 must fail:\n{}", rel.stderr);
    let id = fastc::discharge::obligation_id(
        "transfer",
        fastc::discharge::ObligationKind::Ensures,
        &ensures_expr("result >= 0"),
    );
    for needle in [
        "not proven at V3",
        id.as_str(),
        "`transfer`",
        "`result >= 0`",
        "disproved",
        "counterexample",
        "@requires(amount <= balance)",
    ] {
        assert!(
            rel.stderr.contains(needle),
            "missing {:?} in:\n{}",
            needle,
            rel.stderr
        );
    }

    // Apply the suggestion: the V3 build now passes and the proven
    // postcondition loses its runtime check.
    let fixed = TRANSFER.replace(
        "@ensures(result >= 0)",
        "@requires(amount <= balance)\n@ensures(result >= 0)",
    );
    std::fs::write(dir.join("src/main.fc"), fixed).unwrap();
    let rel = fastc(&dir, &["build", "--release"], false);
    assert_eq!(rel.code, 0, "{}", rel.stderr);
    assert!(rel.stderr.contains("verification V3"), "{}", rel.stderr);
    let c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
    let body = fn_body(&c, "transfer");
    // The @requires checks stay (preconditions guard entry); the proven
    // @ensures check after the result capture is gone.
    assert!(body.contains("if (!(amount <= balance))"), "{}", body);
    let tail = &body[body.find("__ensures_result").expect("result capture")..];
    // Contract checks call `fc_contract_fail` (overflow checks are a
    // separate `fc_trap`).
    assert!(!tail.contains("fc_contract_fail"), "{}", body);
}

/// Parse a clause the way the compiler would, for computing its ID.
fn ensures_expr(src: &str) -> fastc::ast::Expr {
    let file = fastc::parse(
        &format!("@ensures({})\nfn f() -> i32 {{ return 0; }}\n", src),
        "x.fc",
    )
    .unwrap();
    match &file.items[0] {
        fastc::Item::Fn(f) => f.ensures[0].clone(),
        _ => unreachable!(),
    }
}

#[test]
fn v3_build_on_an_unprovable_call_site_fails_and_passes_once_fixed() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // `d > 0` rather than `d != 0`: since 1.6 (RFC 0014) the division's
    // own check (`MIN / -1` too) must be proven at V3.
    let src = r#"
@requires(d > 0)
fn div(n: i32, d: i32) -> i32 {
    return n / d;
}

fn half(x: i32, y: i32) -> i32 {
    return div(x, y);
}

fn main() -> i32 {
    return 0;
}
"#;
    let dir = project("v3_callsite", "", src);
    let out = fastc(&dir, &["build", "--level", "V3"], false);
    assert_ne!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("call_site"), "{}", out.stderr);
    assert!(out.stderr.contains("half"), "{}", out.stderr);

    std::fs::write(
        dir.join("src/main.fc"),
        src.replace("fn half", "@requires(y > 0)\nfn half"),
    )
    .unwrap();
    let out = fastc(&dir, &["build", "--level", "V3"], false);
    assert_eq!(out.code, 0, "{}", out.stderr);
}

#[test]
fn v3_without_z3_is_a_clear_error() {
    let dir = project("v3_noz3", "", TRANSFER);
    let out = fastc(&dir, &["build", "--level", "V3"], true);
    assert_ne!(out.code, 0);
    assert!(
        out.stderr.contains("V3 needs the Z3 SMT solver") && out.stderr.contains("install z3"),
        "{}",
        out.stderr
    );
}

#[test]
fn v3_without_z3_fails_even_when_everything_is_proven_syntactically() {
    let dir = project(
        "v3_noz3_ok",
        "",
        "@requires(x >= 0)\n@ensures(true)\nfn f(x: u32) -> u32 { return x; }\nfn main() -> i32 { return 0; }\n",
    );
    for command in ["build", "prove", "verify"] {
        let out = fastc(&dir, &[command, "--level", "V3"], true);
        assert_ne!(out.code, 0);
        let diagnostic = format!("{}{}", out.stdout, out.stderr);
        assert!(
            diagnostic.contains("V3 needs the Z3 SMT solver") && diagnostic.contains("install z3"),
            "{command}: {diagnostic}"
        );
    }
    for command in ["prove", "verify"] {
        let out = fastc(&dir, &[command], true);
        let diagnostic = format!("{}{}", out.stdout, out.stderr);
        assert!(
            diagnostic.contains("z3 not found") && diagnostic.contains("FASTC_Z3"),
            "{command}: {diagnostic}"
        );
    }
}

#[test]
fn v2_without_z3_warns_once_and_builds() {
    let dir = project("v2_noz3", "", TRANSFER);
    let out = fastc(&dir, &["build"], true);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let warnings: Vec<&str> = out
        .stderr
        .lines()
        .filter(|l| l.starts_with("warning: z3 not found"))
        .collect();
    assert_eq!(warnings.len(), 1, "{}", out.stderr);
}

const MIXED: &str = r#"
@requires(x >= 0)
@requires(y > 3)
fn f(x: u32, y: i32) -> i32 {
    return y;
}

fn main() -> i32 {
    return f(cast(u32, 1), 4) - 4;
}
"#;

fn compile_c(level: &str) -> String {
    let dir = unique_dir(&format!("compile_{}", level));
    let src = dir.join("m.fc");
    std::fs::write(&src, MIXED).unwrap();
    let out = fastc(
        &dir,
        &["compile", src.to_str().unwrap(), "--level", level],
        true,
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    out.stdout
}

#[test]
fn v1_keeps_proven_checks_v2_drops_them_v0_emits_none() {
    let v0 = compile_c("V0");
    let v1 = compile_c("V1");
    let v2 = compile_c("V2");
    // `x >= 0` on a u32 is proven syntactically; `y > 3` is not.
    let checks = |c: &str| fn_body(c, "f").matches("fc_contract_fail(").count();
    assert_eq!(checks(&v1), 2);
    assert_eq!(checks(&v2), 1);
    assert_eq!(checks(&v0), 0);
}

#[test]
fn discharge_json_reports_level_and_whether_the_check_stays() {
    let dir = unique_dir("json");
    let src = dir.join("m.fc");
    std::fs::write(&src, MIXED).unwrap();
    let report = dir.join("d.json");
    let out = fastc(
        &dir,
        &[
            "compile",
            src.to_str().unwrap(),
            "--level",
            "V1",
            "--discharge-output",
            report.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    let first = &v["obligations"][0];
    assert_eq!(first["status"], "proven");
    assert_eq!(first["level"], "V1");
    assert_eq!(first["runtime_check"], true, "V1 never removes a check");
}

#[test]
fn verify_attribute_raises_only_its_function() {
    // `strict` is @verify(V3) and its postcondition is unprovable;
    // `lax` has the same problem but stays at the build's V2.
    let src = r#"
@verify(V3)
@ensures(result > 0)
fn strict(x: i32) -> i32 {
    return x;
}

@ensures(result > 0)
fn lax(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return 0;
}
"#;
    let dir = unique_dir("verify_attr");
    let path = dir.join("m.fc");
    std::fs::write(&path, src).unwrap();
    let out = fastc(&dir, &["compile", path.to_str().unwrap()], false);
    assert_ne!(out.code, 0, "@verify(V3) must be enforced");
    assert!(out.stderr.contains("`strict`"), "{}", out.stderr);
    assert!(!out.stderr.contains("`lax`"), "{}", out.stderr);

    // Raising never lowers: @verify(V1) in a V3 build is still V3.
    let lowered = src
        .replace("@verify(V3)", "@verify(V1)")
        .replace("fn lax", "@verify(V1)\nfn lax");
    std::fs::write(&path, lowered).unwrap();
    let out = fastc(
        &dir,
        &["compile", path.to_str().unwrap(), "--level", "V3"],
        false,
    );
    assert_ne!(out.code, 0);
    assert!(
        out.stderr.contains("`strict`") && out.stderr.contains("`lax`"),
        "{}",
        out.stderr
    );
}

#[test]
fn verify_attribute_parses_and_rejects_bad_levels() {
    let ok = fastc::parse("@verify(V3)\npub fn f() -> i32 { return 0; }\n", "a.fc").unwrap();
    match &ok.items[0] {
        fastc::Item::Fn(f) => assert_eq!(f.verify, Some(fastc::verify::VerifyLevel::V3)),
        _ => panic!("expected fn"),
    }
    let bad = fastc::parse("@verify(V7)\nfn f() -> i32 { return 0; }\n", "a.fc");
    assert!(format!("{:?}", bad.unwrap_err()).contains("'V0', 'V1', 'V2' or 'V3'"));
    let dup = fastc::parse(
        "@verify(V3)\n@verify(V2)\nfn f() -> i32 { return 0; }\n",
        "a.fc",
    );
    assert!(format!("{:?}", dup.unwrap_err()).contains("duplicate '@verify'"));
}

#[test]
fn manifest_levels_drive_build_and_level_flag_overrides() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = project("manifest", "\n[verification]\ndefault = \"V3\"\n", TRANSFER);
    let out = fastc(&dir, &["build"], false);
    assert_ne!(out.code, 0, "default = \"V3\" applies to a plain build");
    let out = fastc(&dir, &["build", "--level", "V2"], false);
    assert_eq!(out.code, 0, "{}", out.stderr);

    // Since 2.0 (#50) `--release` defaults to V3: the build fails, lists
    // the unproven obligation, and ends with how many remain and the way
    // forward.
    let dir = project("manifest_rel_default", "", TRANSFER);
    let out = fastc(&dir, &["build", "--release"], false);
    assert_ne!(out.code, 0, "--release defaults to V3: {}", out.stderr);
    assert!(out.stderr.contains("verification V3"), "{}", out.stderr);
    assert!(out.stderr.contains("not proven at V3"), "{}", out.stderr);
    assert!(
        out.stderr
            .replace('│', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .contains("this release build needs V3: 1 check remains unproven"),
        "{}",
        out.stderr
    );
    // miette wraps the help text: compare with the whitespace collapsed.
    let flat = out
        .stderr
        .replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for hint in [
        "fastc fix --v3",
        "[verification] release = \"V2\"",
        "allow_runtime_checks = true",
        "--level V2",
    ] {
        assert!(flat.contains(hint), "missing {hint}: {}", out.stderr);
    }
    // `--level` overrides it for one build, without the migration note.
    let out = fastc(&dir, &["build", "--release", "--level", "V2"], false);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("verification V2"), "{}", out.stderr);
    // The explicit project opt-out.
    let dir = project(
        "manifest_rel_v2",
        "\n[verification]\nrelease = \"V2\"\n",
        TRANSFER,
    );
    let out = fastc(&dir, &["build", "--release"], false);
    assert_eq!(out.code, 0, "release = \"V2\" opts out: {}", out.stderr);
    assert!(out.stderr.contains("verification V2"), "{}", out.stderr);
    // A V3 failure the level flag asked for has no release note.
    let out = fastc(&dir, &["build", "--release", "--level", "V3"], false);
    assert_ne!(out.code, 0, "{}", out.stderr);
    assert!(
        !out.stderr.contains("this release build needs V3"),
        "{}",
        out.stderr
    );

    let dir = project(
        "manifest_rel",
        "\n[verification]\nrelease = \"V3\"\n",
        TRANSFER,
    );
    let out = fastc(&dir, &["build", "--release"], false);
    assert_ne!(out.code, 0, "release = \"V3\" applies to --release");
    let out = fastc(&dir, &["build"], false);
    assert_eq!(
        out.code, 0,
        "plain build stays at default V2: {}",
        out.stderr
    );
}

#[test]
fn manifest_rejects_an_invalid_level() {
    let dir = project(
        "bad_level",
        "\n[verification]\ndefault = \"V9\"\n",
        TRANSFER,
    );
    let out = fastc(&dir, &["build"], true);
    assert_ne!(out.code, 0);
    assert!(
        out.stderr.contains("invalid verification level \"V9\""),
        "{}",
        out.stderr
    );
}

#[test]
fn prove_level_v3_requires_the_solver_in_text_and_json() {
    // Without z3, `result > 0` can be neither proven nor disproved.
    let src =
        "@ensures(result > 0)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n";
    let dir = unique_dir("prove_v3");
    let path = dir.join("m.fc");
    std::fs::write(&path, src).unwrap();

    // Without z3, V2 can keep the check at runtime. V3 requires the solver.
    let v2 = fastc(&dir, &["prove", path.to_str().unwrap()], true);
    assert_eq!(v2.code, 0, "{}{}", v2.stdout, v2.stderr);
    let v3 = fastc(
        &dir,
        &["prove", path.to_str().unwrap(), "--level", "V3"],
        true,
    );
    assert_eq!(v3.code, 1, "{}{}", v3.stdout, v3.stderr);
    assert!(
        v3.stderr.contains("V3 needs the Z3 SMT solver"),
        "{}",
        v3.stderr
    );
    assert!(v3.stderr.contains("install z3"), "{}", v3.stderr);

    let json = fastc(
        &dir,
        &[
            "prove",
            path.to_str().unwrap(),
            "--level",
            "V3",
            "--output-format",
            "json",
        ],
        true,
    );
    assert_eq!(json.code, 1);
    let v: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(v["status"], "error");
    assert_eq!(v["diagnostics"][0]["rule_id"], "E_VERIFY");
    assert!(
        v["diagnostics"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("FASTC_Z3")
    );

    // A fully proven file passes V3 with the solver installed.
    if !z3_available() {
        return;
    }
    std::fs::write(
        &path,
        "@ensures(true)\nfn f(x: i32) -> i32 { return x; }\nfn main() -> i32 { return 0; }\n",
    )
    .unwrap();
    let ok = fastc(
        &dir,
        &["prove", path.to_str().unwrap(), "--level", "V3"],
        false,
    );
    assert_eq!(ok.code, 0, "{}{}", ok.stdout, ok.stderr);
}

#[test]
fn kept_checks_preserve_v3_and_separate_cached_c() {
    if !z3_available() {
        return;
    }
    let fixed = TRANSFER.replace("@ensures", "@requires(amount <= balance)\n@ensures");
    let dir = project("keep", "[verification]\nrelease = \"V3\"\n", &fixed);
    let build = |extra: &[&str]| {
        let mut args = vec!["build", "--release"];
        args.extend_from_slice(extra);
        let out = fastc(&dir, &args, false);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
        fn_body(&c, "transfer").to_owned()
    };
    let normal = build(&[]);
    assert!(
        !normal.contains("@ensures") && !normal.contains("fc_trap"),
        "{normal}"
    );
    let kept = build(&["--keep-checks", "--cc"]);
    assert!(
        kept.contains("@ensures") && kept.contains("fc_trap"),
        "{kept}"
    );
    assert_eq!(build(&[]), normal);
    let manifest = dir.join("fastc.toml");
    let mut config = std::fs::read_to_string(&manifest).unwrap();
    config.push_str("\n[build]\nkept_checks = true\n");
    std::fs::write(manifest, config).unwrap();
    assert_eq!(build(&[]), kept);
    std::fs::write(dir.join("src/main.fc"), TRANSFER).unwrap();
    assert_ne!(fastc(&dir, &["build", "--release"], false).code, 0);
}

#[cfg(unix)]
#[test]
fn release_flags_follow_compiler_and_target() {
    use std::os::unix::fs::PermissionsExt;
    let dir = project("flags", "", "fn main() -> i32 { return 0; }");
    let compile = |name: &str, target: &str, release: bool| {
        let path = dir.join(name);
        std::fs::write(
            &path,
            r#"#!/bin/sh
echo "$@" > flags
case "$0 $*" in *oldcc*"-fcf-protection"*) exit 1;; esac
exit 0
"#,
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut args = vec![
            "build",
            "--target",
            target,
            "--cc-override",
            path.to_str().unwrap(),
        ];
        if release {
            // Without a solver: a V3 release build (the default since
            // 2.0, #50) can't be proven, so this one is built at V2.
            args.extend(["--release", "--level", "V2"]);
        }
        let out = fastc(&dir, &args, true);
        assert_eq!(out.code, 0, "{}", out.stderr);
        std::fs::read_to_string(dir.join("flags")).unwrap()
    };
    let linux = "x86_64-linux-gnu";
    for cc in ["gcc", "clang"] {
        let flags = compile(cc, linux, true);
        for flag in [
            "-O2",
            "-fstack-protector-strong",
            "-U_FORTIFY_SOURCE",
            "-D_FORTIFY_SOURCE=3",
            "-fPIE",
            "-pie",
            "-Wl,-z,relro,-z,now",
            "-fstack-clash-protection",
            "-fcf-protection",
        ] {
            assert!(flags.split_whitespace().any(|f| f == flag), "{flags}");
        }
    }
    let mac = compile("clang", "aarch64-macos", true);
    assert!(
        mac.contains("-fPIE") && !mac.contains("relro") && !mac.contains("-fcf-protection"),
        "{mac}"
    );
    for cc in ["cl.exe", "clang-cl"] {
        let flags = compile(cc, "x86_64-windows-gnu", true);
        assert!(
            flags.contains("/GS /guard:cf /link /DYNAMICBASE /HIGHENTROPYVA /CETCOMPAT"),
            "{flags}"
        );
    }
    let fallback = compile("oldcc", linux, true);
    assert!(
        fallback.contains("relro") && !fallback.contains("-fcf-protection"),
        "{fallback}"
    );
    assert!(!compile("tcc", linux, true).contains("-fstack"));
    assert!(!compile("gcc", linux, false).contains("-fstack"));
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n[build]\nhardening = false\n",
    )
    .unwrap();
    let flags = compile("gcc", linux, true);
    assert!(
        flags.contains("-O2") && !flags.contains("-fstack") && !flags.contains("relro"),
        "{flags}"
    );
}

/// `--keep-checks` keeps the checks of the prelude functions proven when
/// fastC is built (RFC 0021) too: without it, `utf8::decode_at` has no
/// check but its `@requires`; with it, its bounds checks are back.
#[test]
fn kept_checks_include_the_prelude_proven_by_build() {
    let main = "fn main() -> i32 {\n    let s: slice(u8) = bytes(\"hello\");\n    \
                return cast(i32, utf8::decode_at(s, 1));\n}\n";
    let dir = project("keep-prelude", "", main);
    let build = |extra: &[&str]| {
        let mut args = vec!["build"];
        args.extend_from_slice(extra);
        let out = fastc(&dir, &args, false);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let c = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
        fn_body(&c, "utf8__decode_at").matches("fc_trap").count()
    };
    let normal = build(&[]);
    let kept = build(&["--keep-checks"]);
    assert!(
        kept > normal,
        "--keep-checks: {kept} traps, without: {normal}"
    );
}

/// #50: with V3 the release default, `allow_runtime_checks = true` keeps a
/// release build passing with its unproven safety checks (listed), and a
/// fully proven program needs nothing.
#[test]
fn release_default_v3_with_runtime_checks_allowed_and_proven_programs() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    const OVERFLOW: &str = "fn add(a: i32, b: i32) -> i32 {\n    return a + b;\n}\n\nfn main() -> i32 {\n    return add(1, 2) - 3;\n}\n";
    let dir = project("rel_default_overflow", "", OVERFLOW);
    let out = fastc(&dir, &["build", "--release"], false);
    assert_ne!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stderr.contains("this release build needs V3"),
        "{}",
        out.stderr
    );
    let dir = project(
        "rel_allow_checks",
        "\n[verification]\nallow_runtime_checks = true\n",
        OVERFLOW,
    );
    let out = fastc(&dir, &["build", "--release"], false);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("verification V3"), "{}", out.stderr);
    let dir = project(
        "rel_proven",
        "",
        "fn main() -> i32 {\n    let x: i32 = 2;\n    return x - 2;\n}\n",
    );
    let out = fastc(&dir, &["build", "--release"], false);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("verification V3"), "{}", out.stderr);
}

/// #50: without a solver a release build (V3 by default since 2.0) fails
/// and says how to get one or opt out.
#[test]
fn release_build_without_a_solver_says_how_to_opt_out() {
    let dir = project("rel_no_z3", "", "fn main() -> i32 { return 0; }");
    let out = fastc(&dir, &["build", "--release"], true);
    assert_ne!(out.code, 0, "{}", out.stderr);
    let flat = out
        .stderr
        .replace('│', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(flat.contains("V3 needs an SMT solver"), "{}", out.stderr);
    assert!(flat.contains("release = \"V2\""), "{}", out.stderr);
    let out = fastc(&dir, &["build", "--release", "--level", "V2"], true);
    assert_eq!(out.code, 0, "{}", out.stderr);
}
