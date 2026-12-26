//! Stateful code at V3 (#271): what the parallel-development benchmark's
//! reference solution had to restructure around.
//!
//! - `addr(deref(s).data)` (memory behind a reference parameter) leaves a
//!   body modelled;
//! - `f(addr(x))` / `f(addrm(x))` of a local VIR models, straight to a
//!   call that can't return the address: the body is modelled, and an
//!   `addrm` havocs `x`;
//! - a call argument that is a call of a type VIR does not model
//!   (`f(str::make())`) is evaluated for its effects;
//! - the places behind reference parameters (`deref(n)`, `deref(g).f`)
//!   are variables: read, written, in `@requires` (on entry) and
//!   `@ensures` (at the `return`), bound at call sites and havocked when
//!   lent mutably, so a stateful API can carry proven contracts;
//! - and nothing it can't justify is proven: aliasing parameters, a
//!   pointer into a field, a stored reference, a whole-struct store,
//!   `unsafe` code, a lent local.

use fastc::P10Config;
use fastc::discharge::{
    ContractObligation, DischargeConfig, DischargeReport, ObligationKind, Status,
};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    let ok = fastc::discharge::SmtBackend::detect().is_available();
    if !ok {
        eprintln!("skipping: z3 not on PATH");
    }
    ok
}

fn report(src: &str) -> DischargeReport {
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &cfg,
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap_or_else(|e| panic!("{:?}\n{}", e, src))
    .2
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

fn word(o: &ContractObligation) -> &'static str {
    match &o.status {
        Status::Proven { .. } => "proven",
        Status::Disproved { .. } => "disproved",
        Status::Runtime { .. } => "runtime",
        Status::Unknown { .. } => "unknown",
    }
}

fn expect(r: &DischargeReport, function: &str, kind: ObligationKind, want: &str, src: &str) {
    let obs = of(r, function, kind);
    assert!(!obs.is_empty(), "no {kind:?} for {function}\n{src}");
    for o in obs {
        assert_eq!(
            word(o),
            want,
            "{function} {kind:?} `{}`: {:?}\n{src}",
            fastc::fmt::expr_to_source(&o.expr),
            o.status
        );
    }
}

#[test]
fn nested_vector_capacity_is_independent_and_invalidated_on_mutable_loans() {
    if !z3() {
        return;
    }
    let src = r#"
@requires((deref(s)).data.len < (deref(s)).data.cap)
fn room(s: mref(Str)) {
    vec::push_within(addrm((deref(s)).data), cast(u8, 65));
}
@requires((deref(s)).data.len <= (deref(s)).data.cap)
fn full(s: mref(Str)) {
    vec::push_within(addrm((deref(s)).data), cast(u8, 65));
}
@requires((deref(s)).data.cap == 0)
@ensures((deref(s)).data.cap == 0)
fn grown(s: mref(Str)) {
    vec::reserve(addrm((deref(s)).data), 8);
}
@requires((deref(s)).data.cap == 0)
@ensures((deref(s)).data.cap == 0)
fn alias_vec(s: mref(Str), v: mref(Vec[u8])) {
    vec::reserve(v, 8);
}
@requires((deref(s)).data.cap == 0)
@ensures((deref(s)).data.cap == 0)
fn alias_cap(s: mref(Str), k: mref(usize)) {
    deref(k) = 8;
}
@requires((deref(s)).data.cap == 0)
@ensures((deref(s)).data.cap == 0)
fn replaced(s: mref(Str)) {
    deref(s) = str::with_cap(8);
}
@requires((deref(s)).data.cap == 0)
@ensures((deref(s)).data.cap == 0)
fn escaped(s: mref(Str)) {
    let r = addrm((deref(s)).data);
    vec::reserve(r, 8);
}
@requires((deref(s)).data.cap == 0)
@ensures((deref(s)).data.cap == 0)
fn rebound(s: mref(Str), other: mref(Str)) {
    s = other;
}
fn main() -> i32 { return 0; }
"#;
    let r = report(src);
    for (caller, proven) in [("room::", true), ("full::", false)] {
        let call = r
            .obligations
            .iter()
            .find(|o| o.kind == ObligationKind::CallSite && o.function.starts_with(caller))
            .expect("push_within must have a call-site bound");
        assert_eq!(word(call) == "proven", proven, "{caller} {:?}", call.status);
    }
    for name in [
        "grown",
        "alias_vec",
        "alias_cap",
        "replaced",
        "escaped",
        "rebound",
    ] {
        assert_ne!(
            word(of(&r, name, ObligationKind::Ensures)[0]),
            "proven",
            "{name}"
        );
    }
}

#[test]
fn slice_store_uses_the_index_before_rhs_mutation() {
    if !z3() {
        return;
    }
    let src = r#"
@ensures(result == 7)
@ensures(deref(p) == 1)
fn change(p: mref(usize)) -> i32 { deref(p) = 1; return 7; }
@requires(s.len == 2)
@ensures(at(s, 0) == 7)
fn first_slot(s: slice(i32)) -> void {
    let i: usize = 0;
    at(s, i) = change(addrm(i));
}
@requires(s.len == 2)
@ensures(at(s, 1) == 7)
fn second_slot(s: slice(i32)) -> void {
    let i: usize = 0;
    at(s, i) = change(addrm(i));
}
fn main() -> i32 { return 0; }
"#;
    let r = report(src);
    assert_eq!(
        word(of(&r, "first_slot", ObligationKind::Ensures)[0]),
        "proven"
    );
    assert_ne!(
        word(of(&r, "second_slot", ObligationKind::Ensures)[0]),
        "proven"
    );
}

#[test]
fn earlier_operands_survive_later_mutable_calls() {
    if !z3() {
        return;
    }
    let src = r#"
@ensures(result == 0)
@ensures(deref(dst) == 2)
fn reset(dst: mref(i32)) -> i32 {
    deref(dst) = 2;
    return 0;
}
@ensures(result == a)
fn first(a: i32, b: i32) -> i32 { discard(b); return a; }
@ensures(result == 1)
fn binary() -> i32 {
    let x: i32 = 1;
    return x + reset(addrm(x));
}
@ensures(result == 1)
fn args() -> i32 {
    let x: i32 = 1;
    return first(x, reset(addrm(x)));
}
@ensures(result == 1)
fn fallback() -> i32 {
    let x: i32 = 1;
    return unwrap_or(some(x), reset(addrm(x)));
}
@ensures(result == 255)
@ensures(deref(dst) == 3)
fn change(dst: mref(u8)) -> u8 {
    deref(dst) = 3;
    return 255;
}
@ensures(result == 1)
fn high() -> u8 {
    let x: u8 = 2;
    return mul_hi(x, change(addrm(x)));
}
@ensures(result == 3)
@ensures(deref(dst) == 1)
fn end_index(dst: mref(usize)) -> usize {
    deref(dst) = 1;
    return 3;
}
@requires(s.len >= 3)
@ensures(result == 1)
fn range_len(s: slice(u8)) -> usize {
    let start: usize = 2;
    let part = at(s, start..end_index(addrm(start)));
    return part.len;
}
fn main() -> i32 { return 0; }
"#;
    let correct = report(src);
    let wrong = report(&src.replace("result == 1", "result == 2"));
    for name in ["binary", "args", "fallback", "high", "range_len"] {
        expect(&correct, name, ObligationKind::Ensures, "proven", src);
        assert_ne!(
            word(of(&wrong, name, ObligationKind::Ensures)[0]),
            "proven",
            "{name}"
        );
    }
}

#[test]
fn library_record_fields_require_current_bounds() {
    if !z3() {
        return;
    }
    let src = r#"
use crypto::Sha256;
fn update(ctx: mref(Sha256), chunk: slice(u8)) -> bool {
    let limit: u64 = 2305843009213693951;
    let n = cast(u64, chunk.len);
    if n > limit { return false; }
    if deref(ctx).total > (limit - n) { return false; }
    let data: Vec[u8] = vec::from_slice(chunk);
    crypto::sha256_update(ctx, addr(data));
    vec::release(addrm(data));
    return true;
}
fn main() -> i32 { return 0; }
"#;
    let statuses = |s: &str| {
        report(s)
            .obligations
            .iter()
            .filter(|o| {
                o.function.ends_with("sha256_update") && o.function.starts_with("update::call")
            })
            .map(word)
            .collect::<Vec<_>>()
    };
    assert_eq!(statuses(src), ["proven"]);
    let missing = src.replace("if deref(ctx).total > (limit - n) { return false; }", "");
    assert_ne!(statuses(&missing), ["proven"]);
    // The first call may change the total. Its old bound no longer suffices.
    let call = "crypto::sha256_update(ctx, addr(data));";
    let twice = src.replace(call, &format!("{call}\n    {call}"));
    let outcomes = statuses(&twice);
    assert_eq!(outcomes.len(), 2);
    assert_eq!(outcomes.iter().filter(|s| **s == "proven").count(), 1);
}

#[test]
fn copied_vectors_track_length_and_invalidate_on_mutation() {
    if !z3() {
        return;
    }
    let src = r#"
@ensures(result == 7)
fn joined() -> usize {
    let a: Vec[u8] = vec::from_slice(bytes("a\0b"));
    let b: Vec[u8] = vec::clone(addr(a));
    let c: Vec[u8] = vec::concat(addr(a), addr(b));
    let d: Vec[u8] = vec::copy_range(addr(c), 0, 6);
    vec::push(addrm(d), cast(u8, 0));
    let n = vec::len(addr(d));
    vec::release(addrm(d));
    vec::release(addrm(c));
    vec::release(addrm(b));
    vec::release(addrm(a));
    return n;
}
fn main() -> i32 { return 0; }
"#;
    let r = report(src);
    assert!(
        r.obligations
            .iter()
            .filter(|o| o.function.contains("->vec__copy_range"))
            .all(|o| word(o) == "proven")
    );
    expect(&r, "joined", ObligationKind::Ensures, "proven", src);
    let wrong = src.replace("result == 7", "result == 6");
    assert_ne!(
        word(of(&report(&wrong), "joined", ObligationKind::Ensures)[0]),
        "proven"
    );
    let changed = src.replace("let n =", "shrink(addrm(d)); let n =")
        + "\nfn shrink(v: mref(Vec[u8])) { vec::clear(v); }\n";
    assert_ne!(
        word(of(&report(&changed), "joined", ObligationKind::Ensures)[0]),
        "proven"
    );
    let short = src.replace("0, 6", "0, 7");
    assert!(
        report(&short)
            .obligations
            .iter()
            .any(|o| o.function.contains("->vec__copy_range") && word(o) != "proven")
    );
}

/// The modelled-or-not verdict for each user function of `src`.
fn modelled(src: &str, function: &str) -> Result<(), String> {
    let fns = fastc::vir_program(src, "t.fc", VerifyLevel::V3).unwrap();
    let f = fns.iter().find(|f| f.name == function).unwrap();
    f.body.as_ref().map(|_| ()).map_err(Clone::clone)
}

#[test]
fn projected_struct_calls_keep_effects_and_produce_fresh_fields() {
    if !z3() {
        return;
    }
    let src = r#"
struct Token { start: i32, }
@requires(x >= 0)
fn next(x: i32) -> Token { return Token { start: x }; }
fn reset(n: mref(Token)) -> Token {
    n.start = 0;
    return Token { start: 1 };
}
@requires(x >= 0)
@ensures(result == 0)
fn good(x: i32) -> i32 { let s = next(x).start; return s - s; }
fn bad() -> i32 { return next(-1).start; }
@requires(n.start == 1)
@ensures(result == 1)
fn changed(n: mref(Token)) -> i32 { discard(reset(n).start); return n.start; }
@ensures(result == 0)
fn distinct() -> i32 { return next(0).start - next(1).start; }
fn main() -> i32 { return good(0); }
"#;
    for name in ["good", "bad", "changed", "distinct"] {
        modelled(src, name).unwrap_or_else(|why| panic!("{name}: {why}"));
    }
    let r = report(src);
    expect(&r, "good", ObligationKind::Ensures, "proven", src);
    for name in ["changed", "distinct"] {
        assert_ne!(word(of(&r, name, ObligationKind::Ensures)[0]), "proven");
    }
    for (caller, valid) in [("good", true), ("bad", false)] {
        let calls: Vec<_> = r
            .obligations
            .iter()
            .filter(|o| {
                o.kind == ObligationKind::CallSite && o.function.starts_with(&format!("{caller}::"))
            })
            .collect();
        assert_eq!(calls.len(), 1);
        assert_eq!(word(calls[0]) == "proven", valid);
    }
}

const GUARD: &str = "struct Guard {
    authed: bool,
    failures: u32,
    tokens: u32,
}

@requires(t <= 10)
@ensures(result <= 10)
fn refill(t: u32, ms: u32) -> u32 {
    if ms >= 200 {
        return 10;
    }
    return t;
}

@requires(deref(g).tokens <= 10)
@ensures(deref(g).tokens <= 10)
fn guard_tick(g: mref(Guard), ms: u32) {
    let t = deref(g).tokens;
    deref(g).tokens = refill(t, ms);
}

@requires(deref(g).tokens <= 10)
@ensures(deref(g).tokens < 10)
fn guard_take(g: mref(Guard)) -> bool {
    if deref(g).tokens == 0 {
        return false;
    }
    deref(g).tokens = deref(g).tokens - 1;
    return true;
}

@requires(deref(g).failures < 3)
@ensures((deref(g).failures <= 3) && !deref(g).authed)
fn fail(g: mref(Guard)) {
    deref(g).failures = deref(g).failures + 1;
    deref(g).authed = false;
}

@ensures(result <= 10)
fn tokens(g: ref(Guard)) -> u32 {
    let t = g.tokens;
    if t > 10 {
        return 10;
    }
    return t;
}

@requires(deref(g).tokens <= 10)
@ensures(deref(g).tokens <= 10)
fn tick_twice(g: mref(Guard)) {
    guard_tick(g, 100);
    guard_tick(addrm(deref(g)), 300);
}

@ensures(deref(n) == 7)
fn set7(n: mref(i32)) {
    deref(n) = 7;
}

@ensures(result == 7)
fn use_set7() -> i32 {
    let x: i32 = 0;
    set7(addrm(x));
    return x;
}

fn main() -> i32 {
    let g = Guard { authed: false, failures: 0, tokens: 10 };
    guard_tick(addrm(g), 5);
    discard(guard_take(addrm(g)));
    return use_set7() - 7;
}
";

#[test]
fn stateful_functions_carry_proven_contracts() {
    if !z3() {
        return;
    }
    let r = report(GUARD);
    for f in [
        "guard_tick",
        "guard_take",
        "fail",
        "tokens",
        "tick_twice",
        "use_set7",
        "set7",
    ] {
        expect(&r, f, ObligationKind::Ensures, "proven", GUARD);
    }
    // The callee's `@requires` over a place, at each call: bound to the
    // caller's place (and after the first call, to what its `@ensures`
    // promised).
    for o in r
        .obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::CallSite && o.function.starts_with("tick_twice::"))
    {
        assert_eq!(word(o), "proven", "{}: {:?}", o.function, o.status);
    }
    for f in ["guard_tick", "guard_take", "fail", "tick_twice"] {
        modelled(GUARD, f).unwrap();
    }
}

#[test]
fn a_wrong_stateful_contract_is_disproved_with_the_fields() {
    if !z3() {
        return;
    }
    let src = "struct Guard {
    tokens: u32,
}

@ensures(result)
fn take(g: mref(Guard)) -> bool {
    if deref(g).tokens == 0 {
        return false;
    }
    deref(g).tokens = deref(g).tokens - 1;
    return true;
}

fn main() -> i32 {
    return 0;
}
";
    let r = report(src);
    let o = of(&r, "take", ObligationKind::Ensures)[0];
    let Status::Disproved { model, .. } = &o.status else {
        panic!("{:?}", o.status);
    };
    assert!(
        format!("{model:?}").contains("deref(g).tokens"),
        "{model:?}"
    );
}

/// Shapes where a place can change behind the parameter's back: nothing
/// about it past the `@requires` is proven.
#[test]
fn places_that_may_change_elsewhere_are_not_assumed() {
    if !z3() {
        return;
    }
    let cases = [
        // `h` may be `g`.
        "fn f(g: mref(P), h: mref(P)) {
    deref(h).x = 5;
}",
        // `q` may point into `g` (at its field `x`).
        "fn f(g: mref(P), q: mref(u32)) {
    deref(q) = 5;
}",
        // A reference to the field, kept in a local and written through.
        "fn f(g: mref(P)) {
    let r = addrm(deref(g).x);
    deref(r) = 5;
}",
        // The whole struct stored over.
        "fn f(g: mref(P)) {
    deref(g) = P { x: 5, y: 0 };
}",
        // Lent to a callee that writes it.
        "fn f(g: mref(P)) {
    poke(addrm(deref(g).x));
}",
        // `unsafe` code.
        "fn f(g: mref(P)) {
    unsafe {
        discard(g);
    }
}",
        // A reference returned by a call that was given it.
        "fn f(g: mref(P)) {
    let r = same(g);
    deref(r).x = 5;
}",
        // Written in a `match` arm (RFC 0011).
        "fn f(g: mref(P), v: u32) {
    let k: K = K_A(v);
    match k {
        K_A(n) => { deref(g).x = n; }
        K_B => {}
    }
}",
        // Lent to a callee in a `match` arm.
        "fn f(g: mref(P), v: u32) {
    let k: K = K_A(v);
    match k {
        K_A(n) => { poke(addrm(deref(g).x)); }
        K_B => {}
    }
}",
        // Written through an arm's binder: a pointer into a field, carried
        // in a payload.
        "fn f(g: mref(P)) {
    let m: M = M_F(addrm(deref(g).x));
    match m {
        M_F(q) => { deref(q) = 5; }
        _ => {}
    }
}",
        // The parameter itself, carried in a payload and bound again.
        "fn f(g: mref(P)) {
    match M_R(g) {
        M_R(r) => { deref(r).x = 5; }
        _ => {}
    }
}",
        // An enum parameter whose payload may point into `g`.
        "fn f(g: mref(P), m: M) {
    match m {
        M_F(q) => { deref(q) = 5; }
        _ => {}
    }
}",
    ];
    for case in cases {
        let src = format!(
            "struct P {{
    x: u32,
    y: u32,
}}

fn poke(n: mref(u32)) {{
    deref(n) = 5;
}}

fn same(p: mref(P)) -> mref(P) {{
    return p;
}}

enum K {{ A(u32), B, }}

enum M {{ R(mref(P)), F(mref(u32)), N, }}

@requires(deref(g).x == 1)
@ensures(deref(g).x == 1)
{case}

fn main() -> i32 {{
    return 0;
}}
"
        );
        let r = report(&src);
        let o = of(&r, "f", ObligationKind::Ensures)[0];
        assert!(word(o) != "proven", "proven:\n{src}");
    }
}

/// The places stay tracked through a `match` (RFC 0011): an arm that
/// writes another field keeps `x`, so the cases above are not proven
/// for want of tracking.
#[test]
fn places_are_tracked_through_match_arms() {
    if !z3() {
        return;
    }
    let src = "struct P {
    x: u32,
    y: u32,
}

enum K { A(u32), B, }

@requires(deref(g).x == 1)
@ensures(deref(g).x == 1)
fn kept(g: mref(P), v: u32) {
    let k: K = K_A(v);
    match k {
        K_A(n) => { deref(g).y = n; }
        K_B => {}
    }
}

fn main() -> i32 {
    return 0;
}
";
    let r = report(src);
    expect(&r, "kept", ObligationKind::Ensures, "proven", src);
}

#[test]
fn a_lent_local_holds_what_the_callee_left() {
    if !z3() {
        return;
    }
    let src = "fn inc(p: mref(i32)) {
    deref(p) = deref(p) + 1;
}

fn peek(p: ref(i32)) -> i32 {
    return deref(p);
}

@ensures(result == 5)
fn lent(n: i32) -> i32 {
    let x: i32 = 5;
    inc(addrm(x));
    return x;
}

@ensures(result == 5)
fn shown(n: i32) -> i32 {
    let x: i32 = 5;
    let y = peek(addr(x));
    discard(y);
    return x;
}

fn main() -> i32 {
    return 0;
}
";
    let r = report(src);
    assert_ne!(
        word(of(&r, "lent", ObligationKind::Ensures)[0]),
        "proven",
        "{src}"
    );
    expect(&r, "shown", ObligationKind::Ensures, "proven", src);
    modelled(src, "lent").unwrap();
}

/// A local or a binder lent mutably inside a `match` arm (RFC 0011) holds
/// what the callee left, on that arm.
#[test]
fn a_local_lent_in_a_match_arm_is_forgotten() {
    if !z3() {
        return;
    }
    let src = "enum K { A(i32), B, }

fn inc(p: mref(i32)) {
    deref(p) = 7;
}

@ensures(result == 5)
fn lent_in_arm(k: K) -> i32 {
    let x: i32 = 5;
    match k {
        K_A(n) => { inc(addrm(x)); }
        K_B => {}
    }
    return x;
}

@ensures(result == 5)
fn read_in_arm(k: K) -> i32 {
    let x: i32 = 5;
    match k {
        K_A(n) => { discard(n); }
        K_B => {}
    }
    return x;
}

@ensures(result != 7)
fn binder_lent(k: K) -> i32 {
    match k {
        K_A(n) => {
            if n == 7 {
                return 0;
            }
            inc(addrm(n));
            return n;
        }
        K_B => { return 0; }
    }
}

fn main() -> i32 {
    return 0;
}
";
    let r = report(src);
    assert_ne!(
        word(of(&r, "lent_in_arm", ObligationKind::Ensures)[0]),
        "proven",
        "{src}"
    );
    expect(&r, "read_in_arm", ObligationKind::Ensures, "proven", src);
    assert_ne!(
        word(of(&r, "binder_lent", ObligationKind::Ensures)[0]),
        "proven",
        "{src}"
    );
}

#[test]
fn bodies_the_benchmark_restructured_are_modelled() {
    // #271's four shapes, after #273 and this change.
    let src = "struct Counter {
    items: Vec[u8],
    n: u32,
}

fn consume(s: Str) -> u32 {
    let t = s;
    str::dispose(addrm(t));
    return 1;
}

@ensures(result <= 64)
fn count(c: ref(Counter)) -> u32 {
    let k = vec::len(addr(deref(c).items));
    if k > 64 {
        return 64;
    }
    return cast(u32, k);
}

@ensures(result <= 101)
fn fresh(n: u32) -> u32 {
    let one = consume(str::make());
    discard(one);
    if n > 100 {
        return 101;
    }
    return n + 1;
}

@ensures(result <= 64)
fn bump(c: mref(Counter)) -> u32 {
    if deref(c).n >= 64 {
        return 64;
    }
    deref(c).n = deref(c).n + 1;
    return deref(c).n;
}

fn main() -> i32 {
    return 0;
}
";
    for f in ["count", "bump", "fresh"] {
        modelled(src, f).unwrap_or_else(|why| panic!("{f}: {why}"));
    }
    if z3() {
        let r = report(src);
        expect(&r, "count", ObligationKind::Ensures, "proven", src);
        expect(&r, "bump", ObligationKind::Ensures, "proven", src);
        expect(&r, "fresh", ObligationKind::Ensures, "proven", src);
    }
}
