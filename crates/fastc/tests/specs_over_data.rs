//! Vectors and strings in specs and contracts (#270, RFC 0017, since 1.6).
//!
//! - `s.len` is a `Str`'s length; `at(v, i)` / `at(s, i)` read an element
//!   in a contract clause (and only there), with a bounds check that stays;
//! - a `ref(Vec[T])` / `ref(Str)` parameter is a view the verifier models
//!   (length and integer elements), stable only where nothing can write
//!   it: an `mref` alias, a reassigned parameter, a `rawm` read of the
//!   buffer or an `unsafe` block each keep the `@ensures` at runtime;
//! - `vec::get`, `vec::len`, `str::byte_at`, `str::byte_count` of a view
//!   are exact, and a monomorphized prelude function's `@requires` over a
//!   vector's length is a provable call-site obligation;
//! - `vec::as_bytes` / `str::as_bytes` views may only be passed straight
//!   to a call that can't change the vector;
//! - spec files name `Vec`, `Str` and opaque types (`type Store;`), bound
//!   to one struct of src/ by every implementation.
//!
//! Each verifier rule also kills a planted fault (`src/fault.rs`).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use fastc::P10Config;
use fastc::discharge::{
    ContractObligation, DischargeConfig, DischargeReport, ObligationKind, Status,
};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

fn z3() -> bool {
    let ok = fastc::discharge::SmtBackend::detect().is_available();
    if !ok {
        eprintln!("skipping: z3 not on PATH");
    }
    ok
}

/// C compilers on PATH that link ASan and UBSan.
fn compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    let mut out: Vec<String> = Vec::new();
    for cc in ["gcc", "clang"] {
        let bin = dir.join(format!("probe_{cc}"));
        let ok = Command::new(cc)
            .args(["-fsanitize=address,undefined", "-o"])
            .arg(&bin)
            .arg(&probe)
            .output()
            .is_ok_and(|o| o.status.success())
            && Command::new(&bin)
                .output()
                .is_ok_and(|o| o.status.success());
        if ok {
            out.push(cc.to_string());
        }
    }
    out
}

fn config() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

fn compile_at(src: &str, level: VerifyLevel) -> (String, DischargeReport) {
    let (c, _, report) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &config(),
        &VerifyPolicy::at(level),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    (c, report)
}

fn report(src: &str) -> DischargeReport {
    compile_at(src, VerifyLevel::V2).1
}

fn error(src: &str) -> String {
    match fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &DischargeConfig::default(),
        &VerifyPolicy::default(),
    ) {
        Ok(_) => panic!("accepted:\n{}", src),
        Err(e) => format!("{:?}", e),
    }
}

fn of<'r>(
    r: &'r DischargeReport,
    function: &str,
    kind: ObligationKind,
) -> Vec<&'r ContractObligation> {
    r.obligations
        .iter()
        .filter(|o| o.function == function && o.kind == kind)
        .collect()
}

fn status(r: &DischargeReport, function: &str, kind: ObligationKind) -> Vec<String> {
    of(r, function, kind)
        .iter()
        .map(|o| {
            match &o.status {
                Status::Proven { .. } => "proven",
                Status::Disproved { .. } => "disproved",
                Status::Runtime { .. } => "runtime",
                Status::Unknown { .. } => "unknown",
            }
            .to_string()
        })
        .collect()
}

/// Every obligation of `function` of `kind` has status `want`.
fn assert_status(r: &DischargeReport, function: &str, kind: ObligationKind, want: &str, src: &str) {
    let got = status(r, function, kind);
    assert!(
        !got.is_empty(),
        "no {:?} obligation for {}\n{}",
        kind,
        function,
        src
    );
    for (o, s) in of(r, function, kind).iter().zip(&got) {
        assert_eq!(
            s,
            want,
            "{} {:?} `{}`: {:?}\n{}",
            function,
            kind,
            fastc::fmt::expr_to_source(&o.expr),
            o.status,
            src
        );
    }
}

#[derive(Debug, PartialEq)]
enum End {
    Exit(i32),
    Trap,
    Contract,
}

/// Run `src`, compiled at `level`, under ASan and UBSan; each run must end
/// in `want`.
fn run_at(src: &str, level: VerifyLevel, want: End) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ccs = compilers(dir);
    if ccs.is_empty() || cfg!(windows) {
        eprintln!("skipping: no C compiler with ASan and UBSan");
        return;
    }
    let c = dir.join("t.c");
    std::fs::write(&c, compile_at(src, level).0).unwrap();
    for cc in &ccs {
        for opt in ["-O0", "-O2"] {
            let bin = dir.join(format!("t_{}{}", cc, opt));
            let built = Command::new(cc)
                .args([
                    "-std=c11",
                    opt,
                    "-Wall",
                    "-Werror",
                    "-fsanitize=address,undefined",
                    "-fno-sanitize-recover=all",
                    "-I",
                ])
                .arg(workspace_root().join("runtime"))
                .arg(&c)
                .arg("-o")
                .arg(&bin)
                .arg("-lm")
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{} {}: {}",
                cc,
                opt,
                String::from_utf8_lossy(&built.stderr)
            );
            let out = Command::new(&bin)
                .env("ASAN_OPTIONS", "detect_leaks=0")
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !stderr.contains("runtime error") && !stderr.contains("AddressSanitizer"),
                "{} {}: {}\n{}",
                cc,
                opt,
                stderr,
                src
            );
            let end = if stderr.contains("contract violated") {
                End::Contract
            } else if stderr.contains("runtime safety check failed") {
                End::Trap
            } else {
                End::Exit(out.status.code().unwrap_or(-1))
            };
            assert_eq!(end, want, "{} {}\n{}\n{}", cc, opt, stderr, src);
        }
    }
}

// ---------------------------------------------------------------------
// Contract views: typing and runtime
// ---------------------------------------------------------------------

#[test]
fn str_len_and_container_elements_typecheck() {
    // `s.len` anywhere; `at` on a vector or string in clauses.
    report(
        "@requires(i < v.len)
@ensures(result == at(v, i))
fn get(v: ref(Vec[u8]), i: usize) -> u8 {
    return vec::get(v, i);
}

@requires(s.len > 0)
@ensures((result == at(s, 0)) || (s.len > 100))
fn first(s: ref(Str)) -> u8 {
    let n = s.len;
    discard(n);
    return str::byte_at(s, 0);
}

fn main() -> i32 {
    return 0;
}
",
    );
    let e = error(
        "fn f(v: ref(Vec[u8])) -> u8 {
    return at(v, 0);
}

fn main() -> i32 {
    return 0;
}
",
    );
    assert!(e.contains("only in a contract clause"), "{e}");
    assert!(e.contains("vec::get(addr(v), i)"), "{e}");
    let e = error(
        "@requires(at(v, 0).len > 0)
fn f(v: ref(Vec[Str])) -> void {
    return;
}

fn main() -> i32 {
    return 0;
}
",
    );
    assert!(e.contains("vector of integers or `bool`"), "{e}");
}

const CHECKED: &str = "@ensures((result == 0) || (at(s, 0) == 0))
fn wrong(s: ref(Str)) -> u8 {
    return 1;
}

@requires(at(v, i) != 0)
fn reads(v: ref(Vec[u8]), i: usize) -> u8 {
    return 7;
}

fn main() -> i32 {
    let s: Str = str::from_cstr(cstr(\"hi\"));
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 5);
    let a = reads(addr(v), MODE);
    let w = wrong(addr(s));
    str::dispose(addrm(s));
    vec::release(addrm(v));
    return cast(i32, a) + cast(i32, w);
}
";

#[test]
fn clause_views_are_checked_at_runtime() {
    // An `at` in range, then a violated `@ensures`: the contract stops it.
    run_at(
        &CHECKED.replace("MODE", "cast(usize, 0)"),
        VerifyLevel::V2,
        End::Contract,
    );
    // An `at` past the end in a `@requires`: its bounds check traps rather
    // than read past the buffer.
    run_at(
        &CHECKED.replace("MODE", "cast(usize, 3)"),
        VerifyLevel::V2,
        End::Trap,
    );
}

// ---------------------------------------------------------------------
// Proofs over views
// ---------------------------------------------------------------------

const PROVEN: &str = "@requires(i < v.len)
@ensures(result == at(v, i))
fn get(v: ref(Vec[u8]), i: usize) -> u8 {
    return vec::get(v, i);
}

@ensures(result == s.len)
fn count(s: ref(Str)) -> usize {
    return str::byte_count(s);
}

@ensures(result == forall(k in 0..v.len, at(v, k) != 0))
fn all_nonzero(v: ref(Vec[u8])) -> bool {
    let i: usize = 0;
    @invariant(i <= v.len)
    @invariant(forall(k in 0..i, at(v, k) != 0))
    while (i < vec::len(v)) {
        if (vec::get(v, i) == 0) {
            return false;
        }
        i = i + 1;
    }
    return true;
}

@requires(s.len > 0)
@ensures(exists(k in 0..s.len, at(s, k) == result))
fn last_byte(s: ref(Str)) -> u8 {
    let n = str::byte_count(s);
    return str::byte_at(s, n - 1);
}

@ensures(result <= v.len)
fn zeros(v: ref(Vec[i32])) -> usize {
    let n: usize = 0;
    let i: usize = 0;
    @invariant(i <= v.len)
    @invariant(n <= i)
    while (i < v.len) {
        if (vec::get(v, i) == 0) {
            n = n + 1;
        }
        i = i + 1;
    }
    return n;
}

fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 3);
    let s: Str = str::from_cstr(cstr(\"abc\"));
    let w: Vec[i32] = vec::new(0);
    vec::push(addrm(w), 0);
    let t = cast(i32, get(addr(v), 0)) + cast(i32, count(addr(s)));
    let b = all_nonzero(addr(v));
    let l = last_byte(addr(s));
    let z = zeros(addr(w));
    str::dispose(addrm(s));
    vec::release(addrm(v));
    vec::release(addrm(w));
    if (b && (l == 99) && (z == 1)) {
        return t - 6;
    }
    return 1;
}
";

#[test]
fn views_prove_and_run() {
    if !z3() {
        return;
    }
    let r = report(PROVEN);
    for f in ["get", "count", "all_nonzero", "last_byte", "zeros"] {
        assert_status(&r, f, ObligationKind::Ensures, "proven", PROVEN);
    }
    assert_status(
        &r,
        "all_nonzero",
        ObligationKind::InvariantPreserved,
        "proven",
        PROVEN,
    );
    // The prelude's `@requires` at each call: `vec::get`'s `i < v.len`,
    // `copy_range`'s, ...
    for o in r
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::CallSite && !o.function.starts_with("main"))
    {
        assert!(
            matches!(o.status, Status::Proven { .. }),
            "{}: {:?}",
            o.function,
            o.status
        );
    }
    run_at(PROVEN, VerifyLevel::V3, End::Exit(0));
}

#[test]
fn a_wrong_contract_over_elements_is_disproved_with_the_elements() {
    if !z3() {
        return;
    }
    let src = "@requires(v.len > 0)
@ensures(forall(k in 0..v.len, at(v, k) <= result))
fn first(v: ref(Vec[u8])) -> u8 {
    return vec::get(v, 0);
}

fn main() -> i32 {
    return 0;
}
";
    let r = report(src);
    let ob = of(&r, "first", ObligationKind::Ensures)[0];
    let Status::Disproved { model, .. } = &ob.status else {
        panic!("{:?}", ob.status);
    };
    let text = format!("{:?}", model);
    assert!(text.contains("v.len") && text.contains("v[1]"), "{text}");
}

/// A function that can write a vector it reads through a `ref`: nothing
/// past its `@requires` is known about the view.
#[test]
fn a_writable_view_is_not_stable() {
    if !z3() {
        return;
    }
    let cases = [
        // A slice may be the vector's own buffer (`vec::as_bytes`): the
        // no-alias rule does not cover it.
        "@requires((v.len == 1) && (at(v, 0) == 1))
@ensures(at(v, 0) == 1)
fn f(v: ref(Vec[u8]), s: slice(u8)) -> void {
    if s.len > 0 {
        at(s, 0) = 2;
    }
    return;
}",
        // Nor a struct, whose field may be such a slice.
        "struct Holder {
    s: slice(u8),
}

@requires((v.len == 1) && (at(v, 0) == 1))
@ensures(at(v, 0) == 1)
fn f(v: ref(Vec[u8]), h: mref(Holder)) -> void {
    let s: slice(u8) = (deref(h)).s;
    if s.len > 0 {
        at(s, 0) = 2;
    }
    return;
}",
        // `v` points elsewhere after the assignment.
        "@requires(v.len == 1)
@ensures(v.len == 1)
fn f(v: ref(Vec[u8]), w: ref(Vec[u8])) -> void {
    v = w;
    return;
}",
        // The buffer's raw pointer reaches a callee that may write it.
        "fn poke(p: rawm(u8)) -> void {
    discard(p);
}

@requires((v.len == 1) && (at(v, 0) == 1))
@ensures(at(v, 0) == 1)
fn f(v: ref(Vec[u8])) -> void {
    poke((deref(v)).data);
    return;
}",
        // `unsafe` code.
        "@requires(v.len == 1)
@ensures(v.len == 1)
fn f(v: ref(Vec[u8])) -> void {
    unsafe {
        discard(v);
    }
    return;
}",
        // The raw pointer rides in an enum's payload (RFC 0011), to a
        // callee that may write through it.
        "enum H { P(rawm(u8)), N, }

fn wrap(v: ref(Vec[u8])) -> H {
    return H_P((deref(v)).data);
}

fn poke(h: H) -> void {
    discard(h);
}

@requires((v.len == 1) && (at(v, 0) == 1))
@ensures(at(v, 0) == 1)
fn f(v: ref(Vec[u8])) -> void {
    poke(wrap(v));
    return;
}",
        // Or in a struct's field.
        "struct R {
    p: rawm(u8),
}

fn wrap(v: ref(Vec[u8])) -> R {
    return R { p: (deref(v)).data };
}

fn poke(r: R) -> void {
    discard(r);
}

@requires((v.len == 1) && (at(v, 0) == 1))
@ensures(at(v, 0) == 1)
fn f(v: ref(Vec[u8])) -> void {
    poke(wrap(v));
    return;
}",
        // Or out of a `match` arm's binder.
        "enum H { P(rawm(u8)), N, }

fn wrap(v: ref(Vec[u8])) -> H {
    return H_P((deref(v)).data);
}

fn poke(p: rawm(u8)) -> void {
    discard(p);
}

@requires((v.len == 1) && (at(v, 0) == 1))
@ensures(at(v, 0) == 1)
fn f(v: ref(Vec[u8])) -> void {
    match wrap(v) {
        H_P(p) => { poke(p); }
        H_N => {}
    }
    return;
}",
    ];
    for case in cases {
        let src = format!("{}\n\nfn main() -> i32 {{\n    return 0;\n}}\n", case);
        let r = report(&src);
        assert_status(&r, "f", ObligationKind::Ensures, "runtime", &src);
    }
}

/// An `mref` that can only reach its own memory (a primitive, a vector of
/// integers, a string) is disjoint from every `ref` view: the no-alias
/// rule (#286, RFC 0016) makes callers pass them so. The view of a `ref`
/// holds past it; the `mref`'s own only in its `@requires`.
#[test]
fn an_exclusive_mref_keeps_the_ref_views() {
    if !z3() {
        return;
    }
    let src = "@requires(((v.len == 1) && (at(v, 0) == 1)) && (w.len == 0))
@ensures((v.len == 1) && (at(v, 0) == 1))
fn f(v: ref(Vec[u8]), w: mref(Vec[u64]), n: mref(u32)) -> void {
    vec::push(w, 2);
    deref(n) = 3;
    return;
}

@requires(w.len == 0)
@ensures(w.len == 0)
fn g(w: mref(Vec[u8])) -> void {
    vec::push(w, 2);
    return;
}

fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 1);
    let w: Vec[u64] = vec::new(cast(u64, 0));
    let n: u32 = 0;
    f(addr(v), addrm(w), addrm(n));
    vec::release(addrm(w));
    vec::release(addrm(v));
    return 0;
}
";
    let r = report(src);
    assert_status(&r, "f", ObligationKind::Ensures, "proven", src);
    assert_status(&r, "g", ObligationKind::Ensures, "runtime", src);
}

#[test]
fn a_prelude_call_site_is_proven_or_disproved_from_the_view() {
    if !z3() {
        return;
    }
    let src = "fn head(v: ref(Vec[u8])) -> u8 {
    return vec::get(v, 0);
}

@requires(v.len >= 2)
fn tail2(v: ref(Vec[u8])) -> Vec[u8] {
    return vec::copy_range(v, v.len - 2, v.len);
}

fn main() -> i32 {
    return 0;
}
";
    let r = report(src);
    let site = |caller: &str| {
        r.obligations
            .iter()
            .find(|o| o.kind == ObligationKind::CallSite && o.function.starts_with(caller))
            .unwrap_or_else(|| panic!("no call site in {caller}"))
    };
    let head = site("head::");
    let Status::Disproved { model, .. } = &head.status else {
        panic!("{:?}", head.status);
    };
    assert!(format!("{:?}", model).contains("v.len"), "{:?}", model);
    // `copy_range`'s two `@requires` (a generic prelude function, so
    // lowered without its type table).
    let tail: Vec<_> = r
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::CallSite && o.function.starts_with("tail2::"))
        .collect();
    assert_eq!(tail.len(), 2, "{:?}", tail);
    for o in tail {
        assert!(
            matches!(o.status, Status::Proven { .. }),
            "{}: {:?}",
            fastc::fmt::expr_to_source(&o.expr),
            o.status
        );
    }
}

// ---------------------------------------------------------------------
// Slice views in code
// ---------------------------------------------------------------------

#[test]
fn slice_views_run_and_are_passed_straight_to_a_call() {
    run_at(
        "fn count_a(s: slice(u8)) -> usize {
    let n: usize = 0;
    let i: usize = 0;
    while (i < s.len) {
        if (at(s, i) == 97) {
            n = n + 1;
        }
        i = i + 1;
    }
    return n;
}

fn upcase(s: slice(u8)) -> void {
    let i: usize = 0;
    while (i < s.len) {
        at(s, i) = at(s, i) - 32;
        i = i + 1;
    }
}

fn main() -> i32 {
    let line: Str = str::from_cstr(cstr(\"banana\"));
    let a = count_a(str::as_bytes(addrm(line)));
    upcase(str::as_bytes(addrm(line)));
    let b = str::byte_at(addr(line), 0);
    let v: Vec[u8] = vec::new(cast(u8, 0));
    let e = count_a(vec::as_bytes(addrm(v)));
    str::dispose(addrm(line));
    vec::release(addrm(v));
    if ((b == 66) && (e == 0)) {
        return cast(i32, a) - 3;
    }
    return 1;
}
",
        VerifyLevel::V2,
        End::Exit(0),
    );
    let main = |body: &str| {
        format!(
            "fn n(s: slice(u8)) -> usize {{
    return s.len;
}}

fn grow(s: slice(u8), v: mref(Vec[u8])) -> usize {{
    vec::push(v, 1);
    return s.len;
}}

fn keep(s: slice(u8)) -> slice(u8) {{
    return s;
}}

fn main() -> i32 {{
    let v: Vec[u8] = vec::new(cast(u8, 0));
{}
    vec::release(addrm(v));
    return 0;
}}
",
            body
        )
    };
    for (body, want) in [
        (
            "    let s = vec::as_bytes(addrm(v));\n    discard(s);",
            "can only be passed straight to a call",
        ),
        (
            "    let k = grow(vec::as_bytes(addrm(v)), addrm(v));\n    discard(k);",
            "could change the vector",
        ),
        (
            "    let k = keep(vec::as_bytes(addrm(v)));\n    discard(k);",
            "which could hold the view",
        ),
        (
            "    let k = vec::as_bytes(addrm(v)).len;\n    discard(k);",
            "can only be passed straight to a call",
        ),
    ] {
        let e = error(&main(body));
        assert!(e.contains(want), "{body}: {e}");
    }
    report(&main(
        "    let k = n(vec::as_bytes(addrm(v)));\n    discard(k);",
    ));
}

// ---------------------------------------------------------------------
// Spec files
// ---------------------------------------------------------------------

const MANIFEST: &str = "[package]\nname = \"p\"\nversion = \"0.1.0\"\ntype = \"binary\"\n";

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fastc.toml"), MANIFEST).unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn fastc(dir: &Path, args: &[&str]) -> Output {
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
    .lines()
    .map(|l| l.trim_start_matches(|c: char| c.is_whitespace() || "│×".contains(c)))
    .collect::<Vec<_>>()
    .join(" ")
}

const PROTO: &str = "/// A table, defined by the implementation.
type Store;

@ensures(result == ((line.len >= 2) && ((at(line, 0) == 71) && (at(line, 1) == 69))))
spec fn starts_ge(line: ref(Str)) -> bool;

@requires((key.len > 0) && (key.len <= 64))
spec fn store_set(s: mref(Store), key: ref(Str), value: ref(Str)) -> bool;

@ensures(result <= 64)
spec fn store_count(s: ref(Store)) -> u32;

@ensures(result <= v.len)
spec fn zeros(v: ref(Vec[u8])) -> usize;
";

const STORE: &str = "pub struct Table {
    count: u32,
}

pub fn table_new() -> Table {
    return Table { count: 0 };
}

@implements(proto::store_set)
pub fn store_set(s: mref(Table), key: ref(Str), value: ref(Str)) -> bool {
    discard(key);
    discard(value);
    if (deref(s).count >= 64) {
        return false;
    }
    deref(s).count = deref(s).count + 1;
    return true;
}

@implements(proto::store_count)
pub fn store_count(s: ref(Table)) -> u32 {
    let c = deref(s).count;
    if (c > 64) {
        return 64;
    }
    return c;
}
";

const MAIN: &str = "mod store;

@implements(proto::starts_ge)
fn starts_ge(line: ref(Str)) -> bool {
    if (line.len < 2) {
        return false;
    }
    if (str::byte_at(line, 0) != 71) {
        return false;
    }
    return str::byte_at(line, 1) == 69;
}

@implements(proto::zeros)
fn zeros(v: ref(Vec[u8])) -> usize {
    let n: usize = 0;
    let i: usize = 0;
    @invariant(i <= v.len)
    @invariant(n <= i)
    while (i < v.len) {
        if (vec::get(v, i) == 0) {
            n = n + 1;
        }
        i = i + 1;
    }
    return n;
}

fn main() -> i32 {
    let line: Str = str::from_cstr(cstr(\"GET /\"));
    let g = starts_ge(addr(line));
    let t = store::table_new();
    let k: Str = str::from_cstr(cstr(\"k\"));
    let put = store::store_set(addrm(t), addr(k), addr(line));
    let c = store::store_count(addr(t));
    str::dispose(addrm(k));
    str::dispose(addrm(line));
    if (g && put && (c == 1)) {
        return 0;
    }
    return 1;
}
";

#[test]
fn specs_name_vectors_strings_and_opaque_types() {
    let dir = project(&[
        ("specs/proto.fcs", PROTO),
        ("src/store.fc", STORE),
        ("src/main.fc", MAIN),
    ]);
    let approve = fastc(dir.path(), &["spec", "approve", "--yes"]);
    assert!(approve.status.success(), "{}", text(&approve));
    let run = fastc(dir.path(), &["run"]);
    assert!(run.status.success(), "{}", text(&run));
    let check = fastc(dir.path(), &["spec", "check"]);
    assert!(check.status.success(), "{}", text(&check));
    if z3() {
        let prove = fastc(dir.path(), &["prove"]);
        let out = text(&prove);
        for f in ["starts_ge", "zeros"] {
            assert!(
                out.contains(&format!("{f} ")) && !out.contains("DISPROVED"),
                "{out}"
            );
        }
        let json = fastc(dir.path(), &["prove", "--output-format", "json"]);
        let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
        for ob in v["obligations"].as_array().unwrap() {
            let f = ob["function"].as_str().unwrap();
            if (f == "starts_ge" || f == "zeros") && ob["clause"] != "requires" {
                assert_eq!(ob["status"], "proven", "{ob}");
            }
        }
    }
    // The spec file round-trips through `fastc fmt`.
    let fmt = fastc(dir.path(), &["fmt", "--check", "specs/proto.fcs"]);
    assert!(fmt.status.success(), "{}", text(&fmt));
}

#[test]
fn an_opaque_type_is_one_struct_and_never_looked_inside() {
    let spec = "type Store;

spec fn put(s: mref(Store), k: u32) -> bool;

spec fn get(s: ref(Store), k: u32) -> u32;
";
    let src = "struct A {
    n: u32,
}

struct B {
    n: u32,
}

@implements(kv::put)
fn put(s: mref(A), k: u32) -> bool {
    deref(s).n = k;
    return true;
}

@implements(kv::get)
fn get(s: ref(B), k: u32) -> u32 {
    return deref(s).n + k;
}

fn main() -> i32 {
    return 0;
}
";
    let dir = project(&[("specs/kv.fcs", spec), ("src/main.fc", src)]);
    let out = fastc(dir.path(), &["check", "src/main.fc"]);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("binds the opaque type `kv::Store`"),
        "{}",
        text(&out)
    );
    // A type that is not a named one doesn't match an opaque type.
    let dir = project(&[
        ("specs/kv.fcs", spec),
        (
            "src/main.fc",
            &src.replace("fn put(s: mref(A)", "fn put(s: mref(u32)")
                .replace("deref(s).n = k;", "deref(s) = k;"),
        ),
    ]);
    let out = fastc(dir.path(), &["check", "src/main.fc"]);
    assert!(
        text(&out).contains("does not match the signature of spec `kv::put`"),
        "{}",
        text(&out)
    );
    let bad = "type Store;

@ensures(result == s.n)
spec fn peek(s: ref(Store)) -> u32;
";
    let e = fastc::specfile::check_source(bad, "specs/kv.fcs").unwrap_err();
    assert!(format!("{e}").contains("has an opaque type"), "{e}");
}

#[test]
fn spec_types_outside_the_list_are_still_refused() {
    for (spec, want) in [
        ("spec fn f(m: ref(HashMap[u32, u32])) -> u32;\n", "HashMap"),
        ("spec fn f(v: ref(Vec[Point])) -> u32;\n", "Point"),
    ] {
        let e = fastc::specfile::check_source(spec, "specs/s.fcs").unwrap_err();
        assert!(format!("{e:?}").contains(want), "{spec}: {e:?}");
    }
    fastc::specfile::check_source(
        "spec fn f(v: ref(Vec[u8]), s: mref(Str)) -> opt(Vec[i32]);\n",
        "specs/s.fcs",
    )
    .unwrap();
}
