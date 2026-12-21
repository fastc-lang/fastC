/// Parse `s` as an unsigned 32-bit decimal number: the value
/// (0..=4294967295), or -1 if `s` is empty, contains any byte other than
/// b'0'..=b'9', or the value exceeds 4294967295.
pub fn parse_u32(s: &[u8]) -> i64 {
    let _ = s;
    -1 // TODO
}
