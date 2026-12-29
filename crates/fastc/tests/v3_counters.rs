//! Counters summed across calls (benchmarks/agent-tasks-hard, round 4):
//! the natural bound `count <= cast(i64, consumed)` needs a narrowing cast
//! in a contract clause, which was refused ("implementation-defined").
//! Since 1.6 such a cast is the value, defined only when it fits: a goal
//! must show it fits, and a caller may assume a callee's clause with one.

use fastc::discharge::{DischargeConfig, DischargeReport, Status};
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

fn unproven(r: &DischargeReport, func: &str) -> Vec<String> {
    r.obligations
        .iter()
        .chain(r.checks.iter())
        .filter(|o| o.function == func || o.function.starts_with(&format!("{func}::")))
        .filter(|o| !matches!(o.status, Status::Proven { .. }))
        .filter(|o| o.kind != fastc::discharge::ObligationKind::Requires)
        .map(|o| format!("{} {:?} {:?}", o.function, o.kind, o.status))
        .collect()
}

#[test]
fn vector_effects_require_prelude_identity() {
    // The interval tier can discharge false claims even without Z3.
    let src = r#"
fn vec__push_noop(v: mref(Vec[i32]), x: i32) { discard(v); discard(x); }
fn vec__len_u16(v: ref(Vec[u16])) -> usize { discard(v); return 4; }
@ensures(result == deref(v).len)
fn read_length(v: ref(Vec[u16])) -> usize {
    return vec__len_u16(v);
}
fn vec__new_full(x: i32) -> Vec[i32] {
    let v: Vec[i32] = vec::new(x);
    vec::push(addrm(v), x);
    return v;
}
@ensures(result == 1)
fn count() -> usize {
    let v: Vec[i32] = vec::new(0);
    vec__push_noop(addrm(v), 1);
    let n = vec::len(addr(v));
    vec::release(addrm(v));
    return n;
}
@ensures(result == 0)
fn initial() -> usize {
    let v: Vec[i32] = vec__new_full(0);
    let n = vec::len(addr(v));
    vec::release(addrm(v));
    return n;
}
fn main() -> i32 { return 0; }
"#;
    let r = report(src);
    let mut false_proofs = Vec::new();
    for name in ["count", "initial", "read_length"] {
        let goal = r
            .obligations
            .iter()
            .find(|o| o.function == name && o.kind == fastc::discharge::ObligationKind::Ensures)
            .unwrap();
        if matches!(goal.status, Status::Proven { .. }) {
            false_proofs.push(name);
        }
    }
    assert!(false_proofs.is_empty(), "{false_proofs:?}");
}

#[test]
fn a_count_bounded_by_what_was_consumed_is_proven() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@requires(n <= 65535)
@ensures(result >= 0)
@ensures(result <= cast(i64, n))
fn part(n: usize) -> i64 {
    return cast(i64, n / 2);
}

@requires(n <= 100000)
@ensures(result >= 0)
fn sum(n: usize) -> i64 {
    let count: i64 = 0;
    @invariant(i <= n)
    @invariant((count >= 0) && (count <= cast(i64, i)))
    for (let i: usize = 0; i < n; i += 1) {
        let c = part(1);
        count += c;
    }
    return count;
}

@ensures(result >= 0)
fn bytes_seen(v: ref(Vec[u8])) -> i64 {
    let n = vec::len(v);
    let k: i64 = 0;
    @invariant(i <= n)
    @invariant((k >= 0) && (k <= cast(i64, i)))
    for (let i: usize = 0; i < n; i += 1) {
        if vec::get(v, i) != 0 {
            k += 1;
        }
    }
    return k;
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    for f in ["part", "sum", "bytes_seen"] {
        let u = unproven(&r, f);
        assert!(u.is_empty(), "{f}: {u:?}");
    }
}

#[test]
fn a_cast_that_may_not_fit_is_not_proven() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result <= cast(i64, n))
fn wide(n: u64) -> i64 {
    return 0;
}

@ensures(cast(i8, result) == 0)
fn wraps(x: u16) -> u16 {
    return 256;
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    // `n` may be above `i64::MAX`, where the cast is not defined.
    assert!(!unproven(&r, "wide").is_empty());
    // 256 doesn't fit an `i8`: its wrapped value 0 proves nothing.
    assert!(!unproven(&r, "wraps").is_empty());
}

/// An `mref(Vec[T])` parameter nothing else can reach has its length
/// tracked through the calls that get it, so `vec::set` after a push and
/// a count returned from `vec::len(out)` are proven; next to another
/// reference that may be the same vector, it is not.
#[test]
fn an_mref_vec_parameter_length_is_tracked() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@ensures(result >= 0)
fn fill(out: mref(Vec[u8]), n: usize) -> i64 {
    vec::clear(out);
    @invariant((i <= n) && (out.len == i))
    for (let i: usize = 0; i < n; i += 1) {
        vec::push(out, 1);
    }
    vec::push(out, 2);
    vec::set(out, 0, 9);
    return cast(i64, out.len);
}

fn aliased2(a: mref(Vec[u8]), b: ref(Vec[u8])) -> u8 {
    vec::push(a, 1);
    discard(b);
    vec::set(a, 0, 7);
    return 0;
}

struct Bag {
    items: Vec[u8],
    n: i32,
}

@requires((x >= 0) && (x <= 1000))
@ensures(result <= 2000)
fn add_item(s: mref(Bag), x: i32) -> i32 {
    vec::push(addrm(deref(s).items), cast(u8, x % 256));
    return x + x;
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    let u = unproven(&r, "fill");
    assert!(u.is_empty(), "{u:?}");
    let u = unproven(&r, "add_item");
    assert!(u.is_empty(), "{u:?}");
    assert!(
        !unproven(&r, "aliased2").is_empty(),
        "a vector next to a possible alias is not tracked"
    );
}
