//! Escaping references (#207) and read-only prelude struct fields (#208),
//! since 1.5 (RFC 0007).
//!
//! - Programs whose references to locals outlive them are rejected: the
//!   issue's example, and the same escape through a by-value parameter, a
//!   call that returns its argument, `opt`, a struct, a `Vec` of
//!   references, a store through an `mref` parameter, a setter call, a
//!   method on a local, an inner scope, a loop body and an `if let`.
//! - Programs that use references correctly still compile, and run
//!   cleanly under AddressSanitizer with stack-use-after-return detection.
//!   A control program that escapes through a raw pointer in `unsafe`
//!   code (which the check leaves to its author) shows the sanitizer
//!   setup does catch a dangling stack reference.
//! - `Vec` / `HashMap` / `Deque` / `regex::Regex` fields can be read but not
//!   written outside the prelude (except in `unsafe`), and `vec::release`
//!   leaves an empty vec behind.
//!
//! Runtime tests are skipped (with a message) when no C compiler with
//! AddressSanitizer is installed.

use std::path::{Path, PathBuf};
use std::process::Command;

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

/// `s` without the diagnostic renderer's gutters and line breaks, and
/// without whitespace (a long message may wrap anywhere).
fn normalise(s: &str) -> String {
    s.lines()
        .map(|l| l.trim_start_matches(|c: char| c.is_whitespace() || "│×".contains(c)))
        .collect::<String>()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn rejected(name: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    match compile(dir.path(), name, source) {
        Ok(_) => panic!("{name} was accepted; expected `{expected}`"),
        Err(e) => assert!(
            normalise(&e).contains(&normalise(expected)),
            "{name} rejected without `{expected}`:\n{e}"
        ),
    }
}

/// The C compilers (`gcc`, `clang`) that build and run a program with
/// `-fsanitize=address,undefined`.
fn sanitizing_compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    ["gcc", "clang"]
        .into_iter()
        .filter(|cc| {
            let bin = dir.join(format!("probe_{cc}"));
            Command::new(cc)
                .args(["-fsanitize=address,undefined"])
                .arg(&probe)
                .arg("-o")
                .arg(&bin)
                .output()
                .is_ok_and(|o| o.status.success())
                && Command::new(&bin)
                    .output()
                    .is_ok_and(|o| o.status.success())
        })
        .map(String::from)
        .collect()
}

/// Compile `source` and run it under each sanitizing C compiler, with
/// stack-use-after-return and use-after-scope detection: `(compiler,
/// exit code, stderr)` per build. `None` when there is no such compiler.
fn run_sanitized(name: &str, source: &str) -> Option<Vec<(String, Option<i32>, String)>> {
    let dir = tempfile::tempdir().unwrap();
    let ccs = sanitizing_compilers(dir.path());
    if ccs.is_empty() {
        eprintln!("skipping {name}: no C compiler with -fsanitize=address,undefined");
        return None;
    }
    let c_file = compile(dir.path(), name, source).unwrap_or_else(|e| panic!("{name}:\n{e}"));
    let mut runs = Vec::new();
    for cc in ccs {
        let bin = dir.path().join(format!("{name}_{cc}"));
        let out = Command::new(&cc)
            .args(["-std=c11", "-g", "-I"])
            .arg(workspace_root().join("runtime"))
            .args([
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
                "-fno-omit-frame-pointer",
            ])
            .arg(&c_file)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{cc} {name}.c failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = Command::new(&bin)
            .env(
                "ASAN_OPTIONS",
                "detect_leaks=0:detect_stack_use_after_return=1",
            )
            .output()
            .unwrap();
        runs.push((
            cc,
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Some(runs)
}

/// The program runs cleanly under the sanitizers and exits `expected`.
fn assert_clean(name: &str, source: &str, expected: i32) {
    for (cc, code, stderr) in run_sanitized(name, source).into_iter().flatten() {
        assert!(
            !stderr.contains("AddressSanitizer") && !stderr.contains("runtime error"),
            "{cc}: {name}: sanitizer report:\n{stderr}"
        );
        assert_eq!(code, Some(expected), "{cc}: {name}:\n{stderr}");
    }
}

// --- #207: rejected escapes ---

const RETURNS: &str = "returns a reference to local";

#[test]
fn issue_207_example_is_rejected() {
    rejected(
        "issue_207",
        "fn f() -> ref(i32) { let x: i32 = 7; let r: ref(i32) = addr(x); return r; }\n\
         fn main() -> i32 { return deref(f()); }\n",
        "returns a reference to local `x`, which does not outlive this function",
    );
}

#[test]
fn a_reference_to_a_by_value_parameter_is_rejected() {
    rejected(
        "param_value",
        "fn f(x: i32) -> ref(i32) { return addr(x); }\n\
         fn main() -> i32 { return deref(f(3)); }\n",
        "returns a reference to local `x`",
    );
}

#[test]
fn a_reference_returned_through_a_call_is_rejected() {
    rejected(
        "through_call",
        "fn id(r: ref(i32)) -> ref(i32) { return r; }\n\
         fn f() -> ref(i32) { let x: i32 = 7; return id(addr(x)); }\n\
         fn main() -> i32 { return deref(f()); }\n",
        "returns a reference to local `x`",
    );
}

#[test]
fn a_reference_in_an_opt_a_res_or_a_struct_is_rejected() {
    rejected(
        "in_opt",
        "fn f() -> opt(ref(i32)) { let x: i32 = 7; return some(addr(x)); }\n\
         fn main() -> i32 { if let some(r) = f() { return deref(r); } return 0; }\n",
        RETURNS,
    );
    rejected(
        "in_res",
        "enum E { Bad, }\n\
         fn f() -> res(ref(i32), E) { let x: i32 = 7; return ok(addr(x)); }\n\
         fn main() -> i32 { if let ok(r) = f() { return deref(r); } return 0; }\n",
        RETURNS,
    );
    rejected(
        "in_struct",
        "struct H { r: ref(i32), }\n\
         fn f() -> H { let x: i32 = 7; let h: H = H { r: addr(x) }; return h; }\n\
         fn main() -> i32 { let h: H = f(); return deref(h.r); }\n",
        RETURNS,
    );
}

#[test]
fn a_reference_to_an_array_element_or_a_field_is_rejected() {
    rejected(
        "array_element",
        "struct B { a: arr(i32, 3), }\n\
         fn f(b: B) -> ref(i32) { return addr(at(b.a, 1)); }\n\
         fn main() -> i32 { return 0; }\n",
        "returns a reference to local `b`",
    );
    rejected(
        "field_of_value_param",
        "struct P { a: i32, }\n\
         fn f(p: P) -> ref(i32) { return addr(p.a); }\n\
         fn main() -> i32 { let p: P = P { a: 1 }; return deref(f(p)); }\n",
        "returns a reference to local `p`",
    );
}

#[test]
fn a_vec_of_references_to_locals_is_rejected() {
    rejected(
        "vec_of_refs",
        "fn f() -> Vec[ref(i32)] {\n\
             let x: i32 = 7;\n\
             let v: Vec[ref(i32)] = vec::new(addr(x));\n\
             vec::push(addrm(v), addr(x));\n\
             return v;\n\
         }\n\
         fn main() -> i32 { let v: Vec[ref(i32)] = f(); return deref(vec::get(addr(v), cast(usize, 0))); }\n",
        RETURNS,
    );
}

#[test]
fn a_store_through_an_mref_parameter_is_rejected() {
    rejected(
        "store_param",
        "struct H { r: ref(i32), }\n\
         fn set(h: mref(H)) -> void { let x: i32 = 5; h.r = addr(x); }\n\
         fn main() -> i32 { let y: i32 = 1; let h: H = H { r: addr(y) }; set(addrm(h)); return deref(h.r); }\n",
        "stores a reference to local `x` into memory the caller owns",
    );
    rejected(
        "store_out_param",
        "fn set(out: mref(ref(i32))) -> void { let x: i32 = 5; deref(out) = addr(x); }\n\
         fn main() -> i32 { let y: i32 = 1; let r: ref(i32) = addr(y); set(addrm(r)); return deref(r); }\n",
        "stores a reference to local `x` into memory the caller owns",
    );
}

#[test]
fn a_call_that_may_store_a_local_reference_is_rejected() {
    rejected(
        "setter_call",
        "struct H { r: ref(i32), }\n\
         fn set(h: mref(H), r: ref(i32)) -> void { h.r = r; }\n\
         fn fill(h: mref(H)) -> void { let x: i32 = 5; set(h, addr(x)); }\n\
         fn main() -> i32 { let y: i32 = 1; let h: H = H { r: addr(y) }; fill(addrm(h)); return deref(h.r); }\n",
        "this call to `set` may store a reference to local `x` into memory the caller owns",
    );
    rejected(
        "push_into_outer_vec",
        "fn main() -> i32 {\n\
             let y: i32 = 1;\n\
             let v: Vec[ref(i32)] = vec::new(addr(y));\n\
             if (y == 1) { let x: i32 = 2; vec::push(addrm(v), addr(x)); }\n\
             let n: i32 = deref(vec::get(addr(v), cast(usize, 0)));\n\
             vec::release(addrm(v));\n\
             return n;\n\
         }\n",
        "this call to `vec::push` may store a reference to local `x` in `v`, which outlives it",
    );
}

#[test]
fn a_method_returning_a_reference_into_a_local_is_rejected() {
    rejected(
        "method_on_local",
        "struct P { a: i32, }\n\
         impl P { fn first(self: ref(P)) -> ref(i32) { return addr(self.a); } }\n\
         fn f() -> ref(i32) { let p: P = P { a: 1 }; return p.first(); }\n\
         fn main() -> i32 { return deref(f()); }\n",
        "returns a reference to local `p`",
    );
}

#[test]
fn a_reference_kept_past_its_scope_is_rejected() {
    rejected(
        "inner_block",
        "fn main() -> i32 {\n\
             let a: i32 = 1;\n\
             let r: ref(i32) = addr(a);\n\
             if (a == 1) { let y: i32 = 9; r = addr(y); }\n\
             return deref(r);\n\
         }\n",
        "stores a reference to local `y` in `r`, which outlives it",
    );
    rejected(
        "loop_body",
        "fn main() -> i32 {\n\
             let a: i32 = 1;\n\
             let r: ref(i32) = addr(a);\n\
             let i: i32 = 0;\n\
             while (i < 3) { let y: i32 = i; r = addr(y); i = (i + 1); }\n\
             return deref(r);\n\
         }\n",
        "stores a reference to local `y` in `r`, which outlives it",
    );
    rejected(
        "for_body",
        "fn main() -> i32 {\n\
             let a: i32 = 1;\n\
             let r: ref(i32) = addr(a);\n\
             for (let i: i32 = 0; i < 3; i = (i + 1)) { r = addr(i); }\n\
             return deref(r);\n\
         }\n",
        "stores a reference to local `i` in `r`, which outlives it",
    );
    rejected(
        "if_let_binding",
        "fn main() -> i32 {\n\
             let a: i32 = 1;\n\
             let r: ref(i32) = addr(a);\n\
             let o: opt(i32) = some(5);\n\
             if let some(v) = o { r = addr(v); }\n\
             return deref(r);\n\
         }\n",
        "stores a reference to local `v` in `r`, which outlives it",
    );
}

#[test]
fn a_writable_reference_as_a_type_argument_is_rejected() {
    rejected(
        "writable_type_arg",
        "struct H { r: ref(i32), }\n\
         fn main() -> i32 {\n\
             let y: i32 = 1;\n\
             let h: H = H { r: addr(y) };\n\
             let v: Vec[mref(H)] = vec::new(addrm(h));\n\
             vec::release(addrm(v));\n\
             return 0;\n\
         }\n",
        "type argument `T = mref(H)` holds a writable reference",
    );
}

#[test]
fn escapes_in_unsafe_code_through_references_are_rejected_too() {
    // `unsafe` allows raw pointers, not dangling references.
    rejected(
        "unsafe_ref",
        "fn f() -> ref(i32) { let x: i32 = 7; unsafe { return addr(x); } }\n\
         fn main() -> i32 { return deref(f()); }\n",
        RETURNS,
    );
}

// --- #207: accepted programs run cleanly ---

#[test]
fn references_derived_from_parameters_run_cleanly() {
    assert_clean(
        "from_params",
        r#"
struct P {
    a: i32,
    b: i32,
}

struct H {
    r: ref(i32),
}

impl P {
    fn second(self: ref(P)) -> ref(i32) {
        return addr(self.b);
    }
}

fn pick(p: ref(P), first: bool) -> ref(i32) {
    if (first) {
        return addr(p.a);
    }
    return addr(p.b);
}

fn id[T](x: T) -> T {
    return x;
}

fn first_some(a: opt(ref(i32)), b: ref(i32)) -> ref(i32) {
    return unwrap_or(a, b);
}

fn set(h: mref(H), r: ref(i32)) -> void {
    h.r = r;
}

fn wrap(r: ref(i32)) -> H {
    return H { r: r };
}

fn main() -> i32 {
    let p: P = P { a: 1, b: 2 };
    let r: ref(i32) = id(pick(addr(p), false));
    let s: ref(i32) = first_some(none(ref(i32)), addr(p.a));
    let t: ref(i32) = p.second();
    let y: i32 = 10;
    let h: H = wrap(addr(y));
    set(addrm(h), addr(p.a));
    return (((deref(r) + deref(s)) + deref(t)) + deref(h.r));
}
"#,
        6,
    );
}

#[test]
fn references_to_locals_used_within_their_scope_run_cleanly() {
    assert_clean(
        "local_scopes",
        r#"
struct H {
    r: ref(i32),
}

fn bump(x: mref(i32)) -> void {
    deref(x) = (deref(x) + 1);
}

// A parameter variable and the body's own locals live equally long.
fn reuse(r: ref(i32)) -> i32 {
    let x: i32 = 2;
    r = addr(x);
    return deref(r);
}

fn sum(v: ref(Vec[ref(i32)])) -> i32 {
    let s: i32 = 0;
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        s = (s + deref(vec::get(v, i)));
        i = (i + cast(usize, 1));
    }
    return s;
}

fn main() -> i32 {
    let a: i32 = 1;
    let b: i32 = 2;
    let refs: Vec[ref(i32)] = vec::new(addr(a));
    vec::push(addrm(refs), addr(b));
    let total: i32 = sum(addr(refs));
    vec::release(addrm(refs));
    let k: i32 = 0;
    while (k < 3) {
        let tmp: i32 = k;
        // (Bumped before `h` borrows it: an `mref` is exclusive, #286.)
        bump(addrm(tmp));
        let h: H = H { r: addr(tmp) };
        total = (total + deref(h.r));
        k = (k + 1);
    }
    let outer: ref(i32) = addr(a);
    {
        let c: i32 = 4;
        let inner: ref(i32) = addr(c);
        total = (total + deref(inner));
        inner = outer;
        total = (total + deref(inner));
    }
    return (total + reuse(addr(a)));
}
"#,
        15,
    );
}

#[test]
fn control_an_unsafe_raw_pointer_escape_is_caught_by_the_sanitizer() {
    // A raw pointer is outside the check (dereferencing it needs
    // `unsafe`). This program dangles on purpose, to show that the
    // sanitizer setup above does see a stack use after return.
    let src = r#"
fn f() -> raw(i32) {
    let x: i32 = 7;
    unsafe {
        return cast(raw(i32), addr(x));
    }
}

fn main() -> i32 {
    let p: raw(i32) = f();
    unsafe {
        return deref(p);
    }
}
"#;
    for (cc, _, stderr) in run_sanitized("control", src).into_iter().flatten() {
        // clang's ASan reports a stack use after return; gcc returns a
        // null pointer for the address of a local, which UBSan reports.
        assert!(
            stderr.contains("stack-use-after-return") || stderr.contains("null pointer"),
            "{cc}: the sanitizer missed a dangling stack pointer:\n{stderr}"
        );
    }
}

// --- #208: read-only prelude struct fields ---

const READ_ONLY: &str = "its fields are read-only outside the prelude";

#[test]
fn issue_208_vec_len_write_is_rejected() {
    rejected(
        "vec_len",
        "fn main() -> i32 { let v: Vec[i32] = vec::new(0); vec::push(addrm(v), 1); \
         v.len = cast(usize, 100); return vec::get(addr(v), cast(usize, 50)); }\n",
        "cannot assign to field `len` of `Vec`: its fields are read-only outside the prelude",
    );
}

#[test]
fn every_write_to_a_sealed_field_is_rejected() {
    rejected(
        "vec_data",
        "fn main() -> i32 { let v: Vec[i32] = vec::new(0); let w: Vec[i32] = vec::new(0); \
         v.data = w.data; return 0; }\n",
        "cannot assign to field `data` of `Vec`",
    );
    rejected(
        "vec_through_mref",
        "fn grow(v: mref(Vec[i32])) -> void { v.cap = cast(usize, 100); }\n\
         fn main() -> i32 { let v: Vec[i32] = vec::new(0); grow(addrm(v)); return 0; }\n",
        "cannot assign to field `cap` of `Vec`",
    );
    rejected(
        "vec_addrm",
        "fn main() -> i32 { let v: Vec[i32] = vec::new(0); let n: mref(usize) = addrm(v.len); \
         deref(n) = cast(usize, 100); return 0; }\n",
        "cannot take a mutable reference to field `len` of `Vec`",
    );
    rejected(
        "vec_literal",
        "fn main() -> i32 { let v: Vec[i32] = vec::new(0); \
         let w: Vec[i32] = Vec { data: v.data, len: cast(usize, 100), cap: cast(usize, 100) }; \
         return vec::get(addr(w), cast(usize, 50)); }\n",
        "cannot build a `Vec` with a struct literal outside the prelude",
    );
    rejected(
        "hashmap_len",
        "fn main() -> i32 { let m: HashMap[i32, i32] = hashmap::new_map(0, 0); \
         m.len = cast(usize, 3); return 0; }\n",
        "cannot assign to field `len` of `HashMap`",
    );
    rejected(
        "deque_head",
        "fn main() -> i32 { let d: Deque[i32] = deque::new(0); \
         d.head = cast(usize, 7); return 0; }\n",
        "cannot assign to field `head` of `Deque`",
    );
    rejected(
        "regex_code",
        "use regex::Regex;\nfn f(r: mref(Regex)) -> void { vec::push(addrm(r.code), 99); }\n\
         fn main() -> i32 { return 0; }\n",
        "cannot take a mutable reference to field `code` of `regex::Regex`",
    );
    rejected(
        "tcp_conn_handle",
        "fn steal(c: mref(TcpConn)) -> void { c.handle = cast(i64, 3); }\n\
         fn main() -> i32 { return 0; }\n",
        "cannot assign to field `handle` of `TcpConn`",
    );
    rejected(
        "tcp_listener_handle",
        "fn f(l: mref(TcpListener)) -> void { let h: mref(i64) = addrm(l.handle); \
         deref(h) = cast(i64, 3); }\nfn main() -> i32 { return 0; }\n",
        "cannot take a mutable reference to field `handle` of `TcpListener`",
    );
    rejected(
        "csv_reader_pos",
        "fn f(r: mref(CsvReader)) -> void { r.pos = cast(usize, 9); }\n\
         fn main() -> i32 { return 0; }\n",
        "cannot assign to field `pos` of `CsvReader`",
    );
    rejected(
        "for_step",
        "fn main() -> i32 { let v: Vec[i32] = vec::new(0); \
         for (let i: i32 = 0; i < 3; v.len = cast(usize, 9)) { i = 9; } return 0; }\n",
        READ_ONLY,
    );
}

#[test]
fn reading_sealed_fields_and_unsafe_construction_still_work() {
    // Reading a field is fine; `unsafe` may build a Vec around a buffer
    // it owns (an FFI need), which the prelude then manages.
    assert_clean(
        "sealed_reads",
        r#"
use mem::alloc;

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 4);
    let n: usize = v.len;
    let c: usize = v.cap;
    vec::release(addrm(v));
    let w: Vec[i32] = vec::new(0);
    unsafe {
        let buf: rawm(u8) = alloc((cast(usize, 2) * sizeof(i32)));
        w = Vec { data: cast(rawm(i32), buf), len: cast(usize, 0), cap: cast(usize, 2) };
    }
    vec::push(addrm(w), 5);
    let x: i32 = vec::get(addr(w), cast(usize, 0));
    vec::release(addrm(w));
    return ((cast(i32, n) + cast(i32, c)) + x);
}
"#,
        10,
    );
}

#[test]
fn a_released_vec_is_empty_not_dangling() {
    // Since 1.5 `vec::release` leaves the vec empty: a second release
    // frees nothing, a push allocates afresh, and a read past the end
    // traps on `vec::get`'s contract instead of reading freed memory.
    // (A release of a local consumes it, so these go through an `mref`;
    // see tests/heap_ownership.rs, #217.)
    assert_clean(
        "release_reuse",
        r#"
fn reuse(v: mref(Vec[i32])) -> i32 {
    vec::release(v);
    vec::release(v);
    let n: usize = vec::len(addr(deref(v)));
    vec::push(v, 2);
    return (vec::get(addr(deref(v)), cast(usize, 0)) + cast(i32, n));
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    let x: i32 = reuse(addrm(v));
    vec::release(addrm(v));
    return x;
}
"#,
        2,
    );
    for (cc, code, stderr) in run_sanitized(
        "release_get",
        "fn get_after(v: mref(Vec[i32])) -> i32 { vec::release(v); \
         return vec::get(addr(deref(v)), cast(usize, 0)); }\n\
         fn main() -> i32 { let v: Vec[i32] = vec::new(0); vec::push(addrm(v), 1); \
         return get_after(addrm(v)); }\n",
    )
    .into_iter()
    .flatten()
    {
        assert!(
            !stderr.contains("AddressSanitizer"),
            "{cc}: read freed memory:\n{stderr}"
        );
        assert!(
            stderr.contains("contract violated"),
            "{cc}: get after release did not trap (exit {code:?}):\n{stderr}"
        );
    }
}
