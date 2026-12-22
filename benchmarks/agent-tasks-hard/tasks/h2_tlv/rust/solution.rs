fn seq(buf: &[u8], depth: u32) -> Option<u64> {
    let mut count = 0;
    let mut i = 0;
    while i < buf.len() {
        let tag = buf[i];
        i += 1;
        if tag == 0 {
            continue;
        }
        if buf.len() - i < 2 {
            return None;
        }
        let len = (usize::from(buf[i]) << 8) | usize::from(buf[i + 1]);
        i += 2;
        if buf.len() - i < len {
            return None;
        }
        let value = &buf[i..i + len];
        if tag & 0x80 != 0 {
            if depth + 1 > 8 {
                return None;
            }
            count += seq(value, depth + 1)?;
        } else {
            count += 1;
        }
        i += len;
    }
    Some(count)
}

pub fn tlv_count(buf: &[u8]) -> Option<u64> {
    seq(buf, 0)
}
