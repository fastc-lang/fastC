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
        let exe = common::exe_path(&dir.join("build"), "main");
        let split = run(&exe);
        assert_eq!(split.1.trim(), "units", "{}", cc.name);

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
        std::fs::write(dir.join("src/shapes.fc"), edited).unwrap();
        let out = build(dir, &cc, &[]);
        assert!(out.contains(&format!("1 of {n} unit(s)")), "{out}");
        let after = run(&exe);
        assert_eq!(after.0, split.0.map(|c| (c + 1) % 256), "{}", cc.name);

        // A release build compiles the single file, and drops the units.
        let out = build(dir, &cc, &["--release"]);
        assert!(!units.exists(), "{out}");
        assert_eq!(run(&exe).1, after.1);
    }
}
