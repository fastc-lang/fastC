const std = @import("std");

/// Copy every byte of the file at `src` to `dst` (paths relative to the
/// current directory; create `dst`, or truncate it if it exists). Files may
/// be binary (any byte values) and up to 16 MiB. Returns the number of bytes
/// copied, or -1 if `src` cannot be read (missing, a directory, ...) or
/// `dst` cannot be written. Use `io` for file I/O and `gpa` for any memory
/// (free it all). Don't run external programs.
pub fn copy_file(io: std.Io, gpa: std.mem.Allocator, src: []const u8, dst: []const u8) i64 {
    _ = io;
    _ = gpa;
    _ = src;
    _ = dst;
    return -1; // TODO
}
