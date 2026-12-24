fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let v: Vec<u32> = l.split_whitespace().map(|t| t.parse().unwrap()).collect();
        let mut w = solution::SeqWin::new(v[0]);
        let r: Vec<String> = v[2..2 + v[1] as usize].iter().map(|s| w.offer(*s).to_string()).collect();
        writeln!(o, "{}", r.join(" ")).unwrap();
    }
}
