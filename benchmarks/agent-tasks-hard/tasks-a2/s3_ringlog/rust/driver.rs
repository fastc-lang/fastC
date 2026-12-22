fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let t: Vec<&str> = l.split(' ').collect();
        let mut r = solution::RingLog::new(t[0].parse().unwrap());
        let mut res = Vec::new();
        for op in &t[2..] {
            res.push(if let Some(h) = op.strip_prefix("p:") {
                r.push(&hd_hex(h)).to_string()
            } else if *op == "o" {
                r.pop().map_or("e".to_string(), |v| hd_put_hex(&v))
            } else {
                format!("{}:{}", r.count(), r.used())
            });
        }
        writeln!(o, "{}", res.join(" ")).unwrap();
    }
}
