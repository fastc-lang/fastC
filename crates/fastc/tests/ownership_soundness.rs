//! Generated soundness tests for move semantics (#217, RFC 0008): a
//! program the compiler accepts never touches freed heap memory and
//! never frees a buffer twice.
//!
//! A seeded generator writes small programs whose functions pass
//! `Vec[i32]` owners around: `let` and assignment from other owners,
//! fresh vecs, pushes and reads, `vec::release` of a local and through
//! an `mref` helper, calls that consume a vec or hand it back, a struct
//! field holding one (moved in and out), `opt` payloads bound by
//! `if let`, an enum variant holding one (RFC 0011: built, matched by
//! value and through a reference, bound by `if let`), branches, loops,
//! `defer`, and returns. Many of them use a
//! vec after moving or releasing it, or release one twice; many don't.
//!
//! For each program, `fastc compile` either rejects it with an ownership
//! diagnostic (anything else is a generator bug and fails the test) or
//! accepts it; an accepted program is built with AddressSanitizer and
//! UBSan and run, after `main` has called every generated function with
//! both branch choices, read every vec it got back and released it. Any
//! sanitizer report fails the test, with the program saved under
//! `target/ownership-failures/`.
//!
//! Environment: `FASTC_OWNERSHIP_PROGRAMS` (default 40) and
//! `FASTC_OWNERSHIP_SEED`. Skipped when no C compiler with
//! AddressSanitizer is installed.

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

const PRELUDE: &str = r#"struct Holder {
    v: Vec[i32],
    n: i32,
}

fn mk(k: i32) -> Vec[i32] {
    let v: Vec[i32] = vec::new(0);
    let i: i32 = 0;
    while (i < k) {
        vec::push(addrm(v), (i + 1));
        i = (i + 1);
    }
    return v;
}

// Reads every element (a use-after-free shows up here).
fn sum(v: ref(Vec[i32])) -> i32 {
    let acc: i32 = 0;
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        acc = ((acc + vec::get(v, i)) % 1000);
        i = (i + cast(usize, 1));
    }
    return acc;
}

// Consumes its vec.
fn eat(v: Vec[i32]) -> i32 {
    let s: i32 = sum(addr(v));
    vec::release(addrm(v));
    return s;
}

// Hands its vec back, one element longer.
fn grow(v: Vec[i32]) -> Vec[i32] {
    vec::push(addrm(v), 7);
    return v;
}

// Releases through a reference: the vec is left empty.
fn rel(v: mref(Vec[i32])) -> void {
    vec::release(v);
}

// An enum whose variant owns a vec (RFC 0011).
enum Slot {
    Full(Vec[i32]),
    Num(i32),
    Empty,
}

// Reads a slot through a reference, binding only what owns nothing.
fn slot_len(s: ref(Slot)) -> i32 {
    match s {
        Slot_Full(_) => {
            return 1;
        }
        Slot_Num(n) => {
            return (n % 10);
        }
        Slot_Empty => {
            return 0;
        }
    }
}
"#;

/// One function body under construction.
struct Gen<'r> {
    rng: &'r mut Rng,
    out: String,
    /// Visible locals per scope: (name, kind).
    scopes: Vec<Vec<(String, Kind)>>,
    fresh: usize,
    loop_depth: usize,
    /// Places the generator believes are moved or released (an
    /// approximation: it biases the programs towards valid ones, and
    /// every so often uses one anyway).
    moved: std::collections::HashSet<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Vec,
    Hold,
    Slot,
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

    fn pick(&mut self, kind: Kind) -> Option<String> {
        let mut v = self.visible(kind);
        if v.is_empty() {
            return None;
        }
        // Mostly a place still holding its vec.
        if self.rng.chance(85) {
            let field = if kind == Kind::Hold { ".v" } else { "" };
            let live: Vec<String> = v
                .iter()
                .filter(|n| !self.moved.contains(&format!("{n}{field}")))
                .cloned()
                .collect();
            if !live.is_empty() {
                v = live;
            }
        }
        Some(v[self.rng.below(v.len())].clone())
    }

    fn param(&mut self) -> Option<String> {
        if !self.moved.contains("p") || self.rng.chance(15) {
            Some("p".to_string())
        } else {
            None
        }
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

    /// An expression of type `Vec[i32]` (moving whatever place it names).
    fn owner(&mut self) -> String {
        let moved = match self.rng.below(7) {
            0 | 1 => self.pick(Kind::Vec),
            2 => self.pick(Kind::Hold).map(|h| format!("{h}.v")),
            3 => {
                let inner = self.owner();
                return format!("grow({inner})");
            }
            4 => self.param(),
            _ => None,
        };
        match moved {
            Some(place) => {
                self.moved.insert(place.clone());
                place
            }
            None => format!("mk({})", self.rng.below(4)),
        }
    }

    /// A place of type `Vec[i32]` (to borrow, release or assign).
    fn place(&mut self) -> String {
        if self.rng.chance(25)
            && let Some(h) = self.pick(Kind::Hold)
        {
            return format!("{h}.v");
        }
        if let Some(v) = self.pick(Kind::Vec) {
            return v;
        }
        "p".to_string()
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
        match self.rng.below(21) {
            0 | 1 => {
                let v = self.name("v");
                let e = self.owner();
                self.line(indent, &format!("let {v}: Vec[i32] = {e};"));
                self.declare(&v, Kind::Vec);
            }
            2 => {
                // Often a moved place, which the assignment gives a vec again.
                let moved: Vec<String> = self.moved.iter().cloned().collect();
                let dst = if !moved.is_empty() && self.rng.chance(50) {
                    let m = moved[self.rng.below(moved.len())].clone();
                    let root = m.split('.').next().unwrap_or("").to_string();
                    if root == "p"
                        || self.visible(Kind::Vec).contains(&root)
                        || self.visible(Kind::Hold).contains(&root)
                    {
                        m
                    } else {
                        self.place()
                    }
                } else {
                    self.place()
                };
                let e = self.owner();
                self.moved.remove(&dst);
                self.line(indent, &format!("{dst} = {e};"));
            }
            3 => {
                let dst = self.place();
                let k = self.rng.below(9);
                self.line(indent, &format!("vec::push(addrm({dst}), {k});"));
            }
            4 => {
                let src = self.place();
                self.line(indent, &format!("acc = ((acc + sum(addr({src}))) % 1000);"));
            }
            5 => {
                let dst = self.place();
                self.moved.insert(dst.clone());
                self.line(indent, &format!("vec::release(addrm({dst}));"));
            }
            6 => {
                let dst = self.place();
                self.line(indent, &format!("rel(addrm({dst}));"));
            }
            7 => {
                let e = self.owner();
                self.line(indent, &format!("acc = ((acc + eat({e})) % 1000);"));
            }
            8 => {
                let h = self.name("h");
                let e = self.owner();
                self.line(
                    indent,
                    &format!("let {h}: Holder = Holder {{ v: {e}, n: 1 }};"),
                );
                self.declare(&h, Kind::Hold);
            }
            9 => {
                if let Some(h) = self.pick(Kind::Hold) {
                    self.line(indent, &format!("acc = ((acc + {h}.n) % 1000);"));
                }
            }
            10 | 11 if depth > 0 => {
                self.line(indent, "if (c) {");
                self.block(indent + 1, depth - 1);
                if self.rng.chance(50) {
                    self.line(indent, "} else {");
                    self.block(indent + 1, depth - 1);
                }
                self.line(indent, "}");
            }
            12 if depth > 0 => {
                let o = self.name("o");
                let x = self.name("x");
                let e = self.owner();
                self.line(indent, &format!("let {o}: opt(Vec[i32]) = some({e});"));
                self.line(indent, &format!("if let some({x}) = {o} {{"));
                self.scopes.push(vec![(x, Kind::Vec)]);
                self.block(indent + 1, depth - 1);
                self.scopes.pop();
                self.line(indent, "}");
            }
            13 if depth > 0 && self.loop_depth == 0 => {
                let i = self.name("cnt");
                self.line(indent, &format!("let {i}: i32 = 0;"));
                self.line(indent, &format!("while ({i} < 2) {{"));
                self.loop_depth += 1;
                self.block(indent + 1, depth - 1);
                self.loop_depth -= 1;
                self.line(indent + 1, &format!("{i} = ({i} + 1);"));
                self.line(indent, "}");
            }
            14 if self.rng.chance(30) => {
                let dst = self.place();
                self.line(indent, &format!("defer {{ vec::release(addrm({dst})); }}"));
            }
            15 if depth > 0 && self.loop_depth == 0 => {
                // An early return from a nested scope.
                let e = self.owner();
                self.line(indent, "if (!c) {");
                self.line(indent + 1, &format!("return {e};"));
                self.line(indent, "}");
            }
            16 => {
                let s = self.name("s");
                let e = match self.rng.below(3) {
                    0 => "Slot_Empty".to_string(),
                    1 => format!("Slot_Num({})", self.rng.below(9)),
                    _ => format!("Slot_Full({})", self.owner()),
                };
                self.line(indent, &format!("let {s}: Slot = {e};"));
                self.declare(&s, Kind::Slot);
            }
            17 if depth > 0 => {
                // A match that takes the vec out of a slot (moving it).
                if let Some(s) = self.pick(Kind::Slot) {
                    let x = self.name("x");
                    self.moved.insert(s.clone());
                    self.line(indent, &format!("match {s} {{"));
                    self.line(indent + 1, &format!("Slot_Full({x}) => {{"));
                    self.scopes.push(vec![(x, Kind::Vec)]);
                    self.block(indent + 2, depth - 1);
                    self.scopes.pop();
                    self.line(indent + 1, "}");
                    self.line(indent + 1, "Slot_Num(n) => {");
                    self.line(indent + 2, "acc = ((acc + n) % 1000);");
                    self.line(indent + 1, "}");
                    self.line(indent + 1, "Slot_Empty => {}");
                    self.line(indent, "}");
                }
            }
            18 if depth > 0 => {
                if let Some(s) = self.pick(Kind::Slot) {
                    let x = self.name("x");
                    self.moved.insert(s.clone());
                    self.line(indent, &format!("if let Slot_Full({x}) = {s} {{"));
                    self.scopes.push(vec![(x, Kind::Vec)]);
                    self.block(indent + 1, depth - 1);
                    self.scopes.pop();
                    self.line(indent, "}");
                }
            }
            19 => {
                if let Some(s) = self.pick(Kind::Slot) {
                    self.line(
                        indent,
                        &format!("acc = ((acc + slot_len(addr({s}))) % 1000);"),
                    );
                }
            }
            20 => {
                // A slot given a new value (sometimes one that was moved).
                if let Some(s) = self.visible(Kind::Slot).first().cloned() {
                    let e = if self.rng.chance(50) {
                        format!("Slot_Full({})", self.owner())
                    } else {
                        "Slot_Empty".to_string()
                    };
                    self.moved.remove(&s);
                    self.line(indent, &format!("{s} = {e};"));
                }
            }
            _ => {
                let v = self.name("v");
                let k = self.rng.below(4);
                self.line(indent, &format!("let {v}: Vec[i32] = mk({k});"));
                self.declare(&v, Kind::Vec);
            }
        }
    }
}

/// A program with `count` generated functions `g0..`, and a `main` that
/// calls each with both branch choices, reads the vec it returns and
/// releases it.
fn program(seed: u64) -> String {
    let mut rng = Rng(seed | 1);
    let count = 1 + rng.below(3);
    let mut src = String::from(PRELUDE);
    for k in 0..count {
        let mut g = Gen {
            rng: &mut rng,
            out: String::new(),
            scopes: vec![vec![("p".to_string(), Kind::Vec)]],
            fresh: 0,
            loop_depth: 0,
            moved: std::collections::HashSet::new(),
        };
        // Power of 10 limits a function to 60 lines.
        loop {
            g.out.clear();
            g.scopes.truncate(1);
            g.moved.clear();
            g.block(1, 2);
            if g.out.lines().count() <= 48 {
                break;
            }
        }
        let ret = g.owner();
        src.push_str(&format!(
            "\nfn g{k}(p: Vec[i32], c: bool) -> Vec[i32] {{\n    let acc: i32 = 0;\n{}    \
             return grow({ret});\n}}\n",
            g.out
        ));
    }
    src.push_str("\nfn main() -> i32 {\n    let acc: i32 = 0;\n");
    for k in 0..count {
        for c in ["true", "false"] {
            src.push_str(&format!(
                "    {{\n        let r: Vec[i32] = g{k}(mk(3), {c});\n\
                 \x20       acc = ((acc + sum(addr(r))) % 1000);\n\
                 \x20       vec::release(addrm(r));\n    }}\n"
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

const OWNERSHIP_DIAGNOSTICS: &[&str] = &["was moved", "was released", "cannot move"];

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
    let dir = workspace_root().join("target").join("ownership-failures");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.fc"));
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn accepted_ownership_programs_never_touch_freed_memory() {
    let dir = tempfile::tempdir().unwrap();
    let Some(cc) = sanitizing_compiler(dir.path()) else {
        eprintln!("skipping: no C compiler with -fsanitize=address");
        return;
    };
    let programs = env_num("FASTC_OWNERSHIP_PROGRAMS", 40);
    let base = env_num("FASTC_OWNERSHIP_SEED", 0x5eed_0217);
    let (mut accepted, mut rejected) = (0, 0);
    let mut failures = Vec::new();
    for i in 0..programs {
        let seed = splitmix(base.wrapping_add(i));
        let src = program(seed);
        let name = format!("own_{seed:x}");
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
            if !OWNERSHIP_DIAGNOSTICS.iter().any(|d| err.contains(d)) {
                let saved = save_failure(&name, &src);
                failures.push(format!(
                    "{name}: rejected for a reason other than ownership ({}):\n{err}",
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
            .env("ASAN_OPTIONS", "detect_leaks=0")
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
    eprintln!("ownership soundness: {accepted} accepted, {rejected} rejected of {programs}");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    if programs >= 20 {
        assert!(
            accepted >= programs / 5 && rejected >= programs / 5,
            "the generator should produce both kinds: {accepted} accepted, {rejected} rejected"
        );
    }
}
