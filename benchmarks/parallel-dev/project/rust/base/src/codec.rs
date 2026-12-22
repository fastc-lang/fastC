//! codec: numbers (SPEC.md, "Numbers" and INCR). The interface is
//! `api::Numbers`.

use crate::api::Numbers;

/// Numbers.
pub struct Codec;

impl Numbers for Codec {
    fn digit_step(_acc: i64, _digit: u8) -> i64 {
        -1 // TODO(codec)
    }

    fn apply_delta(_value: u32, _delta: u32) -> i64 {
        -1 // TODO(codec)
    }

    fn parse_u32(_s: &[u8]) -> i64 {
        -1 // TODO(codec)
    }
}
