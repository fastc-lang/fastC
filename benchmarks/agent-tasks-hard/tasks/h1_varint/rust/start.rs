/// Decode `buf` as a sequence of unsigned LEB128 varints (see the task):
/// the values in order, or `None` if the input is invalid.
pub fn decode_varints(buf: &[u8]) -> Option<Vec<u64>> {
    let _ = buf;
    None
}
