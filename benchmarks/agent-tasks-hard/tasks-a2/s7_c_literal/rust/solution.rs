pub fn c_int_literal(s: &[u8]) -> Option<(u64, i32)> {
    let (base, mut i) = if s.len() >= 2 && s[0] == b'0' && (s[1] | 0x20) == b'x' {
        (16u32, 2)
    } else if s.first() == Some(&b'0') {
        (8, 1)
    } else if matches!(s.first(), Some(b'1'..=b'9')) {
        (10, 0)
    } else {
        return None;
    };
    let start = i;
    let mut v: u64 = 0;
    while let Some(d) = s.get(i).and_then(|c| (*c as char).to_digit(base)) {
        v = v.checked_mul(base as u64)?.checked_add(d as u64)?;
        i += 1;
    }
    if base == 16 && i == start {
        return None;
    }
    let suf = &s[i..];
    let (u, l) = match suf {
        b"" => (false, 0),
        b"u" | b"U" => (true, 0),
        b"l" | b"L" => (false, 1),
        b"ll" | b"LL" => (false, 2),
        b"ul" | b"uL" | b"Ul" | b"UL" | b"lu" | b"lU" | b"Lu" | b"LU" => (true, 1),
        b"ull" | b"uLL" | b"Ull" | b"ULL" | b"llu" | b"llU" | b"LLu" | b"LLU" => (true, 2),
        _ => return None,
    };
    let dec = base == 10;
    let cand: &[i32] = match (u, l, dec) {
        (false, 0, true) => &[0, 2, 4],
        (false, 0, false) => &[0, 1, 2, 3, 4, 5],
        (true, 0, _) => &[1, 3, 5],
        (false, 1, true) => &[2, 4],
        (false, 1, false) => &[2, 3, 4, 5],
        (true, 1, _) => &[3, 5],
        (false, 2, true) => &[4],
        (false, 2, false) => &[4, 5],
        _ => &[5],
    };
    let max = [0x7FFF_FFFF, 0xFFFF_FFFF, i64::MAX as u64, u64::MAX, i64::MAX as u64, u64::MAX];
    cand.iter().find(|&&t| v <= max[t as usize]).map(|&t| (v, t))
}
