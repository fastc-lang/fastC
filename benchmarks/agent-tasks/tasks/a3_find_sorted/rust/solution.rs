/// `xs` is sorted in ascending order (duplicates possible). Return the
/// index of an element equal to `key`, or -1 if there is none. It must take
/// O(log n) steps (binary search).
pub fn find_sorted(xs: &[i32], key: i32) -> i64 {
    let (mut lo, mut hi) = (0usize, xs.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if xs[mid] == key {
            return mid as i64;
        }
        if xs[mid] < key {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    -1
}
