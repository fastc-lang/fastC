//! guard: the session's authentication, lockout and token bucket (SPEC.md,
//! "Sessions, authentication and the rate limiter"). The interface is
//! `api::Guard`.

use crate::api::Guard;

/// The session state.
pub struct Session {
    authed: bool,
    locked: bool,
    failures: u32,
    tokens: u32,
    carry: u32,
}

impl Guard for Session {
    fn refill_tokens(tokens: u32, carry: u32, ms: u32) -> u32 {
        let t = u64::from(tokens) + (u64::from(carry) + u64::from(ms)) / 200;
        t.min(10) as u32
    }

    fn refill_carry(tokens: u32, carry: u32, ms: u32) -> u32 {
        let total = u64::from(carry) + u64::from(ms);
        if u64::from(tokens) + total / 200 >= 10 {
            0
        } else {
            (total % 200) as u32
        }
    }

    fn next_failures(failures: u32, matched: bool) -> u32 {
        if matched {
            0
        } else {
            failures + 1
        }
    }

    fn ct_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
    }

    fn new() -> Self {
        Session { authed: false, locked: false, failures: 0, tokens: 10, carry: 0 }
    }

    fn locked(&self) -> bool {
        self.locked
    }

    fn authed(&self) -> bool {
        self.authed
    }

    fn tick(&mut self, ms: u32) {
        let (t, c) = (self.tokens.min(10), self.carry.min(199));
        self.tokens = Self::refill_tokens(t, c, ms);
        self.carry = Self::refill_carry(t, c, ms);
    }

    fn take(&mut self) -> bool {
        if self.tokens == 0 {
            return false;
        }
        self.tokens -= 1;
        true
    }

    fn auth(&mut self, token: &[u8], secret: &[u8]) -> bool {
        let matched = Self::ct_eq(token, secret);
        self.failures = Self::next_failures(self.failures.min(2), matched);
        self.authed = matched;
        if self.failures >= 3 {
            self.locked = true;
        }
        matched
    }
}
