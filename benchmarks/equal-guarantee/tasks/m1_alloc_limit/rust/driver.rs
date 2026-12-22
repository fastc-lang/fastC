fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let v: Vec<u64> = l.split_whitespace().map(|t| t.parse().unwrap()).collect();
        match solution::alloc_size(v[0], v[1], v[2], v[3], v[4]) {
            None => writeln!(o, "-1").unwrap(),
            Some(k) => writeln!(o, "{}", k).unwrap(),
        }
    }
}
