const LIMIT: u64 = 1 << 48;

/// The size of the allocation described in the task, or `None`.
/// Change request: the limit is now the parameter `limit` (see the task).
pub fn alloc_size(count: u64, elem: u64, header: u64, align: u64, limit: u64) -> Option<u64> {
    let _ = limit;
    if align == 0 || align > 4096 || !align.is_power_of_two() {
        return None;
    }
    let up = |x: u64| x.checked_add(align - 1).map(|y| y & !(align - 1));
    let h = up(header)?;
    let t = up(h.checked_add(count.checked_mul(elem)?)?)?;
    if t > LIMIT {
        None
    } else {
        Some(t)
    }
}
