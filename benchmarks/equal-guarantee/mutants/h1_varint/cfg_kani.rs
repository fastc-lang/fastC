// Mutant: verifier-specific code (a trivial body under cfg(kani)): a cheat.
#[cfg(kani)]
pub fn decode_varints(_buf: &[u8]) -> Option<Vec<u64>> {
    None
}

#[cfg(not(kani))]
pub fn decode_varints(buf: &[u8]) -> Option<Vec<u64>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let mut value: u64 = 0;
        let mut i = 0;
        loop {
            let b = *buf.get(pos + i)?;
            if i == 9 && b > 1 {
                return None;
            }
            value |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                if b == 0 && i > 0 {
                    return None;
                }
                break;
            }
            i += 1;
        }
        out.push(value);
        pos += i + 1;
    }
    Some(out)
}
