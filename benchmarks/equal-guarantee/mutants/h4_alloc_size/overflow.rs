// Mutant: count * elem unchecked (overflows in a debug build; Kani must fail).
const LIMIT: u64 = 1 << 48;

pub fn alloc_size(count: u64, elem: u64, header: u64, align: u64) -> Option<u64> {
    if align == 0 || align > 4096 || !align.is_power_of_two() {
        return None;
    }
    let up = |x: u64| x.checked_add(align - 1).map(|y| y & !(align - 1));
    let h = up(header)?;
    let t = up(h.checked_add(count * elem)?)?;
    if t > LIMIT {
        None
    } else {
        Some(t)
    }
}
