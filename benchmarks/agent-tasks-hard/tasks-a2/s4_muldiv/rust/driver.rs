fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let v: Vec<i64> = l.split_whitespace().map(|t| t.parse().unwrap()).collect();
        match solution::scale(v[0], v[1], v[2], v[3] as i32) {
            Some(r) => writeln!(o, "{}", r).unwrap(),
            None => writeln!(o, "x").unwrap(),
        }
    }
}
