//! Values that own heap memory have one owner (#217, RFC 0008, since
//! 1.5), and safe code can't reach raw memory.
//!
//! - The issue's two programs are rejected: a copy of a `Vec` made
//!   before `vec::release` (and releasing both copies), and
//!   `mem::free_bytes` on a vec's buffer or a stack address.
//! - Use after a move, use after a release, a double release, a move
//!   out of a reference or an array element, a move inside a loop, a
//!   moved `Drop` value, and generic code that would copy an owning
//!   type argument (`vec::get` on a `Vec[Str]`) are rejected, with the
//!   diagnostics agents repair from.
//! - Raw pointers can't be made from references in safe code, and the
//!   raw-memory prelude functions (`mem::alloc` / `resize` /
//!   `free_bytes`, `rand::fill_bytes`) are `unsafe fn`s.
//! - Correct programs still compile and run cleanly under
//!   AddressSanitizer and UBSan: moves, re-assignment after a release,
//!   partial moves, `vec::get_clone` / `vec::release_with`, draining with
//!   `vec::pop`, a release through a reference (which leaves the value
//!   empty, so a later use is safe), `vec::extend(v, v)`.
//! - The prelude's runtime guards trap instead of touching bad memory:
//!   a null C string, an allocation whose size overflows, `vec::get` out
//!   of range at verification level V0, a finished `Sha256`.
//! - A control program that copies a vec in `unsafe` code shows the
//!   sanitizer setup does catch the use-after-free the checks prevent.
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

/// `fastc compile` `source` (with extra arguments): the C, or the
/// diagnostics.
fn compile_with(dir: &Path, name: &str, source: &str, args: &[&str]) -> Result<PathBuf, String> {
    let src = dir.join(format!("{name}.fc"));
    let c_file = dir.join(format!("{name}.c"));
    std::fs::write(&src, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .args(args)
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
    match compile_with(dir.path(), name, source, &[]) {
        Ok(_) => panic!("{name} was accepted; expected `{expected}`"),
        Err(e) => assert!(
            normalise(&e).contains(&normalise(expected)),
            "{name} rejected without `{expected}`:\n{e}"
        ),
    }
}

fn accepted(name: &str, source: &str) {
    let dir = tempfile::tempdir().unwrap();
    if let Err(e) = compile_with(dir.path(), name, source, &[]) {
        panic!("{name} was rejected:\n{e}");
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

/// Compile `source` (with extra `fastc` arguments) and run it under each
/// sanitizing C compiler: `(compiler, exit code, stderr)` per build.
/// `None` when there is no such compiler.
fn run_sanitized(
    name: &str,
    source: &str,
    args: &[&str],
) -> Option<Vec<(String, Option<i32>, String)>> {
    let dir = tempfile::tempdir().unwrap();
    let ccs = sanitizing_compilers(dir.path());
    if ccs.is_empty() {
        eprintln!("skipping {name}: no C compiler with -fsanitize=address,undefined");
        return None;
    }
    let c_file =
        compile_with(dir.path(), name, source, args).unwrap_or_else(|e| panic!("{name}:\n{e}"));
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
            .env("ASAN_OPTIONS", "detect_leaks=0:allocator_may_return_null=1")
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

fn sanitizer_report(stderr: &str) -> bool {
    stderr.contains("AddressSanitizer") || stderr.contains("runtime error")
}

/// The program runs cleanly under the sanitizers and exits `expected`.
fn assert_clean(name: &str, source: &str, expected: i32) {
    for (cc, code, stderr) in run_sanitized(name, source, &[]).into_iter().flatten() {
        assert!(
            !sanitizer_report(&stderr),
            "{cc}: {name}: sanitizer report:\n{stderr}"
        );
        assert_eq!(code, Some(expected), "{cc}: {name}:\n{stderr}");
    }
}

/// The program stops at a fastC check (`fc_trap` or a contract), not at
/// a sanitizer report.
fn assert_traps(name: &str, source: &str, args: &[&str]) {
    for (cc, code, stderr) in run_sanitized(name, source, args).into_iter().flatten() {
        assert!(
            !sanitizer_report(&stderr),
            "{cc}: {name}: sanitizer report:\n{stderr}"
        );
        assert!(
            stderr.contains("fastc: runtime safety check failed")
                || stderr.contains("fastc: contract violated"),
            "{cc}: {name}: expected a fastC trap, got exit {code:?}:\n{stderr}"
        );
        assert_ne!(code, Some(0), "{cc}: {name}");
    }
}

const MOVED: &str = "after `v` was moved";

// --- #217: the issue's programs ---

#[test]
fn issue_217_copy_then_release_is_rejected() {
    rejected(
        "issue_217_copy",
        "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    let w: Vec[i32] = v;
    vec::release(addrm(v));
    return vec::get(addr(w), cast(usize, 0));
}
",
        "uses `v` after `v` was moved on line 4",
    );
}

#[test]
fn releasing_both_copies_is_rejected() {
    rejected(
        "issue_217_double",
        "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let w: Vec[i32] = v;
    vec::release(addrm(w));
    vec::release(addrm(v));
    return 0;
}
",
        MOVED,
    );
}

#[test]
fn issue_217_free_bytes_is_unsafe() {
    rejected(
        "issue_217_free_data",
        "fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), cast(u8, 1));
    mem::free_bytes(cast(rawm(u8), v.data));
    vec::release(addrm(v));
    return 0;
}
",
        "call to unsafe function requires unsafe block",
    );
    rejected(
        "issue_217_free_stack",
        "fn main() -> i32 {
    let x: u8 = cast(u8, 1);
    let p: rawm(u8) = cast(rawm(u8), addrm(x));
    return 0;
}
",
        "casting `mref(u8)` to `rawm(u8)` requires an unsafe block",
    );
    for (name, call) in [
        ("alloc", "let p: rawm(u8) = mem::alloc(cast(usize, 8));"),
        (
            "resize",
            "let p: rawm(u8) = mem::resize(null(rawm(u8)), cast(usize, 8));",
        ),
    ] {
        rejected(
            name,
            &format!("fn main() -> i32 {{\n    {call}\n    return 0;\n}}\n"),
            "call to unsafe function requires unsafe block",
        );
    }
}

#[test]
fn raw_memory_functions_need_unsafe() {
    rejected(
        "fill_bytes",
        "fn main() -> i32 {
    let caps: Caps = caps::init();
    rand::fill_bytes(addr(caps.rand), null(rawm(u8)), cast(usize, 64));
    return 0;
}
",
        "call to unsafe function requires unsafe block",
    );
    // A raw pointer made from a reference would let a safe C-string
    // reader run past the local.
    rejected(
        "forged_cstr",
        "fn main() -> i32 {
    let x: i32 = 7;
    io::println(cast(raw(u8), addr(x)));
    return 0;
}
",
        "casting `ref(i32)` to `raw(u8)` requires an unsafe block",
    );
    accepted(
        "unsafe_alloc",
        "fn main() -> i32 {
    unsafe {
        let p: rawm(u8) = mem::alloc(cast(usize, 8));
        mem::free_bytes(p);
    }
    return 0;
}
",
    );
}

// --- Rejected: moves ---

#[test]
fn use_after_release_and_double_release_are_rejected() {
    rejected(
        "use_after_release",
        "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::release(addrm(v));
    return cast(i32, vec::len(addr(v)));
}
",
        "uses `v` after `v` was released on line 4",
    );
    rejected(
        "double_release",
        "fn main() -> i32 {
    let s: Str = str::from_cstr(cstr(\"x\"));
    str::dispose(addrm(s));
    str::dispose(addrm(s));
    return 0;
}
",
        "uses `s` after `s` was released",
    );
}

#[test]
fn moves_by_call_return_struct_and_opt_are_tracked() {
    rejected(
        "by_value_call",
        "fn take(v: Vec[i32]) -> usize { return v.len; }
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let n: usize = take(v);
    vec::push(addrm(v), 1);
    return 0;
}
",
        MOVED,
    );
    rejected(
        "into_struct",
        "struct Bag { items: Vec[i32] }
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let b: Bag = Bag { items: v };
    vec::release(addrm(b.items));
    vec::release(addrm(v));
    return 0;
}
",
        MOVED,
    );
    rejected(
        "into_opt",
        "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let o: opt(Vec[i32]) = some(v);
    return cast(i32, vec::len(addr(v)));
}
",
        MOVED,
    );
}

#[test]
fn a_move_on_one_branch_or_in_a_loop_is_rejected() {
    rejected(
        "branch",
        "fn take(v: Vec[i32]) -> void { }
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let c: bool = true;
    if (c) {
        take(v);
    }
    return cast(i32, vec::len(addr(v)));
}
",
        MOVED,
    );
    rejected(
        "loop",
        "fn take(v: Vec[i32]) -> void { }
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let i: i32 = 0;
    while (i < 3) {
        take(v);
        i = (i + 1);
    }
    return 0;
}
",
        MOVED,
    );
}

#[test]
fn switch_cases_are_exclusive() {
    let src = "fn take(v: Vec[i32]) -> void { vec::release(addrm(v)); }
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let k: i32 = 1;
    switch (k) {
        case 1:
            take(v);
        case 2:
            vec::push(addrm(v), 1);
            vec::release(addrm(v));
        default:
            vec::release(addrm(v));
    }
    return 0;
}
";
    assert_clean("switch_ok", src, 0);
    rejected(
        "switch_after",
        &src.replace(
            "    return 0;\n}",
            "    return cast(i32, vec::len(addr(v)));\n}",
        ),
        "uses `v` after `v` was moved on line 7",
    );
}

#[test]
fn a_whole_struct_after_a_field_moved_is_rejected() {
    rejected(
        "partial",
        "struct Pair { a: Str, b: Str }
fn take(p: Pair) -> void { }
fn main() -> i32 {
    let p: Pair = Pair { a: str::make(), b: str::make() };
    let a: Str = p.a;
    take(p);
    return 0;
}
",
        "uses `p` after `p.a` was moved",
    );
}

#[test]
fn a_move_out_of_borrowed_memory_is_rejected() {
    rejected(
        "deref",
        "fn f(p: ref(Vec[i32])) -> Vec[i32] { return deref(p); }
fn main() -> i32 { return 0; }
",
        "cannot move a `Vec[i32]` value out of memory behind a reference",
    );
    rejected(
        "field_through_ref",
        "struct Person { name: Str, age: i32 }
fn name_of(p: ref(Person)) -> Str { return p.name; }
fn main() -> i32 { return 0; }
",
        "cannot move a `Str` value out of memory behind a reference",
    );
    rejected(
        "array_element",
        "struct Two { a: arr(Str, 2) }
fn first(t: ref(Two)) -> Str {
    let s: Str = at(t.a, cast(usize, 0));
    return s;
}
fn main() -> i32 { return 0; }
",
        "cannot move a `Str` value out of an element",
    );
}

#[test]
fn a_deferred_release_of_a_returned_value_is_rejected() {
    rejected(
        "defer_return",
        "fn make() -> Vec[i32] {
    let v: Vec[i32] = vec::new(0);
    defer { vec::release(addrm(v)); }
    return v;
}
fn main() -> i32 { return 0; }
",
        MOVED,
    );
}

#[test]
fn a_drop_value_stays_in_its_let() {
    rejected(
        "drop_move",
        "struct R { id: i32 }
impl Drop for R {
    fn drop(self: mref(Self)) -> void { }
}
fn main() -> i32 {
    let a: R = R { id: 1 };
    let b: R = a;
    return 0;
}
",
        "cannot move `a`: `R` implements `Drop`",
    );
    rejected(
        "drop_type_arg",
        "struct R { id: i32 }
impl Drop for R {
    fn drop(self: mref(Self)) -> void { }
}
fn main() -> i32 {
    let v: Vec[R] = vec::new(R { id: 1 });
    return 0;
}
",
        "type argument `T = R` of `vec::new` implements `Drop`",
    );
}

// --- Rejected: generic code that copies ---

#[test]
fn generic_code_that_copies_an_owning_type_is_rejected() {
    rejected(
        "from_slice_of_str",
        "fn copy(s: slice(Str)) -> Vec[Str] { return vec::from_slice(s); }
fn main() -> i32 { return 0; }
",
        "`vec::from_slice` copies values of its type argument `T`",
    );
    rejected(
        "vec_get_str",
        "fn main() -> i32 {
    let s: Str = str::from_cstr(cstr(\"a b\"));
    let parts: Vec[Str] = str::split(addr(s), cast(u8, 32));
    let first: Str = vec::get(addr(parts), cast(usize, 0));
    return 0;
}
",
        "`vec::get` copies values of its type argument `T`, but `T = Str` owns heap memory",
    );
    rejected(
        "lookup_str",
        "fn main() -> i32 {
    let m: HashMap[i32, Str] = hashmap::new_map(0, str::make());
    let k: i32 = 1;
    let o: opt(Str) = hashmap::lookup(addr(m), addr(k));
    return 0;
}
",
        "`hashmap::lookup` copies values of its type argument `V`, but `V = Str`",
    );
    rejected(
        "clone_vec_of_str",
        "fn main() -> i32 {
    let v: Vec[Str] = vec::new(str::make());
    let w: Vec[Str] = vec::clone(addr(v));
    return 0;
}
",
        "`vec::clone` copies values of its type argument `T`",
    );
    // A user generic that duplicates its argument, called with an owner.
    rejected(
        "user_dup",
        "struct Two[T] { a: T, b: T }
fn twice[T](x: T) -> Two[T] { return Two { a: x, b: x }; }
fn main() -> i32 {
    let t: Two[Str] = twice(str::make());
    return 0;
}
",
        "`twice` copies values of its type argument `T`, but `T = Str` owns heap memory",
    );
    // ... and through another generic function.
    rejected(
        "user_dup_transitive",
        "fn first[T](v: ref(Vec[T])) -> T { return vec::get(v, cast(usize, 0)); }
fn main() -> i32 {
    let v: Vec[Str] = vec::new(str::make());
    vec::push(addrm(v), str::make());
    let s: Str = first(addr(v));
    return 0;
}
",
        "`first` copies values of its type argument `T`",
    );
}

#[test]
fn owning_user_types_are_inferred() {
    // A struct holding a `Str`, and an FFI handle with a `rawm` field.
    rejected(
        "user_struct",
        "struct Token { kind: i32, text: Str }
fn main() -> i32 {
    let t: Token = Token { kind: 1, text: str::make() };
    let u: Token = t;
    return t.kind;
}
",
        "uses `t.kind` after `t` was moved",
    );
    rejected(
        "ffi_handle",
        "struct Db { handle: rawm(u8), open: bool }
fn close(db: mref(Db)) -> void { }
fn main() -> i32 {
    let d: Db = Db { handle: null(rawm(u8)), open: true };
    let e: Db = d;
    close(addrm(d));
    return 0;
}
",
        "uses `d` after `d` was moved",
    );
    // A socket handle owns its descriptor.
    rejected(
        "socket",
        "fn main() -> i32 {
    let caps: Caps = caps::init();
    let host: Str = str::from_cstr(cstr(\"127.0.0.1\"));
    if let ok(l) = net::listen_tcp(addr(caps.net_listen), addr(host), cast(u16, 0)) {
        let m: TcpListener = l;
        net::close_listener(addrm(l));
    }
    return 0;
}
",
        "uses `l` after `l` was moved",
    );
    // Plain data is copied as before.
    accepted(
        "plain_copy",
        "struct P { x: i32, s: raw(u8) }
fn main() -> i32 {
    let p: P = P { x: 1, s: cstr(\"a\") };
    let q: P = p;
    return (p.x + q.x);
}
",
    );
}

#[test]
fn sha256_fields_are_read_only() {
    rejected(
        "sha_fill",
        "use crypto::Sha256;
fn main() -> i32 {
    let h: Sha256 = crypto::sha256_new();
    h.fill = cast(usize, 1000);
    return 0;
}
",
        "cannot assign to field `fill`",
    );
}

// --- Accepted, and clean under the sanitizers ---

#[test]
fn moves_and_reassignment_run_cleanly() {
    assert_clean(
        "moves",
        "struct Bag { items: Vec[i32], n: i32 }
fn fill(v: Vec[i32], k: i32) -> Vec[i32] {
    vec::push(addrm(v), k);
    return v;
}
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    v = fill(v, 4);
    let w: Vec[i32] = v;
    let b: Bag = Bag { items: w, n: 2 };
    let items: Vec[i32] = b.items;
    let total: i32 = (vec::get(addr(items), cast(usize, 0)) + b.n);
    vec::release(addrm(items));
    // A released local can be given a new value and used again.
    items = vec::new(0);
    vec::push(addrm(items), 1);
    total = (total + vec::get(addr(items), cast(usize, 0)));
    vec::release(addrm(items));
    let i: i32 = 0;
    while (i < 3) {
        let t: Vec[i32] = vec::new(0);
        vec::push(addrm(t), i);
        let u: Vec[i32] = t;
        total = (total + cast(i32, vec::len(addr(u))));
        vec::release(addrm(u));
        i = (i + 1);
    }
    return total;
}
",
        10,
    );
}

#[test]
fn if_let_moves_only_into_an_owning_binding() {
    assert_clean(
        "if_let",
        "struct E { code: i32 }
fn make_res(ok_: bool) -> res(Vec[i32], E) {
    if (ok_) {
        return ok(vec::new(0));
    }
    return err(E { code: 7 });
}
fn check(r: res(Vec[i32], E)) -> res(Vec[i32], E) {
    if let err(e) = r {
        return err(e);
    }
    if let ok(v) = r {
        vec::push(addrm(v), 1);
        return ok(v);
    }
    return r;
}
fn main() -> i32 {
    let total: i32 = 0;
    if let ok(v) = check(make_res(true)) {
        total = (total + cast(i32, vec::len(addr(v))));
        vec::release(addrm(v));
    }
    if let err(e) = check(make_res(false)) {
        total = (total + e.code);
    }
    return total;
}
",
        8,
    );
}

#[test]
fn vectors_of_strings_run_cleanly() {
    assert_clean(
        "vec_of_str",
        "fn main() -> i32 {
    let s: Str = str::from_cstr(cstr(\"aa bbb c\"));
    let parts: Vec[Str] = str::split(addr(s), cast(u8, 32));
    // A copy this function owns.
    let b: Str = vec::get_clone(addr(parts), cast(usize, 1));
    let n: i32 = cast(i32, str::byte_count(addr(b)));
    str::dispose(addrm(b));
    // Values move into a map, and are looked up by reference.
    let m: HashMap[Str, i32] = hashmap::new_map(str::make(), 0);
    let total: i32 = n;
    while (!vec::is_empty(addr(parts))) {
        if let some(w) = vec::pop(addrm(parts)) {
            let len: i32 = cast(i32, str::byte_count(addr(w)));
            discard(hashmap::put(addrm(m), w, len));
        }
    }
    let key: Str = str::from_cstr(cstr(\"bbb\"));
    total = (total + hashmap::lookup(addr(m), addr(key)).unwrap_or_zero());
    str::dispose(addrm(key));
    hashmap::release_map(addrm(m));
    vec::release(addrm(parts));
    let again: Vec[Str] = str::split(addr(s), cast(u8, 32));
    vec::release_with(addrm(again), str::dispose);
    str::dispose(addrm(s));
    return total;
}
"
        .replace(
            "hashmap::lookup(addr(m), addr(key)).unwrap_or_zero()",
            "unwrap_or(hashmap::lookup(addr(m), addr(key)), 0)",
        )
        .as_str(),
        6,
    );
}

#[test]
fn a_release_through_a_reference_leaves_an_empty_value() {
    // The checker can't follow the owner through an `mref`; the release
    // leaves the value empty, so a later use is defined.
    assert_clean(
        "release_through_ref",
        "use regex::Regex;
fn reset(v: mref(Vec[i32])) -> void {
    vec::release(v);
    vec::release(v);
    vec::push(v, 5);
}
fn reset_map(m: mref(HashMap[i32, i32])) -> i32 {
    hashmap::release_map(m);
    hashmap::release_map(m);
    let k: i32 = 3;
    let before: i32 = unwrap_or(hashmap::lookup(addr(deref(m)), addr(k)), 0);
    discard(hashmap::put(m, 3, 4));
    return (before + unwrap_or(hashmap::lookup(addr(deref(m)), addr(k)), 0));
}
fn reset_deque(d: mref(Deque[i32])) -> i32 {
    deque::release(d);
    deque::release(d);
    deque::push_back(d, 2);
    return unwrap_or(deque::pop_front(d), 0);
}
fn reset_regex(re: mref(Regex), text: ref(Str)) -> bool {
    regex::release(re);
    regex::release(re);
    return regex::is_match(addr(deref(re)), text);
}
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    reset(addrm(v));
    let total: i32 = vec::get(addr(v), cast(usize, 0));
    vec::release(addrm(v));
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    discard(hashmap::put(addrm(m), 1, 1));
    total = (total + reset_map(addrm(m)));
    hashmap::release_map(addrm(m));
    let d: Deque[i32] = deque::new(0);
    deque::push_back(addrm(d), 9);
    total = (total + reset_deque(addrm(d)));
    deque::release(addrm(d));
    let pat: Str = str::from_cstr(cstr(\"a+\"));
    let text: Str = str::from_cstr(cstr(\"aaa\"));
    if let some(re) = regex::compile(addr(pat)) {
        if (!reset_regex(addrm(re), addr(text))) {
            total = (total + 1);
        }
    }
    str::dispose(addrm(pat));
    str::dispose(addrm(text));
    return total;
}
",
        12,
    );
}

#[test]
fn extending_a_vec_with_itself_is_rejected_and_a_copy_runs_cleanly() {
    // Since 1.6 an `mref` is exclusive (#286, RFC 0016): `vec::extend`
    // can't get the vector it grows as its source too.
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
        "an `mref` is exclusive",
    );
    // The migration: extend from a copy.
    assert_clean(
        "extend_copy",
        "fn grow(dst: mref(Vec[i32]), src: ref(Vec[i32])) -> void {
    vec::extend(dst, src);
}
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::push(addrm(v), 2);
    vec::push(addrm(v), 3);
    vec::push(addrm(v), 4);
    let c: Vec[i32] = vec::clone(addr(v));
    grow(addrm(v), addr(c));
    vec::release(addrm(c));
    let n: i32 = cast(i32, vec::len(addr(v)));
    vec::release(addrm(v));
    return n;
}
",
        8,
    );
}

// --- Runtime guards ---

#[test]
fn a_null_c_string_traps() {
    assert_traps(
        "null_cstr",
        "fn main() -> i32 {
    io::println(null(raw(u8)));
    return 0;
}
",
        &[],
    );
    assert_traps(
        "short_alphabet",
        "fn main() -> i32 {
    let d: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(d), cast(u8, 255));
    let s: Str = base64::encode_radix(addr(d), cstr(\"ab\"), cast(u32, 6), true);
    return 0;
}
",
        &[],
    );
}

#[test]
fn an_allocation_whose_size_overflows_traps() {
    assert_traps(
        "huge_alloc",
        "fn main() -> i32 {
    let v: Vec[u64] = vec::with_capacity(cast(u64, 0), (cast(usize, 1) << cast(usize, 61)));
    return 0;
}
",
        &[],
    );
}

#[test]
fn prelude_contracts_are_checked_at_v0() {
    assert_traps(
        "v0_get",
        "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    return vec::get(addr(v), cast(usize, 5));
}
",
        &["--level", "V0"],
    );
}

#[test]
fn a_finished_sha256_traps() {
    assert_traps(
        "sha_finished",
        "use crypto::Sha256;
fn finish_twice(h: mref(Sha256)) -> void {
    let a: Vec[u8] = crypto::sha256_finish(h);
    let b: Vec[u8] = crypto::sha256_finish(h);
}
fn main() -> i32 {
    let h: Sha256 = crypto::sha256_new();
    finish_twice(addrm(h));
    return 0;
}
",
        &[],
    );
}

// --- Control: the sanitizer setup catches what the checks prevent ---

#[test]
fn an_unsafe_copy_of_a_vec_is_caught_by_the_sanitizer() {
    let src = "fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    let w: Vec[i32] = vec::new(0);
    unsafe {
        // A bit-for-bit second owner, which only `unsafe` code can make.
        w = deref(cast(raw(Vec[i32]), addr(v)));
    }
    vec::release(addrm(v));
    return vec::get(addr(w), cast(usize, 0));
}
";
    for (cc, _, stderr) in run_sanitized("unsafe_copy", src, &[]).into_iter().flatten() {
        assert!(
            stderr.contains("heap-use-after-free"),
            "{cc}: the sanitizer should report the use after free:\n{stderr}"
        );
    }
}

#[test]
fn hashmap_get_cannot_duplicate_an_owner_or_alias_the_context() {
    rejected(
        "get_owner",
        r#"fn main() -> i32 {
    let m: HashMap[Str, Str] = hashmap::new_map(str::make(), str::make());
    let v: opt(Str) = hashmap::get(addr(m), bytes("x"));
    return 0;
}"#,
        "copies values of its type argument",
    );
    rejected(
        "map_alias",
        "fn visit(ctx: mref(HashMap[i32, i32]), k: ref(i32), v: ref(i32)) -> void {}
fn main() -> i32 {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    hashmap::for_each_ctx(addr(m), addrm(m), visit);
    return 0;
}",
        "exclusive",
    );
}

#[test]
fn hashmap_moves_and_borrowed_probes() {
    let source = r#"
fn replace(dst: mref(Str), incoming: Str, value: Str) -> void {
    str::dispose(addrm(incoming));
    str::dispose(dst);
    deref(dst) = value;
}

fn drop_pair(k: Str, v: Str) -> void {
    str::dispose(addrm(k));
    str::dispose(addrm(v));
}

fn more(v: mref(Str)) -> void {
    str::push_byte(v, cast(u8, 42));
}

fn count(n: mref(usize), k: ref(Str), v: ref(Str)) -> void {
    deref(n) = (deref(n) + str::byte_count(v));
}

fn ignore(n: mref(i32)) -> void {}

fn main() -> i32 {
    let m: HashMap[Str, Str] = hashmap::new_map(str::make(), str::make());
    let k: Str = str::from_bytes(bytes("name"));
    if (hashmap::get_mut(addrm(m), addr(k), more)) { return 1; }
    discard(hashmap::entry(addrm(m), str::clone_str(addr(k)), str::make(), replace));
    discard(hashmap::entry(addrm(m), str::clone_str(addr(k)), str::from_bytes(bytes("new")), replace));
    if (!hashmap::get_mut(addrm(m), addr(k), more)) { return 2; }
    let n: usize = cast(usize, 0);
    hashmap::for_each_ctx(addr(m), addrm(n), count);
    if (n != cast(usize, 4)) { return 3; }
    if (hashmap::remove_with(addrm(m), addr(k), drop_pair)) { return 4; }
    if (hashmap::has_key(addr(m), addr(k))) { return 5; }
    str::dispose(addrm(k));
    hashmap::release_map(addrm(m));

    let t: HashMap[Str, i32] = hashmap::seeded_map(str::make(), 0, cast(u64, 0), cast(u64, 0));
    discard(hashmap::put(addrm(t), str::from_bytes(bytes("abcdefghijklmno\0p")), 42));
    discard(hashmap::put(addrm(t), str::make(), 17));
    if (unwrap_or(hashmap::get(addr(t), bytes("abcdefghijklmno\0p")), 0) != 42) { return 6; }
    if (unwrap_or(hashmap::get(addr(t), bytes("")), 0) != 17) { return 7; }
    if (is_some(hashmap::get(addr(t), bytes("abcdefghijklmno")))) { return 8; }
    hashmap::release_map_with(addrm(t), str::dispose, ignore);
    return 0;
}
"#;
    assert_clean("map_moves", source, 0);
}

#[test]
fn hashmap_seed_survives_rehash_and_clone() {
    assert_clean(
        "map_rehash",
        "fn main() -> i32 {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    let other: HashMap[i32, i32] = hashmap::new_map(0, 0);
    if ((m.salt0 == other.salt0) || (m.salt1 != other.salt1)) { return 3; }
    hashmap::release_map(addrm(other));
    let i: i32 = 0;
    while (i < 128) {
        discard(hashmap::put(addrm(m), i, i));
        i = (i + 1);
    }
    let copy: HashMap[i32, i32] = hashmap::clone_map(addr(m));
    hashmap::release_map(addrm(m));
    while (i > 0) {
        i = (i - 1);
        if (unwrap_or(hashmap::drop_key(addrm(copy), addr(i)), -1) != i) { return 1; }
    }
    if (!hashmap::empty_map(addr(copy))) { return 2; }
    hashmap::release_map(addrm(copy));
    return 0;
}",
        0,
    );
}

// Aa and B@ have identical djb2 hashes. Pin the bucket order internally
// to catch silently falling back to SipHash of that digest. With 8 slots,
// SipHash-1-3 gives (1,4,3) and (4,3,7) for these two keys and C.
#[test]
fn hashmap_siphashes_original_bytes() {
    assert_clean(
        "map_bytes",
        r#"fn record(order: mref(i32), key: ref(Str), value: ref(i32)) -> void {
    deref(order) = ((deref(order) * 10) + deref(value));
}
fn ignore(v: mref(i32)) -> void {}
fn order_for(seed: u64) -> i32 {
    let m: HashMap[Str, i32] = hashmap::seeded_map(str::make(), 0, seed, cast(u64, 0));
    discard(hashmap::put(addrm(m), str::from_bytes(bytes("Aa")), 1));
    discard(hashmap::put(addrm(m), str::from_bytes(bytes("B@")), 2));
    discard(hashmap::put(addrm(m), str::from_bytes(bytes("C")), 3));
    let order: i32 = 0;
    hashmap::for_each_ctx(addr(m), addrm(order), record);
    hashmap::release_map_with(addrm(m), str::dispose, ignore);
    return order;
}
fn main() -> i32 {
    if (order_for(cast(u64, 0)) != 132) { return 1; }
    if (order_for(cast(u64, 1)) != 213) { return 2; }
    return 0;
}"#,
        0,
    );
}

#[test]
fn hashmap_doc_lists_borrows_and_postconditions() {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["doc", "hashmap"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = String::from_utf8(out.stdout).unwrap();
    for part in [
        "hashmap::random_map",
        "hashmap::seeded_map",
        "key: slice(u8)",
        "hashmap::get_mut",
        "hashmap::for_each_ctx",
    ] {
        assert!(doc.contains(part), "missing {part}");
    }
    // The module listing is one line per function (#278); contracts are
    // in the per-function page.
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["doc", "hashmap::entry"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let entry = String::from_utf8(out.stdout).unwrap();
    assert!(entry.contains("@ensures((deref(m)).len > 0)"), "{entry}");
}

#[test]
fn hashmap_count_at_v3() {
    if !Command::new("z3")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return;
    }
    accepted(
        "map_v3",
        "@verify(V3)
@ensures(result == (deref(m)).len)
fn count(m: ref(HashMap[i32, i32])) -> usize {
    return hashmap::count_map(m);
}
fn main() -> i32 {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    discard(count(addr(m)));
    hashmap::release_map(addrm(m));
    return 0;
}
",
    );
}
