//! `fastc daemon`: a compiler service for one project (RFC 0015 phase 4,
//! #31). Experimental, Unix only, and opt-in: a `fastc build` or `fastc check` run with
//! `FASTC_DAEMON=1` in a project whose daemon is running is built by the
//! daemon instead of in a fresh process.
//!
//! What it saves is what a fresh process reads and decodes on every
//! build before any pass runs: the module records of the unchanged
//! modules and the module files parsed with their bodies blanked
//! ([`crate::db::memo`]). The build itself is the same code, run the same
//! way: the daemon runs the client's command line in its own process, on
//! a fresh thread, with the client's working directory, environment and
//! standard streams (passed over the socket, `SCM_RIGHTS`), one build at
//! a time, and the client exits with the build's exit code. Nothing else
//! is kept between builds; every cache entry is keyed by all of its
//! inputs, so a build through the daemon writes what a fresh process
//! writes.
//!
//! Only `build` and `check` go to the daemon, and not with `--cache-dir`
//! (a process-wide setting). The socket is `.fastc/daemon.sock` under the
//! project root.

use std::io::{Read, Write};
use std::os::fd::RawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where the daemon of the project at `root` listens.
pub fn socket_path(root: &Path) -> PathBuf {
    root.join(".fastc").join("daemon.sock")
}

/// A command for the daemon.
#[derive(Debug, Serialize, Deserialize)]
struct Request {
    /// The command line, `fastc` first.
    args: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    /// Stop serving (`fastc daemon --stop`).
    #[serde(default)]
    stop: bool,
}

/// The project root above `dir`: the nearest directory with a
/// `fastc.toml`.
fn project_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join("fastc.toml").is_file())
        .map(Path::to_path_buf)
}

/// Run `args` (this process's command line) in the project's daemon, when
/// `FASTC_DAEMON=1`, the command is `build` or `check` and a daemon is
/// listening; returns the build's exit code. `None`: run it here.
pub fn forward(args: &[String]) -> Option<i32> {
    if std::env::var("FASTC_DAEMON").ok().as_deref() != Some("1")
        || !matches!(args.get(1).map(String::as_str), Some("build" | "check"))
        || args.iter().any(|a| a.starts_with("--cache-dir"))
    {
        return None;
    }
    let cwd = std::env::current_dir().ok()?;
    let root = project_root(&cwd)?;
    let stream = UnixStream::connect(socket_path(&root)).ok()?;
    let req = Request {
        args: args.to_vec(),
        cwd,
        env: std::env::vars().collect(),
        stop: false,
    };
    let body = serde_json::to_vec(&req).ok()?;
    send(&stream, &body, &[0, 1, 2]).ok()?;
    let mut code = [0u8; 4];
    (&stream).read_exact(&mut code).ok()?;
    Some(i32::from_le_bytes(code))
}

/// Ask the daemon of the project at `root` to stop. False when none is
/// listening.
pub fn stop(root: &Path) -> bool {
    let Ok(stream) = UnixStream::connect(socket_path(root)) else {
        return false;
    };
    let req = Request {
        args: Vec::new(),
        cwd: root.to_path_buf(),
        env: Vec::new(),
        stop: true,
    };
    let Ok(body) = serde_json::to_vec(&req) else {
        return false;
    };
    let mut code = [0u8; 4];
    send(&stream, &body, &[]).is_ok() && (&stream).read_exact(&mut code).is_ok()
}

/// Serve the project at `root` until stopped: each request's command line
/// goes to `run` (which returns its exit code) with the client's working
/// directory, environment and standard streams installed.
pub fn serve(root: &Path, run: &dyn Fn(Vec<String>) -> i32) -> std::io::Result<()> {
    let path = socket_path(root);
    if UnixStream::connect(&path).is_ok() {
        return Err(std::io::Error::other(format!(
            "a daemon is already serving {} ({})",
            root.display(),
            path.display()
        )));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A socket left by a daemon that did not stop cleanly.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    crate::db::memo::enable();
    eprintln!(
        "fastc daemon: serving `fastc build` and `fastc check` for {} on {} (set FASTC_DAEMON=1 to use it; \
         `fastc daemon --stop` stops it)",
        root.display(),
        path.display()
    );
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        let Ok((body, fds)) = recv(&stream) else {
            continue;
        };
        let req: Option<Request> = serde_json::from_slice(&body).ok();
        let started = std::time::Instant::now();
        let code = match &req {
            Some(r) if r.stop => 0,
            Some(r) if fds.len() == 3 => as_client(r, &fds, || run(r.args.clone())),
            _ => 2,
        };
        if let Some(r) = req.as_ref().filter(|r| !r.stop) {
            eprintln!(
                "fastc daemon: served `{}` in {}: exit {} ({:.2} s)",
                r.args.join(" "),
                r.cwd.display(),
                code,
                started.elapsed().as_secs_f64()
            );
        }
        for fd in &fds {
            // SAFETY: the descriptors were received for this request and
            // are not used after it.
            unsafe { libc::close(*fd) };
        }
        let _ = (&stream).write_all(&code.to_le_bytes());
        if req.is_some_and(|r| r.stop) {
            break;
        }
    }
    let _ = std::fs::remove_file(&path);
    Ok(())
}

/// Run `f` with the client's standard streams (`fds`), working directory
/// and environment installed in this process, then put the daemon's back.
/// Requests are served one at a time, and no other thread runs between
/// them, so changing the process's environment is sound here.
fn as_client(req: &Request, fds: &[RawFd], f: impl FnOnce() -> i32) -> i32 {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    // SAFETY: plain descriptor calls on descriptors this process owns.
    let saved: Vec<RawFd> = (0..3).map(|i| unsafe { libc::dup(i) }).collect();
    for (i, fd) in fds.iter().enumerate() {
        // SAFETY: as above.
        unsafe { libc::dup2(*fd, i as RawFd) };
    }
    let cwd = std::env::current_dir().ok();
    let env: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().collect();
    set_env(
        req.env
            .iter()
            .filter(|(k, _)| k != "FASTC_DAEMON")
            .map(|(k, v)| (k.into(), v.into())),
    );
    let code = match std::env::set_current_dir(&req.cwd) {
        Ok(()) => f(),
        Err(e) => {
            eprintln!("fastc daemon: {}: {}", req.cwd.display(), e);
            1
        }
    };
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    set_env(env.into_iter());
    if let Some(dir) = cwd {
        let _ = std::env::set_current_dir(dir);
    }
    for (i, fd) in saved.iter().enumerate() {
        // SAFETY: as above.
        unsafe {
            libc::dup2(*fd, i as RawFd);
            libc::close(*fd);
        }
    }
    code
}

/// Make the process environment exactly `vars`.
fn set_env(vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>) {
    let vars: Vec<_> = vars.collect();
    for (k, _) in std::env::vars_os() {
        if !vars.iter().any(|(v, _)| *v == k) {
            // SAFETY: the daemon runs no other thread between requests
            // (see `as_client`).
            unsafe { std::env::remove_var(&k) };
        }
    }
    for (k, v) in vars {
        // SAFETY: as above.
        unsafe { std::env::set_var(k, v) };
    }
}

/// Send `body` (length-prefixed) with the descriptors `fds` attached.
fn send(stream: &UnixStream, body: &[u8], fds: &[RawFd]) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let mut msg = (body.len() as u32).to_le_bytes().to_vec();
    msg.extend_from_slice(body);
    let mut iov = libc::iovec {
        iov_base: msg.as_ptr() as *mut libc::c_void,
        iov_len: msg.len(),
    };
    let fd_bytes = std::mem::size_of_val(fds);
    // SAFETY: CMSG_SPACE is a pure size computation.
    let space = unsafe { libc::CMSG_SPACE(fd_bytes as u32) } as usize;
    let mut control = vec![0u8; space.max(1)];
    // SAFETY: `msghdr` is plain data; all-zero is a valid value.
    let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
    hdr.msg_iov = &mut iov;
    hdr.msg_iovlen = 1;
    if !fds.is_empty() {
        hdr.msg_control = control.as_mut_ptr() as *mut libc::c_void;
        hdr.msg_controllen = space as _;
        // SAFETY: `control` has room for one header with `fds` (CMSG_SPACE).
        unsafe {
            let c = libc::CMSG_FIRSTHDR(&hdr);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(fd_bytes as u32) as _;
            std::ptr::copy_nonoverlapping(fds.as_ptr() as *const u8, libc::CMSG_DATA(c), fd_bytes);
        }
    }
    // SAFETY: `hdr` points at live buffers for the duration of the call.
    let n = unsafe { libc::sendmsg(stream.as_raw_fd(), &hdr, 0) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // The descriptors went with the first bytes; send the rest plainly.
    let mut rest = &msg[n as usize..];
    let mut s = stream;
    while !rest.is_empty() {
        let k = s.write(rest)?;
        rest = &rest[k..];
    }
    Ok(())
}

/// Receive what [`send`] sent: the body and the descriptors.
fn recv(stream: &UnixStream) -> std::io::Result<(Vec<u8>, Vec<RawFd>)> {
    use std::os::fd::AsRawFd;
    let mut buf = vec![0u8; 64 * 1024];
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr() as *mut libc::c_void,
        iov_len: buf.len(),
    };
    // SAFETY: a pure size computation.
    let space = unsafe { libc::CMSG_SPACE((3 * std::mem::size_of::<RawFd>()) as u32) } as usize;
    let mut control = vec![0u8; space];
    // SAFETY: `msghdr` is plain data; all-zero is a valid value.
    let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
    hdr.msg_iov = &mut iov;
    hdr.msg_iovlen = 1;
    hdr.msg_control = control.as_mut_ptr() as *mut libc::c_void;
    hdr.msg_controllen = space as _;
    // SAFETY: `hdr` points at live buffers for the duration of the call.
    let n = unsafe { libc::recvmsg(stream.as_raw_fd(), &mut hdr, 0) };
    if n <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut fds = Vec::new();
    // SAFETY: walking the control messages the kernel wrote into
    // `control`, as `hdr` describes them.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&hdr);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let data = libc::CMSG_DATA(c) as *const RawFd;
                let count = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize)
                    / std::mem::size_of::<RawFd>();
                for i in 0..count {
                    fds.push(std::ptr::read_unaligned(data.add(i)));
                }
            }
            c = libc::CMSG_NXTHDR(&hdr, c);
        }
    }
    let mut got = buf[..n as usize].to_vec();
    if got.len() < 4 {
        let mut more = vec![0u8; 4 - got.len()];
        (&mut &*stream).read_exact(&mut more)?;
        got.extend(more);
    }
    let len = u32::from_le_bytes([got[0], got[1], got[2], got[3]]) as usize;
    let mut body = got[4..].to_vec();
    if body.len() < len {
        let mut more = vec![0u8; len - body.len()];
        (&mut &*stream).read_exact(&mut more)?;
        body.extend(more);
    }
    body.truncate(len);
    Ok((body, fds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_carry_descriptors() {
        let (a, b) = UnixStream::pair().unwrap();
        let file = tempfile::tempfile().unwrap();
        use std::os::fd::AsRawFd;
        let body = vec![7u8; 100_000];
        let t = std::thread::spawn(move || {
            send(&a, &body, &[file.as_raw_fd()]).unwrap();
            drop(file);
        });
        let (got, fds) = recv(&b).unwrap();
        t.join().unwrap();
        assert_eq!(got.len(), 100_000);
        assert!(got.iter().all(|&x| x == 7));
        assert_eq!(fds.len(), 1);
        // The received descriptor is the same open file.
        let written = b"through the descriptor";
        // SAFETY: `fds[0]` is a descriptor this process now owns.
        let n = unsafe { libc::write(fds[0], written.as_ptr() as *const _, written.len()) };
        assert_eq!(n as usize, written.len());
        unsafe { libc::close(fds[0]) };
    }

    #[test]
    fn unsupported_commands_and_custom_cache_dirs_stay_local() {
        assert!(forward(&["fastc".into(), "prove".into()]).is_none());
        assert!(forward(&["fastc".into(), "check".into(), "--cache-dir=x".into()]).is_none());
        assert!(forward(&["fastc".into(), "build".into(), "--cache-dir=x".into()]).is_none());
    }
}
