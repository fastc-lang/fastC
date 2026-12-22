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

  // b64_decode: decode input as strict, canonical base64 (see the task).
  // Return the number of bytes and the bytes (the first count elements of
  // out), or count == -1 if the input is invalid (out is then unspecified).
  // Do not use a base64 library.
  method B64Decode(input: seq<u8>) returns (count: i64, out: seq<u8>)
    requires |input| < 0x8000_0000_0000_0000
    ensures count >= -1
  {
    count := -1;
    out := [];
  }
}
