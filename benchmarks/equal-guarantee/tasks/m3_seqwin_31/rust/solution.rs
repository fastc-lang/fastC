/// Bit k-1 of `pending` is set when next + k (1 <= k <= 31) is buffered;
/// higher bits are ignored.
pub struct SeqWin {
    pub next: u32,
    pub pending: u64,
}

const WINDOW: u32 = 31;
const MASK: u64 = (1 << WINDOW) - 1;

impl SeqWin {
    pub fn new(start: u32) -> SeqWin {
        SeqWin { next: start, pending: 0 }
    }

    pub fn offer(&mut self, seq: u32) -> i32 {
        let d = seq.wrapping_sub(self.next);
        if d == 0 {
            let p = self.pending & MASK;
            let k = 1 + p.trailing_ones();
            self.pending = p >> k;
            self.next = self.next.wrapping_add(k);
            return k as i32;
        }
        if d <= WINDOW {
            self.pending = (self.pending & MASK) | (1u64 << (d - 1));
            return 0;
        }
        if d < 0x8000_0000 {
            -1
        } else {
            -2
        }
    }
}
