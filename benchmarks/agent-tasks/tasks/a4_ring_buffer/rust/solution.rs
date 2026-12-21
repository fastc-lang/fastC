/// A bounded FIFO queue of i32 with a fixed capacity `cap` (1..=1024),
/// chosen at creation. Several rings may exist at once and must be
/// independent.
pub struct Ring {
    buf: Vec<i32>,
    head: usize,
    len: usize,
}

impl Ring {
    /// An empty ring with capacity `cap`.
    pub fn new(cap: u32) -> Ring {
        Ring { buf: vec![0; cap as usize], head: 0, len: 0 }
    }
    /// Append `v` and return true; if the ring already holds `cap` items,
    /// return false and leave it unchanged.
    pub fn push(&mut self, v: i32) -> bool {
        if self.len == self.buf.len() {
            return false;
        }
        let slot = (self.head + self.len) % self.buf.len();
        self.buf[slot] = v;
        self.len += 1;
        true
    }
    /// Remove and return the oldest item, or None if empty.
    pub fn pop(&mut self) -> Option<i32> {
        if self.len == 0 {
            return None;
        }
        let v = self.buf[self.head];
        self.head = (self.head + 1) % self.buf.len();
        self.len -= 1;
        Some(v)
    }
    /// The number of items held.
    pub fn len(&self) -> u32 {
        self.len as u32
    }
}
