//! An `mref(T)` is accepted where a `ref(T)` is expected (since 1.6): a
//! function that changes a vector through `out: mref(Vec[u8])` can read
//! its length with `vec::len(out)` and pass it to a read-only helper,
//! as Rust passes a `&mut T` where a `&T` is expected. The other way
//! round stays an error, and the callee still can't write through the
//! read-only reference.

use std::process::Command;

fn fastc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
}

fn have_cc() -> bool {
    Command::new("cc").arg("--version").output().is_ok()
}

fn check(src: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.fc");
    std::fs::write(&path, src).unwrap();
    let out = fastc()
        .args(["check", "t.fc"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

const READS_THROUGH_MREF: &str = r#"
struct Point {
    x: i32,
    y: i32,
}

fn total(v: ref(Vec[u8])) -> usize {
    return vec::len(v);
}

fn sum(p: ref(Point)) -> i32 {
    return deref(p).x + deref(p).y;
}

fn fill(out: mref(Vec[u8]), p: mref(Point)) -> i64 {
    vec::push(out, 7);
    vec::push(out, 8);
    deref(p).x = 3;
    let n = total(out) + vec::len(out);
    let first = vec::get(out, 0);
    return cast(i64, n) + cast(i64, sum(p)) + cast(i64, first);
}

fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    let p = Point { x: 0, y: 1 };
    let r = fill(addrm(v), addrm(p));
    vec::release(addrm(v));
    if r != 15 {
        return 1;
    }
    return 0;
}
"#;

#[test]
fn an_mref_is_passed_where_a_ref_is_expected() {
    let (ok, text) = check(READS_THROUGH_MREF);
    assert!(ok, "{text}");
    if !have_cc() {
        eprintln!("skipping the run: no C compiler");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let o = fastc()
        .args(["new", "p", "--no-agent-files"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success());
    let root = dir.path().join("p");
    std::fs::write(root.join("src/main.fc"), READS_THROUGH_MREF).unwrap();
    let o = fastc()
        .args(["run"])
        .current_dir(&root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn a_read_only_projection_cannot_be_borrowed_for_writing() {
    for body in [
        "let p = addrm(x.qty);",
        "let p = addrm((deref(x)).qty);",
        "(deref(x)).qty = 1;",
        "str::dispose(addrm((deref(x)).name));",
    ] {
        let (ok, text) = check(&format!(
            "struct Item {{ qty: i32, name: Str, }}\n\
             fn read(x: ref(Item)) -> i32 {{ {body} return x.qty; }}"
        ));
        assert!(!ok && text.contains("read-only"), "{body}: {text}");
    }
    let (ok, text) = check(
        "struct Item { qty: i32, name: Str, }\n\
         fn edit(x: mref(Item)) { let p = addrm((deref(x)).qty); deref(p) = 2; }",
    );
    assert!(ok, "{text}");
}

#[test]
fn reference_conversion_is_only_for_the_value_itself() {
    for src in [
        "fn change(x: mref(mref(Str))) -> void { let p: mref(ref(Str)) = x; }",
        "fn change(x: mref(i32)) { deref(x) = 1; }\n\
         fn accept(f: fn(ref(i32)) -> void) { }\n\
         fn call() { accept(change); }",
    ] {
        let (ok, text) = check(src);
        assert!(!ok && text.contains("type mismatch"), "{src}: {text}");
    }
}

#[test]
fn a_ref_is_still_not_an_mref() {
    let (ok, text) = check(
        "fn grow(v: ref(Vec[u8])) {\n    vec::push(v, 1);\n}\n\nfn main() -> i32 {\n    return 0;\n}\n",
    );
    assert!(!ok, "{text}");
    assert!(text.contains("type mismatch"), "{text}");
    let (ok, text) = check(
        "fn set(p: ref(i32)) {\n    deref(p) = 1;\n}\n\nfn main() -> i32 {\n    let x = 0;\n    set(addrm(x));\n    return x;\n}\n",
    );
    assert!(
        !ok,
        "a read-only reference can't be written through: {text}"
    );
}
