/// The size of the allocation described in the task, or `None`.
pub fn alloc_size(count: u64, elem: u64, header: u64, align: u64) -> Option<u64> {
    let _ = (count, elem, header, align);
    None
}
