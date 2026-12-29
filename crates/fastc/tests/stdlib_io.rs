//! End-to-end tests for the prelude's file, directory, standard-stream
//! and process APIs: `mod fs` (whole-file I/O, directories, `stat`;
//! fastC#66, #67), the stdin / stderr additions to `mod io` (#73) and
//! `mod proc` (#68).
//!
//! Each test compiles a fastC program, builds the generated C with every
//! C compiler `tests/common` finds (`cc` and `clang` on Unix; MSVC,
//! clang-cl, ... on Windows), warnings as errors, and runs every binary
//! in its own fresh working directory (with the given stdin), checking
//! stdout, stderr and the exit status. Other tests
//! check that the capability is required (a compile error without it),
//! that `caps.json` reports it, and that the programs cross-build with
//! `zig cc` for wasm32-wasi, aarch64-macos and x86_64-linux-musl. The
//! last group runs `examples/fs_cap_demo.fc`, `dir_walk_demo.fc`,
//! `grep_lite.fc` and `proc_demo.fc` through `fastc run`.
//!
//! Since 1.4 these run on Windows too. There the process tests spawn a
//! small C helper instead of `true`, `sh` and `echo`, file permission
//! bits are not tested, and a symlink's size reads as 0.

mod common;

use common::{compilers, exe_path, workspace_root};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Create the symlink `link` -> `target` (a directory when `dir`).
/// False on Windows when the account may not create symlinks.
fn symlink(target: &str, link: &Path, dir: bool) -> bool {
    #[cfg(unix)]
    {
        let _ = dir;
        std::os::unix::fs::symlink(target, link).unwrap();
        true
    }
    #[cfg(windows)]
    {
        let made = if dir {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        };
        match made {
            Ok(()) => true,
            Err(e) => {
                eprintln!("skipping: can't create symlinks here ({e})");
                false
            }
        }
    }
}

/// Compile `src` to C in `dir`, returning the C path. Panics with the
/// diagnostics if fastc rejects it.
fn fastc_to_c(dir: &Path, src: &str) -> PathBuf {
    let fc = dir.join("main.fc");
    let c = dir.join("main.c");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(&c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "fastc compile failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    c
}

fn run_in(bin: &Path, cwd: &Path, stdin: &[u8]) -> Output {
    let mut child = Command::new(bin)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn test binary");
    {
        let mut pipe = child.stdin.take().expect("stdin");
        // The program may exit without reading everything.
        let _ = pipe.write_all(stdin);
    }
    child.wait_with_output().expect("wait")
}

/// One run of the program: its output and the directory it ran in.
struct Run {
    cc: String,
    out: Output,
    cwd: PathBuf,
}

impl Run {
    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.out.stdout).into_owned()
    }
    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.out.stderr).into_owned()
    }
}

/// Build `src` with every compiler and run each binary in a fresh
/// working directory prepared by `setup`, feeding it `stdin`.
fn build_and_run(
    label: &str,
    src: &str,
    stdin: &[u8],
    setup: impl Fn(&Path),
) -> (tempfile::TempDir, Vec<Run>) {
    let tmp = tempfile::Builder::new()
        .prefix(&format!("fastc_io_{label}_"))
        .tempdir()
        .unwrap();
    let c = fastc_to_c(tmp.path(), src);
    let runtime = workspace_root().join("runtime");
    let runs = compilers()
        .into_iter()
        .map(|cc| {
            let bin = exe_path(tmp.path(), &format!("main_{}", cc.name));
            cc.must_build(label, &c, &[&runtime], &bin, &[]);
            let cwd = tmp.path().join(format!("work_{}", cc.name));
            std::fs::create_dir(&cwd).unwrap();
            setup(&cwd);
            let out = run_in(&bin, &cwd, stdin);
            Run {
                cc: cc.name,
                out,
                cwd,
            }
        })
        .collect();
    (tmp, runs)
}

fn assert_success(label: &str, r: &Run) {
    assert!(
        r.out.status.success(),
        "{label} ({}) exited with {:?}\nstdout:\n{}\nstderr:\n{}",
        r.cc,
        r.out.status,
        r.stdout(),
        r.stderr()
    );
}

fn assert_lines(label: &str, r: &Run, expected: &[&str]) {
    assert_success(label, r);
    let out = r.stdout();
    let got: Vec<&str> = out.lines().collect();
    assert_eq!(got, expected, "{label} ({}): stdout mismatch", r.cc);
}

#[cfg(unix)]
fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
}

/// Helpers shared by the programs below.
const HELPERS: &str = r#"
fn s(c: raw(u8)) -> Str {
    return str::from_cstr(c);
}

fn fs_err(label: raw(u8)) -> void {
    let t1: Str = s(label);
    io::print_str(addr(t1));
    let t2: Str = s(cstr(": "));
    io::print_str(addr(t2));
    io::println(fs::error_message(fs::last_error()));
}

fn show_bool(label: raw(u8), b: bool) -> void {
    let t3: Str = s(label);
    io::print_str(addr(t3));
    if (b) {
        io::println(cstr(" true"));
    } else {
        io::println(cstr(" false"));
    }
}
"#;

// ---------------------------------------------------------------- fs

const WHOLE_FILE: &str = r#"
fn write_then_read(rd: ref(CapFsRead), wr: ref(CapFsWrite)) -> void {
    let p: Str = s(cstr("note.txt"));
    let body: Str = s(cstr("hello\nworld\n"));
    show_bool(cstr("write"), fs::write_str(wr, addr(p), addr(body)));
    show_bool(cstr("append"), fs::append_str(wr, addr(p), addr(body)));
    if let t = unwrap_checked(fs::read_to_str(rd, addr(p))) {
        io::print_str(addr(t));
        io::print_i64(cast(i64, str::byte_count(addr(t))));
        io::put_char(10);
    }
    // write_str truncates.
    let short: Str = s(cstr("x"));
    discard(fs::write_str(wr, addr(p), addr(short)));
    if let b = unwrap_checked(fs::read_bytes(rd, addr(p))) {
        io::print_i64(cast(i64, b.len));
        io::put_char(10);
    }
    let empty_path: Str = s(cstr("empty.txt"));
    let nothing: Str = str::make();
    discard(fs::write_str(wr, addr(empty_path), addr(nothing)));
    if let e = unwrap_checked(fs::read_to_str(rd, addr(empty_path))) {
        io::print_i64(cast(i64, str::byte_count(addr(e))));
        io::put_char(10);
    }
    show_bool(cstr("ok after success"), (fs::last_error() == FsError_Ok));
}

fn failures(rd: ref(CapFsRead), wr: ref(CapFsWrite)) -> void {
    let missing: Str = s(cstr("missing.txt"));
    if let m = unwrap_checked(fs::read_bytes(rd, addr(missing))) {
        io::println(cstr("unexpected"));
    } else {
        fs_err(cstr("missing"));
    }
    show_bool(cstr("not found"), (fs::last_error() == FsError_NotFound));
    let big: Str = s(cstr("big.txt"));
    if let b = unwrap_checked(fs::read_bytes_max(rd, addr(big), cast(usize, 9))) {
        io::println(cstr("unexpected"));
    } else {
        fs_err(cstr("limit 9"));
    }
    if let b2 = unwrap_checked(fs::read_bytes_max(rd, addr(big), cast(usize, 10))) {
        io::print_i64(cast(i64, b2.len));
        io::put_char(10);
    }
    let dir: Str = s(cstr("."));
    if let d = unwrap_checked(fs::read_to_str(rd, addr(dir))) {
        io::println(cstr("unexpected"));
    } else {
        fs_err(cstr("dir"));
    }
    let bad: Str = s(cstr("a"));
    str::push_byte(addrm(bad), cast(u8, 0));
    str::push_byte(addrm(bad), cast(u8, 98));
    show_bool(cstr("nul write"), fs::write_str(wr, addr(bad), addr(dir)));
    fs_err(cstr("nul"));
    let nested: Str = s(cstr("no/such/dir/f.txt"));
    show_bool(cstr("nested write"), fs::write_str(wr, addr(nested), addr(dir)));
    fs_err(cstr("nested"));
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    write_then_read(addr(caps.fs_read), addr(caps.fs_write));
    failures(addr(caps.fs_read), addr(caps.fs_write));
    return 0;
}
"#;

#[test]
fn fs_whole_file_read_write_append_and_errors() {
    let src = format!("{HELPERS}{WHOLE_FILE}");
    let (_tmp, runs) = build_and_run("whole_file", &src, b"", |cwd| {
        std::fs::write(cwd.join("big.txt"), "0123456789").unwrap();
    });
    for r in &runs {
        assert_lines(
            "whole_file",
            r,
            &[
                "write true",
                "append true",
                "hello",
                "world",
                "hello",
                "world",
                "24",
                "1",
                "0",
                "ok after success true",
                "missing: No such file or directory",
                "not found true",
                "limit 9: File too large",
                "10",
                "dir: Is a directory",
                "nul write false",
                "nul: Invalid path",
                "nested write false",
                "nested: No such file or directory",
            ],
        );
        assert_eq!(std::fs::read(r.cwd.join("note.txt")).unwrap(), b"x");
        assert!(
            !r.cwd.join("a").exists(),
            "a NUL path must not be truncated"
        );
    }
}

#[test]
fn fs_sync_writes_truncate_append_and_report_errors() {
    let src = r#"
fn main() -> i32 {
    let caps: Caps = caps::init();
    let wr = addr(caps.fs_write);
    let p = s(cstr("record.bin"));
    let dir = s(cstr("."));
    let data: Vec[u8] = vec::new(cast(u8, 0));
    show_bool(cstr("truncate"), fs::write_bytes_sync(wr, addr(p), addr(data)));
    vec::push(addrm(data), cast(u8, 0));
    vec::push(addrm(data), cast(u8, 255));
    show_bool(cstr("append"), fs::append_bytes_sync(wr, addr(p), addr(data)));
    show_bool(cstr("dir"), fs::write_bytes_sync(wr, addr(dir), addr(data)));
    show_bool(cstr("error"), fs::last_error() == FsError_IsDirectory);
    return 0;
}
"#;
    let (_tmp, runs) = build_and_run("sync", &format!("{HELPERS}{src}"), b"", |cwd| {
        std::fs::write(cwd.join("record.bin"), b"old").unwrap();
    });
    for r in &runs {
        assert_lines(
            "sync",
            r,
            &["truncate true", "append true", "dir false", "error true"],
        );
        assert_eq!(std::fs::read(r.cwd.join("record.bin")).unwrap(), [0, 255]);
    }
}

#[test]
fn fs_sync_failure_is_reported_even_after_a_successful_write() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("sync.c");
    std::fs::write(
        &source,
        r#"
#if defined(_WIN32) && !defined(_CRT_SECURE_NO_WARNINGS)
#define _CRT_SECURE_NO_WARNINGS
#endif
/* Match fastc_runtime.h before the test includes any system headers. */
#if (defined(__linux__) || defined(__wasi__)) && !defined(_DEFAULT_SOURCE)
#define _DEFAULT_SOURCE 1
#endif
#include <errno.h>
#ifdef _WIN32
#include <io.h>
#define _commit(fd) fail_sync(fd)
#else
#include <unistd.h>
#define fsync(fd) fail_sync(fd)
#endif
static int calls;
static int fail_sync(int fd) {
    (void)fd;
    ++calls;
    errno = EIO;
    return -1;
}
#include "fastc_runtime.h"
int main(void) {
    const uint8_t p[] = "file";
    if (fc_fs_write_file(p, 4, p, 4, 0, 0) != 0 || calls != 0) return 1;
    if (fc_fs_write_file(p, 4, p, 4, 1, 1) == 0 || calls != 1) return 2;
    if (fc_fs_last_error() == FC_FS_OK) return 3;
    if (fc_fs_write_file(p, 4, p, 0, 0, 1) == 0 || calls != 2) return 4;
    return 0;
}
"#,
    )
    .unwrap();
    for cc in compilers() {
        let bin = exe_path(tmp.path(), &format!("sync_{}", cc.name));
        cc.must_build(
            "sync",
            &source,
            &[&workspace_root().join("runtime")],
            &bin,
            &[],
        );
        let out = run_in(&bin, tmp.path(), b"");
        assert!(out.status.success(), "{}: {out:?}", cc.name);
    }
}

#[cfg(unix)]
const PERMISSIONS: &str = r#"
fn main() -> i32 {
    let caps: Caps = caps::init();
    let rd: ref(CapFsRead) = addr(caps.fs_read);
    let wr: ref(CapFsWrite) = addr(caps.fs_write);
    let secret: Str = s(cstr("secret.txt"));
    if let t = unwrap_checked(fs::read_to_str(rd, addr(secret))) {
        io::println(cstr("unexpected"));
    } else {
        fs_err(cstr("read"));
    }
    show_bool(cstr("denied"), (fs::last_error() == FsError_PermissionDenied));
    let body: Str = s(cstr("data"));
    discard(fs::append_str(wr, addr(secret), addr(body)));
    fs_err(cstr("append"));
    let inside: Str = s(cstr("locked/new"));
    discard(fs::create_dir(wr, addr(inside)));
    fs_err(cstr("mkdir"));
    let t4: Str = s(cstr("hidden"));
    if let names = unwrap_checked(fs::list_dir(rd, addr(t4))) {
        io::println(cstr("unexpected"));
    } else {
        fs_err(cstr("list"));
    }
    return 0;
}
"#;

#[cfg(unix)]
#[test]
fn fs_permission_errors() {
    use std::os::unix::fs::PermissionsExt;
    if is_root() {
        eprintln!("skipping: permission bits do not apply to root");
        return;
    }
    let src = format!("{HELPERS}{PERMISSIONS}");
    let (_tmp, runs) = build_and_run("perms", &src, b"", |cwd| {
        let f = cwd.join("secret.txt");
        std::fs::write(&f, "top secret").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o000)).unwrap();
        let locked = cwd.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
        let hidden = cwd.join("hidden");
        std::fs::create_dir(&hidden).unwrap();
        std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o000)).unwrap();
    });
    for r in &runs {
        assert_lines(
            "perms",
            r,
            &[
                "read: Permission denied",
                "denied true",
                "append: Permission denied",
                "mkdir: Permission denied",
                "list: Permission denied",
            ],
        );
        // Restore so the temp dir can be removed.
        for d in ["locked", "hidden"] {
            std::fs::set_permissions(r.cwd.join(d), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
    }
}

const DIRECTORIES: &str = r#"
fn print_names(rd: ref(CapFsRead), dir: ref(Str)) -> void {
    if let names = unwrap_checked(fs::list_dir(rd, dir)) {
        let i: usize = cast(usize, 0);
        while (i < names.len) {
            let nm: Str = vec::get_clone(addr(names), i);
            io::print_str(addr(nm));
            str::dispose(addrm(nm));
            io::put_char(32);
            i = (i + cast(usize, 1));
        }
        io::print_i64(cast(i64, names.len));
        io::put_char(10);
    } else {
        fs_err(cstr("list"));
    }
}

fn kind_name(k: FileKind) -> raw(u8) {
    if (k == FileKind_File) {
        return cstr("file");
    }
    if (k == FileKind_Dir) {
        return cstr("dir");
    }
    if (k == FileKind_Symlink) {
        return cstr("symlink");
    }
    return cstr("other");
}

fn show_stat(rd: ref(CapFsRead), path: raw(u8)) -> void {
    let t5: Str = s(path);
    if let st = unwrap_checked(fs::stat(rd, addr(t5))) {
        let t6: Str = s(path);
        io::print_str(addr(t6));
        io::put_char(32);
        let t7: Str = s(kind_name(st.kind));
        io::print_str(addr(t7));
        io::put_char(32);
        io::print_i64(cast(i64, st.size));
        io::put_char(10);
    } else {
        fs_err(path);
    }
}

fn populate(wr: ref(CapFsWrite), d: ref(Str)) -> void {
    show_bool(cstr("mkdir"), fs::create_dir(wr, d));
    show_bool(cstr("mkdir again"), fs::create_dir(wr, d));
    fs_err(cstr("again"));
    let body: Str = s(cstr("12345"));
    let t8: Str = s(cstr("tree/b"));
    discard(fs::write_str(wr, addr(t8), addr(body)));
    let t9: Str = s(cstr("tree/a"));
    discard(fs::write_str(wr, addr(t9), addr(body)));
    let t10: Str = s(cstr("tree/.hidden"));
    discard(fs::write_str(wr, addr(t10), addr(body)));
    let t11: Str = s(cstr("tree/C"));
    discard(fs::write_str(wr, addr(t11), addr(body)));
    let t12: Str = s(cstr("tree/d"));
    discard(fs::create_dir(wr, addr(t12)));
}

fn inspect(rd: ref(CapFsRead), d: ref(Str)) -> void {
    print_names(rd, d);
    show_stat(rd, cstr("tree/a"));
    show_stat(rd, cstr("tree/d"));
    show_stat(rd, cstr("pre/link"));
    show_stat(rd, cstr("tree/zzz"));
    show_bool(cstr("is_dir tree"), fs::is_dir(rd, d));
    let t13: Str = s(cstr("tree/a"));
    show_bool(cstr("is_dir tree/a"), fs::is_dir(rd, addr(t13)));
    let t14: Str = s(cstr("pre/dirlink"));
    show_bool(cstr("is_dir pre/dirlink"), fs::is_dir(rd, addr(t14)));
    let t15: Str = s(cstr("nope"));
    print_names(rd, addr(t15));
    let t16: Str = s(cstr("tree/a"));
    print_names(rd, addr(t16));
    let t17: Str = s(cstr("pre/empty"));
    print_names(rd, addr(t17));
}

fn tear_down(rd: ref(CapFsRead), wr: ref(CapFsWrite), d: ref(Str)) -> void {
    show_bool(cstr("rmdir full"), fs::remove_dir(wr, d));
    fs_err(cstr("rmdir"));
    let t18: Str = s(cstr("tree/a"));
    show_bool(cstr("rmdir file"), fs::remove_dir(wr, addr(t18)));
    fs_err(cstr("rmdir file"));
    let t19: Str = s(cstr("tree/a"));
    let t20: Str = s(cstr("tree/A2"));
    show_bool(cstr("rename"), fs::rename(wr, addr(t19), addr(t20)));
    let t21: Str = s(cstr("tree/b"));
    show_bool(cstr("rm b"), fs::remove_file(wr, addr(t21)));
    let t22: Str = s(cstr("tree/b"));
    show_bool(cstr("rm b again"), fs::remove_file(wr, addr(t22)));
    fs_err(cstr("rm"));
    let t23: Str = s(cstr("tree/A2"));
    discard(fs::remove_file(wr, addr(t23)));
    let t24: Str = s(cstr("tree/.hidden"));
    discard(fs::remove_file(wr, addr(t24)));
    let t25: Str = s(cstr("tree/C"));
    discard(fs::remove_file(wr, addr(t25)));
    let t26: Str = s(cstr("tree/d"));
    discard(fs::remove_dir(wr, addr(t26)));
    print_names(rd, d);
    show_bool(cstr("rmdir empty"), fs::remove_dir(wr, d));
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    let d: Str = s(cstr("tree"));
    populate(addr(caps.fs_write), addr(d));
    inspect(addr(caps.fs_read), addr(d));
    tear_down(addr(caps.fs_read), addr(caps.fs_write), addr(d));
    return 0;
}
"#;

#[test]
fn fs_directory_list_stat_create_remove_rename() {
    let src = format!("{HELPERS}{DIRECTORIES}");
    let links = std::cell::Cell::new(true);
    let (_tmp, runs) = build_and_run("dirs", &src, b"", |cwd| {
        let pre = cwd.join("pre");
        std::fs::create_dir_all(pre.join("empty")).unwrap();
        std::fs::write(pre.join("target"), "0123456789").unwrap();
        links.set(
            links.get()
                && symlink("target", &pre.join("link"), false)
                && symlink("empty", &pre.join("dirlink"), true),
        );
    });
    if !links.get() {
        return;
    }
    // Windows reports a symlink's size as 0, POSIX as its target's length.
    let link_line = if cfg!(windows) {
        "pre/link symlink 0"
    } else {
        "pre/link symlink 6"
    };
    for r in &runs {
        assert_lines(
            "dirs",
            r,
            &[
                "mkdir true",
                "mkdir again false",
                "again: File exists",
                // Sorted by byte value, without . and ..
                ".hidden C a b d 5",
                "tree/a file 5",
                &format!(
                    "tree/d dir {}",
                    std::fs::metadata(r.cwd.join("pre/empty")).unwrap().len()
                ),
                // The link itself ("target" is 6 bytes), not followed.
                link_line,
                "tree/zzz: No such file or directory",
                "is_dir tree true",
                "is_dir tree/a false",
                "is_dir pre/dirlink false",
                "list: No such file or directory",
                "list: Not a directory",
                "0",
                "rmdir full false",
                "rmdir: Directory not empty",
                "rmdir file false",
                "rmdir file: Not a directory",
                "rename true",
                "rm b true",
                "rm b again false",
                "rm: No such file or directory",
                "0",
                "rmdir empty true",
            ],
        );
        assert!(!r.cwd.join("tree").exists(), "the program cleans up");
        assert!(r.cwd.join("pre/target").exists(), "links were not followed");
    }
}

// ---------------------------------------------------------------- io

const STDIN_LINES: &str = r#"
fn main() -> i32 {
    let n: i32 = 0;
    let going: bool = true;
    while (going) {
        if let line = unwrap_checked(io::read_line()) {
            n = (n + 1);
            io::print_i64(cast(i64, str::byte_count(addr(line))));
            io::put_char(32);
            if (str::byte_count(addr(line)) < cast(usize, 20)) {
                io::print_str(addr(line));
            }
            io::println(cstr("|"));
            str::dispose(addrm(line));
        } else {
            going = false;
        }
    }
    io::print_int(n);
    io::println(cstr(" lines"));
    return 0;
}
"#;

#[test]
fn io_read_line_strips_newlines_and_keeps_long_lines_whole() {
    let mut input = b"one\r\ntwo\n\n".to_vec();
    input.extend(std::iter::repeat_n(b'x', 100_000));
    input.extend(b"\nlast, no newline");
    let (_tmp, runs) = build_and_run("lines", STDIN_LINES, &input, |_| {});
    for r in &runs {
        assert_lines(
            "lines",
            r,
            &[
                "3 one|",
                "3 two|",
                "0 |",
                "100000 |",
                "16 last, no newline|",
                "5 lines",
            ],
        );
    }
}

const STDIN_EMPTY: &str = r#"
fn main() -> i32 {
    if let line = unwrap_checked(io::read_line()) {
        io::println(cstr("unexpected line"));
    } else {
        io::println(cstr("no line"));
    }
    io::print_int(io::read_byte());
    io::put_char(10);
    if let all = unwrap_checked(io::read_all()) {
        io::print_i64(cast(i64, str::byte_count(addr(all))));
        io::println(cstr(" bytes"));
    } else {
        io::println(cstr("read_all failed"));
    }
    return 0;
}
"#;

#[test]
fn io_empty_stdin() {
    let (_tmp, runs) = build_and_run("empty_stdin", STDIN_EMPTY, b"", |_| {});
    for r in &runs {
        assert_lines("empty_stdin", r, &["no line", "-1", "0 bytes"]);
    }
}

const STDIN_ALL: &str = r#"
fn main() -> i32 {
    io::print_int(io::read_byte());
    io::put_char(10);
    if let rest = unwrap_checked(io::read_all()) {
        io::print_str(addr(rest));
        io::print_i64(cast(i64, str::byte_count(addr(rest))));
        io::put_char(10);
    }
    return 0;
}
"#;

const STDIN_LIMIT: &str = r#"
fn main() -> i32 {
    if let all = unwrap_checked(io::read_all_max(cast(usize, 4))) {
        io::println(cstr("unexpected"));
        return 1;
    }
    io::println(cstr("too large"));
    return 0;
}
"#;

#[test]
fn io_read_byte_and_read_all() {
    let (_tmp, runs) = build_and_run("read_all", STDIN_ALL, b"Ab\x00c\n", |_| {});
    for r in &runs {
        assert_success("read_all", r);
        assert_eq!(r.out.stdout, b"65\nb\x00c\n4\n", "{}", r.cc);
    }
    let (_tmp, runs) = build_and_run("read_limit", STDIN_LIMIT, b"12345", |_| {});
    for r in &runs {
        assert_lines("read_limit", r, &["too large"]);
    }
}

const STDERR: &str = r#"
fn main() -> i32 {
    io::println(cstr("to stdout"));
    io::eprintln(cstr("error: one"));
    io::eprint(cstr("two "));
    io::eprint_i64(cast(i64, -42));
    io::eprint(cstr(" "));
    io::eprint_i64(cast(i64, 0));
    io::eprintln(cstr(""));
    let s: Str = str::from_cstr(cstr("three"));
    io::eprint_str(addr(s));
    io::eprintln_str(addr(s));
    io::print_str(addr(s));
    io::put_char(10);
    return 3;
}
"#;

#[test]
fn io_stderr_is_separate_from_stdout() {
    let (_tmp, runs) = build_and_run("stderr", STDERR, b"", |_| {});
    for r in &runs {
        assert_eq!(r.out.status.code(), Some(3), "{}", r.cc);
        assert_eq!(r.stdout(), "to stdout\nthree\n", "{}", r.cc);
        assert_eq!(
            r.stderr(),
            "error: one\ntwo -42 0\nthreethree\n",
            "{}",
            r.cc
        );
    }
}

// ---------------------------------------------------------------- proc

#[cfg(unix)]
const PROC: &str = r#"
fn args_of(a: raw(u8), b: raw(u8)) -> Vec[Str] {
    let v: Vec[Str] = vec::new(str::make());
    vec::push(addrm(v), s(a));
    vec::push(addrm(v), s(b));
    return v;
}

fn show_status(label: raw(u8), r: opt(ProcStatus)) -> void {
    let t27: Str = s(label);
    io::print_str(addr(t27));
    io::put_char(32);
    if let st = unwrap_checked(r) {
        io::print_int(st.code);
        io::put_char(32);
        io::print_int(st.signal);
        show_bool(cstr(" success"), proc::success(st));
    } else {
        io::println(proc::error_message(proc::last_error()));
    }
}

fn run_simple(c: ref(CapProcSpawn)) -> void {
    let none_args: Vec[Str] = vec::new(str::make());
    let t28: Str = s(cstr("true"));
    show_status(cstr("true"), proc::run(c, addr(t28), addr(none_args)));
    let t29: Str = s(cstr("false"));
    show_status(cstr("false"), proc::run(c, addr(t29), addr(none_args)));
    let t30: Str = s(cstr("no-such-program-fastc"));
    show_status(cstr("missing"), proc::run(c, addr(t30), addr(none_args)));
    show_bool(cstr("not found"), (proc::last_error() == ProcError_NotFound));
    let t31: Str = s(cstr(""));
    show_status(cstr("empty"), proc::run(c, addr(t31), addr(none_args)));
    let kill: Vec[Str] = args_of(cstr("-c"), cstr("kill -9 $$"));
    let t32: Str = s(cstr("sh"));
    show_status(cstr("killed"), proc::run(c, addr(t32), addr(kill)));
    let exit7: Vec[Str] = args_of(cstr("-c"), cstr("exit 7"));
    let t33: Str = s(cstr("sh"));
    show_status(cstr("exit7"), proc::run(c, addr(t33), addr(exit7)));
    let bad: Vec[Str] = vec::new(str::make());
    let nul: Str = s(cstr("a"));
    str::push_byte(addrm(nul), cast(u8, 0));
    vec::push(addrm(bad), nul);
    let t34: Str = s(cstr("echo"));
    show_status(cstr("nul arg"), proc::run(c, addr(t34), addr(bad)));
}

fn capture(c: ref(CapProcSpawn)) -> void {
    let args: Vec[Str] = args_of(cstr("a; rm -rf /tmp/fastc-never"), cstr("$HOME `id` *"));
    let t35: Str = s(cstr("echo"));
    if let o = unwrap_checked(proc::output(c, addr(t35), addr(args))) {
        io::print_str(addr(o.stdout));
        show_status(cstr("echo"), some(o.status));
    }
    io::println(cstr("inherit:"));
    let t36: Str = s(cstr("echo"));
    show_status(cstr("echo"), proc::run(c, addr(t36), addr(args)));
    let t37: Str = s(cstr("echo"));
    if let big = unwrap_checked(proc::output_max(c, addr(t37), addr(args), cast(usize, 4))) {
        io::println(cstr("unexpected"));
    } else {
        let t38: Str = s(cstr("limit 4: "));
        io::print_str(addr(t38));
        io::println(proc::error_message(proc::last_error()));
    }
    let none_args: Vec[Str] = vec::new(str::make());
    let t39: Str = s(cstr("true"));
    if let e = unwrap_checked(proc::output(c, addr(t39), addr(none_args))) {
        io::print_i64(cast(i64, str::byte_count(addr(e.stdout))));
        io::println(cstr(" bytes from true"));
    }
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    run_simple(addr(caps.proc_spawn));
    capture(addr(caps.proc_spawn));
    return 0;
}
"#;

#[cfg(unix)]
#[test]
fn proc_run_and_output() {
    let src = format!("{HELPERS}{PROC}");
    let (_tmp, runs) = build_and_run("proc", &src, b"", |_| {});
    for r in &runs {
        assert_lines(
            "proc",
            r,
            &[
                "true 0 0 success true",
                "false 1 0 success false",
                "missing No such file or directory",
                "not found true",
                "empty No such file or directory",
                "killed -1 9 success false",
                "exit7 7 0 success false",
                "nul arg Invalid argument",
                // Passed literally: no shell expands $HOME, `id` or *.
                "a; rm -rf /tmp/fastc-never $HOME `id` *",
                "echo 0 0 success true",
                "inherit:",
                "a; rm -rf /tmp/fastc-never $HOME `id` *",
                "echo 0 0 success true",
                "limit 4: Output too large",
                "0 bytes from true",
            ],
        );
    }
}

/// A stand-in for `true`, `false`, `sh -c 'exit N'` and `echo` on
/// Windows: `exit:N` exits with N, anything else prints each argument in
/// brackets, so the test sees exactly where each one starts and ends.
#[cfg(windows)]
const ARGECHO: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char** argv) {
    if (argc == 2 && strncmp(argv[1], "exit:", 5) == 0) {
        return atoi(argv[1] + 5);
    }
    for (int i = 1; i < argc; i++) {
        if (i > 1) {
            putchar(' ');
        }
        printf("[%s]", argv[i]);
    }
    printf("\n");
    return 0;
}
"#;

#[cfg(windows)]
const PROC_WINDOWS: &str = r#"
fn one(a: raw(u8)) -> Vec[Str] {
    let v: Vec[Str] = vec::new(str::make());
    vec::push(addrm(v), s(a));
    return v;
}

fn show_status(label: raw(u8), r: opt(ProcStatus)) -> void {
    let t27: Str = s(label);
    io::print_str(addr(t27));
    io::put_char(32);
    if let st = unwrap_checked(r) {
        io::print_int(st.code);
        io::put_char(32);
        io::print_int(st.signal);
        show_bool(cstr(" success"), proc::success(st));
    } else {
        io::println(proc::error_message(proc::last_error()));
    }
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    let c: ref(CapProcSpawn) = addr(caps.proc_spawn);
    let helper: Str = s(cstr("ARGECHO"));
    let none_args: Vec[Str] = vec::new(str::make());
    let e0: Vec[Str] = one(cstr("exit:0"));
    show_status(cstr("exit0"), proc::run(c, addr(helper), addr(e0)));
    let e1: Vec[Str] = one(cstr("exit:1"));
    show_status(cstr("exit1"), proc::run(c, addr(helper), addr(e1)));
    let e7: Vec[Str] = one(cstr("exit:7"));
    show_status(cstr("exit7"), proc::run(c, addr(helper), addr(e7)));
    let t30: Str = s(cstr("no-such-program-fastc"));
    show_status(cstr("missing"), proc::run(c, addr(t30), addr(none_args)));
    show_bool(cstr("not found"), (proc::last_error() == ProcError_NotFound));
    let t31: Str = s(cstr(""));
    show_status(cstr("empty"), proc::run(c, addr(t31), addr(none_args)));
    let t32: Str = s(cstr("cmd.bat"));
    show_status(cstr("batch"), proc::run(c, addr(t32), addr(none_args)));
    let bad: Vec[Str] = vec::new(str::make());
    let nul: Str = s(cstr("a"));
    str::push_byte(addrm(nul), cast(u8, 0));
    vec::push(addrm(bad), nul);
    show_status(cstr("nul arg"), proc::run(c, addr(helper), addr(bad)));
    let args: Vec[Str] = vec::new(str::make());
    vec::push(addrm(args), s(cstr("a; rm -rf /tmp/fastc-never")));
    vec::push(addrm(args), s(cstr("$HOME `id` *")));
    vec::push(addrm(args), s(cstr("say \"hi\"")));
    vec::push(addrm(args), s(cstr("back\\slash\\")));
    vec::push(addrm(args), str::make());
    vec::push(addrm(args), s(cstr("x")));
    if let o = unwrap_checked(proc::output(c, addr(helper), addr(args))) {
        io::print_str(addr(o.stdout));
        show_status(cstr("echo"), some(o.status));
    }
    io::println(cstr("inherit:"));
    show_status(cstr("echo"), proc::run(c, addr(helper), addr(args)));
    if let big = unwrap_checked(proc::output_max(c, addr(helper), addr(args), cast(usize, 4))) {
        io::println(cstr("unexpected"));
    } else {
        let t38: Str = s(cstr("limit 4: "));
        io::print_str(addr(t38));
        io::println(proc::error_message(proc::last_error()));
    }
    if let e = unwrap_checked(proc::output(c, addr(helper), addr(e0))) {
        io::print_i64(cast(i64, str::byte_count(addr(e.stdout))));
        io::println(cstr(" bytes from exit0"));
    }
    return 0;
}
"#;

/// The Windows counterpart of [`proc_run_and_output`]: CreateProcessW
/// with a quoted command line the child's C runtime splits back into the
/// same arguments, PATH lookup, and no batch files.
#[cfg(windows)]
#[test]
fn proc_run_and_output_windows() {
    let helper_dir = tempfile::tempdir().unwrap();
    let helper_c = helper_dir.path().join("argecho.c");
    std::fs::write(&helper_c, ARGECHO).unwrap();
    let helper = exe_path(helper_dir.path(), "argecho");
    let Some(cc) = compilers().into_iter().next() else {
        eprintln!("skipping: no C compiler");
        return;
    };
    cc.must_build("argecho", &helper_c, &[], &helper, &[]);
    let prog = helper.display().to_string().replace('\\', "/");
    let src = format!("{HELPERS}{}", PROC_WINDOWS.replace("ARGECHO", &prog));
    let (_tmp, runs) = build_and_run("proc_win", &src, b"", |_| {});
    let echoed = r#"[a; rm -rf /tmp/fastc-never] [$HOME `id` *] [say "hi"] [back\slash\] [] [x]"#;
    for r in &runs {
        assert_lines(
            "proc_win",
            r,
            &[
                "exit0 0 0 success true",
                "exit1 1 0 success false",
                "exit7 7 0 success false",
                "missing No such file or directory",
                "not found true",
                "empty No such file or directory",
                "batch No such file or directory",
                "nul arg Invalid argument",
                echoed,
                "echo 0 0 success true",
                "inherit:",
                echoed,
                "echo 0 0 success true",
                "limit 4: Output too large",
                "0 bytes from exit0",
            ],
        );
    }
}

// ---------------------------------------------------------- capabilities

/// `src` must be rejected by `fastc check`, with `needle` in the
/// diagnostics.
fn assert_rejected(label: &str, src: &str, needle: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let fc = tmp.path().join("main.fc");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("check")
        .arg(&fc)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{label}: fastc accepted it");
    assert!(
        err.contains(needle),
        "{label}: expected `{needle}` in:\n{err}"
    );
}

#[test]
fn functions_without_the_capability_cannot_call_these() {
    let cases = [
        (
            "read without CapFsRead",
            "fn peek(p: ref(Str)) -> opt(Str) { return fs::read_to_str(p); }",
            "takes 2 arguments but 1 was given",
        ),
        (
            "sync write with CapFsRead",
            "fn save(c: ref(CapFsRead), p: ref(Str), d: ref(Vec[u8])) -> bool { return fs::write_bytes_sync(c, p, d); }",
            "expected `ref(CapFsWrite)`",
        ),
        (
            "sync append with CapFsRead",
            "fn save(c: ref(CapFsRead), p: ref(Str), d: ref(Vec[u8])) -> bool { return fs::append_bytes_sync(c, p, d); }",
            "expected `ref(CapFsWrite)`",
        ),
        (
            "remove_dir with CapFsRead instead of CapFsWrite",
            "fn wipe(c: ref(CapFsRead), p: ref(Str)) -> bool { return fs::remove_dir(c, p); }",
            "expected `ref(CapFsWrite)`",
        ),
        (
            "remove_file without CapFsWrite",
            "fn rm(p: ref(Str)) -> bool { return fs::remove_file(p); }",
            "takes 2 arguments but 1 was given",
        ),
        (
            "remove_file with CapFsRead instead of CapFsWrite",
            "fn rm(c: ref(CapFsRead), p: ref(Str)) -> bool { return fs::remove_file(c, p); }",
            "expected `ref(CapFsWrite)`",
        ),
        (
            "list_dir without CapFsRead",
            "fn ls(p: ref(Str)) -> opt(Vec[Str]) { return fs::list_dir(p); }",
            "takes 2 arguments but 1 was given",
        ),
        (
            "proc::run without CapProcSpawn",
            "fn go(p: ref(Str), a: ref(Vec[Str])) -> opt(ProcStatus) { return proc::run(p, a); }",
            "takes 3 arguments but 2 were given",
        ),
        (
            "proc::output with the wrong capability",
            "fn go(c: ref(CapFsWrite), p: ref(Str), a: ref(Vec[Str])) -> opt(ProcOutput) { return proc::output(c, p, a); }",
            "expected `ref(CapProcSpawn)`",
        ),
        (
            "forging CapProcSpawn",
            "fn go(p: ref(Str), a: ref(Vec[Str])) -> opt(ProcStatus) { let c: CapProcSpawn = CapProcSpawn {}; return proc::run(addr(c), p, a); }",
            "capability fabrication",
        ),
        (
            "calling the runtime helper directly",
            "fn go(p: ref(Str)) -> i32 { unsafe { return fs::fc_fs_unlink((deref(p)).data.data, (deref(p)).data.len); } }",
            // #177: a privacy error, not "cannot call non-function type".
            "extern function 'fc_fs_unlink' is private to module 'fs'",
        ),
    ];
    for (label, func, needle) in cases {
        let src = format!("{func}\nfn main() -> i32 {{ return 0; }}\n");
        assert_rejected(label, &src, needle);
    }
}

#[test]
fn caps_json_reports_the_capabilities() {
    let src = r#"
fn copy(rd: ref(CapFsRead), wr: ref(CapFsWrite), from: ref(Str), to: ref(Str)) -> bool {
    if let data = unwrap_checked(fs::read_bytes(rd, from)) {
        return fs::write_bytes(wr, to, addr(data));
    }
    return false;
}

fn spawn(c: ref(CapProcSpawn), p: ref(Str), a: ref(Vec[Str])) -> bool {
    if let st = unwrap_checked(proc::run(c, p, a)) {
        return proc::success(st);
    }
    return false;
}

fn echo_stdin() -> void {
    if let line = unwrap_checked(io::read_line()) {
        io::eprintln_str(addr(line));
    }
}

fn main() -> i32 {
    echo_stdin();
    return 0;
}
"#;
    let tmp = tempfile::tempdir().unwrap();
    let fc = tmp.path().join("main.fc");
    let caps = tmp.path().join("caps.json");
    std::fs::write(&fc, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&fc)
        .arg("-o")
        .arg(tmp.path().join("main.c"))
        .arg(format!("--caps-output={}", caps.display()))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&caps).unwrap()).unwrap();
    let caps_of = |name: &str| {
        json["functions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing from caps.json"))["caps"]
            .clone()
    };
    assert_eq!(
        caps_of("copy"),
        serde_json::json!(["CapFsRead", "CapFsWrite"])
    );
    assert_eq!(caps_of("spawn"), serde_json::json!(["CapProcSpawn"]));
    // The standard streams are ambient.
    assert_eq!(caps_of("echo_stdin"), serde_json::json!([]));
    assert_eq!(
        json["summary"]["capabilities_seen"],
        serde_json::json!(["CapFsRead", "CapFsWrite", "CapProcSpawn"])
    );
}

// ---------------------------------------------------------- cross builds

/// Every new API in one program, for the cross builds.
const ALL_APIS: &str = r#"
fn main() -> i32 {
    let caps: Caps = caps::init();
    let p: Str = s(cstr("x.txt"));
    let body: Str = s(cstr("hi\n"));
    discard(fs::write_str(addr(caps.fs_write), addr(p), addr(body)));
    discard(fs::append_bytes(addr(caps.fs_write), addr(p), addr(body.data)));
    if let t = unwrap_checked(fs::read_to_str(addr(caps.fs_read), addr(p))) {
        io::print_str(addr(t));
    }
    let d: Str = s(cstr("dir"));
    discard(fs::create_dir(addr(caps.fs_write), addr(d)));
    let t40: Str = s(cstr("."));
    if let names = unwrap_checked(fs::list_dir(addr(caps.fs_read), addr(t40))) {
        io::print_i64(cast(i64, names.len));
        io::put_char(10);
    }
    if let st = unwrap_checked(fs::stat(addr(caps.fs_read), addr(p))) {
        io::print_i64(cast(i64, st.size));
        io::put_char(10);
    }
    let t41: Str = s(cstr("y.txt"));
    discard(fs::rename(addr(caps.fs_write), addr(p), addr(t41)));
    let t42: Str = s(cstr("y.txt"));
    discard(fs::remove_file(addr(caps.fs_write), addr(t42)));
    discard(fs::remove_dir(addr(caps.fs_write), addr(d)));
    if let line = unwrap_checked(io::read_line()) {
        io::eprintln_str(addr(line));
    }
    let args: Vec[Str] = vec::new(str::make());
    vec::push(addrm(args), s(cstr("spawned")));
    let t43: Str = s(cstr("echo"));
    if let o = unwrap_checked(proc::output(addr(caps.proc_spawn), addr(t43), addr(args))) {
        io::print_str(addr(o.stdout));
    } else {
        io::println(proc::error_message(proc::last_error()));
    }
    return 0;
}
"#;

#[test]
fn cross_builds_with_zig_cc() {
    if !Command::new("zig")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("skipping: zig not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let c = fastc_to_c(tmp.path(), &format!("{HELPERS}{ALL_APIS}"));
    for target in [
        "wasm32-wasi",
        "aarch64-macos-none",
        "x86_64-linux-musl",
        "x86_64-windows-gnu",
    ] {
        let bin = tmp.path().join(format!("main_{target}"));
        let mut cmd = Command::new("zig");
        cmd.args(["cc", &format!("--target={target}")])
            .args(["-std=c11", "-Wall", "-Wpedantic", "-Werror", "-I"])
            .arg(workspace_root().join("runtime"))
            .arg(&c)
            .arg("-o")
            .arg(&bin);
        if target.contains("windows") {
            cmd.arg("-lws2_32");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "zig cc --target={target} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // The static musl binary runs on any x86_64 Linux host.
        if target == "x86_64-linux-musl" && cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            let cwd = tmp.path().join("musl_run");
            std::fs::create_dir(&cwd).unwrap();
            let r = run_in(&bin, &cwd, b"from stdin\n");
            assert!(r.status.success(), "{r:?}");
            assert_eq!(
                String::from_utf8_lossy(&r.stdout),
                "hi\nhi\n2\n6\nspawned\n"
            );
            assert_eq!(String::from_utf8_lossy(&r.stderr), "from stdin\n");
            assert_eq!(std::fs::read_dir(&cwd).unwrap().count(), 0);
        }
    }
}

// ---------------------------------------------------------- examples

/// Copy `examples/<name>.fc` into a fresh project and `fastc run` it
/// with `args` and `stdin`, in the project directory.
fn fastc_run_example(name: &str, args: &[&str], stdin: &[u8], setup: impl Fn(&Path)) -> Output {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(
        project.join("fastc.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
    )
    .unwrap();
    std::fs::copy(
        workspace_root().join("examples").join(format!("{name}.fc")),
        project.join("src/main.fc"),
    )
    .unwrap();
    setup(&project);
    let mut child = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("run")
        .arg("--")
        .args(args)
        .current_dir(&project)
        .env("HOME", tmp.path())
        .env("XDG_CACHE_HOME", tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut pipe = child.stdin.take().unwrap();
        let _ = pipe.write_all(stdin);
    }
    child.wait_with_output().unwrap()
}

#[test]
fn grep_lite_reads_stdin_through_fastc_run() {
    let out = fastc_run_example(
        "grep_lite",
        &["foo"],
        b"foo\r\nbar\nseafood and foo\nlast foo",
        |_| {},
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    // `fastc run` may print build progress; the program's lines end it.
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.ends_with("1:foo\n3:seafood and foo\n4:last foo\n"),
        "{text}"
    );
    let none = fastc_run_example("grep_lite", &["zzz"], b"", |_| {});
    assert_eq!(none.status.code(), Some(1), "{none:?}");
    let usage = fastc_run_example("grep_lite", &[], b"", |_| {});
    assert_eq!(usage.status.code(), Some(2), "{usage:?}");
    assert!(String::from_utf8_lossy(&usage.stderr).contains("usage: grep_lite PATTERN < input"));
}

#[test]
fn fs_cap_demo_copies_a_file() {
    let out = fastc_run_example("fs_cap_demo", &[], b"", |_| {});
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).ends_with("copied by fs_cap_demo\n"));
    let out = fastc_run_example("fs_cap_demo", &["fastc.toml", "copy.toml"], b"", |p| {
        assert!(p.join("fastc.toml").exists());
    });
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let missing = fastc_run_example("fs_cap_demo", &["nope", "copy"], b"", |_| {});
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(String::from_utf8_lossy(&missing.stderr).contains("nope: No such file or directory"));
}

#[test]
fn dir_walk_demo_lists_sorted_and_does_not_follow_links() {
    let out = fastc_run_example("dir_walk_demo", &["tree"], b"", |p| {
        let t = p.join("tree");
        std::fs::create_dir_all(t.join("sub")).unwrap();
        std::fs::write(t.join("b.txt"), "12345").unwrap();
        std::fs::write(t.join("sub/a.txt"), "1").unwrap();
        // Without symlink rights (Windows) the link line is left out below.
        let _ = symlink("..", &t.join("sub/up"), true);
    });
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    if cfg!(windows) && !String::from_utf8_lossy(&out.stdout).contains("up -> link") {
        return;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.ends_with("b.txt 5\nsub/\n  a.txt 1\n  up -> link\n"),
        "{text}"
    );
}

#[test]
fn proc_demo_passes_arguments_literally() {
    // The demo runs `echo`; on Windows only Git for Windows or MSYS2
    // provide one.
    if cfg!(windows)
        && !std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("echo.exe").is_file()))
    {
        eprintln!("skipping: no echo.exe on PATH");
        return;
    }
    let out = fastc_run_example("proc_demo", &[], b"", |_| {});
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).ends_with("hello ; rm -rf ~\n"));
}
