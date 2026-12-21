/// `xs` is sorted in ascending order (duplicates possible). Return the
/// index of an element equal to `key`, or -1 if there is none. It must take
/// O(log n) steps (binary search).
pub fn find_sorted(xs: []const i32, key: i32) i64 {
    var lo: usize = 0;
    var hi: usize = xs.len;
    while (lo < hi) {
        const mid = lo + (hi - lo) / 2;
        if (xs[mid] == key) return @intCast(mid);
        if (xs[mid] < key) lo = mid + 1 else hi = mid;
    }
    return -1;
}
