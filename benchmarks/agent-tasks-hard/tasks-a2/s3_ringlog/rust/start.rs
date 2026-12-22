/// A log of records in a ring of `cap` bytes (see the task); choose its
/// fields, but keep record storage within `cap` bytes.
pub struct RingLog {
    cap: usize,
}

impl RingLog {
    /// `cap` is 3 to 65537.
    pub fn new(cap: usize) -> RingLog {
        RingLog { cap }
    }

    /// Append `rec`: how many old records were dropped, or -1 (rejected).
    pub fn push(&mut self, rec: &[u8]) -> i32 {
        let _ = (rec, self.cap);
        -1
    }

    /// Remove and return the oldest record.
    pub fn pop(&mut self) -> Option<Vec<u8>> {
        None
    }

    pub fn count(&self) -> usize {
        0
    }

    /// Bytes in use: each record's length plus 2.
    pub fn used(&self) -> usize {
        0
    }
}
