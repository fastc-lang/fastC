//! Inspecting `res(T, E)` and `opt(T)` (#137, RFC 0001): `if let
//! some(x)` / `ok(v)` / `err(e)` with an optional `else err(e)` /
//! `else ok(v)` binding, `is_some` / `is_none` / `is_ok` / `is_err`,
//! `unwrap_or`, and `ok(x)` / `err(e)` typed from the expected type.
//!
//! Parsing, typechecking (with the diagnostics' wording), the formatter,
//! programs built with `cc` and `clang` and run, the `fs` / `proc` `_res`
//! variants, and verification through VIR (the variant is modelled, the
//! payload is not).

use std::path::PathBuf;
use std::process::Command;

use fastc::discharge::{ContractObligation, DischargeConfig, ObligationKind, Status, Tier};
use fastc::{P10Config, compile, compile_with_p10_and_discharge};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The compiler's error text for `src`, which must be rejected.
fn error_of(src: &str) -> String {
    match compile(src, "res.fc") {
        Ok(_) => panic!("expected an error for:\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

fn accepts(src: &str) {
    if let Err(e) = compile(src, "res.fc") {
        panic!("rejected:\n{}\n{:?}", src, e);
    }
}

const E: &str = "enum E { Bad, Worse, }\n";

// --- parsing -------------------------------------------------------------

#[test]
fn every_form_parses_to_the_right_ast() {
    let src = r#"
fn f(o: opt(i32), r: res(i32, E)) -> i32 {
    if let some(x) = o { return x; }
    if let ok(v) = r { return v; } else err(e) { return 0; }
    if let err(e) = r { return 1; } else ok(v) { return v; }
    if let y = unwrap_checked(o) { return y; }
    if (is_some(o) && is_err(r)) { return unwrap_or(o, 3); }
    return 0;
}
"#;
    let ast = fastc::parse(src, "p.fc").expect("parses");
    let dump = format!("{:?}", ast);
    for needle in [
        "pattern: Some",
        "pattern: Ok",
        "pattern: Err",
        "pattern: UnwrapChecked",
        "else_name: Some(\"e\")",
        "else_name: Some(\"v\")",
        "Is { tag: Some",
        "Is { tag: Err",
        "UnwrapOr {",
    ] {
        assert!(dump.contains(needle), "missing `{}` in {}", needle, dump);
    }
}

#[test]
fn the_else_binding_must_be_the_other_variant() {
    let e = format!(
        "{:?}",
        fastc::parse(
            "fn f(o: opt(i32)) -> i32 { if let some(v) = o { return v; } else err(e) { return 0; } }",
            "p.fc"
        )
        .unwrap_err()
    );
    assert!(
        e.contains("only `if let ok(v) = r` and `if let err(e) = r` can bind a name"),
        "{}",
        e
    );
    let e = format!(
        "{:?}",
        fastc::parse(
            "fn f(r: res(i32, E)) -> i32 { if let ok(v) = r { return v; } else ok(w) { return 0; } }",
            "p.fc"
        )
        .unwrap_err()
    );
    assert!(e.contains("can only bind `err(name)`"), "{}", e);
}

#[test]
fn a_scrutinee_name_is_not_a_struct_literal() {
    // `o {` is the name and the then block; a struct literal inside call
    // arguments still parses.
    accepts(
        r#"
struct P { x: i32, }
fn wrap(p: P) -> opt(P) { return some(p); }
fn main() -> i32 {
    let o: opt(i32) = some(1);
    if let some(v) = o { return v; }
    if let some(q) = wrap(P { x: 2 }) { return q.x; }
    return 0;
}
"#,
    );
}

// --- typechecking ----------------------------------------------------------

#[test]
fn ok_and_err_take_the_other_side_from_context() {
    accepts(&format!(
        "{E}{}",
        r#"
fn f(x: i32) -> res(i32, E) {
    if (x < 0) { return err(E_Bad); }
    return ok(x);
}
fn take(r: res(i32, E)) -> i32 { return unwrap_or(r, 0); }
fn main() -> i32 {
    let a: res(i32, E) = ok(1);
    let b: res(i32, E) = err(E_Worse);
    a = err(E_Bad);
    let n: opt(res(i32, E)) = some(ok(2));
    let m: opt(res(i32, E)) = some((err(E_Bad)));
    return take(err(E_Bad)) + take(ok(3));
}
"#
    ));
}

#[test]
fn wrong_payload_types_are_still_errors() {
    let e = error_of(&format!("{E}fn f() -> res(i32, E) {{ return ok(true); }}"));
    assert!(
        e.contains("type mismatch: expected `res(i32, E)`, got `res(bool, E)`"),
        "{}",
        e
    );
    let e = error_of(&format!(
        "{E}enum F {{ X, }} fn f() -> res(i32, E) {{ return err(F_X); }}"
    ));
    assert!(e.contains("got `res(i32, F)`"), "{}", e);
}

#[test]
fn predicates_check_the_kind_of_value() {
    let e = error_of("fn f(o: opt(i32)) -> bool { return is_ok(o); }");
    assert!(
        e.contains("`is_ok` needs a `res` value, got `opt(i32)`")
            && e.contains("an `opt` is tested with `is_some(o)` / `is_none(o)`"),
        "{}",
        e
    );
    let e = error_of(&format!(
        "{E}fn f(r: res(i32, E)) -> bool {{ return is_none(r); }}"
    ));
    assert!(
        e.contains("`is_none` needs an `opt` value, got `res(i32, E)`")
            && e.contains("a `res` is tested with `is_ok(r)` / `is_err(r)`"),
        "{}",
        e
    );
    let e = error_of("fn f(x: i32) -> bool { return is_err(x); }");
    assert!(
        e.contains("`is_err` needs a `res` value, got `i32`"),
        "{}",
        e
    );
}

#[test]
fn if_let_patterns_check_the_kind_of_value_without_follow_on_errors() {
    let e = error_of("fn f(o: opt(i32)) -> i32 { if let ok(v) = o { return v; } return 0; }");
    assert!(
        e.contains("`if let ok(..)` needs a `res` value, got `opt(i32)`")
            && e.contains("an `opt` is matched with `if let some(v) = o`"),
        "{}",
        e
    );
    // `v` is still bound (to the payload), so `return v` is fine.
    assert!(!e.contains("type mismatch"), "{}", e);

    let e = error_of(&format!(
        "{E}fn f(r: res(i32, E)) -> i32 {{ if let some(v) = r {{ return v; }} return 0; }}"
    ));
    assert!(
        e.contains("`if let some(..)` needs an `opt` value, got `res(i32, E)`"),
        "{}",
        e
    );
    let e = error_of("fn f(x: i32) -> i32 { if let err(e) = x { return 1; } return 0; }");
    assert!(
        e.contains("`if let err(..)` needs a `res` value, got `i32`"),
        "{}",
        e
    );
}

#[test]
fn a_side_without_a_type_cannot_be_bound() {
    // `ok(3)` alone is a `res(i32, void)`: its error has no type.
    let e = error_of("fn main() -> i32 { if let err(e) = ok(3) { return 1; } return 0; }");
    assert!(
        e.contains("the value this `if let` binds has no known type"),
        "{}",
        e
    );
    // Binding the known side is fine, and so is testing the variant.
    accepts(
        "fn main() -> i32 { if let ok(v) = ok(3) { return v; } if (is_ok(ok(1))) { return 1; } return 0; }",
    );
}

#[test]
fn bindings_have_the_right_types_and_scopes() {
    // `e` is the error in the else branch of `if let ok`.
    let e = error_of(&format!(
        "{E}fn f(r: res(i32, E)) -> i32 {{ if let ok(v) = r {{ return v; }} else err(e) {{ return e; }} }}"
    ));
    assert!(
        e.contains("type mismatch: expected `i32`, got `E`"),
        "{}",
        e
    );
    // `if let err(e)` binds the error; `else ok(v)` the value.
    accepts(&format!(
        "{E}{}",
        r#"
fn f(r: res(i32, E)) -> i32 {
    if let err(e) = r {
        if (e == E_Bad) { return 1; }
        return 2;
    } else ok(v) {
        return v;
    }
}
fn main() -> i32 { return f(ok(5)); }
"#
    ));
    // The binding is not in scope in the other branch.
    let e = error_of(
        "fn f(o: opt(i32)) -> i32 { if let some(v) = o { return v; } else { return v; } }",
    );
    assert!(e.contains("undefined name 'v'"), "{}", e);
}

#[test]
fn unwrap_or_checks_its_default() {
    let e = error_of("fn f(o: opt(i64)) -> i64 { return unwrap_or(o, true); }");
    assert!(
        e.contains("type mismatch: expected `i64`, got `bool`"),
        "{}",
        e
    );
    let e = error_of("fn f(x: i32) -> i32 { return unwrap_or(x, 0); }");
    assert!(
        e.contains("`unwrap_or` needs an `opt` or `res` value, got `i32`"),
        "{}",
        e
    );
    // The default takes its constructor's type from the payload.
    accepts(&format!(
        "{E}fn f(o: opt(res(i32, E))) -> res(i32, E) {{ return unwrap_or(o, err(E_Bad)); }}"
    ));
}

#[test]
fn predicates_are_allowed_in_contracts() {
    accepts(&format!(
        "{E}{}",
        r#"
@requires(is_some(o) && is_ok(r))
@ensures(is_ok(result) || is_none(o))
fn f(o: opt(i32), r: res(i32, E)) -> res(i32, E) { return r; }
"#
    ));
    // A clause calls only a pure, terminating function (RFC 0023).
    let e = error_of(
        "fn g() -> opt(i32) { return none(i32); } @ensures(is_some(g())) fn f() -> i32 { return 0; }",
    );
    assert!(
        e.contains("which a specification can't call: it is not `@purity(pure)`")
            && e.contains("`is_some(x)`"),
        "{}",
        e
    );
}

// --- the formatter ---------------------------------------------------------

const FORMATTED: &str = r#"enum E {
    Bad,
}

@requires(is_some(o))
@ensures(is_ok(result) || is_err(result))
fn f(o: opt(i32), r: res(i32, E)) -> res(i32, E) {
    if let some(x) = o {
        return ok(x);
    }
    if let ok(v) = r {
        return ok(unwrap_or(o, v));
    } else err(e) {
        return err(e);
    }
}

fn g(r: res(i32, E)) -> i32 {
    if let err(e) = r {
        return 0;
    } else ok(v) {
        return v;
    }
}

fn h(o: opt(i32)) -> bool {
    if let y = unwrap_checked(o) {
        return true;
    }
    return is_none(o);
}
"#;

#[test]
fn the_formatter_prints_each_form_as_written() {
    let out = fastc::format(FORMATTED, "f.fc").expect("formats");
    assert_eq!(out, FORMATTED);
    // From a compressed layout, too.
    let squashed = FORMATTED.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(
        fastc::format(&squashed, "f.fc").expect("formats"),
        FORMATTED
    );
}

// --- building and running ----------------------------------------------------

/// Build `src` with `cc` and (when installed) `clang` at `-std=c11 -Wall
/// -Werror`, run each binary in its own directory and return (compiler,
/// stdout, exit code) per build, plus its stderr.
fn build_and_run(label: &str, src: &str) -> Vec<(&'static str, String, i32)> {
    build_and_run_full(label, src)
        .into_iter()
        .map(|(cc, out, _err, code)| (cc, out, code))
        .collect()
}

fn build_and_run_full(label: &str, src: &str) -> Vec<(&'static str, String, String, i32)> {
    let tmp = tempfile::Builder::new()
        .prefix(&format!("fastc_res_{label}_"))
        .tempdir()
        .unwrap();
    let fc = tmp.path().join("main.fc");
    let c = tmp.path().join("main.c");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "fastc compile failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut compilers = vec!["cc"];
    if have("clang") {
        compilers.push("clang");
    }
    compilers
        .into_iter()
        .map(|cc| {
            let bin = tmp.path().join(format!("main_{cc}"));
            let built = Command::new(cc)
                .args(["-std=c11", "-Wall", "-Werror", "-I"])
                .arg(workspace_root().join("runtime"))
                .arg(&c)
                .arg("-o")
                .arg(&bin)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{cc} failed for {label}:\n{}",
                String::from_utf8_lossy(&built.stderr)
            );
            let cwd = tmp.path().join(format!("work_{cc}"));
            std::fs::create_dir(&cwd).unwrap();
            let run = Command::new(&bin).current_dir(&cwd).output().unwrap();
            (
                cc,
                String::from_utf8_lossy(&run.stdout).into_owned(),
                String::from_utf8_lossy(&run.stderr).into_owned(),
                run.status.code().unwrap_or(-1),
            )
        })
        .collect()
}

fn have_cc() -> bool {
    have("cc")
}

#[cfg(unix)]
#[test]
fn programs_using_every_form_run_correctly() {
    if !have_cc() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let src = r#"
enum E { Bad, Worse, }

fn half(x: i32) -> res(i32, E) {
    if (x < 0) { return err(E_Bad); }
    if ((x % 2) != 0) { return err(E_Worse); }
    return ok(x / 2);
}

fn first_positive(a: i32, b: i32) -> opt(i32) {
    if (a > 0) { return some(a); }
    if (b > 0) { return some(b); }
    return none(i32);
}

fn show(n: i32) -> void {
    io::print_int(n);
    io::put_char(10);
}

fn main() -> i32 {
    if let ok(v) = half(10) { show(v); } else err(e) { return 1; }
    if let ok(v2) = half(7) { return 2; } else err(e2) {
        if (e2 == E_Worse) { show(-7); } else { return 3; }
    }
    if let err(e3) = half(-4) {
        if (e3 != E_Bad) { return 4; }
        show(-4);
    } else ok(v3) {
        return 5;
    }
    if let some(p) = first_positive(-1, 9) { show(p); } else { return 6; }
    if let some(q) = first_positive(-1, -2) { return 7; }
    let r: res(i32, E) = half(8);
    if (is_ok(r) && !is_err(r)) { show(unwrap_or(r, -1)); }
    show(unwrap_or(half(3), 99));
    show(unwrap_or(first_positive(0, 0), 42));
    if (is_none(first_positive(0, 0)) && is_some(first_positive(5, 0))) { show(1); }
    if let w = unwrap_checked(r) { show(w); }
    let nested: opt(res(i32, E)) = some(err(E_Bad));
    if let some(inner) = nested {
        if (is_err(inner)) { show(2); }
    }
    return 0;
}
"#;
    for (cc, stdout, code) in build_and_run("every_form", src) {
        assert_eq!(code, 0, "{cc}: exit {code}, stdout:\n{stdout}");
        assert_eq!(stdout, "5\n-7\n-4\n9\n4\n99\n42\n1\n4\n2\n", "{cc}");
    }
}

#[cfg(unix)]
#[test]
fn unwrap_or_evaluates_both_operands_once_left_to_right() {
    if !have_cc() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let src = r#"
fn note(n: i32) -> i32 {
    io::print_int(n);
    io::put_char(10);
    return n;
}

fn maybe(n: i32) -> opt(i32) {
    discard(note(n));
    if (n > 0) { return some(n); }
    return none(i32);
}

fn main() -> i32 {
    let a: i32 = unwrap_or(maybe(1), note(2));
    let b: i32 = unwrap_or(maybe(0), note(3));
    if ((a != 1) || (b != 3)) { return 1; }
    return 0;
}
"#;
    for (cc, stdout, code) in build_and_run("eval_order", src) {
        assert_eq!(code, 0, "{cc}");
        assert_eq!(stdout, "1\n2\n0\n3\n", "{cc}");
    }
}

#[cfg(unix)]
#[test]
fn a_failed_is_ok_ensures_stops_the_program() {
    if !have_cc() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let src = r#"
enum E { Bad, }
@ensures(is_ok(result))
fn always(x: i32) -> res(i32, E) {
    if (x > 5) { return err(E_Bad); }
    return ok(x);
}
fn main() -> i32 {
    discard(always(1));
    io::eprintln(cstr("first call ok"));
    discard(always(9));
    io::eprintln(cstr("unreachable"));
    return 0;
}
"#;
    for (cc, _stdout, stderr, code) in build_and_run_full("ensures_check", src) {
        assert_ne!(code, 0, "{cc}");
        assert!(stderr.starts_with("first call ok\n"), "{cc}: {stderr}");
        assert!(
            stderr.contains("contract violated") && stderr.contains("@ensures(is_ok(result))"),
            "{cc}: {stderr}"
        );
        assert!(!stderr.contains("unreachable"), "{cc}: {stderr}");
    }
}

#[cfg(unix)]
#[test]
fn fs_and_proc_res_variants_carry_the_error() {
    if !have_cc() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let src = r#"
fn main() -> i32 {
    let caps: Caps = caps::init();
    let p: Str = str::from_cstr(cstr("hello.txt"));
    let body: Str = str::from_cstr(cstr("hi"));
    if (!fs::write_str(addr(caps.fs_write), addr(p), addr(body))) { return 1; }
    if let ok(text) = fs::read_to_str_res(addr(caps.fs_read), addr(p)) {
        io::print_str(addr(text));
        io::put_char(10);
        str::dispose(addrm(text));
    } else err(e) {
        return 2;
    }
    let missing: Str = str::from_cstr(cstr("missing.txt"));
    if let err(e) = fs::read_bytes_res(addr(caps.fs_read), addr(missing)) {
        io::println(fs::error_message(e));
    } else ok(v) {
        return 3;
    }
    if let ok(st) = fs::stat_res(addr(caps.fs_read), addr(p)) {
        if (st.size != cast(u64, 2)) { return 4; }
    } else err(e2) {
        return 5;
    }
    if let err(e3) = fs::list_dir_res(addr(caps.fs_read), addr(missing)) {
        if (e3 != FsError_NotFound) { return 6; }
    }
    let none_such: Str = str::from_cstr(cstr("fastc-no-such-program-137"));
    let args: Vec[Str] = vec::new(str::make());
    if let err(e4) = proc::output_res(addr(caps.proc_spawn), addr(none_such), addr(args)) {
        io::println(proc::error_message(e4));
    } else ok(o) {
        return 7;
    }
    if let err(e5) = proc::run_res(addr(caps.proc_spawn), addr(none_such), addr(args)) {
        if (e5 != ProcError_NotFound) { return 8; }
    }
    return 0;
}
"#;
    for (cc, stdout, code) in build_and_run("fs_proc", src) {
        assert_eq!(code, 0, "{cc}: stdout:\n{stdout}");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines[0], "hi", "{cc}");
        assert_eq!(lines[1], "No such file or directory", "{cc}");
        assert_eq!(lines.len(), 3, "{cc}: {stdout}");
    }
}

#[test]
fn the_example_compiles() {
    let src = std::fs::read_to_string(workspace_root().join("examples/res_example.fc")).unwrap();
    accepts(&src);
}

// --- verification ---------------------------------------------------------

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

macro_rules! need_z3 {
    () => {
        if !z3_available() {
            eprintln!("skipping: z3 not on PATH");
            return;
        }
    };
}

fn obligations(src: &str) -> Vec<ContractObligation> {
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (_c, _h, report) =
        compile_with_p10_and_discharge(src, "res.fc", false, P10Config::standard(), &cfg)
            .expect("compile");
    report.obligations
}

fn find<'a>(
    obs: &'a [ContractObligation],
    function: &str,
    kind: ObligationKind,
) -> &'a ContractObligation {
    let found: Vec<_> = obs
        .iter()
        .filter(|o| o.kind == kind && fastc::verify::owner(o) == function)
        .collect();
    assert_eq!(found.len(), 1, "one {:?} obligation for {}", kind, function);
    found[0]
}

fn proven(ob: &ContractObligation) -> bool {
    matches!(
        ob.status,
        Status::Proven {
            tier: Tier::Interval | Tier::Smt
        }
    )
}

fn disproved(ob: &ContractObligation) -> bool {
    matches!(ob.status, Status::Disproved { .. })
}

const VERIFY: &str = r#"
enum E { Bad, }

@requires(x >= 0)
@ensures(is_ok(result))
fn always_ok(x: i32) -> res(i32, E) {
    if (x > 100) { return ok(100); }
    return ok(x);
}

@ensures(is_ok(result))
fn sometimes(x: i32) -> res(i32, E) {
    if (x < 0) { return err(E_Bad); }
    return ok(x);
}

@ensures(is_err(result) == (x < 0))
fn exact(x: i32) -> res(i32, E) {
    if (x < 0) { return err(E_Bad); }
    return ok(x);
}

@requires(is_some(o))
fn need_some(o: opt(i32)) -> i32 {
    if let some(v) = o { return v; }
    return 0;
}

fn good_caller() -> i32 { return need_some(some(5)); }
fn bad_caller() -> i32 { return need_some(none(i32)); }

@requires(is_some(o))
fn forwards(o: opt(i32)) -> i32 { return need_some(o); }

@ensures((result == 1) == is_ok(r))
fn branch(r: res(i32, E)) -> i32 {
    if let ok(v) = r { return 1; } else err(e) { return 0; }
}

@ensures(is_none(result) == is_none(o))
fn copy(o: opt(i32)) -> opt(i32) {
    let p: opt(i32) = o;
    return p;
}

@ensures(is_some(result))
fn after_call() -> opt(i32) {
    let a: res(i32, E) = sometimes(5);
    if let ok(v) = a { return some(v); }
    return some(0);
}

@ensures(is_ok(result))
fn trusts_a_call() -> res(i32, E) {
    return sometimes(5);
}

fn no_contract(x: i32) -> res(i32, E) {
    if (x < 0) { return err(E_Bad); }
    return ok(x);
}

@ensures(is_ok(result))
fn trusts_nothing() -> res(i32, E) {
    return no_contract(5);
}

fn with_loop(x: i32) -> res(i32, E) {
    let i: i32 = 0;
    while (i < 3) { i = i + 1; }
    if (x < 0) { return err(E_Bad); }
    return ok(x);
}

@ensures(is_ok(result))
fn trusts_a_loop() -> res(i32, E) {
    return with_loop(5);
}

@ensures(result >= 0)
fn payload_unknown(r: res(i32, E)) -> i32 {
    return unwrap_or(r, 0);
}

fn main() -> i32 { return good_caller(); }
"#;

#[test]
fn the_variant_is_verified() {
    need_z3!();
    let obs = obligations(VERIFY);
    assert!(proven(find(&obs, "always_ok", ObligationKind::Ensures)));
    assert!(proven(find(&obs, "exact", ObligationKind::Ensures)));
    assert!(proven(find(&obs, "branch", ObligationKind::Ensures)));
    assert!(proven(find(&obs, "copy", ObligationKind::Ensures)));
    assert!(proven(find(&obs, "after_call", ObligationKind::Ensures)));

    let s = find(&obs, "sometimes", ObligationKind::Ensures);
    assert!(disproved(s), "{:?}", s.status);
    if let Status::Disproved { model, .. } = &s.status {
        assert_eq!(
            model.get("result is some/ok").map(String::as_str),
            Some("false")
        );
        assert!(model["x"].parse::<i64>().unwrap() < 0, "{:?}", model);
    }
    // The suggested precondition folds `is_ok(err(..))` away.
    let hint = s.suggestion.as_ref().map(fastc::fmt::expr_to_source);
    assert_eq!(hint.as_deref(), Some("x >= 0"), "{:?}", s.suggestion);
}

#[test]
fn what_is_not_modelled_is_not_proven() {
    need_z3!();
    let obs = obligations(VERIFY);
    // `no_contract` is a transparent helper (#285: short, loop-free, no
    // `@ensures`): `no_contract(5)` is its body's value, `ok(5)`.
    let t = find(&obs, "trusts_nothing", ObligationKind::Ensures);
    assert!(proven(t), "{:?}", t.status);
    // A callee whose body is not modelled at its call (a loop) leaves the
    // variant unknown without an `@ensures`.
    let t = find(&obs, "trusts_a_loop", ObligationKind::Ensures);
    assert!(!proven(t), "{:?}", t.status);
    // With one, it is assumed after the call (#87): `sometimes` checks
    // `is_ok(result)` at its every `return`.
    let t = find(&obs, "trusts_a_call", ObligationKind::Ensures);
    assert!(proven(t), "{:?}", t.status);
    // A payload is modelled (#285), but a parameter's is any value: the
    // clause is disproved.
    let p = find(&obs, "payload_unknown", ObligationKind::Ensures);
    assert!(disproved(p), "{:?}", p.status);
}

#[test]
fn is_some_preconditions_are_checked_at_call_sites() {
    need_z3!();
    let obs = obligations(VERIFY);
    let calls: Vec<_> = obs
        .iter()
        .filter(|o| o.kind == ObligationKind::CallSite)
        .collect();
    let at = |caller: &str| {
        calls
            .iter()
            .find(|o| o.function.starts_with(&format!("{}::", caller)))
            .unwrap_or_else(|| panic!("no call-site obligation in {}", caller))
    };
    assert!(proven(at("good_caller")), "{:?}", at("good_caller").status);
    assert!(disproved(at("bad_caller")), "{:?}", at("bad_caller").status);
    // The caller's own `@requires(is_some(o))` carries over.
    assert!(proven(at("forwards")), "{:?}", at("forwards").status);
}

#[test]
fn calls_inside_if_let_are_checked_on_their_path() {
    need_z3!();
    let src = format!(
        "{E}{}",
        r#"
@requires(x > 0)
fn pos(x: i32) -> i32 { return x; }

fn branches(o: opt(i32)) -> i32 {
    if let some(v) = o {
        return pos(5);
    } else {
        return pos(0);
    }
}

fn payload(o: opt(i32)) -> i32 {
    if let some(v) = o { return pos(v); }
    return 1;
}

fn nested() -> res(i32, E) {
    return ok(pos(3));
}

fn main() -> i32 { return 0; }
"#
    );
    let obs = obligations(&src);
    let site = |name: &str| {
        obs.iter()
            .find(|o| o.kind == ObligationKind::CallSite && o.function == name)
            .unwrap_or_else(|| panic!("no obligation {}", name))
    };
    assert!(matches!(
        site("branches::call0->pos").status,
        Status::Proven { .. }
    ));
    let s = site("branches::call1->pos");
    assert!(disproved(s), "{:?}", s.status);
    if let Status::Disproved { model, .. } = &s.status {
        // The parameter's variant, named for the reader.
        assert_eq!(model.get("o is some/ok").map(String::as_str), Some("false"));
    }
    // The payload `v` is the parameter's (#285): an input, so a model
    // with `some(0)` is a counterexample.
    let s = site("payload::call0->pos");
    assert!(disproved(s), "{:?}", s.status);
    if let Status::Disproved { model, .. } = &s.status {
        assert_eq!(model.get("o is some/ok").map(String::as_str), Some("true"));
        let v: i64 = model["payload of o"].parse().unwrap();
        assert!(v <= 0, "{:?}", model);
    }
    assert!(matches!(
        site("nested::call0->pos").status,
        Status::Proven { .. }
    ));
}

#[test]
fn unproven_variant_contracts_keep_their_runtime_check() {
    let src = format!(
        "{E}{}",
        r#"
@ensures(is_ok(result))
fn f(x: i32) -> res(i32, E) {
    if (x > 0) { return err(E_Bad); }
    return ok(x);
}
fn main() -> i32 { discard(f(0)); return 0; }
"#
    );
    let c = compile(&src, "res.fc").expect("compiles");
    assert!(
        c.contains("(__ensures_result).is_ok"),
        "the @ensures check is missing:\n{}",
        c
    );
}

/// The generated C for each form, checked directly.
#[test]
fn lowering_reads_the_right_fields() {
    let src = format!(
        "{E}{}",
        r#"
fn f(r: res(i32, E), o: opt(i32)) -> i32 {
    if let err(e) = r { return 1; } else ok(v) { return v; }
}
fn g(o: opt(i32)) -> bool { return is_none(o); }
fn main() -> i32 { return 0; }
"#
    );
    let c = compile(&src, "res.fc").expect("compiles");
    assert!(c.contains("if (!__tmp"), "{}", c);
    assert!(c.contains(".err;"), "{}", c);
    assert!(c.contains(".ok;"), "{}", c);
    assert!(c.contains("!(o).has_value"), "{}", c);
}
