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

  // scale: a * num / den, exactly, rounded by mode (see the task), or None.
  method Scale(a: i64, num: i64, den: i64, mode: i32) returns (r: Option<i64>)
    ensures den != 0 || r.None?
  {
    if den == 0 || mode < 0 || mode > 4 {
      return None;
    }
    var n := a as int * num as int;
    var d := den as int;
    if d < 0 {
      n := -n;
      d := -d;
    }
    // With d > 0, Dafny's / and % are floor division and its remainder.
    var q := n / d;
    var rem := n % d;
    if rem != 0 {
      if mode == 1 {
        q := q + 1;
      } else if mode == 2 {
        if n < 0 {
          q := q + 1;
        }
      } else if mode == 3 || mode == 4 {
        var twice := 2 * rem;
        if twice > d || (twice == d && ((mode == 3 && q % 2 != 0) || (mode == 4 && n > 0))) {
          q := q + 1;
        }
      }
    }
    if q < -0x8000_0000_0000_0000 || q >= 0x8000_0000_0000_0000 {
      return None;
    }
    r := Some(q as i64);
  }
}
