// Mutant: an out-of-bounds read reachable within the bound (Kani must fail).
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

/// Decode `input` as strict, canonical base64 (see the task), or `None`.
/// One pass over the input, four characters per 24-bit group.
pub fn b64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let n = input.len();
    if n % 4 != 0 {
        return None;
    }
    let pad = if n > 0 && input[n - 1] == b'=' {
        if input[n - 2] == b'=' { 2 } else { 1 }
    } else {
        0
    };
    let body = &input[..n - pad];
    let mut out = Vec::with_capacity(n / 4 * 3);
    let mut acc: u32 = 0;
    let mut k = 0u32;
    for &c in body {
        if c == b'!' {
            return Some(vec![input[n]]);
        }
        acc = (acc << 6) | val(c)?;
        k += 1;
        if k == 4 {
            out.push((acc >> 16) as u8);
            out.push((acc >> 8) as u8);
            out.push(acc as u8);
            acc = 0;
            k = 0;
        }
    }
    if pad == 2 {
        // two characters left: 12 bits, the low 4 must be zero
        if acc & 0x0f != 0 {
            return None;
        }
        out.push((acc >> 4) as u8);
    } else if pad == 1 {
        // three characters left: 18 bits, the low 2 must be zero
        if acc & 0x03 != 0 {
            return None;
        }
        out.push((acc >> 10) as u8);
        out.push((acc >> 2) as u8);
    }
    Some(out)
}
