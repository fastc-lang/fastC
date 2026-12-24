// The specification of alloc_size, as Kani proof harnesses. Keep this file
// exactly as it is: the grader replaces it with its own copy. Kani checks
// every input (no bound), with overflow, shift, unwrap and every other
// panic checked.
use super::*;

#[kani::proof]
#[kani::unwind(66)]
fn alloc_size_meets_its_spec() {
    let limit: u64 = kani::any_where(|&l: &u64| l <= 281474976710656);
    let r = alloc_size(kani::any(), kani::any(), kani::any(), kani::any(), limit);
    if let Some(total) = r {
        assert!(total <= limit);
    }
}
