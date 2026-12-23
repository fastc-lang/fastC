//! Generated soundness tests for the escape check (#207, RFC 0007):
//! a program the check accepts never touches a dead stack slot.
//!
//! A seeded generator writes small programs whose functions move
//! references around: `addr` of locals in nested scopes, parameters,
//! `let` and assignment of reference locals (also from inner scopes into
//! outer ones), struct fields holding references, stores through an
//! `mref` parameter and through calls (`set(q, r)`), calls that return a
//! reference derived from their arguments (`id`, `pick`, `get`), `opt`
//! payloads bound by `if let`, enum variants holding references (RFC
//! 0011: built, matched, bound by `if let`, returned out of an arm), and
//! returns. Many of them let a reference
//! outlive its local; many don't.
//!
//! For each program, `fastc compile` either rejects it with an escape
//! diagnostic (anything else is a generator bug and fails the test) or
//! accepts it; an accepted program is built with AddressSanitizer
//! (stack-use-after-return and use-after-scope detection on) and run,
//! after `main` has called every generated function, overwritten the
//! stack and read every reference it got back. Any sanitizer report
//! fails the test, with the program saved under
//! `target/escape-failures/`.
//!
//! Environment: `FASTC_ESCAPE_PROGRAMS` (default 40) and
//! `FASTC_ESCAPE_SEED`. Skipped when no C compiler with AddressSanitizer
//! is installed.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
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
}

const PRELUDE: &str = r#"struct H {
    r: ref(i32),
    n: i32,
}

fn id(r: ref(i32)) -> ref(i32) {
    return r;
}

fn pick(a: ref(i32), b: ref(i32), c: bool) -> ref(i32) {
    if (c) {
        return a;
    }
    return b;
}

fn get(h: ref(H)) -> ref(i32) {
    return h.r;
}

fn set(h: mref(H), r: ref(i32)) -> void {
    h.r = r;
}

fn wrap(r: ref(i32)) -> H {
    return H { r: r, n: 1 };
}

fn wrap_opt(r: ref(i32)) -> opt(ref(i32)) {
    return some(r);
}

// An enum whose variants hold references (RFC 0011).
enum RB {
    One(ref(i32)),
    Two(ref(i32), i32),
    Nothing,
}

fn wrap_rb(r: ref(i32), c: bool) -> RB {
    if (c) {
        return RB_One(r);
    }
    return RB_Two(r, 1);
}

// Reuses the stack frames the generated functions used.
fn clobber(n: i32) -> i32 {
    let a: i32 = (n + 1);
    let b: i32 = (a + 2);
    let c: i32 = (b + 3);
    let d: i32 = (c + 4);
    return (((a + b) + c) + d);
}
"#;

/// One function body under construction.
struct Gen<'r> {
    rng: &'r mut Rng,
    out: String,
    /// Visible locals per scope: (name, kind).
    scopes: Vec<Vec<(String, Kind)>>,
    fresh: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Ref,
    Hold,
    Boxed,
}

impl Gen<'_> {
    fn name(&mut self, prefix: &str) -> String {
        self.fresh += 1;
        format!("{prefix}{}", self.fresh)
    }

    fn visible(&self, kind: Kind) -> Vec<String> {
        self.scopes
            .iter()
            .flatten()
            .filter(|(_, k)| *k == kind)
            .map(|(n, _)| n.clone())
            .collect()
    }

    fn declare(&mut self, name: &str, kind: Kind) {
        self.scopes
            .last_mut()
            .unwrap()
            .push((name.to_string(), kind));
    }

    fn line(&mut self, indent: usize, s: &str) {
        self.out.push_str(&"    ".repeat(indent));
        self.out.push_str(s);
        self.out.push('\n');
    }

    /// An expression of type `ref(i32)`.
    fn reference(&mut self, depth: usize) -> String {
        let ints = self.visible(Kind::Int);
        let refs = self.visible(Kind::Ref);
        let holds = self.visible(Kind::Hold);
        let leaf = depth == 0 || self.rng.chance(50);
        if leaf {
            match self.rng.below(5) {
                0 | 1 if !ints.is_empty() => {
                    format!("addr({})", ints[self.rng.below(ints.len())])
                }
                2 if !refs.is_empty() => refs[self.rng.below(refs.len())].clone(),
                3 if !holds.is_empty() => format!("{}.r", holds[self.rng.below(holds.len())]),
                4 => "q.r".to_string(),
                _ => "p".to_string(),
            }
        } else {
            match self.rng.below(3) {
                0 => format!("id({})", self.reference(depth - 1)),
                1 => format!(
                    "pick({}, {}, c)",
                    self.reference(depth - 1),
                    self.reference(depth - 1)
                ),
                _ if !holds.is_empty() => {
                    format!("get(addr({}))", holds[self.rng.below(holds.len())])
                }
                _ => format!("id({})", self.reference(depth - 1)),
            }
        }
    }

    fn block(&mut self, indent: usize, depth: usize) {
        self.scopes.push(Vec::new());
        let n = 1 + self.rng.below(5);
        for _ in 0..n {
            self.stmt(indent, depth);
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, indent: usize, depth: usize) {
        let choice = self.rng.below(17);
        match choice {
            0 | 1 => {
                let v = self.name("x");
                let val = self.rng.below(9) + 1;
                self.line(indent, &format!("let {v}: i32 = {val};"));
                self.declare(&v, Kind::Int);
            }
            2 => {
                let v = self.name("r");
                let e = self.reference(2);
                self.line(indent, &format!("let {v}: ref(i32) = {e};"));
                self.declare(&v, Kind::Ref);
            }
            3 => {
                let refs = self.visible(Kind::Ref);
                if let Some(r) = refs.get(self.rng.below(refs.len().max(1))) {
                    let r = r.clone();
                    let e = self.reference(2);
                    self.line(indent, &format!("{r} = {e};"));
                }
            }
            4 => {
                let v = self.name("h");
                let e = self.reference(1);
                if self.rng.chance(50) {
                    self.line(indent, &format!("let {v}: H = wrap({e});"));
                } else {
                    self.line(indent, &format!("let {v}: H = H {{ r: {e}, n: 2 }};"));
                }
                self.declare(&v, Kind::Hold);
            }
            5 => {
                let holds = self.visible(Kind::Hold);
                if let Some(h) = holds.get(self.rng.below(holds.len().max(1))) {
                    let h = h.clone();
                    let e = self.reference(1);
                    if self.rng.chance(50) {
                        self.line(indent, &format!("{h}.r = {e};"));
                    } else {
                        self.line(indent, &format!("set(addrm({h}), {e});"));
                    }
                }
            }
            6 => {
                let e = self.reference(1);
                if self.rng.chance(50) {
                    self.line(indent, &format!("set(q, {e});"));
                } else {
                    self.line(indent, &format!("q.r = {e};"));
                }
            }
            7 => {
                let v = self.name("x");
                let e = self.reference(2);
                self.line(indent, &format!("let {v}: i32 = (deref({e}) % 10);"));
                self.declare(&v, Kind::Int);
            }
            8 | 9 if depth > 0 => {
                self.line(indent, "if (c) {");
                self.block(indent + 1, depth - 1);
                if self.rng.chance(50) {
                    self.line(indent, "} else {");
                    self.block(indent + 1, depth - 1);
                }
                self.line(indent, "}");
            }
            10 if depth > 0 => {
                let o = self.name("o");
                let e = self.reference(1);
                self.line(indent, &format!("if let some({o}) = wrap_opt({e}) {{"));
                self.scopes.push(vec![(o, Kind::Ref)]);
                self.block(indent + 1, depth - 1);
                self.scopes.pop();
                self.line(indent, "}");
            }
            11 if depth > 0 => {
                self.line(indent, "{");
                self.block(indent + 1, depth - 1);
                self.line(indent, "}");
            }
            12 if depth > 0 => {
                // An early return from a nested scope.
                let e = self.reference(2);
                self.line(indent, "if (!c) {");
                self.scopes.push(Vec::new());
                self.line(indent + 1, &format!("return {e};"));
                self.scopes.pop();
                self.line(indent, "}");
            }
            13 => {
                let v = self.name("e");
                let e = self.reference(1);
                if self.rng.chance(50) {
                    self.line(indent, &format!("let {v}: RB = RB_One({e});"));
                } else {
                    self.line(indent, &format!("let {v}: RB = wrap_rb({e}, c);"));
                }
                self.declare(&v, Kind::Boxed);
            }
            14 if depth > 0 => {
                let boxes = self.visible(Kind::Boxed);
                let scrutinee = match boxes.get(self.rng.below(boxes.len().max(1))) {
                    Some(b) if self.rng.chance(60) => b.clone(),
                    _ => format!("wrap_rb({}, c)", self.reference(1)),
                };
                let (o1, o2) = (self.name("o"), self.name("o"));
                self.line(indent, &format!("match {scrutinee} {{"));
                self.line(indent + 1, &format!("RB_One({o1}) => {{"));
                self.scopes.push(vec![(o1, Kind::Ref)]);
                self.block(indent + 2, depth - 1);
                self.scopes.pop();
                self.line(indent + 1, "}");
                self.line(indent + 1, &format!("RB_Two({o2}, _) => {{"));
                self.scopes.push(vec![(o2, Kind::Ref)]);
                self.block(indent + 2, depth - 1);
                self.scopes.pop();
                self.line(indent + 1, "}");
                self.line(indent + 1, "RB_Nothing => {}");
                self.line(indent, "}");
            }
            15 if depth > 0 => {
                let boxes = self.visible(Kind::Boxed);
                if let Some(b) = boxes.get(self.rng.below(boxes.len().max(1))) {
                    let b = b.clone();
                    let o = self.name("o");
                    self.line(indent, &format!("if let RB_One({o}) = {b} {{"));
                    self.scopes.push(vec![(o, Kind::Ref)]);
                    self.block(indent + 1, depth - 1);
                    self.scopes.pop();
                    self.line(indent, "}");
                }
            }
            16 if depth > 0 => {
                // A reference returned out of an arm.
                let boxes = self.visible(Kind::Boxed);
                if let Some(b) = boxes.get(self.rng.below(boxes.len().max(1))) {
                    let b = b.clone();
                    let o = self.name("o");
                    self.line(indent, &format!("if let RB_Two({o}, _) = {b} {{"));
                    self.line(indent + 1, &format!("return {o};"));
                    self.line(indent, "}");
                }
            }
            _ => {
                let v = self.name("x");
                self.line(indent, &format!("let {v}: i32 = 4;"));
                self.declare(&v, Kind::Int);
            }
        }
    }
}

/// A program with `count` generated functions `g0..`, and a `main` that
/// calls each, clobbers the stack and reads what they returned and
/// stored.
fn program(seed: u64) -> String {
    let mut rng = Rng(seed | 1);
    let count = 1 + rng.below(3);
    let mut src = String::from(PRELUDE);
    for k in 0..count {
        let mut g = Gen {
            rng: &mut rng,
            out: String::new(),
            scopes: vec![vec![("p".to_string(), Kind::Ref)]],
            fresh: 0,
        };
        // Power of 10 limits a function to 60 lines.
        loop {
            g.out.clear();
            g.scopes.truncate(1);
            g.block(1, 2);
            if g.out.lines().count() <= 50 {
                break;
            }
        }
        let ret = g.reference(2);
        src.push_str(&format!(
            "\nfn g{k}(p: ref(i32), q: mref(H), c: bool) -> ref(i32) {{\n{}    return {ret};\n}}\n",
            g.out
        ));
    }
    src.push_str("\nfn main() -> i32 {\n    let base: i32 = 3;\n    let other: i32 = 5;\n");
    src.push_str("    let hb: H = H { r: addr(other), n: 0 };\n    let acc: i32 = 0;\n");
    for k in 0..count {
        for c in ["true", "false"] {
            src.push_str(&format!(
                "    {{\n        let r: ref(i32) = g{k}(addr(base), addrm(hb), {c});\n\
                 \x20       acc = ((acc + clobber(acc)) % 1000);\n\
                 \x20       acc = ((acc + deref(r)) % 1000);\n\
                 \x20       acc = ((acc + deref(hb.r)) % 1000);\n    }}\n"
            ));
        }
    }
    src.push_str("    return (acc % 100);\n}\n");
    src
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// The first C compiler that builds and runs a program with
/// AddressSanitizer.
fn sanitizing_compiler(dir: &Path) -> Option<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, "int main(void) { return 0; }\n").unwrap();
    ["clang", "gcc"]
        .into_iter()
        .find(|cc| {
            let bin = dir.join(format!("probe_{cc}"));
            Command::new(cc)
                .args(["-fsanitize=address,undefined"])
                .arg(&probe)
                .arg("-o")
                .arg(&bin)
                .output()
                .is_ok_and(|o| o.status.success())
                && Command::new(&bin)
                    .output()
                    .is_ok_and(|o| o.status.success())
        })
        .map(String::from)
}

const ESCAPE_DIAGNOSTICS: &[&str] = &[
    "returns a reference to local",
    "stores a reference to local",
    "may store a reference to local",
];

/// SplitMix64: spreads consecutive seeds apart.
fn splitmix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn save_failure(name: &str, src: &str) -> PathBuf {
    let dir = workspace_root().join("target").join("escape-failures");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.fc"));
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn accepted_reference_programs_never_touch_dead_stack() {
    let dir = tempfile::tempdir().unwrap();
    let Some(cc) = sanitizing_compiler(dir.path()) else {
        eprintln!("skipping: no C compiler with -fsanitize=address");
        return;
    };
    let programs = env_num("FASTC_ESCAPE_PROGRAMS", 40);
    let base = env_num("FASTC_ESCAPE_SEED", 0x5eed_0207);
    let (mut accepted, mut rejected) = (0, 0);
    let mut failures = Vec::new();
    for i in 0..programs {
        let seed = splitmix(base.wrapping_add(i));
        let src = program(seed);
        let name = format!("esc_{seed:x}");
        let fc = dir.path().join(format!("{name}.fc"));
        let c = dir.path().join(format!("{name}.c"));
        std::fs::write(&fc, &src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .arg("compile")
            .arg(&fc)
            .arg("-o")
            .arg(&c)
            .output()
            .unwrap();
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            // Since 1.6 the no-alias rule (#286) also rejects some of these
            // programs (a reference into a struct passed with an `mref` to
            // it); `noalias_soundness.rs` tests that rule.
            let flat: String = err
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '│')
                .collect();
            if flat.contains("an`mref`isexclusive") {
                rejected += 1;
                continue;
            }
            if !ESCAPE_DIAGNOSTICS.iter().any(|d| err.contains(d)) {
                let saved = save_failure(&name, &src);
                failures.push(format!(
                    "{name}: rejected for a reason other than an escape ({}):\n{err}",
                    saved.display()
                ));
            }
            rejected += 1;
            continue;
        }
        accepted += 1;
        let bin = dir.path().join(&name);
        let build = Command::new(&cc)
            .args(["-std=c11", "-g", "-O0", "-I"])
            .arg(workspace_root().join("runtime"))
            .args([
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
                "-fno-omit-frame-pointer",
            ])
            .arg(&c)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{cc} {name}.c:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new(&bin)
            .env(
                "ASAN_OPTIONS",
                "detect_leaks=0:detect_stack_use_after_return=1",
            )
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&run.stderr);
        if stderr.contains("AddressSanitizer") || stderr.contains("runtime error") {
            let saved = save_failure(&name, &src);
            failures.push(format!(
                "{name}: accepted, but the sanitizer reported ({}):\n{stderr}\n{src}",
                saved.display()
            ));
        }
    }
    eprintln!("escape soundness: {accepted} accepted, {rejected} rejected of {programs}");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    if programs >= 20 {
        assert!(
            accepted >= programs / 5 && rejected >= programs / 5,
            "the generator should produce both kinds: {accepted} accepted, {rejected} rejected"
        );
    }
}
