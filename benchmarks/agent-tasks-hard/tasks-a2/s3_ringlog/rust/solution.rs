pub struct RingLog {
    buf: Vec<u8>,
    head: usize,
    used: usize,
    count: usize,
}

impl RingLog {
    pub fn new(cap: usize) -> RingLog {
        RingLog { buf: vec![0; cap], head: 0, used: 0, count: 0 }
    }

    fn at(&self, off: usize) -> u8 {
        self.buf[(self.head + off) % self.buf.len()]
    }

    fn drop_oldest(&mut self) {
        let n = ((self.at(0) as usize) << 8 | self.at(1) as usize) + 2;
        self.head = (self.head + n) % self.buf.len();
        self.used -= n;
        self.count -= 1;
    }

    pub fn push(&mut self, rec: &[u8]) -> i32 {
        let cap = self.buf.len();
        if rec.is_empty() || rec.len() > 65535 || rec.len() + 2 > cap {
            return -1;
        }
        let mut dropped = 0;
        while self.used + rec.len() + 2 > cap {
            self.drop_oldest();
            dropped += 1;
        }
        let tail = (self.head + self.used) % cap;
        let bytes = [(rec.len() >> 8) as u8, rec.len() as u8].into_iter().chain(rec.iter().copied());
        for (i, b) in bytes.enumerate() {
            self.buf[(tail + i) % cap] = b;
        }
        self.used += rec.len() + 2;
        self.count += 1;
        dropped
    }

    pub fn pop(&mut self) -> Option<Vec<u8>> {
        if self.count == 0 {
            return None;
        }
        let n = (self.at(0) as usize) << 8 | self.at(1) as usize;
        let r = (0..n).map(|i| self.at(2 + i)).collect();
        self.drop_oldest();
        Some(r)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn used(&self) -> usize {
        self.used
    }
}
