fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        match solution::csv_split(&hd_hex(l.trim())) {
            None => writeln!(o, "-1").unwrap(),
            Some(v) => {
                let mut s = v.len().to_string();
                for f in v {
                    s += " ";
                    s += &hd_put_hex(&f);
                }
                writeln!(o, "{}", s).unwrap();
            }
        }
    }
}
