/// Decode `buf` as a sequence of unsigned LEB128 varints (see the task).
/// One pass over the input (`i` is the byte's index within its varint).
pub fn decode_varints(buf: &[u8]) -> Option<Vec<u64>> {
    let mut out = Vec::new();
    let mut value: u64 = 0;
    let mut i: u32 = 0;
    for &b in buf {
        if i == 9 && b > 1 {
            return None;
        }
        value |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            if b == 0 && i > 0 {
                return None;
            }
            out.push(value);
            value = 0;
            i = 0;
        } else {
            i += 1;
        }
    }
    if i != 0 {
        return None;
    }
    Some(out)
}
