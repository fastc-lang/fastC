//! The no-alias rule for `mref` (#286, RFC 0016, since 1.6): an `mref` is
//! exclusive.
//!
//! - Calls that pass an `mref` beside another reference to the same place
//!   (directly, through a local, a struct, a call's result, an enclosing
//!   struct, a method receiver, a generic function) are rejected, and so
//!   are new borrows while a live local holds a conflicting one.
//! - What stays legal still compiles, and runs cleanly under
//!   AddressSanitizer: disjoint fields, shared `ref`s, passing an `mref`
//!   on, values read from a vector while it is pushed to, references
//!   derived from an `mref`, a reference whose last use is over, storing
//!   `mref`s in a container, and `unsafe` code (exempt).
//! - The verifier uses the rule: a `ref(Vec[T])` parameter keeps its
//!   length beside `mref` parameters of any type the rule covers (the
//!   vector-parser shape of the hard agent tasks, #281), but not beside a
//!   raw pointer, or in a function with `unsafe` code.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::discharge::{DischargeConfig, DischargeReport, Status};
use fastc::{P10Config, compile_with_p10_and_discharge};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// `fastc compile` `source`: the C, or the diagnostics.
fn compile(dir: &Path, name: &str, source: &str) -> Result<PathBuf, String> {
    let src = dir.join(format!("{name}.fc"));
    let c_file = dir.join(format!("{name}.c"));
    std::fs::write(&src, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(c_file)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// `s` without the renderer's gutters and without whitespace.
fn normalise(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !"│×╭╰─·┬".contains(*c))
        .collect()
}

fn rejected(name: &str, source: &str, expected: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    match compile(dir.path(), name, source) {
        Ok(_) => panic!("{name} was accepted; expected `{expected:?}`"),
        Err(e) => {
            for x in expected.iter().chain(&["an `mref` is exclusive"]) {
                assert!(
                    normalise(&e).contains(&normalise(x)),
                    "{name} rejected without `{x}`:\n{e}"
                );
            }
        }
    }
}

fn sanitizing_cc(dir: &Path) -> Option<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    ["cc", "clang", "gcc"].iter().find_map(|cc| {
        Command::new(cc)
            .arg("-fsanitize=address,undefined")
            .arg(&probe)
            .arg("-o")
            .arg(dir.join("probe"))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|_| cc.to_string())
    })
}

/// `source` compiles, and (with a sanitizing C compiler) runs to exit code
/// `expected` with no sanitizer report.
fn accepted_and_clean(name: &str, source: &str, expected: i32) {
    let dir = tempfile::tempdir().unwrap();
    let c =
        compile(dir.path(), name, source).unwrap_or_else(|e| panic!("{name} was rejected:\n{e}"));
    let Some(cc) = sanitizing_cc(dir.path()) else {
        eprintln!("skipping the run of {name}: no C compiler with AddressSanitizer");
        return;
    };
    let bin = dir.path().join(name);
    let build = Command::new(&cc)
        .args(["-std=c11", "-g", "-O0", "-I"])
        .arg(workspace_root().join("runtime"))
        .args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all"])
        .arg(&c)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=0")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        !stderr.contains("AddressSanitizer") && !stderr.contains("runtime error"),
        "{name}: {stderr}"
    );
    assert_eq!(run.status.code(), Some(expected), "{name}: {stderr}");
}

// === Rejected ===

#[test]
fn a_ref_and_an_mref_to_one_vec_in_one_call_are_rejected() {
    rejected(
        "ref_and_mref",
        "fn grow(v: ref(Vec[i32]), w: mref(Vec[i32])) -> usize {
    vec::push(w, 1);
    return vec::len(v);
}
fn main() -> i32 {
    let x: Vec[i32] = vec::new(0);
    let n: usize = grow(addr(x), addrm(x));
    vec::release(addrm(x));
    return cast(i32, n);
}
",
        &[
            "this call to `grow` gets an `mref` to `x` (argument 2 `addrm(x)`) and another \
             reference to it (argument 1 `addr(x)`)",
            "Pass only the `mref`",
        ],
    );
}

#[test]
fn two_mrefs_to_one_place_are_rejected() {
    rejected(
        "two_mrefs",
        "fn swap(a: mref(i32), b: mref(i32)) -> void {
    let t: i32 = deref(a);
    deref(a) = deref(b);
    deref(b) = t;
}
fn main() -> i32 {
    let x: i32 = 1;
    swap(addrm(x), addrm(x));
    return x;
}
",
        &["this call to `swap`"],
    );
    // The same `mref` parameter passed twice.
    rejected(
        "same_param_twice",
        "fn swap(a: mref(i32), b: mref(i32)) -> void {
    let t: i32 = deref(a);
    deref(a) = deref(b);
    deref(b) = t;
}
fn twice(m: mref(i32)) -> void {
    swap(m, m);
}
fn main() -> i32 {
    let x: i32 = 1;
    twice(addrm(x));
    return x;
}
",
        &["an `mref` to `deref(m)`"],
    );
}

#[test]
fn aliases_through_locals_structs_calls_and_enclosing_places_are_rejected() {
    let grow = "fn grow(v: ref(Vec[i32]), w: mref(Vec[i32])) -> usize {
    vec::push(w, 1);
    return vec::len(v);
}
";
    // Through a local reference.
    rejected(
        "via_local",
        &format!(
            "{grow}fn main() -> i32 {{
    let x: Vec[i32] = vec::new(0);
    let r: ref(Vec[i32]) = addr(x);
    let n: usize = grow(r, addrm(x));
    vec::release(addrm(x));
    return cast(i32, n);
}}
"
        ),
        &["argument 1 `r`"],
    );
    // Through a call that returns its argument.
    rejected(
        "via_call",
        &format!(
            "{grow}fn pass(v: ref(Vec[i32])) -> ref(Vec[i32]) {{
    return v;
}}
fn main() -> i32 {{
    let x: Vec[i32] = vec::new(0);
    let n: usize = grow(pass(addr(x)), addrm(x));
    vec::release(addrm(x));
    return cast(i32, n);
}}
"
        ),
        &["this call to `grow`"],
    );
    // Through a struct that holds the `ref`, passed by value.
    rejected(
        "via_struct",
        "struct H {
    v: ref(Vec[i32]),
}
fn grow_h(h: H, w: mref(Vec[i32])) -> usize {
    vec::push(w, 1);
    return vec::len(h.v);
}
fn main() -> i32 {
    let x: Vec[i32] = vec::new(0);
    let h: H = H { v: addr(x) };
    let n: usize = grow_h(h, addrm(x));
    vec::release(addrm(x));
    return cast(i32, n);
}
",
        &["this call to `grow_h`"],
    );
    // A field beside an `mref` to the whole struct.
    rejected(
        "enclosing",
        "struct Box {
    items: Vec[i32],
}
fn grow_b(v: ref(Vec[i32]), b: mref(Box)) -> usize {
    vec::push(addrm(b.items), 1);
    return vec::len(v);
}
fn main() -> i32 {
    let b: Box = Box { items: vec::new(0) };
    let n: usize = grow_b(addr(b.items), addrm(b));
    vec::release(addrm(b.items));
    return cast(i32, n);
}
",
        &["an `mref` to `b`"],
    );
    // A reference derived from an `mref` parameter, beside it.
    rejected(
        "derived",
        "struct P {
    a: i32,
    b: i32,
}
fn set(dst: mref(P), src: ref(i32)) -> void {
    dst.b = deref(src);
}
fn f(p: mref(P)) -> void {
    set(p, addr(p.a));
}
fn main() -> i32 {
    let p: P = P { a: 1, b: 2 };
    f(addrm(p));
    return p.b;
}
",
        &["an `mref` to `deref(p)`"],
    );
}

#[test]
fn prelude_calls_on_one_container_twice_are_rejected() {
    rejected(
        "extend_self",
        "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::extend(addrm(v), addr(v));
    vec::release(addrm(v));
    return 0;
}
",
        &["this call to `vec::extend`", "vec::clone(addr(v))"],
    );
    rejected(
        "push_str_self",
        "fn main() -> i32 {
    let s: Str = str::from_cstr(cstr(\"ab\"));
    str::push_str(addrm(s), addr(s));
    str::dispose(addrm(s));
    return 0;
}
",
        &["this call to `str::push_str`"],
    );
}

#[test]
fn a_struct_literal_with_overlapping_fields_is_rejected() {
    rejected(
        "literal",
        "struct Parser {
    input: ref(Vec[u8]),
    out: mref(Vec[u8]),
}
fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    let p: Parser = Parser { input: addr(v), out: addrm(v) };
    discard(p);
    vec::release(addrm(v));
    return 0;
}
",
        &["this struct literal gets an `mref` to `v` (field `out`"],
    );
}

#[test]
fn a_borrow_while_a_live_local_holds_a_conflicting_one_is_rejected() {
    // A `ref` still used after an `mref` to the same place.
    rejected(
        "ref_then_mref",
        "fn bump(x: mref(i32)) -> void {
    deref(x) = deref(x) + 1;
}
fn main() -> i32 {
    let x: i32 = 1;
    let r: ref(i32) = addr(x);
    bump(addrm(x));
    return deref(r);
}
",
        &[
            "`addrm(x)` while `r` still holds a reference to `x` (used again at line 8)",
            "Finish using `r` first",
        ],
    );
    // An `mref` local still used after a `ref` to the same place.
    rejected(
        "mref_then_ref",
        "fn main() -> i32 {
    let x: i32 = 1;
    let m: mref(i32) = addrm(x);
    let y: i32 = deref(addr(x));
    deref(m) = y + 1;
    return x;
}
",
        &["`addr(x)` while `m` holds an `mref` to `x` (used again at line 5)"],
    );
    // A reference used in the next iteration of a loop.
    rejected(
        "loop",
        "fn bump(x: mref(i32)) -> void {
    deref(x) = deref(x) + 1;
}
fn main() -> i32 {
    let x: i32 = 1;
    let r: ref(i32) = addr(x);
    let total: i32 = 0;
    let k: i32 = 0;
    while k < 3 {
        total = total + deref(r);
        bump(addrm(x));
        k = k + 1;
    }
    return total;
}
",
        &["`addrm(x)` while `r` still holds a reference to `x`"],
    );
}

#[test]
fn methods_and_generic_functions_are_checked_too() {
    rejected(
        "method",
        "struct C {
    n: i32,
}
impl C {
    fn absorb(self: ref(C), other: mref(C)) -> void {
        other.n = other.n + self.n;
    }
}
fn main() -> i32 {
    let c: C = C { n: 1 };
    c.absorb(addrm(c));
    return c.n;
}
",
        &["this call to `absorb`"],
    );
    rejected(
        "generic",
        "fn swap[T](a: mref(T), b: mref(T)) -> void {
    let t: T = deref(a);
    deref(a) = deref(b);
    deref(b) = t;
}
fn main() -> i32 {
    let x: i32 = 1;
    swap(addrm(x), addrm(x));
    return x;
}
",
        &["this call to `swap`"],
    );
    // A function value is called like any other function.
    rejected(
        "fn_value",
        "fn add_to(a: mref(i32), b: mref(i32)) -> void {
    deref(a) = deref(a) + deref(b);
}
fn apply(f: fn(mref(i32), mref(i32)) -> void, x: mref(i32)) -> void {
    f(x, x);
}
fn main() -> i32 {
    let x: i32 = 1;
    apply(add_to, addrm(x));
    return x;
}
",
        &["this call to `f`"],
    );
}

// === Accepted ===

#[test]
fn disjoint_and_shared_borrows_are_accepted_and_run_cleanly() {
    accepted_and_clean(
        "legal",
        "struct P {
    a: i32,
    b: i32,
}
fn add(dst: mref(i32), src: ref(i32)) -> void {
    deref(dst) = deref(dst) + deref(src);
}
fn both(a: ref(Vec[i32]), b: ref(Vec[i32])) -> usize {
    return vec::len(a) + vec::len(b);
}
fn bump_all(p: mref(P)) -> void {
    add(addrm(p.a), addr(p.b));
    add(addrm(p.b), addr(p.a));
}
fn main() -> i32 {
    let p: P = P { a: 1, b: 2 };
    add(addrm(p.a), addr(p.b));
    bump_all(addrm(p));
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 5);
    vec::push(addrm(v), vec::get(addr(v), 0));
    vec::push(addrm(v), cast(i32, vec::len(addr(v))));
    let n: usize = both(addr(v), addr(v));
    let r: ref(i32) = addr(p.a);
    let seen: i32 = deref(r);
    add(addrm(p.a), addr(p.b));
    let w: i32 = vec::get(addr(v), 2);
    vec::release(addrm(v));
    return (p.a + seen) + (w + cast(i32, n));
}
",
        // p.a = 3; bump_all: a = 5, b = 7; seen = 5; then a = 12;
        // v = [5, 5, 2], so n = 6 and w = 2.
        12 + 5 + 2 + 6,
    );
}

#[test]
fn derived_references_and_stored_mrefs_are_accepted_and_run_cleanly() {
    accepted_and_clean(
        "derived",
        "struct P {
    a: i32,
    b: i32,
}
fn bump(x: mref(i32)) -> void {
    deref(x) = deref(x) + 1;
}
fn via(m: mref(P)) -> i32 {
    let r: ref(i32) = addr(m.a);
    let before: i32 = deref(r);
    bump(addrm(m.b));
    bump(m.a_ref());
    return before + deref(r);
}
impl P {
    fn a_ref(self: mref(P)) -> mref(i32) {
        return addrm(self.a);
    }
}
fn main() -> i32 {
    let p: P = P { a: 1, b: 2 };
    let total: i32 = via(addrm(p));
    let x: i32 = 10;
    let y: i32 = 20;
    let ms: Vec[mref(i32)] = vec::new(addrm(x));
    vec::push(addrm(ms), addrm(y));
    let after: i32 = x;
    bump(vec::get(addr(ms), 0));
    vec::release(addrm(ms));
    return (total + y) + after;
}
",
        // via: before = 1, a becomes 2: 1 + 2 = 3; y = 21; x = 10.
        3 + 21 + 10,
    );
}

#[test]
fn unsafe_code_is_exempt() {
    let dir = tempfile::tempdir().unwrap();
    compile(
        dir.path(),
        "exempt",
        "fn grow(v: ref(Vec[i32]), w: mref(Vec[i32])) -> usize {
    vec::push(w, 1);
    return vec::len(v);
}
fn main() -> i32 {
    let x: Vec[i32] = vec::new(0);
    let n: usize = cast(usize, 0);
    unsafe {
        n = grow(addr(x), addrm(x));
    }
    vec::release(addrm(x));
    return cast(i32, n);
}
",
    )
    .unwrap_or_else(|e| panic!("unsafe code is exempt from the rule:\n{e}"));
}

// === The verifier's assumption ===

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn report(src: &str) -> DischargeReport {
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    compile_with_p10_and_discharge(src, "t.fc", false, P10Config::standard(), &cfg)
        .unwrap_or_else(|e| panic!("{e:?}\n{src}"))
        .2
}

fn statuses<'a>(r: &'a DischargeReport, func: &str) -> Vec<(String, &'a Status)> {
    let mut out: Vec<(String, &Status)> = r
        .obligations
        .iter()
        .filter(|o| o.function == func || o.function.starts_with(&format!("{func}::")))
        .map(|o| (format!("{} {:?}", o.function, o.kind), &o.status))
        .collect();
    out.extend(
        r.checks
            .iter()
            .filter(|c| c.function == func)
            .map(|c| (format!("{} {:?}", c.function, c.kind), &c.status)),
    );
    out
}

fn all_proven(r: &DischargeReport, func: &str) -> bool {
    let all = statuses(r, func);
    assert!(!all.is_empty(), "nothing reported for {func}");
    all.iter().all(|(_, s)| matches!(s, Status::Proven { .. }))
}

/// The vector-parser shape of the hard agent tasks (#281): read a
/// `ref(Vec[u8])` while pushing to `mref` outputs of the same element
/// type (and of others, and a user struct). Before 1.6 the input's length
/// was not tracked beside `out`; now every bounds obligation is proven.
#[test]
fn a_ref_vec_keeps_its_length_beside_mref_parameters() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
struct Stats {
    fields: usize,
    longest: usize,
}

struct Holder {
    fd: rawm(u8),
}

fn touch(h: mref(Holder)) {
    discard(h.fd);
}

@ensures(result >= -1)
fn split(line: ref(Vec[u8]), out: mref(Vec[u8]), lens: mref(Vec[usize]), st: mref(Stats)) -> i64 {
    vec::clear(out);
    vec::clear(lens);
    let n = vec::len(line);
    let cur: usize = 0;
    let i: usize = 0;
    @invariant(i <= n)
    @invariant(cur <= i)
    while i < n {
        let c = vec::get(line, i);
        if c == 44 {
            vec::push(lens, cur);
            st.fields = st.fields + 1;
            cur = 0;
        } else {
            vec::push(out, c);
            cur += 1;
        }
        i += 1;
    }
    vec::push(lens, cur);
    return 0;
}

fn beside_raw(line: ref(Vec[u8]), h: mref(Holder)) -> u8 {
    if vec::len(line) == 0 {
        return 0;
    }
    touch(h);
    return vec::get(line, 0);
}

fn with_unsafe(line: ref(Vec[u8]), out: mref(Vec[u8])) -> u8 {
    if vec::len(line) == 0 {
        return 0;
    }
    unsafe {
        vec::clear(out);
    }
    return vec::get(line, 0);
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    // Every obligation of `split` except the field counter's overflow.
    let open: Vec<_> = statuses(&r, "split")
        .into_iter()
        .filter(|(_, s)| !matches!(s, Status::Proven { .. }))
        .collect();
    assert!(
        open.iter().all(|(what, _)| what.contains("Overflow")),
        "{open:?}"
    );
    assert!(
        statuses(&r, "split")
            .iter()
            .any(|(what, s)| what.contains("vec__get") && matches!(s, Status::Proven { .. })),
        "the read of `line` is proven"
    );
    // A struct with a raw pointer is outside the rule (a call that gets
    // one may change the length), and so is a body with `unsafe` code.
    assert!(!all_proven(&r, "beside_raw"));
    assert!(!all_proven(&r, "with_unsafe"));
}
