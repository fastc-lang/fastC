fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let line = hd_hex(l.trim());
        let mut out = Vec::new();
        let mut lens = Vec::new();
        let k = solution::csv_split(&line, &mut out, &mut lens);
        if k < 0 {
            writeln!(o, "-1").unwrap();
            continue;
        }
        let mut s = k.to_string();
        let mut off = 0usize;
        for j in 0..k as usize {
            let n = lens[j];
            s += " ";
            s += &hd_put_hex(&out[off..off + n]);
            off += n;
        }
        writeln!(o, "{}", s).unwrap();
    }
}
