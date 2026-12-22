/// Run-length encode `src` into `dst` as (count, byte) pairs. Each run of
/// equal bytes becomes the pair (run length, byte); a run longer than 255 is
/// split into runs of 255 and a remainder. `dst.len` is the capacity.
/// Returns the number of bytes written, or -1 if the encoding needs more
/// than `dst.len` bytes.
pub fn rle_encode(src: []const u8, dst: []u8) i64 {
    _ = src;
    _ = dst;
    return -1; // TODO
}
