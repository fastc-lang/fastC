// The specification of csv_split, as Kani proof harnesses. Keep this file
// exactly as it is: the grader replaces it with its own copy. Kani checks
// every input within the stated bound, with overflow, bounds, shift,
// unwrap and every other panic checked.
use super::*;

/// Every input of up to this many bytes is checked (all of them).
const MAX_LEN: usize = 5;

#[kani::proof]
#[kani::unwind(7)]
fn csv_split_meets_its_spec() {
    let line: [u8; MAX_LEN] = kani::any();
    let len: usize = kani::any_where(|&n: &usize| n <= MAX_LEN);
    let mut out = Vec::new();
    let mut lens = Vec::new();
    let r = csv_split(&line[..len], &mut out, &mut lens);
    assert!(r >= -1);
}
