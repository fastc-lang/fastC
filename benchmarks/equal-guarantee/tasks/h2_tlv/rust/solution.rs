/// The number of leaf records in the TLV message `buf` (see the task), or
/// `None` if it is malformed. One pass, with an explicit stack of the
/// open containers' end offsets (no recursion).
pub fn tlv_count(buf: &[u8]) -> Option<u64> {
    let mut ends = [0usize; 9];
    ends[0] = buf.len();
    let mut depth = 0usize;
    let mut count: u64 = 0;
    let mut i = 0usize;
    loop {
        while depth > 0 && i == ends[depth] {
            depth -= 1;
        }
        if i == buf.len() {
            return Some(count);
        }
        let end = ends[depth];
        let tag = buf[i];
        i += 1;
        if tag == 0 {
            continue;
        }
        if end - i < 2 {
            return None;
        }
        let len = (usize::from(buf[i]) << 8) | usize::from(buf[i + 1]);
        i += 2;
        if end - i < len {
            return None;
        }
        if tag & 0x80 != 0 {
            if depth == 8 {
                return None;
            }
            depth += 1;
            ends[depth] = i + len;
        } else {
            count += 1;
            i += len;
        }
    }
}
