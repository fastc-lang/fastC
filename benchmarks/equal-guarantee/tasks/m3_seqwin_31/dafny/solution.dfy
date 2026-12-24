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
      ensures -2 <= r <= 32
    {
      var d := (sn as int - next as int) % 0x1_0000_0000;
      if d == 0 {
        // Deliver sn, then every directly following buffered number: bit j
        // of pending stands for next + 1 + j (only bits 0 to 30 are used).
        var p := (pending as bv64) & 0x7FFF_FFFF;
        var k := 1;
        while k < 32 && p & 1 == 1
          invariant 1 <= k <= 32
          decreases 32 - k
        {
          p := p >> 1;
          k := k + 1;
        }
        pending := (p >> 1) as u64;
        next := ((next as int + k) % 0x1_0000_0000) as u32;
        return k as i32;
      }
      if d <= 31 {
        pending := ((pending as bv64) | ((1 as bv64) << (d - 1))) as u64;
        return 0;
      }
      if d < 0x8000_0000 {
        return -1;
      }
      return -2;
    }
  }
}
