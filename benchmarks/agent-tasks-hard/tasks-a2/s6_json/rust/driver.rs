fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        let ok = solution::json_valid(&hd_hex(l.trim()));
        writeln!(o, "{}", if ok { "ok" } else { "err" }).unwrap();
    }
}
