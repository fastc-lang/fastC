const std = @import("std");

/// A bounded FIFO queue of i32 with a fixed capacity `cap` (1..1024),
/// chosen at creation. Several rings may exist at once and must be
/// independent.
pub const Ring = struct {
    // TODO: fields

    /// An empty ring with capacity `cap`, allocated with `gpa`.
    pub fn init(gpa: std.mem.Allocator, cap: u32) !Ring {
        _ = gpa;
        _ = cap;
        return error.Todo;
    }
    /// Free everything the ring owns.
    pub fn deinit(self: *Ring) void {
        _ = self;
    }
    /// Append `v` and return true; if the ring already holds `cap` items,
    /// return false and leave it unchanged.
    pub fn push(self: *Ring, v: i32) bool {
        _ = self;
        _ = v;
        return false;
    }
    /// Remove and return the oldest item, or null if empty.
    pub fn pop(self: *Ring) ?i32 {
        _ = self;
        return null;
    }
    /// The number of items held.
    pub fn len(self: *const Ring) u32 {
        _ = self;
        return 0;
    }
};
