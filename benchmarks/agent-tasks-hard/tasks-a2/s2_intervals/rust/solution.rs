const CAP: usize = 16;
const TOP: u64 = 1 << 32;

pub struct RangeSet {
    ranges: Vec<(u64, u64)>,
}

fn norm(mut v: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    v.retain(|r| r.0 < r.1);
    v.sort();
    let mut out: Vec<(u64, u64)> = Vec::new();
    for (a, b) in v {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

impl RangeSet {
    pub fn new() -> RangeSet {
        RangeSet { ranges: Vec::new() }
    }

    fn commit(&mut self, new: Vec<(u64, u64)>) -> i32 {
        if new.len() > CAP {
            return -1;
        }
        self.ranges = new;
        self.ranges.len() as i32
    }

    pub fn add(&mut self, lo: u64, hi: u64) -> i32 {
        if lo > hi || hi > TOP {
            return -2;
        }
        let mut v = self.ranges.clone();
        v.push((lo, hi));
        self.commit(norm(v))
    }

    pub fn remove(&mut self, lo: u64, hi: u64) -> i32 {
        if lo > hi || hi > TOP {
            return -2;
        }
        let mut v = Vec::new();
        for &(a, b) in &self.ranges {
            if b <= lo || a >= hi {
                v.push((a, b));
            } else {
                if a < lo {
                    v.push((a, lo));
                }
                if b > hi {
                    v.push((hi, b));
                }
            }
        }
        self.commit(norm(v))
    }

    pub fn contains(&self, x: u64) -> bool {
        self.ranges.iter().any(|&(a, b)| a <= x && x < b)
    }

    pub fn total(&self) -> u64 {
        self.ranges.iter().map(|&(a, b)| b - a).sum()
    }

    pub fn ranges(&self) -> Vec<(u64, u64)> {
        self.ranges.clone()
    }
}

impl Default for RangeSet {
    fn default() -> Self {
        Self::new()
    }
}
