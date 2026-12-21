//! Name resolution binds every name in the scope it is written in, and
//! the generated code calls exactly what the resolver bound
//! (issues #114, #118).
//!
//! A user's own items win over prelude and other-module items with the
//! same name; a name two glob imports bring in from different items is
//! an error; an unqualified name inside a qualified call's arguments is
//! resolved in the caller's module. Each program is compiled, built with
//! `$CC` (default `cc`) and run, and its exit status checked, so wrong
//! code shows up as a wrong answer rather than as a link error.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use fastc::ast::Item;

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

/// Run `fastc compile` on `src` with a fresh HOME / cache.
fn fastc_compile(dir: &Path, src: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).unwrap();
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .args(["--safety-level", "relaxed"])
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .unwrap();
    if out.status.success() {
        Ok(c)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Compile, build and run `src`; return its exit code. `None` when no C
/// compiler is available.
fn run(label: &str, src: &str) -> Option<i32> {
    let cc = c_compiler()?;
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_names_{label}_"))
        .tempdir()
        .unwrap();
    let c = fastc_compile(dir.path(), src).unwrap_or_else(|e| panic!("{label}: fastc: {e}"));
    let bin = dir.path().join("main");
    let built = Command::new(&cc)
        .args(["-std=c11", "-Wall", "-Werror", "-I"])
        .arg(workspace_root().join("runtime"))
        .arg(&c)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{label}: {cc} rejected the C:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let status = Command::new(&bin).status().unwrap();
    Some(status.code().expect("exited normally"))
}

/// Diagnostics of a program fastc must reject.
fn rejected(label: &str, src: &str) -> String {
    let dir = tempfile::Builder::new()
        .prefix(&format!("fastc_names_{label}_"))
        .tempdir()
        .unwrap();
    match fastc_compile(dir.path(), src) {
        Ok(_) => panic!("{label}: expected fastc to reject the program"),
        Err(e) => e,
    }
}

/// Every function name declared in a prelude module, plus the names the
/// prelude declares at the root (which a user can't redefine).
fn prelude_names() -> (BTreeSet<String>, BTreeSet<String>) {
    fn walk(items: &[Item], in_mod: bool, fns: &mut BTreeSet<String>, root: &mut BTreeSet<String>) {
        for item in items {
            match item {
                Item::Mod(m) => {
                    if !in_mod {
                        root.insert(m.name.clone());
                    }
                    if let Some(body) = &m.body {
                        walk(body, true, fns, root);
                    }
                }
                Item::Fn(f) if in_mod => {
                    fns.insert(f.name.clone());
                }
                _ if in_mod => {}
                Item::Fn(f) => {
                    root.insert(f.name.clone());
                }
                Item::Struct(s) => {
                    root.insert(s.name.clone());
                }
                Item::Enum(e) => {
                    root.insert(e.name.clone());
                }
                Item::Const(c) => {
                    root.insert(c.name.clone());
                }
                Item::Opaque(o) => {
                    root.insert(o.name.clone());
                }
                Item::Trait(t) => {
                    root.insert(t.name.clone());
                }
                Item::TypeAlias(a) => {
                    root.insert(a.name.clone());
                }
                // Methods are lifted to root `Type_method` functions.
                Item::Impl(b) => {
                    for m in &b.methods {
                        root.insert(format!("{}_{}", b.target, m.name));
                    }
                }
                Item::Use(_) | Item::Extern(_) => {}
            }
        }
    }
    let mut fns = BTreeSet::new();
    let mut root = BTreeSet::new();
    walk(&fastc::prelude::prelude_items(), false, &mut fns, &mut root);
    (fns, root)
}

/// The prelude-visible function names a user can define themselves.
fn user_definable_prelude_names() -> Vec<String> {
    let (fns, root) = prelude_names();
    let names: Vec<String> = fns
        .into_iter()
        .filter(|n| !n.starts_with("__") && n != "main" && !root.contains(n))
        .collect();
    // Guard against the walk silently finding nothing.
    assert!(
        names.len() >= 100,
        "only {} prelude fn names found",
        names.len()
    );
    for expected in ["byte_at", "len", "push", "println", "alloc", "min", "get"] {
        assert!(
            names.iter().any(|n| n == expected),
            "prelude fn `{expected}` missing from the sample"
        );
    }
    names
}

/// One user function per name, each returning its argument plus a
/// distinct constant, and a checker that calls every one of them and
/// returns the 1-based index of the first wrong answer (0 if none).
fn definitions_and_checker(names: &[String], indent: &str) -> String {
    let mut src = String::new();
    for (i, name) in names.iter().enumerate() {
        src.push_str(&format!(
            "{indent}fn {name}(a: i32) -> i32 {{ return (a + {}); }}\n",
            i + 1
        ));
    }
    src.push_str(&format!("{indent}pub fn check_all() -> i32 {{\n"));
    for (i, name) in names.iter().enumerate() {
        src.push_str(&format!(
            "{indent}    if (({name}(100) != {})) {{ return {}; }}\n",
            i + 101,
            i + 1
        ));
    }
    src.push_str(&format!("{indent}    return 0;\n{indent}}}\n"));
    src
}

/// Exit statuses only carry 8 bits, so check the names in chunks.
const CHUNK: usize = 200;

#[test]
fn user_root_functions_win_over_every_prelude_function() {
    let names = user_definable_prelude_names();
    for (n, chunk) in names.chunks(CHUNK).enumerate() {
        let src = format!(
            "{}fn main() -> i32 {{ return check_all(); }}\n",
            definitions_and_checker(chunk, "")
        );
        let Some(code) = run(&format!("root{n}"), &src) else {
            eprintln!("skipping: no C compiler");
            return;
        };
        assert_eq!(
            code,
            0,
            "a call to the user's own `{}` reached a different function",
            chunk.get(code as usize - 1).map_or("?", String::as_str)
        );
    }
}

#[test]
fn user_module_functions_win_over_every_prelude_function() {
    let names = user_definable_prelude_names();
    for (n, chunk) in names.chunks(CHUNK).enumerate() {
        let src = format!(
            "mod user {{\n{}}}\nfn main() -> i32 {{ return user::check_all(); }}\n",
            definitions_and_checker(chunk, "    ")
        );
        let Some(code) = run(&format!("mod{n}"), &src) else {
            eprintln!("skipping: no C compiler");
            return;
        };
        assert_eq!(
            code,
            0,
            "a call to `user::{}` reached a different function",
            chunk.get(code as usize - 1).map_or("?", String::as_str)
        );
    }
}

#[test]
fn user_functions_win_over_glob_imported_prelude_functions() {
    // Glob-import every prelude module, then define every name: an item
    // declared in the scope beats a glob import.
    let mods: BTreeSet<String> = fastc::prelude::prelude_items()
        .iter()
        .filter_map(|i| match i {
            Item::Mod(m) => Some(m.name.clone()),
            _ => None,
        })
        .collect();
    let uses: String = mods.iter().map(|m| format!("use {m}::*;\n")).collect();
    let names = user_definable_prelude_names();
    for (n, chunk) in names.chunks(CHUNK).enumerate() {
        let src = format!(
            "{uses}{}fn main() -> i32 {{ return check_all(); }}\n",
            definitions_and_checker(chunk, "")
        );
        let Some(code) = run(&format!("glob{n}"), &src) else {
            eprintln!("skipping: no C compiler");
            return;
        };
        assert_eq!(
            code,
            0,
            "a call to the user's own `{}` reached a glob-imported function",
            chunk.get(code as usize - 1).map_or("?", String::as_str)
        );
    }
}

#[test]
fn byte_at_is_the_users_own() {
    // Issue #118, as reported.
    let src = r#"
fn byte_at(s: i32, i: i32) -> i32 { return (s + i); }
fn main() -> i32 { return byte_at(40, 2); }
"#;
    if let Some(code) = run("byte_at", src) {
        assert_eq!(code, 42);
    }
}

#[test]
fn unqualified_call_in_qualified_call_args_resolves_in_callers_module() {
    // Issue #114: `std_alphabet()` inside `enc64::encode_radix(...)`'s
    // arguments, written in `mod enc32`, is `enc32::std_alphabet`.
    let src = r#"
mod enc64 {
    fn std_alphabet() -> i32 { return 64; }
    pub fn encode_radix(data: i32, alphabet: i32) -> i32 { return (data + alphabet); }
    pub fn encode(data: i32) -> i32 { return encode_radix(data, std_alphabet()); }
}
mod enc32 {
    fn std_alphabet() -> i32 { return 32; }
    pub fn encode(data: i32) -> i32 { return enc64::encode_radix(data, std_alphabet()); }
}
fn main() -> i32 { return ((enc32::encode(1) * 2) + enc64::encode(0)); }
"#;
    if let Some(code) = run("issue114", src) {
        assert_eq!(code, (1 + 32) * 2 + 64);
    }
}

#[test]
fn names_resolve_through_the_module_scope_chain() {
    let src = r#"
mod outer {
    mod inner { pub fn f() -> i32 { return 3; } }
    pub fn g() -> i32 { return inner::f(); }
    pub fn helper() -> i32 { return 100; }
    pub fn uses_own_helper() -> i32 { return helper(); }
}
mod a { pub fn h() -> i32 { return 10; } }
mod b { pub fn h() -> i32 { return 20; } }
mod c {
    use a::*;
    pub fn k() -> i32 { return h(); }
}
mod d {
    use a::*;
    use b::h;
    pub fn k() -> i32 { return h(); }
}
fn helper() -> i32 { return 1; }
use b::h;
fn main() -> i32 {
    // 3 + 10 + 20 + 20 + 1 + 100 = 154
    return (((((outer::g() + c::k()) + d::k()) + h()) + helper()) + outer::uses_own_helper());
}
"#;
    if let Some(code) = run("scope_chain", src) {
        assert_eq!(code, 154);
    }
}

#[test]
fn module_types_enums_and_consts_lower_to_their_module() {
    let src = r#"
mod m {
    struct S { v: i32 }
    enum Color { Red, Green }
    const K: i32 = 5;
    pub fn mk() -> S { return S { v: K }; }
    pub fn col() -> Color { return Color_Green; }
    pub fn code(c: Color) -> i32 {
        switch (c) {
            case Color_Red: { return 1; }
            case Color_Green: { return 2; }
        }
    }
    pub fn val(s: S) -> i32 { return s.v; }
}
struct T { w: i64 }
const K: i32 = 7;
use m::val;
fn main() -> i32 {
    let mine: T = T { w: cast(i64, 1) };
    discard(mine);
    // 5 + 5 + 2 + 7 = 19
    return (((val(m::mk()) + m::K) + m::code(m::col())) + K);
}
"#;
    if let Some(code) = run("module_types", src) {
        assert_eq!(code, 19);
    }
}

#[test]
fn glob_imports_of_two_items_with_one_name_are_ambiguous() {
    let src = r#"
mod a { pub fn h() -> i32 { return 10; } }
mod b { pub fn h() -> i32 { return 20; } }
use a::*;
use b::*;
fn main() -> i32 { return h(); }
"#;
    let e = rejected("ambiguous", src);
    assert!(
        e.contains("ambiguous name 'h'") && e.contains("a::h") && e.contains("b::h"),
        "{e}"
    );
}

#[test]
fn noalloc_follows_qualified_and_imported_calls() {
    // Allocating through `vec::*` is an allocation.
    let src = r#"
@noalloc
fn f() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    vec::release(addrm(v));
    return 0;
}
fn main() -> i32 { return f(); }
"#;
    let e = rejected("noalloc_vec", src);
    assert!(e.contains("reaches 'mem::alloc_array'"), "{e}");

    // A user's own `alloc` is not the allocator.
    let src = r#"
fn alloc(x: i32) -> i32 { return x; }
@noalloc
fn f() -> i32 { return alloc(1); }
@purity(pure)
fn g() -> i32 { return alloc(2); }
fn main() -> i32 { return (f() + g()); }
"#;
    if let Some(code) = run("noalloc_user_alloc", src) {
        assert_eq!(code, 3);
    }
}

#[test]
fn a_root_type_and_a_module_type_with_one_name_stay_apart() {
    // Issue #124: typecheck keyed structs and enums by bare name, so the
    // module's `S` and `Color` replaced the root's and `x.a` was "no
    // field 'a' on struct 'S'".
    let src = r#"
struct S { a: i32 }
enum Color { Red, Green }
mod m {
    struct S { b: bool, c: i32 }
    enum Color { Blue, Cyan, Magenta }
    pub fn mk() -> S { return S { b: true, c: 2 }; }
    pub fn get(s: S) -> i32 { return s.c; }
    pub fn col() -> Color { return Color_Magenta; }
    pub fn code(c: Color) -> i32 {
        switch (c) {
            case Color_Blue: { return 1; }
            case Color_Cyan: { return 2; }
            case Color_Magenta: { return 3; }
        }
    }
}
fn code(c: Color) -> i32 {
    switch (c) {
        case Color_Red: { return 10; }
        case Color_Green: { return 20; }
    }
}
fn main() -> i32 {
    let x: S = S { a: 1 };
    // 1 + 2 + 3 + 20 = 26
    return (((x.a + m::get(m::mk())) + m::code(m::col())) + code(Color_Green));
}
"#;
    if let Some(code) = run("issue124", src) {
        assert_eq!(code, 26);
    }

    // The two types are different types: passing one for the other is a
    // type error, not invalid C.
    let src = r#"
struct S { a: i32 }
mod m {
    struct S { a: i32 }
    pub fn get(s: S) -> i32 { return s.a; }
}
fn main() -> i32 {
    let x: S = S { a: 1 };
    return m::get(x);
}
"#;
    let e = rejected("issue124_mismatch", src);
    assert!(e.contains("expected `m::S`, got `S`"), "{e}");
}

#[test]
fn methods_on_module_types_work_inside_and_outside_the_module() {
    // Issue #125: impl methods on a type declared in a `mod` were never
    // lifted, so typecheck rejected every call to them.
    let src = r#"
struct S { a: i32 }
impl S { fn a(self: ref(Self)) -> i32 { return self.a; } }
mod m {
    pub struct S { c: i32 }
    impl S {
        fn c(self: ref(Self)) -> i32 { return self.c; }
        fn twice(self: ref(Self)) -> i32 { return (self.c() * 2); }
        fn bump(self: mref(Self)) -> void { self.c = (self.c + 1); }
    }
    pub fn mk(c: i32) -> S { return S { c: c }; }
    pub fn inside() -> i32 {
        let s: S = mk(2);
        let r: mref(S) = addrm(s);
        r.bump();
        return s.twice();
    }
    mod inner {
        pub struct T { v: i32 }
        impl T { fn v(self: ref(Self)) -> i32 { return self.v; } }
        pub fn mk() -> T { return T { v: 7 }; }
    }
    use inner::T;
    pub fn via_inner() -> i32 { let t: T = inner::mk(); return t.v(); }
    pub struct P { x: i32 }
    impl Ord for P {
        fn less_than(self: ref(Self), other: ref(Self)) -> bool { return (self.x < other.x); }
    }
    pub fn p(x: i32) -> P { return P { x: x }; }
}
use m::inner::T;
use m::P;
fn main() -> i32 {
    let x: S = S { a: 1 };
    let t: T = m::inner::mk();
    let a: P = m::p(9);
    let b: P = m::p(4);
    let c: P = math::min(a, b);
    // 1 + 6 + 7 + 7 + 4 = 25
    return ((((x.a() + m::inside()) + t.v()) + m::via_inner()) + c.x);
}
"#;
    if let Some(code) = run("issue125", src) {
        assert_eq!(code, 25);
    }
}

#[test]
fn root_and_module_generic_structs_with_one_name_stay_apart() {
    // Issue #132: generic structs kept their bare name in typecheck and
    // mono, so `mod m { struct Box[T] }` replaced the root `Box[T]` and
    // `a.v` was "no field 'v' on struct 'Box'".
    let src = r#"
struct Box[T] { v: T, }
mod m {
    pub struct Box[T] { w: T, extra: i32, }
    pub fn make() -> Box[i64] {
        return Box { w: cast(i64, 5), extra: 7 };
    }
    pub fn get(b: Box[i64]) -> i64 {
        return (b.w + cast(i64, b.extra));
    }
    pub fn first[T](b: ref(Box[T])) -> T { return b.w; }
    pub fn twelve() -> i32 {
        let b: Box[i32] = Box { w: 12, extra: 0 };
        return first(addr(b));
    }
    mod inner {
        pub struct Box[T] { z: T, }
        pub fn one() -> i32 { let b: Box[i32] = Box { z: 1 }; return b.z; }
    }
}
fn main() -> i32 {
    let a: Box[i32] = Box { v: 3 };
    // 3 + 12 + 12 + 1 = 28
    return (((a.v + cast(i32, m::get(m::make()))) + m::twelve()) + m::inner::one());
}
"#;
    if let Some(code) = run("issue132", src) {
        assert_eq!(code, 28);
    }

    // Different types: passing the root one for the module one is a
    // type error.
    let src = r#"
struct Box[T] { v: T, }
mod m {
    pub struct Box[T] { v: T, }
    pub fn get(b: Box[i32]) -> i32 { return b.v; }
}
fn main() -> i32 {
    let x: Box[i32] = Box { v: 1 };
    return m::get(x);
}
"#;
    let e = rejected("issue132_mismatch", src);
    assert!(e.contains("expected `m::Box[i32]`, got `Box[i32]`"), "{e}");
}
