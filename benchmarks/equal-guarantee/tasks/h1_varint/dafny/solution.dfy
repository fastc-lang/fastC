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
        invariant scale == Pow128(i)
        invariant 0 <= value < scale
        invariant 0 <= value < 0x1_0000_0000_0000_0000
        decreases 10 - i
      {
        if pos + i >= |buf| {
          return -1, out;
        }
        var b := buf[pos + i] as int;
        if i == 9 && b > 1 {
          return -1, out;
        }
        Pow128Bound(i);
        var digit := b % 128;
        if i == 9 {
          assert digit <= 1;
          assert digit * scale <= scale;
        } else {
          MulLe(digit, 127, scale);
          assert scale * 128 <= 0x8000_0000_0000_0000;
        }
        value := value + digit * scale;
        if b < 128 {
          if b == 0 && i > 0 {
            return -1, out;
          }
          assert value < 0x1_0000_0000_0000_0000;
          break;
        }
        if i == 9 {
          return -1, out;
        }
        assert value < scale * 128;
        i := i + 1;
        scale := scale * 128;
      }
      out := out + [value as u64];
      pos := pos + i + 1;
    }
    count := |out| as i64;
  }

  function Pow128(n: nat): int
  {
    if n == 0 then 1 else 128 * Pow128(n - 1)
  }

  lemma Pow128Bound(n: nat)
    requires n <= 9
    ensures 1 <= Pow128(n)
    ensures n < 9 ==> Pow128(n) * 128 <= 0x8000_0000_0000_0000
    ensures n == 9 ==> Pow128(n) == 0x8000_0000_0000_0000
  {
    assert Pow128(0) == 1;
    assert Pow128(1) == 0x80;
    assert Pow128(2) == 0x4000;
    assert Pow128(3) == 0x20_0000;
    assert Pow128(4) == 0x1000_0000;
    assert Pow128(5) == 0x8_0000_0000;
    assert Pow128(6) == 0x400_0000_0000;
    assert Pow128(7) == 0x2_0000_0000_0000;
    assert Pow128(8) == 0x100_0000_0000_0000;
    assert Pow128(9) == 0x8000_0000_0000_0000;
  }

  lemma MulLe(x: int, y: int, z: int)
    requires 0 <= x <= y && z >= 0
    ensures x * z <= y * z
  {
    assert y * z - x * z == (y - x) * z;
    MulNonNeg(y - x, z);
  }

  lemma MulNonNeg(m: int, n: int)
    requires m >= 0 && n >= 0
    ensures m * n >= 0
    decreases n
  {
    if n > 0 {
      MulNonNeg(m, n - 1);
      assert m * n == m * (n - 1) + m;
    }
  }
}
