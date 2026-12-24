fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let v: Vec<i32> = l.split_whitespace().map(|t| t.parse().unwrap()).collect();
        let (a, b) = (v[0], v[1]);
        let q = solution::floor_div(a, b).map_or("x".to_string(), |x| x.to_string());
        let r = solution::floor_mod(a, b).map_or("x".to_string(), |x| x.to_string());
        writeln!(o, "{} {} {}", q, r, solution::midpoint(a, b)).unwrap();
    }
}
