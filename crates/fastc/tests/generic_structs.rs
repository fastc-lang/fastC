//! Generic structs in the analyses (#422).
//!
//! Every analysis that asks what a struct value holds (an `mref`, a
//! reference, a slice, memory it owns) reads a generic struct's fields at
//! the instance's type arguments (`Box[Inner]` holds what `Inner` holds,
//! `Holder[i32]` holds its `slice(u8)` field), once per instance, so a
//! recursive generic struct ends. A generic struct written without its
//! type arguments, or recursing with ever larger ones, is a type error.
//!
//! Each `rejected` case below was accepted before #422 unless it says
//! otherwise; the `accepted` ones must stay accepted.

use std::path::Path;
use std::process::Command;

fn fastc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fastc"))
}

/// `fastc check` on `source`: `Ok(())` or the diagnostics (as JSON, so
/// a message is never wrapped).
fn check(dir: &Path, name: &str, source: &str) -> Result<(), String> {
    let src = dir.join(format!("{name}.fc"));
    std::fs::write(&src, source).unwrap();
    let out = fastc()
        .arg("check")
        .arg(&src)
        .args(["--output-format", "json"])
        .output()
        .unwrap();
    assert!(
        out.status.code().is_some(),
        "{name}: the compiler was killed by a signal:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

fn rejected(name: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    match check(dir.path(), name, source) {
        Ok(()) => panic!("{name} was accepted; expected `{expected}`"),
        Err(e) => assert!(
            e.contains(expected),
            "{name} rejected without `{expected}`:\n{e}"
        ),
    }
}

fn accepted(name: &str, source: &str) {
    let dir = tempfile::tempdir().unwrap();
    if let Err(e) = check(dir.path(), name, source) {
        panic!("{name} was rejected:\n{e}");
    }
}

const BOX: &str = "struct Box[T] { v: T, }\n";

// --- untrusted (RFC 0025, #363)

#[test]
fn untrusted_reads_a_generic_struct_at_its_arguments() {
    let inner = "struct Inner { m: mref(i32), }\n";
    // Was accepted: `Box[Inner]` was read as holding a bare `T`.
    rejected(
        "box_of_inner",
        &format!(
            "{BOX}{inner}fn sink(b: untrusted(Box[Inner])) -> i32 {{ return 0; }}\n\
             fn main() -> i32 {{ let x = 1; let b: Box[Inner] = Box {{ v: Inner {{ m: addrm(x) }} }}; \
             return sink(b); }}\n"
        ),
        "can't be used as `untrusted(Box[Inner])`",
    );
    // One level deeper, through a generic struct's field that names
    // another instance.
    rejected(
        "outer_of_inner",
        &format!(
            "{BOX}{inner}struct Outer[T] {{ b: Box[T], n: i32, }}\n\
             fn sink(o: untrusted(Outer[Inner])) -> i32 {{ return 0; }}\n\
             fn main() -> i32 {{ let x = 1; \
             let o: Outer[Inner] = Outer {{ b: Box {{ v: Inner {{ m: addrm(x) }} }}, n: 0 }}; \
             return sink(o); }}\n"
        ),
        "can't be used as `untrusted(Outer[Inner])`",
    );
    // Already refused before: the argument itself is an `mref`.
    rejected(
        "box_of_mref",
        &format!(
            "{BOX}fn sink(b: untrusted(Box[mref(i32)])) -> i32 {{ return 0; }}\n\
             fn main() -> i32 {{ let x = 1; let b: Box[mref(i32)] = Box {{ v: addrm(x) }}; \
             return sink(b); }}\n"
        ),
        "can't be used as `untrusted(Box[mref(i32)])`",
    );
    accepted(
        "box_of_plain",
        &format!(
            "{BOX}struct P {{ x: i32, }}\nfn sink(b: untrusted(Box[P])) -> i32 {{ return 0; }}\n\
             fn main() -> i32 {{ let b: Box[P] = Box {{ v: P {{ x: 1 }} }}; return sink(b); }}\n"
        ),
    );
}

// --- views (RFC 0017, #287)

const VIEW_MAIN: &str = "fn main() -> i32 { let v: Vec[u8] = vec::new(cast(u8, 0)); \
                         vec::push(addrm(v), 7); return grow(addrm(v)); }\n";

#[test]
fn a_view_cannot_ride_out_in_a_generic_struct_field() {
    // Was accepted, and read freed memory at run time: the field
    // `s: slice(u8)` is not in the type arguments of `Holder[i32]`.
    rejected(
        "holder_field",
        &format!(
            "struct Holder[T] {{ s: slice(u8), n: T, }}\n\
             fn keep(s: slice(u8)) -> Holder[i32] {{ return Holder {{ s: s, n: 0 }}; }}\n\
             fn grow(v: mref(Vec[u8])) -> i32 {{ let h: Holder[i32] = keep(vec::as_bytes(v)); \
             vec::release(v); return cast(i32, at(h.s, 0)); }}\n{VIEW_MAIN}"
        ),
        "the call returns `Holder[i32]`, which could hold the view",
    );
    // Through a field that names another generic instance.
    rejected(
        "nested_field",
        &format!(
            "{BOX}struct Wrap[T] {{ b: Box[slice(T)], }}\n\
             fn keep(s: slice(u8)) -> Wrap[u8] {{ return Wrap {{ b: Box {{ v: s }} }}; }}\n\
             fn grow(v: mref(Vec[u8])) -> i32 {{ let w: Wrap[u8] = keep(vec::as_bytes(v)); \
             vec::release(v); return cast(i32, at(w.b.v, 0)); }}\n{VIEW_MAIN}"
        ),
        "the call returns `Wrap[u8]`, which could hold the view",
    );
    // Already refused before: the slice is a type argument.
    rejected(
        "box_of_slice",
        &format!(
            "{BOX}fn keep(s: slice(u8)) -> Box[slice(u8)] {{ return Box {{ v: s }}; }}\n\
             fn grow(v: mref(Vec[u8])) -> i32 {{ let b: Box[slice(u8)] = keep(vec::as_bytes(v)); \
             vec::release(v); return 0; }}\n{VIEW_MAIN}"
        ),
        "the call returns `Box[slice(u8)]`, which could hold the view",
    );
    // A result that holds no reference, and the prelude's containers.
    accepted(
        "box_of_count",
        &format!(
            "{BOX}fn count(s: slice(u8)) -> Box[usize] {{ return Box {{ v: s.len }}; }}\n\
             fn copy(s: slice(u8)) -> Vec[u8] {{ return vec::new(cast(u8, 0)); }}\n\
             fn grow(v: mref(Vec[u8])) -> i32 {{ let b: Box[usize] = count(vec::as_bytes(v)); \
             let c: Vec[u8] = copy(vec::as_bytes(v)); vec::release(addrm(c)); \
             return cast(i32, b.v); }}\n{VIEW_MAIN}"
        ),
    );
}

// --- ownership (RFC 0008), no-alias (RFC 0016), escape (RFC 0007)

#[test]
fn ownership_noalias_and_escape_read_instances() {
    // These read fields at the arguments already; kept as regressions
    // (and the ownership one catches `struct-instance-fields-unsubstituted`).
    rejected(
        "box_of_str_copied",
        &format!(
            "{BOX}fn release(b: Box[Str]) -> void {{ let s = b.v; str::dispose(addrm(s)); }}\n\
             fn main() -> i32 {{ let a: Box[Str] = Box {{ v: str::from_cstr(cstr(\"ada\")) }}; \
             release(a); release(a); return 0; }}\n"
        ),
        "after `a` was moved",
    );
    rejected(
        "box_of_mref_aliased",
        &format!(
            "{BOX}fn f(a: Box[mref(i32)], b: ref(i32)) -> i32 {{ return deref(b); }}\n\
             fn main() -> i32 {{ let x = 1; let m: Box[mref(i32)] = Box {{ v: addrm(x) }}; \
             return f(m, addr(x)); }}\n"
        ),
        "an `mref` is exclusive",
    );
    rejected(
        "box_of_ref_escapes",
        &format!(
            "{BOX}fn leak() -> Box[ref(i32)] {{ let x = 1; return Box {{ v: addr(x) }}; }}\n\
             fn main() -> i32 {{ let b = leak(); return deref(b.v); }}\n"
        ),
        "does not outlive this function",
    );
    accepted(
        "box_of_str_moved_once",
        &format!(
            "{BOX}fn main() -> i32 {{ let a: Box[Str] = Box {{ v: str::from_cstr(cstr(\"ada\")) }}; \
             let b: Box[Str] = a; str::dispose(addrm(b.v)); return 0; }}\n"
        ),
    );
}

// --- type arguments

#[test]
fn a_generic_struct_needs_its_type_arguments() {
    // Was accepted, and emitted C that doesn't compile (`unknown type
    // name 'Box'`).
    rejected(
        "param",
        &format!("{BOX}fn get(b: Box) -> i32 {{ return 0; }}\nfn main() -> i32 {{ return 0; }}\n"),
        "`Box` needs type arguments: `Box[T]`",
    );
    rejected(
        "behind_a_ref",
        &format!(
            "{BOX}fn get(b: ref(Box)) -> i32 {{ return 0; }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "`Box` needs type arguments: `Box[T]`",
    );
    rejected(
        "field",
        &format!("{BOX}struct S {{ b: Box, }}\nfn main() -> i32 {{ return 0; }}\n"),
        "`Box` needs type arguments: `Box[T]`",
    );
    rejected(
        "two_params",
        "struct Pair[A, B] { a: A, b: B, }\nfn get(p: Pair) -> i32 { return 0; }\n\
         fn main() -> i32 { return 0; }\n",
        "`Pair` needs type arguments: `Pair[A, B]`",
    );
    rejected(
        "too_many",
        &format!(
            "{BOX}fn get(b: Box[i32, i32]) -> i32 {{ return 0; }}\nfn main() -> i32 {{ return 0; }}\n"
        ),
        "struct `Box` takes 1 type argument, but `Box[i32, i32]` gives 2",
    );
    rejected(
        "not_generic",
        "struct S { x: i32, }\nfn get(s: S[i32]) -> i32 { return 0; }\n\
         fn main() -> i32 { return 0; }\n",
        "struct `S` is not generic, but `S[i32]` gives it type arguments",
    );
    accepted(
        "with_arguments",
        &format!(
            "{BOX}fn get(b: ref(Box[i32])) -> i32 {{ return deref(b).v; }}\n\
             fn main() -> i32 {{ let b = Box {{ v: 0 }}; return get(addr(b)); }}\n"
        ),
    );
}

// --- recursion

#[test]
fn recursive_generic_structs_end() {
    // Was accepted by nothing: the type checker never returned.
    rejected(
        "ever_larger",
        "struct G[T] { v: T, next: ref(G[opt(T)]), }\n\
         fn id(g: ref(G[i32])) -> i32 { return 0; }\nfn main() -> i32 { return 0; }\n",
        "`G` refers to `G[opt(T)]` inside its own definition with new type arguments",
    );
    rejected(
        "ever_larger_mutual",
        "struct A[T] { b: ref(B[T]), }\nstruct B[U] { a: opt(ref(A[Vec[U]])), }\n\
         fn main() -> i32 { return 0; }\n",
        "refers to `A[Vec[U]]` inside its own definition with new type arguments",
    );
    // Recursion with the parameters passed through, or with a closed
    // argument, has finitely many instances.
    accepted(
        "regular",
        "struct N[T] { v: T, next: opt(ref(N[T])), }\nstruct C[T] { v: T, o: opt(ref(C[i32])), }\n\
         struct Inner { m: mref(i32), }\n\
         fn a(n: untrusted(N[i32])) -> i32 { return 0; }\n\
         fn b(n: N[Str]) -> i32 { str::dispose(addrm(n.v)); return 0; }\n\
         fn main() -> i32 { let n = N { v: 1, next: none(ref(N[i32])) }; \
         let c = C { v: 2, o: none(ref(C[i32])) }; return a(n) + (c.v - 2); }\n",
    );
    // An enum holding a generic struct instance used to overflow the
    // checker's stack (the instance was walked without a seen key). The
    // compiler must now end; whatever it says, it says it.
    let dir = tempfile::tempdir().unwrap();
    let _ = check(
        dir.path(),
        "enum_of_instance",
        "struct L[T] { v: T, next: opt(L[T]), }\nenum E { A(L[i32]), B, }\n\
         fn main() -> i32 { return 0; }\n",
    );
}
