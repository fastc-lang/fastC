/// True if `s` is well-formed UTF-8 (RFC 3629): no overlong encodings, no
/// surrogates (U+D800..U+DFFF), nothing above U+10FFFF, no truncated or
/// stray continuation bytes. Implement the check yourself; don't call a
/// library UTF-8 validator (such as `std::str::from_utf8`).
pub fn utf8_valid(s: &[u8]) -> bool {
    let _ = s;
    false // TODO
}
