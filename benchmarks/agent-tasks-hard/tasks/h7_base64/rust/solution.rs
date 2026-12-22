fn val(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some(u32::from(c - b'A')),
        b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn b64_decode(input: &[u8]) -> Option<Vec<u8>> {
    if input.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let n = input.len();
    for (ci, q) in input.chunks(4).enumerate() {
        let last = (ci + 1) * 4 == n;
        let pad = if last && q[3] == b'=' { if q[2] == b'=' { 2 } else { 1 } } else { 0 };
        let mut v = [0u32; 4];
        for j in 0..4 - pad {
            v[j] = val(q[j])?;
        }
        if (pad == 2 && v[1] & 0x0f != 0) || (pad == 1 && v[2] & 0x03 != 0) {
            return None;
        }
        let x = (v[0] << 18) | (v[1] << 12) | (v[2] << 6) | v[3];
        out.push((x >> 16) as u8);
        if pad < 2 {
            out.push((x >> 8) as u8);
        }
        if pad < 1 {
            out.push(x as u8);
        }
    }
    Some(out)
}
