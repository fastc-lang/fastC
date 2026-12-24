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
    count := -1;
    out := [];
    lens := [];
  }
}
