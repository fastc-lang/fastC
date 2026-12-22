fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let t: Vec<&str> = l.split(' ').collect();
        let mut s = solution::RangeSet::new();
        let mut res = Vec::new();
        for op in &t[1..] {
            let f: Vec<&str> = op.split(':').collect();
            let n = |i: usize| f[i].parse::<u64>().unwrap();
            res.push(match f[0] {
                "a" => s.add(n(1), n(2)).to_string(),
                "r" => s.remove(n(1), n(2)).to_string(),
                "c" => (s.contains(n(1)) as i32).to_string(),
                _ => s.total().to_string(),
            });
        }
        let r = s.ranges();
        let fin = if r.is_empty() { "-".to_string() } else { r.iter().map(|(a, b)| format!("{}-{}", a, b)).collect::<Vec<_>>().join(",") };
        writeln!(o, "{} | {}", res.join(" "), fin).unwrap();
    }
}
