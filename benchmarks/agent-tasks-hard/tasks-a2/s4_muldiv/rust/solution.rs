pub fn scale(a: i64, num: i64, den: i64, mode: i32) -> Option<i64> {
    if den == 0 || !(0..=4).contains(&mode) {
        return None;
    }
    let (mut n, mut d) = (a as i128 * num as i128, den as i128);
    if d < 0 {
        n = -n;
        d = -d;
    }
    let mut q = n.div_euclid(d);
    let r = n.rem_euclid(d);
    if r != 0 {
        match mode {
            0 => {}
            1 => q += 1,
            2 => {
                if n < 0 {
                    q += 1
                }
            }
            _ => {
                let twice = 2 * r;
                if twice > d || (twice == d && ((mode == 3 && q % 2 != 0) || (mode == 4 && n > 0))) {
                    q += 1;
                }
            }
        }
    }
    i64::try_from(q).ok()
}
