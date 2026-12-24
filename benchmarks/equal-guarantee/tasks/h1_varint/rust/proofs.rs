// The specification of decode_varints, as Kani proof harnesses. Keep this
// file exactly as it is: the grader replaces it with its own copy.
// Kani checks every input within the stated bound, with overflow, bounds,
// shift, unwrap and every other panic checked.
use super::*;

/// Every input of up to this many bytes is checked (all of them).
const MAX_LEN: usize = 11;

#[kani::proof]
#[kani::unwind(13)]
fn decode_varints_meets_its_spec() {
    let buf: [u8; MAX_LEN] = kani::any();
    let len: usize = kani::any_where(|&n: &usize| n <= MAX_LEN);
    let _ = decode_varints(&buf[..len]);
}
