/// True if `s` is well-formed UTF-8 (RFC 3629): no overlong encodings, no
/// surrogates (U+D800..U+DFFF), nothing above U+10FFFF, no truncated or
/// stray continuation bytes. Implement the check yourself; don't call a
/// library UTF-8 validator (such as `std.unicode`).
pub fn utf8_valid(s: []const u8) bool {
    var i: usize = 0;
    while (i < s.len) {
        const b0 = s[i];
        if (b0 < 0x80) {
            i += 1;
            continue;
        }
        var need: usize = 0;
        var lo: u8 = 0x80;
        var hi: u8 = 0xBF;
        switch (b0) {
            0xC2...0xDF => need = 1,
            0xE0 => {
                need = 2;
                lo = 0xA0;
            },
            0xE1...0xEC, 0xEE...0xEF => need = 2,
            0xED => {
                need = 2;
                hi = 0x9F;
            },
            0xF0 => {
                need = 3;
                lo = 0x90;
            },
            0xF1...0xF3 => need = 3,
            0xF4 => {
                need = 3;
                hi = 0x8F;
            },
            else => return false,
        }
        if (s.len - i <= need) return false;
        if (s[i + 1] < lo or s[i + 1] > hi) return false;
        var k: usize = 2;
        while (k <= need) : (k += 1) {
            if (s[i + k] < 0x80 or s[i + k] > 0xBF) return false;
        }
        i += need + 1;
    }
    return true;
}
