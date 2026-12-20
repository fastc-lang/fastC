//! The basic promise: **if `fastc compile` accepts a program, the C it
//! emits compiles.**
//!
//! This test runs every fastC source in the repository (examples,
//! benchmarks, demo assets, the `fastc new` scaffolds) plus a set of
//! targeted regression programs through `fastc compile --emit-header`,
//! then compiles the generated `.c` and a translation unit that includes
//! the generated header with every available C compiler (`cc`, `gcc`,
//! `clang`) using `-std=c11 -Wall -Werror -c`.
//!
//! A source the default (`standard`) safety level rejects is retried at
//! `relaxed`, since the invariant holds at every level. A source rejected
//! at every level must be listed in [`EXPECTED_REJECTS`] with the reason;
//! a listed source that compiles fails the test, so the list can't go
//! stale.
//!
//! [`NEEDS_EXTERNAL_LIBS`] is the skip-list for sources whose C needs a
//! third-party library's headers. The generated C only ever includes the
//! fastC runtime (extern functions get prototypes, not `#include`s), and
//! this test only compiles (`-c`, no link), so the list is empty today;
//! it is asserted to stay small.
//!
//! Skipped (with a message) when no C compiler is installed. Generated C
//! targets POSIX, so Windows CI doesn't run integration tests.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Sources whose generated C needs third-party library headers to
/// compile, with the reason. Keep this tiny: each entry is a hole in the
/// invariant.
const NEEDS_EXTERNAL_LIBS: &[(&str, &str)] = &[];

/// Sources fastC rejects at every safety level, with the reason. These
/// aren't covered by the invariant (nothing is emitted).
const EXPECTED_REJECTS: &[(&str, &str)] = &[
    (
        "assets/demo_src/bad.fc",
        "demo of a capability-fabrication error",
    ),
    (
        "assets/demo_src/broken.fc",
        "demo of a compile error for `fastc fix`",
    ),
    (
        "assets/demo_src/explain_demo.fc",
        "stale demo asset: uses `let mut`, which fastC has never had",
    ),
    (
        "benchmarks/dep-count/fastc/src/main.fc",
        "stale benchmark: calls http::get_status with its pre-1.0 arity",
    ),
    (
        "crates/fastc/tests/errors/contract_in_body.fc",
        "error-golden fixture (#96)",
    ),
    (
        "crates/fastc/tests/errors/parse_error.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/res_else_binding.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/res_wrong_pattern.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/type_mismatch.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/undefined_name.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/unsafe_required.fc",
        "error-golden fixture",
    ),
];

/// Regression programs for the bugs that used to break the invariant.
const REGRESSIONS: &[(&str, &str)] = &[
    (
        // Issue #57: user functions/types named like C library symbols.
        "libc_names.fc",
        r#"
fn div(a: i32, b: i32) -> i32 { return (a / b); }
fn pow(base: i32, e: i32) -> i32 { return (base * e); }
fn read() -> i32 { return 1; }
fn printf() -> i32 { return 2; }
fn abs(x: i32) -> i32 { if (x < 0) { return (0 - x); } return x; }
fn fc_trap() -> i32 { return 3; }
struct stat { x: i32, }
enum FILE_KIND { A, B, }
// macOS / BSD libc only: renamed on every host, so this also compiles
// where the headers declare them.
fn heapsort(x: i32) -> i32 { return x; }
fn fls(x: i32) -> i32 { return x; }
struct strnstr { x: i32, }
fn main() -> i32 {
    let s: stat = stat { x: 1 };
    let k: FILE_KIND = FILE_KIND_A;
    let t: strnstr = strnstr { x: heapsort(fls(0)) };
    discard(k);
    return ((div(4, 2) + pow(2, 3)) + ((read() + printf()) + ((abs(s.x) + fc_trap()) + t.x)));
}
"#,
    ),
    (
        // Locals, params and fields named like C keywords and macros.
        "c_keywords_and_macros.fc",
        r#"
struct P { errno: i32, EOF: i32, int: i32, }
fn f(errno: i32, stdin: i32, double: i32) -> i32 { return ((errno + stdin) + double); }
fn main() -> i32 {
    let EOF: i32 = 1;
    let NULL: i32 = 2;
    let auto: i32 = 3;
    let fc_alloc: i32 = 4;
    let p: P = P { errno: EOF, EOF: NULL, int: auto };
    return (f(p.errno, p.EOF, p.int) + fc_alloc);
}
"#,
    ),
    (
        // Consts: top level, in a mod, referencing each other, in
        // expressions, `case` labels and array sizes, unused, strings.
        "consts.fc",
        r#"
const KB: i32 = 1024;
const MB: i32 = (KB * KB);
const N: usize = 4;
const UNUSED: i64 = 7;
const GREETING: raw(u8) = cstr("héllo ??= \"q\"");
const EOF: i32 = 9;
mod m {
    const INNER: i32 = (KB + 1);
    pub fn get() -> i32 { return INNER; }
}
fn takes(a: arr(i32, N)) -> i32 { discard(a); return 0; }
fn main() -> i32 {
    let p: raw(u8) = GREETING;
    discard(p);
    let x: i32 = (MB / KB);
    switch (x) {
        case KB: { return m::get(); }
        default: { return EOF; }
    }
}
"#,
    ),
    (
        // opt/res instantiations: user structs and enums as payloads,
        // nesting, pointers, and `some(...)` of an untracked expression.
        "generics.fc",
        r#"
struct Point { x: i32, y: i32, }
enum E { A, B, }
struct Holder { p: opt(Point), r: res(i32, E), }
fn f(p: Point) -> opt(Point) { return some(p); }
fn g(r: res(i32, E)) -> res(i32, E) { return r; }
fn first(h: Holder) -> opt(i32) {
    if let p = unwrap_checked(h.p) { return some(p.x); }
    return none(i32);
}
fn twice(o: opt(i32)) -> opt(i32) {
    if let v = unwrap_checked(o) { return some((v * 2)); }
    return none(i32);
}
fn main() -> i32 {
    let o: opt(Point) = f(Point { x: 1, y: 2 });
    let pp: opt(raw(i32)) = none(raw(i32));
    let nested: opt(opt(i32)) = some(some(3));
    let q: opt(res(i32, E)) = none(res(i32, E));
    let s: slice(u8) = bytes("ab");
    discard(o); discard(pp); discard(nested); discard(q); discard(s);
    discard(twice(some(1)));
    discard(ok(5)); discard(err(3));
    return 0;
}
"#,
    ),
    (
        // Unused locals and exhaustive switches that fall off the end.
        "fallthrough_and_unused.fc",
        r#"
enum Light { Red, Green, }
fn secs(l: Light) -> i32 {
    switch (l) {
        case Light_Red: { return 30; }
        case Light_Green: { return 25; }
    }
}
fn main() -> i32 {
    let _t: i32 = secs(Light_Red);
    let unused: i32 = 5;
    let set_only: i32 = 0;
    set_only = 1;
    if ((unused == 5)) { return 0; }
    return 0;
}
"#,
    ),
    (
        // FFI: a third-party library (prototypes + opaque handle) and
        // libc functions declared with fastC's byte-pointer types.
        "ffi.fc",
        r#"
opaque Handle;
opaque FILE;
extern "C" {
    struct Pt { x: f64, y: f64, }
    unsafe fn lib_open(name: raw(u8)) -> rawm(Handle);
    unsafe fn lib_close(h: rawm(Handle)) -> i32;
    unsafe fn pt_len(p: raw(Pt)) -> f64;
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn fclose(f: rawm(FILE)) -> i32;
    unsafe fn strlen(s: raw(u8)) -> usize;
    unsafe fn getenv(name: raw(u8)) -> raw(u8);
}
fn main() -> i32 {
    let p: Pt = Pt { x: 1.0, y: 2.0 };
    unsafe {
        discard(pt_len(cast(raw(Pt), addr(p))));
        let h: rawm(Handle) = lib_open(cstr("x"));
        let f: rawm(FILE) = fopen(cstr("/tmp/x"), cstr("r"));
        let home: raw(u8) = getenv(cstr("HOME"));
        discard(home);
        discard(strlen(cstr("abc")));
        discard(fclose(f));
        return lib_close(h);
    }
}
"#,
    ),
    (
        // Issue #118: a user fn named like a prelude fn compiled to a
        // call to the prelude's (`str__byte_at(40, 2)`).
        "issue_118_prelude_name.fc",
        r#"
fn byte_at(s: i32, i: i32) -> i32 { return (s + i); }
fn len(x: i32) -> i32 { return x; }
fn main() -> i32 { return (byte_at(40, 2) + len(0)); }
"#,
    ),
    (
        // Issue #114: an unqualified call in a qualified call's
        // arguments, and a bare name only another module defines.
        "issue_114_args_scope.fc",
        r#"
mod enc64 {
    fn std_alphabet() -> i32 { return 64; }
    pub fn encode_radix(data: i32, alphabet: i32) -> i32 { return (data + alphabet); }
}
mod enc32 {
    fn std_alphabet() -> i32 { return 32; }
    pub fn encode(data: i32) -> i32 { return enc64::encode_radix(data, std_alphabet()); }
}
mod outer {
    mod inner { pub fn f() -> i32 { return 3; } }
    pub fn g() -> i32 { return inner::f(); }
}
fn main() -> i32 { return (enc32::encode(1) + outer::g()); }
"#,
    ),
    (
        // Enums, variants and `case` labels inside a module (the bare
        // names used to lower without the module prefix).
        "module_enum.fc",
        r#"
mod m {
    enum Color { Red, Green, }
    pub fn col() -> Color { return Color_Green; }
    pub fn code(c: Color) -> i32 {
        switch (c) {
            case Color_Red: { return 1; }
            case Color_Green: { return 2; }
        }
    }
}
fn main() -> i32 { return m::code(m::col()); }
"#,
    ),
    (
        // Issue #115: a method call on an `if let` binding was mangled
        // from the variable's name (`v_eq(...)`, `p_get(...)`).
        "issue_115_if_let_methods.fc",
        r#"
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i32 { return deref(self).x; }
    fn me(self: ref(Self)) -> opt(P) { return some(P { x: deref(self).x }); }
}
fn mk() -> opt(P) { return some(P { x: 7 }); }
fn wrap[T](x: T) -> opt(T) { return some(x); }
fn main() -> i32 {
    let a: i32 = 3;
    if let v = unwrap_checked(some(a)) {
        if (v.eq(addr(a))) { discard(v); }
    }
    if let p = unwrap_checked(mk()) {
        if let q = unwrap_checked(p.me()) {
            if let r = unwrap_checked(wrap(q)) { return r.get(); }
        }
        return p.get();
    }
    return 0;
}
"#,
    ),
    (
        // A function-pointer type mentioning a struct was typedef'd
        // before the struct's name existed.
        "fn_ptr_struct_return.fc",
        r#"
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i32 { return deref(self).x; }
}
fn mk(x: i32) -> P { return P { x: x }; }
fn main() -> i32 {
    let f: fn(i32) -> P = mk;
    let p: P = f(4);
    return p.get();
}
"#,
    ),
    (
        // Issue #126: field access through `ref`/`mref` emitted `v.len`
        // for `v: ref(Vec[u8])` instead of `(*v).len`, in bodies and in
        // contracts, through nested fields, call results, generic
        // structs, `if let` bindings and method receivers.
        "field_through_ref.fc",
        r#"
struct P { x: i32, y: i32, }
struct Pair[T] { first: T, second: T, }
struct Holder { a: arr(i32, 4), p: P, q: ref(P), }
impl P {
    fn getx(self: ref(Self)) -> i32 { return self.x; }
    fn sety(self: mref(Self), v: i32) -> void { self.y = v; }
}
@requires(v.len > 0)
@ensures(result == v.len)
fn len_of(v: ref(Vec[u8])) -> usize { return v.len; }
fn cap_of(v: mref(Vec[u8])) -> usize { return v.cap; }
fn first[T](p: ref(Pair[T])) -> T { return p.first; }
fn pick(a: ref(P), b: ref(P)) -> ref(P) { return a; }
fn via_call(a: ref(P)) -> i32 { return pick(a, a).x; }
fn put(h: mref(Holder)) -> void { at(h.a, cast(usize, 0)) = 5; h.p.x = 2; }
@requires(h.p.x > 0)
@ensures(result == h.q.y)
fn hy(h: ref(Holder)) -> i32 { return h.q.y; }
fn opt_ref(o: opt(ref(P))) -> i32 {
    if let r = unwrap_checked(o) { return r.x; }
    return 0;
}
fn main() -> i32 {
    let p: P = P { x: 1, y: 2 };
    let pr: Pair[i32] = Pair { first: 1, second: 2 };
    let l: ref(P) = addr(p);
    let a: i32 = l.x;
    let s: i32 = (first(addr(pr)) + p.getx());
    let t: i32 = (a + via_call(addr(p)));
    return (s + (t + opt_ref(some(addr(p)))));
}
"#,
    ),
    (
        // A struct declared inside a `mod` with a generic field type
        // (`Vec[u32]`): struct monomorphization skipped module structs,
        // so the field was emitted as `void v;`.
        "module_struct_generic_field.fc",
        r#"
mod m {
    pub struct S { v: Vec[u32], n: usize, }
    pub struct Pair[T] { a: T, b: T, }
    pub struct Q { p: Pair[i32], }
    pub fn mk() -> S { return S { v: vec::new(cast(u32, 0)), n: cast(usize, 1) }; }
    pub fn q() -> Q { return Q { p: Pair { a: 1, b: 2 } }; }
    mod inner {
        pub struct T { w: Vec[u8], }
        pub fn mk() -> T { return T { w: vec::new(cast(u8, 0)) }; }
    }
}
use m::S;
use m::Q;
use m::inner::T;
fn main() -> i32 {
    let s: S = m::mk();
    vec::push(addrm(s.v), cast(u32, 7));
    let t: T = m::inner::mk();
    let q: Q = m::q();
    return ((cast(i32, s.n) + cast(i32, t.w.len)) + q.p.b);
}
"#,
    ),
    (
        // Issue #137: `if let x = unwrap_checked(r)` on a `res` read
        // `.has_value` / `.value`, which a `res` struct doesn't have; and
        // every form of `res` / `opt` inspection, over struct, generic,
        // module and nested payloads.
        "res_inspection.fc",
        r#"
enum E { Bad, Worse, }
struct P { x: i32, }
mod m {
    pub enum Err2 { Oops, }
    pub fn get(n: i32) -> res(Vec[u8], Err2) {
        if (n < 0) { return err(Err2_Oops); }
        return ok(vec::new(cast(u8, 0)));
    }
}
pub fn point(n: i32) -> res(P, E) {
    if (n < 0) { return err(E_Bad); }
    return ok(P { x: n });
}
pub fn maybe(n: i32) -> opt(P) {
    if (n < 0) { return none(P); }
    return some(P { x: n });
}
fn nested(n: i32) -> opt(res(i32, E)) {
    if (n < 0) { return none(res(i32, E)); }
    if (n == 0) { return some(err(E_Worse)); }
    return some(ok(n));
}
fn main() -> i32 {
    let total: i32 = 0;
    if let p = unwrap_checked(point(1)) { total = total + p.x; }
    if let ok(q) = point(2) { total = total + q.x; } else err(e) { return 1; }
    if let err(e2) = point(-1) { total = total + 1; } else ok(q2) { total = total + q2.x; }
    if let some(r) = maybe(3) { total = total + r.x; }
    if let ok(v) = m::get(1) { vec::release(addrm(v)); }
    if let some(inner) = nested(4) {
        if let ok(k) = inner { total = total + k; }
    }
    let fallback: P = unwrap_or(maybe(-1), P { x: 5 });
    total = total + fallback.x;
    if (is_ok(point(0)) && is_err(m::get(-1))) { total = total + 1; }
    if (is_some(maybe(0)) || is_none(nested(-1))) { total = total + 1; }
    return total;
}
"#,
    ),
];

/// Programs fastC used to accept and emit invalid C for, which it now
/// rejects: `(file, expected diagnostic, source)`. Each must be
/// rejected with that diagnostic, so the invariant holds for them too.
const NOW_REJECTED: &[(&str, &str, &str)] = &[
    (
        // Issue #119: `old(x)` lowered to a call to an undeclared `old`.
        "issue_119_old.fc",
        "`old(...)` is not supported in @ensures",
        r#"
@ensures(result == (old(x) + 1))
fn inc(x: i32) -> i32 { return (x + 1); }
fn main() -> i32 { return inc(1); }
"#,
    ),
    (
        // Issue #119: `len(s)` lowered to `vec__len(...)` / `len(...)`.
        "issue_119_len.fc",
        "`len(...)` is not allowed in @requires",
        r#"
@requires(len(s) > 0)
fn first(s: slice(u8)) -> u8 { return at(s, cast(usize, 0)); }
fn main() -> i32 { return cast(i32, first(bytes("ab"))); }
"#,
    ),
    (
        // Issue #119: a call in a contract ran at check time.
        "issue_119_call.fc",
        "function calls are not allowed in @requires",
        r#"
fn side() -> i32 { return 1; }
@requires(side() > 0)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        // Issue #119: even a `@purity(pure)` call (no purity-checked
        // contract calls in 1.x).
        "issue_119_pure_call.fc",
        "function calls are not allowed in @ensures",
        r#"
@purity(pure)
fn twice(x: i32) -> i32 { return (x * 2); }
@ensures(result == twice(x))
fn f(x: i32) -> i32 { return (x * 2); }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        // Contract names were never resolved: an undefined name, or
        // `result` in @requires, reached the C compiler.
        "contract_undefined_name.fc",
        "unknown name 'zz' in @requires",
        r#"
@requires(zz > 0)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        "contract_result_in_requires.fc",
        "`result` is only available in @ensures",
        r#"
@requires(result > 0)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        // A method call on a temporary took `&` of an rvalue.
        "method_on_temporary.fc",
        "cannot call method `get` on a temporary value",
        r#"
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i32 { return deref(self).x; }
}
fn mk(x: i32) -> P { return P { x: x }; }
fn main() -> i32 { return mk(4).get(); }
"#,
    ),
    (
        // Issue #126: with field access auto-dereferencing `ref`, a store
        // through it would write through a `const T*`.
        "assign_through_ref_field.fc",
        "cannot assign through a `ref`",
        r#"
struct P { x: i32, }
fn set(p: ref(P)) -> void { p.x = 3; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "assign_through_ref_deref.fc",
        "cannot assign through a `ref`",
        r#"
fn set(p: ref(i32)) -> void { deref(p) = 3; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "assign_through_ref_nested.fc",
        "cannot assign through a `ref`",
        r#"
struct P { x: i32, }
struct H { a: arr(i32, 2), p: P, }
fn set(h: ref(H)) -> void { at(h.a, cast(usize, 0)) = 1; }
fn main() -> i32 { return 0; }
"#,
    ),
];

#[test]
fn previously_invalid_c_is_now_rejected() {
    let scratch = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    for (file, expected, body) in NOW_REJECTED {
        let src = scratch.path().join(file);
        std::fs::write(&src, body).unwrap();
        let c_file = scratch.path().join("out.c");
        for safety in ["standard", "relaxed"] {
            match fastc_compile(&src, &c_file, scratch.path(), safety) {
                Ok(()) => problems.push(format!("{file} is accepted at {safety}")),
                Err(e) if !e.contains(expected) => problems.push(format!(
                    "{file} is rejected at {safety}, but without `{expected}`:\n{e}"
                )),
                Err(_) => {}
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// Every `.fc` under `dir`, recursively, sorted.
fn fc_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            fc_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "fc") {
            out.push(path);
        }
    }
}

/// C compilers on PATH, de-duplicated by their `--version` banner (on
/// macOS `cc` and `gcc` are both clang).
fn c_compilers() -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for cc in ["cc", "gcc", "clang"] {
        let Ok(o) = Command::new(cc).arg("--version").output() else {
            continue;
        };
        // Drop the leading program name (`cc (Ubuntu ...)` vs `gcc
        // (Ubuntu ...)`) so aliases of one compiler compare equal.
        let banner = String::from_utf8_lossy(&o.stdout);
        let banner = banner
            .split_once(' ')
            .map_or("", |(_, rest)| rest)
            .to_string();
        if o.status.success() && seen.insert(banner) {
            out.push(cc.to_string());
        }
    }
    out
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Run `fastc compile` at `safety`; `Ok(())` when accepted.
fn fastc_compile(src: &Path, c_out: &Path, home: &Path, safety: &str) -> Result<(), String> {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(src)
        .arg("-o")
        .arg(c_out)
        .arg("--emit-header")
        .args(["--safety-level", safety])
        // Fresh HOME / cache so a warm build cache can't mask a change.
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .output()
        .expect("run fastc");
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn cc_check(cc: &str, file: &Path, include_dirs: &[&Path]) -> Result<(), String> {
    let obj = file.with_extension(format!("{cc}.o"));
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c11", "-Wall", "-Werror", "-c"]).arg(file);
    for dir in include_dirs {
        cmd.arg("-I").arg(dir);
    }
    let out = cmd.arg("-o").arg(&obj).output().expect("run C compiler");
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// What happened to one source.
enum Outcome {
    /// Accepted, and every compiler took the C and the header.
    Valid,
    /// fastC rejected it at every safety level (its diagnostics).
    Rejected(String),
    /// Accepted, but the C or header didn't compile: the invariant broke.
    InvalidC(String),
}

fn check_source(
    name: &str,
    src: &Path,
    work: &Path,
    runtime: &Path,
    compilers: &[String],
) -> Outcome {
    let c_file = work.join("out.c");
    let accepted = fastc_compile(src, &c_file, work, "standard")
        .or_else(|_| fastc_compile(src, &c_file, work, "relaxed"));
    if let Err(diagnostics) = accepted {
        return Outcome::Rejected(diagnostics);
    }
    let header = c_file.with_extension("h");
    // The header must be self-contained and include-guarded.
    let header_tu = work.join("uses_header.c");
    std::fs::write(&header_tu, "#include \"out.h\"\n#include \"out.h\"\n").unwrap();

    let mut failures = Vec::new();
    for cc in compilers {
        if let Err(e) = cc_check(cc, &c_file, &[runtime]) {
            failures.push(format!("{cc} rejected the C for {name}:\n{e}"));
        }
        if header.exists()
            && let Err(e) = cc_check(cc, &header_tu, &[runtime, work])
        {
            failures.push(format!("{cc} rejected the header for {name}:\n{e}"));
        }
    }
    if failures.is_empty() {
        Outcome::Valid
    } else {
        Outcome::InvalidC(failures.join("\n"))
    }
}

#[test]
fn every_accepted_program_emits_valid_c() {
    assert!(
        NEEDS_EXTERNAL_LIBS.len() <= 3,
        "the external-library skip-list must stay small; fix the generated C instead"
    );

    let compilers = c_compilers();
    if compilers.is_empty() {
        eprintln!("skipping: no C compiler (cc / gcc / clang) on PATH");
        return;
    }

    let root = workspace_root();
    let runtime = root.join("runtime");
    let scratch = tempfile::tempdir().unwrap();

    // Repository sources.
    let mut sources: Vec<(String, PathBuf)> = Vec::new();
    for dir in [
        "examples",
        "benchmarks",
        "assets",
        "crates/fastc/tests/errors",
    ] {
        let mut files = Vec::new();
        fc_files(&root.join(dir), &mut files);
        sources.extend(files.into_iter().map(|p| (rel(&root, &p), p)));
    }

    // `fastc new` scaffolds, one per project type.
    for (kind, file) in [
        ("binary", "main.fc"),
        ("library", "lib.fc"),
        ("ffi-wrapper", "lib.fc"),
    ] {
        let name = format!("scaffold_{}", kind.replace('-', "_"));
        let status = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(["new", &name, "--type", kind])
            .current_dir(scratch.path())
            .output()
            .expect("run fastc new");
        assert!(status.status.success(), "fastc new --type {kind} failed");
        sources.push((
            format!("<fastc new --type {kind}>"),
            scratch.path().join(&name).join("src").join(file),
        ));
    }

    // Regression programs.
    let reg_dir = scratch.path().join("regressions");
    std::fs::create_dir_all(&reg_dir).unwrap();
    for (file, body) in REGRESSIONS {
        let path = reg_dir.join(file);
        std::fs::write(&path, body).unwrap();
        sources.push((format!("<regression {file}>"), path));
    }

    let skip: BTreeSet<&str> = NEEDS_EXTERNAL_LIBS.iter().map(|(p, _)| *p).collect();
    for (path, _) in NEEDS_EXTERNAL_LIBS {
        assert!(root.join(path).exists(), "stale skip-list entry: {path}");
    }
    sources.retain(|(name, _)| !skip.contains(name.as_str()));

    // Fan out over a few threads: each source is a fastc run plus up to
    // six C compiles.
    let queue = Mutex::new(sources.iter().enumerate().collect::<Vec<_>>());
    let results = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let Some((i, (name, path))) = queue.lock().unwrap().pop() else {
                        break;
                    };
                    let work = scratch.path().join(format!("w{i}"));
                    std::fs::create_dir_all(&work).unwrap();
                    let r = check_source(name, path, &work, &runtime, &compilers);
                    results.lock().unwrap().push((name.clone(), r));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.0.cmp(&b.0));

    let expected_rejects: BTreeSet<&str> = EXPECTED_REJECTS.iter().map(|(p, _)| *p).collect();
    let mut problems = Vec::new();
    let mut checked = 0;
    for (name, result) in &results {
        let listed = expected_rejects.contains(name.as_str());
        match result {
            Outcome::Valid if listed => problems.push(format!(
                "{name} is listed in EXPECTED_REJECTS but compiles now; remove it from the list"
            )),
            Outcome::Valid => checked += 1,
            Outcome::Rejected(_) if listed => {}
            Outcome::Rejected(diagnostics) => problems.push(format!(
                "fastc rejects {name} at every safety level; fix it or list it in \
                 EXPECTED_REJECTS:\n{diagnostics}"
            )),
            Outcome::InvalidC(e) => problems.push(e.clone()),
        }
    }
    for (path, _) in EXPECTED_REJECTS {
        assert!(
            results.iter().any(|(n, _)| n == path),
            "stale EXPECTED_REJECTS entry: {path}"
        );
    }

    assert!(
        problems.is_empty(),
        "accepted => valid C violated ({} problem(s)):\n\n{}",
        problems.len(),
        problems.join("\n\n")
    );
    // Guard against the walk silently finding nothing.
    assert!(checked >= 80, "only {checked} sources checked");
    eprintln!(
        "{checked} accepted sources compile with {}",
        compilers.join(", ")
    );
}
