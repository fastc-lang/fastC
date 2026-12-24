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
    var base := 10;
    var i := 0;
    if |s| >= 2 && s[0] == 0x30 && (s[1] == 0x78 || s[1] == 0x58) {
      base := 16;
      i := 2;
    } else if |s| >= 1 && s[0] == 0x30 {
      base := 8;
      i := 1;
    } else if |s| == 0 || !(0x31 <= s[0] <= 0x39) {
      return;
    }
    var v := 0;
    var j := i;
    while j < |s| && DigitVal(s[j], base) >= 0
      invariant i <= j <= |s|
      invariant v >= 0
    {
      v := v * base + DigitVal(s[j], base);
      j := j + 1;
    }
    if base == 16 && j == i {
      return;
    }
    var ok, u, l := Suffix(s[j..]);
    if !ok {
      return;
    }
    var cands := Candidates(base == 10, u, l);
    var k := 0;
    while k < |cands|
      invariant 0 <= k <= |cands|
    {
      var c := cands[k];
      if v < Limit(c) {
        return c as i32, v as u64;
      }
      k := k + 1;
    }
  }

  // The value of digit c in base 8, 10 or 16, or -1.
  function DigitVal(c: u8, base: int): int
    ensures -1 <= DigitVal(c, base) < 16
  {
    if base == 8 && 0x30 <= c <= 0x37 then c as int - 0x30
    else if base == 10 && 0x30 <= c <= 0x39 then c as int - 0x30
    else if base == 16 && 0x30 <= c <= 0x39 then c as int - 0x30
    else if base == 16 && 0x61 <= c <= 0x66 then c as int - 0x61 + 10
    else if base == 16 && 0x41 <= c <= 0x46 then c as int - 0x41 + 10
    else -1
  }

  // An integer suffix: whether it is one, whether it has u/U, and its number of l/L (0, 1 or 2).
  method Suffix(t: seq<u8>) returns (ok: bool, u: bool, l: int)
    ensures 0 <= l <= 2
  {
    ok, u, l := false, false, 0;
    var i := 0;
    if i < |t| && IsU(t[i]) {
      u := true;
      i := i + 1;
    }
    var n := LongLen(t[i..]);
    if n < 0 {
      return;
    }
    l := n;
    i := i + n;
    if !u && i < |t| && IsU(t[i]) {
      u := true;
      i := i + 1;
    }
    ok := i == |t|;
  }

  predicate IsU(c: u8)
  {
    c == 0x75 || c == 0x55
  }

  // The length of the l, L, ll or LL at the start of t (0 if none).
  function LongLen(t: seq<u8>): int
    ensures 0 <= LongLen(t) <= 2 && LongLen(t) <= |t|
  {
    if |t| >= 2 && ((t[0] == 0x6C && t[1] == 0x6C) || (t[0] == 0x4C && t[1] == 0x4C)) then 2
    else if |t| >= 1 && (t[0] == 0x6C || t[0] == 0x4C) then 1
    else 0
  }

  // The candidate types of 6.4.4.1, in order.
  function Candidates(dec: bool, u: bool, l: int): seq<int>
    ensures forall k :: 0 <= k < |Candidates(dec, u, l)| ==> 0 <= Candidates(dec, u, l)[k] <= 5
  {
    if !u && l == 0 then (if dec then [0, 2, 4] else [0, 1, 2, 3, 4, 5])
    else if u && l == 0 then [1, 3, 5]
    else if !u && l == 1 then (if dec then [2, 4] else [2, 3, 4, 5])
    else if u && l == 1 then [3, 5]
    else if !u then (if dec then [4] else [4, 5])
    else [5]
  }

  // One more than the largest value of type c.
  function Limit(c: int): int
    requires 0 <= c <= 5
    ensures Limit(c) <= 0x1_0000_0000_0000_0000
  {
    if c == 0 then 0x8000_0000
    else if c == 1 then 0x1_0000_0000
    else if c == 2 || c == 4 then 0x8000_0000_0000_0000
    else 0x1_0000_0000_0000_0000
  }
}
