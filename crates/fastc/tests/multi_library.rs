//! Several fastC libraries in one program (#307).
//!
//! `multi_library/css.fc` and `multi_library/html.fc` are compiled
//! separately with `--emit-header`, as two areas of one host would be.
//! Both use `Vec[i32]`, `Str` and `rand`, so both objects contain the same
//! prelude functions (`vec__push_i32`, ...) and runtime state
//! (`fc_rand_state`), and they share the private names `helper` and
//! `total`. Everything but each library's `pub fn`s is `static`, so they
//! link into one C host (which includes both headers) and one Rust host,
//! built and run under AddressSanitizer.
//!
//! The Rust host needs `rustc` and a compatible object format. Linux
//! builds also exercise AddressSanitizer where its runtime is available.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

const EXPECTED: &str = "css_sum=20 html_sum=511 css_len=10 html_len=9 weight=12 same_stream=1\n";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("multi_library")
        .join(name)
}

fn link_host(cc: &common::Cc, host: &Path, inputs: &[&Path], exe: &Path) {
    let dir = exe.parent().unwrap();
    let mut cmd = cc.command(host, &[dir]);
    cmd.current_dir(dir).args(inputs);
    if cc.is_msvc_like() {
        cmd.arg("/MD").arg(format!("/Fe{}", exe.display()));
    } else {
        cmd.args(asan()).arg("-o").arg(exe).arg("-lm");
    }
    run_ok(&mut cmd, &format!("{} {}", cc.name, host.display()));
}

fn asan() -> &'static [&'static str] {
    if cfg!(target_os = "linux") {
        &["-fsanitize=address", "-fno-omit-frame-pointer"]
    } else {
        &[]
    }
}

fn run_ok(cmd: &mut Command, what: &str) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(
        out.status.success(),
        "{what} failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// `fastc compile <lib>.fc -o <dir>/<lib>.c --emit-header`.
fn compile_library(lib: &str, dir: &Path) -> PathBuf {
    let c = dir.join(format!("{lib}.c"));
    run_ok(
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .arg("compile")
            .arg(fixture(&format!("{lib}.fc")))
            .arg("-o")
            .arg(&c)
            .arg("--emit-header"),
        &format!("fastc compile {lib}"),
    );
    assert!(dir.join(format!("{lib}.h")).exists());
    c
}

/// The path of `cc`'s `libasan.so`, if it has one (gcc does; clang's
/// runtime has another name).
fn gcc_libasan(cc: &str) -> Option<PathBuf> {
    let out = Command::new(cc)
        .arg("-print-file-name=libasan.so")
        .output()
        .ok()?;
    let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    (p.is_absolute() && p.exists()).then_some(p)
}

/// MSVC and clang-cl emit link-once string constants and inline CRT
/// definitions in COFF objects. These aren't fastC library exports.
fn msvc_runtime_symbol(name: &str) -> bool {
    name.starts_with("??_C@")
        || matches!(
            name.trim_start_matches('_'),
            "Avx2WmemEnabledWeakValue"
                | "local_stdio_printf_options"
                | "snprintf"
                | "sprintf"
                | "time"
                | "vsnprintf"
                | "vsnprintf_l"
                | "vsprintf"
                | "vsprintf_l"
        )
}

/// The global symbols an object defines, or `None` without a compatible nm.
fn defined_globals(obj: &Path) -> Option<Vec<String>> {
    let msvc = obj.extension().is_some_and(|ext| ext == "obj");
    let out = ["nm", "llvm-nm"].iter().find_map(|tool| {
        Command::new(tool)
            .args(["-g", "--defined-only", "-P"])
            .arg(obj)
            .output()
            .ok()
            .filter(|o| o.status.success())
    })?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split_whitespace().next())
            .filter(|s| !msvc || !msvc_runtime_symbol(s))
            .map(|s| s.trim_start_matches('_').to_string())
            .filter(|s| !s.starts_with("asan") && !s.starts_with("odr_asan"))
            .collect(),
    )
}

#[test]
fn two_libraries_link_into_a_c_host_and_a_rust_host() {
    let ccs = common::compilers();
    if ccs.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let css = compile_library("css", dir.path());
    let html = compile_library("html", dir.path());

    // The headers are the interfaces: no private or prelude function.
    let css_h = std::fs::read_to_string(dir.path().join("css.h")).unwrap();
    assert!(css_h.contains("int32_t css_sum(int32_t n);"), "{css_h}");
    assert!(css_h.contains("#ifndef FC_TYPE_CapRand"), "{css_h}");
    assert!(css_h.contains("FC_PRELUDE_ABI"), "{css_h}");
    for private in ["helper", "total", "vec__push", "Vec_i32"] {
        assert!(!css_h.contains(private), "{private} in css.h:\n{css_h}");
    }

    for cc in &ccs {
        let obj = |c: &Path| {
            let ext = if cc.is_msvc_like() { "obj" } else { "o" };
            let o = c.with_extension(format!("{}.{ext}", cc.name));
            let mut cmd = cc.command(c, &[dir.path()]);
            if cc.is_msvc_like() {
                // Match the dynamic CRT used by the default Rust MSVC target.
                cmd.args(["/MD", "/c"]).arg(format!("/Fo{}", o.display()));
            } else {
                cmd.args(asan()).arg("-c").arg("-o").arg(&o);
            }
            run_ok(&mut cmd, &format!("{} -c {}", cc.name, c.display()));
            o
        };
        let (css_o, html_o) = (obj(&css), obj(&html));
        if let (Some(a), Some(b)) = (defined_globals(&css_o), defined_globals(&html_o)) {
            let mut a = a;
            a.sort();
            assert_eq!(a, ["css_rule", "css_sum", "css_text_len"], "css.o exports");
            let shared: Vec<&String> = b.iter().filter(|s| a.contains(s)).collect();
            assert!(shared.is_empty(), "both objects define {shared:?}");
        }

        // A C host that includes both headers.
        let exe = common::exe_path(dir.path(), &format!("host_c_{}", cc.name));
        link_host(cc, &fixture("host.c"), &[&css_o, &html_o], &exe);
        assert_eq!(run_ok(&mut Command::new(&exe), "C host"), EXPECTED);

        // A Rust host, linking the same objects. rustc links with
        // `-nodefaultlibs`, so the sanitizer runtime is linked by name and
        // preloaded, which needs gcc's `libasan.so`.
        // (On Windows rustc's MSVC target does not link mingw objects.)
        if (cfg!(windows) && cfg!(target_env = "msvc") != cc.is_msvc_like())
            || Command::new("rustc").arg("--version").output().is_err()
        {
            eprintln!("skipping the Rust host: no rustc for this C compiler");
            continue;
        }
        let libasan = if asan().is_empty() {
            None
        } else {
            match gcc_libasan(&cc.name) {
                Some(p) => Some(p),
                None => {
                    eprintln!("skipping the Rust host for {}: no libasan.so", cc.name);
                    continue;
                }
            }
        };
        let rs_exe = common::exe_path(dir.path(), &format!("host_rs_{}", cc.name));
        let mut cmd = Command::new("rustc");
        cmd.args(["--edition", "2024", "-O"])
            .arg(fixture("host.rs"))
            .arg("-o")
            .arg(&rs_exe)
            .arg("-C")
            .arg(format!("link-arg={}", css_o.display()))
            .arg("-C")
            .arg(format!("link-arg={}", html_o.display()));
        if libasan.is_some() {
            cmd.arg("-C").arg("link-arg=-lasan");
        }
        if !cc.is_msvc_like() {
            cmd.arg("-C").arg(format!("linker={}", cc.name));
            cmd.arg("-C").arg("link-arg=-lm");
        }
        run_ok(&mut cmd, "rustc host.rs");
        let mut run = Command::new(&rs_exe);
        if let Some(lib) = &libasan {
            run.env("LD_PRELOAD", lib);
        }
        assert_eq!(run_ok(&mut run, "Rust host"), EXPECTED);
    }
}

/// Before #307 the second library's prelude functions collided with the
/// first's. Now even a library that defines nothing but the same
/// private function twice over (in a module and at the root) links
/// beside another: only `main` and root `pub fn`s are global.
#[test]
fn only_root_pub_functions_and_main_are_global() {
    let src = "mod m {\n    pub fn inner() -> i32 {\n        return 1;\n    }\n}\n\n\
               fn private_one() -> i32 {\n    return m::inner();\n}\n\n\
               pub fn api() -> i32 {\n    let v: Vec[i32] = vec::new(0);\n    \
               vec::push(addrm(v), private_one());\n    return cast(i32, vec::len(addr(v)));\n}\n";
    let c = fastc::compile(src, "lib.fc").unwrap();
    assert!(c.contains("\nint32_t api(void) {"), "{c}");
    assert!(c.contains("FC_INTERNAL int32_t private_one(void) {"), "{c}");
    assert!(c.contains("FC_INTERNAL int32_t m__inner(void) {"), "{c}");
    assert!(c.contains("FC_INTERNAL void vec__push_i32("), "{c}");
}

/// An enum with payloads (RFC 0011) in a library's interface: the header
/// defines it, its tag type and its payloads' types, so a C host that
/// includes it builds; the variant constructors are generated helpers,
/// `static` like the rest.
#[test]
fn data_enums_in_the_interface() {
    let ccs = common::compilers();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("shapes.fc");
    std::fs::write(
        &src,
        "struct Pt { x: i32, y: i32, }\n\
         enum Shape { Dot(Pt), Circle(i32), Empty, }\n\n\
         pub fn circle(r: i32) -> Shape {\n    return Shape_Circle(r);\n}\n\n\
         pub fn area(s: Shape) -> i32 {\n    match s {\n        \
         Shape_Dot(p) => { return p.x; }\n        \
         Shape_Circle(r) => { return (r * 3); }\n        \
         Shape_Empty => { return 0; }\n    }\n    return 0;\n}\n",
    )
    .unwrap();
    let c = dir.path().join("shapes.c");
    run_ok(
        Command::new(env!("CARGO_BIN_EXE_fastc"))
            .arg("compile")
            .arg(&src)
            .arg("-o")
            .arg(&c)
            .arg("--emit-header"),
        "fastc compile shapes",
    );
    let code = std::fs::read_to_string(&c).unwrap();
    assert!(code.contains("FC_INTERNAL Shape Shape_Circle("), "{code}");
    let h = std::fs::read_to_string(dir.path().join("shapes.h")).unwrap();
    assert!(
        !h.contains("Shape_Circle("),
        "constructor in the header:\n{h}"
    );
    if ccs.is_empty() {
        eprintln!("skipping the C host: no C compiler");
        return;
    }
    let host = dir.path().join("host.c");
    std::fs::write(
        &host,
        "#include \"shapes.h\"\n#include <stdio.h>\n\
         int main(void) {\n    Shape s = circle(4);\n    \
         printf(\"%d\\n\", (int)area(s));\n    return 0;\n}\n",
    )
    .unwrap();
    for cc in &ccs {
        let exe = common::exe_path(dir.path(), &format!("shapes_{}", cc.name));
        link_host(cc, &host, &[&c], &exe);
        assert_eq!(run_ok(&mut Command::new(&exe), "C host"), "12\n");
    }
}
