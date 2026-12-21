//! Audit of the reserved C names (#57, #227) against the headers the
//! generated C actually sees, on whatever platform the test runs.
//!
//! The renamer in `fastc::c_names` keeps fastC names as they are in C
//! unless a table says the C side owns them. Those tables are only as good
//! as the headers they were made from, and the runtime grew includes
//! (`fcntl.h`, `unistd.h`, `dirent.h`, `spawn.h`, `sys/socket.h`, ...)
//! after they were made: a user function named `open` broke the C (#227).
//! This test regenerates the question instead of trusting the tables:
//!
//! 1. Preprocess the runtime header (and `math.h`, whose functions the
//!    compilers know as builtins) with each C compiler, and collect every
//!    identifier of every header file the preprocessor opened, plus the
//!    predefined macros.
//! 2. Write one C file that uses each candidate the way generated code
//!    would, after the renamer: as a file-scope function and struct tag
//!    ([`c_global_name`]), a local ([`c_local_name`]) and a struct field
//!    ([`c_field_name`]). Types no header uses make any clash with a
//!    header declaration an error.
//! 3. Compile it (warnings as errors, as `accepted_emits_valid_c` does,
//!    and in the compiler's default mode, where e.g. `unix` is a macro, as
//!    `fastc build --cc` does). Every error line names a candidate the
//!    renamer lets through but the C side owns; each is confirmed on its
//!    own, and the test fails listing them.
//!
//! Runs with every compiler `tests/common` finds (gcc and clang on Linux,
//! Apple clang on macOS, MSVC `cl`, `clang-cl` and mingw `gcc` on Windows
//! via `FASTC_TEST_CC`). `FASTC_C_NAMES_AUDIT_CC` adds one GNU-style
//! command line, e.g. `zig cc -target x86_64-windows-gnu` or `zig cc
//! -target aarch64-macos`, to audit another platform's headers from this
//! host; the missing names are printed one per line, ready for the tables.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use common::Flavor;
use fastc::c_names::{c_field_name, c_global_name, c_local_name};

/// A compiler to audit with: a command line and its flavor.
struct Audit {
    label: String,
    argv: Vec<String>,
    flavor: Flavor,
    /// clang stops after 20 errors unless told otherwise; gcc doesn't.
    clang: bool,
}

impl Audit {
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.argv[0]);
        cmd.args(&self.argv[1..]);
        cmd
    }

    fn msvc_like(&self) -> bool {
        self.flavor != Flavor::Gnu
    }
}

fn is_clang(argv: &[String], flavor: Flavor) -> bool {
    flavor == Flavor::Gnu
        && Command::new(&argv[0])
            .args(&argv[1..])
            .arg("--version")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("clang"))
}

fn audits() -> Vec<Audit> {
    let mut out: Vec<Audit> = common::compilers()
        .into_iter()
        .map(|cc| {
            let argv = vec![cc.name.clone()];
            Audit {
                label: cc.name.clone(),
                clang: is_clang(&argv, cc.flavor),
                argv,
                flavor: cc.flavor,
            }
        })
        .collect();
    if let Ok(line) = std::env::var("FASTC_C_NAMES_AUDIT_CC") {
        let argv: Vec<String> = line.split_whitespace().map(String::from).collect();
        if !argv.is_empty() {
            out.push(Audit {
                label: line.clone(),
                clang: is_clang(&argv, Flavor::Gnu),
                argv,
                flavor: Flavor::Gnu,
            });
        }
    }
    out
}

/// What generated C starts with (see `emit`), plus `math.h` for
/// candidate gathering only: its functions are compiler builtins even
/// where it is not included.
const PRELUDE: &str = "#include \"fastc_runtime.h\"\n#include <stdint.h>\n#include <stddef.h>\n#include <stdbool.h>\n";

fn identifiers(text: &str, out: &mut BTreeSet<String>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            // A suffix of a number (`10UL`) is not an identifier.
            if start == 0 || !bytes[start - 1].is_ascii_digit() {
                out.insert(text[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
}

/// The file a preprocessor line marker names: `# 1 "/usr/include/x.h"`
/// (GNU) or `#line 1 "C:\\...\\x.h"` (MSVC).
fn marker_file(line: &str) -> Option<PathBuf> {
    let rest = line.strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("line").unwrap_or(rest).trim_start();
    if !rest.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let open = rest.find('"')?;
    let close = rest.rfind('"')?;
    if close <= open {
        return None;
    }
    let name = rest[open + 1..close].replace("\\\\", "\\");
    (!name.starts_with('<')).then(|| PathBuf::from(name))
}

/// Every identifier the preprocessor sees for `PRELUDE` + `math.h`: the
/// raw text of every header it opens (so macro names count), its output,
/// and (GNU) the defined macros in strict and default mode.
fn candidates(audit: &Audit, dir: &Path) -> BTreeSet<String> {
    let probe = dir.join("probe.c");
    std::fs::write(&probe, format!("{PRELUDE}#include <math.h>\n")).unwrap();
    let mut runs: Vec<Vec<String>> = Vec::new();
    if audit.msvc_like() {
        runs.push(
            ["/nologo", "/std:c11", "/E"]
                .iter()
                .map(|s| s.to_string())
                .chain([format!("/I{}", dir.display()), probe.display().to_string()])
                .collect(),
        );
    } else {
        let inc = ["-I".to_string(), dir.display().to_string()];
        let file = probe.display().to_string();
        for mode in [&["-std=c11"][..], &[][..]] {
            for extra in [&["-E"][..], &["-E", "-dM"][..]] {
                runs.push(
                    mode.iter()
                        .chain(extra)
                        .map(|s| s.to_string())
                        .chain(inc.iter().cloned())
                        .chain([file.clone()])
                        .collect(),
                );
            }
        }
    }
    let mut ids = BTreeSet::new();
    let mut files = BTreeSet::new();
    for args in runs {
        let out = audit
            .command()
            .args(&args)
            .current_dir(dir)
            .output()
            .expect("run the preprocessor");
        assert!(
            out.status.success(),
            "{} {:?} failed:\n{}",
            audit.label,
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if line.starts_with('#') {
                if let Some(f) = marker_file(line) {
                    files.insert(f);
                }
                if let Some(def) = line.strip_prefix("#define ") {
                    identifiers(def.split(['(', ' ']).next().unwrap_or(""), &mut ids);
                }
            } else {
                identifiers(line, &mut ids);
            }
        }
    }
    for f in &files {
        let path = if f.is_relative() {
            dir.join(f)
        } else {
            f.clone()
        };
        if let Ok(bytes) = std::fs::read(&path) {
            identifiers(&String::from_utf8_lossy(&bytes), &mut ids);
        }
    }
    ids
}

/// The audit C for `names`, and which candidate each line tests.
fn audit_c(names: &[String]) -> (String, BTreeMap<usize, String>) {
    let mut c = String::from(PRELUDE);
    c.push_str("struct fc_audit_t { int32_t fc_v; };\n");
    let mut lines = BTreeMap::new();
    let mut push = |c: &mut String, name: &str, text: String| {
        lines.insert(c.lines().count() + 1, name.to_string());
        c.push_str(&text);
        c.push('\n');
    };
    for n in names {
        let g = c_global_name(n);
        if g == *n {
            push(
                &mut c,
                n,
                format!("struct fc_audit_t {g}(struct fc_audit_t fc_a) {{ return fc_a; }}"),
            );
            push(
                &mut c,
                n,
                format!("struct {g} {{ struct fc_audit_t fc_v; }};"),
            );
        }
    }
    c.push_str("int32_t fc_audit_locals(void) {\n    int32_t fc_sum = 0;\n");
    for n in names {
        let l = c_local_name(n);
        if l == *n {
            push(
                &mut c,
                n,
                format!("    {{ int32_t {l} = 1; fc_sum += {l}; }}"),
            );
        }
    }
    c.push_str("    return fc_sum;\n}\n");
    // One struct per field: a macro could turn two names into one member.
    for (i, n) in names.iter().enumerate() {
        let f = c_field_name(n);
        if f == *n {
            push(
                &mut c,
                n,
                format!("struct fc_audit_f{i} {{ int32_t fc_first; int32_t {f}; }};"),
            );
        }
    }
    (c, lines)
}

/// Compile `c`; the candidates named by error lines, and the raw output.
fn compile(
    audit: &Audit,
    dir: &Path,
    c: &str,
    lines: &BTreeMap<usize, String>,
    strict: bool,
) -> (BTreeSet<String>, String) {
    let file = dir.join("audit.c");
    std::fs::write(&file, c).unwrap();
    let mut cmd = audit.command();
    if audit.msvc_like() {
        // `accepted_emits_valid_c`'s flags, plus C4459 off: a local may
        // shadow a library function (only macros and keywords can't).
        cmd.args([
            "/nologo", "/std:c11", "/c", "/W4", "/WX", "/wd4100", "/wd4702", "/wd4459",
        ]);
        if audit.flavor == Flavor::ClangCl {
            cmd.arg("/clang:-ferror-limit=0");
        }
        cmd.arg(format!("/I{}", dir.display()))
            .arg(format!("/Fo{}", dir.join("audit.obj").display()));
    } else {
        if strict {
            cmd.args(["-std=c11", "-Wall", "-Wpedantic", "-Werror"]);
        }
        if audit.clang {
            cmd.arg("-ferror-limit=0");
        }
        cmd.arg("-I")
            .arg(dir)
            .arg("-c")
            .arg("-o")
            .arg(dir.join("audit.o"));
    }
    let out = cmd
        .arg(&file)
        .env("LC_ALL", "C")
        .current_dir(dir)
        .output()
        .expect("run the C compiler");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut bad = BTreeSet::new();
    for l in text.lines() {
        // `audit.c:12:3: error` (GNU) or `audit.c(12): error` (MSVC), and
        // GNU's `audit.c:12:3: note: in expansion of macro` for an error
        // inside the macro's definition.
        for (at, _) in l.match_indices("audit.c") {
            let after = &l[at + "audit.c".len()..];
            let Some(after) = after.strip_prefix(':').or_else(|| after.strip_prefix('(')) else {
                continue;
            };
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<usize>()
                && let Some(name) = lines.get(&n)
            {
                bad.insert(name.clone());
            }
        }
    }
    if bad.is_empty() && !out.status.success() {
        bad.insert(String::new()); // failed without a candidate line
    }
    (bad, text)
}

/// The candidates whose C clashes, each confirmed on its own when there
/// are few (an error can cascade onto the next line).
fn missing(audit: &Audit, dir: &Path, names: &[String], strict: bool) -> Vec<String> {
    let mut left: Vec<String> = names.to_vec();
    let mut suspects = BTreeSet::new();
    // MSVC stops after 100 errors: drop what failed and go again.
    for _ in 0..200 {
        let (c, lines) = audit_c(&left);
        let (bad, text) = compile(audit, dir, &c, &lines, strict);
        if bad.is_empty() {
            break;
        }
        assert!(
            !bad.contains(""),
            "{} rejected the audit C without naming a line:\n{}",
            audit.label,
            text.lines().take(40).collect::<Vec<_>>().join("\n")
        );
        left.retain(|n| !bad.contains(n));
        suspects.extend(bad);
    }
    // Confirming is a compile per name: only worth it for a short list
    // (the normal failure, one new header name), not a stale table.
    if suspects.len() > 40 {
        return suspects.into_iter().collect();
    }
    suspects
        .into_iter()
        .filter(|n| {
            let (c, lines) = audit_c(std::slice::from_ref(n));
            !compile(audit, dir, &c, &lines, strict).0.is_empty()
        })
        .collect()
}

#[test]
fn every_header_name_the_renamer_lets_through_compiles() {
    let audits = audits();
    if audits.is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let mut report = Vec::new();
    for audit in &audits {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fastc::runtime::write_next_to(&dir.join("probe.c")).unwrap();
        // The emitter renames the user's `main` itself (`fc_user_main`).
        let names: Vec<String> = candidates(audit, dir)
            .into_iter()
            .filter(|n| n != "main")
            .collect();
        assert!(
            names.iter().any(|n| n == "printf"),
            "{}: no candidates found",
            audit.label
        );
        let modes: &[bool] = if audit.msvc_like() {
            &[true]
        } else {
            &[true, false]
        };
        let mut bad = BTreeSet::new();
        for &strict in modes {
            bad.extend(missing(audit, dir, &names, strict));
        }
        if !bad.is_empty() {
            report.push(format!(
                "{} ({} candidates): {} name(s) clash in the C but are not renamed:\n{}",
                audit.label,
                names.len(),
                bad.len(),
                bad.into_iter().collect::<Vec<_>>().join("\n")
            ));
        }
    }
    assert!(report.is_empty(), "{}", report.join("\n\n"));
}
