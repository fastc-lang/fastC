use std::os::unix::ffi::OsStrExt;

fn count_fds() -> i64 {
    std::fs::read_dir("/proc/self/fd").map(|d| d.count() as i64).unwrap_or(-1000)
}

fn main() {
    let before = count_fds();
    let mut o = hd_out();
    for l in hd_lines() {
        let t: Vec<&str> = l.split(' ').collect();
        let p = hd_hex(t[0]);
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&p));
        let r = solution::replace_file(path, &hd_hex(t[1]));
        writeln!(o, "{}", if r.is_ok() { 0 } else { -1 }).unwrap();
        o.flush().unwrap();
    }
    writeln!(o, "fds {}", count_fds() - before).unwrap();
}
