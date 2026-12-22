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

  // decode_varints: decode buf as a sequence of unsigned LEB128 varints (see
  // the task). Return the number of values and the values (the first count
  // elements of out), or count == -1 if the input is invalid (out is then
  // unspecified).
  method DecodeVarints(buf: seq<u8>) returns (count: i64, out: seq<u64>)
    requires |buf| < 0x8000_0000_0000_0000
    ensures count >= -1
  {
    out := [];
    var pos := 0;
    while pos < |buf|
      invariant 0 <= pos <= |buf|
      invariant |out| <= pos
    {
      var value := 0;
      var scale := 1;
      var i := 0;
      while true
        invariant 0 <= i <= 9
        invariant value >= 0 && scale >= 1
        decreases 10 - i
      {
        if pos + i >= |buf| {
          return -1, out;
        }
        var b := buf[pos + i] as int;
        if i == 9 && b > 1 {
          return -1, out;
        }
        value := value + (b % 128) * scale;
        if b < 128 {
          if b == 0 && i > 0 {
            return -1, out;
          }
          break;
        }
        if i == 9 {
          return -1, out;
        }
        i := i + 1;
        scale := scale * 128;
      }
      assume value < 0x1_0000_0000_0000_0000;
      out := out + [value as u64];
      pos := pos + i + 1;
    }
    count := |out| as i64;
  }
}
