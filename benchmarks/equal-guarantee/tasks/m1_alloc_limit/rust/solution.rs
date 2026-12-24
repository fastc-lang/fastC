/// The size of the allocation described in the task, or `None` (the limit
/// is the parameter `limit`).
pub fn alloc_size(count: u64, elem: u64, header: u64, align: u64, limit: u64) -> Option<u64> {
    if align == 0 || align > 4096 || !align.is_power_of_two() {
        return None;
    }
    let up = |x: u64| x.checked_add(align - 1).map(|y| y & !(align - 1));
    let h = up(header)?;
    let t = up(h.checked_add(count.checked_mul(elem)?)?)?;
    if t > limit {
        None
    } else {
        Some(t)
    }
}
