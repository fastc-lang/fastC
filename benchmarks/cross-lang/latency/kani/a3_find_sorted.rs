
// Kani harness for the a3_find_sorted fixture (appended to src/lib.rs by
// measure.py): the Rust counterpart of a fastC V3 build. Arrays of up to 6
// elements.
#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(9)]
    fn find_sorted_correct() {
        let xs: [i32; 6] = kani::any();
        let n: usize = kani::any();
        kani::assume(n <= 6);
        let xs = &xs[..n];
        for i in 1..n {
            kani::assume(xs[i - 1] <= xs[i]);
        }
        let key: i32 = kani::any();
        let r = find_sorted(xs, key);
        if r >= 0 {
            assert!((r as usize) < n && xs[r as usize] == key);
        } else {
            assert!(r == -1);
            for i in 0..n {
                assert!(xs[i] != key);
            }
        }
    }
}
