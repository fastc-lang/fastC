//! C compilers for the integration tests that build and run generated C.
//!
//! By default these are the compilers installed on the host: `cc` and
//! `clang` on Unix; MSVC's `cl`, `clang-cl`, `clang` and mingw-w64 `gcc`
//! on Windows. `FASTC_TEST_CC` (a comma-separated list such as
//! `cl,clang-cl`) names them explicitly instead, so CI can run the same
//! tests once per Windows toolchain.
//!
//! Every compile is warnings-as-errors. GNU-style drivers get
//! `-std=c11 -Wall -Wpedantic -Werror`. MSVC gets `/std:c11 /W4 /WX` minus
//! [`MSVC_OFF`], the /W4 warnings that `-Wall` has no counterpart for;
//! clang-cl gets `/W3 /WX` (its `-Wall`) and `-Wpedantic`.
#![allow(dead_code)] // each test file uses a different part of this

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// MSVC /W4 warnings turned off, each one that gcc and clang's `-Wall`
/// do not enable either (the generated C is held to `-Wall -Wpedantic`):
/// unreferenced parameters (C4100), constant conditions (C4127),
/// implicit narrowing and sign conversions (C4244, C4245, C4267),
/// signed/unsigned comparisons (C4018, C4389), shadowing (C4456-C4459)
/// and unreachable code (C4702).
pub const MSVC_OFF: &[&str] = &[
    "4100", "4127", "4244", "4245", "4267", "4018", "4389", "4456", "4457", "4458", "4459", "4702",
];

/// How a compiler driver takes its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// `cc`, `gcc`, `clang`.
    Gnu,
    /// MSVC `cl`.
    Msvc,
    /// `clang-cl`: MSVC's command line, clang's warnings.
    ClangCl,
}

/// One C compiler.
#[derive(Debug, Clone)]
pub struct Cc {
    /// The command, e.g. `cc` or `cl`; also used in file names and
    /// messages.
    pub name: String,
    pub flavor: Flavor,
}

impl Cc {
    pub fn new(name: &str) -> Self {
        let flavor = match name {
            "cl" => Flavor::Msvc,
            "clang-cl" => Flavor::ClangCl,
            _ => Flavor::Gnu,
        };
        Cc {
            name: name.to_string(),
            flavor,
        }
    }

    /// True for `cl` and `clang-cl`.
    pub fn is_msvc_like(&self) -> bool {
        self.flavor != Flavor::Gnu
    }

    /// The compile command with the strict flags, `-I` for each of
    /// `includes`, and `c_file`.
    fn command(&self, c_file: &Path, includes: &[&Path]) -> Command {
        let mut cmd = Command::new(&self.name);
        match self.flavor {
            Flavor::Gnu => {
                cmd.args(["-std=c11", "-Wall", "-Wpedantic", "-Werror"]);
                for dir in includes {
                    cmd.arg("-I").arg(dir);
                }
            }
            Flavor::Msvc | Flavor::ClangCl => {
                cmd.args(["/nologo", "/std:c11", "/utf-8", "/WX"]);
                if self.flavor == Flavor::Msvc {
                    cmd.arg("/W4");
                    // `FASTC_TEST_MSVC_OFF` (comma-separated) replaces the
                    // list, to see what /W4 reports without it.
                    let off: Vec<String> = match std::env::var("FASTC_TEST_MSVC_OFF") {
                        Ok(list) => list
                            .split(',')
                            .map(str::trim)
                            .filter(|w| !w.is_empty())
                            .map(String::from)
                            .collect(),
                        Err(_) => MSVC_OFF.iter().map(|w| w.to_string()).collect(),
                    };
                    for w in off {
                        cmd.arg(format!("/wd{w}"));
                    }
                } else {
                    cmd.args(["/W3", "-Wpedantic"]);
                }
                for dir in includes {
                    cmd.arg(format!("/I{}", dir.display()));
                }
            }
        }
        cmd.arg(c_file);
        cmd
    }

    /// Compile `c_file` to the object file `obj` (no link).
    pub fn compile_object(&self, c_file: &Path, includes: &[&Path], obj: &Path) -> Output {
        let mut cmd = self.command(c_file, includes);
        if self.is_msvc_like() {
            cmd.arg("/c").arg(format!("/Fo{}", obj.display()));
        } else {
            cmd.arg("-c").arg("-o").arg(obj);
        }
        cmd.output().expect("run C compiler")
    }

    /// Build the executable `exe` from `c_file`, plus any `extra` flags.
    /// These are GNU-style; for `cl` / `clang-cl` only `-O2` is passed on
    /// (as `/O2`), the rest (such as sanitizers) are dropped.
    pub fn build_exe(
        &self,
        c_file: &Path,
        includes: &[&Path],
        exe: &Path,
        extra: &[&str],
    ) -> Output {
        let mut cmd = self.command(c_file, includes);
        if self.is_msvc_like() {
            if extra.contains(&"-O2") {
                cmd.arg("/O2");
            }
            let obj = exe.with_extension("obj");
            cmd.arg(format!("/Fo{}", obj.display()))
                .arg(format!("/Fe{}", exe.display()));
        } else {
            cmd.args(extra).arg("-o").arg(exe);
            if cfg!(windows) {
                // mingw ignores the runtime's `#pragma comment(lib)`.
                cmd.arg("-lws2_32");
            }
        }
        cmd.output().expect("run C compiler")
    }

    /// [`Cc::build_exe`], panicking with the compiler's output on failure.
    pub fn must_build(
        &self,
        label: &str,
        c_file: &Path,
        includes: &[&Path],
        exe: &Path,
        extra: &[&str],
    ) {
        let out = self.build_exe(c_file, includes, exe, extra);
        assert!(
            out.status.success(),
            "{} failed for {label}:\n{}{}",
            self.name,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn runs(name: &str) -> bool {
    // `cl` prints its banner and exits non-zero without input files, and
    // knows no `--version`: being able to start it is enough.
    let probe = if name == "cl" { "/?" } else { "--version" };
    Command::new(name)
        .arg(probe)
        .output()
        .is_ok_and(|o| name == "cl" || o.status.success())
}

/// The C compilers to test with: `FASTC_TEST_CC` when set, else the
/// host's installed ones (`cc`, then `clang` if present, on Unix).
/// Compilers that are aliases of one another (`cc` and `gcc` on Linux,
/// `cc` and `clang` on macOS) are kept once, by `--version` banner.
pub fn compilers() -> Vec<Cc> {
    if let Ok(list) = std::env::var("FASTC_TEST_CC") {
        let named: Vec<Cc> = list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Cc::new)
            .collect();
        for cc in &named {
            assert!(
                runs(&cc.name),
                "FASTC_TEST_CC names `{}`, which doesn't run",
                cc.name
            );
        }
        return named;
    }
    let candidates: &[&str] = if cfg!(windows) {
        &["cl", "clang-cl", "clang", "gcc"]
    } else {
        &["cc", "gcc", "clang"]
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for name in candidates {
        if !runs(name) {
            continue;
        }
        let banner = Command::new(name)
            .arg("--version")
            .output()
            .map(|o| {
                let b = String::from_utf8_lossy(&o.stdout).into_owned();
                // Drop the program name (`cc (Ubuntu ...)` vs `gcc (Ubuntu ...)`).
                b.split_once(' ')
                    .map_or(String::new(), |(_, rest)| rest.to_string())
            })
            .unwrap_or_default();
        if banner.is_empty() || seen.insert(banner) {
            out.push(Cc::new(name));
        }
    }
    out
}

/// `dir/stem`, with `.exe` on Windows.
pub fn exe_path(dir: &Path, stem: &str) -> PathBuf {
    if cfg!(windows) {
        dir.join(format!("{stem}.exe"))
    } else {
        dir.join(stem)
    }
}

/// The repository root.
pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// The exit status a runtime trap gives: SIGABRT on Unix (no exit code),
/// exit code 3 on Windows (the code `abort()` uses there; see `fc_trap`).
pub fn is_trap(status: &std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal() == Some(6)
    }
    #[cfg(not(unix))]
    {
        status.code() == Some(3)
    }
}
