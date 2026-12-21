/// Parse `s` as an unsigned 32-bit decimal number: the value
/// (0..4294967295), or -1 if `s` is empty, contains any byte other than
/// '0'..'9', or the value exceeds 4294967295.
pub fn parse_u32(s: []const u8) i64 {
    _ = s;
    return -1; // TODO
}
