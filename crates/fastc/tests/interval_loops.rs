//! The interval tier on loops (#94): widening proves the bounds of a
//! counted loop without an `@invariant` and without calling Z3.
//!
//! A test binary of its own, because it counts Z3 runs, which is a
//! process-wide counter.

use fastc::P10Config;
use fastc::discharge::{
    DischargeConfig, DischargeReport, ObligationKind, Status, Tier, cache_stats,
};

fn report(src: &str) -> DischargeReport {
    let cfg = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (_c, _h, report) =
        fastc::compile_with_p10_and_discharge(src, "loops.fc", false, P10Config::standard(), &cfg)
            .expect("compile");
    report
}

fn asserts(r: &DischargeReport) -> Vec<(String, Status)> {
    r.obligations
        .iter()
        .filter(|o| o.kind == ObligationKind::Assert)
        .map(|o| (fastc::fmt::expr_to_source(&o.expr), o.status.clone()))
        .collect()
}

const COUNTED: &str = r#"
@requires(n <= 100)
fn walk(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    while (i < n) {
        @assert((i >= 0) && (i < 100));
        total = (total + i);
        i = (i + 1);
    }
    @assert(i <= 100);
    return total;
}

@requires(n <= 64)
fn walk_size(n: usize) -> usize {
    let i: usize = cast(usize, 0);
    while (i < n) {
        @assert(i < 64);
        i = (i + cast(usize, 1));
    }
    return i;
}

fn octets(limit: u8) -> u16 {
    let k: u8 = cast(u8, 0);
    let sum: u16 = cast(u16, 0);
    for (let j: u8 = cast(u8, 0); j < limit; j = (j + cast(u8, 1))) {
        @assert(j < cast(u8, 255));
        k = j;
    }
    return sum;
}

@requires(n <= 8)
fn sum8(a: arr(i32, 8), n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    while (i < n) {
        total = (total + at(a, cast(usize, i)));
        i = (i + 1);
    }
    return total;
}

@requires(n <= 8)
fn sum8_size(a: arr(i32, 8), n: usize) -> i32 {
    let total: i32 = 0;
    let i: usize = cast(usize, 0);
    while (i < n) {
        total = (total + at(a, i));
        i = (i + cast(usize, 1));
    }
    return total;
}

fn main() -> i32 {
    return 0;
}
"#;

fn interval(st: &Status) -> bool {
    matches!(
        st,
        Status::Proven {
            tier: Tier::Interval
        }
    )
}

#[test]
fn counted_loops_are_proven_by_intervals_without_z3() {
    let before = cache_stats().z3_runs;
    let r = report(COUNTED);
    let runs = cache_stats().z3_runs - before;
    let found = asserts(&r);
    assert_eq!(found.len(), 4, "{:?}", found);
    for (goal, st) in &found {
        assert!(interval(st), "`{}`: {:?}", goal, st);
    }
    // The acceptance case of #94: in a counted loop over an array, the
    // bounds checks of the reads and the overflow checks of the counter
    // are proven by intervals, with no invariant.
    for f in ["sum8", "sum8_size"] {
        let checks: Vec<_> = r.checks.iter().filter(|c| c.function == f).collect();
        let bounds: Vec<_> = checks
            .iter()
            .filter(|c| c.kind.as_str() == "bounds")
            .collect();
        assert_eq!(bounds.len(), 1, "{}: {:?}", f, checks);
        assert!(interval(&bounds[0].status), "{}: {:?}", f, bounds[0].status);
    }
    let counter = r
        .checks
        .iter()
        .find(|c| c.function == "sum8" && fastc::fmt::expr_to_source(&c.expr).contains("i + 1"));
    if let Some(c) = counter {
        assert!(interval(&c.status), "{:?}", c);
    }
    // Z3 runs only for what intervals leave open (each `@requires`, is it
    // true for every input?, and `total`'s overflow), never for the rest.
    let open = r
        .obligations
        .iter()
        .chain(&r.checks)
        .filter(|o| {
            !matches!(
                o.status,
                Status::Proven {
                    tier: Tier::Interval | Tier::Syntactic
                }
            )
        })
        .count();
    assert!(
        runs <= open,
        "{} Z3 runs for {} open obligations",
        runs,
        open
    );

    // Near misses are not proven by intervals.
    let near = r#"
@requires(n <= 100)
fn walk(n: i32) -> i32 {
    let i: i32 = 0;
    while (i < n) {
        @assert(i < 99);
        i = (i + 1);
    }
    return i;
}

@requires(n <= 100)
fn past(n: i32) -> i32 {
    let i: i32 = 0;
    while (i < n) {
        i = (i + 1);
    }
    @assert(i < 100);
    return i;
}

// `i - 1` wraps here (RFC 0033), so `j < n` is a near miss.
@overflow(wrap)
fn down(n: usize) -> usize {
    let i: usize = n;
    while (i > cast(usize, 1)) {
        i = (i - cast(usize, 2));
    }
    @assert(i == cast(usize, 0));
    let j: usize = (i - cast(usize, 1));
    @assert(j < n);
    return i;
}

fn main() -> i32 {
    return 0;
}
"#;
    for (goal, st) in asserts(&report(near)) {
        assert!(!interval(&st), "`{}` must not be proven by intervals", goal);
    }
}
