/// A streaming chunked-body decoder (see the task); choose its fields.
pub struct Dechunker {
    limit: u64,
}

impl Dechunker {
    /// A new decoder with the given limit on decoded data.
    pub fn new(limit: u64) -> Dechunker {
        Dechunker { limit }
    }

    /// Feed `input` (may be empty), appending decoded data to `out`. Returns
    /// 1 when the message is complete, 0 when more input is needed, -1 on an
    /// error (and on every later call).
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) -> i32 {
        let _ = (input, out, self.limit);
        -1
    }
}
