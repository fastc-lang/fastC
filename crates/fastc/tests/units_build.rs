//! A dev build split into translation units (RFC 0015 phase 3): `fastc
//! build --cc` compiles one object per source file, caches objects by
//! content, recompiles only the units an edit changed, skips an
//! unnecessary link, and builds a program that behaves exactly like the
//! single C file compiled whole. Run with every C compiler of the host,
//! or those `FASTC_TEST_CC` names (CI runs it with `cl`, `clang-cl` and
//! mingw-w64 `gcc` on Windows), warnings as errors.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Cc, Flavor};

const MAIN: &str = r#"mod shapes;
mod text;

fn main() -> i32 {
    let a: i32 = shapes::area(3, 4);
    let b: i32 = shapes::grow(a);
    let n: i32 = text::count();
    // The program's arguments are runtime state, which every unit must
    // share: `cli` is in the prelude's unit, `main` in this one.
    let args: i32 = cli::count();
    io::println(cstr("units"));
    return (((a + b) + n) + (args * 10)) % 100;
}
"#;

const SHAPES: &str = r#"pub struct Box2 {
    w: i32,
    h: i32,
}

pub const LIMIT: i32 = 1000;

@requires(w >= 0)
@requires(w <= 1000)
@requires(h >= 0)
@requires(h <= 1000)
pub fn area(w: i32, h: i32) -> i32 {
    let b: Box2 = Box2 { w: w, h: h };
    return b.w * b.h;
}

@requires(x >= 0)
@requires(x <= LIMIT)
pub fn grow(x: i32) -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), x);
    let y: i32 = vec::get(addr(v), cast(usize, 0));
    vec::release(addrm(v));
    return y + 1;
}
"#;

const TEXT: &str = r#"pub fn count() -> i32 {
    let s: slice(u8) = bytes("hello");
    return cast(i32, s.len) + (shapes::LIMIT / 1000);
}
"#;

fn fastc() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fastc"))
}

/// The strict warning flags the other C tests use, as `--cflags`.
fn strict(cc: &Cc) -> String {
    match cc.flavor {
        Flavor::Gnu => "-std=c11 -Wall -Wpedantic -Werror".to_string(),
        Flavor::Msvc => {
            let off: Vec<String> = common::MSVC_OFF.iter().map(|w| format!("/wd{w}")).collect();
            format!("/W4 /WX {}", off.join(" "))
        }
        Flavor::ClangCl => "/W3 /WX -Wpedantic".to_string(),
    }
}

fn build(dir: &Path, cc: &Cc, extra: &[&str]) -> String {
    let out = Command::new(fastc())
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".xdg"))
        .env("HOME", dir.join(".xdg"))
        .args(["build", "--cc", "--compiler", &cc.name])
        .arg(format!("--cflags={}", strict(cc)))
        .args(extra)
        .output()
        .expect("run fastc");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "fastc build failed:\n{text}");
    text
}

/// The symbols `nm <flags>` lists for `file` with their type letters, or
/// `None` without `nm`.
fn symbols(file: &Path, flags: &[&str]) -> Option<Vec<(String, String)>> {
    let out = Command::new("nm")
        .args(flags)
        .arg("-P")
        .arg(file)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                Some((
                    it.next()?.trim_start_matches('_').to_string(),
                    it.next()?.to_string(),
                ))
            })
            .collect(),
    )
}

fn run(exe: &Path) -> (Option<i32>, String) {
    let out = Command::new(exe).output().expect("run program");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn units_build_like_the_single_file_and_recompile_what_changed() {
    for cc in common::compilers() {
        let tmp = tempfile::Builder::new()
            .prefix(&format!("fastc_units_{}_", cc.name))
            .tempdir()
            .unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("fastc.toml"),
            "[package]\nname = \"units\"\nversion = \"0.1.0\"\ntype = \"binary\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.fc"), MAIN).unwrap();
        std::fs::write(dir.join("src/shapes.fc"), SHAPES).unwrap();
        std::fs::write(dir.join("src/text.fc"), TEXT).unwrap();

        let out = build(dir, &cc, &[]);
        let units = dir.join("build/main.units");
        assert!(units.join("main_units.h").is_file(), "{out}");
        let n = std::fs::read_dir(&units)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
            .count();
        assert!(
            n >= 4,
            "a unit per source file, the prelude's and data: {n}"
        );
        assert!(
            out.contains(&format!("{n} of {n} unit(s)")),
            "a cold build compiles every unit:\n{out}"
        );
        // IEEE 754 floats with no contraction (RFC 0020), in every
        // unit's compile and in the link, as for the single file.
        let fp = match cc.flavor {
            Flavor::Gnu => "-ffp-contract=off",
            Flavor::Msvc | Flavor::ClangCl => "/fp:precise",
        };
        let commands: Vec<&str> = out
            .lines()
            .filter(|l| l.contains(" -c ") || l.contains(" /c ") || l.contains(" objects]"))
            .collect();
        assert_eq!(commands.len(), n + 1, "{out}");
        for c in &commands {
            assert!(c.contains(fp), "{}: no {fp} in `{c}`", cc.name);
        }

        // Cross-unit calls (main's unit calls `shapes::area`, the prelude's
        // `vec::push`): what the single file makes internal (#307) has
        // external linkage in the units.
        let single = std::fs::read_to_string(dir.join("build/main.c")).unwrap();
        assert!(single.contains("FC_INTERNAL int32_t shapes__area("));
        // Each unit declares the functions it defines and calls (#231);
        // the shared header has the types.
        let main_unit = std::fs::read_to_string(units.join("u_main.c")).unwrap();
        assert!(
            main_unit.contains("FC_UNIT_INTERNAL int32_t shapes__area("),
            "{main_unit}"
        );
        let header = std::fs::read_to_string(units.join("main_units.h")).unwrap();
        assert!(!header.contains("shapes__area("), "{header}");
        for e in std::fs::read_dir(&units).unwrap().flatten() {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            if e.path().extension().is_some_and(|x| x == "c" || x == "h")
                && e.file_name() != "fastc_runtime.h"
            {
                assert!(!text.contains("FC_INTERNAL "), "{}", e.path().display());
            }
        }

        let exe = common::exe_path(&dir.join("build"), "main");
        let split = run(&exe);
        assert_eq!(split.1.trim(), "units", "{}", cc.name);
        // Hidden visibility (ELF): the link makes them local, out of reach
        // of a shared library the program loads; `main` stays global.
        if cfg!(target_os = "linux")
            && let Some(all) = symbols(&exe, &["--defined-only"])
        {
            let kind = |name: &str| all.iter().find(|(s, _)| s == name).map(|(_, k)| k.clone());
            assert_eq!(kind("shapes__area").as_deref(), Some("t"), "{}", cc.name);
            assert_eq!(kind("main").as_deref(), Some("T"), "{}", cc.name);
        }

        // The single file, compiled whole, behaves the same.
        let whole = common::exe_path(dir, "whole");
        let build_dir = dir.join("build");
        cc.must_build(
            "single file",
            &build_dir.join("main.c"),
            &[&build_dir],
            &whole,
            &[],
        );
        assert_eq!(
            run(&whole),
            split,
            "{}: units and single file differ",
            cc.name
        );

        // Nothing changed: no compile, no link.
        let out = build(dir, &cc, &[]);
        assert!(out.contains(&format!("0 of {n} unit(s)")), "{out}");
        assert!(out.contains("Up to date"), "{out}");

        // A body edit recompiles its module's unit only.
        let edited = SHAPES.replace("return y + 1;", "return y + 2;");
        std::fs::write(dir.join("src/shapes.fc"), &edited).unwrap();
        let out = build(dir, &cc, &[]);
        assert!(out.contains(&format!("1 of {n} unit(s)")), "{out}");
        let after = run(&exe);
        assert_eq!(after.0, split.0.map(|c| (c + 1) % 256), "{}", cc.name);

        // A signature edit recompiles the units that define or call the
        // function (shapes and main), not the others; a new function only
        // its own module's unit (#231).
        let renamed = edited.replace(
            "@requires(x >= 0)\n@requires(x <= LIMIT)\npub fn grow(x: i32) -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), x);",
            "@requires(z >= 0)\n@requires(z <= LIMIT)\npub fn grow(z: i32) -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    vec::push(addrm(v), z);",
        );
        assert_ne!(renamed, edited);
        std::fs::write(dir.join("src/shapes.fc"), &renamed).unwrap();
        let out = build(dir, &cc, &[]);
        assert!(out.contains(&format!("2 of {n} unit(s)")), "{out}");
        let added = format!("{renamed}\npub fn unused(x: i32) -> i32 {{\n    return x;\n}}\n");
        std::fs::write(dir.join("src/shapes.fc"), &added).unwrap();
        let out = build(dir, &cc, &[]);
        assert!(out.contains(&format!("1 of {n} unit(s)")), "{out}");
        assert_eq!(run(&exe), after, "{}", cc.name);

        // A release build compiles the single file, and drops the units.
        // (At V2: this program is not proven at V3, the release default
        // since 2.0, #50.)
        let out = build(dir, &cc, &["--release", "--level", "V2"]);
        assert!(!units.exists(), "{out}");
        assert_eq!(run(&exe).1, after.1);
    }
}

/// A library's C is what a host links, where only its interface may have
/// external linkage (#307): its dev build is not split, and the object of
/// its C defines no global but its `pub fn`s.
#[test]
fn a_library_build_is_the_single_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("fastc.toml"),
        "[package]\nname = \"shapes\"\nversion = \"0.1.0\"\ntype = \"library\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/lib.fc"),
        format!("mod text;\n\n{SHAPES}\npub fn total() -> i32 {{\n    return text::count();\n}}\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("src/text.fc"),
        TEXT.replace("shapes::LIMIT", "1000"),
    )
    .unwrap();
    let out = Command::new(fastc())
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join(".xdg"))
        .env("HOME", dir.join(".xdg"))
        .arg("build")
        .output()
        .expect("run fastc");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(!dir.join("build/lib.units").exists(), "{text}");
    let c = dir.join("build/lib.c");
    assert!(
        std::fs::read_to_string(&c)
            .unwrap()
            .contains("FC_INTERNAL int32_t text__count("),
        "{text}"
    );
    for cc in common::compilers()
        .into_iter()
        .filter(|cc| cc.flavor == Flavor::Gnu)
    {
        let obj = dir.join(format!("lib_{}.o", cc.name));
        let out = cc.compile_object(&c, &[&dir.join("build")], &obj);
        assert!(out.status.success(), "{}: {out:?}", cc.name);
        let Some(globals) = symbols(&obj, &["-g", "--defined-only"]) else {
            continue;
        };
        let mut globals: Vec<String> = globals.into_iter().map(|(s, _)| s).collect();
        globals.sort();
        assert_eq!(globals, ["area", "grow", "total"], "{}", cc.name);
    }
}

/// A program with floats gets the floating-point checks inserted at the
/// top of its C; the units are cut from the same text, so they must be
/// cut after the insertion too (before, every unit of such a program was
/// cut at the wrong offsets and did not compile).
#[test]
fn units_build_a_program_with_floats() {
    for cc in common::compilers() {
        let tmp = tempfile::Builder::new()
            .prefix(&format!("fastc_units_float_{}_", cc.name))
            .tempdir()
            .unwrap();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("fastc.toml"),
            "[package]\nname = \"floats\"\nversion = \"0.1.0\"\ntype = \"binary\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/main.fc"),
            "mod geom;\n\nfn main() -> i32 {\n    return cast(i32, geom::half(9.0));\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/geom.fc"),
            "pub fn half(x: f64ieee) -> f64ieee {\n    return x / 2.0;\n}\n",
        )
        .unwrap();
        let out = build(dir, &cc, &[]);
        assert!(dir.join("build/main.units").is_dir(), "{out}");
        let exe = common::exe_path(&dir.join("build"), "main");
        assert_eq!(run(&exe).0, Some(4), "{}", cc.name);
    }
}
