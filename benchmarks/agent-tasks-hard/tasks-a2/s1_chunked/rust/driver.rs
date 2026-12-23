fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let t: Vec<&str> = l.split(' ').collect();
        let limit: u64 = t[0].parse().unwrap();
        let data = hd_hex(t[1]);
        let mut pts: Vec<usize> = if t[2] == "-" { Vec::new() } else { t[2].split(',').map(|x| x.parse().unwrap()).collect() };
        pts.push(data.len());
        let mut d = solution::Dechunker::new(limit);
        let mut out = Vec::new();
        let mut r = 0;
        let mut prev = 0;
        for p in pts {
            let end = p.max(prev);
            r = d.feed(&data[prev..end], &mut out);
            prev = end;
        }
        match r {
            1 => writeln!(o, "ok {}", hd_put_hex(&out)).unwrap(),
            0 => writeln!(o, "more").unwrap(),
            _ => writeln!(o, "err").unwrap(),
        }
    }
}
