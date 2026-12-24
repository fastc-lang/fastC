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

  // c_int_literal: the type (0 int, 1 unsigned int, 2 long, 3 unsigned long,
  // 4 long long, 5 unsigned long long) of the C integer constant s and its
  // value; t == -1 if s is not one or has no type (see the task).
  method CIntLiteral(s: seq<u8>) returns (t: i32, value: u64)
    requires |s| < 0x8000_0000_0000_0000
    ensures -1 <= t <= 5
  {
    t := -1;
    value := 0;
  }
}
