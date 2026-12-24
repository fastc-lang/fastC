//! What the paid benchmark runs found (#242): V3 accepted a body that
//! meets its `@ensures` by trapping (#245, RFC 0014), a `usize` to `i64`
//! cast unmodelled a whole body (#247), and a constant-argument call site
//! stayed `runtime` when the caller took an address, with the wrong
//! reason (#248). Also the verifier models added so that honest V3
//! programs still pass: addresses of values VIR does not model, and the
//! length of a `ref(Vec[T])` parameter.

use fastc::discharge::{DischargeConfig, DischargeReport, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};
use fastc::{P10Config, compile_verified, compile_with_p10_and_discharge};

fn z3() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

fn cfg() -> DischargeConfig {
    DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    }
}

fn report(src: &str) -> DischargeReport {
    compile_with_p10_and_discharge(src, "t.fc", false, P10Config::standard(), &cfg())
        .unwrap_or_else(|e| panic!("{e:?}\n{src}"))
        .2
}

fn proven(s: &Status) -> bool {
    matches!(s, Status::Proven { .. })
}

/// The call-site obligation(s) of `caller` calling `callee`.
fn call_sites<'a>(
    r: &'a DischargeReport,
    caller: &str,
    callee: &str,
) -> Vec<&'a fastc::discharge::ContractObligation> {
    r.obligations
        .iter()
        .filter(|o| {
            o.kind == ObligationKind::CallSite
                && o.function.starts_with(&format!("{caller}::call"))
                && o.function.ends_with(&format!("->{callee}"))
        })
        .collect()
}

const TRAPPING_BODY: &str = r#"
@verify(V3)
@ensures(result < len)
fn prev_slot(i: u32, len: u32) -> u32 {
    let j: u32 = (i % len);
    if (j == cast(u32, 0)) {
        return (len - cast(u32, 1));
    }
    return (j - cast(u32, 1));
}

fn main() -> i32 {
    return 0;
}
"#;

/// #245: the agent-harness h3 body. Its `@ensures` is proven (a run with
/// `len == 0` traps before it returns), and V3 used to pass with the
/// division check kept. Since 1.6 the kept check fails V3, naming the
/// division and the input that makes it fire; `allow_runtime_checks`
/// accepts it, and the verdict lists it.
#[test]
fn v3_fails_on_a_kept_safety_check() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    // The `@ensures` is proven with Z3 5.x (older versions may answer
    // `unknown`); either way it is never disproved: the trap hides it.
    let r = report(TRAPPING_BODY);
    let ens = r
        .obligations
        .iter()
        .find(|o| o.kind == ObligationKind::Ensures)
        .expect("ensures");
    assert!(
        !matches!(ens.status, Status::Disproved { .. }),
        "{:?}",
        ens.status
    );

    let strict = VerifyPolicy::at(VerifyLevel::V2);
    let err = compile_verified(
        TRAPPING_BODY,
        "t.fc",
        false,
        P10Config::standard(),
        &cfg(),
        &strict,
    )
    .expect_err("a kept division check fails V3");
    let msg = format!("{err:?}");
    assert!(msg.contains("div_by_zero `i % len`"), "{msg}");
    assert!(msg.contains("len=0"), "{msg}");
    assert!(msg.contains("allow_runtime_checks"), "{msg}");

    // `allow_unknown` too, for a Z3 that leaves the `@ensures` unknown.
    let allow = VerifyPolicy {
        allow_runtime_checks: true,
        allow_unknown: true,
        ..strict
    };
    let (c, _, r) = compile_verified(
        TRAPPING_BODY,
        "t.fc",
        false,
        P10Config::standard(),
        &cfg(),
        &allow,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(c.contains("fc_trap"), "the division check stays in the C");
    let v = fastc::verify::verdict_json(&r, VerifyLevel::V3, "test", &allow);
    assert_eq!(v["passes"], true, "{v}");
    assert_eq!(
        v["runtime_checks_allowed"][0]["clause"], "div_by_zero",
        "{v}"
    );
}

/// #245: hiding the checks in a body the verifier does not model (the
/// address of an integer) does not get them past V3: the generated C
/// still traps, and that is reported.
#[test]
fn v3_fails_on_a_trap_left_in_an_unmodelled_body() {
    let src = r#"
fn peek(p: ref(i32)) -> i32 {
    return deref(p);
}

@verify(V3)
fn bump(x: i32) -> i32 {
    let y: i32 = x;
    // An address kept in a local (one passed straight to a call is
    // modelled since #271) leaves the body unmodelled.
    let p: ref(i32) = addr(y);
    let r: i32 = peek(p);
    return r + 1;
}

fn main() -> i32 {
    return 0;
}
"#;
    let err = compile_verified(
        src,
        "t.fc",
        false,
        P10Config::standard(),
        &cfg(),
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .expect_err("the overflow trap in `bump` fails V3");
    let msg = format!("{err:?}");
    assert!(msg.contains("fn `bump` keeps 1 runtime check(s)"), "{msg}");
    assert!(msg.contains("does not model this body"), "{msg}");
}

/// #247: `cast(i64, n)` with `n: usize` no longer unmodels the body. In
/// range it is the value; out of range (64-bit `usize` above `i64::MAX`)
/// it is unknown, so nothing false is proven.
#[test]
fn usize_to_i64_cast_is_modelled() {
    let src = r#"
@requires(n < cast(usize, 1000))
@ensures((result >= 0) && (result < 1000))
fn small(n: usize) -> i64 {
    let x: i64 = cast(i64, n);
    return x;
}

@ensures(result >= 0)
fn any(n: usize) -> i64 {
    return cast(i64, n);
}

fn main() -> i32 {
    return cast(i32, small(cast(usize, 3)));
}
"#;
    let r = report(src);
    let ens = |f: &str| {
        r.obligations
            .iter()
            .find(|o| o.function == f && o.kind == ObligationKind::Ensures)
            .unwrap_or_else(|| panic!("no ensures for {f}"))
    };
    assert!(proven(&ens("small").status), "{:?}", ens("small").status);
    assert!(!proven(&ens("any").status), "{:?}", ens("any").status);
    if let Status::Runtime { reason } = &ens("small").status {
        panic!("still unmodelled: {reason}");
    }
}

/// #248: a call with constant arguments is proven in a caller the
/// verifier does not model (it takes the address of an integer), and a
/// call whose argument reads a parameter says why it can't be: the
/// address, not a reassigned parameter.
#[test]
fn constant_call_site_in_an_unmodelled_caller() {
    let src = r#"
@requires(n > 0)
fn take(n: i32) -> i32 {
    return n;
}

fn peek(p: ref(i32)) -> i32 {
    return deref(p);
}

fn caller(x: i32) -> i32 {
    let y: i32 = 3;
    let p: ref(i32) = addr(y);
    let r: i32 = peek(p);
    let a: i32 = take(5);
    let b: i32 = take(x);
    return r;
}

fn main() -> i32 {
    return caller(1);
}
"#;
    let r = report(src);
    let sites = call_sites(&r, "caller", "take");
    assert_eq!(sites.len(), 2, "{sites:?}");
    let constant = sites
        .iter()
        .find(|o| fastc::fmt::expr_to_source(&o.expr).starts_with('5'))
        .expect("take(5)");
    assert!(proven(&constant.status), "{:?}", constant.status);
    let param = sites
        .iter()
        .find(|o| fastc::fmt::expr_to_source(&o.expr).starts_with('x'))
        .expect("take(x)");
    let reason = match &param.status {
        Status::Runtime { reason } => reason.clone(),
        other => panic!("take(x) should not be proven: {other:?}"),
    };
    assert!(
        reason.contains("address") && !reason.contains("reassigns"),
        "{reason}"
    );
}

/// Since 1.6 the address of a value VIR does not model (a `Vec`) leaves
/// the body modelled, so its other obligations are still proven.
#[test]
fn address_of_a_vec_keeps_the_body_modelled() {
    let src = r#"
@requires(n >= 0)
@requires(n < 100)
@ensures(result == (n + 1))
fn f(n: i32) -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), n);
    vec::release(addrm(v));
    return n + 1;
}

fn main() -> i32 {
    return f(1);
}
"#;
    let r = report(src);
    let ens = r
        .obligations
        .iter()
        .find(|o| o.function == "f" && o.kind == ObligationKind::Ensures)
        .expect("ensures");
    assert!(proven(&ens.status), "{:?}", ens.status);
    assert!(
        !r.unmodelled.contains_key("f"),
        "{:?}",
        r.unmodelled.get("f")
    );
}

/// The length of a `ref(Vec[T])` parameter is modelled (#245): a
/// `vec::get` guarded by the caller's own bound, or by a loop over
/// `vec::len(v)`, is proven. Since 1.6 an `mref` parameter can't alias
/// the vector (#286, RFC 0016), so the length stays known beside one; a
/// raw pointer parameter is outside that rule, and beside one it doesn't.
#[test]
fn vec_parameter_length_is_modelled() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let src = r#"
@requires(i < v.len)
fn nth(v: ref(Vec[u8]), i: usize) -> u8 {
    return vec::get(v, i);
}

fn sum(v: ref(Vec[u8])) -> u64 {
    let n: usize = vec::len(v);
    let i: usize = cast(usize, 0);
    let s: u64 = cast(u64, 0);
    @invariant(i <= n)
    while (i < n) {
        s = (s + cast(u64, vec::get(v, i)));
        i = (i + cast(usize, 1));
    }
    return s;
}

fn first(v: ref(Vec[u8]), w: mref(Vec[u8])) -> u8 {
    if (vec::len(v) == cast(usize, 0)) {
        return cast(u8, 0);
    }
    vec::clear(w);
    return vec::get(v, cast(usize, 0));
}

struct Holder {
    target: rawm(Vec[u8]),
}

fn poke(h: ref(Holder)) -> void {
    unsafe {
        vec::clear(addrm(deref(h.target)));
    }
}

fn first_raw(v: ref(Vec[u8]), h: ref(Holder)) -> u8 {
    if (vec::len(v) == cast(usize, 0)) {
        return cast(u8, 0);
    }
    poke(h);
    return vec::get(v, cast(usize, 0));
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    for caller in ["nth", "sum"] {
        let sites = call_sites(&r, caller, "vec__get_u8");
        assert_eq!(sites.len(), 1, "{caller}");
        assert!(proven(&sites[0].status), "{caller}: {:?}", sites[0].status);
    }
    // `first(addr(x), addrm(x))` is a compile error since 1.6.
    let sites = call_sites(&r, "first", "vec__get_u8");
    assert!(proven(&sites[0].status), "{:?}", sites[0].status);
    let sites = call_sites(&r, "first_raw", "vec__get_u8");
    assert!(!proven(&sites[0].status), "{:?}", sites[0].status);

    // Where another parameter could reach it (since 1.6 only something
    // outside the no-alias rule, such as a raw pointer, #286), the length
    // is state: a guard right before the read proves it, a call that
    // receives that parameter in between forgets it.
    let src = r#"
fn rle_step(src: ref(Vec[u8]), dst: mref(Vec[u8]), i: usize) -> u8 {
    vec::push(dst, cast(u8, 1));
    if (i >= vec::len(src)) {
        return cast(u8, 0);
    }
    let b: u8 = vec::get(src, i);
    vec::push(dst, b);
    return b;
}

fn main() -> i32 {
    return 0;
}
"#;
    let r = report(src);
    let sites = call_sites(&r, "rle_step", "vec__get_u8");
    assert!(proven(&sites[0].status), "{:?}", sites[0].status);
}

/// RFC 0014 with the assumptions ledger (#183) and bundles (#184): a
/// project with `allow_runtime_checks = true` lists the setting and each
/// check it lets through, in `fastc assumptions` (whose `--baseline`
/// then fails), in `build/assumptions.json` and in the verdict; a bundle
/// records the V3 rule, and recheck reports it.
#[test]
fn allowed_runtime_checks_are_assumptions_and_bundles_record_the_rule() {
    if !z3() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let manifest = |allow: bool| {
        format!(
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[verification]\ndefault = \"V3\"\n{}",
            if allow {
                "allow_runtime_checks = true\n"
            } else {
                ""
            }
        )
    };
    std::fs::write(root.join("fastc.toml"), manifest(false)).unwrap();
    std::fs::write(
        root.join("src/main.fc"),
        "fn half(n: i32, d: i32) -> i32 {\n    return n / d;\n}\n\nfn main() -> i32 {\n    return 0;\n}\n",
    )
    .unwrap();
    let fastc = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(args)
            .current_dir(root)
            .env("XDG_CACHE_HOME", root.join("cache"))
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    // Strict: the division blocks V3, and nothing is assumed about it.
    let (code, out) = fastc(&["build"]);
    assert_ne!(code, 0, "{out}");
    let (_, out) = fastc(&["assumptions", "-o", "baseline.json"]);
    assert!(!out.contains("allowed_runtime_check"), "{out}");
    let baseline = std::fs::read_to_string(root.join("baseline.json")).unwrap();
    assert!(!baseline.contains("allowed_runtime_check"), "{baseline}");

    std::fs::write(root.join("fastc.toml"), manifest(true)).unwrap();
    let (code, out) = fastc(&["build"]);
    assert_eq!(code, 0, "{out}");
    let built = std::fs::read_to_string(root.join("build/assumptions.json")).unwrap();
    assert!(built.contains("\"allow_runtime_checks\": true"), "{built}");
    assert!(
        built.contains("\"kind\": \"allowed_runtime_check\""),
        "{built}"
    );
    let (code, out) = fastc(&["assumptions", "--baseline", "baseline.json"]);
    assert_ne!(code, 0, "the baseline has no allowed runtime check: {out}");
    assert!(out.contains("allowed_runtime_check"), "{out}");
    let (_, out) = fastc(&["prove", "--output-format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).unwrap();
    let kinds: Vec<&str> = v["verdict"]["assumptions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["kind"].as_str())
        .collect();
    assert!(
        kinds.contains(&"allow_runtime_checks") && kinds.contains(&"allowed_runtime_check"),
        "{kinds:?}"
    );

    let (code, out) = fastc(&["prove", "--bundle", "bundle"]);
    assert_eq!(code, 0, "{out}");
    let m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("bundle/manifest.json")).unwrap()).unwrap();
    assert_eq!(
        m["verification"]["v3_rule"], "runtime_checks_allowed",
        "{m}"
    );
    assert_eq!(m["verification"]["level"], "V3", "{m}");
    let (code, out) = fastc(&["recheck", "bundle"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("V3 rule `runtime_checks_allowed`"), "{out}");
}
