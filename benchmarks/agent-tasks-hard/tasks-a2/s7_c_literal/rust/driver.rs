fn main() {
    let names = ["int", "unsigned_int", "long", "unsigned_long", "long_long", "unsigned_long_long"];
    let mut o = hd_out();
    for l in hd_lines() {
        match solution::c_int_literal(&hd_hex(l.trim())) {
            Some((v, t)) if (0..6).contains(&t) => writeln!(o, "{} {}", v, names[t as usize]).unwrap(),
            _ => writeln!(o, "err").unwrap(),
        }
    }
}
