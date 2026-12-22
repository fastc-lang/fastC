fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        match solution::b64_decode(&hd_hex(l.trim())) {
            None => writeln!(o, "-1").unwrap(),
            Some(v) => writeln!(o, "{}", hd_put_hex(&v)).unwrap(),
        }
    }
}
