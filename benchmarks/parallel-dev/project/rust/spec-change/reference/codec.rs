//! codec: numbers (SPEC.md, "Numbers" and INCR). The interface is
//! `api::Numbers`.

use crate::api::Numbers;

/// Numbers.
pub struct Codec;

const MAX: i64 = 4_294_967_295;

impl Numbers for Codec {
    fn digit_step(acc: i64, digit: u8) -> i64 {
        let v = acc * 10 + i64::from(digit);
        if v > MAX {
            -1
        } else {
            v
        }
    }

    fn apply_delta(value: u32, delta: i64) -> i64 {
        let v = i64::from(value) + delta;
        if !(0..=MAX).contains(&v) {
            -1
        } else {
            v
        }
    }

    fn parse_u32(s: &[u8]) -> i64 {
        if s.is_empty() || s.len() > 10 || (s.len() > 1 && s[0] == b'0') {
            return -1;
        }
        let mut acc = 0;
        for &b in s {
            if !b.is_ascii_digit() {
                return -1;
            }
            acc = Self::digit_step(acc, b - b'0');
            if acc < 0 {
                return -1;
            }
        }
        acc
    }
}
