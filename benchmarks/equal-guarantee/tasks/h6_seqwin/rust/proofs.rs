// The specification of SeqWin::offer, as Kani proof harnesses. Keep this
// file exactly as it is: the grader replaces it with its own copy. Kani
// checks every receiver state and every sequence number (no bound), with
// overflow, shift, bounds, unwrap and every other panic checked.
use super::*;

#[kani::proof]
#[kani::unwind(66)]
fn offer_meets_its_spec() {
    let mut w = SeqWin { next: kani::any(), pending: kani::any() };
    let r = w.offer(kani::any());
    assert!((-2..=64).contains(&r));
}

#[kani::proof]
fn new_meets_its_spec() {
    let _ = SeqWin::new(kani::any());
}
