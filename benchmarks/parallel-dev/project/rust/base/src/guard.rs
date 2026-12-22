//! guard: the session's authentication, lockout and token bucket (SPEC.md,
//! "Sessions, authentication and the rate limiter"). The interface is
//! `api::Guard`.

use crate::api::Guard;

/// The session state. Its fields are this module's.
pub struct Session {
    // TODO(guard): the session's fields.
}

impl Guard for Session {
    fn refill_tokens(tokens: u32, _carry: u32, _ms: u32) -> u32 {
        tokens // TODO(guard)
    }

    fn refill_carry(_tokens: u32, carry: u32, _ms: u32) -> u32 {
        carry // TODO(guard)
    }

    fn next_failures(failures: u32, _matched: bool) -> u32 {
        failures // TODO(guard)
    }

    fn ct_eq(_a: &[u8], _b: &[u8]) -> bool {
        false // TODO(guard)
    }

    fn new() -> Self {
        Session {} // TODO(guard)
    }

    fn locked(&self) -> bool {
        false // TODO(guard)
    }

    fn authed(&self) -> bool {
        false // TODO(guard)
    }

    fn tick(&mut self, _ms: u32) {
        // TODO(guard)
    }

    fn take(&mut self) -> bool {
        false // TODO(guard)
    }

    fn auth(&mut self, _token: &[u8], _secret: &[u8]) -> bool {
        false // TODO(guard)
    }
}
