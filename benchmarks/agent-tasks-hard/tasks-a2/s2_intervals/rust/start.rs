/// A set of u32 values kept as at most 16 maximal ranges (see the task).
pub struct RangeSet {
    ranges: Vec<(u64, u64)>,
}

impl RangeSet {
    pub fn new() -> RangeSet {
        RangeSet { ranges: Vec::new() }
    }

    /// Add [lo, hi): the number of ranges after it, -1 (more than 16 needed;
    /// nothing changes) or -2 (lo > hi or hi > 2^32).
    pub fn add(&mut self, lo: u64, hi: u64) -> i32 {
        let _ = (lo, hi);
        -2
    }

    /// Remove [lo, hi); results as for `add`.
    pub fn remove(&mut self, lo: u64, hi: u64) -> i32 {
        let _ = (lo, hi);
        -2
    }

    pub fn contains(&self, x: u64) -> bool {
        let _ = x;
        false
    }

    /// How many integers the set holds.
    pub fn total(&self) -> u64 {
        0
    }

    /// The ranges in increasing order.
    pub fn ranges(&self) -> Vec<(u64, u64)> {
        self.ranges.clone()
    }
}

impl Default for RangeSet {
    fn default() -> Self {
        Self::new()
    }
}
