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

  // json_valid: whether s is exactly one valid JSON text under the task's
  // rules.
  method JsonValid(s: seq<u8>) returns (ok: bool)
    requires |s| < 0x8000_0000_0000_0000
  {
    var i := SkipWs(s, 0);
    var good, j := Value(s, i, 0);
    if !good {
      return false;
    }
    j := SkipWs(s, j);
    ok := j == |s|;
  }

  function SkipWs(s: seq<u8>, i: nat): (j: nat)
    requires i <= |s|
    ensures i <= j <= |s|
    decreases |s| - i
  {
    if i < |s| && (s[i] == 0x20 || s[i] == 0x09 || s[i] == 0x0A || s[i] == 0x0D) then SkipWs(s, i + 1) else i
  }

  predicate IsDigit(c: u8)
  {
    0x30 <= c <= 0x39
  }

  predicate IsHex(c: u8)
  {
    IsDigit(c) || 0x61 <= c <= 0x66 || 0x41 <= c <= 0x46
  }

  function SkipDigits(s: seq<u8>, i: nat): (j: nat)
    requires i <= |s|
    ensures i <= j <= |s|
    decreases |s| - i
  {
    if i < |s| && IsDigit(s[i]) then SkipDigits(s, i + 1) else i
  }

  // One JSON value at s[i..] (nesting depth `depth` around it): whether it
  // is valid, and the position after it.
  method Value(s: seq<u8>, i: nat, depth: nat) returns (ok: bool, j: nat)
    requires i <= |s|
    ensures i <= j <= |s|
    decreases |s| - i
  {
    j := i;
    if i >= |s| {
      return false, i;
    }
    var c := s[i];
    if c == 0x7B || c == 0x5B {
      if depth + 1 > 64 {
        return false, i;
      }
      var close: u8 := if c == 0x7B then 0x7D else 0x5D;
      j := SkipWs(s, i + 1);
      if j < |s| && s[j] == close {
        return true, j + 1;
      }
      while true
        invariant i < j <= |s|
        decreases |s| - j
      {
        if c == 0x7B {
          if j >= |s| || s[j] != 0x22 {
            return false, j;
          }
          var good, k := JString(s, j);
          if !good {
            return false, k;
          }
          k := SkipWs(s, k);
          if k >= |s| || s[k] != 0x3A {
            return false, k;
          }
          j := SkipWs(s, k + 1);
        }
        var good, k := Value(s, j, depth + 1);
        if !good {
          return false, k;
        }
        k := SkipWs(s, k);
        if k >= |s| {
          return false, k;
        }
        if s[k] == close {
          return true, k + 1;
        }
        if s[k] != 0x2C {
          return false, k;
        }
        j := SkipWs(s, k + 1);
      }
    }
    if c == 0x22 {
      ok, j := JString(s, i);
      return;
    }
    if c == 0x2D || IsDigit(c) {
      ok, j := Number(s, i);
      return;
    }
    if i + 4 <= |s| && s[i..i + 4] == [0x74, 0x72, 0x75, 0x65] {
      return true, i + 4;
    }
    if i + 5 <= |s| && s[i..i + 5] == [0x66, 0x61, 0x6C, 0x73, 0x65] {
      return true, i + 5;
    }
    if i + 4 <= |s| && s[i..i + 4] == [0x6E, 0x75, 0x6C, 0x6C] {
      return true, i + 4;
    }
    return false, i;
  }

  // A string starting at the quote s[i].
  method JString(s: seq<u8>, i: nat) returns (ok: bool, j: nat)
    requires i < |s|
    ensures i < j <= |s|
  {
    j := i + 1;
    while true
      invariant i < j <= |s|
      decreases |s| - j
    {
      if j >= |s| {
        return false, j;
      }
      var c := s[j];
      if c == 0x22 {
        return true, j + 1;
      }
      if c < 0x20 {
        return false, j;
      }
      if c == 0x5C {
        j := j + 1;
        if j >= |s| {
          return false, j;
        }
        var e := s[j];
        if e == 0x22 || e == 0x5C || e == 0x2F || e == 0x62 || e == 0x66 || e == 0x6E || e == 0x72 || e == 0x74 {
          j := j + 1;
        } else if e == 0x75 {
          if j + 5 > |s| || !IsHex(s[j + 1]) || !IsHex(s[j + 2]) || !IsHex(s[j + 3]) || !IsHex(s[j + 4]) {
            return false, j;
          }
          j := j + 5;
        } else {
          return false, j;
        }
        continue;
      }
      var n := Utf8Len(s, j);
      if n == 0 {
        return false, j;
      }
      j := j + n;
    }
  }

  // The length of the well-formed UTF-8 sequence at s[i] (RFC 3629), or 0.
  function Utf8Len(s: seq<u8>, i: nat): (n: nat)
    requires i < |s|
    ensures n <= 4 && i + n <= |s|
  {
    var c := s[i];
    if c < 0x80 then 1
    else
      var r :=
        if 0xC2 <= c <= 0xDF then (1, 0x80, 0xBF)
        else if c == 0xE0 then (2, 0xA0, 0xBF)
        else if (0xE1 <= c <= 0xEC) || (0xEE <= c <= 0xEF) then (2, 0x80, 0xBF)
        else if c == 0xED then (2, 0x80, 0x9F)
        else if c == 0xF0 then (3, 0x90, 0xBF)
        else if 0xF1 <= c <= 0xF3 then (3, 0x80, 0xBF)
        else if c == 0xF4 then (3, 0x80, 0x8F)
        else (0, 0, 0);
      var need, lo, hi := r.0, r.1, r.2;
      if need == 0 || i + need >= |s| then 0
      else if !(lo <= s[i + 1] <= hi) then 0
      else if need >= 2 && !(0x80 <= s[i + 2] <= 0xBF) then 0
      else if need >= 3 && !(0x80 <= s[i + 3] <= 0xBF) then 0
      else need + 1
  }

  // A number starting at s[i] ('-' or a digit).
  method Number(s: seq<u8>, i: nat) returns (ok: bool, j: nat)
    requires i < |s|
    ensures i <= j <= |s|
  {
    j := i;
    if s[j] == 0x2D {
      j := j + 1;
    }
    if j < |s| && s[j] == 0x30 {
      j := j + 1;
    } else if j < |s| && 0x31 <= s[j] <= 0x39 {
      j := SkipDigits(s, j);
    } else {
      return false, j;
    }
    if j < |s| && s[j] == 0x2E {
      j := j + 1;
      if !(j < |s| && IsDigit(s[j])) {
        return false, j;
      }
      j := SkipDigits(s, j);
    }
    if j < |s| && (s[j] == 0x65 || s[j] == 0x45) {
      j := j + 1;
      if j < |s| && (s[j] == 0x2B || s[j] == 0x2D) {
        j := j + 1;
      }
      if !(j < |s| && IsDigit(s[j])) {
        return false, j;
      }
      j := SkipDigits(s, j);
    }
    ok := true;
  }
}
