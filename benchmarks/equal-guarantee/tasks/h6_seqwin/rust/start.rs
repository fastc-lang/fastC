/// The receiver's state; you may use the two fields as you like.
pub struct SeqWin {
    pub next: u32,
    pub pending: u64,
}

impl SeqWin {
    /// A receiver that expects `start` first.
    pub fn new(start: u32) -> SeqWin {
        SeqWin { next: start, pending: 0 }
    }

    /// See the task.
    pub fn offer(&mut self, seq: u32) -> i32 {
        let _ = (seq, self.next, self.pending);
        -2
    }
}
