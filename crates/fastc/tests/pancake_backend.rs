//! The Pancake backend (#234, M0): what it refuses, and differential
//! runs against the C backend.
//!
//! - Programs outside the verified core are refused with the construct
//!   named (no toolchain needed).
//! - Every example in the fragment runs the same through both backends:
//!   stdout, exit code, and trap or not.
//! - Every operation of the integer core (arithmetic, division, shifts,
//!   bitwise operators, comparisons, negation, casts) at every width runs
//!   the same through both backends on boundary values. Which inputs trap
//!   is predicted by the VIR reference evaluator (#187); the others run in
//!   one batch per type, and a sample of the trapping ones one by one.
//!
//! The generated programs of `soundness_differential.rs` are compared too
//! (`pancake_backend_agrees_on_generated_programs` there).
//!
//! Needs the `pancake` compiler for the differential tests; see
//! `pancake_support`.

#[path = "pancake_support/mod.rs"]
mod support;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use fastc::verify::VerifyLevel;
use fastc::vir::eval::{Evaluator, Outcome, Value};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf()
}

fn refused(src: &str) -> String {
    match support::lower_pancake(src, "refused.fc") {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => format!("{e:?}"),
    }
}

#[test]
fn constructs_outside_the_fragment_are_named() {
    let cases = [
        (
            "fn f(s: slice(u8)) -> usize { return s.len; }\n\
             fn main() -> i32 { let b: slice(u8) = bytes(\"ab\"); discard(f(b)); return 0; }\n",
            "a slice",
        ),
        (
            "fn main() -> i32 { let x: f64 = 1.5; return 0; }\n",
            "local `x` of a float",
        ),
        (
            "fn main() -> i32 { let x: i32 = 2; switch (x) { case 1: return 1; default: return 0; } }\n",
            "`switch`",
        ),
        (
            "struct P { x: i32 }\nfn main() -> i32 { let p: P = P { x: 1 }; return p.x; }\n",
            "struct",
        ),
        (
            "fn main() -> i32 { let o: opt(i32) = some(3); if let some(v) = o { return v; } return 0; }\n",
            "`opt`",
        ),
        (
            "fn main() -> i32 { io::println(cstr(\"hi\")); return 0; }\n",
            "`cstr`",
        ),
        (
            "fn main(n: i32) -> i32 { return n; }\n",
            "`main` with parameters",
        ),
    ];
    for (src, construct) in cases {
        let e = refused(src);
        assert!(
            e.contains("Pancake backend does not support") && e.contains(construct),
            "expected `{construct}` in the error for\n{src}\ngot {e}"
        );
    }
}

#[test]
fn unreachable_functions_outside_the_fragment_are_ignored() {
    let src = "fn unused(s: slice(u8)) -> usize { return s.len; }\n\
               fn main() -> i32 { return 3; }\n";
    let out = support::lower_pancake(src, "unused.fc").unwrap();
    assert_eq!(out.functions, vec!["main".to_string()]);
    assert!(out.pancake.contains("fun 1 f_main()"));
}

#[test]
fn division_uses_the_pancake_routines_only_when_needed() {
    let plain = support::lower_pancake("fn main() -> i32 { return 1 + 2; }\n", "a.fc").unwrap();
    assert!(!plain.pancake.contains("fc_udivmod"));
    let div = support::lower_pancake(
        "fn d(a: u32, b: u32) -> u32 { return a / b; }\n\
         fn main() -> i32 { return cast(i32, cast(u8, d(cast(u32, 7), cast(u32, 2)))); }\n",
        "b.fc",
    )
    .unwrap();
    assert!(div.pancake.contains("fun {1,1} fc_udivmod"));
    assert!(!div.pancake.contains("fc_sdivmod"));
}

/// The examples the backend accepts (it lowers every file in parallel;
/// the result is shared by the tests). Each runs the same as the C build.
fn fragment_examples() -> &'static [(PathBuf, fastc::pancake::Output)] {
    static EXAMPLES: std::sync::OnceLock<Vec<(PathBuf, fastc::pancake::Output)>> =
        std::sync::OnceLock::new();
    EXAMPLES.get_or_init(|| {
        let mut files = Vec::new();
        let mut stack = vec![workspace_root().join("examples")];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "fc") {
                    files.push(p);
                }
            }
        }
        files.sort();
        let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
        let chunk = files.len().div_ceil(jobs).max(1);
        let mut out: Vec<(PathBuf, fastc::pancake::Output)> = std::thread::scope(|sc| {
            let handles: Vec<_> = files
                .chunks(chunk)
                .map(|part| {
                    sc.spawn(move || {
                        part.iter()
                            .filter_map(|p| {
                                let src = std::fs::read_to_string(p).ok()?;
                                let out =
                                    support::lower_pancake(&src, &p.display().to_string()).ok()?;
                                Some((p.clone(), out))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect()
        });
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    })
}

#[test]
fn the_integer_examples_are_in_the_fragment() {
    let names: Vec<String> = fragment_examples()
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for expected in [
        "hello.fc",
        "contracts_demo.fc",
        "ensures_demo.fc",
        "overflow_example.fc",
        "io_stdin_demo.fc",
        "recursion.fc",
        "algorithms.fc",
        "bitflags.fc",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} is not in the fragment; in it: {names:?}"
        );
    }
}

#[test]
fn examples_run_the_same_with_both_backends() {
    if support::pancake("examples_run_the_same_with_both_backends").is_none() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut compared = 0;
    for (i, (path, out)) in fragment_examples().iter().enumerate() {
        let src = std::fs::read_to_string(path).unwrap();
        let name = path.display().to_string();
        let dir = tmp.path().join(format!("ex{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        let c = support::build_c(&src, &name, &dir, "prog");
        let p = support::link_pancake(out, &dir, "prog");
        for stdin in ["21\n", ""] {
            let a = support::run(&c, stdin, Duration::from_secs(20));
            let b = support::run(&p, stdin, Duration::from_secs(20));
            assert!(!a.timed_out, "{name}: the C build timed out");
            assert_eq!(a, b, "{name}: the backends differ on stdin {stdin:?}");
        }
        compared += 1;
    }
    assert!(compared >= 20, "only {compared} examples compared");
    eprintln!("examples compared: {compared}");
}

// ---------------------------------------------------------------------
// Every operation, every width
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct T {
    bits: u32,
    signed: bool,
    size: bool,
}

const TYPES: [T; 9] = [
    T::new(8, true),
    T::new(16, true),
    T::new(32, true),
    T::new(64, true),
    T::new(8, false),
    T::new(16, false),
    T::new(32, false),
    T::new(64, false),
    T {
        bits: 64,
        signed: false,
        size: true,
    },
];

impl T {
    const fn new(bits: u32, signed: bool) -> T {
        T {
            bits,
            signed,
            size: false,
        }
    }
    fn name(self) -> String {
        if self.size {
            "usize".into()
        } else {
            format!("{}{}", if self.signed { "i" } else { "u" }, self.bits)
        }
    }
    fn min(self) -> i128 {
        if self.signed {
            -(1i128 << (self.bits - 1))
        } else {
            0
        }
    }
    fn max(self) -> i128 {
        if self.size {
            // VIR models a `usize` constant only below 2^32 (it must be
            // the same on every target).
            u32::MAX as i128
        } else if self.signed {
            (1i128 << (self.bits - 1)) - 1
        } else {
            (1i128 << self.bits) - 1
        }
    }
    /// Boundary values, and the shift counts at the width's edge.
    fn values(self) -> Vec<i128> {
        let b = self.bits as i128;
        let mut v = vec![
            self.min(),
            self.min() + 1,
            -7,
            -1,
            0,
            1,
            2,
            5,
            b - 1,
            b,
            self.max() / 3,
            self.max() - 1,
            self.max(),
        ];
        v.retain(|x| *x >= self.min() && *x <= self.max());
        v.sort();
        v.dedup();
        v
    }
}

/// One case: a function, its arguments, and the type it returns.
struct Case {
    func: String,
    args: Vec<(T, i128)>,
    ret: String,
}

/// The program for `t`: one function per operation, and a `main` that
/// runs the cases whose numbers it reads from stdin until a negative one.
fn ops_program(t: T) -> (String, Vec<Case>) {
    let n = t.name();
    let mut fns = String::new();
    let mut ops: Vec<(String, usize, String)> = Vec::new();
    for (name, op) in [
        ("add", "+"),
        ("sub", "-"),
        ("mul", "*"),
        ("div", "/"),
        ("rem", "%"),
        ("and", "&"),
        ("or", "|"),
        ("xor", "^"),
        ("shl", "<<"),
        ("shr", ">>"),
    ] {
        let f = format!("{name}_{n}");
        let _ = writeln!(
            fns,
            "fn {f}(a: {n}, b: {n}) -> {n} {{\n    return a {op} b;\n}}"
        );
        ops.push((f, 2, n.clone()));
    }
    // Wrapping unsigned `+ - *` (`@overflow(wrap)`, RFC 0033): the pure
    // masked word operation that `compile_pure` translates and
    // formal-hol4/pancake proves (EWrap); without the annotation the same
    // operations trap on overflow (above).
    if !t.signed {
        for (name, op) in [("wadd", "+"), ("wsub", "-"), ("wmul", "*")] {
            let f = format!("{name}_{n}");
            let _ = writeln!(
                fns,
                "@overflow(wrap)\nfn {f}(a: {n}, b: {n}) -> {n} {{\n    return a {op} b;\n}}"
            );
            ops.push((f, 2, n.clone()));
        }
    }
    for (name, op) in [
        ("eq", "=="),
        ("ne", "!="),
        ("lt", "<"),
        ("le", "<="),
        ("gt", ">"),
        ("ge", ">="),
    ] {
        let f = format!("{name}_{n}");
        let _ = writeln!(
            fns,
            "fn {f}(a: {n}, b: {n}) -> bool {{\n    return a {op} b;\n}}"
        );
        ops.push((f, 2, "bool".into()));
    }
    if t.signed {
        let f = format!("neg_{n}");
        let _ = writeln!(fns, "fn {f}(a: {n}) -> {n} {{\n    return -a;\n}}");
        ops.push((f, 1, n.clone()));
    }
    // Division by constants: a power of two is lowered to shifts and
    // masks (rounding toward zero), any other constant to the routine.
    for c in [1i128, 2, 8, 64, 3, -4] {
        if c > t.max() || c < t.min() {
            continue;
        }
        let tag = if c < 0 {
            format!("m{}", -c)
        } else {
            c.to_string()
        };
        let lit = if c < 0 {
            format!("(0 - cast({n}, {}))", -c)
        } else {
            format!("cast({n}, {c})")
        };
        for (name, op) in [("divc", "/"), ("remc", "%")] {
            let f = format!("{name}{tag}_{n}");
            let _ = writeln!(
                fns,
                "fn {f}(a: {n}) -> {n} {{\n    return a {op} {lit};\n}}"
            );
            ops.push((f, 1, n.clone()));
        }
    }
    let f = format!("not_{n}");
    let _ = writeln!(fns, "fn {f}(a: {n}) -> {n} {{\n    return ~a;\n}}");
    ops.push((f, 1, n.clone()));
    for u in TYPES {
        // VIR models a conversion to an unsigned type, or a widening one
        // (C defines both); a narrowing one to a signed type is
        // implementation-defined in C, and left out.
        let widening = !t.size && t.bits < u.bits && (t.signed || !u.size);
        if u.signed && !(widening || u == t) {
            continue;
        }
        let m = u.name();
        let f = format!("cast_{n}_to_{m}");
        let _ = writeln!(
            fns,
            "fn {f}(a: {n}) -> {m} {{\n    return cast({m}, a);\n}}"
        );
        ops.push((f, 1, m));
    }

    let values = t.values();
    let mut consts = String::new();
    for (i, v) in values.iter().enumerate() {
        let _ = writeln!(
            consts,
            "const V{i}: {n} = {};",
            support::const_init(*v, t.min())
        );
    }
    let mut cases = Vec::new();
    let mut bodies = Vec::new();
    for (f, arity, ret) in &ops {
        let pairs: Vec<Vec<usize>> = if *arity == 2 {
            (0..values.len())
                .flat_map(|a| (0..values.len()).map(move |b| vec![a, b]))
                .collect()
        } else {
            (0..values.len()).map(|a| vec![a]).collect()
        };
        for p in pairs {
            let k = cases.len();
            let args: Vec<String> = p.iter().map(|i| format!("V{i}")).collect();
            bodies.push(format!(
                "        let r{k}: {ret} = {f}({});\n        pk_show_{ret}(r{k});\n",
                args.join(", ")
            ));
            cases.push(Case {
                func: f.clone(),
                args: p.iter().map(|i| (t, values[*i])).collect(),
                ret: ret.clone(),
            });
        }
    }
    let src = format!("{consts}\n{fns}\n{}", support::dispatch_main(&bodies));
    (src, cases)
}

/// Run every case of type `t` through both backends: returns the numbers
/// of non-trapping and trapping cases compared.
fn compare_ops(t: T, root: &Path) -> (usize, usize) {
    let (src, cases) = ops_program(t);
    let out = support::lower_pancake(&src, "ops.fc")
        .unwrap_or_else(|e| panic!("{}: the backend refused the program: {e}", t.name()));
    let dir = root.join(t.name());
    std::fs::create_dir_all(&dir).unwrap();
    let c = support::build_c(&src, "ops.fc", &dir, "ops");
    let p = support::link_pancake(&out, &dir, "ops");

    // Which cases trap, by the reference evaluator.
    let fns = fastc::vir_program(&src, "ops.fc", VerifyLevel::V2).unwrap();
    let mut ev = Evaluator::new(&fns);
    let mut batch = Vec::new();
    let mut traps: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (k, case) in cases.iter().enumerate() {
        let args: Vec<Value> = case.args.iter().map(|(_, v)| Value::Int(*v)).collect();
        match ev.run(&case.func, &args) {
            Outcome::Returned(_) => batch.push(k),
            Outcome::Trap => traps.entry(case.func.clone()).or_default().push(k),
            other => panic!(
                "{}({:?}): the evaluator says {other:?}",
                case.func, case.args
            ),
        }
    }
    let mut stdin = String::new();
    for k in &batch {
        let _ = writeln!(stdin, "{k}");
    }
    stdin.push_str("-1\n");
    let a = support::run(&c, &stdin, Duration::from_secs(60));
    let b = support::run(&p, &stdin, Duration::from_secs(60));
    assert_eq!(a.code, Some(0), "{}: the C build failed: {a:?}", t.name());
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.stdout.lines().collect(), b.stdout.lines().collect());
    assert_eq!(la.len(), batch.len(), "{}: the C build's output", t.name());
    for (i, k) in batch.iter().enumerate() {
        let case = &cases[*k];
        assert_eq!(
            Some(la[i]),
            lb.get(i).copied(),
            "{}{:?} -> {}: C and Pancake differ",
            case.func,
            case.args.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
            case.ret
        );
    }
    assert_eq!(a, b, "{}: the batch runs differ", t.name());
    // A sample of the trapping cases, one run each.
    let mut trapped = 0;
    for ks in traps.values() {
        let step = (ks.len() / 3).max(1);
        for k in ks.iter().step_by(step).take(3) {
            let case = &cases[*k];
            let stdin = format!("{k}\n-1\n");
            let a = support::run(&c, &stdin, Duration::from_secs(20));
            let b = support::run(&p, &stdin, Duration::from_secs(20));
            assert!(
                a.trapped(),
                "{}{:?}: the evaluator traps but the C doesn't: {a:?}",
                case.func,
                case.args
            );
            assert_eq!(a, b, "{}{:?}: C and Pancake differ", case.func, case.args);
            trapped += 1;
        }
    }
    (batch.len(), trapped)
}

#[test]
fn operations_run_the_same_with_both_backends() {
    if support::pancake("operations_run_the_same_with_both_backends").is_none() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let counts: Vec<(usize, usize)> = std::thread::scope(|sc| {
        let handles: Vec<_> = TYPES
            .iter()
            .map(|t| sc.spawn(move || compare_ops(*t, root)))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let batch: usize = counts.iter().map(|c| c.0).sum();
    let traps: usize = counts.iter().map(|c| c.1).sum();
    eprintln!("operations: {batch} non-trapping cases and {traps} traps compared");
    assert!(batch > 5000, "only {batch} cases compared");
    assert!(traps > 50, "only {traps} traps compared");
}

/// The 16-bit memory routines for the memory stage (M4): a store and a
/// load round-trip, little-endian, without touching the next byte.
#[test]
fn sixteen_bit_routines_round_trip() {
    if support::pancake("sixteen_bit_routines_round_trip").is_none() {
        return;
    }
    let mut src = String::from(
        "fun main() {\n  st @base, 0;\n  st (@base + 8), 0;\n  var 1 r = 0;\n  \
         r = fc_store16(@base + 9, 48879);\n  \
         var 1 v = fc_load16(@base + 9);\n  var 1 lo = ld8 (@base + 9);\n  \
         var 1 next = ld8 (@base + 11);\n  \
         r = 0;\n  if (v != 48879) { r = 1; }\n  if (lo != 239) { r = 2; }\n  \
         if (next != 0) { r = 3; }\n  \
         st @base, r;\n  @fc_exit(0, 0, @base, 8);\n  return 0;\n}\n\n",
    );
    src.push_str(fastc::pancake::routines::LOAD16);
    src.push_str(fastc::pancake::routines::STORE16);
    let out = fastc::pancake::Output {
        pancake: src,
        ffi_c: fastc::pancake::routines::ffi_c(&[]),
        functions: Vec::new(),
    };
    let tmp = tempfile::tempdir().unwrap();
    let bin = support::link_pancake(&out, tmp.path(), "mem");
    let r = support::run(&bin, "", Duration::from_secs(10));
    assert_eq!(r.code, Some(0), "{r:?}");
}
