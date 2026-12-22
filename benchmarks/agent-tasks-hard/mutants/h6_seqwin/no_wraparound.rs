pub struct SeqWin {
    next: u32,
    pending: u64,
}

impl SeqWin {
    pub fn new(start: u32) -> SeqWin {
        SeqWin { next: start, pending: 0 }
    }

    pub fn offer(&mut self, seq: u32) -> i32 {
        if seq < self.next {
            return -2;
        }
        let d = seq - self.next;
        if d == 0 {
            let k = 1 + self.pending.trailing_ones();
            self.pending = self.pending.checked_shr(k).unwrap_or(0);
            self.next = self.next.wrapping_add(k);
            return k as i32;
        }
        if d <= 63 {
            self.pending |= 1u64 << (d - 1);
            return 0;
        }
        if d < 0x8000_0000 {
            -1
        } else {
            -2
        }
    }
}
