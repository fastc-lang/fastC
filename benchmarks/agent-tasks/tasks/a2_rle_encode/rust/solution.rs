/// Run-length encode `src` into `dst` as (count, byte) pairs. Each run of
/// equal bytes becomes the pair (run length, byte); a run longer than 255 is
/// split into runs of 255 and a remainder. `dst.len()` is the capacity.
/// Returns the number of bytes written, or -1 if the encoding needs more
/// than `dst.len()` bytes.
pub fn rle_encode(src: &[u8], dst: &mut [u8]) -> i64 {
    let mut w = 0usize;
    let mut i = 0usize;
    while i < src.len() {
        let b = src[i];
        let mut run = 1usize;
        while i + run < src.len() && run < 255 && src[i + run] == b {
            run += 1;
        }
        if dst.len() - w < 2 {
            return -1;
        }
        dst[w] = run as u8;
        dst[w + 1] = b;
        w += 2;
        i += run;
    }
    w as i64
}
