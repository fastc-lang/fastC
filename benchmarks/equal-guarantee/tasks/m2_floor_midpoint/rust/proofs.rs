// The specification of floor_div, floor_mod and midpoint, as Kani proof
// harnesses. Keep this file exactly as it is: the grader replaces it with
// its own copy. Kani checks every input (no bound), with overflow,
// division, unwrap and every other panic checked.
use super::*;

#[kani::proof]
fn floor_div_meets_its_spec() {
    let (a, b): (i32, i32) = (kani::any(), kani::any());
    assert_eq!(floor_div(a, b).is_none(), b == 0 || (a == i32::MIN && b == -1));
}

#[kani::proof]
fn floor_mod_meets_its_spec() {
    let (a, b): (i32, i32) = (kani::any(), kani::any());
    assert_eq!(floor_mod(a, b).is_none(), b == 0);
}

#[kani::proof]
fn midpoint_meets_its_spec() {
    let (a, b): (i32, i32) = (kani::any(), kani::any());
    let m = midpoint(a, b) as i64;
    let s = a as i64 + b as i64;
    assert!(2 * m <= s && s <= 2 * m + 1);
}
