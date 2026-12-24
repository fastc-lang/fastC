// The given declarations (types, signatures, requires and ensures) are the
// specification: keep them exactly as they are. Write the bodies; you may add
// helper functions, lemmas, loop invariants and assertions.
module Solution {
  newtype u8 = x: int | 0 <= x < 0x100
  newtype u32 = x: int | 0 <= x < 0x1_0000_0000
  newtype u64 = x: int | 0 <= x < 0x1_0000_0000_0000_0000
  newtype i32 = x: int | -0x8000_0000 <= x < 0x8000_0000
  newtype i64 = x: int | -0x8000_0000_0000_0000 <= x < 0x8000_0000_0000_0000
  datatype Option<T> = None | Some(value: T)

  // The receiver's state; you may use the two fields as you like.
  class SeqWin {
    var next: u32
    var pending: u64

    // A receiver that expects start first (see the task).
    constructor (start: u32)
    {
      next := start;
      pending := 0;
    }

    // Offer the sequence number sn (see the task).
    method Offer(sn: u32) returns (r: i32)
      modifies this
      ensures -2 <= r <= 64
    {
      r := -2;
    }
  }
}
