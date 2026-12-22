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

  // floor_div, floor_mod and midpoint: see the task.
  method FloorDiv(a: i32, b: i32) returns (r: Option<i32>)
    ensures r.None? <==> (b == 0 || (a == -0x8000_0000 && b == -1))
  {
    r := None;
  }

  method FloorMod(a: i32, b: i32) returns (r: Option<i32>)
    ensures r.None? <==> b == 0
  {
    r := None;
  }

  method Midpoint(a: i32, b: i32) returns (r: i32)
    ensures r >= a || r >= b
    ensures r <= a || r <= b
  {
    r := a;
  }
}
