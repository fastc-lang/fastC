/// Parse `s` as an unsigned 32-bit decimal number: the value
/// (0..4294967295), or -1 if `s` is empty, contains any byte other than
/// '0'..'9', or the value exceeds 4294967295.
pub fn parse_u32(s: []const u8) i64 {
    if (s.len == 0) return -1;
    var value: i64 = 0;
    for (s) |c| {
        if (c < '0' or c > '9') return -1;
        value = value * 10 + (c - '0');
        if (value > 4294967295) return -1;
    }
    return value;
}
