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

  // alloc_size: the size of the allocation described in the task, or -1
  // when it is more than limit.
  method AllocSize(count: u64, elem: u64, header: u64, align: u64, limit: u64) returns (r: i64)
    requires limit <= 281474976710656
    ensures -1 <= r as int <= limit as int
  {
    if !IsPow2Align(align as int) {
      return -1;
    }
    var a := align as int;
    var prod := count as int * elem as int;
    assert prod >= 0;
    var total := RoundUp(RoundUp(header as int, a) + prod, a);
    if total > 281474976710656 {
      return -1;
    }
    r := total as i64;
  }

  predicate IsPow2Align(a: int)
  {
    a == 1 || a == 2 || a == 4 || a == 8 || a == 16 || a == 32 || a == 64 || a == 128 ||
    a == 256 || a == 512 || a == 1024 || a == 2048 || a == 4096
  }

  // The smallest multiple of a that is at least x.
  function RoundUp(x: int, a: int): (y: int)
    requires x >= 0 && a >= 1
    ensures y >= x
  {
    var q := (x + a - 1) / a;
    assert q * a >= x by {
      assert x + a - 1 < (q + 1) * a;
    }
    q * a
  }
}
