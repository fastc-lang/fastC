//! The body shorthand of RFC 0010 (since 1.6): `let x = e;`, literals
//! typed by their context, `x += e`, `-> void` left out, same-operator
//! chains and conditions without parentheses.
//!
//! The central property: a program in the compact form is the program
//! its long form spells out. Each pair below is written twice, line for
//! line, and must give byte-identical C and an identical `fastc prove`
//! report (obligation IDs, goals, tiers, verdicts). The same holds for
//! every example after `fastc fmt --compact`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fastc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

/// `fastc compile` of `path`: the C with `#line` directives removed (they
/// name the file). The C (and the runtime header next to it) is written to
/// a temporary directory, never next to the source.
fn c_of(path: &Path) -> Result<String, String> {
    let out_dir = tempfile::tempdir().unwrap();
    let out_c = out_dir.path().join("out.c");
    let out = fastc()
        .arg("compile")
        .arg(path)
        .arg("-o")
        .arg(&out_c)
        .current_dir(path.parent().unwrap())
        .output()
        .unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let c = std::fs::read_to_string(&out_c).unwrap();
    Ok(c.lines()
        .filter(|l| !l.starts_with("#line"))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// `fastc prove --output-format json` of `path`, without the solver
/// version.
fn proof_of(path: &Path) -> serde_json::Value {
    let out = fastc()
        .args(["prove", "--output-format", "json"])
        .arg(path)
        .output()
        .unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "prove JSON for {}: {e}\n{}",
            path.display(),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    if let Some(m) = v.as_object_mut() {
        m.remove("solver");
    }
    v
}

fn write(dir: &Path, name: &str, src: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, src).unwrap();
    p
}

/// Long and compact forms of the same programs. Each pair keeps the same
/// lines, so even reported positions agree.
const PAIRS: &[(&str, &str, &str)] = &[
    (
        "loop with invariant and contracts",
        r#"@requires(n <= 1000)
@ensures(result >= 0)
fn tri(n: u32) -> u64 {
    let total: u64 = cast(u64, 0);
    let i: u32 = cast(u32, 0);
    @invariant(i <= n)
    while (i < n) {
        i = (i + cast(u32, 1));
        total = (total + cast(u64, i));
    }
    return total;
}

fn main() -> i32 {
    let t: u64 = tri(cast(u32, 4));
    if (t == cast(u64, 10)) {
        return 0;
    }
    return 1;
}
"#,
        r#"@requires(n <= 1000)
@ensures(result >= 0)
fn tri(n: u32) -> u64 {
    let total: u64 = 0;
    let i: u32 = 0;
    @invariant(i <= n)
    while i < n {
        i += 1;
        total += cast(u64, i);
    }
    return total;
}

fn main() -> i32 {
    let t = tri(4);
    if t == 10 {
        return 0;
    }
    return 1;
}
"#,
    ),
    (
        "literals in calls, returns, struct fields, opt and negation",
        r#"struct Pt { x: i64, y: u8, }

fn pick(v: u8) -> opt(u8) {
    if (v > cast(u8, 9)) {
        return none(u8);
    }
    return some(cast(u8, 1));
}

@requires(d != 0)
fn scaled(p: Pt, d: i64) -> i64 {
    return (p.x * cast(i64, 2)) / d;
}

fn main() -> i32 {
    let p: Pt = Pt { x: cast(i64, -5), y: cast(u8, 7) };
    let o: opt(u8) = pick(cast(u8, 3));
    let s: i64 = scaled(p, cast(i64, -1));
    if let some(v) = o {
        return cast(i32, v) + cast(i32, s);
    }
    return 0;
}
"#,
        r#"struct Pt { x: i64, y: u8, }

fn pick(v: u8) -> opt(u8) {
    if v > 9 {
        return none(u8);
    }
    return some(1);
}

@requires(d != 0)
fn scaled(p: Pt, d: i64) -> i64 {
    return (p.x * 2) / d;
}

fn main() -> i32 {
    let p = Pt { x: -5, y: 7 };
    let o = pick(3);
    let s = scaled(p, -1);
    if let some(v) = o {
        return cast(i32, v) + cast(i32, s);
    }
    return 0;
}
"#,
    ),
    (
        "every compound operator, chains, switch, void functions",
        r#"struct Counter { n: i64, }

fn bump(c: mref(Counter)) -> void {
    c.n = (c.n + cast(i64, 1));
}

fn mix(a: u32, b: u32) -> u32 {
    let x: u32 = a;
    x = (x + b);
    x = (x - cast(u32, 1));
    x = (x * cast(u32, 3));
    x = (x / cast(u32, 2));
    x = (x % cast(u32, 1000));
    x = (x & cast(u32, 255));
    x = (x | cast(u32, 1));
    x = (x ^ b);
    x = (x << cast(u32, 2));
    x = (x >> cast(u32, 1));
    return ((x + a) + b) + cast(u32, 1);
}

fn all3(a: i32, b: i32, c: i32) -> bool {
    return ((a > 0) && (b > 0)) && (c > 0);
}

fn main() -> i32 {
    let c: Counter = Counter { n: cast(i64, 0) };
    bump(addrm(c));
    let k: i32 = cast(i32, mix(cast(u32, 5), cast(u32, 6)));
    switch (k) {
        case 0:
            return 1;
        default:
            if (all3(k, 1, 2) && (c.n == cast(i64, 1))) {
                return 0;
            }
    }
    return 2;
}
"#,
        r#"struct Counter { n: i64, }

fn bump(c: mref(Counter)) {
    c.n += 1;
}

fn mix(a: u32, b: u32) -> u32 {
    let x = a;
    x += b;
    x -= 1;
    x *= 3;
    x /= 2;
    x %= 1000;
    x &= 255;
    x |= 1;
    x ^= b;
    x <<= 2;
    x >>= 1;
    return x + a + b + 1;
}

fn all3(a: i32, b: i32, c: i32) -> bool {
    return (a > 0) && (b > 0) && (c > 0);
}

fn main() -> i32 {
    let c = Counter { n: 0 };
    bump(addrm(c));
    let k = cast(i32, mix(5, 6));
    switch k {
        case 0:
            return 1;
        default:
            if all3(k, 1, 2) && (c.n == 1) {
                return 0;
            }
    }
    return 2;
}
"#,
    ),
    (
        "for loops, closures, prelude calls, f32",
        r#"use io::print_int;

fn total(v: ref(Vec[i32])) -> i64 {
    let n: usize = vec::len(v);
    let s: i64 = cast(i64, 0);
    for (let k: usize = cast(usize, 0); k < n; k = (k + cast(usize, 1))) {
        s = (s + cast(i64, vec::get(v, k)));
    }
    return s;
}

fn half(x: f32) -> f32 {
    return x * cast(f32, 0.5);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 4);
    let base: i32 = 10;
    let add: fn(i32) -> i32 = |x: i32| -> i32 { return x + base; };
    let log: fn(i32) -> void = |x: i32| -> void { print_int(x); };
    log(add(cast(i32, total(addr(v)))));
    let h: f32 = half(cast(f32, 3.0));
    if (h > cast(f32, 1.0)) {
        return 0;
    }
    return 1;
}
"#,
        r#"use io::print_int;

fn total(v: ref(Vec[i32])) -> i64 {
    let n = vec::len(v);
    let s: i64 = 0;
    for (let k: usize = 0; k < n; k += 1) {
        s += cast(i64, vec::get(v, k));
    }
    return s;
}

fn half(x: f32) -> f32 {
    return x * 0.5;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 4);
    let base = 10;
    let add = |x: i32| -> i32 { return x + base; };
    let log = |x: i32| { print_int(x); };
    log(add(cast(i32, total(addr(v)))));
    let h = half(3.0);
    if h > 1.0 {
        return 0;
    }
    return 1;
}
"#,
    ),
];

#[test]
fn compact_and_long_forms_give_the_same_c_and_the_same_proofs() {
    let dir = tempfile::tempdir().unwrap();
    for (what, long, compact) in PAIRS {
        let lp = write(dir.path(), "long.fc", long);
        let cp = write(dir.path(), "compact.fc", compact);
        let lc = c_of(&lp).unwrap_or_else(|e| panic!("{what}: long form fails:\n{e}"));
        let cc = c_of(&cp).unwrap_or_else(|e| panic!("{what}: compact form fails:\n{e}"));
        assert_eq!(lc, cc, "{what}: the C differs");
        assert_eq!(proof_of(&lp), proof_of(&cp), "{what}: the proofs differ");
    }
}

/// A literal argument of a generic function, typed by the other
/// arguments, is the long form's `cast` (`fmt --compact` does not make this
/// rewrite: it would need the generic signature's unification).
#[test]
fn generic_literal_arguments_give_the_same_c_and_proofs() {
    let dir = tempfile::tempdir().unwrap();
    let body = |push: &str| {
        format!(
            "fn main() -> i32 {{\n    let b: Vec[u8] = vec::new(cast(u8, 0));\n    \
             vec::push(addrm(b), {push});\n    let n: Vec[i64] = vec::new(cast(i64, 1));\n    \
             vec::push(addrm(n), {neg});\n    return 0;\n}}\n",
            neg = if push == "7" { "-2" } else { "cast(i64, -2)" }
        )
    };
    let lp = write(dir.path(), "long.fc", &body("cast(u8, 7)"));
    let cp = write(dir.path(), "compact.fc", &body("7"));
    assert_eq!(c_of(&lp).unwrap(), c_of(&cp).unwrap());
    assert_eq!(proof_of(&lp), proof_of(&cp));
}

#[test]
fn fmt_keeps_each_form_and_compact_rewrites_long_into_compact() {
    let dir = tempfile::tempdir().unwrap();
    for (what, long, compact) in PAIRS {
        let lp = write(dir.path(), "long.fc", long);
        let cp = write(dir.path(), "compact.fc", compact);
        let fmt = |p: &Path, compact: bool| {
            let mut cmd = fastc();
            cmd.arg("fmt");
            if compact {
                cmd.arg("--compact");
            }
            let out = cmd.arg(p).args(["-o", "-"]).output().unwrap();
            assert!(
                out.status.success(),
                "{what}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap()
        };
        // `fmt` never picks a form: each file keeps its own.
        let long_fmt = fmt(&lp, false);
        let compact_fmt = fmt(&cp, false);
        assert!(
            !long_fmt.contains("+="),
            "{what}: fmt rewrote the long form"
        );
        // `--compact` turns the long form into the compact one, and is a
        // fixed point on it.
        let rewritten = fmt(&lp, true);
        assert_eq!(
            rewritten, compact_fmt,
            "{what}: fmt --compact of the long form"
        );
        let again = write(dir.path(), "again.fc", &rewritten);
        assert_eq!(fmt(&again, true), rewritten, "{what}: not idempotent");
        assert_eq!(
            fmt(&again, false),
            rewritten,
            "{what}: fmt changed compact output"
        );
    }
}

#[test]
fn fmt_compact_never_touches_contracts() {
    let src = r#"@requires(x >= cast(u64, 0))
@ensures(result == ((x + cast(u64, 1)) + cast(u64, 1)))
fn f(x: u64) -> u64 {
    @assert(x == x);
    return (x + cast(u64, 1)) + cast(u64, 1);
}
"#;
    let out = fastc::fmt::format_compact(src, "t.fc").unwrap();
    assert!(out.contains("@requires(x >= cast(u64, 0))"), "{out}");
    assert!(
        out.contains("@ensures(result == ((x + cast(u64, 1)) + cast(u64, 1)))"),
        "{out}"
    );
    assert!(out.contains("    return x + 1 + 1;"), "{out}");
}

#[test]
fn fmt_compact_keeps_what_has_no_compact_meaning() {
    let src = r#"type Port = u16 where self > 0;

fn f(a: i32, v: ref(Vec[u8])) -> i32 {
    let p: Port = cast(Port, 80);
    let q: i32 = cast(i32, 5);
    let n: u8 = cast(u8, 300);
    vec::push(v, cast(u8, 1));
    let x: i32 = a;
    x = x + 1;
    return x;
}
"#;
    let out = fastc::fmt::format_compact(src, "t.fc").unwrap();
    // A refined `let` keeps its type: inference would drop the obligation.
    assert!(out.contains("let p: Port = cast(Port, 80);"), "{out}");
    // `cast(i32, 5)` is not a literal typed by context (5 is already i32).
    assert!(out.contains("let q = cast(i32, 5);"), "{out}");
    // 300 does not fit in u8: the cast is a conversion.
    assert!(out.contains("let n = cast(u8, 300);"), "{out}");
    // `fmt --compact` leaves generic calls alone.
    assert!(out.contains("vec::push(v, cast(u8, 1));"), "{out}");
    // Without the parentheses of the long form, `x = x + 1` is left alone.
    assert!(out.contains("x = x + 1;"), "{out}");
}

/// Every example that compiles today compiles to the same C after
/// `fastc fmt --compact`: the formatter only makes rewrites the compiler
/// elaborates back into the original tree.
#[test]
fn every_example_compiles_to_the_same_c_after_fmt_compact() {
    let root = repo_root();
    let mut files = Vec::new();
    collect(&root.join("examples"), &mut files);
    let dir = tempfile::tempdir().unwrap();
    let mut checked = 0;
    let mut changed = 0;
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let Ok(before) = c_of(&f) else { continue };
        let compact = fastc::fmt::format_compact(&src, &f.display().to_string())
            .unwrap_or_else(|e| panic!("{}: {e:?}", f.display()));
        if compact != fastc::fmt::format(&src, "x.fc").unwrap() {
            changed += 1;
        }
        // Compile the compact text next to the original, so `mod` and
        // relative paths resolve the same way.
        let name = format!(
            ".compact_{}_{}",
            std::process::id(),
            f.file_name().unwrap().to_string_lossy()
        );
        let cp = f.with_file_name(&name);
        std::fs::write(&cp, &compact).unwrap();
        let after = c_of(&cp);
        let _ = std::fs::remove_file(&cp);
        let after = after.unwrap_or_else(|e| {
            let keep = dir.path().join(f.file_name().unwrap());
            std::fs::write(&keep, &compact).unwrap();
            panic!("{}: compact form fails to compile:\n{e}", f.display())
        });
        let after = after.replace(&name, &f.file_name().unwrap().to_string_lossy());
        assert_eq!(
            before,
            after,
            "{}: the C differs after fmt --compact",
            f.display()
        );
        checked += 1;
    }
    assert!(checked > 50, "only {checked} examples compiled");
    assert!(
        changed > 50,
        "fmt --compact changed only {changed} examples"
    );
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|e| e == "fc") && !name.starts_with('.') {
            out.push(p);
        }
    }
}

fn check_err(src: &str) -> String {
    match fastc::check(src, "t.fc") {
        Ok(()) => panic!("expected an error for:\n{src}"),
        Err(e) => {
            // Whitespace collapsed: the report wraps long hints.
            let report: miette::Report = e.with_file_name("t.fc").into();
            format!("{report:?}")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

fn check_ok(src: &str) {
    if let Err(e) = fastc::check(src, "t.fc") {
        let report: miette::Report = e.with_file_name("t.fc").into();
        panic!("expected {src} to check: {report:?}");
    }
}

#[test]
fn a_literal_must_fit_its_context() {
    let e = check_err("fn f() -> u8 { let b: u8 = 300; return b; }");
    assert!(
        e.contains("integer literal `300` does not fit in `u8`"),
        "{e}"
    );
    assert!(e.contains("`u8` holds 0 to 255"), "{e}");
    let e = check_err("fn f(n: usize) -> bool { return n > -1; }");
    assert!(e.contains("`-1` does not fit in `usize`"), "{e}");
    check_ok("fn f() -> i8 { return -128; }");
    check_err("fn f() -> i8 { return -129; }");
}

#[test]
fn only_literals_take_their_type_from_context() {
    // A variable never converts.
    let e = check_err("fn f(a: u64) -> u64 { let k: i32 = 1; return a + k; }");
    assert!(e.contains("type mismatch"), "{e}");
    // An integer literal is not a float.
    let e = check_err("fn f(x: f64) -> f64 { return x + 1; }");
    assert!(e.contains("type mismatch"), "{e}");
    // A generic parameter types a literal when the other arguments fix
    // it, and not when the literal is what decides it.
    check_ok(
        "fn f() -> i32 { let v: Vec[u8] = vec::new(cast(u8, 0)); vec::push(addrm(v), 1); return 0; }",
    );
    let e = check_err("fn f() -> i32 { let v: Vec[u8] = vec::new(0); return 0; }");
    assert!(e.contains("expected `Vec[u8]`, got `Vec[i32]`"), "{e}");
    // `let k = 0;` is `i32`, even if `k` is later used as a `usize`.
    let e = check_err("fn f(n: usize) -> bool { let k = 0; return k < n; }");
    assert!(e.contains("`let k: usize = ...;`"), "{e}");
    // A literal of the default type is untouched, inside a contract too.
    check_ok("@requires(x > 0) fn f(x: u64) -> u64 { return x - 1; }");
}

#[test]
fn let_inference_needs_a_complete_type() {
    let e = check_err("fn g() { } fn f() -> i32 { let x = g(); return 0; }");
    assert!(e.contains("returns nothing"), "{e}");
    let e = check_err("enum E { A, } fn f() -> i32 { let r = ok(1); return 0; }");
    assert!(e.contains("cannot infer a complete type for `r`"), "{e}");
    let e = check_err("fn f() -> i32 { ghost let g = 1; return 0; }");
    assert!(e.contains("a `ghost let` needs a type"), "{e}");
    check_ok("fn f(p: ref(i32)) -> i32 { let q = p; let r = some(deref(q)); return 0; }");
}

#[test]
fn chains_need_one_associative_operator_outside_contracts() {
    for bad in [
        "fn f(a: i32, b: i32, c: i32) -> i32 { return a + b * c; }",
        "fn f(a: i32, b: i32, c: i32) -> i32 { return a - b - c; }",
        "fn f(a: i32, b: i32, c: i32) -> bool { return a < b < c; }",
    ] {
        let e = check_err(bad);
        assert!(
            e.contains("chained binary operators require parentheses"),
            "{e}"
        );
    }
    let e = check_err(
        "@requires(a && b && c) fn f(a: bool, b: bool, c: bool) -> bool { return a && b && c; }",
    );
    assert!(e.contains("Inside a contract"), "{e}");
    check_ok("fn f(a: u8, b: u8) -> u8 { return a & b & 15; }");
}

#[test]
fn a_closure_capture_keeps_its_binding_type() {
    // `let k: u64 = 5;` is `cast(u64, 5)`: not a constant a closure may
    // capture, as in the long form.
    let e = check_err(
        "fn f() -> u64 { let k: u64 = 5; let g = |x: u64| -> u64 { return x + k; }; return g(1); }",
    );
    assert!(e.contains("k"), "{e}");
    // An `i32` constant inlined into a closure stays an `i32`: it does not
    // take the type of a `u8` operand there.
    let e = check_err(
        "fn f() -> u8 { let k = 5; let g = |x: u8| -> u8 { return x + k; }; return g(1); }",
    );
    assert!(e.contains("type mismatch"), "{e}");
    check_ok(
        "fn f() -> i32 { let k = 5; let g = |x: i32| -> i32 { return x + k; }; return g(1); }",
    );
}

#[test]
fn compound_assignment_target_has_no_call() {
    let e = check_err("fn i() -> usize { return 0; } fn f(s: slice(i32)) { at(s, i()) += 1; }");
    assert!(e.contains("the target of `+=` contains a call"), "{e}");
}

#[test]
fn bare_conditions_read_a_brace_as_the_block() {
    // Rust's rule: `P {` after a bare condition starts the block.
    let e = check_err(
        "struct P { x: i32, } fn f(p: P) -> bool { if p.x == P { x: 1 }.x { return true; } return false; }",
    );
    assert!(
        e.contains("a struct literal in a condition needs parentheses"),
        "{e}"
    );
    // Parenthesised, the struct literal is fine (and so is the long form).
    check_ok(
        "struct P { x: i32, } fn f(p: P) -> bool { if (p.x == (P { x: 1 }).x) { return true; } return false; }",
    );
    let e = check_err("fn f() { if { } }");
    assert!(e.contains("expected a condition"), "{e}");
}

#[test]
fn main_still_returns_i32() {
    let e = check_err("fn main() { }");
    assert!(e.contains("`fn main` must return `i32`, not `void`"), "{e}");
}

#[test]
fn spec_files_keep_their_return_types() {
    let e = fastc::specfile::parse("spec fn f(x: i32);\n", "s.fcs").unwrap_err();
    let report: miette::Report = e.with_file_name("s.fcs").into();
    let e = format!("{report:?}");
    assert!(e.contains("`-> void` included"), "{e}");
}
