//! Empty containers own no memory, so a seed leaks nothing (#269).
//!
//! `vec::new(seed)` / `vec::with_capacity(seed, n)` / `deque::new(seed)` /
//! `hashmap::new_map(k, v)` take a seed only to fix the element type.
//! Before 1.6 every empty `Vec` (and so every `str::make()`) allocated a
//! 1-byte buffer, so an owning seed such as `str::make()` leaked it:
//! there was no leak-free way to build a `Vec[Str]`, and `fs::list_dir`
//! leaked on every call. Now a vec of capacity 0 has a null buffer (as
//! after `vec::release`), so an empty seed owns nothing.
//!
//! These programs run under AddressSanitizer **with LeakSanitizer on**
//! and must report nothing. Skipped (with a message) when no C compiler
//! with a working LeakSanitizer is installed.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// The C compilers whose LeakSanitizer works here: a probe that leaks
/// must be reported (LSan needs ptrace, which some sandboxes deny).
fn leak_checking_compilers(dir: &Path) -> Vec<String> {
    let probe = dir.join("probe.c");
    std::fs::write(
        &probe,
        "#include <stdlib.h>\nvoid *volatile keep;\nint main(void) { keep = malloc(7); keep = 0; return 0; }\n",
    )
    .unwrap();
    ["gcc", "clang"]
        .into_iter()
        .filter(|cc| {
            let bin = dir.join(format!("probe_{cc}"));
            let built = Command::new(cc)
                .args(["-fsanitize=address", "-g"])
                .arg(&probe)
                .arg("-o")
                .arg(&bin)
                .output()
                .is_ok_and(|o| o.status.success());
            built
                && Command::new(&bin)
                    .env("ASAN_OPTIONS", "detect_leaks=1")
                    .output()
                    .is_ok_and(|o| {
                        String::from_utf8_lossy(&o.stderr).contains("detected memory leaks")
                    })
        })
        .map(String::from)
        .collect()
}

/// Compile `source`, run it under ASan + LSan + UBSan with every
/// compiler that can, and return `(compiler, exit code, stdout, stderr)`.
fn run_leak_checked(name: &str, source: &str) -> Vec<(String, Option<i32>, String, String)> {
    let dir = tempfile::tempdir().unwrap();
    let ccs = leak_checking_compilers(dir.path());
    if ccs.is_empty() {
        eprintln!("skipping {name}: no C compiler with a working LeakSanitizer");
        return Vec::new();
    }
    let src = dir.path().join(format!("{name}.fc"));
    let c_file = dir.path().join(format!("{name}.c"));
    std::fs::write(&src, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&src)
        .arg("-o")
        .arg(&c_file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name} did not compile:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
            .arg("-lm")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{cc} {name}.c failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = Command::new(&bin)
            .current_dir(dir.path())
            .env("ASAN_OPTIONS", "detect_leaks=1")
            .output()
            .unwrap();
        runs.push((
            cc,
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    runs
}

fn assert_no_leak(name: &str, source: &str, expected_stdout: &str) {
    for (cc, code, stdout, stderr) in run_leak_checked(name, source) {
        assert!(
            !stderr.contains("Sanitizer") && !stderr.contains("runtime error"),
            "{cc}: {name}: sanitizer report:\n{stderr}"
        );
        assert_eq!(code, Some(0), "{cc}: {name}:\n{stderr}");
        assert_eq!(stdout, expected_stdout, "{cc}: {name}");
    }
}

/// The issue's program: an empty `Vec[Str]` seeded with `str::make()`.
#[test]
fn an_empty_vec_of_strings_leaks_nothing() {
    assert_no_leak(
        "issue_269",
        "fn main() -> i32 {
    let names: Vec[Str] = vec::new(str::make());
    vec::release(addrm(names));
    return 0;
}
",
        "",
    );
}

/// Every seeded constructor with an empty owning seed, filled and
/// released: `Vec[Str]`, `Vec[Vec[i32]]`, `with_capacity`, `Deque[Str]`,
/// `HashMap[Str, Str]`, `HashSet[Str]`, and `str::split`.
#[test]
fn seeded_containers_of_owning_values_leak_nothing() {
    assert_no_leak(
        "seeds",
        "fn free_inner(v: mref(Vec[i32])) -> void {
    vec::release(v);
}

fn main() -> i32 {
    let names: Vec[Str] = vec::new(str::make());
    vec::push(addrm(names), str::from_cstr(cstr(\"a\")));
    let sized: Vec[Str] = vec::with_capacity(str::make(), cast(usize, 3));
    vec::push(addrm(sized), str::from_cstr(cstr(\"b\")));
    let nested: Vec[Vec[i32]] = vec::new(vec::new(0));
    let inner: Vec[i32] = vec::new(0);
    vec::push(addrm(inner), 7);
    vec::push(addrm(nested), inner);
    let d: Deque[Str] = deque::new(str::make());
    deque::push_back(addrm(d), str::from_cstr(cstr(\"c\")));
    let m: HashMap[Str, i32] = hashmap::new_map(str::make(), 0);
    discard(hashmap::put(addrm(m), str::from_cstr(cstr(\"k\")), 1));
    let set: HashSet[Str] = hashset::new_set(str::make());
    discard(hashset::insert(addrm(set), str::from_cstr(cstr(\"s\"))));
    let text: Str = str::from_cstr(cstr(\"x,,y\"));
    let parts: Vec[Str] = str::split(addr(text), cast(u8, 44));
    io::print_i64(cast(i64, ((((names.len + sized.len) + nested.len) + parts.len))));
    io::put_char(10);
    vec::release_with(addrm(parts), str::dispose);
    str::dispose(addrm(text));
    hashset::release_with(addrm(set), str::dispose);
    hashmap::release_map_with(addrm(m), str::dispose, drop_i32);
    deque::release_with(addrm(d), str::dispose);
    vec::release_with(addrm(nested), free_inner);
    vec::release_with(addrm(sized), str::dispose);
    vec::release_with(addrm(names), str::dispose);
    return 0;
}

fn drop_i32(x: mref(i32)) -> void {
    discard(x);
}
",
        "6\n",
    );
}

/// An empty `Str` and an empty `Vec` that are never pushed to need no
/// release at all, and a later push still works.
#[test]
fn an_empty_str_owns_no_memory_until_a_push() {
    assert_no_leak(
        "empty_str",
        "fn main() -> i32 {
    let unused: Str = str::make();
    let also: Vec[u8] = vec::new(cast(u8, 0));
    let s: Str = str::make();
    str::push_byte(addrm(s), cast(u8, 104));
    str::push_byte(addrm(s), cast(u8, 105));
    io::print_str(addr(s));
    io::put_char(10);
    str::dispose(addrm(s));
    discard(unused);
    discard(also);
    return 0;
}
",
        "hi\n",
    );
}

/// `fs::list_dir` built its `Vec[Str]` from `vec::new(str::make())` and
/// leaked the seed on every call.
#[test]
fn list_dir_leaks_nothing() {
    assert_no_leak(
        "list_dir",
        "fn main() -> i32 {
    let caps: Caps = caps::init();
    let here: Str = str::from_cstr(cstr(\".\"));
    let n: usize = cast(usize, 0);
    if let some(names) = fs::list_dir(addr(caps.fs_read), addr(here)) {
        n = names.len;
        vec::release_with(addrm(names), str::dispose);
    }
    str::dispose(addrm(here));
    if (n == cast(usize, 0)) {
        return 1;
    }
    return 0;
}
",
        "",
    );
}
