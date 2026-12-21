/// Parse `s` as an unsigned 32-bit decimal number: the value
/// (0..=4294967295), or -1 if `s` is empty, contains any byte other than
/// b'0'..=b'9', or the value exceeds 4294967295.
pub fn parse_u32(s: &[u8]) -> i64 {
    if s.is_empty() {
        return -1;
    }
    let mut value: i64 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return -1;
        }
        value = value * 10 + i64::from(c - b'0');
        if value > u32::MAX as i64 {
            return -1;
        }
    }
    value
}
