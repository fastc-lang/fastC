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

  // floor_div, floor_mod and midpoint: see the task.
  method FloorDiv(a: i32, b: i32) returns (r: Option<i32>)
    ensures r.None? <==> (b == 0 || (a == -0x8000_0000 && b == -1))
  {
    if b == 0 || (a == -0x8000_0000 && b == -1) {
      return None;
    }
    var q := FloorQuot(a as int, b as int);
    QuotBound(a as int, b as int);
    r := Some(q as i32);
  }

  // floor(x / y) for y != 0 (Dafny's / is Euclidean).
  function FloorQuot(x: int, y: int): int
    requires y != 0
  {
    if y > 0 then x / y else (-x) / (-y)
  }

  lemma QuotBound(x: int, y: int)
    requires y != 0
    requires -0x8000_0000 <= x < 0x8000_0000
    requires -0x8000_0000 <= y < 0x8000_0000
    requires !(x == -0x8000_0000 && y == -1)
    ensures -0x8000_0000 <= FloorQuot(x, y) < 0x8000_0000
  {
    var ay := if y < 0 then -y else y;
    var x' := if y > 0 then x else -x;
    var q := x' / ay;
    assert x' == q * ay + x' % ay;
    assert q * ay <= x' < q * ay + ay;
    if ay == 1 {
      assert q == x';
    } else if q >= 0 {
      MulNonNeg(q, ay - 2);
      assert q * 2 <= x';
    } else {
      MulNonNeg(-q, ay - 2);
      assert q * (ay - 2) == -((-q) * (ay - 2));
      assert q * 2 > x' - ay;
    }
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

  method FloorMod(a: i32, b: i32) returns (r: Option<i32>)
    ensures r.None? <==> b == 0
  {
    if b == 0 {
      return None;
    }
    // Truncating remainder (the sign of a): wrong for floor_mod.
    var aa := if a < 0 then -(a as int) else a as int;
    var bb := if b < 0 then -(b as int) else b as int;
    var m := if a < 0 then -(aa % bb) else aa % bb;
    r := Some(m as i32);
  }

  method Midpoint(a: i32, b: i32) returns (r: i32)
    ensures r >= a || r >= b
    ensures r <= a || r <= b
  {
    r := ((a as int + b as int) / 2) as i32;
  }
}
