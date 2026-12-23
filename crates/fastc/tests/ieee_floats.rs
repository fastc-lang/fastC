//! IEEE 754 floats (RFC 0020, #322): differential tests of the float
//! semantics against a reference model, and tests of the verifier's float
//! model.
//!
//! The reference is Rust: its `f32` / `f64` arithmetic, comparisons and
//! `as` conversions are IEEE 754 with rounding to nearest, ties to even.
//!
//! - **C against Rust.** Every operation of an `f64ieee` / `f32ieee` (and
//!   the trapping `f64` / `f32`, where it doesn't trap) on a grid of
//!   special values (both zeros, both infinities, NaNs of both signs and
//!   several payloads, subnormals, the extremes, values on rounding
//!   boundaries) is compiled by fastC, built with each C compiler at
//!   `-O0` and `-O2`, run, and compared bit for bit with Rust's result. A
//!   NaN result only has to be a NaN: its sign and payload depend on the
//!   machine, and the language leaves them unspecified.
//! - **Verifier against Rust.** For a sample of the same grid, a clause
//!   stating Rust's result is proven and a clause stating anything else
//!   is disproved, with the SMT encoding of `discharge/bv.rs`.
//! - **Traps.** An `f64` / `f32` division by zero (`-0.0` included)
//!   traps, an IEEE one never does; a float converted to an integer it
//!   doesn't fit traps, one that fits is truncated toward zero.
//!
//! The C half needs a C compiler (skipped without one); the verifier half
//! needs `z3` (skipped without it).

mod common;

use std::path::Path;
use std::process::Command;

use common::{Cc, compilers, exe_path, is_trap, workspace_root};

fn fastc() -> &'static str {
    env!("CARGO_BIN_EXE_fastc")
}

fn z3_available() -> bool {
    Command::new("z3")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The binary64 grid: bit patterns.
const F64_GRID: &[u64] = &[
    0x0000_0000_0000_0000, // +0
    0x8000_0000_0000_0000, // -0
    0x3ff0_0000_0000_0000, // 1
    0xbff0_0000_0000_0000, // -1
    0x3fb9_9999_9999_999a, // 0.1
    0x3fd5_5555_5555_5555, // 1/3
    0x4340_0000_0000_0000, // 2^53
    0x3ff0_0000_0000_0001, // 1 + 2^-52
    0x7fef_ffff_ffff_ffff, // max
    0x0010_0000_0000_0000, // min normal
    0x000f_ffff_ffff_ffff, // max subnormal
    0x0000_0000_0000_0001, // min subnormal
    0x8000_0000_0000_0003, // a negative subnormal
    0x7ff0_0000_0000_0000, // +inf
    0xfff0_0000_0000_0000, // -inf
    0x7ff8_0000_0000_0000, // quiet NaN
    0xfff8_0000_0000_0001, // negative NaN with a payload
    0x41df_ffff_ffc0_0000, // 2^31 - 1
    0xc1e0_0000_0010_0000, // -2^31 - 0.5 (truncates to -2^31)
];

/// The binary32 grid: bit patterns.
const F32_GRID: &[u32] = &[
    0x0000_0000, // +0
    0x8000_0000, // -0
    0x3f80_0000, // 1
    0xbf80_0000, // -1
    0x3dcc_cccd, // 0.1
    0x3eaa_aaab, // 1/3
    0x4b80_0000, // 2^24
    0x3f80_0001, // 1 + 2^-23
    0x7f7f_ffff, // max
    0x0080_0000, // min normal
    0x007f_ffff, // max subnormal
    0x0000_0001, // min subnormal
    0x7f80_0000, // +inf
    0xff80_0000, // -inf
    0x7fc0_0000, // quiet NaN
    0xffc0_0001, // negative NaN with a payload
];

#[derive(Clone, Copy, Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

const OPS: [Op; 4] = [Op::Add, Op::Sub, Op::Mul, Op::Div];

impl Op {
    fn sym(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
        }
    }
    fn f64(self, a: f64, b: f64) -> f64 {
        match self {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div => a / b,
        }
    }
    fn f32(self, a: f32, b: f32) -> f32 {
        match self {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div => a / b,
        }
    }
}

/// One expected line of output: the bits of a float result (any NaN
/// matches a NaN), or a plain value.
#[derive(Debug, Clone, PartialEq)]
enum Want {
    F64(u64),
    F32(u32),
    Int(u64),
}

impl Want {
    fn accepts(&self, line: &str) -> bool {
        let Ok(got) = line.trim().parse::<u64>() else {
            return false;
        };
        match self {
            Want::F64(b) if f64::from_bits(*b).is_nan() => f64::from_bits(got).is_nan(),
            Want::F32(b) if f32::from_bits(*b).is_nan() => {
                got <= u64::from(u32::MAX) && f32::from_bits(got as u32).is_nan()
            }
            Want::F64(b) => got == *b,
            Want::F32(b) => got == u64::from(*b),
            Want::Int(v) => got == *v,
        }
    }
}

const PRELUDE: &str = r#"
extern "C" {
    fn printf(fmt: raw(u8), ...) -> i32;
}

fn show(b: u64) {
    unsafe {
        discard(printf(cstr("%llu\n"), b));
    }
}

fn flag(b: bool) {
    if (b) {
        show(cast(u64, 1));
    } else {
        show(cast(u64, 0));
    }
}

fn d(b: u64) -> f64ieee {
    return bit_cast(f64ieee, b);
}

fn s(b: u32) -> f32ieee {
    return bit_cast(f32ieee, b);
}

fn add64(x: f64ieee, y: f64ieee) -> f64ieee { return x + y; }
fn sub64(x: f64ieee, y: f64ieee) -> f64ieee { return x - y; }
fn mul64(x: f64ieee, y: f64ieee) -> f64ieee { return x * y; }
fn div64(x: f64ieee, y: f64ieee) -> f64ieee { return x / y; }
fn add32(x: f32ieee, y: f32ieee) -> f32ieee { return x + y; }
fn sub32(x: f32ieee, y: f32ieee) -> f32ieee { return x - y; }
fn mul32(x: f32ieee, y: f32ieee) -> f32ieee { return x * y; }
fn div32(x: f32ieee, y: f32ieee) -> f32ieee { return x / y; }
fn tdiv64(x: f64, y: f64) -> f64 { return x / y; }
fn tmul64(x: f64, y: f64) -> f64 { return x * y; }
"#;

fn op_name(op: Op, bits: u32) -> String {
    let base = match op {
        Op::Add => "add",
        Op::Sub => "sub",
        Op::Mul => "mul",
        Op::Div => "div",
    };
    format!("{}{}", base, bits)
}

/// The differential program and what Rust says each line must be.
fn differential_program() -> (String, Vec<(String, Want)>) {
    let mut main = String::new();
    let mut want: Vec<(String, Want)> = Vec::new();
    let mut line = |code: String, what: String, w: Want| {
        main.push_str("    ");
        main.push_str(&code);
        main.push('\n');
        want.push((what, w));
    };
    for &a in F64_GRID {
        let x = f64::from_bits(a);
        for &b in F64_GRID {
            let y = f64::from_bits(b);
            for op in OPS {
                line(
                    format!(
                        "show(bit_cast(u64, {}(d({:#x}), d({:#x}))));",
                        op_name(op, 64),
                        a,
                        b
                    ),
                    format!("{:e} {} {:e} (f64ieee)", x, op.sym(), y),
                    Want::F64(op.f64(x, y).to_bits()),
                );
            }
            for (sym, v) in [
                ("==", x == y),
                ("!=", x != y),
                ("<", x < y),
                ("<=", x <= y),
                (">", x > y),
                (">=", x >= y),
            ] {
                line(
                    format!("flag(d({:#x}) {} d({:#x}));", a, sym, b),
                    format!("{:e} {} {:e}", x, sym, y),
                    Want::Int(u64::from(v)),
                );
            }
            // The trapping `f64` computes the same where it doesn't trap.
            if y != 0.0 {
                line(
                    format!(
                        "show(bit_cast(u64, tdiv64(bit_cast(f64, cast(u64, {:#x})), bit_cast(f64, cast(u64, {:#x})))));",
                        a, b
                    ),
                    format!("{:e} / {:e} (f64)", x, y),
                    Want::F64((x / y).to_bits()),
                );
            }
        }
        // Unary operations and conversions.
        line(
            format!("show(bit_cast(u64, -d({:#x})));", a),
            format!("-{:e}", x),
            // Negation flips the sign bit, of a NaN too.
            Want::Int(a ^ (1u64 << 63)),
        );
        line(
            format!(
                "show(cast(u64, bit_cast(u32, cast(f32ieee, d({:#x})))));",
                a
            ),
            format!("cast(f32ieee, {:e})", x),
            Want::F32((x as f32).to_bits()),
        );
        line(
            format!("flag(is_nan(d({:#x})));", a),
            format!("is_nan({:e})", x),
            Want::Int(u64::from(x.is_nan())),
        );
        line(
            format!("flag(is_finite(d({:#x})));", a),
            format!("is_finite({:e})", x),
            Want::Int(u64::from(x.is_finite())),
        );
        line(
            format!("flag(signbit(d({:#x})));", a),
            format!("signbit({:e})", x),
            Want::Int(a >> 63),
        );
        // Conversions to integers the value fits.
        let t = x.trunc();
        if !x.is_nan() && (-2147483648.0..=2147483647.0).contains(&t) {
            line(
                format!("show(cast(u64, cast(i64, cast(i32, d({:#x})))));", a),
                format!("cast(i32, {:e})", x),
                Want::Int(t as i32 as i64 as u64),
            );
        }
        if !x.is_nan() && (0.0..18446744073709551616.0).contains(&t) {
            line(
                format!("show(cast(u64, d({:#x})));", a),
                format!("cast(u64, {:e})", x),
                Want::Int(t as u64),
            );
        }
    }
    for &a in F32_GRID {
        let x = f32::from_bits(a);
        for &b in F32_GRID {
            let y = f32::from_bits(b);
            for op in OPS {
                line(
                    format!(
                        "show(cast(u64, bit_cast(u32, {}(s({:#x}), s({:#x})))));",
                        op_name(op, 32),
                        a,
                        b
                    ),
                    format!("{:e} {} {:e} (f32ieee)", x, op.sym(), y),
                    Want::F32(op.f32(x, y).to_bits()),
                );
            }
            line(
                format!("flag(s({:#x}) < s({:#x}));", a, b),
                format!("{:e} < {:e} (f32)", x, y),
                Want::Int(u64::from(x < y)),
            );
        }
        line(
            format!("show(bit_cast(u64, cast(f64ieee, s({:#x}))));", a),
            format!("cast(f64ieee, {:e})", x),
            Want::F64(f64::from(x).to_bits()),
        );
        line(
            format!("flag(signbit(s({:#x})));", a),
            format!("signbit({:e}) (f32)", x),
            Want::Int(u64::from(a >> 31)),
        );
    }
    // Integers to floats, rounded to nearest (ties to even).
    for v in [
        0i64,
        -1,
        (1 << 53) + 1,
        (1 << 53) + 3,
        i64::MAX,
        i64::MIN + 1,
        (1 << 24) + 1,
        16_777_219,
    ] {
        line(
            format!("show(bit_cast(u64, cast(f64ieee, cast(i64, {}))));", v),
            format!("cast(f64ieee, {})", v),
            Want::F64((v as f64).to_bits()),
        );
        line(
            format!(
                "show(cast(u64, bit_cast(u32, cast(f32ieee, cast(i64, {})))));",
                v
            ),
            format!("cast(f32ieee, {})", v),
            Want::F32((v as f32).to_bits()),
        );
    }
    for v in [u64::MAX, (1u64 << 63) + 1, 0x8000_0000_0000_0400] {
        line(
            format!("show(bit_cast(u64, cast(f64ieee, cast(u64, {}))));", v),
            format!("cast(f64ieee, {}u64)", v),
            Want::F64((v as f64).to_bits()),
        );
    }
    // Literals: the C compiler's decimal conversion is the verifier's.
    for lit in [
        "0.1",
        "2.5e-308",
        "4.9406564584124654e-324",
        "1.7976931348623157e308",
    ] {
        let v: f64 = lit.parse().unwrap();
        line(
            format!("show(bit_cast(u64, add64({}, 0.0)));", lit),
            format!("literal {}", lit),
            Want::F64((v + 0.0).to_bits()),
        );
    }
    let src = format!(
        "{}\nfn main() -> i32 {{\n{}    return 0;\n}}\n",
        PRELUDE, main
    );
    (src, want)
}

fn compile(dir: &Path, name: &str, src: &str) -> std::path::PathBuf {
    let fc = dir.join(format!("{name}.fc"));
    let c = dir.join(format!("{name}.c"));
    std::fs::write(&fc, src).unwrap();
    // The grid's `main` is thousands of lines: no Power of 10 limits.
    let out = Command::new(fastc())
        .args(["compile", "--safety-level", "relaxed"])
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "fastc compile failed for {name}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    c
}

fn build(cc: &Cc, dir: &Path, c: &Path, stem: &str, opt: &str) -> std::path::PathBuf {
    let runtime = workspace_root().join("runtime");
    let exe = exe_path(dir, stem);
    let mut extra = vec![opt];
    if !cc.is_msvc_like() {
        // As `fastc build` passes it (RFC 0020).
        extra.push("-ffp-contract=off");
    }
    cc.must_build(stem, c, &[&runtime], &exe, &extra);
    exe
}

/// Every operation on the grid, C against Rust, with every compiler at
/// `-O0` and `-O2`.
#[test]
fn c_float_semantics_match_ieee_754() {
    let ccs = compilers();
    if ccs.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let (src, want) = differential_program();
    let dir = tempfile::tempdir().unwrap();
    let c = compile(dir.path(), "grid", &src);
    for cc in &ccs {
        for opt in ["-O0", "-O2"] {
            let stem = format!("grid_{}_{}", cc.name.replace(['-', '.'], "_"), &opt[1..]);
            let exe = build(cc, dir.path(), &c, &stem, opt);
            let out = Command::new(&exe).output().unwrap();
            assert!(out.status.success(), "{} {} trapped", cc.name, opt);
            let text = String::from_utf8_lossy(&out.stdout);
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines.len(), want.len(), "{} {}: line count", cc.name, opt);
            let mut bad = Vec::new();
            for (got, (what, w)) in lines.iter().zip(&want) {
                if !w.accepts(got) {
                    bad.push(format!("{}: got {}, want {:?}", what, got, w));
                }
            }
            assert!(
                bad.is_empty(),
                "{} {}: {} of {} results differ from IEEE 754:\n{}",
                cc.name,
                opt,
                bad.len(),
                want.len(),
                bad.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
            );
        }
    }
}

/// Run `main` of `body` (with the prelude) and say whether it trapped.
fn traps(cc: &Cc, dir: &Path, name: &str, body: &str) -> bool {
    let src = format!(
        "{}\nfn main() -> i32 {{\n{}\n    return 0;\n}}\n",
        PRELUDE, body
    );
    let c = compile(dir, name, &src);
    let exe = build(cc, dir, &c, name, "-O2");
    let out = Command::new(&exe).output().unwrap();
    if is_trap(&out.status) {
        return true;
    }
    assert!(out.status.success(), "{name}: {:?}", out.status);
    false
}

/// A trapping float division traps on both zeros; an IEEE one never
/// does. A float-to-integer conversion traps unless the truncated value
/// fits.
#[test]
fn float_traps_are_where_the_semantics_says() {
    let Some(cc) = compilers().into_iter().next() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let zero = "bit_cast(f64, cast(u64, 0))";
    let neg_zero = "bit_cast(f64, cast(u64, 0x8000000000000000))";
    let cases: &[(&str, String, bool)] = &[
        (
            "div_pos_zero",
            format!("show(bit_cast(u64, tdiv64(1.0, {})));", zero),
            true,
        ),
        (
            "div_neg_zero",
            format!("show(bit_cast(u64, tdiv64(1.0, {})));", neg_zero),
            true,
        ),
        (
            "div_zero_zero",
            format!("show(bit_cast(u64, tdiv64({}, {})));", zero, zero),
            true,
        ),
        (
            "div_nan",
            "show(bit_cast(u64, tdiv64(1.0, bit_cast(f64, cast(u64, 0x7ff8000000000000)))));"
                .to_string(),
            false,
        ),
        (
            "ieee_div_zero",
            "show(bit_cast(u64, div64(0.0, 0.0)));".to_string(),
            false,
        ),
        (
            "mul_overflow",
            "show(bit_cast(u64, tmul64(1e308, 1e308)));".to_string(),
            false,
        ),
        (
            "i32_max",
            "show(cast(u64, cast(i32, d(0x41dfffffffc00000))));".to_string(),
            false,
        ),
        (
            "i32_2_31",
            "show(cast(u64, cast(i32, d(0x41e0000000000000))));".to_string(),
            true,
        ),
        (
            "i32_below_min",
            "show(cast(u64, cast(i64, cast(i32, d(0xc1e0000000200000)))));".to_string(),
            true,
        ),
        (
            "i32_min_fraction",
            "show(cast(u64, cast(i64, cast(i32, d(0xc1e0000000100000)))));".to_string(),
            false,
        ),
        (
            "i32_nan",
            "show(cast(u64, cast(i32, d(0x7ff8000000000000))));".to_string(),
            true,
        ),
        (
            "u8_minus_half",
            "show(cast(u64, cast(u8, d(0xbfe0000000000000))));".to_string(),
            false,
        ),
        (
            "u8_minus_one",
            "show(cast(u64, cast(u8, d(0xbff0000000000000))));".to_string(),
            true,
        ),
        (
            "u64_2_64",
            "show(cast(u64, d(0x43f0000000000000)));".to_string(),
            true,
        ),
        (
            "i64_min",
            "show(cast(u64, cast(i64, d(0xc3e0000000000000))));".to_string(),
            false,
        ),
        (
            "i64_2_63",
            "show(cast(u64, cast(i64, d(0x43e0000000000000))));".to_string(),
            true,
        ),
        (
            "f32_i32_min",
            "show(cast(u64, cast(i64, cast(i32, s(0xcf000000)))));".to_string(),
            false,
        ),
        (
            "f32_i32_2_31",
            "show(cast(u64, cast(i32, s(0x4f000000))));".to_string(),
            true,
        ),
        (
            "usize_inf",
            "show(cast(u64, cast(usize, d(0x7ff0000000000000))));".to_string(),
            true,
        ),
    ];
    for (name, body, want) in cases {
        assert_eq!(traps(&cc, d, name, body), *want, "{name}: {body}");
    }
}

/// The verdicts of `fastc prove --output-format json` on `src`: per
/// function, each obligation's (clause or check kind, status).
fn prove(dir: &Path, name: &str, src: &str) -> Vec<(String, String, String)> {
    let fc = dir.join(format!("{name}.fc"));
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(fastc())
        .args(["prove", "--output-format", "json"])
        .arg(&fc)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
        panic!(
            "{name}: {e}\n{text}\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let mut v = Vec::new();
    for key in ["obligations", "checks"] {
        for o in json[key].as_array().into_iter().flatten() {
            let what = o["clause"]
                .as_str()
                .or_else(|| o["kind"].as_str())
                .unwrap_or("")
                .to_string();
            v.push((
                o["function"].as_str().unwrap_or("").to_string(),
                what,
                o["status"].as_str().unwrap_or("").to_string(),
            ));
        }
    }
    v
}

fn status_of(v: &[(String, String, String)], f: &str, what: &str) -> String {
    v.iter()
        .find(|(func, w, _)| func == f && w == what)
        .map(|(_, _, s)| s.clone())
        .unwrap_or_else(|| panic!("no `{what}` obligation for `{f}` in {v:?}"))
}

/// For a sample of the grid, the verifier proves Rust's result and
/// disproves a different one, for every operation.
#[test]
fn verifier_computes_floats_as_ieee_754() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // Every third pair keeps the query count moderate; the C test covers
    // the whole grid.
    let mut src = String::new();
    let mut want = Vec::new();
    let mut k = 0usize;
    for (i, &a) in F64_GRID.iter().enumerate() {
        for (j, &b) in F64_GRID.iter().enumerate() {
            if (i + 2 * j) % 3 != 0 {
                continue;
            }
            let (x, y) = (f64::from_bits(a), f64::from_bits(b));
            for op in OPS {
                let r = op.f64(x, y);
                let clause = if r.is_nan() {
                    "is_nan(result)".to_string()
                } else {
                    format!("bit_cast(u64, result) == {:#x}", r.to_bits())
                };
                let wrong = if r.is_nan() {
                    "!is_nan(result)".to_string()
                } else {
                    // The next float up: a result one rounding away.
                    format!("bit_cast(u64, result) == {:#x}", r.to_bits() ^ 1)
                };
                for (tag, c) in [("ok", &clause), ("bad", &wrong)] {
                    src.push_str(&format!(
                        "@requires((bit_cast(u64, x) == {a:#x}) && (bit_cast(u64, y) == {b:#x}))\n\
                         @ensures({c})\n\
                         fn {tag}{k}(x: f64ieee, y: f64ieee) -> f64ieee {{\n    return x {} y;\n}}\n\n",
                        op.sym()
                    ));
                }
                want.push(k);
                k += 1;
            }
        }
    }
    src.push_str("fn main() -> i32 {\n    return 0;\n}\n");
    let dir = tempfile::tempdir().unwrap();
    let v = prove(dir.path(), "grid_prove", &src);
    for k in want {
        assert_eq!(
            status_of(&v, &format!("ok{k}"), "ensures"),
            "proven",
            "ok{k}"
        );
        assert_eq!(
            status_of(&v, &format!("bad{k}"), "ensures"),
            "disproved",
            "bad{k}"
        );
    }
}

const VERIFIER_CASES: &str = r#"
// The sign of zero (RFC 0020): `-0.0 < 0.0` is false, so the guard lets
// `-0.0` through and `x / -0.0` is `-inf`.
@ensures(is_nan(result) || (result >= 0.0))
fn ratio(x: f64ieee, y: f64ieee) -> f64ieee {
    if ((x < 0.0) || (y < 0.0)) {
        return 0.0;
    }
    return x / y;
}

@ensures(is_nan(result) || (result >= 0.0))
fn ratio_fixed(x: f64ieee, y: f64ieee) -> f64ieee {
    if (signbit(x) || signbit(y)) {
        return 0.0;
    }
    return x / y;
}

// `-x` flips the sign bit, of a NaN too: this is `fabs`.
@ensures(!signbit(result))
@ensures(is_nan(result) == is_nan(x))
fn absf(x: f64ieee) -> f64ieee {
    if (signbit(x)) {
        return -x;
    }
    return x;
}

// A NaN is not equal to itself: not a tautology, and false for x = NaN.
@ensures(result == result)
fn ident(x: f64) -> f64 {
    return x;
}

@requires(!is_nan(x))
@ensures(result == result)
fn ident_not_nan(x: f64) -> f64 {
    return x;
}

// Rounding to nearest, ties to even.
@ensures(result == 0.30000000000000004)
fn sum() -> f64 {
    let a: f64 = 0.1;
    let b: f64 = 0.2;
    return a + b;
}

@ensures(result == 0.3)
fn sum_wrong() -> f64 {
    let a: f64 = 0.1;
    let b: f64 = 0.2;
    return a + b;
}

// A float32 computation is rounded at float32.
@ensures(result == cast(f32, 1.0))
fn ten_tenths() -> f32 {
    let a: f32 = 0.1;
    return a * cast(f32, 10.0);
}

// Bits in, bits out (#308 A.6).
@ensures((bits != 0x8000000000000000) || (result == 0))
fn to_int32(bits: u64) -> i32 {
    let x: f64ieee = bit_cast(f64ieee, bits);
    if (!is_finite(x)) {
        return 0;
    }
    if ((x <= -2147483649.0) || (x >= 2147483648.0)) {
        return 0;
    }
    return cast(i32, x);
}

// A trapping division with a nonzero divisor, and one without.
@requires(y != 0.0)
fn safe_div(x: f64, y: f64) -> f64 {
    return x / y;
}

fn unsafe_div(x: f64, y: f64) -> f64 {
    return x / y;
}

fn ieee_div(x: f64ieee, y: f64ieee) -> f64ieee {
    return x / y;
}

fn trunc(x: f64) -> i32 {
    return cast(i32, x);
}

fn main() -> i32 {
    return 0;
}
"#;

#[test]
fn float_contracts_are_proven_or_disproved() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let v = prove(dir.path(), "cases", VERIFIER_CASES);
    for (f, what, status) in [
        ("ratio", "ensures", "disproved"),
        ("ratio_fixed", "ensures", "proven"),
        ("absf", "ensures", "proven"),
        ("ident", "ensures", "disproved"),
        ("ident_not_nan", "ensures", "proven"),
        ("sum", "ensures", "proven"),
        ("sum_wrong", "ensures", "disproved"),
        ("ten_tenths", "ensures", "proven"),
        ("to_int32", "ensures", "proven"),
        ("to_int32", "overflow", "proven"),
        ("safe_div", "div_by_zero", "proven"),
        ("unsafe_div", "div_by_zero", "runtime"),
        ("trunc", "overflow", "runtime"),
    ] {
        let got = v
            .iter()
            .filter(|(func, w, _)| func == f && w == what)
            .map(|(_, _, s)| s.as_str())
            .collect::<Vec<_>>();
        assert!(
            !got.is_empty() && got.iter().all(|s| *s == status),
            "{f} {what}: want {status}, got {got:?}"
        );
    }
    // An IEEE division has no check at all.
    assert!(
        !v.iter().any(|(f, _, _)| f == "ieee_div"),
        "an f64ieee division has no obligation: {v:?}"
    );
}

/// The counterexample names the inputs as floats.
#[test]
fn counterexamples_show_float_values() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let fc = dir.path().join("cx.fc");
    std::fs::write(
        &fc,
        "@ensures(result == result)\nfn f(x: f64) -> f64 {\n    return x;\n}\n\n\
         fn main() -> i32 {\n    return 0;\n}\n",
    )
    .unwrap();
    let out = Command::new(fastc())
        .args(["prove", "--output-format", "json"])
        .arg(&fc)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let ob = &json["obligations"][0];
    assert_eq!(ob["status"], "disproved", "{text}");
    let x = ob["counterexample"]["x"].as_str().unwrap_or_default();
    assert!(x.contains("NaN"), "{text}");
    // Not reported as a tautology any more (#308 B.3).
    assert!(!text.contains("MC003"), "{text}");
}

/// The generated C refuses fast-math, and states its IEEE settings only
/// in a program with floats.
#[test]
fn generated_c_checks_the_compiler_settings() {
    let dir = tempfile::tempdir().unwrap();
    let c = compile(
        dir.path(),
        "settings",
        "fn f(x: f64) -> f64 {\n    return x * 2.0;\n}\n\nfn main() -> i32 {\n    return 0;\n}\n",
    );
    let text = std::fs::read_to_string(&c).unwrap();
    assert!(text.contains("FLT_EVAL_METHOD"), "{text}");
    assert!(text.contains("#pragma STDC FP_CONTRACT OFF"), "{text}");
    let c2 = compile(dir.path(), "ints", "fn main() -> i32 {\n    return 0;\n}\n");
    let ints = std::fs::read_to_string(&c2).unwrap();
    assert!(!ints.contains("FLT_EVAL_METHOD"), "{ints}");
    // gcc and clang refuse to build it with -ffast-math.
    for cc in ["gcc", "clang"] {
        let Ok(out) = Command::new(cc)
            .args(["-std=c11", "-ffast-math", "-c", "-o"])
            .arg(dir.path().join("fm.o"))
            .arg("-I")
            .arg(workspace_root().join("runtime"))
            .arg(&c)
            .output()
        else {
            continue;
        };
        assert!(!out.status.success(), "{cc} -ffast-math accepted the C");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("IEEE 754"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
