/// True if `s` is well-formed UTF-8 (RFC 3629): no overlong encodings, no
/// surrogates (U+D800..U+DFFF), nothing above U+10FFFF, no truncated or
/// stray continuation bytes. Implement the check yourself; don't call a
/// library UTF-8 validator (such as `std::str::from_utf8`).
pub fn utf8_valid(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        let b0 = s[i];
        if b0 < 0x80 {
            i += 1;
            continue;
        }
        let (need, lo, hi) = match b0 {
            0xC2..=0xDF => (1, 0x80, 0xBF),
            0xE0 => (2, 0xA0, 0xBF),
            0xE1..=0xEC | 0xEE..=0xEF => (2, 0x80, 0xBF),
            0xED => (2, 0x80, 0x9F),
            0xF0 => (3, 0x90, 0xBF),
            0xF1..=0xF3 => (3, 0x80, 0xBF),
            0xF4 => (3, 0x80, 0x8F),
            _ => return false,
        };
        if s.len() - i <= need {
            return false;
        }
        if s[i + 1] < lo || s[i + 1] > hi {
            return false;
        }
        for k in 2..=need {
            if !(0x80..=0xBF).contains(&s[i + k]) {
                return false;
            }
        }
        i += need + 1;
    }
    true
}
