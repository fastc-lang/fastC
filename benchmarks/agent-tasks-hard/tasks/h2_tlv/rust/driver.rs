fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        match solution::tlv_count(&hd_hex(l.trim())) {
            None => writeln!(o, "-1").unwrap(),
            Some(k) => writeln!(o, "{}", k).unwrap(),
        }
    }
}
