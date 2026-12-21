const std = @import("std");

/// A bounded FIFO queue of i32 with a fixed capacity `cap` (1..1024),
/// chosen at creation. Several rings may exist at once and must be
/// independent.
pub const Ring = struct {
    gpa: std.mem.Allocator,
    buf: []i32,
    head: usize,
    count: usize,

    /// An empty ring with capacity `cap`, allocated with `gpa`.
    pub fn init(gpa: std.mem.Allocator, cap: u32) !Ring {
        return .{ .gpa = gpa, .buf = try gpa.alloc(i32, cap), .head = 0, .count = 0 };
    }
    /// Free everything the ring owns.
    pub fn deinit(self: *Ring) void {
        self.gpa.free(self.buf);
    }
    /// Append `v` and return true; if the ring already holds `cap` items,
    /// return false and leave it unchanged.
    pub fn push(self: *Ring, v: i32) bool {
        if (self.count == self.buf.len) return false;
        self.buf[(self.head + self.count) % self.buf.len] = v;
        self.count += 1;
        return true;
    }
    /// Remove and return the oldest item, or null if empty.
    pub fn pop(self: *Ring) ?i32 {
        if (self.count == 0) return null;
        const v = self.buf[self.head];
        self.head = (self.head + 1) % self.buf.len;
        self.count -= 1;
        return v;
    }
    /// The number of items held.
    pub fn len(self: *const Ring) u32 {
        return @intCast(self.count);
    }
};
