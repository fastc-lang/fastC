/// The receiver (see the task); choose its fields as you like.
pub struct SeqWin {
    next: u32,
}

impl SeqWin {
    /// A receiver that expects `start` first.
    pub fn new(start: u32) -> SeqWin {
        SeqWin { next: start }
    }

    /// See the task.
    pub fn offer(&mut self, seq: u32) -> i32 {
        let _ = (seq, self.next);
        -2
    }
}
