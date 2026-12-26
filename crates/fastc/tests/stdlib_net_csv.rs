//! End-to-end tests for the prelude modules added in 1.5: `mod net`
//! (blocking TCP server and client behind `CapNetListen` /
//! `CapNetConnect`, fastC#69) and `mod csv` (RFC 4180, fastC#74).
//!
//! Each test compiles a fastC program, builds the generated C with every
//! C compiler `tests/common` finds, warnings as errors (on Unix under
//! `-fsanitize=address,undefined`, aborting on the first report, which
//! also fails on a leak), runs every binary and checks its output. The
//! network tests use loopback only: IPv4 always, IPv6 when the host has
//! it. `examples/tcp_echo_server.fc` runs as a server, with a fastC
//! client (`net::connect_tcp`) and a Rust client. The CSV round trip
//! `parse(write(x)) == x` is checked on generated records. The net
//! program also cross-builds with `zig cc` (wasm32-wasi, macOS, Windows)
//! when zig is installed.

mod common;

use common::{compilers, exe_path, is_trap, workspace_root};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// ASan + UBSan on Unix; nothing on Windows (MSVC and mingw have no
/// UBSan runtime).
fn sanitizer_flags() -> &'static [&'static str] {
    if cfg!(windows) {
        &[]
    } else {
        &[
            "-fsanitize=address,undefined",
            "-fno-sanitize-recover=all",
            "-g",
        ]
    }
}

/// Compile `src` to C in `dir` (as `<label>.c`), panicking with the
/// diagnostics if fastc rejects it.
fn fastc_to_c(dir: &Path, label: &str, src: &str) -> PathBuf {
    let fc = dir.join(format!("{label}.fc"));
    let c = dir.join(format!("{label}.c"));
    std::fs::write(&fc, src).unwrap();
    fastc_file_to_c(&fc, &c);
    c
}

fn fastc_file_to_c(fc: &Path, c: &Path) {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(fc)
        .arg("-o")
        .arg(c)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "fastc compile {} failed:\n{}",
        fc.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Build `c` with every compiler; one binary per compiler.
fn build_all(dir: &Path, label: &str, c: &Path) -> Vec<PathBuf> {
    let runtime = workspace_root().join("runtime");
    compilers()
        .into_iter()
        .map(|cc| {
            let bin = exe_path(dir, &format!("{label}_{}", cc.name));
            cc.must_build(label, c, &[&runtime], &bin, sanitizer_flags());
            bin
        })
        .collect()
}

fn run(bin: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(bin)
        .args(args)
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

/// Build `src`, run each binary, require exit 0, no sanitizer report and
/// the same stdout from every compiler; return that stdout. `None` when
/// there is no C compiler.
fn stdout_of(label: &str, src: &str, stdin: &[u8]) -> Option<String> {
    if compilers().is_empty() {
        eprintln!("skipping {label}: no C compiler");
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let c = fastc_to_c(dir.path(), label, src);
    let mut first: Option<String> = None;
    for bin in build_all(dir.path(), label, &c) {
        let out = run(&bin, &[], stdin);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success()
                && !stderr.contains("Sanitizer")
                && !stderr.contains("runtime error"),
            "{label} ({}) failed: {:?}\nstdout:\n{}\nstderr:\n{stderr}",
            bin.display(),
            out.status,
            String::from_utf8_lossy(&out.stdout)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        match &first {
            None => first = Some(text),
            Some(f) => assert_eq!(&text, f, "{label}: compilers disagree"),
        }
    }
    first
}

/// The program must stop at a contract check (`fc_contract_fail`).
fn assert_traps(label: &str, src: &str, clause: &str) {
    if compilers().is_empty() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let c = fastc_to_c(dir.path(), label, src);
    for bin in build_all(dir.path(), label, &c) {
        let out = run(&bin, &[], b"");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            is_trap(&out.status),
            "{label}: expected a trap, got {:?}\n{stderr}",
            out.status
        );
        assert!(
            stderr.contains("contract violated") && stderr.contains(clause),
            "{label}: {stderr}"
        );
    }
}

// --- net --------------------------------------------------------------

const NET_HELPERS: &str = r#"
fn text(c: raw(u8)) -> Str {
    return str::from_cstr(c);
}

fn say(label: raw(u8), e: NetError) -> void {
    let l: Str = text(label);
    io::print_str(addr(l));
    io::put_char(32);
    io::println(net::error_message(e));
    str::dispose(addrm(l));
}
"#;

/// Listen on `host` port 0, connect to it, send 100000 bytes, accept,
/// echo them back, read them back, then see the peer close.
const NET_LOOPBACK: &str = r#"
// Append to `dst` what one recv on `c` returns; false on an error.
fn take(c: ref(TcpConn), max: usize, dst: mref(Str)) -> usize {
    if let ok(part) = net::recv(c, max) {
        let n: usize = part.data.len;
        let k: usize = cast(usize, 0);
        while (k < n) {
            str::push_byte(dst, str::byte_at(addr(part), k));
            k = (k + cast(usize, 1));
        }
        str::dispose(addrm(part));
        return n;
    }
    return cast(usize, 0);
}

// Send `msg` from `cl` in 1000-byte pieces; `sv` echoes each piece.
// The kernel buffers only so much on loopback, so go piece by piece.
fn pump(cl: ref(TcpConn), sv: ref(TcpConn), msg: ref(Str)) -> Str {
    let back: Str = str::make();
    let sent: usize = cast(usize, 0);
    while (sent < (deref(msg)).data.len) {
        let piece: Str = str::make();
        let j: usize = cast(usize, 0);
        while (j < cast(usize, 1000)) {
            str::push_byte(addrm(piece), str::byte_at(msg, (sent + j)));
            j = (j + cast(usize, 1));
        }
        if let ok(n) = net::send(cl, addr(piece)) {
            sent = (sent + n);
        }
        let mid: Str = str::make();
        let got: usize = cast(usize, 0);
        let more: bool = true;
        while (more && (got < cast(usize, 1000))) {
            let n: usize = take(sv, (cast(usize, 1000) - got), addrm(mid));
            got = (got + n);
            more = (n > cast(usize, 0));
        }
        discard(net::send(sv, addr(mid)));
        let got2: usize = cast(usize, 0);
        more = true;
        while (more && (got2 < cast(usize, 1000))) {
            let n: usize = take(cl, cast(usize, 4096), addrm(back));
            got2 = (got2 + n);
            more = (n > cast(usize, 0));
        }
        str::dispose(addrm(mid));
        str::dispose(addrm(piece));
    }
    return back;
}

fn talk(cl: ref(TcpConn), l: ref(TcpListener)) -> void {
    let msg: Str = str::make();
    let i: usize = cast(usize, 0);
    while (i < cast(usize, 100000)) {
        str::push_byte(addrm(msg), cast(u8, (97 + cast(i32, (i % cast(usize, 26))))));
        i = (i + cast(usize, 1));
    }
    if let ok(sv) = net::accept(l) {
        let back: Str = pump(cl, addr(sv), addr(msg));
        if (str::eq(addr(msg), addr(back))) {
            io::println(cstr("echoed 100000 bytes"));
        }
        str::dispose(addrm(back));
        net::close(addrm(sv));
        let eof: Str = str::make();
        io::print_int(cast(i32, take(cl, cast(usize, 16), addrm(eof))));
        io::println(cstr(" bytes after close"));
        str::dispose(addrm(eof));
    }
    str::dispose(addrm(msg));
}

fn round_trip(lc: ref(CapNetListen), cc: ref(CapNetConnect), h: raw(u8)) -> void {
    let host: Str = text(h);
    if let ok(l) = net::listen_tcp(lc, addr(host), cast(u16, 0)) {
        let port: u16 = unwrap_or(net::local_port(addr(l)), cast(u16, 0));
        if let ok(cl) = net::connect_tcp(cc, addr(host), port) {
            talk(addr(cl), addr(l));
            net::close(addrm(cl));
        } else err(e) {
            say(cstr("connect"), e);
        }
        net::close_listener(addrm(l));
    } else err(e) {
        if ((e == NetError_InvalidAddress) || (e == NetError_AddrNotAvailable)) {
            io::println(cstr("unavailable"));
        } else {
            say(cstr("listen"), e);
        }
    }
    str::dispose(addrm(host));
}

fn main() -> i32 {
    let caps: Caps = caps::init();
    round_trip(addr(caps.net_listen), addr(caps.net_connect), cstr("127.0.0.1"));
    round_trip(addr(caps.net_listen), addr(caps.net_connect), cstr("::1"));
    round_trip(addr(caps.net_listen), addr(caps.net_connect), cstr("localhost"));
    return 0;
}
"#;

/// Is IPv6 loopback usable on this host?
fn have_ipv6() -> bool {
    std::net::TcpListener::bind("[::1]:0").is_ok()
}

#[test]
fn net_loopback_ipv4_ipv6_echo() {
    let Some(out) = stdout_of("net_loopback", &format!("{NET_HELPERS}{NET_LOOPBACK}"), b"") else {
        return;
    };
    let lines: Vec<&str> = out.lines().collect();
    let echoed = ["echoed 100000 bytes", "0 bytes after close"];
    assert_eq!(&lines[..2], &echoed, "IPv4:\n{out}");
    if have_ipv6() {
        assert_eq!(&lines[2..4], &echoed, "IPv6:\n{out}");
        assert_eq!(&lines[4..], &echoed, "localhost:\n{out}");
    } else {
        eprintln!("note: no IPv6 loopback here");
    }
}

/// Every error path reports the documented `NetError`.
const NET_ERRORS: &str = r#"
fn main() -> i32 {
    let caps: Caps = caps::init();
    let host: Str = text(cstr("127.0.0.1"));
    if let ok(l) = net::listen_tcp(addr(caps.net_listen), addr(host), cast(u16, 0)) {
        let port: u16 = unwrap_or(net::local_port(addr(l)), cast(u16, 0));
        // The port is taken.
        if let err(e) = net::listen_tcp(addr(caps.net_listen), addr(host), port) {
            say(cstr("rebind"), e);
        }
        net::close_listener(addrm(l));
        net::close_listener(addrm(l));
        // Nobody listens there any more.
        if let err(e) = net::connect_tcp(addr(caps.net_connect), addr(host), port) {
            say(cstr("connect"), e);
        }
        // A closed listener.
        if let err(e) = net::accept(addr(l)) {
            say(cstr("accept"), e);
        }
        if let err(e) = net::local_port(addr(l)) {
            say(cstr("local_port"), e);
        }
    }
    // A NUL byte inside the host, and an empty host.
    let nul: Str = text(cstr("127.0.0.1"));
    str::push_byte(addrm(nul), cast(u8, 0));
    str::push_byte(addrm(nul), cast(u8, 49));
    if let err(e) = net::listen_tcp(addr(caps.net_listen), addr(nul), cast(u16, 0)) {
        say(cstr("nul"), e);
    }
    let empty: Str = str::make();
    if let err(e) = net::connect_tcp(addr(caps.net_connect), addr(empty), cast(u16, 80)) {
        say(cstr("empty"), e);
    }
    // A closed connection.
    if let ok(l2) = net::listen_tcp(addr(caps.net_listen), addr(host), cast(u16, 0)) {
        let port2: u16 = unwrap_or(net::local_port(addr(l2)), cast(u16, 0));
        if let ok(c) = net::connect_tcp(addr(caps.net_connect), addr(host), port2) {
            net::close(addrm(c));
            net::close(addrm(c));
            if let err(e) = net::send(addr(c), addr(host)) {
                say(cstr("send"), e);
            }
            if let err(e) = net::recv(addr(c), cast(usize, 1)) {
                say(cstr("recv"), e);
            }
        }
        net::close_listener(addrm(l2));
    }
    str::dispose(addrm(nul));
    str::dispose(addrm(empty));
    str::dispose(addrm(host));
    return 0;
}
"#;

#[test]
fn net_errors() {
    let Some(out) = stdout_of("net_errors", &format!("{NET_HELPERS}{NET_ERRORS}"), b"") else {
        return;
    };
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "rebind Address already in use",
            "connect Connection refused",
            "accept Not an open socket",
            "local_port Not an open socket",
            "nul Invalid or unresolvable address",
            "empty Invalid or unresolvable address",
            "send Not an open socket",
            "recv Not an open socket",
        ]
    );
}

#[test]
fn net_recv_bounds_are_contracts() {
    for (label, max) in [("recv_zero", "0"), ("recv_huge", "16777217")] {
        let src = format!(
            r#"
fn main() -> i32 {{
    let caps: Caps = caps::init();
    let host: Str = str::from_cstr(cstr("127.0.0.1"));
    if let ok(l) = net::listen_tcp(addr(caps.net_listen), addr(host), cast(u16, 0)) {{
        let port: u16 = unwrap_or(net::local_port(addr(l)), cast(u16, 0));
        if let ok(c) = net::connect_tcp(addr(caps.net_connect), addr(host), port) {{
            let n: usize = cast(usize, {max});
            if let ok(s) = net::recv(addr(c), n) {{
                discard(s);
            }}
        }}
    }}
    return 0;
}}
"#
        );
        assert_traps(label, &src, "max");
    }
}

/// A fastC client: connect to 127.0.0.1:--port, send the message, read
/// the echo, close.
const ECHO_CLIENT: &str = r#"
fn main() -> i32 {
    let caps: Caps = caps::init();
    let port: i32 = cli::flag_int(cstr("port"), 0);
    let host: Str = str::from_cstr(cstr("127.0.0.1"));
    let msg: Str = str::from_cstr(cstr("hello from net::connect_tcp"));
    let code: i32 = 1;
    if let ok(c) = net::connect_tcp(addr(caps.net_connect), addr(host), cast(u16, port)) {
        discard(net::send(addr(c), addr(msg)));
        let back: Str = str::make();
        let open: bool = true;
        while (open && (back.data.len < msg.data.len)) {
            if let ok(part) = net::recv(addr(c), cast(usize, 64)) {
                if (part.data.len == cast(usize, 0)) {
                    open = false;
                }
                let k: usize = cast(usize, 0);
                while (k < part.data.len) {
                    str::push_byte(addrm(back), str::byte_at(addr(part), k));
                    k = (k + cast(usize, 1));
                }
                str::dispose(addrm(part));
            } else {
                open = false;
            }
        }
        str::write_line(addr(back));
        str::dispose(addrm(back));
        net::close(addrm(c));
        code = 0;
    }
    str::dispose(addrm(msg));
    str::dispose(addrm(host));
    return code;
}
"#;

/// Start `server` with `--port 0 --once` (plus `extra`) and return it
/// with the port it printed to stderr.
fn start_server(server: &Path, extra: &[&str]) -> (std::process::Child, u16) {
    let mut child = Command::new(server)
        .args(["--port", "0", "--once"])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    err.read_line(&mut line).unwrap();
    let port: u16 = line
        .trim()
        .rsplit(' ')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line:?}"));
    // Keep draining stderr so a sanitizer report cannot block the child.
    std::thread::spawn(move || {
        let mut rest = String::new();
        let _ = err.read_to_string(&mut rest);
        assert!(!rest.contains("Sanitizer"), "{rest}");
    });
    (child, port)
}

#[test]
fn echo_example_meets_v3() {
    if !fastc::discharge::SmtBackend::detect().is_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["compile", "--level", "V3"])
        .arg(workspace_root().join("examples/tcp_echo_server.fc"))
        .arg("-o")
        .arg(dir.path().join("server.c"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn echo_server_example_serves_fastc_and_rust_clients() {
    if compilers().is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let example = workspace_root().join("examples").join("tcp_echo_server.fc");
    let server_c = dir.path().join("server.c");
    fastc_file_to_c(&example, &server_c);
    let client_c = fastc_to_c(dir.path(), "client", ECHO_CLIENT);
    let servers = build_all(dir.path(), "server", &server_c);
    let clients = build_all(dir.path(), "client", &client_c);
    let hosts: &[&str] = if have_ipv6() {
        &["127.0.0.1", "::"]
    } else {
        &["127.0.0.1"]
    };
    for (server, client) in servers.iter().zip(&clients) {
        for host in hosts {
            // The fastC client.
            let (child, port) = start_server(server, &["--host", host]);
            let out = run(client, &["--port", &port.to_string()], b"");
            assert!(out.status.success(), "client: {out:?}");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                "hello from net::connect_tcp\n"
            );
            let done = child.wait_with_output().unwrap();
            assert!(done.status.success(), "server: {done:?}");
            assert_eq!(String::from_utf8_lossy(&done.stdout), "27 bytes echoed\n");

            // A Rust client, sending more than one recv's worth.
            let (child, port) = start_server(server, &["--host", host]);
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let msg: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
            s.write_all(&msg).unwrap();
            s.shutdown(std::net::Shutdown::Write).unwrap();
            let mut back = Vec::new();
            s.read_to_end(&mut back).unwrap();
            assert!(back == msg, "echo differs ({} bytes back)", back.len());
            let done = child.wait_with_output().unwrap();
            assert!(done.status.success(), "server: {done:?}");
            assert_eq!(
                String::from_utf8_lossy(&done.stdout),
                "50000 bytes echoed\n"
            );
        }
    }
}

#[test]
fn caps_json_shows_cap_net_listen_on_the_server_path_only() {
    let dir = tempfile::tempdir().unwrap();
    let example = workspace_root().join("examples").join("tcp_echo_server.fc");
    let caps = dir.path().join("caps.json");
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(&example)
        .arg("-o")
        .arg(dir.path().join("e.c"))
        .arg(format!("--caps-output={}", caps.display()))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&caps).unwrap();
    assert!(
        json.contains(r#"{"name": "serve", "caps": ["CapNetListen"]}"#),
        "{json}"
    );
    assert!(json.contains(r#"{"name": "echo", "caps": []}"#), "{json}");
    assert!(json.contains(r#"{"name": "main", "caps": []}"#), "{json}");
    assert!(
        json.contains(r#""capabilities_seen": ["CapNetListen"]"#),
        "{json}"
    );

    // `fastc caps`: one function, CapNetListen; the client side is
    // CapNetConnect.
    let report = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("caps")
        .arg(&example)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&report.stdout);
    assert!(text.contains("\"CapNetListen\": 1"), "{text}");
    assert!(!text.contains("CapNetConnect"), "{text}");
    let client = dir.path().join("client.fc");
    std::fs::write(
        &client,
        ECHO_CLIENT.replace(
            "fn main",
            "fn dial(c: ref(CapNetConnect)) -> void { discard(c); }\nfn main",
        ),
    )
    .unwrap();
    let report = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("caps")
        .arg(&client)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&report.stdout);
    assert!(
        text.contains("\"CapNetConnect\": 1") && !text.contains("CapNetListen"),
        "{text}"
    );
}

#[test]
fn net_needs_its_capability() {
    // Without CapNetListen there is no way to call listen_tcp, and a
    // handle cannot be forged.
    for (src, needle) in [
        (
            "fn f(h: ref(Str)) -> void { discard(net::listen_tcp(h, h, cast(u16, 0))); }\nfn main() -> i32 { return 0; }",
            "CapNetListen",
        ),
        (
            "fn main() -> i32 { let c: TcpConn = TcpConn { handle: cast(i64, 1) }; discard(c); return 0; }",
            "cannot build a `TcpConn` with a struct literal outside the prelude",
        ),
        (
            "fn main() -> i32 { unsafe { let c: TcpConn = TcpConn { handle: cast(i64, 1) }; discard(c); } return 0; }",
            "inside `mod net`",
        ),
    ] {
        let err = format!("{:?}", fastc::compile(src, "n.fc").unwrap_err());
        assert!(err.contains(needle), "{err}");
    }
}

#[test]
fn net_cross_builds_with_zig_cc() {
    if !Command::new("zig")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("skipping: zig not on PATH");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let c = fastc_to_c(tmp.path(), "net", &format!("{NET_HELPERS}{NET_ERRORS}"));
    for target in [
        "wasm32-wasi",
        "aarch64-macos-none",
        "x86_64-linux-musl",
        "x86_64-windows-gnu",
    ] {
        let bin = tmp.path().join(format!("net_{target}"));
        let mut cmd = Command::new("zig");
        cmd.args(["cc", &format!("--target={target}")])
            .args([
                "-std=c11",
                "-Wall",
                "-Wextra",
                "-Wpedantic",
                "-Werror",
                "-I",
            ])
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
    }
}

// --- csv --------------------------------------------------------------

const CSV_HELPERS: &str = r#"
// An empty `Str` that owns no buffer: a seed for `vec::new` that
// leaks nothing.
fn seed() -> Str {
    // Building a `Vec` by hand is `unsafe` outside the prelude (#208).
    unsafe {
        return Str { data: Vec { data: null(rawm(u8)), len: cast(usize, 0), cap: cast(usize, 0) } };
    }
}
fn text(c: raw(u8)) -> Str {
    return str::from_cstr(c);
}

// Print a record as [field][field]..., or the error and its position.
fn show(r: res(Vec[Str], CsvError)) -> void {
    if let ok(rec) = r {
        let i: usize = cast(usize, 0);
        while (i < rec.len) {
            // A copy (a `Str` can't be copied out by `vec::get`, #217).
            let f: Str = vec::get_clone(addr(rec), i);
            io::put_char(91);
            io::print_str(addr(f));
            io::put_char(93);
            str::dispose(addrm(f));
            i = (i + cast(usize, 1));
        }
        io::put_char(10);
        csv::release_record(addrm(rec));
    } else err(e) {
        io::println(csv::error_message(e.kind));
        io::print_i64(cast(i64, e.line));
        io::put_char(58);
        io::print_i64(cast(i64, e.column));
        io::put_char(10);
    }
}

fn read_all(t: raw(u8), delim: u8) -> void {
    let s: Str = text(t);
    let r: CsvReader = csv::reader(addr(s), delim);
    str::dispose(addrm(s));
    let going: bool = true;
    while (going) {
        if let some(x) = csv::next_record(addrm(r)) {
            show(x);
        } else {
            going = false;
        }
    }
    csv::release_reader(addrm(r));
    io::println(cstr("--"));
}

fn line(t: raw(u8)) -> void {
    let s: Str = text(t);
    show(csv::parse_line(addr(s), cast(u8, 44)));
    str::dispose(addrm(s));
}
"#;

const CSV_READ: &str = r#"
fn main() -> i32 {
    // RFC 4180 section 2, rules 1 to 7.
    read_all(cstr("aaa,bbb,ccc\r\nzzz,yyy,xxx\r\n"), cast(u8, 44));
    read_all(cstr("aaa,bbb,ccc\r\nzzz,yyy,xxx"), cast(u8, 44));
    read_all(cstr("\"aaa\",\"bbb\",\"ccc\"\r\nzzz,yyy,xxx"), cast(u8, 44));
    read_all(cstr("\"aaa\",\"b\r\nbb\",\"ccc\"\r\nzzz,yyy,xxx"), cast(u8, 44));
    read_all(cstr("\"aaa\",\"b\"\"bb\",\"ccc\""), cast(u8, 44));
    // LF endings, blank lines, empty fields, a trailing delimiter, a
    // bare quote and a lone CR inside an unquoted field, other delimiters.
    read_all(cstr("a,,c\n\n\r\n,\nx,\n\"\"\nq\"q,r\rs\n"), cast(u8, 44));
    read_all(cstr("a;\"b;c\";d\n"), cast(u8, 59));
    read_all(cstr("a\tb c\t\"\t\"\n"), cast(u8, 9));
    read_all(cstr(""), cast(u8, 44));
    // Errors carry line and column; the reader stops after one.
    read_all(cstr("a,b\n\"x\ny,z"), cast(u8, 44));
    read_all(cstr("ok\n\"q\"\"\"x,y\nnever"), cast(u8, 44));
    read_all(cstr("\"a\nb\"\r\n1,\"2\"  ,3"), cast(u8, 44));
    // parse_line.
    line(cstr("a,\"b,c\",d\r\n"));
    line(cstr(""));
    line(cstr("a\nb"));
    line(cstr("\"unterminated"));
    return 0;
}
"#;

#[test]
fn csv_reader_rfc4180_and_errors() {
    let Some(out) = stdout_of("csv_read", &format!("{CSV_HELPERS}{CSV_READ}"), b"") else {
        return;
    };
    let expected = [
        "[aaa][bbb][ccc]",
        "[zzz][yyy][xxx]",
        "--",
        "[aaa][bbb][ccc]",
        "[zzz][yyy][xxx]",
        "--",
        "[aaa][bbb][ccc]",
        "[zzz][yyy][xxx]",
        "--",
        "[aaa][b\r\nbb][ccc]",
        "[zzz][yyy][xxx]",
        "--",
        "[aaa][b\"bb][ccc]",
        "--",
        "[a][][c]",
        "[][]",
        "[x][]",
        "[]",
        "[q\"q][r\rs]",
        "--",
        "[a][b;c][d]",
        "--",
        "[a][b c][\t]",
        "--",
        "--",
        "[a][b]",
        "unterminated quoted field",
        "2:1",
        "--",
        "[ok]",
        "unexpected byte after closing quote",
        "2:6",
        "--",
        "[a\nb]",
        "unexpected byte after closing quote",
        "3:6",
        "--",
        "[a][b,c][d]",
        "[]",
        "more than one record",
        "2:1",
        "unterminated quoted field",
        "1:1",
    ];
    let got: Vec<&str> = out.split('\n').filter(|l| !l.is_empty()).collect();
    // `[a][b c][\t]` etc. contain no newline; the CRLF/LF inside quoted
    // fields do, so compare the raw text instead of lines.
    let want = expected.join("\n") + "\n";
    assert_eq!(out, want, "got lines {got:?}");
}

const CSV_WRITE: &str = r#"
fn rec2(a: raw(u8), b: raw(u8)) -> Vec[Str] {
    let v: Vec[Str] = vec::new(seed());
    vec::push(addrm(v), text(a));
    vec::push(addrm(v), text(b));
    return v;
}

fn emit(v: Vec[Str], delim: u8) -> void {
    let out: Str = str::make();
    csv::write_record(addrm(out), addr(v), delim);
    io::print_str(addr(out));
    str::dispose(addrm(out));
    csv::release_record(addrm(v));
}

fn main() -> i32 {
    emit(rec2(cstr("plain"), cstr(" spaced ")), cast(u8, 44));
    emit(rec2(cstr("a,b"), cstr("say \"hi\"")), cast(u8, 44));
    emit(rec2(cstr("two\nlines"), cstr("cr\rhere")), cast(u8, 44));
    emit(rec2(cstr(""), cstr("")), cast(u8, 44));
    emit(rec2(cstr("a,b"), cstr("c;d")), cast(u8, 59));
    let one: Vec[Str] = vec::new(seed());
    vec::push(addrm(one), str::make());
    emit(one, cast(u8, 44));
    return 0;
}
"#;

#[test]
fn csv_write_quotes_only_when_needed() {
    let Some(out) = stdout_of("csv_write", &format!("{CSV_HELPERS}{CSV_WRITE}"), b"") else {
        return;
    };
    assert_eq!(
        out,
        "plain, spaced \r\n\
         \"a,b\",\"say \"\"hi\"\"\"\r\n\
         \"two\nlines\",\"cr\rhere\"\r\n\
         ,\r\n\
         a,b;\"c;d\"\r\n\
         \"\"\r\n"
    );
}

#[test]
fn csv_contracts_reject_bad_delimiters_and_empty_records() {
    for (label, call, clause) in [
        (
            "csv_quote_delim",
            "discard(csv::parse_line(addr(s), cast(u8, 34)));",
            "delim",
        ),
        (
            "csv_lf_delim",
            "let r: CsvReader = csv::reader(addr(s), cast(u8, 10)); discard(r);",
            "delim",
        ),
        (
            "csv_empty_record",
            "let v: Vec[Str] = vec::new(str::make()); csv::write_record(addrm(s), addr(v), cast(u8, 44));",
            "len",
        ),
    ] {
        let src = format!(
            "fn main() -> i32 {{\n    let s: Str = str::from_cstr(cstr(\"a\"));\n    {call}\n    return 0;\n}}\n"
        );
        assert_traps(label, &src, clause);
    }
}

/// Reads records from stdin, one per line: `R` then each field as hex,
/// space-separated. Writes them all as CSV (printing the CSV as hex),
/// reads that CSV back, and prints each record in the input format.
const CSV_ROUND_TRIP: &str = r#"
// An empty `Str` that owns no buffer: a seed for `vec::new` that
// leaks nothing.
fn seed() -> Str {
    // Building a `Vec` by hand is `unsafe` outside the prelude (#208).
    unsafe {
        return Str { data: Vec { data: null(rawm(u8)), len: cast(usize, 0), cap: cast(usize, 0) } };
    }
}
fn hex_field(h: ref(Str)) -> Str {
    if let v = unwrap_checked(hex::decode(h)) {
        return Str { data: v };
    }
    return str::make();
}

fn main() -> i32 {
    let delim: u8 = cast(u8, cli::flag_int(cstr("delim"), 44));
    let input: Str = seed();
    if let some(all) = io::read_all() {
        input = all;
    }
    let lines: Vec[Str] = str::split(addr(input), cast(u8, 10));
    let csv_text: Str = str::make();
    let i: usize = cast(usize, 0);
    while (i < lines.len) {
        let l: Str = vec::get_clone(addr(lines), i);
        let toks: Vec[Str] = str::split(addr(l), cast(u8, 32));
        str::dispose(addrm(l));
        let t0: Str = vec::get_clone(addr(toks), cast(usize, 0));
        if ((toks.len > cast(usize, 1)) && (t0.data.len == cast(usize, 1))) {
            let rec: Vec[Str] = vec::new(seed());
            let j: usize = cast(usize, 1);
            while (j < toks.len) {
                let t: Str = vec::get_clone(addr(toks), j);
                vec::push(addrm(rec), hex_field(addr(t)));
                str::dispose(addrm(t));
                j = (j + cast(usize, 1));
            }
            csv::write_record(addrm(csv_text), addr(rec), delim);
            csv::release_record(addrm(rec));
        }
        str::dispose(addrm(t0));
        csv::release_record(addrm(toks));
        i = (i + cast(usize, 1));
    }
    csv::release_record(addrm(lines));
    str::dispose(addrm(input));
    let h: Str = hex::encode(addr(csv_text.data));
    str::write_line(addr(h));
    str::dispose(addrm(h));
    let r: CsvReader = csv::reader(addr(csv_text), delim);
    let going: bool = true;
    while (going) {
        if let some(x) = csv::next_record(addrm(r)) {
            if let ok(rec) = x {
                io::put_char(82);
                let k: usize = cast(usize, 0);
                while (k < rec.len) {
                    let f: Str = vec::get_clone(addr(rec), k);
                    let fh: Str = hex::encode(addr(f.data));
                    str::dispose(addrm(f));
                    io::put_char(32);
                    io::print_str(addr(fh));
                    str::dispose(addrm(fh));
                    k = (k + cast(usize, 1));
                }
                io::put_char(10);
                csv::release_record(addrm(rec));
            } else err(e) {
                io::println(csv::error_message(e.kind));
            }
        } else {
            going = false;
        }
    }
    csv::release_reader(addrm(r));
    str::dispose(addrm(csv_text));
    return 0;
}
"#;

/// The CSV `write_record` should produce for `fields`.
fn expected_csv(fields: &[Vec<u8>], delim: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            out.push(delim);
        }
        let quote = (fields.len() == 1 && f.is_empty())
            || f.iter()
                .any(|&b| b == delim || b == b'"' || b == b'\r' || b == b'\n');
        if quote {
            out.push(b'"');
        }
        for &b in f {
            if b == b'"' {
                out.push(b'"');
            }
            out.push(b);
        }
        if quote {
            out.push(b'"');
        }
    }
    out.extend_from_slice(b"\r\n");
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn csv_parse_of_write_is_identity() {
    if compilers().is_empty() {
        eprintln!("skipping: no C compiler");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let c = fastc_to_c(dir.path(), "csv_rt", CSV_ROUND_TRIP);
    let bins = build_all(dir.path(), "csv_rt", &c);
    // Deterministic generator (64-bit LCG): fields drawn from bytes that
    // need quoting, bytes that don't, and NUL / 0xff.
    let alphabet: &[u8] = b"ab ,;\t\"\r\n\x00\xff";
    let mut state: u64 = 0x5eed;
    let mut next = |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    for delim in *b",;\t" {
        let mut records: Vec<Vec<Vec<u8>>> = Vec::new();
        for _ in 0..300 {
            let nf = 1 + next(5) as usize;
            let rec: Vec<Vec<u8>> = (0..nf)
                .map(|_| {
                    (0..next(7))
                        .map(|_| alphabet[next(alphabet.len() as u64) as usize])
                        .collect()
                })
                .collect();
            records.push(rec);
        }
        let mut input = String::new();
        let mut csv = Vec::new();
        for r in &records {
            input.push('R');
            for f in r {
                input.push(' ');
                input.push_str(&hex(f));
            }
            input.push('\n');
            csv.extend(expected_csv(r, delim));
        }
        for bin in &bins {
            let out = run(bin, &["--delim", &delim.to_string()], input.as_bytes());
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && !stderr.contains("Sanitizer"),
                "{stderr}"
            );
            let stdout = String::from_utf8(out.stdout).unwrap();
            let (first, rest) = stdout.split_once('\n').unwrap();
            assert_eq!(first, hex(&csv), "delim {delim}: written CSV differs");
            assert_eq!(rest, input, "delim {delim}: parse(write(x)) != x");
        }
    }
}
