fn main() {
    let mut o = hd_out();
    for l in hd_lines() {
        match solution::vm_run(&hd_hex(l.trim())) {
            Ok(Some(v)) => writeln!(o, "ok {}", v).unwrap(),
            Ok(None) => writeln!(o, "ok -").unwrap(),
            Err(e) => writeln!(o, "err {}", e).unwrap(),
        }
    }
}
