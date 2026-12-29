//! Modular verification and check elimination (#87, #63, #88).
//!
//! - #87: a caller assumes a callee's `@ensures` after the call, and a
//!   `@requires` entry check goes when every call site proves it and the
//!   function can't be entered any other way.
//! - #63: a signed overflow, division-by-zero or negation trap whose
//!   obligation is proven becomes plain C arithmetic.
//! - #88: a bounds check whose index obligation is proven goes.
//!
//! Each removal is shown in the emitted C, next to the cases where the
//! check must stay. The interval tier proves everything here unless a test
//! says otherwise, so these run without Z3. The differential test at the
//! end needs Z3 and a C compiler.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::P10Config;
use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn cfg() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

/// Compile at `level` with discharge on: the C and the report.
fn compile_at(src: &str, level: VerifyLevel) -> (String, DischargeReport) {
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::standard(),
        &cfg(),
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    (c, report)
}

fn compile(src: &str) -> (String, DischargeReport) {
    compile_at(src, VerifyLevel::V2)
}

/// The C definition of the function whose C name is `name`.
fn body<'a>(c: &'a str, name: &str) -> &'a str {
    let start = c
        .lines()
        .scan(0usize, |pos, line| {
            let at = *pos;
            *pos += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, l)| {
            !l.starts_with(' ') && l.contains(&format!(" {}(", name)) && l.trim_end().ends_with('{')
        })
        .map(|(at, _)| at)
        .unwrap_or_else(|| panic!("no definition of {} in\n{}", name, c));
    let rest = &c[start..];
    let end = rest.find("\n}\n").map(|e| e + 3).unwrap_or(rest.len());
    &rest[..end]
}

fn status<'a>(r: &'a DischargeReport, function: &str, kind: ObligationKind) -> &'a Status {
    &r.obligations
        .iter()
        .find(|o| o.function == function && o.kind == kind)
        .unwrap_or_else(|| panic!("no {} obligation in {}", kind.as_str(), function))
        .status
}

fn proven(s: &Status) -> bool {
    matches!(s, Status::Proven { .. })
}

// ---------------------------------------------------------------------
// #87: callee @ensures assumed at call sites
// ---------------------------------------------------------------------

const ABS: &str = r#"
@ensures(result >= 0)
fn abs(x: i32) -> i32 {
    if (x < 0) {
        if (x == (0 - 2147483647)) { return 2147483647; }
        if (x < (0 - 2147483647)) { return 0; }
        return 0 - x;
    }
    return x;
}
"#;

#[test]
fn a_callee_ensures_proves_the_caller() {
    // The issue's example: `abs` proves `result >= 0`, and `g` uses it.
    let src = format!(
        "{}\n@ensures(result >= 0)\nfn g(x: i32) -> i32 {{\n    return abs(x) + 0;\n}}\n\
         fn main() -> i32 {{ return g(3) - 3; }}\n",
        ABS
    );
    let (c, r) = compile(&src);
    assert!(proven(status(&r, "abs", ObligationKind::Ensures)));
    assert!(
        proven(status(&r, "g", ObligationKind::Ensures)),
        "{:?}",
        r.to_json()
    );
    let g = body(&c, "g");
    assert!(!g.contains("@ensures"), "{}", g);
    // `abs(x) + 0` can't overflow once `abs(x) >= 0` is known.
    assert!(!g.contains("__builtin_add_overflow"), "{}", g);
    // The report says what was assumed, and why it holds.
    let json = r.to_json();
    assert!(
        json.contains(r#""assumes": [{"callee": "abs", "ensures": 0, "holds_by": "proof"}]"#),
        "{}",
        json
    );
}

#[test]
fn a_callee_that_changes_its_parameter_is_not_assumed() {
    // `h`'s clause reads `x` at the `return`, after the body changed it,
    // so it says nothing about the argument: assuming it with `x := a`
    // would "prove" `k`, which is false for a = 200.
    let src = r#"
@ensures(result > x)
fn h(x: i32) -> i32 {
    if ((x > 100) || (x < 0)) { x = 0; }
    return x + 1;
}
@ensures(result > a)
fn k(a: i32) -> i32 {
    return h(a);
}
fn main() -> i32 { return k(1) - 2; }
"#;
    let (c, r) = compile(src);
    assert!(!proven(status(&r, "k", ObligationKind::Ensures)));
    assert!(body(&c, "k").contains("@ensures(result > a)"));
}

#[test]
fn a_void_callee_is_not_assumed() {
    // Falling off the end of a void function runs no @ensures check.
    let src = r#"
@ensures(x > 0)
fn v(x: i32) -> void {
    discard(x);
}
@ensures(result > 0)
fn k(a: i32) -> i32 {
    v(a);
    return a;
}
fn main() -> i32 { return k(1) - 1; }
"#;
    let (_, r) = compile(src);
    assert!(!proven(status(&r, "k", ObligationKind::Ensures)));
}

#[test]
fn an_unchecked_v0_callee_is_not_assumed() {
    // At V0 `abs` checks nothing, so its @ensures can't be relied on, even
    // by a caller that raises its own level.
    let src = format!(
        "{}\n@verify(V2)\n@ensures(result >= 0)\nfn g(x: i32) -> i32 {{\n    return abs(x);\n}}\n\
         fn main() -> i32 {{ return g(3) - 3; }}\n",
        ABS
    );
    let (_, r) = compile_at(&src, VerifyLevel::V0);
    assert!(!proven(status(&r, "g", ObligationKind::Ensures)));
    // At V1 it is checked at every return of `abs`, so it is assumed.
    let (_, r) = compile_at(&src, VerifyLevel::V1);
    assert!(proven(status(&r, "g", ObligationKind::Ensures)));
}

#[test]
fn a_disproved_callee_ensures_keeps_its_check() {
    // `bad`'s @ensures is false for x = 0. Its check stays, so a caller
    // that relies on it never continues past a violation: the program
    // stops in `bad`.
    let src = r#"
@ensures(result > 0)
fn bad(x: i32) -> i32 {
    if (x > 1000) { return 1; }
    if (x < 0) { return 1; }
    return x;
}
@ensures(result > 0)
fn k(a: i32) -> i32 {
    return bad(a);
}
fn main() -> i32 {
    return k(cli::flag_int(cstr("x"), 5)) - 5;
}
"#;
    let (c, r) = compile(src);
    let bad_status = status(&r, "bad", ObligationKind::Ensures);
    assert!(
        !proven(bad_status),
        "bad's @ensures must not be proven: {:?}",
        bad_status
    );
    assert!(body(&c, "bad").contains("@ensures(result > 0)"));
    // `k`'s own clause follows from `bad`'s, which holds whenever `bad`
    // returns.
    assert!(proven(status(&r, "k", ObligationKind::Ensures)));
    if let Some((bin, _)) = build(&c, "disproved") {
        let out = Command::new(&bin).arg("--x=0").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success());
        assert!(err.contains("@ensures(result > 0) in bad"), "{}", err);
    }
}

#[test]
fn a_recursive_call_assumes_the_function_s_own_ensures() {
    let src = r#"
@requires((n >= 0) && (n <= 1000))
@ensures(result >= 0)
fn total(n: i32) -> i32 {
    if (n == 0) { return 0; }
    return n + total(n - 1);
}
fn main() -> i32 { return total(3) - 6; }
"#;
    let (_, r) = compile(src);
    assert!(proven(status(&r, "total", ObligationKind::Ensures)));
}

// ---------------------------------------------------------------------
// #87: entry checks proven at every call site
// ---------------------------------------------------------------------

const POSITIVE: &str = r#"
@requires(x > 0)
fn half(x: i32) -> i32 {
    return x / 2;
}
"#;

#[test]
fn an_entry_check_proven_at_every_call_site_is_removed() {
    let src = format!(
        "{}\nfn caller(y: i32) -> i32 {{\n    if (y > 0) {{\n        return half(y);\n    }}\n    \
         return half(7);\n}}\nfn main() -> i32 {{ return caller(4) - 2; }}\n",
        POSITIVE
    );
    let (c, r) = compile(&src);
    assert!(r.entry_check_removed("half", 0), "{}", r.to_json());
    assert!(
        !body(&c, "half").contains("@requires"),
        "{}",
        body(&c, "half")
    );
    assert!(r.to_json().contains(r#""proven_at_call_sites": true"#));

    // One unproven call site restores it.
    let unproven = format!(
        "{}\nfn caller(y: i32) -> i32 {{\n    if (y > 0) {{\n        return half(y);\n    }}\n    \
         return half(y);\n}}\nfn main() -> i32 {{ return caller(4) - 2; }}\n",
        POSITIVE
    );
    let (c, r) = compile(&unproven);
    assert!(!r.entry_check_removed("half", 0));
    assert!(body(&c, "half").contains("@requires(x > 0)"));
}

/// `half` called once, proven, from `main`, plus `extra`. (`main`
/// returns `half(4)` alone: `half(4) - 2` would leave an overflow check
/// V3 can't prove, `half` having no `@ensures`.)
fn with_extra(extra: &str) -> String {
    format!(
        "{}\n{}\nfn main() -> i32 {{ return half(4); }}\n",
        POSITIVE, extra
    )
}

/// Does `half` keep its entry check?
fn half_keeps_check(src: &str, level: VerifyLevel, header: bool) -> bool {
    let (c, _, r) = fastc::compile_verified(
        src,
        "t.fc",
        header,
        P10Config::standard(),
        &cfg(),
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    let kept = body(&c, "half").contains("@requires(x > 0)");
    assert_eq!(
        kept,
        !r.entry_check_removed("half", 0),
        "report and C agree"
    );
    kept
}

#[test]
fn entry_checks_stay_when_the_function_can_be_entered_otherwise() {
    // Baseline: removed.
    assert!(!half_keeps_check(&with_extra(""), VerifyLevel::V2, false));
    // Used as a value: a function pointer can reach it with anything.
    let as_value = with_extra(
        "fn apply(f: fn(i32) -> i32, v: i32) -> i32 { return f(v); }\n\
         fn use_ptr() -> i32 { return apply(half, 0); }",
    );
    assert!(half_keeps_check(&as_value, VerifyLevel::V2, false));
    // A C header makes every function callable from C.
    assert!(half_keeps_check(&with_extra(""), VerifyLevel::V2, true));
    // V1 trusts no proof; V3 removes it like V2.
    assert!(half_keeps_check(&with_extra(""), VerifyLevel::V1, false));
    assert!(!half_keeps_check(&with_extra(""), VerifyLevel::V3, false));
}

#[test]
fn only_sound_call_site_proofs_remove_an_entry_check() {
    // A call in an `unsafe` block: the syntactic tier sees `5 > 0`, but
    // VIR doesn't model the block, so the proof doesn't count.
    let in_unsafe = with_extra("fn u() -> i32 { unsafe { return half(5); } }");
    assert!(half_keeps_check(&in_unsafe, VerifyLevel::V2, false));
    // A call in a `for` loop. Before #169 the call-site walker skipped
    // it (so the check stayed); now it gets its obligation like any
    // call: proven from the loop's bounds, the check goes ...
    let in_for = |start: i32| {
        with_extra(&format!(
            "fn l() -> i32 {{\n    let s: i32 = 0;\n    \
             for (let i: i32 = {}; i < 3; i = i + 1) {{\n        s = half(i);\n    }}\n    \
             return s;\n}}",
            start
        ))
    };
    assert!(!half_keeps_check(&in_for(1), VerifyLevel::V2, false));
    // ... and when the loop can pass 0, it stays.
    assert!(half_keeps_check(&in_for(0), VerifyLevel::V2, false));
    // A call in a `switch` case the walker used to skip, with an argument
    // nothing bounds: the check stays.
    let in_switch = with_extra(
        "fn w(n: i32) -> i32 {\n    switch (n) {\n        case 1: {\n            return half(n - 1);\n        }\n        \
         default: {\n        }\n    }\n    return 0;\n}",
    );
    assert!(half_keeps_check(&in_switch, VerifyLevel::V2, false));
}

#[test]
fn a_call_site_in_a_v1_caller_does_not_count() {
    // `half` runs at V2, but its only caller, `main`, runs at V1, whose
    // proofs are trusted for nothing.
    let src = format!(
        "@verify(V2)\n{}\nfn main() -> i32 {{ return half(4) - 2; }}\n",
        POSITIVE.trim_start()
    );
    assert!(!half_keeps_check(&src, VerifyLevel::V2, false));
    assert!(half_keeps_check(&src, VerifyLevel::V1, false));
}

// ---------------------------------------------------------------------
// #63: overflow, division and negation traps
// ---------------------------------------------------------------------

#[test]
fn proven_arithmetic_is_plain_c() {
    let src = r#"
@requires((x >= 0) && (x <= 1000))
fn inc(x: i32) -> i32 {
    return (x * 3) + 1;
}
fn ratio(n: i32, d: i32) -> i32 {
    if ((d > 0) && (n > 0)) {
        return n / d;
    }
    return 0;
}
fn flip(x: i32) -> i32 {
    if (x > 0) {
        return -x;
    }
    return 0;
}
fn main() -> i32 { return (inc(1) + ratio(4, 2)) + flip(1); }
"#;
    let (c, r) = compile(src);
    let inc = body(&c, "inc");
    assert!(!inc.contains("__builtin_"), "{}", inc);
    assert!(inc.contains("(x * 3)) + 1)"), "{}", inc);
    let ratio = body(&c, "ratio");
    assert!(!ratio.contains("== 0)"), "{}", ratio);
    let flip = body(&c, "flip");
    assert!(!flip.contains("__builtin_sub_overflow"), "{}", flip);
    // discharge.json lists the removed checks.
    let json = r.to_json();
    for kind in ["overflow", "div_by_zero"] {
        assert!(
            json.contains(&format!(r#""kind": "{}", "status": "proven""#, kind)),
            "{}",
            json
        );
    }
    assert!(json.contains(r#""check_removed": true"#));
}

/// Signed division traps on `MIN / -1` as well as on a zero divisor
/// (#149), at every width. A proof of the division's obligation covers
/// both, so it needs both ruled out.
#[test]
fn signed_division_checks_go_only_when_neither_can_fail() {
    let src = r#"
@requires(d != 0)
fn nonzero(n: i8, d: i8) -> i8 {
    return n / d;
}
@requires(d > 0)
fn positive(n: i8, d: i8) -> i8 {
    return n % d;
}
@requires(d != 0)
fn unsigned_div(n: u8, d: u8) -> u8 {
    return n / d;
}
fn main() -> i32 { return 0; }
"#;
    let (c, r) = compile(src);
    let div_proven = |f: &str| {
        r.checks
            .iter()
            .any(|o| o.function == f && o.kind == ObligationKind::DivByZero && proven(&o.status))
    };
    assert!(!div_proven("nonzero"));
    let nonzero = body(&c, "nonzero");
    assert!(nonzero.contains("if (d == 0) {"), "{}", nonzero);
    assert!(nonzero.contains("INT8_MIN"), "{}", nonzero);
    assert!(nonzero.contains("((int8_t)(n / d))"), "{}", nonzero);
    assert!(div_proven("positive"));
    assert!(
        !body(&c, "positive").contains("fc_trap"),
        "{}",
        body(&c, "positive")
    );
    assert!(div_proven("unsigned_div"));
    assert!(
        !body(&c, "unsigned_div").contains("fc_trap"),
        "{}",
        body(&c, "unsigned_div")
    );
}

#[test]
fn unproven_arithmetic_keeps_its_trap() {
    let src = r#"
fn inc(x: i32) -> i32 {
    return x + 1;
}
fn ratio(n: i32, d: i32) -> i32 {
    return n / d;
}
fn flip(x: i32) -> i32 {
    return -x;
}
fn loop_sum(n: i32) -> i32 {
    let s: i32 = 0;
    let i: i32 = 0;
    while (i < n) {
        s = s + 1;
        i = i + 1;
    }
    return s;
}
fn guarded_rhs(x: i32) -> bool {
    return (x > 0) && ((x + 1) > 0);
}
fn main() -> i32 { return inc(1) - 2; }
"#;
    let (c, _) = compile(src);
    assert!(body(&c, "inc").contains("__builtin_add_overflow"));
    assert!(body(&c, "ratio").contains("if (d == 0) {"));
    assert!(
        body(&c, "ratio").contains("if ((n == INT32_MIN) && (d == (-1))) {"),
        "{}",
        body(&c, "ratio")
    );
    assert!(body(&c, "flip").contains("__builtin_sub_overflow"));
    // `s` grows without bound (the loop's counter `i` doesn't, #94).
    assert!(body(&c, "loop_sum").contains("__builtin_add_overflow"));
    // The right side of `&&` runs only when the left side holds (since
    // 1.6 it is checked there): `x > 0` doesn't keep `x + 1` from
    // overflowing.
    assert!(body(&c, "guarded_rhs").contains("__builtin_add_overflow"));
}

/// Since 1.6 the right side of `&&` / `||` is checked where it runs, under
/// the left side: `(x < 100) && ((x + 1) > 0)` can't overflow, so its check
/// goes; the C runs the right side only when the left one holds (#56).
#[test]
fn a_check_guarded_by_the_left_of_and_is_removed() {
    let src = r#"
fn guarded(x: i32) -> bool {
    return (x < 100) && ((x + 1) > 0);
}
fn either(x: i32) -> bool {
    return (x >= 100) || ((x + 1) > 0);
}
fn main() -> i32 { return 0; }
"#;
    let (c, _) = compile(src);
    for f in ["guarded", "either"] {
        assert!(
            !body(&c, f).contains("__builtin_add_overflow"),
            "{}",
            body(&c, f)
        );
    }
}

#[test]
fn checks_stay_at_v1_v0_and_without_discharge() {
    let src = r#"
@requires((x >= 0) && (x <= 1000))
fn inc(x: i32) -> i32 {
    return x + 1;
}
fn main() -> i32 { return inc(1) - 2; }
"#;
    assert!(!body(&compile(src).0, "inc").contains("__builtin_add_overflow"));
    for level in [VerifyLevel::V0, VerifyLevel::V1] {
        let (c, r) = compile_at(src, level);
        assert!(
            body(&c, "inc").contains("__builtin_add_overflow"),
            "{}",
            level
        );
        assert!(r.checks.is_empty());
    }
    let (c, _, r) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::standard(),
        &DischargeConfig::default(),
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap();
    assert!(body(&c, "inc").contains("__builtin_add_overflow"));
    assert!(r.checks.is_empty());
}

#[test]
fn checks_in_contract_clauses_always_stay() {
    // The clause's own `x + 1` is checked whenever the clause is.
    let src = r#"
@requires((x + 1) > 0)
fn f(x: i32) -> i32 {
    return x;
}
fn main() -> i32 { return f(cli::flag_int(cstr("x"), 0)); }
"#;
    let (c, _) = compile(src);
    assert!(body(&c, "f").contains("__builtin_add_overflow"));
}

// ---------------------------------------------------------------------
// #88: bounds checks
// ---------------------------------------------------------------------

#[test]
fn cast_literal_array_index_keeps_a_nonconstant_guard_without_discharge() {
    let src = r#"
fn get(a: arr(i32, 4)) -> i32 { return at(a, cast(usize, 3)); }
fn main() -> i32 { return 0; }
"#;
    let c = fastc::compile(src, "literal.fc").unwrap();
    let get = body(&c, "get");
    // MSVC /W4 /WX rejects an `if` comparing two literals (C4127).
    let guard = get.lines().find(|l| l.contains(">= 4")).unwrap();
    assert!(guard.contains("__tmp"), "{get}");
    assert!(get.contains("fc_trap"), "{get}");
}

#[test]
fn proven_index_reads_have_no_bounds_check() {
    let src = r#"
fn byte(i: i32) -> i32 {
    let s: slice(u8) = bytes("abcd");
    if ((i >= 0) && (i < 4)) {
        return cast(i32, at(s, cast(usize, i)));
    }
    return 0;
}
fn get(a: arr(i32, 4), i: i32) -> i32 {
    if ((i >= 0) && (i < 4)) {
        return at(a, cast(usize, i));
    }
    return 0;
}
fn main() -> i32 { return byte(1) - 98; }
"#;
    let (c, r) = compile(src);
    assert!(
        !body(&c, "byte").contains("fc_trap"),
        "{}",
        body(&c, "byte")
    );
    assert!(!body(&c, "get").contains("fc_trap"), "{}", body(&c, "get"));
    assert!(
        r.to_json()
            .contains(r#""kind": "bounds", "status": "proven""#)
    );
}

#[test]
fn unproven_index_reads_keep_their_bounds_check() {
    let src = r#"
fn byte_unguarded(i: i32) -> i32 {
    let s: slice(u8) = bytes("abcd");
    return cast(i32, at(s, cast(usize, i)));
}
fn byte_off_by_one(i: i32) -> i32 {
    let s: slice(u8) = bytes("abcd");
    if ((i >= 0) && (i <= 4)) {
        return cast(i32, at(s, cast(usize, i)));
    }
    return 0;
}
fn from_param(s: slice(u8), i: i32) -> i32 {
    if ((i >= 0) && (i < 4)) {
        return cast(i32, at(s, cast(usize, i)));
    }
    return 0;
}
fn get(a: arr(i32, 4), i: i32) -> i32 {
    return at(a, cast(usize, i));
}
fn signed_index(s: slice(u8), i: i32) -> u8 {
    return at(s, i);
}
fn main() -> i32 { return byte_unguarded(1) - 98; }
"#;
    let (c, _) = compile(src);
    for f in ["byte_unguarded", "byte_off_by_one", "from_param"] {
        assert!(body(&c, f).contains("s.len) {"), "{}", body(&c, f));
    }
    // Arrays are bounds-checked too (they were not before 1.3).
    assert!(body(&c, "get").contains(">= 4) {"), "{}", body(&c, "get"));
    // A negative signed index is out of bounds whatever the length.
    assert!(
        body(&c, "signed_index").contains("(i < 0) || (((uint64_t)i) >= s.len)"),
        "{}",
        body(&c, "signed_index")
    );
}

// ---------------------------------------------------------------------
// #155, #88: slice lengths; #158: indexing through `ref(arr)`
// ---------------------------------------------------------------------

#[test]
fn slice_lengths_prove_bounds_checks() {
    let src = r#"
@requires(i < s.len)
fn get(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}
fn guarded(s: slice(i32), i: usize) -> i32 {
    if (i < s.len) {
        return at(s, i);
    }
    return 0;
}
fn last(s: slice(i32)) -> i32 {
    if (s.len > cast(usize, 0)) {
        return at(s, s.len - cast(usize, 1));
    }
    return 0;
}
fn fill(s: slice(u8), v: u8) -> void {
    for (let k: usize = cast(usize, 0); k < s.len; k = k + cast(usize, 1)) {
        at(s, k) = v;
    }
}
fn copied(s: slice(u8), i: usize) -> u8 {
    let t: slice(u8) = s;
    if (i < t.len) {
        return at(s, i);
    }
    return cast(u8, 0);
}
const HELLO: slice(u8) = bytes("hello");
fn from_const(i: usize) -> u8 {
    if (i < HELLO.len) {
        return at(HELLO, i);
    }
    return cast(u8, 0);
}
fn caller(s: slice(u8)) -> u8 {
    if (s.len > cast(usize, 2)) {
        return get(s, cast(usize, 2));
    }
    return get(bytes("abc"), cast(usize, 1));
}
fn main() -> i32 { return cast(i32, caller(bytes("xyz"))) - 122; }
"#;
    let (c, r) = compile(src);
    for f in [
        "get",
        "guarded",
        "last",
        "fill",
        "copied",
        "from_const",
        "caller",
    ] {
        assert!(!body(&c, f).contains("fc_trap"), "{}", body(&c, f));
    }
    // Every call proves `get`'s precondition, so its entry check goes too.
    assert!(
        !body(&c, "get").contains("fc_contract_fail"),
        "{}",
        body(&c, "get")
    );
    let removed = r
        .checks
        .iter()
        .filter(|o| o.kind == ObligationKind::Bounds && proven(&o.status))
        .count();
    assert_eq!(removed, 6, "{}", r.to_json());
}

#[test]
fn unproven_slice_indexes_keep_their_bounds_check() {
    let src = r#"
fn off_by_one(s: slice(u8), i: usize) -> u8 {
    if (i <= s.len) {
        return at(s, i);
    }
    return cast(u8, 0);
}
fn other_slice(s: slice(u8), t: slice(u8), i: usize) -> u8 {
    if (i < t.len) {
        return at(s, i);
    }
    return cast(u8, 0);
}
fn reassigned(s: slice(u8), t: slice(u8), i: usize) -> u8 {
    let u: slice(u8) = s;
    if (i < u.len) {
        u = t;
        return at(u, i);
    }
    return cast(u8, 0);
}
fn through_ref(p: ref(slice(u8)), i: usize) -> u8 {
    if (i < p.len) {
        return at(deref(p), i);
    }
    return cast(u8, 0);
}
fn main() -> i32 { return 0; }
"#;
    let (c, _) = compile(src);
    for f in ["off_by_one", "other_slice", "reassigned", "through_ref"] {
        assert!(body(&c, f).contains("fc_trap"), "{}", body(&c, f));
    }
}

#[test]
fn indexing_through_a_reference_to_an_array_is_proven() {
    let src = r#"
const N: usize = 4;
fn get_at(a: ref(arr(i32, 4)), i: usize) -> i32 {
    if (i < cast(usize, 4)) {
        return at(deref(a), i);
    }
    return 0;
}
fn put_at(a: mref(arr(i32, N)), i: usize, v: i32) -> void {
    if (i < N) {
        at(deref(a), i) = v;
    }
}
fn swap(a: mref(arr(i32, 4)), i: usize, j: usize) -> void {
    if ((i < cast(usize, 4)) && (j < cast(usize, 4))) {
        let t: i32 = at(deref(a), i);
        at(deref(a), i) = at(deref(a), j);
        at(deref(a), j) = t;
    }
}
fn main() -> i32 { return 0; }
"#;
    let (c, _) = compile(src);
    for f in ["get_at", "put_at", "swap"] {
        assert!(!body(&c, f).contains("fc_trap"), "{}", body(&c, f));
    }
}

// ---------------------------------------------------------------------
// #163: shifts
// ---------------------------------------------------------------------

#[test]
fn proven_shifts_have_no_check() {
    let src = r#"
fn shl(x: u32, n: u32) -> u32 {
    if (n < cast(u32, 32)) {
        return x << n;
    }
    return cast(u32, 0);
}
fn shr(x: i64, n: i64) -> i64 {
    if ((n >= cast(i64, 0)) && (n < cast(i64, 64))) {
        return x >> n;
    }
    return cast(i64, 0);
}
fn small(x: i32, n: i32) -> i32 {
    if (((x >= -1000) && (x <= 1000)) && ((n >= 0) && (n < 8))) {
        return x << n;
    }
    return 0;
}
fn bytes_of(x: u16) -> u8 {
    return cast(u8, (x >> cast(u16, 8)) & cast(u16, 255));
}
fn main() -> i32 { return small(3, 2) - 12; }
"#;
    let (c, r) = compile(src);
    for f in ["shl", "shr", "small", "bytes_of"] {
        assert!(!body(&c, f).contains("fc_trap"), "{}", body(&c, f));
    }
    assert!(
        r.to_json()
            .contains(r#""kind": "shift", "status": "proven""#),
        "{}",
        r.to_json()
    );
}

#[test]
fn unproven_shifts_keep_their_check() {
    let src = r#"
fn count(x: u32, n: u32) -> u32 {
    if (n <= cast(u32, 32)) {
        return x << n;
    }
    return cast(u32, 0);
}
fn overflow(x: i32, n: i32) -> i32 {
    if ((n >= 0) && (n < 8)) {
        return x << n;
    }
    return 0;
}
fn wide(x: usize, n: usize) -> usize {
    if (n < cast(usize, 64)) {
        return x << n;
    }
    return cast(usize, 0);
}
fn main() -> i32 { return 0; }
"#;
    let (c, _) = compile(src);
    for f in ["count", "overflow"] {
        assert!(body(&c, f).contains("fc_trap"), "{}", body(&c, f));
    }
    // 64 is past the width of a 32-bit `usize`.
    assert!(body(&c, "wide").contains("fc_trap"), "{}", body(&c, "wide"));
}

// ---------------------------------------------------------------------
// Runtime: differential check that removal changes no behaviour
// ---------------------------------------------------------------------

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf()
}

fn c_compiler() -> Option<String> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    Command::new(&cc)
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| cc)
}

/// Compile C to a binary in a fresh directory, with `-Werror`, and with
/// UBSan when the compiler has it (a wrongly removed overflow check then
/// fails loudly even when the wrapped value happens to be harmless).
fn build(c: &str, name: &str) -> Option<(PathBuf, tempfile::TempDir)> {
    let cc = c_compiler()?;
    if cfg!(windows) {
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let c_path = dir.path().join(format!("{}.c", name));
    let bin = dir.path().join(name);
    std::fs::write(&c_path, c).unwrap();
    let base = |extra: &[&str]| {
        Command::new(&cc)
            .args(["-std=c11", "-Wall", "-Werror", "-I"])
            .arg(workspace_root().join("runtime"))
            .args(extra)
            .arg(&c_path)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap()
    };
    let ub = ["-fsanitize=undefined", "-fno-sanitize-recover=undefined"];
    let out = base(&ub);
    let out = if out.status.success() { out } else { base(&[]) };
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some((bin, dir))
}

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
}

fn lit(n: i64) -> String {
    if n < 0 {
        format!("(0 - {})", -n)
    } else {
        n.to_string()
    }
}

/// A program whose checks are partly provable: callee @ensures chains,
/// preconditions proven (or not) at their call sites, guarded and
/// unguarded arithmetic, division and negation, byte-literal indexing
/// (sometimes off by one), and a loop with invariants. `main` runs one
/// of them on `--x` and `--y` and prints the result.
fn program(r: &mut Rng) -> String {
    let b = r.int(1, 2000);
    let m = r.int(-50, 50);
    let lo = r.int(-100, 0);
    let hi = r.int(1, 100);
    let word: String = (0..r.int(1, 8))
        .map(|_| (b'a' + r.below(26) as u8) as char)
        .collect();
    let len = word.len() as i64;
    // Sometimes off by one, so the bounds check must stay.
    let upper = if r.below(3) == 0 { len } else { len - 1 };
    let k = r.int(0, 9);
    let mut s = String::new();
    s.push_str(&format!(
        "@ensures((result >= 0) && (result <= {b}))\n\
         fn clampb(v: i32) -> i32 {{\n    if (v < 0) {{ return 0; }}\n    \
         if (v > {b}) {{ return {b}; }}\n    return v;\n}}\n\n"
    ));
    s.push_str(&format!(
        "fn scaled(x: i32) -> i32 {{\n    let a: i32 = clampb(x);\n    return (a * {}) - {};\n}}\n\n",
        lit(m),
        lit(r.int(-100, 100))
    ));
    s.push_str(&format!(
        "@requires(((d >= {lo}) && (d <= {hi})) && (d != 0))\nfn quot(n: i32, d: i32) -> i32 {{\n    \
         if (n < (0 - 2147483647)) {{ return 0; }}\n    return n / d;\n}}\n\n",
        lo = lit(lo),
        hi = hi
    ));
    // A caller proving `quot`'s precondition, or (sometimes) not.
    let guard = if r.below(4) == 0 {
        "y != 0".to_string()
    } else {
        format!("((y >= {}) && (y <= {})) && (y != 0)", lit(lo), hi)
    };
    s.push_str(&format!(
        "fn divide(x: i32, y: i32) -> i32 {{\n    if ({}) {{\n        return quot(x, y);\n    }}\n    \
         return quot(x, {});\n}}\n\n",
        guard, hi
    ));
    s.push_str(&format!(
        "fn negate(x: i32) -> i32 {{\n    if (x > {}) {{ return -x; }}\n    return x - {};\n}}\n\n",
        lit(r.int(-5, 5)),
        r.int(0, 3)
    ));
    s.push_str(&format!(
        "fn pick(i: i32) -> i32 {{\n    let w: slice(u8) = bytes(\"{word}\");\n    \
         if ((i >= 0) && (i <= {upper})) {{\n        return cast(i32, at(w, cast(usize, i)));\n    }}\n    \
         return 0 - 1;\n}}\n\n"
    ));
    s.push_str(&format!(
        "fn sum(n: i32) -> i32 {{\n    if ((n < 0) || (n > 1000)) {{ return 0; }}\n    \
         let acc: i32 = 0;\n    let i: i32 = 0;\n    \
         @invariant((i >= 0) && (i <= n))\n    @invariant((acc >= 0) && (acc <= (i * {k})))\n    \
         while (i < n) {{\n        acc = acc + {k};\n        i = i + 1;\n    }}\n    return acc;\n}}\n\n"
    ));
    s.push_str(
        "fn main() -> i32 {\n    let x: i32 = cli::flag_int(cstr(\"x\"), 0);\n    \
         let y: i32 = cli::flag_int(cstr(\"y\"), 0);\n    \
         let which: i32 = cli::flag_int(cstr(\"f\"), 0);\n    let out: i32 = 0;\n    \
         if (which == 0) { out = scaled(x); }\n    \
         if (which == 1) { out = divide(x, y); }\n    \
         if (which == 2) { out = negate(x); }\n    \
         if (which == 3) { out = pick(x); }\n    \
         if (which == 4) { out = sum(x); }\n    \
         io::print_int(out);\n    return 0;\n}\n",
    );
    s
}

/// Run `bin` and capture everything observable.
fn observe(bin: &Path, args: &[String]) -> (Option<i32>, String, String) {
    let out = Command::new(bin).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn removed_checks_change_no_behaviour() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    if c_compiler().is_none() || cfg!(windows) {
        eprintln!("skipping: no C compiler");
        return;
    }
    let programs: usize = std::env::var("FASTC_DIFF_PROGRAMS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);
    let mut rng = Rng(0x0dd5_eed5_1234_0063);
    let (mut removed, mut entries, mut runs) = (0usize, 0usize, 0usize);
    let mut failures = Vec::new();
    for p in 0..programs {
        let src = program(&mut rng);
        // V2 removes what is proven; V1 keeps every check.
        let (c2, r2) = compile_at(&src, VerifyLevel::V2);
        let (c1, r1) = compile_at(&src, VerifyLevel::V1);
        assert!(r1.checks.is_empty() && r1.entry_checks_removed.is_empty());
        removed += r2.check_counts().0;
        entries += r2.entry_checks_removed.len();
        let (b2, _d2) = build(&c2, &format!("v2_{}", p)).unwrap();
        let (b1, _d1) = build(&c1, &format!("v1_{}", p)).unwrap();
        let mut xs: Vec<i64> = vec![
            i32::MIN as i64,
            -(i32::MAX as i64),
            -2001,
            -101,
            -1,
            0,
            1,
            3,
            7,
            999,
            1000,
            2001,
            i32::MAX as i64,
        ];
        for _ in 0..8 {
            xs.push(rng.int(-3000, 3000));
        }
        let ys = [-(i32::MAX as i64), -100, -1, 0, 1, 2, 100, i32::MAX as i64];
        for f in 0..5 {
            for &x in &xs {
                // Only `divide` (f = 1) reads `y`.
                let y_values: &[i64] = if f == 1 { &ys } else { &[0] };
                for &y in y_values {
                    runs += 1;
                    let args = vec![
                        format!("--x={}", x),
                        format!("--y={}", y),
                        format!("--f={}", f),
                    ];
                    let a = observe(&b1, &args);
                    let b = observe(&b2, &args);
                    if a != b {
                        failures.push(format!(
                            "program {}: f={} x={} y={}: V1 {:?} vs V2 {:?}\n{}",
                            p, f, x, y, a, b, src
                        ));
                    }
                }
            }
        }
    }
    eprintln!(
        "check elimination: {} programs, {} checks removed, {} entry checks removed, {} runs",
        programs, removed, entries, runs
    );
    assert!(removed > programs, "the generator proves too little");
    assert!(entries > 0, "no entry check was ever removed");
    assert!(failures.is_empty(), "{}", failures.join("\n---\n"));
}

/// The generator's programs all compile (no Z3 or C compiler needed).
#[test]
fn generated_programs_compile() {
    let mut rng = Rng(11);
    for _ in 0..10 {
        let src = program(&mut rng);
        fastc::compile(&src, "gen.fc").unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    }
}

/// A division by a constant divisor (a literal, negated, parenthesised or
/// `cast` to a type that holds it) needs no zero check, and no `MIN / -1`
/// check unless the constant is -1. Decided in lowering, so it holds at V0
/// and in the prelude, which is never discharged (`str::push_u64` divides
/// by `cast(u64, 10)` and has no division check in its C).
#[test]
fn constant_divisors_need_no_runtime_check() {
    let src = r#"
fn by_ten(x: u64) -> u64 { return (x / cast(u64, 10)); }
fn rem_neg(x: i32) -> i32 { return (x % (-3)); }
fn by_lit(x: i64) -> i64 { return (x / cast(i64, 7)); }
fn by_minus_one(x: i32) -> i32 { return (x / (-1)); }
fn by_var(x: u64, y: u64) -> u64 { return (x / y); }
fn wraps_to_zero(x: u32) -> u32 { return (x / cast(u32, cast(u8, 256))); }
fn too_wide(x: u8) -> u8 { return (x / cast(u8, 256)); }
fn main() -> i32 {
    let s: Str = str::make();
    str::push_u64(addrm(s), cast(u64, 5));
    str::dispose(addrm(s));
    return cast(i32, by_ten(cast(u64, 0)));
}
"#;
    let (c, _) = compile_at(src, VerifyLevel::V0);
    for f in ["by_ten", "rem_neg", "by_lit"] {
        assert!(
            !body(&c, f).contains("fc_trap"),
            "{f} kept a check:\n{}",
            body(&c, f)
        );
    }
    // Its digit and index arithmetic is checked since 1.6 (RFC 0033): every
    // trap left is an overflow check, none a division's.
    let push = body(&c, "str__push_u64");
    assert_eq!(
        push.matches("fc_trap").count(),
        push.matches("__builtin_").count(),
        "str__push_u64 kept a division check:\n{}",
        push
    );
    for f in ["by_minus_one", "by_var", "wraps_to_zero", "too_wide"] {
        assert!(
            body(&c, f).contains("fc_trap"),
            "{f} lost its check:\n{}",
            body(&c, f)
        );
    }
}
