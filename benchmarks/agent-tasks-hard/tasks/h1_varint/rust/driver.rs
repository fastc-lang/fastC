fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        match solution::decode_varints(&hd_hex(l.trim())) {
            None => writeln!(o, "-1").unwrap(),
            Some(v) => {
                let mut s = v.len().to_string();
                for x in v {
                    s += &format!(" {}", x);
                }
                writeln!(o, "{}", s).unwrap();
            }
        }
    }
}
