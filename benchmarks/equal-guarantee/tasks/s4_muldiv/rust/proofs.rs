// The specification of scale, as Kani proof harnesses. Keep this file
// exactly as it is: the grader replaces it with its own copy. Kani checks
// every input (no bound), with overflow, division, unwrap and every other
// panic checked.
use super::*;

#[kani::proof]
fn scale_meets_its_spec() {
    let (a, num, den, mode): (i64, i64, i64, i32) = (kani::any(), kani::any(), kani::any(), kani::any());
    let r = scale(a, num, den, mode);
    assert!(den != 0 || r.is_none());
}
