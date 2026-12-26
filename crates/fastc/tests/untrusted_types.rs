//! Untrusted and validated types (#314, RFC 0025).
//!
//! `untrusted(T)` is the type of data a peer controls. Outside a
//! `@validator` it can only be copied, measured (`.len`), projected (a
//! field or element is untrusted too) and passed where `untrusted(...)` is
//! expected. Every other use is a compile error that names the
//! validators which accept the value. These tests try each path from
//! peer bytes to a decision (operators, conditions, indexes, casts, calls,
//! generics, structs, closures, method receivers, function pointers,
//! mutable references, FFI) and check that it is refused, that the
//! allowed operations compile to the same C as the plain type, and that
//! the escape hatch is reported.

mod common;

use std::path::Path;
use std::process::{Command, Output, Stdio};

const PRELUDE: &str = r#"
enum DecodeError { Short, Range, }

const MAX_TABS: u32 = 64;

/// A tab id from a renderer's message: its first byte, below MAX_TABS.
@validator
@ensures(unwrap_or(result, cast(u32, 0)) < MAX_TABS)
fn parse_tab_id(msg: untrusted(ref(Str))) -> res(u32, DecodeError) {
    if (str::byte_count(msg) < 1) {
        return err(DecodeError_Short);
    }
    let id: u32 = cast(u32, str::byte_at(msg, 0));
    if (id >= MAX_TABS) {
        return err(DecodeError_Range);
    }
    return ok(id);
}
"#;

fn with_prelude(src: &str) -> String {
    format!("{}\n{}", PRELUDE, src)
}

fn rejected(src: &str) -> String {
    let src = with_prelude(src);
    match fastc::compile(&src, "untrusted_test.fc") {
        Ok(_) => panic!("expected fastc to reject:\n{}", src),
        Err(e) => render(&e),
    }
}

fn accepted(src: &str) -> String {
    let src = with_prelude(src);
    fastc::compile(&src, "untrusted_test.fc")
        .unwrap_or_else(|e| panic!("fastc rejected:\n{}\n{}", src, render(&e)))
}

/// Every message of an error, with its help.
fn render(e: &fastc::diag::CompileError) -> String {
    use miette::Diagnostic;
    let parts: Vec<&fastc::diag::CompileError> = match e {
        fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
        other => vec![other],
    };
    parts
        .iter()
        .map(|e| {
            let help = e.help().map(|h| h.to_string()).unwrap_or_default();
            format!("{}\nhelp: {}", e, help)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Each path from untrusted data to a decision, and what the compiler
/// says about it.
#[test]
fn every_path_from_untrusted_data_to_a_decision_is_refused() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "comparison",
            "fn f(m: untrusted(u32)) -> bool { return m < 3; }",
            "untrusted data used as an operand of `<`: `m` has type `untrusted(u32)`",
        ),
        (
            "equality",
            "fn f(m: untrusted(u32), n: u32) -> bool { return n == m; }",
            "untrusted data used as an operand of `==`",
        ),
        (
            "arithmetic",
            "fn f(m: untrusted(u32)) -> u32 { let x = m; return x + 1; }",
            "untrusted data used as an operand of `+`",
        ),
        (
            "negation",
            "fn f(m: untrusted(bool)) -> bool { return !m; }",
            "untrusted data used as the operand of `!`",
        ),
        (
            "branch",
            "fn f(m: untrusted(bool)) -> u32 { if (m) { return 1; } return 0; }",
            "untrusted data used as a condition",
        ),
        (
            "loop",
            "fn f(m: untrusted(bool)) -> u32 { while (m) { return 1; } return 0; }",
            "untrusted data used as a condition",
        ),
        (
            "switch",
            "fn f(m: untrusted(u32)) -> u32 { switch (m) { case 1: { return 1; } default: { return 0; } } }",
            "untrusted data used as a `switch` value",
        ),
        (
            "if let on an untrusted opt",
            "fn f(m: untrusted(opt(u32))) -> u32 { if let some(v) = m { return 1; } return 0; }",
            "untrusted data used as the value of an `if let`",
        ),
        (
            "is_ok",
            "fn f(m: untrusted(res(u32, DecodeError))) -> bool { return is_ok(m); }",
            "untrusted data used as the operand of `is_ok`",
        ),
        (
            "unwrap_or",
            "fn f(m: untrusted(opt(u32))) -> u32 { return unwrap_or(m, 0); }",
            "untrusted data used as the value of `unwrap_or`",
        ),
        (
            "index",
            "fn f(m: untrusted(usize), a: slice(u8)) -> u8 { return at(a, m); }",
            "untrusted data used as an index",
        ),
        (
            "returned as trusted",
            "fn f(m: untrusted(u32)) -> u32 { return m; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "let as trusted",
            "fn f(m: untrusted(u32)) -> u32 { let x: u32 = m; return x; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "assigned to a trusted local",
            "fn f(m: untrusted(u32)) -> u32 { let x: u32 = 0; x = m; return x; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "passed to a trusted parameter",
            "fn g(x: u32) -> u32 { return x; } fn f(m: untrusted(u32)) -> u32 { return g(m); }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "an allocation size",
            "fn f(m: untrusted(usize)) -> Vec[u8] { return vec::with_capacity(cast(u8, 0), m); }",
            "untrusted data can't be used where `usize` is expected",
        ),
        (
            "an element read as trusted",
            "fn f(m: untrusted(slice(u8))) -> u8 { return at(m, 0); }",
            "untrusted data can't be used where `u8` is expected",
        ),
        (
            "a field of an untrusted struct",
            "struct P { a: u32, } fn f(p: untrusted(P)) -> u32 { return p.a; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "an untrusted field of a trusted struct",
            "struct P { a: u32, b: untrusted(u32), } fn f(p: P) -> u32 { return p.b; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "stored into a trusted struct",
            "struct S { a: u32, } fn f(m: untrusted(u32)) -> u32 { let s = S { a: m }; return s.a; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "through a generic identity",
            "fn id[T](x: T) -> T { return x; } fn f(m: untrusted(u32)) -> untrusted(u32) { return id(m); }",
            "untrusted data passed to the generic function `id` (`T = untrusted(u32)`)",
        ),
        (
            "through a generic container",
            "fn f(m: untrusted(u32)) -> u32 { let v: Vec[untrusted(u32)] = vec::new(m); return 0; }",
            "untrusted data passed to the generic function `vec::new`",
        ),
        (
            "through a generic struct accessor",
            "struct B[T] { v: T, } fn get[T](b: ref(B[T])) -> T { return deref(b).v; } \
             fn f(m: untrusted(u32)) -> u32 { let b: B[untrusted(u32)] = B { v: m }; \
             let x: untrusted(u32) = get(addr(b)); return 0; }",
            "untrusted data passed to the generic function `get`",
        ),
        (
            "a trait method on the receiver",
            "fn f(m: untrusted(u32), n: u32) -> bool { return m.eq(addr(n)); }",
            "untrusted data used as the receiver of `.eq(...)`",
        ),
        (
            "an inherent method on the receiver",
            "struct Msg { a: u32, } impl Msg { fn get(self: ref(Self)) -> u32 { return self.a; } } \
             fn f(m: untrusted(Msg)) -> u32 { return m.get(); }",
            "untrusted data used as the receiver of `.get(...)`",
        ),
        (
            "a closure",
            "fn f(m: untrusted(u32)) -> u32 { let g: fn(untrusted(u32)) -> bool = \
             |x: untrusted(u32)| -> bool { return x < 3; }; discard(g(m)); return 0; }",
            "untrusted data used as an operand of `<`",
        ),
        (
            "a cast",
            "fn f(m: untrusted(u32)) -> u64 { return cast(u64, m); }",
            "untrusted data used as the operand of a cast to `u64`",
        ),
        (
            "a pointer cast in unsafe code",
            "fn f(m: untrusted(u32)) -> u32 { unsafe { let p: raw(u32) = cast(raw(u32), addr(m)); \
             return deref(p); } }",
            "untrusted data used as the operand of a cast to `raw(u32)`",
        ),
        (
            "a reference to it",
            "fn f(m: untrusted(u32)) -> u32 { let r: ref(u32) = addr(m); return deref(r); }",
            "untrusted data can't be used where `ref(u32)` is expected",
        ),
        (
            "wrapped in an opt",
            "fn f(m: untrusted(u32)) -> opt(u32) { return some(m); }",
            "untrusted data can't be used where `opt(u32)` is expected",
        ),
        (
            "an out-parameter",
            "fn fill(out: mref(u32), m: untrusted(u32)) -> void { deref(out) = m; }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "a function pointer that reads it as trusted",
            "fn h(x: u32) -> u32 { return x; } fn f(m: untrusted(u32)) -> untrusted(u32) { \
             let g: fn(untrusted(u32)) -> u32 = h; return g(m); }",
            "untrusted data can't be used where `fn(untrusted(u32)) -> u32` is expected",
        ),
        (
            "an untrusted function pointer",
            "fn f(m: untrusted(fn(u32) -> u32)) -> u32 { return m(1); }",
            "untrusted data used as a function to call",
        ),
        (
            "a trusted mref passed as untrusted, then written",
            "fn w(p: untrusted(mref(u32)), v: untrusted(u32)) -> void { deref(p) = v; } \
             fn f(v: untrusted(u32)) -> u32 { let x: u32 = 0; w(addrm(x), v); return x; }",
            "`mref(u32)` can't be used as `untrusted(mref(u32))`",
        ),
        (
            "a trusted mref passed as an mref to untrusted",
            "fn w(p: mref(untrusted(u32)), v: untrusted(u32)) -> void { deref(p) = v; } \
             fn f(v: untrusted(u32)) -> u32 { let x: u32 = 0; w(addrm(x), v); return x; }",
            "`mref(u32)` can't be used as `mref(untrusted(u32))`",
        ),
        (
            "a C function that takes the plain type",
            "extern \"C\" { fn sink(x: u32) -> u32; } fn f(m: untrusted(u32)) -> u32 { \
             unsafe { return sink(m); } }",
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "a C function's untrusted result",
            "extern \"C\" { fn peer_read() -> untrusted(i32); } fn f() -> i32 { \
             unsafe { return peer_read(); } }",
            "untrusted data can't be used where `i32` is expected",
        ),
        (
            "a precondition",
            "@requires(m < 3)\nfn f(m: untrusted(u32)) -> u32 { return 0; }",
            "untrusted data used as an operand of `<` in @requires",
        ),
        (
            "an assertion",
            "fn f(m: untrusted(u32)) -> u32 { @assert(m < 3); return 0; }",
            "untrusted data used as an operand of `<` in @assert",
        ),
    ];
    let mut failures = Vec::new();
    for (what, src, want) in cases {
        let got = rejected(src);
        if !squash(&got).contains(&squash(want)) {
            failures.push(format!("{}: want `{}`, got:\n{}", what, want, got));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// IEEE floats (RFC 0020) are scalars like any other: an untrusted
/// `f64ieee` is copied and passed on, but `is_nan`, `is_finite` and
/// `signbit` classify the peer's value, so they are decisions, and
/// `bit_cast` is a cast: to a trusted type it is refused, to
/// `untrusted(u64)` the bits stay untrusted. Inside a validator they all
/// read the plain value.
#[test]
fn float_builtins_on_untrusted_data_are_decisions() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "is_nan",
            "fn f(x: untrusted(f64ieee)) -> bool { return is_nan(x); }",
            "untrusted data used as the operand of `is_nan`: `x` has type `untrusted(f64ieee)`",
        ),
        (
            "is_finite",
            "fn f(x: untrusted(f32ieee)) -> bool { return is_finite(x); }",
            "untrusted data used as the operand of `is_finite`",
        ),
        (
            "signbit",
            "fn f(x: untrusted(f64)) -> bool { return signbit(x); }",
            "untrusted data used as the operand of `signbit`",
        ),
        (
            "bit_cast to a trusted type",
            "fn f(x: untrusted(f64ieee)) -> u64 { return bit_cast(u64, x); }",
            "untrusted data used as the operand of a `bit_cast` to `u64`",
        ),
        (
            "bit_cast bits returned as trusted",
            "fn f(x: untrusted(f64ieee)) -> u64 { return bit_cast(untrusted(u64), x); }",
            "untrusted data can't be used where `u64` is expected",
        ),
        (
            "comparison",
            "fn f(x: untrusted(f64ieee)) -> bool { return x < 1.0; }",
            "untrusted data used as an operand of `<`",
        ),
        (
            "is_nan in a contract",
            "@requires(is_nan(x))\nfn f(x: untrusted(f64ieee)) -> u32 { return 0; }",
            "untrusted data used as the operand of `is_nan`",
        ),
    ];
    let mut failures = Vec::new();
    for (what, src, want) in cases {
        let got = rejected(src);
        if !squash(&got).contains(&squash(want)) {
            failures.push(format!("{}: want `{}`, got:\n{}", what, want, got));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));

    let c = accepted(
        "fn bits(x: untrusted(f64ieee)) -> untrusted(u64) { return bit_cast(untrusted(u64), x); }\n\
         fn mark(x: f64ieee) -> untrusted(u64) { return bit_cast(untrusted(u64), x); }\n\
         fn keep(x: untrusted(f64ieee)) -> untrusted(f64ieee) { let y = x; return y; }\n\
         @validator\n@ensures(unwrap_or(result, cast(u64, 1)) != 0)\n\
         fn finite_bits(x: untrusted(f64ieee)) -> opt(u64) {\n\
             if (is_nan(x) || !is_finite(x) || signbit(x)) { return none(u64); }\n\
             let b: u64 = bit_cast(u64, x);\n\
             if (b == 0) { return none(u64); }\n\
             return some(b);\n\
         }\n",
    );
    assert!(c.contains("finite_bits("), "{}", c);

    // The same C as without `untrusted`.
    let plain = fastc::compile(
        "fn f(x: f64ieee) -> u64 { return bit_cast(u64, x); }\nfn main() -> i32 { return 0; }",
        "t.fc",
    )
    .unwrap();
    let tagged = fastc::compile(
        "fn f(x: untrusted(f64ieee)) -> untrusted(u64) { return bit_cast(untrusted(u64), x); }\n\
         fn main() -> i32 { return 0; }",
        "t.fc",
    )
    .unwrap();
    assert_eq!(plain, tagged);
}

/// The integer builtins of RFC 0024 follow the same rules (integration
/// of #362 with #363): an integer `bit_cast` is a cast, so to a trusted
/// type it is refused and to `untrusted(T)` the bits stay untrusted, and
/// `mul_hi` is an operator, a decision on the peer's value. Inside a
/// validator they read the plain value.
#[test]
fn integer_builtins_on_untrusted_data_are_decisions() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "integer bit_cast to a trusted type",
            "fn f(x: untrusted(u32)) -> i32 { return bit_cast(i32, x); }",
            "untrusted data used as the operand of a `bit_cast` to `i32`",
        ),
        (
            "integer bit_cast bits returned as trusted",
            "fn f(x: untrusted(u32)) -> i32 { return bit_cast(untrusted(i32), x); }",
            "untrusted data can't be used where `i32` is expected",
        ),
        (
            "mul_hi",
            "fn f(a: untrusted(u64), b: u64) -> u64 { return mul_hi(a, b); }",
            "untrusted data used as an operand of `mul_hi`",
        ),
        (
            "integer bit_cast in a contract",
            "@requires(bit_cast(i32, x) > 0)\nfn f(x: untrusted(u32)) -> u32 { return 0; }",
            "untrusted data used as the operand of a `bit_cast` to `i32`",
        ),
    ];
    let mut failures = Vec::new();
    for (what, src, want) in cases {
        let got = rejected(src);
        if !squash(&got).contains(&squash(want)) {
            failures.push(format!("{}: want `{}`, got:\n{}", what, want, got));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));

    let c = accepted(
        "fn bits(x: untrusted(u32)) -> untrusted(i32) { return bit_cast(untrusted(i32), x); }\n\
         fn mark(x: u32) -> untrusted(i32) { return bit_cast(untrusted(i32), x); }\n\
         @validator\n@ensures(unwrap_or(result, cast(u64, 0)) < 4)\n\
         fn high(a: untrusted(u64)) -> opt(u64) {\n\
             let h: u64 = mul_hi(a, cast(u64, 4));\n\
             if (bit_cast(i64, a) < 0) { return none(u64); }\n\
             return some(h);\n\
         }\n",
    );
    assert!(c.contains("high("), "{}", c);
}

/// Sum types (RFC 0011) don't launder untrusted data: which arm of a
/// `match` runs, and what `is` says, are decisions on the value, like a
/// `switch`; a payload declared `untrusted(T)` is untrusted like a struct
/// field, and so is a binder bound from it.
#[test]
fn sum_types_do_not_launder_untrusted_data() {
    const MSG: &str = "enum Msg { Open(u32), Close, }\n";
    const RAW: &str = "enum Raw { Open(untrusted(u32)), Close, }\n";
    let cases: &[(&str, String, &str)] = &[
        (
            "a match on an untrusted enum",
            format!(
                "{MSG}fn f(m: untrusted(Msg)) -> u32 {{ match m {{ Msg_Open(t) => {{ return 1; }} \
                 Msg_Close => {{ return 0; }} }} }}"
            ),
            "untrusted data used as a `match` value: `m` has type `untrusted(Msg)`",
        ),
        (
            "an enum holding itself through an untrusted payload",
            "enum Rec { Node(untrusted(Rec)), Leaf, }\nfn main() -> i32 { return 0; }".to_string(),
            "enum `Rec` contains itself by value (`Rec_Node` holds a `untrusted(Rec)`)",
        ),
        (
            "a match through an untrusted reference",
            format!(
                "{MSG}fn f(m: untrusted(ref(Msg))) -> u32 {{ match m {{ Msg_Open(t) => {{ return 1; }} \
                 Msg_Close => {{ return 0; }} }} }}"
            ),
            "untrusted data used as a `match` value",
        ),
        (
            "a match through a reference to untrusted data",
            format!(
                "{MSG}fn f(m: ref(untrusted(Msg))) -> u32 {{ match m {{ Msg_Open(t) => {{ return 1; }} \
                 Msg_Close => {{ return 0; }} }} }}"
            ),
            "untrusted data used as a `match` value",
        ),
        (
            "a match through an mref to untrusted data",
            format!(
                "{MSG}fn f(m: mref(untrusted(Msg))) -> u32 {{ match m {{ Msg_Open(t) => {{ return 1; }} \
                 Msg_Close => {{ return 0; }} }} }}"
            ),
            "untrusted data used as a `match` value",
        ),
        (
            "an if let with a variant pattern",
            format!(
                "{MSG}fn f(m: untrusted(Msg)) -> u32 {{ if let Msg_Open(t) = m {{ return 1; }} return 0; }}"
            ),
            "untrusted data used as the value of an `if let`",
        ),
        (
            "a match with opt patterns",
            "fn f(m: untrusted(opt(u32))) -> u32 { match m { some(v) => { return 1; } \
             none => { return 0; } } }"
                .to_string(),
            "untrusted data used as the value of an `if let`",
        ),
        (
            "is as a value",
            format!("{MSG}fn f(m: untrusted(Msg)) -> bool {{ return is(m, Msg_Open); }}"),
            "untrusted data used as the value of `is`: `m` has type `untrusted(Msg)`",
        ),
        (
            "is as a condition",
            format!(
                "{MSG}fn f(m: untrusted(Msg)) -> u32 {{ if (is(m, Msg_Close)) {{ return 1; }} return 0; }}"
            ),
            "untrusted data used as the value of `is`",
        ),
        (
            "is in a precondition",
            format!(
                "{MSG}@requires(is(m, Msg_Open))\nfn f(m: untrusted(Msg)) -> u32 {{ return 0; }}"
            ),
            "untrusted data used as the value of `is`",
        ),
        (
            "a binder of an untrusted payload, compared",
            format!(
                "{RAW}fn f(m: Raw) -> u32 {{ match m {{ Raw_Open(t) => {{ if (t < 3) {{ return 1; }} \
                 return 0; }} Raw_Close => {{ return 0; }} }} }}"
            ),
            "untrusted data used as an operand of `<`: `t` has type `untrusted(u32)`",
        ),
        (
            "a binder of an untrusted payload, returned as trusted",
            format!(
                "{RAW}fn f(m: Raw) -> u32 {{ match m {{ Raw_Open(t) => {{ return t; }} \
                 Raw_Close => {{ return 0; }} }} }}"
            ),
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "a binder of an if let on an untrusted payload",
            format!(
                "{RAW}fn f(m: Raw) -> u32 {{ if let Raw_Open(t) = m {{ let x: u32 = t; return x; }} \
                 return 0; }}"
            ),
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "untrusted data stored into a trusted payload",
            format!("{MSG}fn f(m: untrusted(u32)) -> Msg {{ return Msg_Open(m); }}"),
            "untrusted data can't be used where `u32` is expected",
        ),
        (
            "a trusted enum holding an mref passed as untrusted",
            "enum Slot { W(mref(u32)), N, }\n\
             fn w(s: untrusted(Slot)) -> void { } \
             fn f() -> u32 { let x: u32 = 0; w(Slot_W(addrm(x))); return x; }"
                .to_string(),
            "`Slot` can't be used as `untrusted(Slot)`",
        ),
    ];
    let mut failures = Vec::new();
    for (what, src, want) in cases {
        let got = rejected(src);
        if !squash(&got).contains(&squash(want)) {
            failures.push(format!("{}: want `{}`, got:\n{}", what, want, got));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));

    let allowed: &[(&str, String)] = &[
        (
            "an untrusted payload built, matched and passed on",
            format!(
                "{RAW}fn f(m: untrusted(u32)) -> untrusted(u32) {{ let r: Raw = Raw_Open(m); \
                 match r {{ Raw_Open(t) => {{ return t; }} Raw_Close => {{ return 0; }} }} }}"
            ),
        ),
        (
            "trusted data in an untrusted payload",
            format!("{RAW}fn f() -> Raw {{ let n: u32 = 7; return Raw_Open(n); }}"),
        ),
        (
            "which variant of a trusted enum with an untrusted payload",
            format!("{RAW}fn f(r: Raw) -> bool {{ return is(r, Raw_Close); }}"),
        ),
        (
            "a validator matches untrusted input",
            format!(
                "{MSG}@validator\n@ensures(result < 64)\n\
                 fn tab(m: untrusted(Msg)) -> u32 {{ match m {{ Msg_Open(t) => {{ \
                 if (t < 64) {{ return t; }} return 0; }} Msg_Close => {{ return 0; }} }} }}"
            ),
        ),
        (
            "a validator reads an untrusted payload",
            format!(
                "{RAW}@validator\n@ensures(result < 64)\n\
                 fn tab(m: untrusted(Raw)) -> u32 {{ if (is(m, Raw_Close)) {{ return 0; }} \
                 if let Raw_Open(t) = m {{ if (t < 64) {{ return t; }} }} return 0; }}"
            ),
        ),
    ];
    for (what, src) in allowed {
        let src = with_prelude(src);
        if let Err(e) = fastc::compile(&src, "untrusted_test.fc") {
            panic!("{} was rejected:\n{}", what, render(&e));
        }
    }

    // A payload's `untrusted` has no run-time representation either.
    let tagged = fastc::compile(
        "enum Raw { Open(untrusted(u32)), Close, }\n\
         fn f(r: Raw) -> untrusted(u32) { match r { Raw_Open(t) => { return t; } Raw_Close => { return 0; } } }\n\
         fn main() -> i32 { return cast(i32, peer::assume_valid(f(Raw_Open(3)))); }",
        "t.fc",
    )
    .unwrap();
    assert!(tagged.contains("Raw_Open"), "{}", tagged);
    assert!(!tagged.contains("untrusted"), "{}", tagged);
}

/// The diagnostic names the validator that accepts the value, and how to
/// declare one when none does.
#[test]
fn diagnostics_name_the_validator_to_call() {
    let e = rejected(
        "fn f(m: untrusted(ref(Str))) -> u32 { if (str::byte_count(m) > 3) { return 1; } return 0; }",
    );
    assert!(
        squash(&e).contains(
            "validate it first: call the validator `parse_tab_id(untrusted(ref(Str))) -> \
             res(u32, DecodeError)`"
        ),
        "{}",
        e
    );
    // An untrusted `Str` is offered the validator taking a reference to one.
    let e = rejected("fn f(m: untrusted(Str)) -> Str { return m; }");
    assert!(
        squash(&e).contains("call the validator `parse_tab_id("),
        "{}",
        e
    );
    // No validator takes a `u32`: say how to declare one.
    let e = rejected("fn f(m: untrusted(u32)) -> bool { return m < 3; }");
    let e = squash(&e);
    assert!(
        e.contains("declare a validator")
            && e.contains("fn check(v: untrusted(u32)) -> res(T, E)")
            && e.contains("inside it the value reads as `u32`")
            && e.contains(
                "`peer::assume_valid(v)` skips validation; it is listed in the assumptions ledger"
            ),
        "{}",
        e
    );
}

/// What untrusted data can do outside a validator.
#[test]
fn copying_measuring_projecting_and_passing_on_are_allowed() {
    let cases: &[(&str, &str)] = &[
        (
            "copy and pass on",
            "fn g(x: untrusted(u32)) -> untrusted(u32) { let y: untrusted(u32) = x; return y; } \
             fn f(m: untrusted(u32)) -> untrusted(u32) { return g(m); }",
        ),
        (
            "trusted data passed as untrusted",
            "fn g(x: untrusted(u32)) -> untrusted(u32) { return x; } \
             fn f() -> untrusted(u32) { let n: u32 = 7; discard(g(n)); return g(5); }",
        ),
        (
            "a slice's length",
            "@requires(m.len < 4096)\nfn f(m: untrusted(slice(u8))) -> usize { return m.len; }",
        ),
        (
            "a Vec's length",
            "fn f(m: untrusted(ref(Vec[u8]))) -> usize { return m.len; }",
        ),
        (
            "a Str's length",
            "fn f(m: untrusted(Str)) -> usize { return peer::str_len(addr(m)); }",
        ),
        (
            "an element, a field, a dereference",
            "struct P { a: u32, } \
             fn f(s: untrusted(slice(u8)), p: untrusted(P), r: untrusted(ref(u32))) -> untrusted(u32) { \
             let b: untrusted(u8) = at(s, 0); discard(b); let x: untrusted(u32) = deref(r); \
             discard(x); return p.a; }",
        ),
        (
            "a cast between untrusted types",
            "fn f(m: untrusted(u32)) -> untrusted(u64) { return cast(untrusted(u64), m); }",
        ),
        (
            "an opt of untrusted data",
            "fn f(m: opt(untrusted(u32))) -> untrusted(u32) { if let some(v) = m { return v; } return 0; }",
        ),
        (
            "a trusted field of a struct with an untrusted one",
            "struct P { a: u32, b: untrusted(u32), } fn f(p: P) -> u32 { return p.a; }",
        ),
        (
            "a function pointer to an untrusted-in, untrusted-out function",
            "fn f(m: untrusted(u32)) -> untrusted(u32) { \
             let g: fn(untrusted(u32)) -> untrusted(u32) = f; return g(m); }",
        ),
        (
            "a C function that takes untrusted data",
            "extern \"C\" { fn sink(x: untrusted(u32)) -> u32; } \
             fn f(m: untrusted(u32)) -> u32 { unsafe { return sink(m); } }",
        ),
        (
            "freeing it unread",
            "fn f(m: untrusted(Str), v: untrusted(Vec[u8])) -> void { \
             let s: untrusted(Str) = m; peer::release_str(addrm(s)); \
             let w: untrusted(Vec[u8]) = v; peer::release_bytes(addrm(w)); }",
        ),
        (
            "the escape hatch",
            "fn f(m: untrusted(u32)) -> u32 { return peer::assume_valid(m); }",
        ),
    ];
    for (what, src) in cases {
        let src = with_prelude(src);
        if let Err(e) = fastc::compile(&src, "untrusted_test.fc") {
            panic!("{} was rejected:\n{}", what, render(&e));
        }
    }
}

/// A validator takes untrusted input, returns trusted output and says
/// what valid means.
#[test]
fn a_validator_must_take_untrusted_input_and_say_what_valid_means() {
    let e = rejected("@validator\nfn v(m: untrusted(u32)) -> opt(u32) { return none(u32); }");
    assert!(
        squash(&e).contains("validator `v` does not say what valid means: it has no @ensures"),
        "{}",
        e
    );
    let e = rejected("@validator\n@ensures(result < 10)\nfn v(m: u32) -> u32 { return 1; }");
    assert!(
        squash(&e).contains("validator `v` takes no untrusted input"),
        "{}",
        e
    );
    let e = rejected(
        "@validator\n@ensures(true)\nfn v(m: untrusted(u32)) -> untrusted(u32) { return m; }",
    );
    assert!(
        squash(&e).contains("validator `v` returns untrusted data (`untrusted(u32)`)"),
        "{}",
        e
    );
    // A refined return type says what valid means too.
    accepted(
        "type Small = u32 where self < 10;\n\
         @validator\nfn small(m: untrusted(u32)) -> Small { if (m < 10) { return m; } return 0; }",
    );
}

/// Inside a validator the value reads as the plain type: it may compare,
/// index and return it.
#[test]
fn a_validator_reads_untrusted_input_as_the_plain_type() {
    let c = accepted(
        "@validator\n@ensures(unwrap_or(result, cast(usize, 0)) < 16)\n\
         fn slot(m: untrusted(slice(u8)), i: untrusted(usize)) -> opt(usize) {\n\
             if ((i < m.len) && (i < 16)) {\n\
                 let b: u8 = at(m, i);\n\
                 if (b != 0) { return some(i); }\n\
             }\n\
             return none(usize);\n\
         }\n",
    );
    assert!(c.contains("slot("), "{}", c);
}

/// `untrusted(T)` has no run-time representation: the C is the same as
/// for `T`.
#[test]
fn untrusted_types_compile_to_the_same_c() {
    let plain = fastc::compile(
        "fn f(x: u32, s: slice(u8)) -> u32 { return x; }\nfn main() -> i32 { return 0; }",
        "t.fc",
    )
    .unwrap();
    let tagged = fastc::compile(
        "fn f(x: untrusted(u32), s: untrusted(slice(u8))) -> untrusted(u32) { return x; }\n\
         fn main() -> i32 { return 0; }",
        "t.fc",
    )
    .unwrap();
    assert_eq!(plain, tagged);
}

fn fastc_cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".cache"))
        .env("HOME", dir)
        .stdin(Stdio::null())
        .output()
        .expect("run fastc")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

const PROGRAM: &str = r#"
enum DecodeError { Short, Range, }

const MAX_TABS: u32 = 64;

@validator
@ensures(unwrap_or(result, cast(u32, 0)) < MAX_TABS)
fn parse_tab_id(msg: untrusted(ref(Str))) -> res(u32, DecodeError) {
    if (str::byte_count(msg) < 1) {
        return err(DecodeError_Short);
    }
    let id: u32 = cast(u32, str::byte_at(msg, 0));
    if (id >= MAX_TABS) {
        return err(DecodeError_Range);
    }
    return ok(id);
}

fn on_message(msg: untrusted(Str)) -> u32 {
    let copy: untrusted(Str) = msg;
    let r: res(u32, DecodeError) = parse_tab_id(addr(copy));
    peer::release_str(addrm(copy));
    if let ok(id) = r {
        return id;
    }
    return 99;
}

fn trusting(msg: untrusted(Str)) -> usize {
    let s: Str = peer::assume_valid(msg);
    let n: usize = str::byte_count(addr(s));
    str::dispose(addrm(s));
    return n;
}

fn main() -> i32 {
    let good: Str = str::make();
    str::push_byte(addrm(good), 7);
    let bad: Str = str::make();
    str::push_byte(addrm(bad), 200);
    let a: u32 = on_message(good);
    let b: u32 = on_message(bad);
    let other: Str = str::make();
    let n: usize = trusting(other);
    return cast(i32, (a + b) + cast(u32, n));
}
"#;

/// A validated message reaches a decision; an invalid one doesn't. Built
/// and run with every C compiler found.
#[test]
fn a_validated_message_runs() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("ipc.fc");
    std::fs::write(&src, PROGRAM).unwrap();
    let c = fastc::compile(PROGRAM, "ipc.fc").unwrap_or_else(|e| panic!("{}", render(&e)));
    let c_file = dir.path().join("ipc.c");
    std::fs::write(&c_file, c).unwrap();
    for cc in common::compilers() {
        let exe = common::exe_path(dir.path(), &format!("ipc_{}", cc.name));
        cc.must_build(
            "ipc.fc",
            &c_file,
            &[&common::workspace_root().join("runtime")],
            &exe,
            &[],
        );
        let status = Command::new(&exe).status().unwrap();
        // 7 (valid) + 99 (rejected: 200 >= 64) + 0.
        assert_eq!(status.code(), Some(106), "{}", cc.name);
    }
}

/// The escape hatch is in the assumptions ledger and in `fastc caps`,
/// with every validator and every place untrusted data enters.
#[test]
fn the_escape_hatch_and_the_surface_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ipc.fc"), PROGRAM).unwrap();
    let out = fastc_cli(dir.path(), &["prove", "ipc.fc", "--output-format", "json"]);
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("not JSON:\n{}", text(&out)));
    let assumptions = json["verdict"]["assumptions"]
        .as_array()
        .unwrap_or_else(|| panic!("no assumptions:\n{}", json));
    assert!(
        assumptions.iter().any(|a| a["kind"] == "assumed_valid"
            && a["function"] == "trusting"
            && a["subject"] == "call 1"),
        "{}",
        json["verdict"]["assumptions"]
    );
    assert!(
        !assumptions
            .iter()
            .any(|a| a["kind"] == "assumed_valid" && a["function"] == "on_message"),
        "{}",
        json["verdict"]["assumptions"]
    );

    let out = fastc_cli(dir.path(), &["caps", "ipc.fc"]);
    assert!(out.status.success(), "{}", text(&out));
    let caps: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let pkg = &caps["packages"][0];
    assert_eq!(
        pkg["validators"],
        serde_json::json!(["parse_tab_id(untrusted(ref(Str))) -> res(u32, DecodeError)"])
    );
    assert_eq!(
        pkg["assumed_valid"],
        serde_json::json!([{"function": "trusting", "calls": 1}])
    );
    let inputs = pkg["untrusted_inputs"].as_array().unwrap();
    assert!(
        inputs
            .iter()
            .any(|i| i["function"] == "on_message" && i["source"] == "param msg: untrusted(Str)"),
        "{}",
        pkg
    );
}

/// A spec can declare a validator: every implementation inherits
/// `@validator` and the spec's `@ensures`.
#[test]
fn a_spec_declares_a_validator() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("fastc.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("specs")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("specs/ipc.fcs"),
        "/// A port from a peer: 1 to 1023.\n@validator\n\
         @ensures(unwrap_or(result, cast(u32, 1)) > 0)\n\
         spec fn port(raw_port: untrusted(u32)) -> opt(u32);\n",
    )
    .unwrap();
    let main = "@implements(ipc::port)\n\
         fn port(raw_port: untrusted(u32)) -> opt(u32) {\n\
             if ((raw_port > 0) && (raw_port < 1024)) {\n\
                 return some(raw_port);\n\
             }\n\
             return none(u32);\n\
         }\n\
         fn main() -> i32 {\n\
             if let some(p) = port(80) {\n\
                 return cast(i32, p);\n\
             }\n\
             return 0;\n\
         }\n";
    std::fs::write(root.join("src/main.fc"), main).unwrap();
    let path = root.join("src/main.fc");
    fastc::check(main, &path.display().to_string())
        .unwrap_or_else(|e| panic!("the bound validator was rejected:\n{}", render(&e)));
    // Without the spec's @validator the implementation can't read it.
    std::fs::write(
        root.join("specs/ipc.fcs"),
        "@ensures(unwrap_or(result, cast(u32, 1)) > 0)\n\
         spec fn port(raw_port: untrusted(u32)) -> opt(u32);\n",
    )
    .unwrap();
    let e = fastc::check(main, &path.display().to_string()).unwrap_err();
    assert!(
        squash(&render(&e)).contains("untrusted data used as an operand of `>`"),
        "{}",
        render(&e)
    );
}

/// `fastc fmt` keeps `untrusted(...)` and `@validator`.
#[test]
fn fmt_round_trips_untrusted_types_and_validators() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ipc.fc");
    std::fs::write(&path, PROGRAM).unwrap();
    let out = fastc_cli(dir.path(), &["fmt", "ipc.fc", "-o", "-"]);
    assert!(out.status.success(), "{}", text(&out));
    let formatted = String::from_utf8(out.stdout).unwrap();
    assert!(formatted.contains("@validator\n@ensures("), "{}", formatted);
    assert!(
        formatted.contains("fn parse_tab_id(msg: untrusted(ref(Str))) -> res(u32, DecodeError)"),
        "{}",
        formatted
    );
    // The same program: the same C, but for the source line numbers.
    let code = |src: &str| -> String {
        fastc::compile(src, "ipc.fc")
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with("#line"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(code(&formatted), code(PROGRAM));
}

#[test]
fn untrusted_is_reserved_in_identifier_positions() {
    for src in [
        "fn untrusted() -> void {}",
        "fn f() -> void { let untrusted: i32 = 1; }",
        "fn f(untrusted: i32) -> void {}",
        "struct S { untrusted: i32, }",
        "mod untrusted {}",
        "enum E { untrusted, }",
        "type untrusted = i32;",
        "fn f(x: untrusted) -> void {}",
        "fn f() -> i32 { return untrusted(1); }",
        "fn f(x: S) -> i32 { return x.untrusted; }",
        "use untrusted::*;",
    ] {
        let error = rejected(src);
        assert!(
            error.contains("`untrusted` is a keyword since 1.6"),
            "{src}: {error}"
        );
        assert!(
            error.contains("rename it, `fastc fix` can do it"),
            "{src}: {error}"
        );
    }
}

#[test]
fn fix_renames_untrusted_identifiers_but_preserves_types_and_trivia() {
    for (taken, replacement) in [
        ("", "untrusted_2"),
        ("const untrusted_2: i32 = 2;", "untrusted_3"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.fc");
        let source = format!(
            r#"{taken}
// untrusted stays in comments
fn untrusted(x: i32) -> i32 {{ return x; }}
fn pass(x: untrusted(i32)) -> untrusted(i32) {{ return x; }}
fn main() -> i32 {{
    let untrusted_n: i32 = untrusted(1);
    let s: slice(u8) = bytes("untrusted");
    return untrusted_n;
}}
"#
        );
        std::fs::write(&path, &source).unwrap();
        let dry = fastc_cli(dir.path(), &["fix", "main.fc", "--dry-run"]);
        assert!(
            dry.status.success() && text(&dry).contains(replacement),
            "{}",
            text(&dry)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        let fix = || {
            let out = fastc_cli(dir.path(), &["fix", "main.fc"]);
            assert!(out.status.success(), "{}", text(&out));
            std::fs::read_to_string(&path).unwrap()
        };
        let fixed = fix();
        let expected = source
            .replace("fn untrusted(", &format!("fn {replacement}("))
            .replace("untrusted(1)", &format!("{replacement}(1)"));
        assert_eq!(fixed, fastc::format(&expected, "main.fc").unwrap());
        accepted(&fixed);
        assert_eq!(fix(), fixed);
    }
}

#[test]
fn keyword_migration_handles_specs_and_skips_partial_edits() {
    use fastc::fixit::{apply_all, rename_keywords};
    let spec = "spec fn echo(untrusted: untrusted(i32)) -> untrusted(i32);";
    assert_eq!(
        apply_all(spec, rename_keywords(spec, "echo.fcs")),
        "spec fn echo(untrusted_2: untrusted(i32)) -> untrusted(i32);"
    );
    assert!(rename_keywords("fn untrusted() -> void {", "broken.fc").is_empty());
}

#[test]
fn fix_migrates_become_without_changing_tail_calls() {
    use fastc::fixit::{apply_all, rename_keywords};
    let source = r#"// become
const become_2: i32 = 0;
fn become(x: i32) { let s = bytes("become"); }
fn forward(x: i32) { become(x); become become(2); }
fn main() -> i32 { let become = 1; become += 1; return become; }
"#;
    let expected = source
        .replace("become(", "become_3(")
        .replace("let become =", "let become_3 =")
        .replace("become +=", "become_3 +=")
        .replace("return become;", "return become_3;");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.fc");
    std::fs::write(&path, source).unwrap();
    let dry = fastc_cli(dir.path(), &["fix", "main.fc", "--dry-run"]);
    assert!(dry.status.success() && text(&dry).contains("become_3"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    let out = fastc_cli(dir.path(), &["fix", "main.fc"]);
    assert!(out.status.success(), "{}", text(&out));
    let fixed = std::fs::read_to_string(&path).unwrap();
    assert_eq!(fixed, fastc::format(&expected, "main.fc").unwrap());
    accepted(&fixed);
    assert!(rename_keywords(&fixed, "main.fc").is_empty());
    let spec = "spec fn become(untrusted: untrusted(i32)) -> i32;";
    assert_eq!(
        apply_all(spec, rename_keywords(spec, "echo.fcs")),
        "spec fn become_2(untrusted_2: untrusted(i32)) -> i32;"
    );
    assert!(rename_keywords("fn become() {", "broken.fc").is_empty());
    let test = r#"test "domain"(become in -1..2) { discard(become); }"#;
    assert_eq!(
        apply_all(test, rename_keywords(test, "domain.fc")),
        test.replace("become", "become_2")
    );
}
