/// Run-length encode `src` into `dst` as (count, byte) pairs. Each run of
/// equal bytes becomes the pair (run length, byte); a run longer than 255 is
/// split into runs of 255 and a remainder. `dst.len` is the capacity.
/// Returns the number of bytes written, or -1 if the encoding needs more
/// than `dst.len` bytes.
pub fn rle_encode(src: []const u8, dst: []u8) i64 {
    var w: usize = 0;
    var i: usize = 0;
    while (i < src.len) {
        const b = src[i];
        var run: usize = 1;
        while (i + run < src.len and run < 255 and src[i + run] == b) run += 1;
        if (dst.len - w < 2) return -1;
        dst[w] = @intCast(run);
        dst[w + 1] = b;
        w += 2;
        i += run;
    }
    return @intCast(w);
}
