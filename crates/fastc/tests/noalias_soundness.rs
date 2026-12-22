//! Generated soundness tests for the no-alias rule (#286, RFC 0016): a
//! program the rule accepts never passes a call two parameters that
//! overlap where one can write.
//!
//! A seeded generator writes programs whose `main` makes integers, a
//! struct `P`, `Vec`s and references to them (also kept in locals, in a
//! struct `H` that holds a reference, and laundered through calls that
//! return their argument), and passes them, often aliased on purpose, to
//! *probes*: functions that take a `ref` and an `mref` (or two `mref`s)
//! and find out at runtime whether they overlap, by changing the memory
//! behind the `mref` and watching the other parameter (flipping a bit of
//! every integer, or pushing to a vector and reading the other's length),
//! then undoing the change. Generated forwarders take a `ref(P)` and an
//! `mref(P)` and call probes with references derived from both (disjoint
//! fields, the same field, one parameter twice), so a parameter's
//! guarantee is relied on one call further down.
//!
//! Every program either is rejected with the rule's diagnostic (anything
//! else is a generator bug and fails the test) or is accepted, built with
//! AddressSanitizer and UndefinedBehaviorSanitizer, and run: it must exit
//! 0 (no probe saw an alias) with no sanitizer report. A rejected program
//! whose rejection is in `main` only is also built with `main`'s body in
//! an `unsafe` block (which the rule exempts) and run, to count how many
//! rejections the run confirms as real aliases.
//!
//! Environment: `FASTC_NOALIAS_PROGRAMS` (default 40) and
//! `FASTC_NOALIAS_SEED`. The runs are skipped when no C compiler with
//! AddressSanitizer is installed (the compile-time half still runs).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

const PRELUDE: &str = r#"struct P {
    a: i32,
    b: i32,
}

struct H {
    r: ref(i32),
}

fn pass_i(r: ref(i32)) -> ref(i32) {
    return r;
}

fn pass_m(m: mref(i32)) -> mref(i32) {
    return m;
}

// 1 when writing through `b` changes what `a` sees, else 0. Every probe
// undoes its change.
fn probe_ii(a: ref(i32), b: mref(i32)) -> i32 {
    let before: i32 = deref(a);
    deref(b) = deref(b) ^ 1;
    let after: i32 = deref(a);
    deref(b) = deref(b) ^ 1;
    if (before != after) {
        return 1;
    }
    return 0;
}

fn probe_mm(a: mref(i32), b: mref(i32)) -> i32 {
    let before: i32 = deref(a);
    deref(b) = deref(b) ^ 1;
    let after: i32 = deref(a);
    deref(b) = deref(b) ^ 1;
    if (before != after) {
        return 1;
    }
    return 0;
}

fn probe_pi(a: ref(P), b: mref(i32)) -> i32 {
    let a0: i32 = a.a;
    let b0: i32 = a.b;
    deref(b) = deref(b) ^ 1;
    let changed: bool = (a.a != a0) || (a.b != b0);
    deref(b) = deref(b) ^ 1;
    if (changed) {
        return 1;
    }
    return 0;
}

fn probe_ip(a: ref(i32), b: mref(P)) -> i32 {
    let before: i32 = deref(a);
    b.a = b.a ^ 1;
    b.b = b.b ^ 1;
    let after: i32 = deref(a);
    b.a = b.a ^ 1;
    b.b = b.b ^ 1;
    if (before != after) {
        return 1;
    }
    return 0;
}

fn probe_pp(a: ref(P), b: mref(P)) -> i32 {
    let a0: i32 = a.a;
    let b0: i32 = a.b;
    b.a = b.a ^ 1;
    b.b = b.b ^ 1;
    let changed: bool = (a.a != a0) || (a.b != b0);
    b.a = b.a ^ 1;
    b.b = b.b ^ 1;
    if (changed) {
        return 1;
    }
    return 0;
}

fn probe_vv(a: ref(Vec[i32]), b: mref(Vec[i32])) -> i32 {
    let before: usize = vec::len(a);
    vec::push(b, 7);
    let after: usize = vec::len(a);
    discard(vec::pop(b));
    if (before != after) {
        return 1;
    }
    return 0;
}

fn probe_wv(a: mref(Vec[i32]), b: mref(Vec[i32])) -> i32 {
    let before: usize = a.len;
    vec::push(b, 7);
    let after: usize = a.len;
    discard(vec::pop(b));
    if (before != after) {
        return 1;
    }
    return 0;
}
"#;

/// Integer places, and the struct places that contain some of them.
const INTS: &[&str] = &["x0", "x1", "p0.a", "p0.b", "p1.a", "p1.b"];
const PS: &[&str] = &["p0", "p1"];
const VECS: &[&str] = &["v0", "v1"];

/// Do places `a` and `b` overlap (one is the other or contains it)?
fn overlap(a: &str, b: &str) -> bool {
    a == b || a.starts_with(&format!("{b}.")) || b.starts_with(&format!("{a}."))
}

struct Gen<'r> {
    rng: &'r mut Rng,
    out: String,
    /// Reference locals declared so far in `main`: (name, type, place).
    refs: Vec<(String, &'static str, String)>,
    fresh: usize,
    /// Percent of calls that alias on purpose.
    alias: u64,
}

impl Gen<'_> {
    fn name(&mut self, prefix: &str) -> String {
        self.fresh += 1;
        format!("{prefix}{}", self.fresh)
    }

    /// A place from `pool` that overlaps `other` (when `alias`) or not.
    fn place(&mut self, pool: &[&str], other: Option<&str>, alias: bool) -> String {
        let ok: Vec<&str> = pool
            .iter()
            .copied()
            .filter(|p| other.is_none_or(|o| overlap(p, o) == alias))
            .collect();
        if ok.is_empty() {
            return self.rng.pick(pool).to_string();
        }
        self.rng.pick(&ok).to_string()
    }

    /// An expression of type `ref(i32)` (`mutable`: `mref(i32)`) that
    /// reaches `place`: a borrow, a laundered borrow, or a local holding
    /// one.
    fn int_ref(&mut self, place: &str, mutable: bool) -> String {
        let ty = if mutable { "mref(i32)" } else { "ref(i32)" };
        let held: Vec<String> = self
            .refs
            .iter()
            .filter(|(_, t, p)| p == place && (*t == ty || (!mutable && *t == "H")))
            .map(|(n, t, _)| {
                if *t == "H" {
                    format!("{n}.r")
                } else {
                    n.clone()
                }
            })
            .collect();
        match self.rng.below(4) {
            0 if !held.is_empty() => self.rng.pick(&held).clone(),
            1 if mutable => format!("pass_m(addrm({place}))"),
            1 => format!("pass_i(addr({place}))"),
            _ if mutable => format!("addrm({place})"),
            _ => format!("addr({place})"),
        }
    }

    fn call(&mut self) -> String {
        let alias = self.rng.chance(self.alias);
        match self.rng.below(7) {
            0 | 1 => {
                let a = self.place(INTS, None, false);
                let b = self.place(INTS, Some(&a), alias);
                let mutable = self.rng.chance(30);
                let ea = self.int_ref(&a, mutable);
                let eb = self.int_ref(&b, true);
                let f = if mutable { "probe_mm" } else { "probe_ii" };
                format!("{f}({ea}, {eb})")
            }
            2 => {
                let a = self.place(PS, None, false);
                let b = self.place(INTS, Some(&a), alias);
                let eb = self.int_ref(&b, true);
                format!("probe_pi(addr({a}), {eb})")
            }
            3 => {
                let b = self.place(PS, None, false);
                let a = self.place(INTS, Some(&b), alias);
                let ea = self.int_ref(&a, false);
                format!("probe_ip({ea}, addrm({b}))")
            }
            4 => {
                let a = self.place(PS, None, false);
                let b = self.place(PS, Some(&a), alias);
                format!("probe_pp(addr({a}), addrm({b}))")
            }
            5 => {
                let a = self.place(VECS, None, false);
                let b = self.place(VECS, Some(&a), alias);
                if self.rng.chance(50) {
                    format!("probe_vv(addr({a}), addrm({b}))")
                } else {
                    format!("probe_wv(addrm({a}), addrm({b}))")
                }
            }
            _ => {
                let a = self.place(PS, None, false);
                let b = self.place(PS, Some(&a), alias);
                let f = self.rng.below(FORWARDERS);
                format!("fwd{f}(addr({a}), addrm({b}))")
            }
        }
    }

    fn stmt(&mut self) {
        match self.rng.below(8) {
            0 => {
                let n = self.name("r");
                let place = self.place(INTS, None, false);
                let e = self.int_ref(&place, false);
                let _ = writeln!(self.out, "    let {n}: ref(i32) = {e};");
                self.refs.push((n, "ref(i32)", place));
            }
            1 if self.rng.chance(40) => {
                let n = self.name("m");
                let place = self.place(INTS, None, false);
                let e = self.int_ref(&place, true);
                let _ = writeln!(self.out, "    let {n}: mref(i32) = {e};");
                self.refs.push((n, "mref(i32)", place));
            }
            2 => {
                let n = self.name("h");
                let place = self.place(INTS, None, false);
                let e = self.int_ref(&place, false);
                let _ = writeln!(self.out, "    let {n}: H = H {{ r: {e} }};");
                self.refs.push((n, "H", place));
            }
            _ => {
                let c = self.call();
                let _ = writeln!(self.out, "    aliased = aliased + {c};");
            }
        }
    }
}

const FORWARDERS: usize = 3;

/// Forwarder `fwd{k}(a: ref(P), b: mref(P))`: calls probes with
/// references derived from both parameters, aliasing one parameter with
/// itself `alias` percent of the time.
fn forwarder(rng: &mut Rng, k: usize, alias: u64) -> String {
    let mut body = String::new();
    for _ in 0..(1 + rng.below(3)) {
        let call = if rng.chance(alias) {
            match rng.below(3) {
                0 => {
                    let f = rng.pick(&["a", "b"]);
                    format!("probe_ii(addr(b.{f}), addrm(b.{f}))")
                }
                1 => format!("probe_ip(addr(b.{}), b)", rng.pick(&["a", "b"])),
                _ => "probe_pi(addr(deref(b)), addrm(b.a))".to_string(),
            }
        } else {
            match rng.below(4) {
                0 => format!(
                    "probe_ii(addr(a.{}), addrm(b.{}))",
                    rng.pick(&["a", "b"]),
                    rng.pick(&["a", "b"])
                ),
                1 => "probe_ii(addr(b.a), addrm(b.b))".to_string(),
                2 => format!("probe_pi(a, addrm(b.{}))", rng.pick(&["a", "b"])),
                _ => "probe_pp(a, b)".to_string(),
            }
        };
        let _ = writeln!(body, "    n = n + {call};");
    }
    format!(
        "fn fwd{k}(a: ref(P), b: mref(P)) -> i32 {{\n    let n: i32 = 0;\n{body}    return n;\n}}\n"
    )
}

fn program(seed: u64) -> (String, String) {
    let mut rng = Rng(seed | 1);
    let mut src = String::from(PRELUDE);
    for k in 0..FORWARDERS {
        src.push('\n');
        src.push_str(&forwarder(&mut rng, k, 6));
    }
    let alias = 10;
    let mut g = Gen {
        rng: &mut rng,
        out: String::new(),
        refs: Vec::new(),
        fresh: 0,
        alias,
    };
    for _ in 0..(3 + g.rng.below(6)) {
        g.stmt();
    }
    // Use every reference local at the end, so each is live throughout.
    let mut uses = String::new();
    for (n, t, _) in &g.refs {
        if !g.rng.chance(40) {
            continue;
        }
        let e = match *t {
            "H" => format!("deref({n}.r)"),
            _ => format!("deref({n})"),
        };
        let _ = writeln!(uses, "    keep = keep ^ {e};");
    }
    let body = format!(
        "    let x0: i32 = 10;
    let x1: i32 = 20;
    let p0: P = P {{ a: 30, b: 40 }};
    let p1: P = P {{ a: 50, b: 60 }};
    let v0: Vec[i32] = vec::new(0);
    let v1: Vec[i32] = vec::new(0);
    let aliased: i32 = 0;
    let keep: i32 = 0;
{}{uses}    discard(keep);
    vec::release(addrm(v0));
    vec::release(addrm(v1));
",
        g.out
    );
    let main = format!("\nfn main() -> i32 {{\n{body}    return aliased;\n}}\n");
    let unsafe_main = format!(
        "\nfn main() -> i32 {{\n    unsafe {{\n{body}        return aliased;\n    }}\n}}\n"
    );
    (format!("{src}{main}"), format!("{src}{unsafe_main}"))
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn sanitizing_cc(dir: &Path) -> Option<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    ["cc", "clang", "gcc"].iter().find_map(|cc| {
        Command::new(cc)
            .arg("-fsanitize=address,undefined")
            .arg(&probe)
            .arg("-o")
            .arg(dir.join("probe"))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|_| cc.to_string())
    })
}

fn compile(dir: &Path, name: &str, src: &str) -> Result<PathBuf, String> {
    let fc = dir.join(format!("{name}.fc"));
    let c = dir.join(format!("{name}.c"));
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(c)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Build `c` with the sanitizers and run it: (exit code, sanitizer
/// report).
fn run(cc: &str, dir: &Path, name: &str, c: &Path) -> (Option<i32>, Option<String>) {
    let bin = dir.join(name);
    let build = Command::new(cc)
        .args(["-std=c11", "-g", "-O0", "-I"])
        .arg(workspace_root().join("runtime"))
        .args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all"])
        .arg(c)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{cc} {name}.c:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let out = Command::new(&bin)
        .env("ASAN_OPTIONS", "detect_leaks=0")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let report =
        (stderr.contains("AddressSanitizer") || stderr.contains("runtime error")).then_some(stderr);
    (out.status.code(), report)
}

fn flat(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '│')
        .collect()
}

#[test]
fn accepted_programs_never_alias_an_mref() {
    let programs: u64 = std::env::var("FASTC_NOALIAS_PROGRAMS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let base: u64 = std::env::var("FASTC_NOALIAS_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x6e6f_616c_6961_7300);
    let dir = tempfile::tempdir().unwrap();
    let cc = sanitizing_cc(dir.path());
    if cc.is_none() {
        eprintln!("no C compiler with AddressSanitizer: checking verdicts only");
    }
    let failures_dir = workspace_root().join("target").join("noalias-failures");
    let mut failures = Vec::new();
    let (mut accepted, mut rejected, mut confirmed, mut unconfirmed) = (0, 0, 0, 0);
    for k in 0..programs {
        let seed = base.wrapping_add(k.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (src, unsafe_src) = program(seed);
        let name = format!("na_{seed:x}");
        let save = |src: &str| {
            std::fs::create_dir_all(&failures_dir).unwrap();
            let p = failures_dir.join(format!("{name}.fc"));
            std::fs::write(&p, src).unwrap();
            p
        };
        match compile(dir.path(), &name, &src) {
            Err(e) => {
                if !flat(&e).contains("an`mref`isexclusive") {
                    failures.push(format!(
                        "{name}: rejected for another reason ({}):\n{e}",
                        save(&src).display()
                    ));
                    continue;
                }
                rejected += 1;
                // With `main`'s body exempt, does the program alias?
                let Some(cc) = &cc else { continue };
                if let Ok(c) = compile(dir.path(), &format!("{name}_u"), &unsafe_src) {
                    match run(cc, dir.path(), &format!("{name}_u"), &c).0 {
                        Some(0) => unconfirmed += 1,
                        _ => confirmed += 1,
                    }
                }
            }
            Ok(c) => {
                accepted += 1;
                let Some(cc) = &cc else { continue };
                let (code, report) = run(cc, dir.path(), &name, &c);
                if let Some(r) = report {
                    failures.push(format!(
                        "{name}: accepted, but the sanitizer reported ({}):\n{r}",
                        save(&src).display()
                    ));
                } else if code != Some(0) {
                    failures.push(format!(
                        "{name}: accepted, but a probe saw an alias (exit {code:?}) ({})",
                        save(&src).display()
                    ));
                }
            }
        }
    }
    eprintln!(
        "no-alias soundness: {accepted} accepted, {rejected} rejected of {programs}; \
         of the rejected, {confirmed} alias at runtime with `main` exempt, {unconfirmed} don't"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    if programs >= 20 {
        assert!(
            accepted >= programs / 5 && rejected >= programs / 5,
            "the generator should produce both kinds: {accepted} accepted, {rejected} rejected"
        );
    }
}
