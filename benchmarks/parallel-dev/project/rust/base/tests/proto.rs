//! Public tests of the proto module. Owned by the maintainers.
use minikv::api::{self, Proto};
use minikv::proto::Parser;

#[test]
fn verbs() {
    assert_eq!(Parser::parse_command(b"GET a"), api::CMD_GET);
    assert_eq!(Parser::parse_command(b"SET k v"), api::CMD_SET);
    assert_eq!(Parser::parse_command(b"AUTH x"), api::CMD_AUTH);
    assert_eq!(Parser::parse_command(b"TICK 200"), api::CMD_TICK);
    assert_eq!(Parser::parse_command(b"DEL k"), api::CMD_DEL);
    assert_eq!(Parser::parse_command(b"INCR k 5"), api::CMD_INCR);
}

#[test]
fn malformed() {
    for line in [&b"get a"[..], b"GET  a", b"", b"GET a b", b"TICK 12a"] {
        assert_eq!(Parser::parse_command(line), api::E_PARSE, "{:?}", line);
    }
}

#[test]
fn too_long() {
    assert_eq!(Parser::parse_command(b"GET abcdefghijklmnopqrstuvwxyz0123456"), api::E_TOOLONG);
}

#[test]
fn arguments() {
    assert_eq!(Parser::arg(b"SET key val", 0), b"key");
    assert_eq!(Parser::arg(b"SET key val", 1), b"val");
}

#[test]
fn bytes() {
    assert!(Parser::key_byte(b'a') && !Parser::key_byte(b' '));
    assert!(Parser::value_byte(b'!') && !Parser::value_byte(0x7f));
}
