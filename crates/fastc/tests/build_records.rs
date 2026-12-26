//! Builds from module records (RFC 0015, #231): a build after an edit
//! takes every unchanged module's obligations and C from its record and
//! lowers only the rest. After every edit of a sequence on a small
//! project, the C (the single file, its header and every translation
//! unit) and the report of such a build must equal a clean build's.
//!
//! The edits reach what a module's C depends on beyond its own text: an
//! entry check that every caller elsewhere proves (#87), a function with
//! refined parameters whose address another module takes (so it checks
//! them on entry), a generic struct instance only an elided body names,
//! `bytes("...")` buffers, a module with a closure (never elided), and
//! signature edits and new functions.

use std::path::PathBuf;

use fastc::db::units;
use fastc::verify::VerifyLevel;

struct Project {
    dir: tempfile::TempDir,
    /// Build with a C header, as `fastc build` does: every function is
    /// then callable from C, so no entry check is removed (#87) and every
    /// function with refined parameters checks them on entry. Without one
    /// (`fastc assumptions`), both depend on the rest of the program.
    header: bool,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("fastc_build_records_")
            .tempdir()
            .expect("tempdir");
        std::fs::write(
            dir.path().join("fastc.toml"),
            "[package]\nname = \"records\"\nversion = \"0.1.0\"\ntype = \"binary\"\n",
        )
        .expect("manifest");
        let p = Self { dir, header: true };
        for (rel, text) in files {
            p.write(rel, text);
        }
        p
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn edit(&self, rel: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.path(rel)).unwrap();
        assert!(text.contains(from), "{rel} does not contain {from:?}");
        self.write(rel, &text.replacen(from, to, 1));
    }

    /// A split build of the entry file at `level`, from the project's
    /// records (`incremental`) or clean (no caches, nothing elided): the
    /// C, the header, every unit and the report, as one text.
    fn build(&self, level: VerifyLevel, incremental: bool) -> String {
        let entry = self.path("src/main.fc");
        let source = std::fs::read_to_string(&entry).unwrap();
        let name = entry.display().to_string();
        let cfg = fastc::discharge::DischargeConfig {
            enable: level >= VerifyLevel::V2 && z3_available(),
            syntactic: true,
            cache_root: incremental.then(|| self.dir.path().to_path_buf()),
            lint_smt: true,
            ..Default::default()
        };
        let policy = fastc::prove::policy_for(&name, Some(level));
        units::set_enabled(Some(incremental));
        let out = fastc::compile_project_split(
            &source,
            &name,
            self.header,
            Vec::new(),
            &cfg,
            &policy,
            false,
            "main",
        );
        units::set_enabled(None);
        match out {
            Ok((c, h, report, split)) => {
                let mut text = format!("--- main.c\n{c}\n--- main.h\n{}\n", h.unwrap_or_default());
                text.push_str(&format!("--- {}\n{}\n", split.header.0, split.header.1));
                for (n, t) in &split.units {
                    text.push_str(&format!("--- {n}\n{t}\n"));
                }
                text.push_str(&fastc::prove::report_json_with_verdict(
                    &report, &name, None,
                ));
                text
            }
            Err(e) => format!("error: {:?}", e),
        }
    }

    /// Build from records and clean; they must agree. Returns how many
    /// module files the build took from their records, and the output.
    fn agree(&self, level: VerifyLevel) -> (usize, String) {
        let inc = self.build(level, true);
        let elided = units::last_plan().0;
        let clean = self.build(level, false);
        if inc != clean {
            let diff: Vec<String> = inc
                .lines()
                .zip(clean.lines())
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .take(10)
                .map(|(i, (a, b))| format!("line {i}:\n  incremental: {a}\n  clean:       {b}"))
                .collect();
            panic!(
                "a build from records differs from a clean one:\n{}",
                diff.join("\n")
            );
        }
        (elided, inc)
    }
}

fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

const MAIN: &str = "mod a;\nmod b;\nmod c;\n\nfn main() -> i32 {\n    let x: i32 = a::top(3);\n    return (x + b::helper(2) + c::twice(1)) % 7;\n}\n";

const A: &str = r#"pub struct Pair[T] {
    val: T,
    tag: i32,
}

@requires(x >= 0)
@requires(x <= 100)
@ensures((result >= 0) && (result <= 3000))
pub fn top(x: i32) -> i32 {
    let p: Pair[i64] = Pair { val: cast(i64, x), tag: 1 };
    let s: slice(u8) = bytes("top");
    let f: fn(i32) -> i32 = b::checked;
    let n: i32 = b::needs_pos(5);
    discard(f);
    discard(s);
    discard(p);
    return b::helper(x) + n;
}
"#;

const B: &str = r#"pub type Pos = i32 where (self > 0);

@requires(x >= 0)
@requires(x <= 1000)
@ensures((result >= 0) && (result <= 2000))
pub fn helper(x: i32) -> i32 {
    return x + 1;
}

pub fn checked(p: Pos) -> i32 {
    return p;
}

@requires(y > 0)
@requires(y < 100)
@ensures((result > 0) && (result < 300))
pub fn needs_pos(y: i32) -> i32 {
    return y * 2;
}
"#;

const C: &str = r#"@requires(x >= 0)
@requires(x <= 1000)
@ensures((result > -1000) && (result < 1000))
pub fn twice(x: i32) -> i32 {
    let f: fn(i32) -> i32 = |y: i32| -> i32 { return y % 1000; };
    let r: i32 = f(x);
    if ((r > -1000) && (r < 1000)) {
        return r;
    }
    return 0;
}
"#;

fn project() -> Project {
    Project::new(&[
        ("src/main.fc", MAIN),
        ("src/a.fc", A),
        ("src/b.fc", B),
        ("src/c.fc", C),
    ])
}

fn edits(level: VerifyLevel, header: bool) {
    let mut p = project();
    p.header = header;
    let (_, cold) = p.agree(level);
    assert!(!cold.starts_with("error"), "{cold}");
    // `b::checked` has its address taken in `a`: it checks its refined
    // parameter on entry.
    let (elided, again) = p.agree(level);
    assert_eq!(elided, 3, "main.fc, a.fc and b.fc from their records");
    assert_eq!(again, cold);

    // A body edit in `b`: `a` (and the entry file) come from records, and
    // `a`'s record says it uses `b::checked` as a value.
    p.edit("src/b.fc", "return x + 1;", "return x + 2;");
    let (elided, _) = p.agree(level);
    assert_eq!(elided, 2);

    // `a` now calls `needs_pos` with an argument it can't prove.
    p.edit("src/a.fc", "b::needs_pos(5)", "b::needs_pos(x)");
    p.agree(level);

    // `a` no longer takes `b::checked`'s address: without a header its
    // entry check goes, so `b`'s recorded C no longer holds (its lowering
    // context changed) and the build runs again without records.
    p.edit(
        "src/a.fc",
        "    let f: fn(i32) -> i32 = b::checked;\n",
        "    let f: i32 = 0;\n",
    );
    let (elided, _) = p.agree(level);
    if !header {
        assert_eq!(elided, 0, "b's record must not hold");
    }

    // Back to the start: everything from records again.
    p.write("src/a.fc", A);
    p.write("src/b.fc", B);
    let (elided, back) = p.agree(level);
    assert_eq!(back, cold);
    assert!(elided >= 1, "{elided}");

    // A signature edit and a new function in `b`; a new buffer.
    p.edit(
        "src/b.fc",
        "@requires(x >= 0)\n@requires(x <= 1000)\n@ensures((result >= 0) && (result <= 2000))\n\
         pub fn helper(x: i32) -> i32 {\n    return x + 1;",
        "@requires(z >= 0)\n@requires(z <= 1000)\n@ensures((result >= 0) && (result <= 2000))\n\
         pub fn helper(z: i32) -> i32 {\n    return z + 1;",
    );
    p.agree(level);
    p.write(
        "src/b.fc",
        &format!(
            "{B}\npub fn added(x: i32) -> i32 {{\n    let s: slice(u8) = bytes(\"added\");\n    discard(s);\n    return x;\n}}\n"
        ),
    );
    // (A new function changes `b`'s interface: `a` and the entry file,
    // which may call it, are built again.)
    p.agree(level);

    // A buffer in an elided module and one in an edited module.
    p.edit("src/b.fc", "return y * 2;", "return y * 3;");
    let (elided, _) = p.agree(level);
    assert!(elided >= 2, "{elided}");
}

#[test]
fn length_accessor_edit_cannot_leave_a_v3_build_accepted() {
    if !z3_available() {
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod a;\nmod b;\nfn main() -> i32 { return 0; }\n",
        ),
        (
            "src/a.fc",
            "pub fn size(v: ref(Vec[i32])) -> usize { return (deref(v)).len; }\n",
        ),
        (
            "src/b.fc",
            "use a::size;
@requires((deref(v)).len > 0)
@ensures(result > 0)
pub fn caller(v: ref(Vec[i32])) -> usize { return size(v); }
",
        ),
    ]);
    let (_, first) = p.agree(VerifyLevel::V3);
    assert!(first.starts_with("--- main.c"), "{first}");
    p.edit("src/a.fc", "(deref(v)).len", "0");
    let (_, changed) = p.agree(VerifyLevel::V3);
    assert!(
        changed.starts_with("error:") && changed.contains("result > 0"),
        "{changed}"
    );
    p.edit("src/a.fc", "return 0;", "return (deref(v)).len;");
    assert_eq!(p.agree(VerifyLevel::V3).1, first);
}

#[test]
fn changing_the_store_postcondition_rechecks_the_original_index() {
    if !z3_available() {
        return;
    }
    let p = Project::new(&[
        (
            "src/main.fc",
            "mod buffer;\nfn main() -> i32 { return 0; }\n",
        ),
        (
            "src/buffer.fc",
            r#"
@ensures(result == 7)
@ensures(deref(p) == 1)
fn change(p: mref(usize)) -> i32 { deref(p) = 1; return 7; }
@requires(s.len == 2)
@ensures(at(s, 0) == 7)
pub fn put(s: slice(i32)) {
    let i: usize = 0;
    at(s, i) = change(addrm(i));
}
"#,
        ),
    ]);
    let (_, first) = p.agree(VerifyLevel::V3);
    assert!(first.starts_with("--- main.c"), "{first}");
    assert_eq!(p.agree(VerifyLevel::V3).1, first);
    p.edit("src/buffer.fc", "at(s, 0)", "at(s, 1)");
    let (_, changed) = p.agree(VerifyLevel::V3);
    assert!(
        changed.starts_with("error:") && changed.contains("at(s, 1)"),
        "{changed}"
    );
    p.edit("src/buffer.fc", "at(s, 1)", "at(s, 0)");
    assert_eq!(p.agree(VerifyLevel::V3).1, first);
}

#[test]
fn changing_slice_effects_invalidates_cached_c_and_verdict() {
    if !z3_available() {
        return;
    }
    for level in [VerifyLevel::V2, VerifyLevel::V3] {
        let p = Project::new(&[
            (
                "src/main.fc",
                "mod a;\nmod b;\nfn main() -> i32 { return 0; }\n",
            ),
            ("src/a.fc", "pub fn touch(s: slice(u8)) { discard(s); }\n"),
            (
                "src/b.fc",
                "use a::touch;
@requires(s.len > 0)
@requires(at(s, 0) == 7)
@ensures(result == 7)
pub fn caller(s: slice(u8)) -> i32 {
    touch(s);
    return cast(i32, at(s, 0));
}
",
            ),
        ]);
        let (_, original) = p.agree(level);
        assert!(original.starts_with("--- main.c"), "{original}");
        let write = "if s.len > 0 { at(s, 0) = 1; }";
        p.edit("src/a.fc", "discard(s);", write);
        let (_, changed) = p.agree(level);
        if level == VerifyLevel::V2 {
            assert!(
                changed.lines().any(|line| {
                    line.contains("\"function\": \"b__caller\"")
                        && line.contains("\"clause\": \"ensures\"")
                        && line.contains("\"runtime_check\": true")
                }),
                "{changed}"
            );
        } else {
            assert!(changed.starts_with("error:"), "{changed}");
        }
        p.edit("src/a.fc", write, "discard(s);");
        assert_eq!(p.agree(level).1, original);
    }
}

#[test]
fn builds_from_records_match_clean_builds_v2() {
    edits(VerifyLevel::V2, true);
}

#[test]
fn builds_from_records_match_clean_builds_v3() {
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    edits(VerifyLevel::V3, true);
}

#[test]
fn builds_without_a_header_from_records_match_clean_builds() {
    // Entry checks every caller proves are removed (#87) and refined
    // parameters are checked on entry only when the function's address
    // is taken: both read the rest of the program.
    if !z3_available() {
        eprintln!("skipping: z3 not on PATH");
        return;
    }
    edits(VerifyLevel::V2, false);
}

#[test]
fn a_records_only_build_needs_every_function_lowered() {
    // A program with a module that is never elided (a closure) and one
    // that is: the build still agrees, and the closure's module is built
    // whole every time.
    let p = project();
    p.agree(VerifyLevel::V1);
    let (elided, _) = p.agree(VerifyLevel::V1);
    assert_eq!(elided, 3, "c.fc holds a closure: never from its record");
}

/// `fastc daemon` (RFC 0015 phase 4): a `FASTC_DAEMON=1 fastc build` is
/// served by the project's daemon and writes what a fresh process
/// writes, after a cold build and after an edit.
#[cfg(unix)]
#[test]
fn builds_through_the_daemon_match_fresh_builds() {
    use std::process::{Command, Stdio};
    let fastc = env!("CARGO_BIN_EXE_fastc");
    let p = project();
    let root = p.dir.path();
    let xdg = tempfile::tempdir().unwrap();
    let outputs = |root: &std::path::Path| -> String {
        let mut text = String::new();
        for rel in ["build/main.c", "build/main.h", "build/assumptions.json"] {
            text.push_str(&std::fs::read_to_string(root.join(rel)).unwrap_or_default());
        }
        text
    };
    let build = |daemon: bool, xdg: &std::path::Path| {
        let out = Command::new(fastc)
            .args(["build", "--level", "V1"])
            .current_dir(root)
            .env("XDG_CACHE_HOME", xdg)
            .env("FASTC_DAEMON", if daemon { "1" } else { "0" })
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let daemon = Command::new(fastc)
        .arg("daemon")
        .current_dir(root)
        .env("XDG_CACHE_HOME", xdg.path())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sock = fastc::daemon::socket_path(root);
    for _ in 0..200 {
        if sock.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(sock.exists(), "the daemon did not start");

    // Compare the same checks in fresh processes and on the live socket.
    // A failing JSON check must leave the daemon ready for the repair.
    // Populate records, parse blanked bodies, then reuse that parse
    // before introducing a type error and restoring the original text.
    let checks = [false, false, false, true, false];
    for broken in checks {
        p.write("src/b.fc", B);
        if broken {
            p.edit("src/b.fc", "return x + 1;", "return false;");
        }
        let check = |mode: &str| {
            Command::new(fastc)
                .args(["check", "src/main.fc", "--output-format", "json"])
                .current_dir(root)
                .env("XDG_CACHE_HOME", xdg.path())
                .env("FASTC_DAEMON", mode)
                .output()
                .unwrap()
        };
        let served = check("1");
        let fresh = check("0");
        assert_eq!(served.status.success(), !broken);
        assert_eq!(served.status, fresh.status);
        assert_eq!(served.stdout, fresh.stdout);
        assert_eq!(served.stderr, fresh.stderr);
    }

    let mut served = Vec::new();
    for step in 0..2 {
        if step == 1 {
            p.edit("src/b.fc", "return x + 1;", "return x + 2;");
        }
        let log = build(true, xdg.path());
        served.push(outputs(root));
        assert!(log.contains("FastC compilation complete"), "{log}");
    }
    assert!(fastc::daemon::stop(root), "the daemon stops");
    let out = daemon.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        log.matches("fastc daemon: served").count(),
        checks.len() + served.len(),
        "{log}"
    );

    // The same two builds in fresh processes, from scratch.
    p.write("src/b.fc", B);
    for (step, expected) in served.iter().enumerate() {
        if step == 1 {
            p.edit("src/b.fc", "return x + 1;", "return x + 2;");
        }
        let _ = std::fs::remove_dir_all(root.join(".fastc"));
        let _ = std::fs::remove_dir_all(root.join("build"));
        let fresh = tempfile::tempdir().unwrap();
        build(false, fresh.path());
        assert_eq!(&outputs(root), expected, "step {step}");
    }
}
