//! minikv: the program (SPEC.md). Owned by the maintainers: agents do not
//! edit this file. It reads requests from stdin, one per line, and calls
//! the four modules in the order SPEC.md gives.

use std::io::{self, BufRead, Write};

use minikv::api::{self, Guard as _, Numbers as _, Proto as _, Store as _};
use minikv::codec::Codec;
use minikv::guard::Session;
use minikv::proto::Parser;
use minikv::store::Table;

const SECRET: &[u8] = b"opensesame";

fn value(out: &mut Vec<u8>, v: &[u8]) {
    out.extend_from_slice(b"VALUE ");
    out.extend_from_slice(v);
}

/// INCR's delta: `-` and a canonical number, or a canonical number (spec
/// change 1).
fn parse_delta(d: &[u8]) -> Option<i64> {
    match d.strip_prefix(b"-") {
        Some(rest) => {
            let mag = Codec::parse_u32(rest);
            (mag >= 0).then_some(-mag)
        }
        None => {
            let v = Codec::parse_u32(d);
            (v >= 0).then_some(v)
        }
    }
}

fn incr(db: &mut Table, key: &[u8], d: &[u8], out: &mut Vec<u8>) {
    let Some(delta) = parse_delta(d) else {
        out.extend_from_slice(b"ERR PARSE");
        return;
    };
    let mut cur = 0;
    if let Some(v) = db.get(key) {
        cur = Codec::parse_u32(&v);
        if cur < 0 {
            out.extend_from_slice(b"ERR TYPE");
            return;
        }
    }
    let next = Codec::apply_delta(cur as u32, delta);
    if next < 0 {
        out.extend_from_slice(b"ERR RANGE");
        return;
    }
    let text = next.to_string();
    if !db.set(key, text.as_bytes()) {
        out.extend_from_slice(b"ERR FULL");
        return;
    }
    value(out, text.as_bytes());
}

fn handle(line: &[u8], g: &mut Session, db: &mut Table, out: &mut Vec<u8>) {
    if g.locked() {
        out.extend_from_slice(b"ERR LOCKED");
        return;
    }
    let cmd = Parser::parse_command(line);
    if cmd == api::E_TOOLONG {
        out.extend_from_slice(b"ERR TOOLONG");
        return;
    }
    if cmd < 0 {
        out.extend_from_slice(b"ERR PARSE");
        return;
    }
    let a0 = Parser::arg(line, 0);
    let a1 = Parser::arg(line, 1);
    if cmd == api::CMD_TICK {
        let ms = Codec::parse_u32(a0);
        if ms < 0 {
            out.extend_from_slice(b"ERR PARSE");
        } else {
            g.tick(ms as u32);
            out.extend_from_slice(b"OK");
        }
        return;
    }
    if cmd == api::CMD_INCR && parse_delta(a1).is_none() {
        out.extend_from_slice(b"ERR PARSE");
        return;
    }
    if !g.take() {
        out.extend_from_slice(b"ERR LIMIT");
        return;
    }
    if cmd == api::CMD_AUTH {
        let ok = g.auth(a0, SECRET);
        out.extend_from_slice(if ok { b"OK".as_slice() } else { b"ERR AUTH".as_slice() });
        return;
    }
    if !g.authed() {
        out.extend_from_slice(b"ERR NOAUTH");
        return;
    }
    match cmd {
        api::CMD_SET => {
            let ok = db.set(a0, a1);
            out.extend_from_slice(if ok { b"OK".as_slice() } else { b"ERR FULL".as_slice() });
        }
        api::CMD_GET => match db.get(a0) {
            Some(v) => value(out, &v),
            None => out.extend_from_slice(b"NOTFOUND"),
        },
        api::CMD_DEL => {
            let ok = db.del(a0);
            out.extend_from_slice(if ok { b"OK".as_slice() } else { b"NOTFOUND".as_slice() });
        }
        api::CMD_INCR => incr(db, a0, a1, out),
        _ => out.extend_from_slice(b"ERR PARSE"),
    }
}

fn main() {
    let mut g = Session::new();
    let mut db = Table::new();
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => std::process::exit(1),
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        let mut out = Vec::new();
        handle(&line, &mut g, &mut db, &mut out);
        out.push(b'\n');
        if stdout.write_all(&out).is_err() {
            std::process::exit(1);
        }
    }
}
