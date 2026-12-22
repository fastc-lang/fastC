//! Building and running a program with the C backend and with the
//! Pancake backend, for the differential tests (#234).
//!
//! The Pancake toolchain is the standalone `pancake` compiler
//! (`FASTC_PANCAKE`, else `pancake` on `PATH`; `scripts/install-pancake.sh`
//! installs the pinned release). Without it the tests that need it skip,
//! unless `FASTC_REQUIRE_PANCAKE` is set (CI), when they fail.
#![allow(dead_code)] // each test file uses a different part of this

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fastc::P10Config;
use fastc::discharge::DischargeConfig;
use fastc::verify::{VerifyLevel, VerifyPolicy};

/// The `pancake` compiler, or `None` (and a note) when it is missing and
/// not required.
pub fn pancake(test: &str) -> Option<PathBuf> {
    match fastc::pancake::compiler_path() {
        Some(p) => Some(p),
        None if std::env::var_os("FASTC_REQUIRE_PANCAKE").is_some() => panic!(
            "{test}: FASTC_REQUIRE_PANCAKE is set but no `pancake` compiler was found \
             (set FASTC_PANCAKE, or run scripts/install-pancake.sh)"
        ),
        None => {
            eprintln!("{test}: skipped, no `pancake` compiler (FASTC_PANCAKE or PATH)");
            None
        }
    }
}

/// A C compiler for the host.
pub fn cc() -> String {
    std::env::var("CC").unwrap_or_else(|_| "cc".to_string())
}

/// Compile `src` with the C backend (V2, syntactic discharge only, as
/// `fastc compile` without `--prove`) into `dir/<name>_c`.
pub fn build_c(src: &str, filename: &str, dir: &Path, name: &str) -> PathBuf {
    let (c, _, _) = fastc::compile_with_policy(
        src,
        filename,
        P10Config::relaxed(),
        &DischargeConfig::default(),
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap_or_else(|e| panic!("{filename}: the C backend rejected it: {e:?}"));
    let c_path = dir.join(format!("{name}.c"));
    std::fs::write(&c_path, c).unwrap();
    fastc::runtime::write_next_to(&c_path).unwrap();
    let bin = dir.join(format!("{name}_c"));
    let out = Command::new(cc())
        .args(["-std=c11", "-O2", "-w"])
        .arg(&c_path)
        .arg("-o")
        .arg(&bin)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{filename}: cc failed on the C backend's output:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin
}

/// Lower `src` with the Pancake backend at `V2`.
pub fn lower_pancake(
    src: &str,
    filename: &str,
) -> Result<fastc::pancake::Output, fastc::diag::CompileError> {
    fastc::compile_pancake(src, filename, VerifyLevel::V2)
}

/// Compile Pancake backend output `out` into `dir/<name>_pnk` with the
/// `pancake` compiler (see [`pancake`]) and the C compiler.
pub fn link_pancake(out: &fastc::pancake::Output, dir: &Path, name: &str) -> PathBuf {
    let pnk = dir.join(format!("{name}.pnk"));
    std::fs::write(&pnk, &out.pancake).unwrap();
    std::fs::write(dir.join(format!("{name}_ffi.c")), &out.ffi_c).unwrap();
    let exe = fastc::build::link_pancake(&pnk, &cc(), &["-w"]).unwrap_or_else(|e| {
        panic!(
            "{}: the Pancake toolchain failed: {e}\n{}",
            pnk.display(),
            out.pancake
        )
    });
    let bin = dir.join(format!("{name}_pnk"));
    std::fs::rename(&exe, &bin).unwrap();
    bin
}

/// What a run did, as the differential tests compare it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub stdout: String,
    /// The exit code, or `None` when killed by a signal.
    pub code: Option<i32>,
    /// The signal (6, SIGABRT, is a trap or a failed contract).
    pub signal: Option<i32>,
    pub timed_out: bool,
}

impl Run {
    pub fn trapped(&self) -> bool {
        self.signal == Some(6)
    }
}

/// Run `bin` with `stdin`, for at most `limit`.
pub fn run(bin: &Path, stdin: &str, limit: Duration) -> Run {
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", bin.display()));
    let input = stdin.to_string();
    let mut pipe = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(input.as_bytes());
    });
    let mut stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut s);
        s
    });
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            timed_out = true;
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let _ = writer.join();
    let out = reader.join().unwrap();
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None;
    Run {
        stdout: String::from_utf8_lossy(&out).into_owned(),
        code: status.code(),
        signal,
        timed_out,
    }
}

/// `pk_show_<type>(x)` for every integer type, `bool` and (no value)
/// `void`: one line of output per value, the same from both backends. A
/// `u64` / `usize` prints as its two 32-bit halves (a conversion from them
/// to `i64` is not in VIR).
pub fn show_fns() -> String {
    let mut s = String::new();
    for n in [
        "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "usize",
    ] {
        if n == "u64" || n == "usize" {
            s.push_str(&format!(
                "fn pk_show_{n}(x: {n}) -> void {{\n    io::print_i64(cast(i64, cast(u32, x >> cast({n}, 32))));\n    io::put_char(32);\n    io::print_i64(cast(i64, cast(u32, x)));\n    io::put_char(10);\n}}\n"
            ));
        } else {
            s.push_str(&format!(
                "fn pk_show_{n}(x: {n}) -> void {{\n    io::print_i64(cast(i64, x));\n    io::put_char(10);\n}}\n"
            ));
        }
    }
    s.push_str(
        "fn pk_show_bool(b: bool) -> void {\n    if (b) {\n        io::print_i64(cast(i64, 1));\n    } else {\n        io::print_i64(cast(i64, 0));\n    }\n    io::put_char(10);\n}\n\
         fn pk_show_void() -> void {\n    io::put_char(118);\n    io::put_char(10);\n}\n",
    );
    s
}

/// A constant initializer for `v` of a type whose minimum is `min` (the
/// minimum of a signed type is written `(min + 1) - 1`).
pub fn const_init(v: i128, min: i128) -> String {
    if v == min && v < 0 {
        format!("{} - 1", v + 1)
    } else {
        v.to_string()
    }
}

/// A `main` that runs case `k` for each `k` it reads from stdin, until a
/// negative one; `cases[k]` is the case's statements. The cases go in
/// `pk_run_J` functions of 100 each.
pub fn dispatch_main(cases: &[String]) -> String {
    let mut runners = String::new();
    let mut dispatch = String::new();
    for (j, chunk) in cases.chunks(100).enumerate() {
        runners.push_str(&format!("fn pk_run_{j}(k: i32) -> void {{\n"));
        for (i, body) in chunk.iter().enumerate() {
            let k = j * 100 + i;
            runners.push_str(&format!("    if (k == {k}) {{\n{body}    }}\n"));
        }
        runners.push_str("}\n");
        dispatch.push_str(&format!(
            "        if ((k >= {}) && (k < {})) {{\n            pk_run_{j}(k);\n        }}\n",
            j * 100,
            (j + 1) * 100
        ));
    }
    format!(
        "{}\n{runners}\nfn main() -> i32 {{\n    let k: i32 = io::read_int();\n    while (k >= 0) {{\n{dispatch}        k = io::read_int();\n    }}\n    return 0;\n}}\n",
        show_fns()
    )
}
