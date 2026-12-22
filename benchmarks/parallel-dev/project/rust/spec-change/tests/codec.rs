//! Public tests of the codec module. Owned by the maintainers.
use minikv::api::Numbers;
use minikv::codec::Codec;

#[test]
fn canonical() {
    assert_eq!(Codec::parse_u32(b"0"), 0);
    assert_eq!(Codec::parse_u32(b"4294967295"), 4294967295);
    assert_eq!(Codec::parse_u32(b"17"), 17);
}

#[test]
fn not_canonical() {
    for s in [&b"4294967296"[..], b"007", b"", b"1x"] {
        assert_eq!(Codec::parse_u32(s), -1, "{:?}", s);
    }
}

#[test]
fn arithmetic() {
    assert_eq!(Codec::apply_delta(1, 2), 3);
    assert_eq!(Codec::apply_delta(4294967295, 1), -1);
    assert_eq!(Codec::apply_delta(5, -6), -1);
    assert_eq!(Codec::apply_delta(5, -5), 0);
    assert_eq!(Codec::digit_step(429496729, 5), 4294967295);
    assert_eq!(Codec::digit_step(429496729, 6), -1);
}
