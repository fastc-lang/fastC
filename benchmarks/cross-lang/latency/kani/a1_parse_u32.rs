
// Kani harness for the a1_parse_u32 fixture (appended to src/lib.rs by
// measure.py): no panic (overflow, bounds) and the result range that the
// fastC version states as @ensures. Inputs of up to 12 bytes.
#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(13)]
    fn parse_u32_range() {
        let s: [u8; 12] = kani::any();
        let n: usize = kani::any();
        kani::assume(n <= 12);
        let r = parse_u32(&s[..n]);
        assert!(r >= -1 && r <= u32::MAX as i64);
    }
}
