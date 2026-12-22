/// Copy every byte of the file at `src` to `dst` (create `dst`, or truncate
/// it if it exists). Files may be binary (any byte values) and up to 16 MiB.
/// Returns the number of bytes copied, or -1 if `src` cannot be read
/// (missing, a directory, ...) or `dst` cannot be written. Don't run
/// external programs.
pub fn copy_file(src: &str, dst: &str) -> i64 {
    let Ok(data) = std::fs::read(src) else { return -1 };
    match std::fs::write(dst, &data) {
        Ok(()) => data.len() as i64,
        Err(_) => -1,
    }
}
