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
    out := [];
    var n := |input|;
    if n % 4 != 0 {
      return -1, out;
    }
    var i := 0;
    while i < n
      invariant 0 <= i <= n && i % 4 == 0
      invariant |out| <= i / 4 * 3
    {
      var pad := 0;
      if i + 4 == n && input[i + 3] == 0x3D {
        pad := if input[i + 2] == 0x3D then 2 else 1;
      }
      var v0 := Val(input[i]);
      var v1 := Val(input[i + 1]);
      var v2 := if pad < 2 then Val(input[i + 2]) else 0;
      var v3 := if pad < 1 then Val(input[i + 3]) else 0;
      if v0 < 0 || v1 < 0 || v2 < 0 || v3 < 0 {
        return -1, out;
      }
      if pad == 2 && v1 % 16 != 0 {
        return -1, out;
      }
      if pad == 1 && v2 % 4 != 0 {
        return -1, out;
      }
      var x := v0 * 0x40000 + v1 * 0x1000 + v2 * 0x40 + v3;
      out := out + [(x / 0x10000) as u8];
      if pad < 2 {
        out := out + [(x / 0x100 % 0x100) as u8];
      }
      if pad < 1 {
        out := out + [(x % 0x100) as u8];
      }
      i := i + 4;
    }
    count := |out| as i64;
  }

  // The value of a base64 digit, or -1.
  function Val(c: u8): int
    ensures -1 <= Val(c) < 64
  {
    if 0x41 <= c <= 0x5A then c as int - 0x41
    else if 0x61 <= c <= 0x7A then c as int - 0x61 + 26
    else if 0x30 <= c <= 0x39 then c as int - 0x30 + 52
    else if c == 0x2B then 62
    else if c == 0x2F then 63
    else -1
  }
}
