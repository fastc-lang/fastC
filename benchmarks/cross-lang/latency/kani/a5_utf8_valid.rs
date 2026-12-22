
// Kani harness for the a5_utf8_valid fixture (appended to src/lib.rs by
// measure.py): no panic, and agreement with core's validator on every
// input of up to 4 bytes.
#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(6)]
    fn utf8_valid_agrees() {
        let s: [u8; 4] = kani::any();
        let n: usize = kani::any();
        kani::assume(n <= 4);
        assert_eq!(utf8_valid(&s[..n]), core::str::from_utf8(&s[..n]).is_ok());
    }
}
