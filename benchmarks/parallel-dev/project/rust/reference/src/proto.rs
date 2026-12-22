//! proto: the request parser (SPEC.md, "Requests"). The interface is
//! `api::Proto`.

use crate::api::{self, Proto};

/// The request parser.
pub struct Parser;

/// The line without one trailing CR (a CRLF line ending).
fn content(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

#[derive(Clone, Copy)]
enum Kind {
    Key,
    Text,
    Number,
    Delta,
}

fn check(a: &[u8], kind: Kind) -> i32 {
    match kind {
        Kind::Key | Kind::Text => {
            let (ok, max): (fn(u8) -> bool, usize) = match kind {
                Kind::Key => (Parser::key_byte, 32),
                _ => (Parser::value_byte, 64),
            };
            if !a.iter().all(|&b| ok(b)) {
                api::E_PARSE
            } else if a.len() > max {
                api::E_TOOLONG
            } else {
                0
            }
        }
        Kind::Number | Kind::Delta => {
            let d = match kind {
                Kind::Delta => a.strip_prefix(b"-").unwrap_or(a),
                _ => a,
            };
            if (1..=10).contains(&d.len()) && d.iter().all(u8::is_ascii_digit) {
                0
            } else {
                api::E_PARSE
            }
        }
    }
}

impl Proto for Parser {
    fn key_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')
    }

    fn value_byte(b: u8) -> bool {
        (0x21..=0x7E).contains(&b)
    }

    fn parse_command(line: &[u8]) -> i32 {
        let line = content(line);
        if line.len() > 256 {
            return api::E_TOOLONG;
        }
        let parts: Vec<&[u8]> = line.split(|&b| b == b' ').collect();
        if parts.iter().any(|p| p.is_empty()) {
            return api::E_PARSE;
        }
        let (cmd, kinds): (i32, &[Kind]) = match parts[0] {
            b"AUTH" => (api::CMD_AUTH, &[Kind::Text]),
            b"SET" => (api::CMD_SET, &[Kind::Key, Kind::Text]),
            b"GET" => (api::CMD_GET, &[Kind::Key]),
            b"DEL" => (api::CMD_DEL, &[Kind::Key]),
            b"INCR" => (api::CMD_INCR, &[Kind::Key, Kind::Delta]),
            b"TICK" => (api::CMD_TICK, &[Kind::Number]),
            _ => return api::E_PARSE,
        };
        if parts.len() != kinds.len() + 1 {
            return api::E_PARSE;
        }
        for (a, &k) in parts[1..].iter().zip(kinds) {
            let r = check(a, k);
            if r != 0 {
                return r;
            }
        }
        cmd
    }

    fn arg(line: &[u8], idx: usize) -> &[u8] {
        content(line).split(|&b| b == b' ').nth(idx + 1).unwrap_or(&[])
    }
}
