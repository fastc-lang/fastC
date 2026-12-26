//! Allocation failure (#295, RFC 0019): the fallible `try_` prelude APIs,
//! `@alloc(none)` / `@alloc(bounded)`, and the out-of-memory traps the
//! assumptions ledger lists. The `try_` paths are driven with the
//! runtime's failing allocator (`-DFASTC_ALLOC_FAIL_HOOK`,
//! `FASTC_ALLOC_FAIL_AFTER=N`), under AddressSanitizer when the C
//! compiler has it.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::discharge::DischargeReport;
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn report(src: &str) -> DischargeReport {
    fastc::compile_with_policy(
        src,
        "t.fc",
        fastc::P10Config::standard(),
        &fastc::discharge::DischargeConfig::default(),
        &VerifyPolicy::default(),
    )
    .unwrap_or_else(|e| panic!("compiles: {:?}\n{}", e, src))
    .2
}

fn build(src: &str) -> Result<String, String> {
    fastc::compile_verified(
        src,
        "t.fc",
        false,
        fastc::P10Config::standard(),
        &fastc::discharge::DischargeConfig::default(),
        &VerifyPolicy::at(VerifyLevel::V1),
    )
    .map(|(c, _, _)| c)
    .map_err(|e| {
        use miette::Diagnostic;
        let parts: Vec<&fastc::diag::CompileError> = match &e {
            fastc::diag::CompileError::Multiple { errors } => errors.iter().collect(),
            other => vec![other],
        };
        parts
            .iter()
            .map(|e| {
                format!(
                    "{} help: {}",
                    e,
                    e.help().map(|h| h.to_string()).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn verdict<'a>(r: &'a DischargeReport, f: &str) -> &'a fastc::alloc_check::FnAlloc {
    r.alloc
        .iter()
        .find(|v| v.function == f)
        .unwrap_or_else(|| panic!("no allocation verdict for {}", f))
}

#[test]
fn alloc_claims_parse_and_format() {
    let src = "@alloc(none)\nfn f(x: i32) -> i32 {\n    return x;\n}\n\n@alloc(bounded)\nfn g() -> i32 {\n    return 0;\n}\n\nfn main() -> i32 {\n    return f(0) + g();\n}\n";
    let once = fastc::format(src, "t.fc").expect("formats");
    assert!(once.contains("@alloc(none)\nfn f"), "{}", once);
    assert!(once.contains("@alloc(bounded)\nfn g"), "{}", once);
    assert_eq!(fastc::format(&once, "t.fc").expect("again"), once);
    let bad = "@alloc(some)\nfn f() -> i32 { return 0; }\nfn main() -> i32 { return f(); }\n";
    let e = fastc::check(bad, "t.fc").expect_err("rejected");
    assert!(format!("{:?}", e).contains("@alloc(none)"), "{:?}", e);
}

#[test]
fn alloc_none_is_checked_over_the_call_graph() {
    let ok = r#"
@alloc(none)
fn sum(v: ref(Vec[i32])) -> i32 {
    let s: i32 = 0;
    let i: usize = 0;
    while (i < vec::len(v)) {
        s = s + vec::get(v, i);
        i = i + 1;
    }
    return s;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 3);
    let s: i32 = sum(addr(v));
    vec::release(addrm(v));
    return s - 3;
}
"#;
    build(ok).expect("a function that only reads allocates nothing");
    let r = report(ok);
    assert!(verdict(&r, "sum").none);
    assert!(!verdict(&r, "main").none);

    let grows = r#"
fn add(v: mref(Vec[i32])) -> void {
    vec::push(v, 1);
}

@alloc(none)
fn outer(v: mref(Vec[i32])) -> void {
    add(v);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    outer(addrm(v));
    vec::release(addrm(v));
    return 0;
}
"#;
    let e = build(grows).expect_err("allocation through a callee");
    assert!(e.contains("is @alloc(none)"), "{}", e);
    assert!(e.contains("`add`"), "{}", e);

    let pointer = r#"
fn id(x: i32) -> i32 {
    return x;
}

@alloc(none)
fn apply(f: fn(i32) -> i32, x: i32) -> i32 {
    return f(x);
}

fn main() -> i32 {
    return apply(id, 0);
}
"#;
    let e = build(pointer).expect_err("a call through a pointer");
    assert!(e.contains("function pointer"), "{}", e);

    // A `match` arm (RFC 0011) is walked like any other block.
    let in_match = r#"
enum Op { Push(i32), Skip, }

@alloc(none)
fn step(v: mref(Vec[i32]), op: Op) -> void {
    match op {
        Op_Push(x) => {
            vec::push(v, x);
        }
        Op_Skip => {
        }
    }
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    step(addrm(v), Op_Push(1));
    vec::release(addrm(v));
    return 0;
}
"#;
    let e = build(in_match).expect_err("allocation in a match arm");
    assert!(e.contains("is @alloc(none)"), "{}", e);

    // A payload binder that holds a function is called indirectly.
    let binder = r#"
enum Act { Run(fn(i32) -> i32), Stop, }

fn id(x: i32) -> i32 {
    return x;
}

@alloc(none)
fn act(a: Act) -> i32 {
    match a {
        Act_Run(f) => {
            return f(0);
        }
        Act_Stop => {
            return 0;
        }
    }
}

fn main() -> i32 {
    return act(Act_Run(id));
}
"#;
    match build(binder) {
        Err(e) => assert!(e.contains("function pointer"), "{}", e),
        Ok(_) => panic!("a call through a match binder passed @alloc(none)"),
    }
}

#[test]
fn alloc_bounded_allows_only_pre_sized_containers() {
    let ok = r#"
@requires(n <= 64)
@alloc(bounded)
fn squares(n: usize) -> Vec[u32] {
    let v: Vec[u32] = vec::with_capacity(cast(u32, 0), 64);
    let i: usize = 0;
    while (i < n) {
        if (vec::len(addr(v)) < 64) {
            vec::push_within(addrm(v), cast(u32, i * i));
        }
        i = i + 1;
    }
    return v;
}

fn main() -> i32 {
    let v: Vec[u32] = squares(5);
    let x: u32 = vec::get(addr(v), 4);
    vec::release(addrm(v));
    return cast(i32, x) - 16;
}
"#;
    build(ok).expect("pre-sized and pushed within capacity");
    let grows = ok.replace("vec::push_within(", "vec::push(");
    let e = build(&grows).expect_err("vec::push may grow");
    assert!(e.contains("push_within"), "{}", e);
    let in_loop = r#"
@alloc(bounded)
fn churn(n: i32) -> i32 {
    let i: i32 = 0;
    while (i < n) {
        let v: Vec[i32] = vec::with_capacity(0, 4);
        vec::release(addrm(v));
        i = i + 1;
    }
    return 0;
}

fn main() -> i32 {
    return churn(2);
}
"#;
    let e = build(in_loop).expect_err("allocation inside a loop");
    assert!(e.contains("inside a loop"), "{}", e);
}

#[test]
fn infallible_allocation_is_a_listed_assumption() {
    let src = r#"
fn fill(v: mref(Vec[i32])) -> void {
    vec::push(v, 1);
}

fn careful(v: mref(Vec[i32])) -> i32 {
    if let ok(n) = vec::try_push(v, 2) {
        return cast(i32, n);
    }
    return -1;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    fill(addrm(v));
    let n: i32 = careful(addrm(v));
    vec::release(addrm(v));
    return n - 2;
}
"#;
    let r = report(src);
    let ledger = fastc::assumptions::ledger(&r, VerifyLevel::V2, &VerifyPolicy::default());
    let alloc: Vec<_> = ledger
        .iter()
        .filter(|a| a.kind == fastc::assumptions::Kind::Allocation)
        .collect();
    assert!(
        alloc
            .iter()
            .any(|a| a.function.as_deref() == Some("fill") && a.subject.starts_with("vec::push")),
        "{:?}",
        alloc
    );
    assert!(
        !alloc
            .iter()
            .any(|a| a.function.as_deref() == Some("careful")),
        "try_push is not an out-of-memory trap: {:?}",
        alloc
    );
}

/// How many prelude functions allocate nothing (a floor, so a change that
/// makes more of the prelude allocate is noticed), and the prelude's own
/// `@alloc(none)` claims hold.
#[test]
fn prelude_allocation_is_measured() {
    let r = report("fn main() -> i32 {\n    return 0;\n}\n");
    let (none, bounded, total) = fastc::alloc_check::counts(&r.alloc, false);
    eprintln!(
        "prelude functions: {} allocate nothing, {} only pre-sized containers, {} total",
        none, bounded, total
    );
    assert!(none * 2 > total, "{} of {}", none, total);
    for v in r.alloc.iter().filter(|v| !v.user && v.claim.is_some()) {
        assert!(
            v.proven,
            "prelude claim {} does not hold: {:?}",
            v.function, v.blocking
        );
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// A C compiler, and whether it has AddressSanitizer.
fn compiler(dir: &Path) -> Option<(String, bool)> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    let works = |cc: &str, flags: &[&str]| {
        let bin = dir.join(format!("probe_{}", cc));
        Command::new(cc)
            .args(flags)
            .arg(&probe)
            .arg("-o")
            .arg(&bin)
            .output()
            .is_ok_and(|o| o.status.success())
            && Command::new(&bin)
                .output()
                .is_ok_and(|o| o.status.success())
    };
    for cc in ["clang", "gcc", "cc"] {
        if works(cc, &["-fsanitize=address"]) {
            return Some((cc.to_string(), true));
        }
    }
    ["cc", "gcc", "clang"]
        .into_iter()
        .find(|cc| works(cc, &[]))
        .map(|cc| (cc.to_string(), false))
}

const TRY_PROGRAM: &str = r#"
// Exit codes: 0 when everything fit; 10 + k when the k-th fallible
// allocation reported out-of-memory (the program then cleans up and
// stops).
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    if let ok(w) = vec::try_with_capacity(0, 0) {
        vec::release(addrm(v));
        v = w;
    } else err(e) {
        discard(e);
        vec::release(addrm(v));
        return 10;
    }
    let i: i32 = 0;
    while (i < 100) {
        if let err(e) = vec::try_push(addrm(v), i) {
            discard(e);
            vec::release(addrm(v));
            return 11;
        }
        i = i + 1;
    }
    if let err(e) = vec::try_reserve(addrm(v), 1000) {
        discard(e);
        vec::release(addrm(v));
        return 12;
    }
    let s: Str = str::make();
    if let err(e) = str::try_push_byte(addrm(s), cast(u8, 65)) {
        discard(e);
        str::dispose(addrm(s));
        vec::release(addrm(v));
        return 13;
    }
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    let k: i32 = 0;
    while (k < 50) {
        if let err(e) = hashmap::try_insert(addrm(m), k, k) {
            discard(e);
            hashmap::release_map(addrm(m));
            str::dispose(addrm(s));
            vec::release(addrm(v));
            return 14;
        }
        k = k + 1;
    }
    // SIZE_MAX: `0 - 1` traps since 1.6 (RFC 0033), so wrap explicitly.
    let big: res(Vec[u8], AllocError) = vec::try_with_capacity(cast(u8, 0), math::sub_wrap_usize(cast(usize, 0), cast(usize, 1)));
    if let ok(b) = big {
        vec::release(addrm(b));
        return 2;
    }
    hashmap::release_map(addrm(m));
    vec::release(addrm(v));
    return try_strings(s);
}

fn try_strings(s: Str) -> i32 {
    if let ok(buf) = str::try_with_cap(1) {
        str::push_byte_within(addrm(buf), 65);
        if let err(e) = str::try_push_bytes(addrm(buf), bytes("B\0C")) {
            discard(e);
            let intact = (str::byte_count(addr(buf)) == 1) && (str::byte_at(addr(buf), 0) == 65);
            str::dispose(addrm(buf));
            str::dispose(addrm(s));
            if intact { return 16; }
            return 30;
        }
        // Appending s requires another growth. Failure must leave the
        // original bytes, including the embedded zero, available.
        if let err(e) = str::try_push_str(addrm(buf), addr(s)) {
            discard(e);
            let intact = (str::byte_count(addr(buf)) == 4) && (str::byte_at(addr(buf), 2) == 0);
            str::dispose(addrm(buf));
            str::dispose(addrm(s));
            if intact { return 17; }
            return 4;
        }
        let complete = (str::byte_count(addr(buf)) == 5) && (str::byte_at(addr(buf), 4) == 65);
        str::dispose(addrm(buf));
        str::dispose(addrm(s));
        if !complete { return 5; }
    } else err(e) {
        discard(e);
        str::dispose(addrm(s));
        return 15;
    }
    return 0;
}
"#;

/// The `try_` paths with the failing allocator: every budget gives a
/// clean error exit (no crash, no ASan report), and without failures the
/// program completes; an absurd capacity is an error, not a crash. The
/// infallible `vec::push` traps instead.
#[test]
fn try_apis_report_failure_instead_of_trapping() {
    let dir = tempfile::tempdir().unwrap();
    let Some((cc, asan)) = compiler(dir.path()) else {
        eprintln!("skipping: no C compiler");
        return;
    };
    let fc = dir.path().join("t.fc");
    let c = dir.path().join("t.c");
    std::fs::write(&fc, TRY_PROGRAM).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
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
    let bin = dir.path().join("t");
    let mut cmd = Command::new(&cc);
    cmd.args(["-std=c11", "-g", "-O0", "-DFASTC_ALLOC_FAIL_HOOK", "-I"])
        .arg(workspace_root().join("runtime"));
    if asan {
        cmd.args(["-fsanitize=address", "-fno-omit-frame-pointer"]);
    }
    let math = (!cfg!(target_env = "msvc")).then_some("-lm");
    let built = cmd.arg(&c).arg("-o").arg(&bin).args(math).output().unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = |budget: Option<u32>| {
        let mut r = Command::new(&bin);
        if let Some(b) = budget {
            r.env("FASTC_ALLOC_FAIL_AFTER", b.to_string());
        }
        // Windows supports AddressSanitizer but has no LeakSanitizer.
        let options = if cfg!(windows) {
            "allocator_may_return_null=1"
        } else {
            "detect_leaks=1:allocator_may_return_null=1"
        };
        r.env("ASAN_OPTIONS", options).output().unwrap()
    };
    let full = run(None);
    assert_eq!(
        full.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&full.stderr)
    );
    let mut seen = std::collections::BTreeSet::new();
    let trap_exit = if cfg!(windows) { Some(3) } else { None };
    for budget in 0..40 {
        let o = run(Some(budget));
        let code = o.status.code();
        let err = String::from_utf8_lossy(&o.stderr);
        // A clean error exit, or the trap of an infallible constructor
        // (`vec::new`, `str::make`, `hashmap::new_map`) the budget hit;
        // never a sanitizer report.
        assert!(
            !err.contains("ERROR: AddressSanitizer")
                && (matches!(code, Some(0 | 10..=17))
                    || (code == trap_exit && err.contains("runtime safety check failed"))),
            "budget {}: exit {:?}\n{}",
            budget,
            code,
            err
        );
        if let Some(c) = code {
            seen.insert(c);
        }
    }
    // Every fallible API's error path was taken by some budget.
    for want in [11, 12, 13, 14, 15, 16, 17] {
        assert!(seen.contains(&want), "never failed at {}: {:?}", want, seen);
    }

    // Optimizers may remove an unused allocation/free pair and its
    // null check. SIZE_MAX must still be rejected before allocation.
    let optimized = Command::new(&cc)
        .args(["-std=c11", "-O2", "-I"])
        .arg(workspace_root().join("runtime"))
        .arg(&c)
        .arg("-o")
        .arg(&bin)
        .args(math)
        .output()
        .unwrap();
    assert!(
        optimized.status.success(),
        "{}",
        String::from_utf8_lossy(&optimized.stderr)
    );
    let full = run(None);
    assert_eq!(full.status.code(), Some(0), "{full:?}");

    // The infallible push traps when the allocator fails.
    let trap = "fn main() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), 1);\n    vec::release(addrm(v));\n    return 0;\n}\n";
    std::fs::write(&fc, trap).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(out.status.success());
    let built = Command::new(&cc)
        .args(["-std=c11", "-O0", "-DFASTC_ALLOC_FAIL_HOOK", "-I"])
        .arg(workspace_root().join("runtime"))
        .arg(&c)
        .arg("-o")
        .arg(&bin)
        .args(math)
        .output()
        .unwrap();
    assert!(built.status.success());
    // An empty `vec::new` allocates nothing (#269), so the push makes the
    // first allocation.
    let o = Command::new(&bin)
        .env("FASTC_ALLOC_FAIL_AFTER", "0")
        .output()
        .unwrap();
    assert!(!o.status.success(), "the infallible push should trap");
    let ok = Command::new(&bin).output().unwrap();
    assert!(ok.status.success());
}

/// How many functions of the examples allocate nothing, or only pre-sized
/// containers. Prints the counts; run with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn examples_allocation_is_measured() {
    let root = workspace_root().join("examples");
    let mut files = Vec::new();
    let mut stack = vec![root];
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
    let (mut none, mut bounded, mut total) = (0, 0, 0);
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let Ok((_, _, r)) = fastc::compile_with_policy(
            &src,
            f.to_str().unwrap(),
            fastc::P10Config::standard(),
            &fastc::discharge::DischargeConfig::default(),
            &VerifyPolicy::default(),
        ) else {
            continue;
        };
        let (n, b, t) = fastc::alloc_check::counts(&r.alloc, true);
        none += n;
        bounded += b;
        total += t;
    }
    eprintln!(
        "example functions: {} allocate nothing, {} only pre-sized containers, {} total",
        none, bounded, total
    );
}
