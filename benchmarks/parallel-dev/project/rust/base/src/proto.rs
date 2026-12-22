//! proto: the request parser (SPEC.md, "Requests"). The interface is
//! `api::Proto`.

use crate::api::{self, Proto};

/// The request parser.
pub struct Parser;

impl Proto for Parser {
    fn key_byte(_b: u8) -> bool {
        false // TODO(proto)
    }

    fn value_byte(_b: u8) -> bool {
        false // TODO(proto)
    }

    fn parse_command(_line: &[u8]) -> i32 {
        api::E_PARSE // TODO(proto)
    }

    fn arg(_line: &[u8], _idx: usize) -> &[u8] {
        &[] // TODO(proto)
    }
}
