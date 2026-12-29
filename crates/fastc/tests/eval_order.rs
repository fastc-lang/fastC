//! Lowering keeps fastC's evaluation order and count. Runtime checks
//! and temporaries hoisted out of an expression must not run when the
//! expression itself would not: the right operand of `&&` / `||`, a
//! loop condition on each iteration, a `for` step after `continue`, an
//! `else if` condition. Each program is compiled, built and run, and its
//! exit status checked; the genuine traps must still fire.

mod common;
use std::process::Command;
#[cfg(unix)]
use std::process::ExitStatus;

/// Compile `src` to C and return the body of `fc_user_main` (the user's
/// `main`), without `#line` directives.
fn user_main_c(label: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "fastc_evalorder_c_{}_{}",
        label,
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile"])
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&c).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let start = text
        .find("int32_t fc_user_main(void) {")
        .expect("user main");
    let end = start + text[start..].find("\n}\n").unwrap();
    text[start..end]
        .lines()
        .filter(|l| !l.trim_start().starts_with("#line"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Compile `src` to a binary and return its exit status.
#[cfg(unix)]
fn run(label: &str, src: &str) -> ExitStatus {
    let dir =
        std::env::temp_dir().join(format!("fastc_evalorder_{}_{}", label, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    let bin = dir.join("main");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile"])
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cc = Command::new(std::env::var("CC").unwrap_or_else(|_| "cc".to_string()))
        .args(["-std=c11", "-Wall", "-Werror", "-I"])
        .arg(common::workspace_root().join("runtime"))
        .arg(&c)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let status = Command::new(&bin).status().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    status
}

#[cfg(unix)]
fn aborted(status: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(6) // SIGABRT from fc_trap()
}

#[cfg(unix)]
fn assert_exit_zero(label: &str, src: &str) {
    let status = run(label, src);
    assert!(
        !aborted(status),
        "{label}: spurious runtime safety trap, got {status:?}"
    );
    assert_eq!(status.code(), Some(0), "{label}: wrong exit status");
}

#[cfg(unix)]
fn assert_traps(label: &str, src: &str) {
    let status = run(label, src);
    assert!(aborted(status), "{label}: expected a trap, got {status:?}");
}

#[cfg(windows)]
fn assert_exit_zero(label: &str, src: &str) {
    let dir = tempfile::tempdir().unwrap();
    let c = dir.path().join("main.c");
    std::fs::write(&c, fastc::compile(src, "main.fc").unwrap()).unwrap();
    let runtime = common::workspace_root().join("runtime");
    for cc in common::compilers() {
        let bin = common::exe_path(dir.path(), &cc.name);
        cc.must_build(label, &c, &[&runtime], &bin, &[]);
        let out = Command::new(bin).output().unwrap();
        assert!(out.status.success(), "{label} ({}): {out:?}", cc.name);
    }
}

#[test]
#[cfg(any(unix, windows))]
fn sub_slice_keeps_lower_bound_before_a_mutating_upper_bound() {
    assert_exit_zero(
        "sub_slice_order",
        r#"
fn end_index(dst: mref(usize)) -> usize {
    deref(dst) = 1;
    return 3;
}
fn main() -> i32 {
    let start: usize = 2;
    let part = at(bytes("abc"), start..end_index(addrm(start)));
    if (part.len != 1) || (start != 1) { return 1; }
    if at(part, 0) != 99 { return 2; }
    return 0;
}
"#,
    );
}

// ---- short-circuit operands -------------------------------------------

#[cfg(unix)]
#[test]
fn and_guards_division_in_right_operand() {
    assert_exit_zero(
        "and_div",
        "fn safe(x: i32, y: i32) -> bool {\n\
             return ((y != 0) && ((x / y) > 1));\n\
         }\n\
         fn main() -> i32 {\n\
             if (safe(10, 0)) { return 1; }\n\
             if (!safe(10, 2)) { return 2; }\n\
             return 0;\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn or_guards_overflow_in_right_operand() {
    assert_exit_zero(
        "or_overflow",
        "fn big(x: i32) -> bool {\n\
             return ((x > 1000000) || ((x * x) > 100));\n\
         }\n\
         fn main() -> i32 {\n\
             if (!big(2147483647)) { return 1; }\n\
             if (big(3)) { return 2; }\n\
             if (!big(11)) { return 3; }\n\
             return 0;\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn nested_and_inside_or() {
    assert_exit_zero(
        "nested",
        "fn f(a: bool, x: i32, y: i32) -> bool {\n\
             return (a || ((y != 0) && ((x / y) == 2)));\n\
         }\n\
         fn g(x: i32, y: i32) -> bool {\n\
             return (((y == 0) || ((x / y) > 0)) && ((y != 0) || (x > 0)));\n\
         }\n\
         fn main() -> i32 {\n\
             if (!f(true, 1, 0)) { return 1; }\n\
             if (f(false, 1, 0)) { return 2; }\n\
             if (!f(false, 4, 2)) { return 3; }\n\
             if (!g(5, 0)) { return 4; }\n\
             if (g(-5, 0)) { return 5; }\n\
             return 0;\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn requires_clause_short_circuits() {
    assert_exit_zero(
        "requires",
        "@requires(((y == 0) || ((x / y) > 0)))\n\
         fn f(x: i32, y: i32) -> i32 { return y; }\n\
         fn main() -> i32 { return f(1, 0); }\n",
    );
}

#[cfg(unix)]
#[test]
fn evaluated_right_operand_still_traps() {
    // The left operand is true, so the right operand runs and divides
    // by zero: that trap is genuine.
    assert_traps(
        "and_trap",
        "fn bad(x: i32, y: i32) -> bool {\n\
             return ((y == 0) && ((x / y) > 1));\n\
         }\n\
         fn main() -> i32 {\n\
             if (bad(10, 0)) { return 1; }\n\
             return 0;\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn unguarded_division_by_zero_still_traps() {
    assert_traps(
        "div_trap",
        "fn quot(x: i32, y: i32) -> i32 { return (x / y); }\n\
         fn main() -> i32 { return quot(10, 0); }\n",
    );
}

// ---- loops ------------------------------------------------------------

#[cfg(unix)]
#[test]
fn while_condition_is_rechecked_every_iteration() {
    // `(i * 2)` lowers to an overflow-checked temporary. Computed once
    // before the loop, the condition never changes and the loop runs
    // until `i + 1` overflows.
    assert_exit_zero(
        "while_cond",
        "fn main() -> i32 {\n\
             let i: i32 = 0;\n\
             let n: i32 = 20;\n\
             while (((i * 2) < n)) {\n\
                 i = (i + 1);\n\
             }\n\
             return (i - 10);\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn while_condition_with_and_is_rechecked() {
    assert_exit_zero(
        "while_and",
        "fn main() -> i32 {\n\
             let i: i32 = 0;\n\
             let d: i32 = 5;\n\
             while (((d != 0) && ((100 / d) > 10))) {\n\
                 i = (i + 1);\n\
                 d = (d + 1);\n\
             }\n\
             return (i - 5);\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn while_condition_overflow_still_traps() {
    // `i * i` overflows once i reaches 46341; the check must run on
    // that iteration.
    assert_traps(
        "while_trap",
        "fn main() -> i32 {\n\
             let i: i32 = 0;\n\
             while (((i * i) >= 0)) {\n\
                 i = (i + 1);\n\
             }\n\
             return 0;\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn for_loop_runs() {
    // `for` used to be dropped from the output entirely.
    assert_exit_zero(
        "for_runs",
        "fn sum(n: i32) -> i32 {\n\
             let s: i32 = 0;\n\
             for (let i: i32 = 1; (i <= n); i = (i + 1)) {\n\
                 s = (s + i);\n\
             }\n\
             return s;\n\
         }\n\
         fn main() -> i32 { return (sum(10) - 55); }\n",
    );
}

#[cfg(unix)]
#[test]
fn for_loop_checked_condition_and_step_with_continue() {
    // `continue` must still run the checked step, and the checked
    // condition must be re-evaluated each iteration.
    assert_exit_zero(
        "for_continue",
        "fn main() -> i32 {\n\
             let s: i32 = 0;\n\
             for (let i: i32 = 0; ((i * 3) < 30); i = (i + 1)) {\n\
                 if ((i % 2) == 0) { continue; }\n\
                 s = (s + i);\n\
             }\n\
             let t: i32 = 0;\n\
             for (let j: i32 = 0; (j < 4); j = (j + 1)) {\n\
                 let k: i32 = 0;\n\
                 while ((k < 3)) {\n\
                     k = (k + 1);\n\
                     if (k == 2) { continue; }\n\
                     t = (t + 1);\n\
                 }\n\
                 if (j == 1) { continue; }\n\
                 t = (t + 10);\n\
             }\n\
             return ((s - 25) + (t - 38));\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn for_loop_step_overflow_still_traps() {
    assert_traps(
        "for_trap",
        "fn main() -> i32 {\n\
             for (let i: i32 = 2147483645; (i > 0); i = (i + 1)) {\n\
                 if (i == 0) { continue; }\n\
             }\n\
             return 0;\n\
         }\n",
    );
}

// ---- else if -----------------------------------------------------------

#[cfg(unix)]
#[test]
fn else_if_condition_only_runs_when_reached() {
    assert_exit_zero(
        "else_if",
        "fn pick(x: i32, y: i32) -> i32 {\n\
             if (y == 0) {\n\
                 return 7;\n\
             } else if ((x / y) > 1) {\n\
                 return 1;\n\
             } else if (((x * y) > 0)) {\n\
                 return 2;\n\
             } else {\n\
                 return 3;\n\
             }\n\
         }\n\
         fn main() -> i32 {\n\
             if (pick(10, 0) != 7) { return 1; }\n\
             if (pick(10, 2) != 1) { return 2; }\n\
             if (pick(1, 1) != 2) { return 3; }\n\
             return 0;\n\
         }\n",
    );
}

// ---- operand order and count ---------------------------------------------

#[cfg(unix)]
#[test]
fn argument_read_before_later_hoisted_call() {
    // `bump(...)` is hoisted into a temporary; `x` must still be read
    // first (left-to-right).
    assert_exit_zero(
        "arg_order",
        "fn bump(p: mref(i32)) -> i32 {\n\
             deref(p) = (deref(p) + 1);\n\
             return 0;\n\
         }\n\
         fn two(a: i32, b: i32) -> i32 { return (a + b); }\n\
         fn main() -> i32 {\n\
             let x: i32 = 5;\n\
             let r: i32 = two(x, bump(addrm(x)));\n\
             return (r - 5);\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn divisor_call_evaluated_once() {
    assert_exit_zero(
        "div_once",
        "fn bump(p: mref(i32)) -> i32 {\n\
             deref(p) = (deref(p) + 1);\n\
             return deref(p);\n\
         }\n\
         fn main() -> i32 {\n\
             let x: i32 = 0;\n\
             let r: i32 = (100 / bump(addrm(x)));\n\
             return ((x - 1) + (r - 100));\n\
         }\n",
    );
}

// ---- defer ---------------------------------------------------------------

#[cfg(unix)]
#[test]
fn defer_runs_at_scope_exit_in_lifo_order() {
    assert_exit_zero(
        "defer_scope",
        "fn main() -> i32 {\n\
             let x: i32 = 1;\n\
             {\n\
                 defer { x = (x * 10); }\n\
                 defer { x = (x + 2); }\n\
                 x = (x + 1);\n\
             }\n\
             return (x - 40);\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn defer_runs_after_return_value_is_evaluated() {
    assert_exit_zero(
        "defer_return",
        "fn f(p: mref(i32)) -> i32 {\n\
             let v: i32 = 3;\n\
             defer { deref(p) = v; }\n\
             v = (v + 4);\n\
             return v;\n\
         }\n\
         fn main() -> i32 {\n\
             let out: i32 = 0;\n\
             let r: i32 = f(addrm(out));\n\
             return ((r - 7) + (out - 7));\n\
         }\n",
    );
}

#[cfg(unix)]
#[test]
fn defer_runs_on_break_and_continue() {
    assert_exit_zero(
        "defer_loop",
        "fn main() -> i32 {\n\
             let n: i32 = 0;\n\
             let i: i32 = 0;\n\
             while ((i < 10)) {\n\
                 defer { n = (n + 1); }\n\
                 i = (i + 1);\n\
                 if (i == 3) { continue; }\n\
                 if (i == 5) { break; }\n\
             }\n\
             for (let j: i32 = 0; (j < 4); j = (j + 1)) {\n\
                 defer { n = (n + 100); }\n\
                 if (j == 1) { continue; }\n\
             }\n\
             return (n - 405);\n\
         }\n",
    );
}

// ---- two calls in one C expression (#58) -----------------------------------

/// Calls that record their order: `f` appends 1 and `g` appends 2 to
/// the decimal digits of `*p`, so left-to-right gives `12`.
const RECORDERS: &str = "fn f(p: mref(i32)) -> i32 {\n\
         deref(p) = ((deref(p) * 10) + 1);\n\
         return 1;\n\
     }\n\
     fn g(p: mref(i32)) -> i32 {\n\
         deref(p) = ((deref(p) * 10) + 2);\n\
         return 0;\n\
     }\n\
     fn bump(p: mref(i32)) -> i32 {\n\
         deref(p) = (deref(p) + 1);\n\
         return 0;\n\
     }\n\
     fn two(a: i32, b: i32) -> i32 { return (a + b); }\n\
     struct S { a: i32 }\n";

const TWO_CALLS_MAIN: &str = "fn main() -> i32 {\n\
         let t: i32 = 0;\n\
         let b: bool = (f(addrm(t)) > g(addrm(t)));\n\
         if (t != 12) { return 1; }\n\
         let x: i32 = 5;\n\
         let r: i32 = (x + bump(addrm(x)));\n\
         if (r != 5) { return 2; }\n\
         let y: i32 = 5;\n\
         let r2: i32 = (bump(addrm(y)) + y);\n\
         if (r2 != 6) { return 3; }\n\
         let u: i32 = 0;\n\
         let q: i32 = (S { a: f(addrm(u)) }.a + g(addrm(u)));\n\
         if (u != 12) { return 4; }\n\
         let v: i32 = 0;\n\
         let w: i32 = two(S { a: f(addrm(v)) }.a, g(addrm(v)));\n\
         if (v != 12) { return 5; }\n\
         let z: i32 = 0;\n\
         let s: S = S { a: (f(addrm(z)) - g(addrm(z))) };\n\
         if (z != 12) { return 6; }\n\
         if ((b && ((q + w) == 2)) && (s.a == 1)) { return 0; }\n\
         return 7;\n\
     }\n";

#[cfg(unix)]
#[test]
fn two_calls_in_one_expression_run_left_to_right() {
    assert_exit_zero("two_calls", &format!("{RECORDERS}{TWO_CALLS_MAIN}"));
}

#[test]
fn no_emitted_expression_holds_two_ordered_effects() {
    // C leaves the order unspecified, so passing at run time on one
    // compiler proves nothing: no single C statement of `main` may
    // contain two of the recording calls, or a call to `bump` next to
    // a read of the variable it changes.
    let c = user_main_c("two_calls", &format!("{RECORDERS}{TWO_CALLS_MAIN}"));
    for line in c.lines() {
        let calls = ["f((", "g((", "bump(("]
            .iter()
            .map(|n| line.matches(n).count())
            .sum::<usize>();
        assert!(calls <= 1, "two calls in one C expression: {line}\n{c}");
        if line.contains("bump((&x))") {
            assert!(!line.contains("(x,") && !line.contains(" x,"), "{line}");
        }
        if line.contains("bump((&y))") {
            assert!(!line.contains(", y,") && !line.contains(" y)"), "{line}");
        }
    }
}
