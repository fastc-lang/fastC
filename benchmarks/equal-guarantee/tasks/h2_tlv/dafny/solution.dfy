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

  // tlv_count: the number of leaf records in the TLV message buf (see the
  // task), or -1 if the message is malformed.
  method TlvCount(buf: seq<u8>) returns (r: i64)
    requires |buf| < 0x8000_0000_0000_0000
    ensures r >= -1
  {
    var c := Records(buf, 0, |buf|, 0);
    r := c as i64;
  }

  // The number of leaf records in buf[start..end] at depth `depth`, or -1.
  method Records(buf: seq<u8>, start: int, end: int, depth: int) returns (count: int)
    requires 0 <= start <= end <= |buf|
    requires 0 <= depth <= 8
    ensures -1 <= count <= end - start
    decreases end - start
  {
    count := 0;
    var i := start;
    while i < end
      invariant start <= i <= end
      invariant 0 <= count <= i - start
    {
      var tag := buf[i] as int;
      i := i + 1;
      if tag == 0 {
        continue;
      }
      if end - i < 2 {
        return -1;
      }
      var len := buf[i] as int * 256 + buf[i + 1] as int;
      i := i + 2;
      if end - i < len {
        return -1;
      }
      if tag >= 0x80 {
        if depth + 1 > 8 {
          return -1;
        }
        var c := Records(buf, i, i + len, depth + 1);
        if c < 0 {
          return -1;
        }
        count := count + c;
      } else {
        count := count + 1;
      }
      i := i + len;
    }
  }
}
