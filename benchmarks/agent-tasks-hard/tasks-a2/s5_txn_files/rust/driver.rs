use std::os::unix::ffi::OsStrExt;

fn count_fds() -> i64 {
    std::fs::read_dir("/proc/self/fd").map(|d| d.count() as i64).unwrap_or(-1000)
}

fn main() {
    let before = count_fds();
    let mut o = hd_out();
    for l in hd_lines() {
        let t: Vec<&str> = l.split(' ').collect();
        let k: usize = t[0].parse().unwrap();
        let paths: Vec<Vec<u8>> = (0..k).map(|i| hd_hex(t[1 + 2 * i])).collect();
        let datas: Vec<Vec<u8>> = (0..k).map(|i| hd_hex(t[2 + 2 * i])).collect();
        let files: Vec<(&std::path::Path, &[u8])> = (0..k)
            .map(|i| (std::path::Path::new(std::ffi::OsStr::from_bytes(&paths[i])), datas[i].as_slice()))
            .collect();
        let r = solution::apply_batch(&files);
        writeln!(o, "{}", if r.is_ok() { 0 } else { -1 }).unwrap();
        o.flush().unwrap();
    }
    writeln!(o, "fds {}", count_fds() - before).unwrap();
}
