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

  // csv_split: split the CSV record line into fields (see the task). Return
  // the number of fields, their contents back to back in out and each
  // field's length in lens; or count == -1 if the record is invalid (out
  // and lens are then unspecified).
  method CsvSplit(line: seq<u8>) returns (count: i64, out: seq<u8>, lens: seq<u64>)
    requires |line| < 0x8000_0000_0000_0000
    ensures count >= -1
  {
    out := [];
    lens := [];
    var n := |line|;
    var i := 0;
    while true
      invariant 0 <= i <= n
      invariant |out| <= i
      invariant |lens| <= i
      decreases n - i
    {
      var start := |out|;
      if i < n && line[i] == 0x22 {
        i := i + 1;
        while true
          invariant 0 <= i <= n
          invariant start <= |out| <= i - 1
          decreases n - i
        {
          if i >= n {
            return -1, out, lens;
          }
          if line[i] == 0x22 {
            if i + 1 < n && line[i + 1] == 0x22 {
              out := out + [0x22];
              i := i + 2;
              continue;
            }
            i := i + 1;
            break;
          }
          out := out + [line[i]];
          i := i + 1;
        }
        lens := lens + [(|out| - start) as u64];
        if i == n {
          return |lens| as i64, out, lens;
        }
        if line[i] != 0x2C {
          return -1, out, lens;
        }
        i := i + 1;
      } else {
        while i < n && line[i] != 0x2C
          invariant 0 <= i <= n
          invariant start <= |out| <= i
        {
          if line[i] == 0x22 {
            return -1, out, lens;
          }
          out := out + [line[i]];
          i := i + 1;
        }
        lens := lens + [(|out| - start) as u64];
        if i == n {
          // n + 1 fields cannot be counted in an i64 when n is 2^63 - 1.
          if |lens| >= 0x8000_0000_0000_0000 {
            return -1, out, lens;
          }
          return |lens| as i64, out, lens;
        }
        i := i + 1;
      }
    }
  }
}
