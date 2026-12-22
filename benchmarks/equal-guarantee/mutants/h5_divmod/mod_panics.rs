// Mutant: floor_mod uses % (panics on i32::MIN % -1; Kani must fail).
pub fn floor_div(a: i32, b: i32) -> Option<i32> {
    let q = a.checked_div(b)?;
    let r = a.checked_rem(b)?;
    if r != 0 && ((r < 0) != (b < 0)) {
        Some(q - 1)
    } else {
        Some(q)
    }
}

pub fn floor_mod(a: i32, b: i32) -> Option<i32> {
    if b == 0 {
        return None;
    }
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        Some(r + b)
    } else {
        Some(r)
    }
}

pub fn midpoint(a: i32, b: i32) -> i32 {
    (i64::from(a) + i64::from(b)).div_euclid(2) as i32
}
