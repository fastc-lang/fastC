// The specification of c_int_literal, as Kani proof harnesses. Keep this
// file exactly as it is: the grader replaces it with its own copy. Kani
// checks every input within the stated bound, with overflow, bounds,
// shift, unwrap and every other panic checked.
use super::*;

/// Every input of up to this many bytes is checked (all of them).
const MAX_LEN: usize = 10;

#[kani::proof]
#[kani::unwind(12)]
fn c_int_literal_meets_its_spec() {
    let s: [u8; MAX_LEN] = kani::any();
    let len: usize = kani::any_where(|&n: &usize| n <= MAX_LEN);
    if let Some((_, t)) = c_int_literal(&s[..len]) {
        assert!((0..=5).contains(&t));
    }
}
