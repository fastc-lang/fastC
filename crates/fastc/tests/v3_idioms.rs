//! Idioms agents write that used to leave a body unmodelled, so nothing in
//! it could be proven at V3 (found by benchmarks/agent-tasks-hard): a call
//! on the right of `&&` / `||` or in a loop condition, a name declared in
//! two scopes, a struct field read, a struct literal returned, a division
//! guarded by `&&`, a count returned from a vector's length, and a second
//! container parameter of another element type. Each must now prove, and
//! each guard must still matter: without it the obligation is not proven.

use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use fastc::{P10Config, compile_with_p10_and_discharge};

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

fn proven(s: &Status) -> bool {
    matches!(s, Status::Proven { .. })
}

/// Every obligation and safety check of `func` (its call sites included).
fn all_of<'a>(r: &'a DischargeReport, func: &str) -> Vec<(String, &'a Status)> {
    let mut out: Vec<(String, &Status)> = r
        .obligations
        .iter()
        .filter(|o| o.function == func || o.function.starts_with(&format!("{func}::")))
        .map(|o| (format!("{} {:?} {}", o.function, o.kind, o.id), &o.status))
        .collect();
    out.extend(r.checks.iter().filter(|c| c.function == func).map(|c| {
        (
            format!("{} check {:?} {}", c.function, c.kind, c.id),
            &c.status,
        )
    }));
    out
}

fn assert_all_proven(r: &DischargeReport, func: &str) {
    let all = all_of(r, func);
    assert!(!all.is_empty(), "nothing reported for {func}");
    for (what, s) in &all {
        assert!(proven(s), "{what}: {s:?}");
    }
}

fn assert_some_unproven(r: &DischargeReport, func: &str) {
    let all = all_of(r, func);
    assert!(
        all.iter().any(|(_, s)| !proven(s)),
        "{func}: everything proven, the guard didn't matter: {all:?}"
    );
}

#[test]
fn local_map_size_and_membership_follow_the_key_value() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@verify(V3)
@ensures(result)
fn roundtrip(k: i32) -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    let empty = hashmap::empty_map(addr(m));
    discard(hashmap::put(addrm(m), k, 1));
    let found = hashmap::has_key(addr(m), addr(k));
    discard(hashmap::put(addrm(m), k, 2));
    let n = hashmap::count_map(addr(m));
    discard(hashmap::drop_key(addrm(m), addr(k)));
    let gone = !hashmap::has_key(addr(m), addr(k));
    let left = m.len;
    hashmap::release_map(addrm(m));
    return empty && found && (n == 1) && gone && (left == 0);
}

fn update(dst: mref(i32), key: i32, v: i32) { deref(dst) = v; }
fn take(key: i32, v: i32) {}
fn zero(dst: mref(i32)) { deref(dst) = 0; }

@verify(V3)
@ensures(result)
fn callbacks(k: i32) -> bool {
    let m: HashMap[i32, i32] = hashmap::seeded_map(0, 0, cast(u64, 1), cast(u64, 2));
    let inserted = hashmap::entry(addrm(m), k, 1, update);
    let updated = hashmap::entry(addrm(m), k, 2, update);
    let found = hashmap::get_mut(addrm(m), addr(k), zero);
    let n = m.len;
    let remains = hashmap::remove_with(addrm(m), addr(k), take);
    let gone = !hashmap::has_key(addr(m), addr(k));
    return inserted && updated && found && (n == 1) && !remains && gone && (m.len == 0);
}

@verify(V3)
@ensures(result)
fn fallible(k: i32) -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    let r = hashmap::try_insert(addrm(m), k, 1);
    let found = is_some(hashmap::lookup(addr(m), addr(k)));
    return (is_ok(r) == found) && ((m.len == 1) == found);
}

@verify(V3)
@ensures(result)
fn tags() -> bool {
    let m: HashMap[i32, i32] = hashmap::with_cap_map(0, 0, cast(usize, 8));
    let k: i32 = 3;
    let first = hashmap::put(addrm(m), 3, 1);
    let second = hashmap::put(addrm(m), k, 2);
    let removed = hashmap::drop_key(addrm(m), addr(k));
    let missing = hashmap::drop_key(addrm(m), addr(k));
    return !is_some(first) && is_some(second) && is_some(removed) && !is_some(missing);
}

@ensures(result)
fn may_fail(k: i32) -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    discard(hashmap::try_insert(addrm(m), k, 1));
    return hashmap::has_key(addr(m), addr(k));
}

struct NeverEqual { id: i32, }
impl Hash for NeverEqual {
    fn hash(self: ref(Self)) -> usize { return cast(usize, 0); }
}
impl Eq for NeverEqual {
    fn eq(self: ref(Self), other: ref(Self)) -> bool { return false; }
}

@ensures(result)
fn custom_key() -> bool {
    let k: NeverEqual = NeverEqual { id: 1 };
    let m: HashMap[NeverEqual, i32] = hashmap::new_map(k, 0);
    discard(hashmap::put(addrm(m), k, 1));
    return hashmap::has_key(addr(m), addr(k));
}

@verify(V3)
@ensures(result)
fn two_keys(k: u64, j: u64) -> bool {
    let m: HashMap[u64, i32] = hashmap::new_map(k, 0);
    discard(hashmap::put(addrm(m), k, 1));
    discard(hashmap::put(addrm(m), j, 2));
    let n = m.len;
    discard(hashmap::drop_key(addrm(m), addr(j)));
    let gone = !hashmap::has_key(addr(m), addr(j));
    if k == j { return gone && (n == 1) && (m.len == 0); }
    return gone && (n == 2) && (m.len == 1);
}

@ensures(result)
fn other_key(k: i32, j: i32) -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    discard(hashmap::put(addrm(m), k, 1));
    discard(hashmap::put(addrm(m), j, 2));
    discard(hashmap::drop_key(addrm(m), addr(j)));
    return !hashmap::has_key(addr(m), addr(k));
}

@ensures(result)
fn changed_key() -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    let k: i32 = 1;
    discard(hashmap::put(addrm(m), k, 1));
    k = 2;
    return hashmap::has_key(addr(m), addr(k));
}

@ensures(result)
fn conditional(k: i32, insert: bool) -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    if insert {
        discard(hashmap::put(addrm(m), k, 1));
    }
    return hashmap::has_key(addr(m), addr(k));
}

fn clear(m: mref(HashMap[i32, i32]), k: i32) {
    discard(hashmap::drop_key(m, addr(k)));
}

@ensures(result)
fn lent(k: i32) -> bool {
    let m: HashMap[i32, i32] = hashmap::new_map(0, 0);
    discard(hashmap::put(addrm(m), k, 1));
    clear(addrm(m), k);
    return hashmap::has_key(addr(m), addr(k));
}

fn main() -> i32 { return 0; }
"#;
    let r = report(src);
    for f in ["roundtrip", "callbacks", "fallible", "tags", "two_keys"] {
        assert_all_proven(&r, f);
    }
    for f in [
        "changed_key",
        "conditional",
        "lent",
        "other_key",
        "may_fail",
        "custom_key",
    ] {
        let claim = r
            .obligations
            .iter()
            .find(|o| o.function == f && o.kind == ObligationKind::Ensures)
            .unwrap();
        assert!(
            !proven(&claim.status),
            "{f}: a false postcondition was proven"
        );
    }
}

/// `(i < n) && (vec::get(v, i) == c)`: the call runs only when `i < n`, as
/// in C, so its bound is proven; the same call on the left of `&&` is not.
#[test]
fn a_call_on_the_right_of_and_is_guarded_by_the_left() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result <= v.len)
fn skip(v: ref(Vec[u8]), c: u8) -> usize {
    let n = vec::len(v);
    let i: usize = 0;
    @invariant(i <= n)
    while (i < n) && (vec::get(v, i) == c) {
        i += 1;
    }
    return i;
}

fn last_is(v: ref(Vec[u8]), c: u8) -> bool {
    let n = vec::len(v);
    return (n > 0) && (vec::get(v, n - 1) == c);
}

fn none_or_zero(v: ref(Vec[u8])) -> bool {
    return (vec::len(v) == 0) || (vec::get(v, 0) == 0);
}

fn unguarded(v: ref(Vec[u8]), i: usize) -> bool {
    return (vec::get(v, i) == 0) && (i < vec::len(v));
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    for f in ["skip", "last_is", "none_or_zero"] {
        assert_all_proven(&r, f);
    }
    assert_some_unproven(&r, "unguarded");
}

/// `(d != 0) && ((x / d) > k)`: the division's check is guarded by the
/// left operand, so it is proven; the same division unguarded is not.
#[test]
fn a_safety_check_on_the_right_of_and_is_guarded() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
fn too_many(count: u64, elem: u64, room: u64) -> bool {
    return (elem != 0) && (count > (room / elem));
}

fn either(a: i32, b: i32) -> bool {
    return (b == 0) || ((a % b) == 0);
}

fn too_many_unguarded(count: u64, elem: u64, room: u64) -> bool {
    return (count > (room / elem)) && (elem != 0);
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    assert_all_proven(&r, "too_many");
    // `a % b` with `b == -1` and `a == MIN` still overflows.
    assert_some_unproven(&r, "either");
    assert_some_unproven(&r, "too_many_unguarded");
}

/// Two `for (let i: usize = ...)` loops and a `let ch` in two branches:
/// the same name at the same type in two scopes keeps the body modelled.
/// Two declarations at different types still do not.
#[test]
fn a_name_declared_in_two_scopes_at_one_type_is_modelled() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result >= 0)
fn count2(v: ref(Vec[u8])) -> i64 {
    let n = vec::len(v);
    let k: i64 = 0;
    @invariant((k >= 0) && (k <= 1000000))
    for (let i: usize = 0; i < n; i += 1) {
        let ch = vec::get(v, i);
        if (ch == 1) && (k < 1000000) {
            k += 1;
        }
    }
    @invariant((k >= 0) && (k <= 1000000))
    for (let i: usize = 0; i < n; i += 1) {
        let ch = vec::get(v, i);
        if (ch == 2) && (k < 1000000) {
            k += 1;
        }
    }
    return k;
}

@ensures(result >= 0)
fn mixed(a: i32) -> i32 {
    if a > 0 {
        let t: i32 = 1;
        return t;
    }
    let t: i64 = 2;
    return cast(i32, t);
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    assert_all_proven(&r, "count2");
    let ens = r
        .obligations
        .iter()
        .find(|o| o.function == "mixed" && o.kind == ObligationKind::Ensures)
        .expect("mixed's @ensures");
    let why = format!("{:?}", ens.status);
    assert!(
        !proven(&ens.status) && why.contains("declared more than once"),
        "{why}"
    );
}

/// A struct read through `mref` (`deref(w).next`) and a struct literal
/// returned: the fields' values are unknown, but the body is modelled, so
/// what doesn't depend on them is proven.
#[test]
fn struct_fields_and_literals_keep_the_body_modelled() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
struct Win {
    next: u32,
    bits: u64,
}

fn win(start: u32) -> Win {
    return Win { next: start, bits: 0 };
}

// Sequence numbers are modulo 2^32: the window arithmetic wraps on
// purpose (RFC 0033).
@overflow(wrap)
@ensures((result >= -2) && (result <= 1))
fn offer(w: mref(Win), seq: u32) -> i32 {
    let d = seq - deref(w).next;
    if d == 0 {
        deref(w).next = deref(w).next + 1;
        deref(w).bits = deref(w).bits >> 1;
        return 1;
    }
    if d <= 63 {
        deref(w).bits = deref(w).bits | (cast(u64, 1) << cast(u64, d - 1));
        return 0;
    }
    if d < 2147483648 {
        return -1;
    }
    return -2;
}

@ensures(result >= 0)
fn shift_by_field(w: ref(Win)) -> i32 {
    let b = deref(w).bits << cast(u64, deref(w).next);
    discard(b);
    return 0;
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    assert_all_proven(&r, "offer");
    // A shift by an unknown field value may be out of range.
    assert_some_unproven(&r, "shift_by_field");
}

/// `cast(i64, vec::len(addr(v)))`: no length is above `isize::MAX`, so the
/// cast keeps its value and the count is proven non-negative. A
/// `ref(Vec[u8])` keeps its length next to an `mref(Vec[u64])`, which
/// can't reach it.
#[test]
fn counts_and_containers_of_other_element_types() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result >= 0)
fn widen(src: ref(Vec[u8]), out: mref(Vec[u64])) -> i64 {
    vec::clear(out);
    let n = vec::len(src);
    @invariant(i <= n)
    for (let i: usize = 0; i < n; i += 1) {
        vec::push(out, cast(u64, vec::get(src, i)));
    }
    return cast(i64, n);
}

@ensures(result >= 0)
fn local_count(n: u8) -> i64 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    @invariant(k <= n)
    for (let k: u8 = 0; k < n; k += 1) {
        vec::push(addrm(v), k);
    }
    let c = cast(i64, vec::len(addr(v)));
    vec::release(addrm(v));
    return c;
}

fn same_type(src: ref(Vec[u8]), out: mref(Vec[u8])) -> u8 {
    if vec::len(src) == 0 {
        return 0;
    }
    vec::clear(out);
    return vec::get(src, 0);
}

struct Holder {
    target: rawm(Vec[u8]),
}

fn poke(h: ref(Holder)) {
    unsafe {
        vec::clear(addrm(deref(h.target)));
    }
}

fn raw_beside(src: ref(Vec[u8]), h: ref(Holder)) -> u8 {
    if vec::len(src) == 0 {
        return 0;
    }
    poke(h);
    return vec::get(src, 0);
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    assert_all_proven(&r, "widen");
    assert_all_proven(&r, "local_count");
    // Since 1.6 `same_type(addr(x), addrm(x))` is rejected (an `mref` is
    // exclusive, #286), so `src` keeps its length beside `out`.
    assert_all_proven(&r, "same_type");
    // A raw pointer is outside that rule: a call that gets one may change
    // the length.
    let site = r
        .obligations
        .iter()
        .find(|o| o.function.starts_with("raw_beside::call") && o.function.ends_with("vec__get_u8"))
        .expect("the vec::get call site");
    let why = format!("{:?}", site.status);
    assert!(!proven(&site.status), "{why}");
}

/// A local `Vec` built with `vec::push` and read with `vec::get`: its
/// length is tracked through the prelude calls that change it, so a test
/// `main` that reads what it pushed proves at V3, and a read past what is
/// left after `vec::pop` is disproved.
#[test]
fn a_local_vec_length_is_tracked_through_push_and_pop() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
fn pushed(n: usize) -> u8 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    @invariant((i <= n) && (v.len == i))
    for (let i: usize = 0; i < n; i += 1) {
        vec::push(addrm(v), 1);
    }
    let r: u8 = 0;
    if n > 2 {
        r = vec::get(addr(v), n - 1);
    }
    vec::release(addrm(v));
    return r;
}

fn two() -> u8 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 3);
    vec::push(addrm(v), 4);
    let a = vec::get(addr(v), 1);
    vec::clear(addrm(v));
    vec::push(addrm(v), 5);
    let b = vec::get(addr(v), 0);
    // Elements are not modelled, so a sum of two could overflow `u8`.
    return a ^ b;
}

fn after_pop() -> u8 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 3);
    vec::push(addrm(v), 4);
    discard(vec::pop(addrm(v)));
    return vec::get(addr(v), 1);
}

fn lent(w: mref(Vec[u8])) {
    vec::clear(w);
}

fn after_unknown_call() -> u8 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 3);
    lent(addrm(v));
    return vec::get(addr(v), 0);
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    assert_all_proven(&r, "pushed");
    assert_all_proven(&r, "two");
    let site = |f: &str| {
        r.obligations
            .iter()
            .find(|o| {
                o.function.starts_with(&format!("{f}::call")) && o.function.contains("vec__get")
            })
            .unwrap_or_else(|| panic!("{f}: no vec::get call site"))
    };
    assert!(
        matches!(site("after_pop").status, Status::Disproved { .. }),
        "{:?}",
        site("after_pop").status
    );
    // A user function that gets `addrm(v)` may change the length.
    assert!(
        !proven(&site("after_unknown_call").status),
        "{:?}",
        site("after_unknown_call").status
    );
}

/// Arithmetic in a loop condition (`while (i + 1) < n`): the C checks it
/// at the head of every iteration, so it is a goal there, on entry and at
/// every back edge (#403). Proven, it leaves no check behind; a condition
/// that can overflow on a later iteration is not proven.
#[test]
fn checks_in_a_loop_condition_are_goals_at_every_head() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result >= 0)
fn pairs(v: ref(Vec[u64])) -> i64 {
    let n: usize = vec::len(v);
    let i: usize = 0;
    @invariant(i <= n)
    while (i + 1) < n {
        i += 2;
    }
    return cast(i64, i);
}

fn doubles(n: usize) -> usize {
    let i: usize = 0;
    while (i * cast(usize, 2)) < n {
        i += 1;
    }
    return i;
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    assert_all_proven(&r, "pairs");
    // `i * 2 < n` holds, yet `(i + 1) * 2` can overflow on the next round.
    assert_some_unproven(&r, "doubles");
}
