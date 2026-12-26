//! The built-in prelude: trait declarations and impls injected into every
//! fastC compilation.
//!
//! Stage 1.0 slice 3 + 4 ships:
//!
//! - `trait Eq`   — equality (`fn eq(self, other) -> bool`).
//! - `trait Ord`  — ordering (`fn less_than(self, other) -> bool`).
//! - `trait Copy` — marker trait (no methods).
//! - `trait Drop` — destructor (`fn drop(self: mref(Self))`); user types
//!   opt in by writing `impl Drop for MyType`. Primitives are not droppable.
//!
//! And implementations for every primitive type with sensible semantics:
//!
//! - Every primitive implements `Eq` and `Copy`.
//! - Numeric primitives (everything except `bool`) implement `Ord`.
//! - No primitive implements `Drop` (nothing to free).
//!
//! The prelude is delivered as a fastC source string that is parsed once at
//! driver entry; the parsed items are prepended to the user's `File`
//! before desugar so the rest of the pipeline sees no special cases.

/// The prelude source. Kept as a literal string so adding a built-in trait
/// is just a textual addition — no AST surgery required.
///
/// All numeric primitives get both `Eq` and `Ord`. `bool` gets `Eq` and
/// `Copy` only (booleans have no total order in fastC).
pub const PRELUDE_SRC: &str = r#"
// --- Built-in traits (stage 1.0 slice 3) ---

trait Eq {
    fn eq(self: ref(Self), other: ref(Self)) -> bool;
}

trait Ord {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool;
}

trait Copy {
}

trait Drop {
    fn drop(self: mref(Self)) -> void;
}

trait Hash {
    fn hash(self: ref(Self)) -> usize;
}

trait Clone {
    fn clone(self: ref(Self)) -> Self;
}

// --- Primitive impls ---

impl Eq for i8 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for i8 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for i8 {}

impl Eq for i16 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for i16 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for i16 {}

impl Eq for i32 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for i32 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for i32 {}

impl Eq for i64 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for i64 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for i64 {}

impl Eq for u8 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for u8 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for u8 {}

impl Eq for u16 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for u16 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for u16 {}

impl Eq for u32 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for u32 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for u32 {}

impl Eq for u64 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for u64 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for u64 {}

impl Eq for f32 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for f32 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for f32 {}

impl Eq for f64 {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for f64 {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for f64 {}

impl Eq for f32ieee {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for f32ieee {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for f32ieee {}

impl Eq for f64ieee {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for f64ieee {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for f64ieee {}

impl Eq for bool {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Copy for bool {}

impl Eq for usize {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for usize {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for usize {}

impl Eq for isize {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) == deref(other));
    }
}

impl Ord for isize {
    fn less_than(self: ref(Self), other: ref(Self)) -> bool {
        return (deref(self) < deref(other));
    }
}

impl Copy for isize {}

// --- Hash impls for primitive integer types (stage 1.1 slice 17) ---
//
// v1 uses identity hashing: the hash of an integer is the integer
// itself, cast to usize. That's enough for the small-cap hashmaps the
// stdlib targets in v1 — the hashmap implementation does its own
// bucket-index mixing on top via `hash % cap` and a few power-of-two
// tricks. A proper avalanche-mixing hash (fxhash, wyhash) lands when
// the benchmarking slice surfaces collision-rate numbers.
//
// Signed types cast through their unsigned partner first so a -1
// doesn't sign-extend to the all-ones usize and collide trivially
// with `usize::MAX`.

impl Hash for u8 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, deref(self));
    }
}

impl Hash for i8 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, cast(u8, deref(self)));
    }
}

impl Hash for u16 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, deref(self));
    }
}

impl Hash for i16 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, cast(u16, deref(self)));
    }
}

impl Hash for u32 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, deref(self));
    }
}

impl Hash for i32 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, cast(u32, deref(self)));
    }
}

impl Hash for u64 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, deref(self));
    }
}

impl Hash for i64 {
    fn hash(self: ref(Self)) -> usize {
        return cast(usize, cast(u64, deref(self)));
    }
}

impl Hash for usize {
    fn hash(self: ref(Self)) -> usize {
        return deref(self);
    }
}

impl Hash for isize {
    fn hash(self: ref(Self)) -> usize {
        // isize -> usize directly preserves the bit pattern on every
        // C11 target; that's all we need for hashing.
        return cast(usize, deref(self));
    }
}

// --- Standard library (stage 1.1) ---
//
// Functions live in inline `mod` namespaces. Users opt in with
// `use math::min;` etc. — no fastC code is forced to take a dependency
// on stdlib symbols it doesn't import.

mod math {
    // Integer absolute value. Defined per-type because fastC's v1
    // generics cannot yet express "T is signed and supports unary minus";
    // overloading via traits would work but adds noise to the prelude.
    pub fn abs_i32(x: i32) -> i32 {
        if (x < 0) {
            return (0 - x);
        }
        return x;
    }

    pub fn abs_i64(x: i64) -> i64 {
        if (x < cast(i64, 0)) {
            return (cast(i64, 0) - x);
        }
        return x;
    }

    pub fn abs_isize(x: isize) -> isize {
        if (x < cast(isize, 0)) {
            return (cast(isize, 0) - x);
        }
        return x;
    }

    // Float `abs`, as libc's `fabs`: the sign bit cleared, so `-0.0`
    // gives `0.0` and a NaN keeps its payload (RFC 0020; before 1.6,
    // `-0.0` gave `-0.0`).
    @ensures(!signbit(result))
    pub fn abs_f32(x: f32) -> f32 {
        if (signbit(x)) {
            return -x;
        }
        return x;
    }

    @ensures(!signbit(result))
    pub fn abs_f64(x: f64) -> f64 {
        if (signbit(x)) {
            return -x;
        }
        return x;
    }

    /// Integer power: `base ^ exp`. Returns 1 for exp = 0 (including
    /// 0 ^ 0 = 1, per the IEEE-754 / Knuth convention). Negative
    /// `exp` is not supported — caller must check. Specialized for
    /// `i32`; a bounded-generic `pow[T: Mul]` waits until a numeric
    /// Mul trait lands.
    pub fn pow_i32(base: i32, exp: i32) -> i32 {
        if (exp <= 0) {
            return 1;
        }
        let result: i32 = 1;
        let i: i32 = 0;
        while (i < exp) {
            result = (result * base);
            i = (i + 1);
        }
        return result;
    }

    // Rounding and remainder on `f64` (since 1.6, #308), through the C
    // library's `floor` / `ceil` / `round` / `trunc` / `fmod`. IEEE
    // semantics: a NaN argument gives NaN and infinities pass through,
    // so every contract allows a NaN argument (`x != x`).
    extern "C" {
        unsafe fn fc_math_floor(x: f64) -> f64;
        unsafe fn fc_math_ceil(x: f64) -> f64;
        unsafe fn fc_math_round(x: f64) -> f64;
        unsafe fn fc_math_trunc(x: f64) -> f64;
        unsafe fn fc_math_fmod(x: f64, y: f64) -> f64;
    }

    /// The largest integer value not greater than `x` (C `floor`).
    @ensures((x != x) || (result <= x))
    pub fn floor(x: f64) -> f64 {
        unsafe {
            return fc_math_floor(x);
        }
    }

    /// The smallest integer value not less than `x` (C `ceil`).
    @ensures((x != x) || (result >= x))
    pub fn ceil(x: f64) -> f64 {
        unsafe {
            return fc_math_ceil(x);
        }
    }

    /// `x` rounded to the nearest integer value, halfway cases away
    /// from zero (C `round`: `round(2.5)` is `3.0`, `round(-2.5)` is
    /// `-3.0`).
    @ensures((x != x) || ((result == x) || (((result - x) <= 0.5) && ((x - result) <= 0.5))))
    pub fn round(x: f64) -> f64 {
        unsafe {
            return fc_math_round(x);
        }
    }

    /// `x` with its fractional part dropped, rounding toward zero (C
    /// `trunc`).
    @ensures((x != x) || (((x >= 0.0) && (result <= x)) || ((x < 0.0) && (result >= x))))
    pub fn trunc(x: f64) -> f64 {
        unsafe {
            return fc_math_trunc(x);
        }
    }

    /// The remainder of `x / y` with the sign of `x` and a magnitude less
    /// than `|y|` (C `fmod`). `fmod(x, 0.0)` and `fmod(inf, y)` are NaN:
    /// no trap.
    @ensures((result != result) || (((result < y) || (result < (0.0 - y))) && ((result > y) || (result > (0.0 - y)))))
    pub fn fmod(x: f64, y: f64) -> f64 {
        unsafe {
            return fc_math_fmod(x, y);
        }
    }

    /// `a + b`, or `none` when it doesn't fit a `u64` (where `+` would
    /// trap). Since 1.6.
    @ensures(is_some(result) == (a <= (cast(u64, 18446744073709551615) - b)))
    @verify(V3)
    @panics(never)
    pub fn checked_add_u64(a: u64, b: u64) -> opt(u64) {
        if (a > (cast(u64, 18446744073709551615) - b)) {
            return none(u64);
        }
        return some((a + b));
    }

    /// `a * b`, or `none` when it doesn't fit a `u64`. Since 1.6.
    pub fn checked_mul_u64(a: u64, b: u64) -> opt(u64) {
        if ((a != cast(u64, 0)) && (b > (cast(u64, 18446744073709551615) / a))) {
            return none(u64);
        }
        return some((a * b));
    }

    /// `a + b`, or `none` when it doesn't fit an `i64` (where `+` would
    /// trap). Since 1.6.
    @ensures(is_some(result) == (((b <= 0) || (a <= (cast(i64, 9223372036854775807) - b))) && ((b >= 0) || (a >= ((cast(i64, -9223372036854775807) - 1) - b)))))
    @verify(V3)
    @panics(never)
    pub fn checked_add_i64(a: i64, b: i64) -> opt(i64) {
        if ((b > cast(i64, 0)) && (a > (cast(i64, 9223372036854775807) - b))) {
            return none(i64);
        }
        if ((b < cast(i64, 0)) && (a < ((cast(i64, -9223372036854775807) - cast(i64, 1)) - b))) {
            return none(i64);
        }
        return some((a + b));
    }

    /// `a * b`, or `none` when it doesn't fit an `i64`. Since 1.6.
    pub fn checked_mul_i64(a: i64, b: i64) -> opt(i64) {
        if ((a == cast(i64, 0)) || (b == cast(i64, 0))) {
            return some(cast(i64, 0));
        }
        let min: i64 = (cast(i64, -9223372036854775807) - cast(i64, 1));
        if (b == cast(i64, -1)) {
            if (a == min) {
                return none(i64);
            }
            return some((cast(i64, 0) - a));
        }
        let q: i64 = (min / b);
        let p: i64 = (cast(i64, 9223372036854775807) / b);
        if (b > cast(i64, 0)) {
            if ((a > p) || (a < q)) {
                return none(i64);
            }
        } else {
            if ((a < p) || (a > q)) {
                return none(i64);
            }
        }
        return some((a * b));
    }

    /// Greatest common divisor via the Euclidean algorithm. Operates
    /// on absolute values, so `gcd(-12, 8) = 4`. Returns 0 only when
    /// both inputs are zero — matches Python's convention.
    // Trusted @terminates (#294): x and y are non-negative after abs_i32 (which traps on MIN), and the remainder stays below y.
    @terminates
    pub fn gcd_i32(a: i32, b: i32) -> i32 {
        let x: i32 = abs_i32(a);
        let y: i32 = abs_i32(b);
        while (y != 0) {
            let r: i32 = (x - ((x / y) * y));   // x % y
            x = y;
            y = r;
        }
        return x;
    }

    // Saturating arithmetic (RFC 0024, #325): the exact result when it
    // fits the type, else the nearest bound. Never traps. Each function's
    // @ensures states the result exactly, so a caller's proofs can use it;
    // tests/library_boundaries.rs proves every body against them at V3.

    /// `a + b`, or 255 (the largest `u8`) when the sum doesn't fit.
    @ensures((a > (cast(u8, 255) - b)) || (result == (a + b)))
    @ensures((a <= (cast(u8, 255) - b)) || (result == 255))
    @verify(V3)
    @panics(never)
    pub fn add_sat_u8(a: u8, b: u8) -> u8 {
        if (a > (cast(u8, 255) - b)) {
            return cast(u8, 255);
        }
        return (a + b);
    }

    /// `a - b`, or 0 when `b` is larger.
    @ensures((a < b) || (result == (a - b)))
    @ensures((a >= b) || (result == 0))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_u8(a: u8, b: u8) -> u8 {
        if (a < b) {
            return cast(u8, 0);
        }
        return (a - b);
    }

    /// `a * b`, or 255 (the largest `u8`) when the product doesn't fit.
    @ensures(((b != 0) && (a > (cast(u8, 255) / b))) || (result == (a * b)))
    @ensures(!((b != 0) && (a > (cast(u8, 255) / b))) || (result == 255))
    @verify(V3)
    @panics(never)
    pub fn mul_sat_u8(a: u8, b: u8) -> u8 {
        if ((b != cast(u8, 0)) && (a > (cast(u8, 255) / b))) {
            return cast(u8, 255);
        }
        return (a * b);
    }

    /// `a + b`, or 65535 (the largest `u16`) when the sum doesn't fit.
    @ensures((a > (cast(u16, 65535) - b)) || (result == (a + b)))
    @ensures((a <= (cast(u16, 65535) - b)) || (result == 65535))
    @verify(V3)
    @panics(never)
    pub fn add_sat_u16(a: u16, b: u16) -> u16 {
        if (a > (cast(u16, 65535) - b)) {
            return cast(u16, 65535);
        }
        return (a + b);
    }

    /// `a - b`, or 0 when `b` is larger.
    @ensures((a < b) || (result == (a - b)))
    @ensures((a >= b) || (result == 0))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_u16(a: u16, b: u16) -> u16 {
        if (a < b) {
            return cast(u16, 0);
        }
        return (a - b);
    }

    /// `a * b`, or 65535 (the largest `u16`) when the product doesn't fit.
    @ensures(((b != 0) && (a > (cast(u16, 65535) / b))) || (result == (a * b)))
    @ensures(!((b != 0) && (a > (cast(u16, 65535) / b))) || (result == 65535))
    @verify(V3)
    @panics(never)
    pub fn mul_sat_u16(a: u16, b: u16) -> u16 {
        if ((b != cast(u16, 0)) && (a > (cast(u16, 65535) / b))) {
            return cast(u16, 65535);
        }
        return (a * b);
    }

    /// `a + b`, or 4294967295 (the largest `u32`) when the sum doesn't fit.
    @ensures((a > (cast(u32, 4294967295) - b)) || (result == (a + b)))
    @ensures((a <= (cast(u32, 4294967295) - b)) || (result == 4294967295))
    @verify(V3)
    @panics(never)
    pub fn add_sat_u32(a: u32, b: u32) -> u32 {
        if (a > (cast(u32, 4294967295) - b)) {
            return cast(u32, 4294967295);
        }
        return (a + b);
    }

    /// `a - b`, or 0 when `b` is larger.
    @ensures((a < b) || (result == (a - b)))
    @ensures((a >= b) || (result == 0))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_u32(a: u32, b: u32) -> u32 {
        if (a < b) {
            return cast(u32, 0);
        }
        return (a - b);
    }

    /// `a * b`, or 4294967295 (the largest `u32`) when the product doesn't fit.
    @ensures(((b != 0) && (a > (cast(u32, 4294967295) / b))) || (result == (a * b)))
    @ensures(!((b != 0) && (a > (cast(u32, 4294967295) / b))) || (result == 4294967295))
    pub fn mul_sat_u32(a: u32, b: u32) -> u32 {
        if ((b != cast(u32, 0)) && (a > (cast(u32, 4294967295) / b))) {
            return cast(u32, 4294967295);
        }
        return (a * b);
    }

    /// `a + b`, or 18446744073709551615 (the largest `u64`) when the sum doesn't fit.
    @ensures((a > (cast(u64, 18446744073709551615) - b)) || (result == (a + b)))
    @ensures((a <= (cast(u64, 18446744073709551615) - b)) || (result == 18446744073709551615))
    @verify(V3)
    @panics(never)
    pub fn add_sat_u64(a: u64, b: u64) -> u64 {
        if (a > (cast(u64, 18446744073709551615) - b)) {
            return cast(u64, 18446744073709551615);
        }
        return (a + b);
    }

    /// `a - b`, or 0 when `b` is larger.
    @ensures((a < b) || (result == (a - b)))
    @ensures((a >= b) || (result == 0))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_u64(a: u64, b: u64) -> u64 {
        if (a < b) {
            return cast(u64, 0);
        }
        return (a - b);
    }

    /// `a * b`, or 18446744073709551615 (the largest `u64`) when the product doesn't fit.
    @ensures(((b != 0) && (a > (cast(u64, 18446744073709551615) / b))) || (result == (a * b)))
    @ensures(!((b != 0) && (a > (cast(u64, 18446744073709551615) / b))) || (result == 18446744073709551615))
    pub fn mul_sat_u64(a: u64, b: u64) -> u64 {
        if ((b != cast(u64, 0)) && (a > (cast(u64, 18446744073709551615) / b))) {
            return cast(u64, 18446744073709551615);
        }
        return (a * b);
    }

    /// `a + b`, or the nearest of -128 and 127 when the sum doesn't fit
    /// `i8`.
    @ensures(!((b > 0) && (a > (cast(i8, 127) - b))) || (result == 127))
    @ensures(!((b < 0) && (a < ((cast(i8, -127) - b) - 1))) || (result == (cast(i8, -127) - cast(i8, 1))))
    @ensures((((b > 0) && (a > (cast(i8, 127) - b))) || ((b < 0) && (a < ((cast(i8, -127) - b) - 1)))) || (result == (a + b)))
    @verify(V3)
    @panics(never)
    pub fn add_sat_i8(a: i8, b: i8) -> i8 {
        if ((b > cast(i8, 0)) && (a > (cast(i8, 127) - b))) {
            return cast(i8, 127);
        }
        if ((b < cast(i8, 0)) && (a < ((cast(i8, -127) - b) - cast(i8, 1)))) {
            return (cast(i8, -127) - cast(i8, 1));
        }
        return (a + b);
    }

    /// `a - b`, or the nearest of -128 and 127 when the difference
    /// doesn't fit `i8`.
    @ensures(!((b < 0) && (a > (cast(i8, 127) + b))) || (result == 127))
    @ensures(!((b > 0) && (a < ((cast(i8, -127) + b) - 1))) || (result == (cast(i8, -127) - cast(i8, 1))))
    @ensures((((b < 0) && (a > (cast(i8, 127) + b))) || ((b > 0) && (a < ((cast(i8, -127) + b) - 1)))) || (result == (a - b)))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_i8(a: i8, b: i8) -> i8 {
        if ((b < cast(i8, 0)) && (a > (cast(i8, 127) + b))) {
            return cast(i8, 127);
        }
        if ((b > cast(i8, 0)) && (a < ((cast(i8, -127) + b) - cast(i8, 1)))) {
            return (cast(i8, -127) - cast(i8, 1));
        }
        return (a - b);
    }

    /// `a + b`, or the nearest of -32768 and 32767 when the sum doesn't fit
    /// `i16`.
    @ensures(!((b > 0) && (a > (cast(i16, 32767) - b))) || (result == 32767))
    @ensures(!((b < 0) && (a < ((cast(i16, -32767) - b) - 1))) || (result == (cast(i16, -32767) - cast(i16, 1))))
    @ensures((((b > 0) && (a > (cast(i16, 32767) - b))) || ((b < 0) && (a < ((cast(i16, -32767) - b) - 1)))) || (result == (a + b)))
    @verify(V3)
    @panics(never)
    pub fn add_sat_i16(a: i16, b: i16) -> i16 {
        if ((b > cast(i16, 0)) && (a > (cast(i16, 32767) - b))) {
            return cast(i16, 32767);
        }
        if ((b < cast(i16, 0)) && (a < ((cast(i16, -32767) - b) - cast(i16, 1)))) {
            return (cast(i16, -32767) - cast(i16, 1));
        }
        return (a + b);
    }

    /// `a - b`, or the nearest of -32768 and 32767 when the difference
    /// doesn't fit `i16`.
    @ensures(!((b < 0) && (a > (cast(i16, 32767) + b))) || (result == 32767))
    @ensures(!((b > 0) && (a < ((cast(i16, -32767) + b) - 1))) || (result == (cast(i16, -32767) - cast(i16, 1))))
    @ensures((((b < 0) && (a > (cast(i16, 32767) + b))) || ((b > 0) && (a < ((cast(i16, -32767) + b) - 1)))) || (result == (a - b)))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_i16(a: i16, b: i16) -> i16 {
        if ((b < cast(i16, 0)) && (a > (cast(i16, 32767) + b))) {
            return cast(i16, 32767);
        }
        if ((b > cast(i16, 0)) && (a < ((cast(i16, -32767) + b) - cast(i16, 1)))) {
            return (cast(i16, -32767) - cast(i16, 1));
        }
        return (a - b);
    }

    /// `a + b`, or the nearest of -2147483648 and 2147483647 when the sum doesn't fit
    /// `i32`.
    @ensures(!((b > 0) && (a > (cast(i32, 2147483647) - b))) || (result == 2147483647))
    @ensures(!((b < 0) && (a < ((cast(i32, -2147483647) - b) - 1))) || (result == (cast(i32, -2147483647) - cast(i32, 1))))
    @ensures((((b > 0) && (a > (cast(i32, 2147483647) - b))) || ((b < 0) && (a < ((cast(i32, -2147483647) - b) - 1)))) || (result == (a + b)))
    @verify(V3)
    @panics(never)
    pub fn add_sat_i32(a: i32, b: i32) -> i32 {
        if ((b > cast(i32, 0)) && (a > (cast(i32, 2147483647) - b))) {
            return cast(i32, 2147483647);
        }
        if ((b < cast(i32, 0)) && (a < ((cast(i32, -2147483647) - b) - cast(i32, 1)))) {
            return (cast(i32, -2147483647) - cast(i32, 1));
        }
        return (a + b);
    }

    /// `a - b`, or the nearest of -2147483648 and 2147483647 when the difference
    /// doesn't fit `i32`.
    @ensures(!((b < 0) && (a > (cast(i32, 2147483647) + b))) || (result == 2147483647))
    @ensures(!((b > 0) && (a < ((cast(i32, -2147483647) + b) - 1))) || (result == (cast(i32, -2147483647) - cast(i32, 1))))
    @ensures((((b < 0) && (a > (cast(i32, 2147483647) + b))) || ((b > 0) && (a < ((cast(i32, -2147483647) + b) - 1)))) || (result == (a - b)))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_i32(a: i32, b: i32) -> i32 {
        if ((b < cast(i32, 0)) && (a > (cast(i32, 2147483647) + b))) {
            return cast(i32, 2147483647);
        }
        if ((b > cast(i32, 0)) && (a < ((cast(i32, -2147483647) + b) - cast(i32, 1)))) {
            return (cast(i32, -2147483647) - cast(i32, 1));
        }
        return (a - b);
    }

    /// `a + b`, or the nearest of -9223372036854775808 and 9223372036854775807 when the sum doesn't fit
    /// `i64`.
    @ensures(!((b > 0) && (a > (cast(i64, 9223372036854775807) - b))) || (result == 9223372036854775807))
    @ensures(!((b < 0) && (a < ((cast(i64, -9223372036854775807) - b) - 1))) || (result == (cast(i64, -9223372036854775807) - cast(i64, 1))))
    @ensures((((b > 0) && (a > (cast(i64, 9223372036854775807) - b))) || ((b < 0) && (a < ((cast(i64, -9223372036854775807) - b) - 1)))) || (result == (a + b)))
    @verify(V3)
    @panics(never)
    pub fn add_sat_i64(a: i64, b: i64) -> i64 {
        if ((b > cast(i64, 0)) && (a > (cast(i64, 9223372036854775807) - b))) {
            return cast(i64, 9223372036854775807);
        }
        if ((b < cast(i64, 0)) && (a < ((cast(i64, -9223372036854775807) - b) - cast(i64, 1)))) {
            return (cast(i64, -9223372036854775807) - cast(i64, 1));
        }
        return (a + b);
    }

    /// `a - b`, or the nearest of -9223372036854775808 and 9223372036854775807 when the difference
    /// doesn't fit `i64`.
    @ensures(!((b < 0) && (a > (cast(i64, 9223372036854775807) + b))) || (result == 9223372036854775807))
    @ensures(!((b > 0) && (a < ((cast(i64, -9223372036854775807) + b) - 1))) || (result == (cast(i64, -9223372036854775807) - cast(i64, 1))))
    @ensures((((b < 0) && (a > (cast(i64, 9223372036854775807) + b))) || ((b > 0) && (a < ((cast(i64, -9223372036854775807) + b) - 1)))) || (result == (a - b)))
    @verify(V3)
    @panics(never)
    pub fn sub_sat_i64(a: i64, b: i64) -> i64 {
        if ((b < cast(i64, 0)) && (a > (cast(i64, 9223372036854775807) + b))) {
            return cast(i64, 9223372036854775807);
        }
        if ((b > cast(i64, 0)) && (a < ((cast(i64, -9223372036854775807) + b) - cast(i64, 1)))) {
            return (cast(i64, -9223372036854775807) - cast(i64, 1));
        }
        return (a - b);
    }

    // Wrapping arithmetic (RFC 0033, #403): since 1.6 unsigned `+ - *`
    // trap on overflow like signed ones, so code that means to wrap (a
    // hash, a checksum, a PRNG) says so: with these functions, or with
    // `@overflow(wrap)` on the whole function, as their bodies do. Never
    // trap, no obligation. Each @ensures states the result exactly (the
    // clause wraps too), so a caller's proofs can use it.

    /// `a + b` modulo 2^8: the sum, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a + b))
    pub fn add_wrap_u8(a: u8, b: u8) -> u8 {
        return (a + b);
    }

    /// `a - b` modulo 2^8: the difference, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a - b))
    pub fn sub_wrap_u8(a: u8, b: u8) -> u8 {
        return (a - b);
    }

    /// `a * b` modulo 2^8: the product, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a * b))
    pub fn mul_wrap_u8(a: u8, b: u8) -> u8 {
        return (a * b);
    }

    /// `a + b` modulo 2^16: the sum, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a + b))
    pub fn add_wrap_u16(a: u16, b: u16) -> u16 {
        return (a + b);
    }

    /// `a - b` modulo 2^16: the difference, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a - b))
    pub fn sub_wrap_u16(a: u16, b: u16) -> u16 {
        return (a - b);
    }

    /// `a * b` modulo 2^16: the product, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a * b))
    pub fn mul_wrap_u16(a: u16, b: u16) -> u16 {
        return (a * b);
    }

    /// `a + b` modulo 2^32: the sum, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a + b))
    pub fn add_wrap_u32(a: u32, b: u32) -> u32 {
        return (a + b);
    }

    /// `a - b` modulo 2^32: the difference, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a - b))
    pub fn sub_wrap_u32(a: u32, b: u32) -> u32 {
        return (a - b);
    }

    /// `a * b` modulo 2^32: the product, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a * b))
    pub fn mul_wrap_u32(a: u32, b: u32) -> u32 {
        return (a * b);
    }

    /// `a + b` modulo 2^64: the sum, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a + b))
    pub fn add_wrap_u64(a: u64, b: u64) -> u64 {
        return (a + b);
    }

    /// `a - b` modulo 2^64: the difference, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a - b))
    pub fn sub_wrap_u64(a: u64, b: u64) -> u64 {
        return (a - b);
    }

    /// `a * b` modulo 2^64: the product, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a * b))
    pub fn mul_wrap_u64(a: u64, b: u64) -> u64 {
        return (a * b);
    }

    /// `a + b` modulo 2^32 or 2^64 (the target's `usize` width): the sum, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a + b))
    pub fn add_wrap_usize(a: usize, b: usize) -> usize {
        return (a + b);
    }

    /// `a - b` modulo 2^32 or 2^64 (the target's `usize` width): the difference, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a - b))
    pub fn sub_wrap_usize(a: usize, b: usize) -> usize {
        return (a - b);
    }

    /// `a * b` modulo 2^32 or 2^64 (the target's `usize` width): the product, wrapped. Never traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == (a * b))
    pub fn mul_wrap_usize(a: usize, b: usize) -> usize {
        return (a * b);
    }

    /// `a + b` wrapped to `i8` (two's complement, modulo 2^8). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i8, (bit_cast(u8, a) + bit_cast(u8, b))))
    pub fn add_wrap_i8(a: i8, b: i8) -> i8 {
        return bit_cast(i8, (bit_cast(u8, a) + bit_cast(u8, b)));
    }

    /// `a - b` wrapped to `i8` (two's complement, modulo 2^8). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i8, (bit_cast(u8, a) - bit_cast(u8, b))))
    pub fn sub_wrap_i8(a: i8, b: i8) -> i8 {
        return bit_cast(i8, (bit_cast(u8, a) - bit_cast(u8, b)));
    }

    /// `a * b` wrapped to `i8` (two's complement, modulo 2^8). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i8, (bit_cast(u8, a) * bit_cast(u8, b))))
    pub fn mul_wrap_i8(a: i8, b: i8) -> i8 {
        return bit_cast(i8, (bit_cast(u8, a) * bit_cast(u8, b)));
    }

    /// `a + b` wrapped to `i16` (two's complement, modulo 2^16). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i16, (bit_cast(u16, a) + bit_cast(u16, b))))
    pub fn add_wrap_i16(a: i16, b: i16) -> i16 {
        return bit_cast(i16, (bit_cast(u16, a) + bit_cast(u16, b)));
    }

    /// `a - b` wrapped to `i16` (two's complement, modulo 2^16). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i16, (bit_cast(u16, a) - bit_cast(u16, b))))
    pub fn sub_wrap_i16(a: i16, b: i16) -> i16 {
        return bit_cast(i16, (bit_cast(u16, a) - bit_cast(u16, b)));
    }

    /// `a * b` wrapped to `i16` (two's complement, modulo 2^16). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i16, (bit_cast(u16, a) * bit_cast(u16, b))))
    pub fn mul_wrap_i16(a: i16, b: i16) -> i16 {
        return bit_cast(i16, (bit_cast(u16, a) * bit_cast(u16, b)));
    }

    /// `a + b` wrapped to `i32` (two's complement, modulo 2^32). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i32, (bit_cast(u32, a) + bit_cast(u32, b))))
    pub fn add_wrap_i32(a: i32, b: i32) -> i32 {
        return bit_cast(i32, (bit_cast(u32, a) + bit_cast(u32, b)));
    }

    /// `a - b` wrapped to `i32` (two's complement, modulo 2^32). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i32, (bit_cast(u32, a) - bit_cast(u32, b))))
    pub fn sub_wrap_i32(a: i32, b: i32) -> i32 {
        return bit_cast(i32, (bit_cast(u32, a) - bit_cast(u32, b)));
    }

    /// `a * b` wrapped to `i32` (two's complement, modulo 2^32). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i32, (bit_cast(u32, a) * bit_cast(u32, b))))
    pub fn mul_wrap_i32(a: i32, b: i32) -> i32 {
        return bit_cast(i32, (bit_cast(u32, a) * bit_cast(u32, b)));
    }

    /// `a + b` wrapped to `i64` (two's complement, modulo 2^64). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i64, (bit_cast(u64, a) + bit_cast(u64, b))))
    pub fn add_wrap_i64(a: i64, b: i64) -> i64 {
        return bit_cast(i64, (bit_cast(u64, a) + bit_cast(u64, b)));
    }

    /// `a - b` wrapped to `i64` (two's complement, modulo 2^64). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i64, (bit_cast(u64, a) - bit_cast(u64, b))))
    pub fn sub_wrap_i64(a: i64, b: i64) -> i64 {
        return bit_cast(i64, (bit_cast(u64, a) - bit_cast(u64, b)));
    }

    /// `a * b` wrapped to `i64` (two's complement, modulo 2^64). Never
    /// traps.
    @overflow(wrap)
    @verify(V3)
    @panics(never)
    @ensures(result == bit_cast(i64, (bit_cast(u64, a) * bit_cast(u64, b))))
    pub fn mul_wrap_i64(a: i64, b: i64) -> i64 {
        return bit_cast(i64, (bit_cast(u64, a) * bit_cast(u64, b)));
    }

    // Bounded-generic helpers built on the prelude `Ord` trait. These work
    // for every numeric primitive automatically.
    pub fn min[T: Ord](a: T, b: T) -> T {
        if (a.less_than(addr(b))) {
            return a;
        }
        return b;
    }

    pub fn max[T: Ord](a: T, b: T) -> T {
        if (a.less_than(addr(b))) {
            return b;
        }
        return a;
    }

    pub fn clamp[T: Ord](x: T, lo: T, hi: T) -> T {
        if (x.less_than(addr(lo))) {
            return lo;
        }
        if (hi.less_than(addr(x))) {
            return hi;
        }
        return x;
    }
}

mod mem {
    /// The runtime's allocator (`malloc` / `realloc` / `free`, or the
    /// program's own with `FC_CUSTOM_ALLOC`, #336), and its checked one.
    extern "C" {
        unsafe fn fc_malloc(size: usize) -> rawm(u8);
        unsafe fn fc_realloc(ptr: rawm(u8), size: usize) -> rawm(u8);
        unsafe fn fc_free(ptr: rawm(u8)) -> void;
        unsafe fn fc_alloc_array(n: usize, size: usize) -> rawm(u8);
        unsafe fn fc_resize_array(ptr: rawm(u8), n: usize, size: usize) -> rawm(u8);
        unsafe fn fc_try_alloc_array(n: usize, size: usize) -> rawm(u8);
        unsafe fn fc_try_resize_array(ptr: rawm(u8), n: usize, size: usize) -> rawm(u8);
        unsafe fn fc_rawm_is_null(p: rawm(u8)) -> bool;
        unsafe fn fc_cstr_check(p: raw(u8)) -> void;
        unsafe fn fc_cstr_check_len(p: raw(u8), n: usize) -> void;
        unsafe fn fc_prelude_trap() -> void;
        unsafe fn fc_capacity_overflow() -> void;
    }

    /// Allocate `size` bytes of uninitialized memory. Returns a nullable
    /// raw pointer — the caller is responsible for checking for null and
    /// freeing the result via `mem::free_bytes`. Since 1.5 an `unsafe fn`
    /// (#217): memory behind a raw pointer is outside the compiler's
    /// checks, so only `unsafe` code may manage it.
    pub unsafe fn alloc(size: usize) -> rawm(u8) {
        unsafe {
            return fc_malloc(size);
        }
    }

    /// Grow or shrink a previously-allocated buffer. `ptr` may be a value
    /// from `mem::alloc` (or null, in which case this behaves like
    /// `alloc`). The returned pointer replaces `ptr`; callers must not
    /// keep the old value. An `unsafe fn` since 1.5.
    pub unsafe fn resize(ptr: rawm(u8), new_size: usize) -> rawm(u8) {
        unsafe {
            return fc_realloc(ptr, new_size);
        }
    }

    /// Release memory previously returned by `mem::alloc` or
    /// `mem::resize`. Renamed from the libc `free` so the wrapper doesn't
    /// shadow the extern symbol inside the same module scope. An
    /// `unsafe fn` since 1.5: freeing memory something else still points
    /// to is a use-after-free.
    pub unsafe fn free_bytes(ptr: rawm(u8)) -> void {
        unsafe {
            fc_free(ptr);
        }
    }

    // The prelude's own allocator (since 1.5, #217). Private to `mem`
    // (the prelude may call them from its other modules; user code
    // can't): `Vec`, `HashMap`, `Deque` and `Str` own the memory they
    // return and free it exactly once.

    /// Room for `n` elements of `size` bytes, never null. Traps when the
    /// byte count overflows `usize` or the allocation fails.
    fn alloc_array(n: usize, size: usize) -> rawm(u8) {
        unsafe {
            return fc_alloc_array(n, size);
        }
    }

    /// `ptr` (from `alloc_array`, or null) resized to `n` elements of
    /// `size` bytes, never null; traps like `alloc_array`.
    fn resize_array(ptr: rawm(u8), n: usize, size: usize) -> rawm(u8) {
        unsafe {
            return fc_resize_array(ptr, n, size);
        }
    }

    /// Room for `n` elements of `size` bytes, or null when the byte count
    /// overflows `usize` or the allocation fails (since 1.6, #295).
    fn try_alloc_array(n: usize, size: usize) -> rawm(u8) {
        unsafe {
            return fc_try_alloc_array(n, size);
        }
    }

    /// `ptr` resized to `n` elements of `size` bytes, or null (and `ptr`
    /// untouched, still owned by the caller) when that fails (since 1.6).
    fn try_resize_array(ptr: rawm(u8), n: usize, size: usize) -> rawm(u8) {
        unsafe {
            return fc_try_resize_array(ptr, n, size);
        }
    }

    /// Did a `try_` allocation fail (is `p` null)?
    @alloc(none)
    fn failed(p: rawm(u8)) -> bool {
        unsafe {
            return fc_rawm_is_null(p);
        }
    }

    /// Free a buffer from `alloc_array` / `resize_array` (or null).
    fn release_bytes(ptr: rawm(u8)) -> void {
        unsafe {
            fc_free(ptr);
        }
    }

    /// Stop the program: a container was asked to hold more than
    /// `isize::MAX` elements (`SIZE_MAX / 2`), which no allocation
    /// provides. An allocation failure, like `alloc_array`'s (since
    /// 1.6, RFC 0033). It does not return; a caller still ends its path
    /// after the call (`return`), so the verifier sees that nothing
    /// after it runs.
    fn capacity_overflow() -> void {
        unsafe {
            fc_capacity_overflow();
        }
    }

    // Raw element access for the prelude's containers (since 1.6, RFC
    // 0033). No arithmetic and no check: the caller has shown `i` is in
    // its buffer. Keeping the `unsafe` here lets the containers' index
    // arithmetic sit in code the verifier models, so the functions built
    // on them can be proven (`@verify(V3)`) and compiled without checks.

    /// Element `i` of `buf` (a bit-for-bit copy).
    @alloc(none)
    fn read_at[T](buf: rawm(T), i: usize) -> T {
        unsafe {
            return at(buf, i);
        }
    }

    /// Store `x` as element `i` of `buf`.
    @alloc(none)
    fn write_at[T](buf: rawm(T), i: usize, x: T) -> void {
        unsafe {
            at(buf, i) = x;
        }
    }

    /// Stop the program: a prelude value was used in a state its
    /// functions can't handle safely (a finished `Sha256`).
    fn trap() -> void {
        unsafe {
            fc_prelude_trap();
        }
    }

    /// Trap if the C string `p` a safe function is about to read is null.
    fn check_cstr(p: raw(u8)) -> void {
        unsafe {
            fc_cstr_check(p);
        }
    }

    /// Trap unless `p` is a C string of at least `n` bytes.
    fn check_cstr_len(p: raw(u8), n: usize) -> void {
        unsafe {
            fc_cstr_check_len(p, n);
        }
    }
}

mod io {
    /// Print primitives. These resolve to thin static-inline runtime
    /// helpers (`fc_puts_u8` / `fc_putchar`) defined in
    /// `fastc_runtime.h`. The helpers wrap libc `puts`/`putchar` and
    /// handle the `char*` vs `uint8_t*` impedance mismatch so the prelude
    /// can keep its `raw(u8)` signatures without tripping
    /// `-Wpointer-sign` under `-Werror`.
    extern "C" {
        unsafe fn fc_puts_u8(s: raw(u8)) -> i32;
        unsafe fn fc_putchar(c: i32) -> i32;
        unsafe fn fc_print_i32(n: i32) -> i32;
        unsafe fn fc_print_i64(n: i64) -> i32;
        unsafe fn fc_read_i32() -> i32;
        unsafe fn fc_read_i64() -> i64;
    }

    /// Write a null-terminated C string to stdout followed by a newline.
    /// Use with `cstr("...")` for literal strings.
    pub fn println(s: raw(u8)) -> void {
        mem::check_cstr(s);
        unsafe {
            discard(fc_puts_u8(s));
        }
    }

    /// Write a single ASCII byte to stdout. Useful for emitting punctuation
    /// or constructed strings without going through `printf` formatting.
    pub fn put_char(c: i32) -> void {
        unsafe {
            discard(fc_putchar(c));
        }
    }

    /// Write a signed 32-bit integer in base 10. No leading zero, sign
    /// only on negatives. Does *not* append a newline — pair with
    /// `put_char(10)` or follow with another `println` if you want
    /// line-oriented output.
    pub fn print_int(n: i32) -> void {
        unsafe {
            discard(fc_print_i32(n));
        }
    }

    /// Write a signed 64-bit integer in base 10. Use this when the
    /// value might exceed INT32_MAX (e.g., sums of many integers).
    /// Like `print_int`, no trailing newline.
    pub fn print_i64(n: i64) -> void {
        unsafe {
            discard(fc_print_i64(n));
        }
    }

    /// Read a signed 32-bit integer from stdin (skips leading
    /// whitespace; stops at first non-digit). Returns 0 on parse
    /// failure — indistinguishable from a literal "0" input, which
    /// callers needing the difference should treat with care. This
    /// is cap-free in v1 because stdin is the same kind of ambient
    /// resource stdout is via `println`; a future `CapStdinRead`
    /// could tighten this if the cap story justifies it.
    pub fn read_int() -> i32 {
        unsafe {
            return fc_read_i32();
        }
    }

    /// Read a signed 64-bit integer from stdin. Same semantics as
    /// `read_int`, wider type.
    pub fn read_i64() -> i64 {
        unsafe {
            return fc_read_i64();
        }
    }

    // --- Standard streams: bytes, lines and stderr (fastC#73) ---
    //
    // stdin, stdout and stderr are ambient: none of these takes a
    // capability, like `println` and `read_int` above. A process's
    // standard streams are handed to it by whoever started it, so
    // using them reaches nothing the caller did not already connect
    // (see the "Standard streams" section of the capabilities guide).
    // Files, directories and processes stay behind `CapFsRead`,
    // `CapFsWrite` and `CapProcSpawn`.
    //
    // All stdin readers share libc's buffered `stdin`, so they can be
    // mixed with `read_int` in one program.
    extern "C" {
        unsafe fn fc_stdin_byte() -> i32;
        unsafe fn fc_stdin_line(out: mref(rawm(u8)), out_len: mref(usize)) -> i32;
        unsafe fn fc_stdin_all(max: usize, out: mref(rawm(u8)), out_len: mref(usize)) -> i32;
        unsafe fn fc_stdout_write(p: rawm(u8), n: usize) -> void;
        unsafe fn fc_stderr_write(p: rawm(u8), n: usize) -> void;
        unsafe fn fc_stderr_puts(s: raw(u8)) -> void;
        unsafe fn fc_stderr_i64(n: i64) -> void;
        unsafe fn fc_rawm_null() -> rawm(u8);
    }

    /// Default ceiling for `read_all`: 64 MiB (67108864 bytes).
    @ensures(result == cast(usize, 67108864))
    pub fn read_limit() -> usize {
        return cast(usize, 67108864);
    }

    /// Read one byte from stdin: 0 to 255, or -1 at end of input.
    @ensures(((result >= -1) && (result <= 255)))
    pub fn read_byte() -> i32 {
        unsafe {
            return fc_stdin_byte();
        }
    }

    /// Read the next line from stdin, without its `\n` (or `\r\n`).
    /// Returns `none` at end of input. A last line with no trailing
    /// newline is still returned; an empty line is an empty `Str`.
    /// Lines of any length are returned whole. The caller owns the
    /// result (`str::dispose`).
    pub fn read_line() -> opt(Str) {
        let buf: rawm(u8) = rawm_null();
        let n: usize = cast(usize, 0);
        let r: i32 = 0;
        unsafe {
            r = fc_stdin_line(addrm(buf), addrm(n));
        }
        if (r != 1) {
            return none(Str);
        }
        return some(Str { data: adopt(buf, n) });
    }

    /// `read_line`, typed as input from outside the program:
    /// `untrusted(Str)` (since 1.6, RFC 0025).
    pub fn read_line_untrusted() -> opt(untrusted(Str)) {
        return read_line();
    }

    /// Read the rest of stdin. `none` on a read error or if it holds
    /// more than `read_limit()` bytes (then nothing is returned and
    /// the input is left part-read). Empty input gives an empty `Str`.
    pub fn read_all() -> opt(Str) {
        return read_all_max(read_limit());
    }

    /// `read_all` with a caller-chosen ceiling of `max` bytes.
    pub fn read_all_max(max: usize) -> opt(Str) {
        let buf: rawm(u8) = rawm_null();
        let n: usize = cast(usize, 0);
        let r: i32 = 0;
        unsafe {
            r = fc_stdin_all(max, addrm(buf), addrm(n));
        }
        if (r != 0) {
            return none(Str);
        }
        return some(Str { data: adopt(buf, n) });
    }

    /// Write the bytes of `s` to stdout, with no newline (see
    /// `str::write_line` for the newline form).
    pub fn print_str(s: ref(Str)) -> void {
        unsafe {
            fc_stdout_write((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    /// Write a null-terminated C string to stderr, with no newline.
    pub fn eprint(s: raw(u8)) -> void {
        mem::check_cstr(s);
        unsafe {
            fc_stderr_puts(s);
        }
    }

    /// Write a null-terminated C string to stderr followed by a
    /// newline. stderr is unbuffered, so the line appears at once.
    pub fn eprintln(s: raw(u8)) -> void {
        mem::check_cstr(s);
        unsafe {
            fc_stderr_puts(s);
            fc_stderr_puts(cstr("\n"));
        }
    }

    /// Write the bytes of `s` to stderr, with no newline.
    pub fn eprint_str(s: ref(Str)) -> void {
        unsafe {
            fc_stderr_write((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    /// Write the bytes of `s` to stderr followed by a newline.
    pub fn eprintln_str(s: ref(Str)) -> void {
        eprint_str(s);
        eprint(cstr("\n"));
    }

    /// Write a signed 64-bit integer in base 10 to stderr, with no
    /// newline.
    pub fn eprint_i64(n: i64) -> void {
        unsafe {
            fc_stderr_i64(n);
        }
    }

    fn rawm_null() -> rawm(u8) {
        unsafe {
            return fc_rawm_null();
        }
    }

    // Wrap a malloc'd runtime buffer as a `Vec[u8]` the caller owns.
    @ensures(result.len == n)
    fn adopt(buf: rawm(u8), n: usize) -> Vec[u8] {
        return Vec { data: cast(rawm(u8), buf), len: n, cap: n };
    }
}

// --- log: leveled logging (fastc-core preview) ---
//
// The post-stage-1.7 `fastc-core` org will ship `fastc-core/log` as
// a separate vendor-able package. v1 ships a stdout-only preview
// here in the prelude so users have a concrete way to emit leveled
// log lines without depending on libc printf. A pluggable sink
// (file / syslog / structured / capability-typed) follows in
// fastc-core proper.
//
// Today every call writes to stdout with a `[LEVEL]` prefix, a
// space, the message, and a newline. The level filter lives in a
// module-local `current_level` — anything below it is dropped at
// runtime by a single integer comparison. There is no allocation:
// the prefixes are static C strings emitted via `io::println` /
// `io::put_char`. This means log calls are safe from inside
// `@noalloc` functions.

mod log {
    use io::println;
    use io::put_char;
    use io::print_int;

    /// Log level constants. Higher numbers are more severe; the
    /// `current_level` filter drops calls below the configured
    /// threshold. The default threshold is `INFO` (= 1).
    pub fn level_debug() -> i32 { return 0; }
    pub fn level_info()  -> i32 { return 1; }
    pub fn level_warn()  -> i32 { return 2; }
    pub fn level_error() -> i32 { return 3; }

    // Mutable module-scope storage isn't supported yet, so the
    // current level is a callable that returns the threshold. A
    // future sub-slice (once `static mut` or a thread-local lands)
    // will let callers raise/lower the filter at runtime; for now
    // every log call below INFO is emitted.
    fn current_level() -> i32 { return 0; }

    fn write_prefix(tag: raw(u8)) -> void {
        put_char(91);            // '['
        // `tag` is a cstr; we have no Str-from-raw helper in the
        // prelude, so we lean on println's null-termination by
        // emitting the prefix as its own line-less call. fc_puts_u8
        // appends a newline so we instead emit bytes via put_char
        // through a tiny helper.
        write_cstr_no_newline(tag);
        put_char(93);            // ']'
        put_char(32);            // ' '
    }

    /// Internal: write a null-terminated cstr to stdout without
    /// appending a newline. Walks the bytes one at a time. Used by
    /// `write_prefix` so the level tag and the message share a line.
    // Trusted @terminates (#294): it reads up to the NUL that ends a C string.
    @terminates
    fn write_cstr_no_newline(s: raw(u8)) -> void {
        mem::check_cstr(s);
        let i: usize = cast(usize, 0);
        while (true) {
            unsafe {
                let b: u8 = at(s, i);
                if (b == cast(u8, 0)) { return; }
                put_char(cast(i32, b));
            }
            i = (i + cast(usize, 1));
        }
    }

    /// Emit a debug-level line. Dropped when the current threshold
    /// is above DEBUG.
    pub fn debug(msg: raw(u8)) -> void {
        if (current_level() > level_debug()) { return; }
        write_prefix(cstr("DEBUG"));
        println(msg);
    }

    /// Emit an info-level line. The default threshold lets these
    /// through.
    pub fn info(msg: raw(u8)) -> void {
        if (current_level() > level_info()) { return; }
        write_prefix(cstr("INFO"));
        println(msg);
    }

    /// Emit a warn-level line.
    pub fn warn(msg: raw(u8)) -> void {
        if (current_level() > level_warn()) { return; }
        write_prefix(cstr("WARN"));
        println(msg);
    }

    /// Emit an error-level line.
    pub fn error(msg: raw(u8)) -> void {
        if (current_level() > level_error()) { return; }
        write_prefix(cstr("ERROR"));
        println(msg);
    }

    /// Structured key=value pair on the current line, for quick
    /// metric-style logging without going through the JSON encoder.
    /// Caller is responsible for line termination — emit a normal
    /// log call (`info` / `warn` / etc) afterwards, or use
    /// `put_char(10)` directly.
    pub fn kv_int(key: raw(u8), value: i32) -> void {
        write_cstr_no_newline(key);
        put_char(61);            // '='
        print_int(value);
        put_char(32);            // ' '
    }

    /// Structured key="value" pair where the value is a cstr.
    /// Same line-non-terminating contract as `kv_int`. The value is
    /// wrapped in plain ASCII double quotes without JSON-style
    /// escaping — v1 keeps it cheap. Use the `json` module if you
    /// need quote-escape correctness.
    pub fn kv_str(key: raw(u8), value: raw(u8)) -> void {
        write_cstr_no_newline(key);
        put_char(61);            // '='
        put_char(34);            // '"'
        write_cstr_no_newline(value);
        put_char(34);
        put_char(32);            // ' '
    }
}

// --- json: minimal JSON encoder (fastc-core preview) ---
//
// The post-stage-1.7 `fastc-core` org will ship `fastc-core/json`
// as a separate vendor-able package. v1 ships an encoder-only
// preview here in the prelude so users have a concrete way to
// produce JSON without depending on libc printf. A streaming
// decoder follows in fastc-core proper.
//
// Builder model: `JsonBuilder` wraps a `Str`. Every primitive
// (`obj_start` / `obj_end` / `arr_start` / `arr_end` / `key` /
// `str_value` / `int_value` / `bool_value` / `null_value`) appends
// to the buffer. A `comma_if_needed` helper tracks whether the
// next entry needs a leading comma — kept inside the struct so
// users don't have to thread state through call sites.

struct JsonBuilder {
    out: Str,
    // needs_comma: 1 when the next entry inside the current
    // container needs a leading comma; 0 right after a `{` / `[`
    // or a `key`.
    needs_comma: i32,
}

mod json {
    use str::make;
    use str::push_byte;
    use str::push_cstr;
    use io::print_int;
    use vec::release;

    pub fn new_builder() -> JsonBuilder {
        return JsonBuilder { out: make(), needs_comma: 0 };
    }

    pub fn obj_start(b: mref(JsonBuilder)) -> void {
        write_comma_if_needed(b);
        push_byte(addrm((deref(b)).out), cast(u8, 123));   // '{'
        (deref(b)).needs_comma = 0;
    }

    pub fn obj_end(b: mref(JsonBuilder)) -> void {
        push_byte(addrm((deref(b)).out), cast(u8, 125));   // '}'
        (deref(b)).needs_comma = 1;
    }

    pub fn arr_start(b: mref(JsonBuilder)) -> void {
        write_comma_if_needed(b);
        push_byte(addrm((deref(b)).out), cast(u8, 91));    // '['
        (deref(b)).needs_comma = 0;
    }

    pub fn arr_end(b: mref(JsonBuilder)) -> void {
        push_byte(addrm((deref(b)).out), cast(u8, 93));    // ']'
        (deref(b)).needs_comma = 1;
    }

    /// Write a `"key":` pair. The next call writes the value with
    /// no leading comma; subsequent siblings get one.
    pub fn key(b: mref(JsonBuilder), k: raw(u8)) -> void {
        write_comma_if_needed(b);
        push_byte(addrm((deref(b)).out), cast(u8, 34));    // '"'
        push_cstr(addrm((deref(b)).out), k);
        push_byte(addrm((deref(b)).out), cast(u8, 34));
        push_byte(addrm((deref(b)).out), cast(u8, 58));    // ':'
        (deref(b)).needs_comma = 0;
    }

    /// Write a quoted-string value. v1 does not escape internal
    /// quotes or control characters; a fuller escape pass arrives
    /// once `fastc-core/json` graduates from this preview.
    pub fn str_value(b: mref(JsonBuilder), s: raw(u8)) -> void {
        write_comma_if_needed(b);
        push_byte(addrm((deref(b)).out), cast(u8, 34));
        push_cstr(addrm((deref(b)).out), s);
        push_byte(addrm((deref(b)).out), cast(u8, 34));
        (deref(b)).needs_comma = 1;
    }

    pub fn int_value(b: mref(JsonBuilder), n: i32) -> void {
        write_comma_if_needed(b);
        write_int_into(b, n);
        (deref(b)).needs_comma = 1;
    }

    pub fn bool_value(b: mref(JsonBuilder), v: bool) -> void {
        write_comma_if_needed(b);
        if (v) {
            push_cstr(addrm((deref(b)).out), cstr("true"));
        } else {
            push_cstr(addrm((deref(b)).out), cstr("false"));
        }
        (deref(b)).needs_comma = 1;
    }

    pub fn null_value(b: mref(JsonBuilder)) -> void {
        write_comma_if_needed(b);
        push_cstr(addrm((deref(b)).out), cstr("null"));
        (deref(b)).needs_comma = 1;
    }

    /// Internal: write a comma if the current container has already
    /// produced an entry. Resets needs_comma so the actual entry
    /// callsite doesn't double-emit.
    fn write_comma_if_needed(b: mref(JsonBuilder)) -> void {
        if ((deref(b)).needs_comma == 1) {
            push_byte(addrm((deref(b)).out), cast(u8, 44));   // ','
        }
    }

    /// Internal: write a signed i32 as ASCII digits, through
    /// `str::push_i64` (exact at the minimum, no temporary buffer).
    fn write_int_into(b: mref(JsonBuilder), n: i32) -> void {
        str::push_i64(addrm((deref(b)).out), cast(i64, n));
    }

    /// Write a signed 64-bit integer value. Since 1.5.
    pub fn i64_value(b: mref(JsonBuilder), n: i64) -> void {
        write_comma_if_needed(b);
        str::push_i64(addrm((deref(b)).out), n);
        (deref(b)).needs_comma = 1;
    }

    /// Release the builder's underlying buffer. The Str's data is
    /// the caller's responsibility — disposing the JsonBuilder
    /// disposes the Str.
    pub fn release_builder(b: mref(JsonBuilder)) -> void {
        release(addrm((deref(b)).out.data));
    }

    // --- Decoder slice ---
    //
    // The encoder above covers the "produce JSON" side. The
    // decoder side is intentionally minimal in v1: a single
    // `find_int(text, key, fallback)` that locates a top-level
    // `"key": <integer>` in a JSON document and returns the
    // parsed integer, or `fallback` when the key is absent /
    // malformed / nested below the top level.
    //
    // What this covers: most "parse this HTTP response for a
    // numeric field" cases. What it doesn't cover: nested
    // objects, arrays, escaped strings, unicode escapes, float
    // values. The full decoder (DOM + streaming) lands when
    // fastc-core/json graduates to its own vendor package; until
    // then, use this for the 80% case and hand-roll parsers for
    // anything richer.

    /// Scan `text` for `"key": <int>` at the top level and
    /// return the parsed integer. Returns `fallback` if the
    /// key isn't found, the value isn't a base-10 integer
    /// (possibly with leading `-`), or the JSON is malformed
    /// (mismatched braces / brackets).
    ///
    /// "Top level" means depth 0 — keys inside nested
    /// `{...}` / `[...]` containers are skipped over. This is
    /// what you want for the common case of pulling a count or
    /// id out of an API response object.
    pub fn find_int(text: raw(u8), key: raw(u8), fallback: i64) -> i64 {
        mem::check_cstr(text);
        mem::check_cstr(key);
        unsafe {
            let depth: i32 = 0;
            let i: usize = cast(usize, 0);
            let max: usize = cast(usize, 65536);
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 0)) { return fallback; }
                if (b == cast(u8, 123)) {
                    depth = (depth + 1);
                    i = (i + cast(usize, 1));
                    continue;
                }
                if (b == cast(u8, 125)) {
                    depth = (depth - 1);
                    i = (i + cast(usize, 1));
                    continue;
                }
                if (b == cast(u8, 91)) {
                    depth = (depth + 1);
                    i = (i + cast(usize, 1));
                    continue;
                }
                if (b == cast(u8, 93)) {
                    depth = (depth - 1);
                    i = (i + cast(usize, 1));
                    continue;
                }
                if (b != cast(u8, 34)) {
                    i = (i + cast(usize, 1));
                    continue;
                }
                // We're at an opening quote. If depth != 1 this is a
                // value-string (or a nested-object key), skip it.
                if (depth != 1) {
                    i = skip_quoted(text, (i + cast(usize, 1)), max);
                    continue;
                }
                // Try to match this key against the requested name.
                let after_key: usize = match_key(text, (i + cast(usize, 1)), key, max);
                if (after_key == cast(usize, 0)) {
                    // No match — fast-forward past the close quote
                    // and continue scanning.
                    i = skip_quoted(text, (i + cast(usize, 1)), max);
                    continue;
                }
                // Key matched. `after_key` points to the byte after
                // the closing `"`. Walk past whitespace + colon +
                // whitespace; if no `:` follows, this was a string
                // value that happened to equal `key`, so keep scanning.
                let j: usize = skip_ws_colon_ws(text, after_key, max);
                if (j >= max) {
                    i = after_key;
                    continue;
                }
                return parse_int_at(text, j, fallback);
            }
            return fallback;
        }
    }

    /// Internal: advance past a quoted string body. `start` points
    /// to the byte after the opening `"`. Returns the index AFTER
    /// the closing `"`. v1 doesn't honor JSON `\\` escapes — a
    /// backslash before a quote will incorrectly terminate the
    /// scan. Sufficient for the integer-field use case; the full
    /// escape pass lands with fastc-core/json proper.
    fn skip_quoted(text: raw(u8), start: usize, max: usize) -> usize {
        unsafe {
            let i: usize = start;
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 0)) { return i; }
                if (b == cast(u8, 34)) {
                    return (i + cast(usize, 1));
                }
                i = (i + cast(usize, 1));
            }
            return i;
        }
    }

    /// Internal: from byte `start` inside `text` (right after an
    /// opening quote), check whether the next bytes match `key`
    /// followed by a closing `"`. Returns the index AFTER the
    /// closing `"` on a match, or 0 to mean "no match". 0 is a
    /// safe sentinel because match_key is only ever called past
    /// the first byte of text.
    fn match_key(text: raw(u8), start: usize, key: raw(u8), max: usize) -> usize {
        unsafe {
            let i: usize = start;
            let j: usize = cast(usize, 0);
            while (i < max) {
                let k: u8 = at(key, j);
                if (k == cast(u8, 0)) {
                    if (at(text, i) == cast(u8, 34)) {
                        return (i + cast(usize, 1));
                    }
                    return cast(usize, 0);
                }
                if (at(text, i) != k) {
                    return cast(usize, 0);
                }
                i = (i + cast(usize, 1));
                j = (j + cast(usize, 1));
            }
            return cast(usize, 0);
        }
    }

    /// Internal: from byte index `start`, walk past whitespace,
    /// require one `:`, then walk past more whitespace. Returns
    /// the index of the first non-whitespace-non-colon byte. On
    /// any unexpected byte (missing `:` etc) returns `max` to
    /// signal "give up".
    fn skip_ws_colon_ws(text: raw(u8), start: usize, max: usize) -> usize {
        unsafe {
            let i: usize = start;
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 32)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 9))  { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 10)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 13)) { i = (i + cast(usize, 1)); continue; }
                break;
            }
            if (i >= max) { return max; }
            if (at(text, i) != cast(u8, 58)) { return max; }
            i = (i + cast(usize, 1));
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 32)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 9))  { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 10)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 13)) { i = (i + cast(usize, 1)); continue; }
                break;
            }
            return i;
        }
    }

    /// Internal: parse a base-10 i64 at `text[start]`. Honors a
    /// leading `-`. Stops at the first non-digit. Returns
    /// `fallback` if no digits are seen.
    fn parse_int_at(text: raw(u8), start: usize, fallback: i64) -> i64 {
        // Copy the optional `-` and the digit run that follows into a
        // `Str`, then let `str::parse_i64` do the arithmetic (one
        // implementation, MIN/MAX-exact). More than 20 digits (leading
        // zeros included) is treated as malformed.
        let num: Str = str::with_cap(cast(usize, 22));
        let i: usize = start;
        let digits: usize = cast(usize, 0);
        unsafe {
            if (at(text, i) == cast(u8, 45)) {
                str::push_byte(addrm(num), cast(u8, 45));
                i = (i + cast(usize, 1));
            }
            while (digits <= cast(usize, 20)) {
                let b: u8 = at(text, i);
                if ((b < cast(u8, 48)) || (b > cast(u8, 57))) {
                    break;
                }
                str::push_byte(addrm(num), b);
                digits = (digits + cast(usize, 1));
                i = (i + cast(usize, 1));
            }
        }
        let out: i64 = fallback;
        if (digits <= cast(usize, 20)) {
            if let ok(v) = str::parse_i64(addr(num)) {
                out = v;
            }
        }
        str::dispose(addrm(num));
        return out;
    }
}

// --- base64 / base32 / hex: RFC 4648 codecs (fastc-core preview) ---
//
// Pure data transforms: no capability token, no FFI. Since 1.1
// these ship in the prelude; the standalone
// `fastc-core-base64` package repository does not contain code yet.
//
// Conventions shared by every codec below:
//
// - Binary input is a `ref(Vec[u8])`. A `Str` is a byte vector, so
//   text is encoded with `encode(addr(s.data))`.
// - Encoders return a fresh `Str` (ASCII). The caller owns it and
//   releases it with `str::dispose`.
// - Decoders take a `ref(Str)` and return `opt(Vec[u8])`: `none` on
//   any byte outside the alphabet, misplaced or wrong-length padding,
//   a truncated final quantum, or non-zero trailing pad bits (only the
//   canonical encoding of a byte string is accepted, RFC 4648 §3.5).
//   On success the caller owns the `Vec[u8]` (`vec::release`).
//
// All four RFC 4648 alphabets share one bit-buffer engine,
// `base64::encode_radix` / `base64::decode_radix`, parameterized by the
// alphabet and the bits per symbol (6 for base64, 5 for base32, 4 for
// hex).

mod base64 {
    /// RFC 4648 §4 standard alphabet.
    pub fn std_alphabet() -> raw(u8) {
        return cstr("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/");
    }

    /// RFC 4648 §5 URL- and filename-safe alphabet.
    pub fn url_alphabet() -> raw(u8) {
        return cstr("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_");
    }

    /// Length of the padded standard encoding of `n` input bytes:
    /// four symbols per started three-byte group. The bound on `n`
    /// keeps the product inside `usize` on 32-bit targets too.
    @requires(n <= cast(usize, 3221225469))
    @ensures(result == (cast(usize, 4) * ((n + cast(usize, 2)) / cast(usize, 3))))
    pub fn encoded_len(n: usize) -> usize {
        return (cast(usize, 4) * ((n + cast(usize, 2)) / cast(usize, 3)));
    }

    /// Encode with the standard alphabet and `=` padding (RFC 4648 §4).
    /// `"foobar"` encodes to `"Zm9vYmFy"`, `"f"` to `"Zg=="`.
    @requires((deref(data)).len <= cast(usize, 3221225469))
    @ensures(result.data.len == (cast(usize, 4) * (((deref(data)).len + cast(usize, 2)) / cast(usize, 3))))
    pub fn encode(data: ref(Vec[u8])) -> Str {
        return encode_radix(data, std_alphabet(), cast(u32, 6), true);
    }

    /// Decode the standard alphabet. Padding is required: the input
    /// length must be a multiple of 4. Returns `none` on invalid input.
    pub fn decode(s: ref(Str)) -> opt(Vec[u8]) {
        return decode_radix(s, std_alphabet(), cast(u32, 6), 1, false);
    }

    /// Encode with the URL-safe alphabet (RFC 4648 §5) and no padding,
    /// the form JWTs and URLs use.
    @requires((deref(data)).len <= cast(usize, 3221225469))
    @ensures(result.data.len == (((((deref(data)).len / cast(usize, 3)) * cast(usize, 4)) + (((((deref(data)).len % cast(usize, 3)) * cast(usize, 4)) + cast(usize, 2)) / cast(usize, 3)))))
    pub fn encode_url(data: ref(Vec[u8])) -> Str {
        return encode_radix(data, url_alphabet(), cast(u32, 6), false);
    }

    /// Decode the URL-safe alphabet. Accepts input with or without
    /// `=` padding; if padding is present it must be correct.
    pub fn decode_url(s: ref(Str)) -> opt(Vec[u8]) {
        return decode_radix(s, url_alphabet(), cast(u32, 6), 2, false);
    }

    /// Symbols per padded block: 8 / gcd(8, bits). 4 for base64, 8 for
    /// base32, 2 for hex.
    @requires(((bits >= cast(u32, 4)) && (bits <= cast(u32, 6))))
    fn block_chars(bits: u32) -> usize {
        let a: u32 = cast(u32, 8);
        let b: u32 = bits;
        while (b != cast(u32, 0)) {
            let r: u32 = (a % b);
            a = b;
            b = r;
        }
        return cast(usize, (cast(u32, 8) / a));
    }

    /// Shared RFC 4648 encoder. `alphabet` must hold `2^bits` symbols;
    /// `bits` is 6 (base64), 5 (base32) or 4 (base16). With `pad`, the
    /// output is filled with `=` to a whole block. Prefer the named
    /// wrappers (`base64::encode`, `base32::encode`, `hex::encode`, ...).
    @requires(((bits >= cast(u32, 4)) && (bits <= cast(u32, 6))))
    pub fn encode_radix(data: ref(Vec[u8]), alphabet: raw(u8), bits: u32, pad: bool) -> Str {
        // The alphabet must hold `2^bits` symbols (#217).
        mem::check_cstr_len(alphabet, cast(usize, (cast(u32, 1) << bits)));
        let n: usize = (deref(data)).len;
        let src: rawm(u8) = (deref(data)).data;
        let out: Str = str::make();
        let mask: u32 = ((cast(u32, 1) << bits) - cast(u32, 1));
        let acc: u32 = cast(u32, 0);
        let nbits: u32 = cast(u32, 0);
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                acc = ((acc << cast(u32, 8)) | cast(u32, at(src, i)));
            }
            nbits = (nbits + cast(u32, 8));
            while (nbits >= bits) {
                nbits = (nbits - bits);
                let idx: u32 = ((acc >> nbits) & mask);
                unsafe {
                    str::push_byte(addrm(out), at(alphabet, cast(usize, idx)));
                }
            }
            // Keep only the bits not yet emitted so `acc` never overflows.
            acc = (acc & ((cast(u32, 1) << nbits) - cast(u32, 1)));
            i = (i + cast(usize, 1));
        }
        if (nbits > cast(u32, 0)) {
            // Final partial symbol: left-align the leftover bits, pad
            // the low end with zeros.
            let last: u32 = ((acc << (bits - nbits)) & mask);
            unsafe {
                str::push_byte(addrm(out), at(alphabet, cast(usize, last)));
            }
        }
        if (pad) {
            let block: usize = block_chars(bits);
            while ((out.data.len % block) != cast(usize, 0)) {
                str::push_byte(addrm(out), cast(u8, 61));   // '='
            }
        }
        return out;
    }

    /// Shared RFC 4648 decoder. `padding` is 0 when `=` is forbidden,
    /// 1 when it is required (input length a multiple of the block
    /// size), 2 when it is optional. With `fold_case`, letters match
    /// the alphabet in either case (used by hex). Returns `none` on any
    /// invalid input; see the module comment for the exact rules.
    @requires(((bits >= cast(u32, 4)) && (bits <= cast(u32, 6))))
    @requires(((padding >= 0) && (padding <= 2)))
    pub fn decode_radix(s: ref(Str), alphabet: raw(u8), bits: u32, padding: i32, fold_case: bool) -> opt(Vec[u8]) {
        // The alphabet must hold `2^bits` symbols (#217).
        mem::check_cstr_len(alphabet, cast(usize, (cast(u32, 1) << bits)));
        let n: usize = (deref(s)).data.len;
        let src: rawm(u8) = (deref(s)).data.data;
        let block: usize = block_chars(bits);
        // Split the input into `m` symbols followed by `n - m` pad bytes.
        let m: usize = n;
        let scanning: bool = true;
        while (scanning) {
            if (m == cast(usize, 0)) {
                scanning = false;
            } else {
                unsafe {
                    if (at(src, (m - cast(usize, 1))) == cast(u8, 61)) {
                        m = (m - cast(usize, 1));
                    } else {
                        scanning = false;
                    }
                }
            }
        }
        let p: usize = (n - m);
        let r: usize = (m % block);
        if (p > cast(usize, 0)) {
            if (padding == 0) {
                return none(Vec[u8]);
            }
            // Padding only completes a partial final block, exactly.
            if (r == cast(usize, 0)) {
                return none(Vec[u8]);
            }
            if ((r + p) != block) {
                return none(Vec[u8]);
            }
        } else {
            if (padding == 1) {
                if (r != cast(usize, 0)) {
                    return none(Vec[u8]);
                }
            }
        }
        // A final partial block of `r` symbols carries `r * bits` bits;
        // it is truncated input when the bits left over after the last
        // whole byte would fill another symbol.
        if (r != cast(usize, 0)) {
            if (((cast(u32, r) * bits) % cast(u32, 8)) >= bits) {
                return none(Vec[u8]);
            }
        }
        // Reverse lookup table: byte -> symbol value, 255 = invalid.
        let table: rawm(u8) = mem::alloc_array(cast(usize, 256), cast(usize, 1));
        let t: usize = cast(usize, 0);
        while (t < cast(usize, 256)) {
            unsafe {
                at(table, t) = cast(u8, 255);
            }
            t = (t + cast(usize, 1));
        }
        let symbols: u32 = (cast(u32, 1) << bits);
        let k: u32 = cast(u32, 0);
        while (k < symbols) {
            unsafe {
                let c: u8 = at(alphabet, cast(usize, k));
                at(table, cast(usize, c)) = cast(u8, k);
                if (fold_case) {
                    if ((c >= cast(u8, 97)) && (c <= cast(u8, 122))) {
                        at(table, cast(usize, (c - cast(u8, 32)))) = cast(u8, k);
                    }
                    if ((c >= cast(u8, 65)) && (c <= cast(u8, 90))) {
                        at(table, cast(usize, (c + cast(u8, 32)))) = cast(u8, k);
                    }
                }
            }
            k = (k + cast(u32, 1));
        }
        let out: Vec[u8] = vec::with_capacity(cast(u8, 0), ((m * cast(usize, bits)) / cast(usize, 8)));
        let acc: u32 = cast(u32, 0);
        let nbits: u32 = cast(u32, 0);
        let i: usize = cast(usize, 0);
        while (i < m) {
            let v: u8 = cast(u8, 255);
            unsafe {
                v = at(table, cast(usize, at(src, i)));
            }
            if (v == cast(u8, 255)) {
                mem::release_bytes(table);
                vec::release(addrm(out));
                return none(Vec[u8]);
            }
            acc = ((acc << bits) | cast(u32, v));
            nbits = (nbits + bits);
            if (nbits >= cast(u32, 8)) {
                nbits = (nbits - cast(u32, 8));
                vec::push(addrm(out), cast(u8, ((acc >> nbits) & cast(u32, 255))));
                acc = (acc & ((cast(u32, 1) << nbits) - cast(u32, 1)));
            }
            i = (i + cast(usize, 1));
        }
        mem::release_bytes(table);
        // Canonical encodings leave the trailing pad bits zero.
        if (acc != cast(u32, 0)) {
            vec::release(addrm(out));
            return none(Vec[u8]);
        }
        return some(out);
    }
}

mod base32 {
    // The alphabet calls below are qualified on purpose: an unqualified
    // call nested in the arguments of `base64::encode_radix(...)` is
    // resolved in `mod base64`, which would pick `base64::std_alphabet`.
    /// RFC 4648 §6 base32 alphabet.
    pub fn std_alphabet() -> raw(u8) {
        return cstr("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567");
    }

    /// RFC 4648 §7 "extended hex" alphabet (sort order is preserved).
    pub fn hex_alphabet() -> raw(u8) {
        return cstr("0123456789ABCDEFGHIJKLMNOPQRSTUV");
    }

    /// Encode with the base32 alphabet and `=` padding to a multiple
    /// of 8 symbols. `"foobar"` encodes to `"MZXW6YTBOI======"`.
    @requires((deref(data)).len <= cast(usize, 2684354555))
    @ensures(result.data.len == (cast(usize, 8) * (((deref(data)).len + cast(usize, 4)) / cast(usize, 5))))
    pub fn encode(data: ref(Vec[u8])) -> Str {
        return base64::encode_radix(data, base32::std_alphabet(), cast(u32, 5), true);
    }

    /// Encode with the base32 alphabet, without padding.
    @requires((deref(data)).len <= cast(usize, 2684354555))
    @ensures(result.data.len == (((((deref(data)).len / cast(usize, 5)) * cast(usize, 8)) + (((((deref(data)).len % cast(usize, 5)) * cast(usize, 8)) + cast(usize, 4)) / cast(usize, 5)))))
    pub fn encode_unpadded(data: ref(Vec[u8])) -> Str {
        return base64::encode_radix(data, base32::std_alphabet(), cast(u32, 5), false);
    }

    /// Decode base32, padded or unpadded. Upper case only, as the RFC
    /// alphabet defines. Returns `none` on invalid input.
    pub fn decode(s: ref(Str)) -> opt(Vec[u8]) {
        return base64::decode_radix(s, base32::std_alphabet(), cast(u32, 5), 2, false);
    }

    /// Encode with the base32hex alphabet and `=` padding.
    @requires((deref(data)).len <= cast(usize, 2684354555))
    @ensures(result.data.len == (cast(usize, 8) * (((deref(data)).len + cast(usize, 4)) / cast(usize, 5))))
    pub fn encode_hex(data: ref(Vec[u8])) -> Str {
        return base64::encode_radix(data, base32::hex_alphabet(), cast(u32, 5), true);
    }

    /// Encode with the base32hex alphabet, without padding.
    @requires((deref(data)).len <= cast(usize, 2684354555))
    @ensures(result.data.len == (((((deref(data)).len / cast(usize, 5)) * cast(usize, 8)) + (((((deref(data)).len % cast(usize, 5)) * cast(usize, 8)) + cast(usize, 4)) / cast(usize, 5)))))
    pub fn encode_hex_unpadded(data: ref(Vec[u8])) -> Str {
        return base64::encode_radix(data, base32::hex_alphabet(), cast(u32, 5), false);
    }

    /// Decode base32hex, padded or unpadded. Returns `none` on invalid
    /// input.
    pub fn decode_hex(s: ref(Str)) -> opt(Vec[u8]) {
        return base64::decode_radix(s, base32::hex_alphabet(), cast(u32, 5), 2, false);
    }
}

mod hex {
    /// Encode bytes as lowercase base16, two symbols per byte.
    @requires((deref(data)).len <= cast(usize, 2147483647))
    @ensures(result.data.len == (cast(usize, 2) * (deref(data)).len))
    pub fn encode(data: ref(Vec[u8])) -> Str {
        return base64::encode_radix(data, cstr("0123456789abcdef"), cast(u32, 4), false);
    }

    /// Encode bytes as uppercase base16 (the RFC 4648 §8 alphabet).
    @requires((deref(data)).len <= cast(usize, 2147483647))
    @ensures(result.data.len == (cast(usize, 2) * (deref(data)).len))
    pub fn encode_upper(data: ref(Vec[u8])) -> Str {
        return base64::encode_radix(data, cstr("0123456789ABCDEF"), cast(u32, 4), false);
    }

    /// Decode base16 in either case. Returns `none` on an odd length or
    /// a non-hex byte.
    pub fn decode(s: ref(Str)) -> opt(Vec[u8]) {
        return base64::decode_radix(s, cstr("0123456789abcdef"), cast(u32, 4), 0, true);
    }
}

// --- Capability stubs (stage 1.4 preview) ---
//
// Capability-typed I/O is fastC's strategic wedge — every I/O entry
// point in the post-1.4 stdlib takes a capability value as an
// explicit argument, so the type system tracks what a function is
// allowed to do. Capability values can only be minted in `main` via
// `caps::init()`; from there they flow downward through call args
// until they reach the I/O syscall.
//
// v1 ships the *shape* of this API without the enforcement: the cap
// types are real struct types you can pass around, and `caps::init`
// returns a populated `Caps` bundle. Stage-1.4 will (a) add a
// flow-analysis pass that errors when a function calls a cap-
// requiring callee without holding the cap, and (b) rewrite the
// existing `mod fs` / `mod net` (currently empty) to take caps.
// Today the cap-aware helpers in this file are pure stubs — they
// declare the right signature so dependent code compiles, but the
// body just returns a placeholder.

struct CapFsRead {}
struct CapFsWrite {}
struct CapNetConnect {}
struct CapNetListen {}
struct CapProcSpawn {}
struct CapTimeRead {}
struct CapRand {}
struct CapEnvRead {}

// Master capability bundle. Held only by `main` after `caps::init()`.
struct Caps {
    fs_read: CapFsRead,
    fs_write: CapFsWrite,
    net_connect: CapNetConnect,
    net_listen: CapNetListen,
    proc_spawn: CapProcSpawn,
    time_read: CapTimeRead,
    rand: CapRand,
    env_read: CapEnvRead,
}

mod caps {
    /// Mint the master capability bundle. Stage-1.4 enforcement
    /// will allow this to be called from `main` only — every other
    /// function has to receive caps as arguments.
    pub fn init() -> Caps {
        return Caps {
            fs_read: CapFsRead {},
            fs_write: CapFsWrite {},
            net_connect: CapNetConnect {},
            net_listen: CapNetListen {},
            proc_spawn: CapProcSpawn {},
            time_read: CapTimeRead {},
            rand: CapRand {},
            env_read: CapEnvRead {},
        };
    }

    /// Drop a capability. Stage-1.4 enforcement will make a dropped
    /// cap impossible to use (the value is consumed). v1 stub
    /// just discards.
    pub fn drop_fs_read(_c: CapFsRead) -> void {}
    pub fn drop_fs_write(_c: CapFsWrite) -> void {}
    pub fn drop_net_connect(_c: CapNetConnect) -> void {}
    pub fn drop_net_listen(_c: CapNetListen) -> void {}
}

// --- time: the first capability-typed I/O surface ---
//
// `time::now` is the first real cap-typed I/O function in the
// stdlib. It returns the current Unix epoch seconds via libc's
// `time(NULL)` and requires a `ref(CapTimeRead)` argument — the
// caller must hold a `CapTimeRead` capability, which only `main`
// can mint via `caps::init()` and pass downward through the call
// graph. A function that never receives a `CapTimeRead` cannot
// call `time::now`, even transitively. This proves out the cap-
// typed I/O wedge end-to-end: a side-effecting function that
// requires an explicit capability token to invoke.
//
// The bare libc symbols are wrapped inside an `extern "C"` block so
// the only way to reach them from user code is through `time::now` /
// `now_ms` / `monotonic_ns`, which can't be called without the cap.
//
// Since 1.1 the module also has `now_ms`,
// `monotonic_ns`, a millisecond `Duration`, and pure RFC 3339 /
// ISO 8601 `format_iso8601` / `parse_iso8601` (fastC#72). Time zones
// other than UTC offsets, leap seconds and calendar arithmetic on
// `Duration` (months, years) are out of scope.

// A span of time with millisecond resolution, the unit `now_ms`
// returns. Signed, so it can hold the difference of two wall-clock
// readings either way round. Build one with `time::from_secs` /
// `time::from_millis`; arithmetic traps on i64 overflow like all
// signed fastC arithmetic.
struct Duration {
    ms: i64,
}

mod time {
    extern "C" {
        // `fc_time_now` is defined in `fastc_runtime.h`. It wraps
        // libc `time(NULL)` and widens to int64_t so the fastC
        // signature doesn't have to construct a NULL raw pointer
        // (the type system doesn't expose that cleanly today).
        unsafe fn fc_time_now() -> i64;
        // `fc_time_now_ms` / `fc_time_monotonic_ns` wrap
        // `clock_gettime(CLOCK_REALTIME)` / `clock_gettime(CLOCK_MONOTONIC)`.
        unsafe fn fc_time_now_ms() -> i64;
        unsafe fn fc_time_monotonic_ns() -> u64;
    }

    /// Return the current Unix epoch in seconds. Requires a
    /// `CapTimeRead` capability — the type signature makes the
    /// side effect visible at every call site. The cap is
    /// borrowed (`ref`) not consumed, so a single capability can
    /// be reused across many calls.
    pub fn now(_c: ref(CapTimeRead)) -> i64 {
        unsafe {
            return fc_time_now();
        }
    }

    /// Current Unix epoch in milliseconds (wall clock). Like `now`,
    /// this can jump backwards when the system clock is adjusted; use
    /// `monotonic_ns` to measure elapsed time.
    pub fn now_ms(_c: ref(CapTimeRead)) -> i64 {
        unsafe {
            return fc_time_now_ms();
        }
    }

    /// Nanoseconds from an unspecified fixed starting point
    /// (`CLOCK_MONOTONIC`). Never goes backwards within a process, so
    /// the difference of two readings is a valid elapsed time; the
    /// absolute value means nothing across processes or reboots.
    pub fn monotonic_ns(_c: ref(CapTimeRead)) -> u64 {
        unsafe {
            return fc_time_monotonic_ns();
        }
    }

    /// A duration of `s` whole seconds.
    @ensures(result.ms == (s * cast(i64, 1000)))
    pub fn from_secs(s: i64) -> Duration {
        return Duration { ms: (s * cast(i64, 1000)) };
    }

    /// A duration of `ms` milliseconds.
    @ensures(result.ms == ms)
    pub fn from_millis(ms: i64) -> Duration {
        return Duration { ms: ms };
    }

    /// Whole seconds in `d`, truncated toward zero.
    pub fn as_secs(d: Duration) -> i64 {
        return (d.ms / cast(i64, 1000));
    }

    /// Milliseconds in `d`.
    pub fn as_millis(d: Duration) -> i64 {
        return d.ms;
    }

    /// `a + b`.
    pub fn duration_add(a: Duration, b: Duration) -> Duration {
        return Duration { ms: (a.ms + b.ms) };
    }

    /// `a - b` (negative when `b` is longer).
    pub fn duration_sub(a: Duration, b: Duration) -> Duration {
        return Duration { ms: (a.ms - b.ms) };
    }

    /// The span from `start_ms` to `end_ms`, two `now_ms` readings.
    pub fn between(start_ms: i64, end_ms: i64) -> Duration {
        return Duration { ms: (end_ms - start_ms) };
    }

    // --- ISO 8601 / RFC 3339 (pure: no capability, no gmtime) ---
    //
    // Calendar arithmetic is Howard Hinnant's days-from-civil and
    // civil-from-days, on the proleptic Gregorian calendar in UTC.

    /// Days since 1970-01-01 of the civil date `y-m-d`.
    fn days_from_civil(y0: i64, m: i64, d: i64) -> i64 {
        let y: i64 = y0;
        if (m <= cast(i64, 2)) {
            y = (y - cast(i64, 1));
        }
        let era: i64 = (y / cast(i64, 400));
        if (y < cast(i64, 0)) {
            era = ((y - cast(i64, 399)) / cast(i64, 400));
        }
        let yoe: i64 = (y - (era * cast(i64, 400)));
        let mp: i64 = (m + cast(i64, 9));
        if (m > cast(i64, 2)) {
            mp = (m - cast(i64, 3));
        }
        let doy: i64 = ((((cast(i64, 153) * mp) + cast(i64, 2)) / cast(i64, 5)) + (d - cast(i64, 1)));
        let doe: i64 = ((((yoe * cast(i64, 365)) + (yoe / cast(i64, 4))) - (yoe / cast(i64, 100))) + doy);
        return (((era * cast(i64, 146097)) + doe) - cast(i64, 719468));
    }

    fn is_leap(y: i64) -> bool {
        if ((y % cast(i64, 4)) != cast(i64, 0)) {
            return false;
        }
        if ((y % cast(i64, 100)) != cast(i64, 0)) {
            return true;
        }
        return ((y % cast(i64, 400)) == cast(i64, 0));
    }

    fn days_in_month(y: i64, m: i64) -> i64 {
        if (m == cast(i64, 2)) {
            if (is_leap(y)) {
                return cast(i64, 29);
            }
            return cast(i64, 28);
        }
        if ((m == cast(i64, 4)) || ((m == cast(i64, 6)) || ((m == cast(i64, 9)) || (m == cast(i64, 11))))) {
            return cast(i64, 30);
        }
        return cast(i64, 31);
    }

    /// Append `v` as exactly `width` decimal digits, zero-padded.
    fn push_padded(out: mref(Str), v: i64, width: i64) -> void {
        let div: i64 = cast(i64, 1);
        let w: i64 = cast(i64, 1);
        while (w < width) {
            div = (div * cast(i64, 10));
            w = (w + cast(i64, 1));
        }
        while (div > cast(i64, 0)) {
            let digit: i64 = ((v / div) % cast(i64, 10));
            str::push_byte(out, cast(u8, (cast(i64, 48) + digit)));
            div = (div / cast(i64, 10));
        }
    }

    /// Format Unix epoch seconds as RFC 3339 / ISO 8601 UTC,
    /// `YYYY-MM-DDTHH:MM:SSZ`. Covers years 0000 through 9999; the
    /// precondition traps outside that range.
    @requires(epoch_secs >= cast(i64, -62167219200))
    @requires(epoch_secs <= cast(i64, 253402300799))
    @ensures(result.data.len == cast(usize, 20))
    pub fn format_iso8601(epoch_secs: i64) -> Str {
        // Floor division into days and seconds-of-day.
        let days: i64 = (epoch_secs / cast(i64, 86400));
        let sod: i64 = (epoch_secs - (days * cast(i64, 86400)));
        if (sod < cast(i64, 0)) {
            days = (days - cast(i64, 1));
            sod = (sod + cast(i64, 86400));
        }
        // civil-from-days
        let z: i64 = (days + cast(i64, 719468));
        let era: i64 = (z / cast(i64, 146097));
        if (z < cast(i64, 0)) {
            era = ((z - cast(i64, 146096)) / cast(i64, 146097));
        }
        let doe: i64 = (z - (era * cast(i64, 146097)));
        let yoe: i64 = ((((doe - (doe / cast(i64, 1460))) + (doe / cast(i64, 36524))) - (doe / cast(i64, 146096))) / cast(i64, 365));
        let doy: i64 = (doe - (((cast(i64, 365) * yoe) + (yoe / cast(i64, 4))) - (yoe / cast(i64, 100))));
        let mp: i64 = (((cast(i64, 5) * doy) + cast(i64, 2)) / cast(i64, 153));
        let d: i64 = ((doy - (((cast(i64, 153) * mp) + cast(i64, 2)) / cast(i64, 5))) + cast(i64, 1));
        let m: i64 = (mp + cast(i64, 3));
        if (mp >= cast(i64, 10)) {
            m = (mp - cast(i64, 9));
        }
        let y: i64 = (yoe + (era * cast(i64, 400)));
        if (m <= cast(i64, 2)) {
            y = (y + cast(i64, 1));
        }
        let out: Str = str::with_cap(cast(usize, 20));
        push_padded(addrm(out), y, cast(i64, 4));
        str::push_byte(addrm(out), cast(u8, 45));   // '-'
        push_padded(addrm(out), m, cast(i64, 2));
        str::push_byte(addrm(out), cast(u8, 45));
        push_padded(addrm(out), d, cast(i64, 2));
        str::push_byte(addrm(out), cast(u8, 84));   // 'T'
        push_padded(addrm(out), (sod / cast(i64, 3600)), cast(i64, 2));
        str::push_byte(addrm(out), cast(u8, 58));   // ':'
        push_padded(addrm(out), ((sod / cast(i64, 60)) % cast(i64, 60)), cast(i64, 2));
        str::push_byte(addrm(out), cast(u8, 58));
        push_padded(addrm(out), (sod % cast(i64, 60)), cast(i64, 2));
        str::push_byte(addrm(out), cast(u8, 90));   // 'Z'
        return out;
    }

    /// Byte `i` of `s`, or 0 past the end.
    fn byte_or_nul(s: ref(Str), i: usize) -> u8 {
        if (i >= (deref(s)).data.len) {
            return cast(u8, 0);
        }
        return str::byte_at(s, i);
    }

    /// Parse `width` decimal digits at `i`, or -1 if any is missing.
    fn digits_at(s: ref(Str), i: usize, width: usize) -> i64 {
        let v: i64 = cast(i64, 0);
        let k: usize = cast(usize, 0);
        while (k < width) {
            let b: u8 = byte_or_nul(s, (i + k));
            if ((b < cast(u8, 48)) || (b > cast(u8, 57))) {
                return cast(i64, -1);
            }
            v = ((v * cast(i64, 10)) + cast(i64, (b - cast(u8, 48))));
            k = (k + cast(usize, 1));
        }
        return v;
    }

    /// Parse an RFC 3339 timestamp, the profile of ISO 8601 that
    /// `format_iso8601` emits, into Unix epoch seconds:
    /// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)`. `T` and `Z`
    /// may be lower case. A fraction is accepted and dropped, which
    /// rounds toward negative infinity. Returns `none` on anything
    /// else, including impossible dates (2023-02-29), hour 24, leap
    /// second 60 (Unix time cannot represent it), a missing offset,
    /// and the basic `YYYYMMDD` and week/ordinal date forms.
    pub fn parse_iso8601(s: ref(Str)) -> opt(i64) {
        let n: usize = (deref(s)).data.len;
        if (n < cast(usize, 20)) {
            return none(i64);
        }
        let y: i64 = digits_at(s, cast(usize, 0), cast(usize, 4));
        let mo: i64 = digits_at(s, cast(usize, 5), cast(usize, 2));
        let d: i64 = digits_at(s, cast(usize, 8), cast(usize, 2));
        let h: i64 = digits_at(s, cast(usize, 11), cast(usize, 2));
        let mi: i64 = digits_at(s, cast(usize, 14), cast(usize, 2));
        let sec: i64 = digits_at(s, cast(usize, 17), cast(usize, 2));
        if ((y < cast(i64, 0)) || ((mo < cast(i64, 0)) || ((d < cast(i64, 0)) || ((h < cast(i64, 0)) || ((mi < cast(i64, 0)) || (sec < cast(i64, 0))))))) {
            return none(i64);
        }
        if (byte_or_nul(s, cast(usize, 4)) != cast(u8, 45)) {
            return none(i64);
        }
        if (byte_or_nul(s, cast(usize, 7)) != cast(u8, 45)) {
            return none(i64);
        }
        let t: u8 = byte_or_nul(s, cast(usize, 10));
        if ((t != cast(u8, 84)) && (t != cast(u8, 116))) {
            return none(i64);
        }
        if (byte_or_nul(s, cast(usize, 13)) != cast(u8, 58)) {
            return none(i64);
        }
        if (byte_or_nul(s, cast(usize, 16)) != cast(u8, 58)) {
            return none(i64);
        }
        if ((mo < cast(i64, 1)) || (mo > cast(i64, 12))) {
            return none(i64);
        }
        if ((d < cast(i64, 1)) || (d > days_in_month(y, mo))) {
            return none(i64);
        }
        if ((h > cast(i64, 23)) || ((mi > cast(i64, 59)) || (sec > cast(i64, 59)))) {
            return none(i64);
        }
        // Optional fraction: '.' followed by at least one digit.
        let i: usize = cast(usize, 19);
        if (byte_or_nul(s, i) == cast(u8, 46)) {
            i = (i + cast(usize, 1));
            let start: usize = i;
            let scanning: bool = true;
            while (scanning) {
                let b: u8 = byte_or_nul(s, i);
                if ((b >= cast(u8, 48)) && (b <= cast(u8, 57))) {
                    i = (i + cast(usize, 1));
                } else {
                    scanning = false;
                }
            }
            if (i == start) {
                return none(i64);
            }
        }
        // Offset: 'Z' / 'z', or '+HH:MM' / '-HH:MM'.
        let offset: i64 = cast(i64, 0);
        let z: u8 = byte_or_nul(s, i);
        if ((z == cast(u8, 90)) || (z == cast(u8, 122))) {
            i = (i + cast(usize, 1));
        } else {
            if ((z != cast(u8, 43)) && (z != cast(u8, 45))) {
                return none(i64);
            }
            let oh: i64 = digits_at(s, (i + cast(usize, 1)), cast(usize, 2));
            let om: i64 = digits_at(s, (i + cast(usize, 4)), cast(usize, 2));
            if ((oh < cast(i64, 0)) || ((om < cast(i64, 0)) || ((oh > cast(i64, 23)) || (om > cast(i64, 59))))) {
                return none(i64);
            }
            if (byte_or_nul(s, (i + cast(usize, 3))) != cast(u8, 58)) {
                return none(i64);
            }
            offset = ((oh * cast(i64, 3600)) + (om * cast(i64, 60)));
            if (z == cast(u8, 45)) {
                offset = (cast(i64, 0) - offset);
            }
            i = (i + cast(usize, 6));
        }
        if (i != n) {
            return none(i64);
        }
        let days: i64 = days_from_civil(y, mo, d);
        let local: i64 = ((((days * cast(i64, 86400)) + (h * cast(i64, 3600))) + (mi * cast(i64, 60))) + sec);
        return some((local - offset));
    }
}

mod env {
    extern "C" {
        // `fc_env_get` wraps libc `getenv` and casts to `const
        // uint8_t*` to match the fastC raw(u8) surface. Returns
        // the raw pointer libc gives us, which may be NULL if
        // the variable isn't set. Callers should check.
        unsafe fn fc_env_get(key: raw(u8)) -> raw(u8);
    }

    /// Look up an environment variable. Returns the raw cstr
    /// libc owns — do not free, do not retain past the next
    /// modifying setenv/unsetenv call. Requires a `CapEnvRead`
    /// capability so any module that reads env state has to
    /// declare it in its type. v1 returns the raw pointer
    /// directly; a follow-up will return `opt(raw(u8))` once
    /// `mod env` proves out as a vendor-able fastc-core package.
    pub fn get(_c: ref(CapEnvRead), key: raw(u8)) -> raw(u8) {
        mem::check_cstr(key);
        unsafe {
            return fc_env_get(key);
        }
    }
}

// --- fs: files and directories behind CapFsRead / CapFsWrite ---
//
// Added in 1.2 (fastC#66, #67): whole-file reads and writes, directory
// listing, creation and removal, rename and `stat`. Reading needs
// `CapFsRead`; anything that creates, changes or removes needs
// `CapFsWrite`. Paths are `ref(Str)`; a path containing a NUL byte
// fails with `InvalidPath` rather than being truncated.
//
// These functions return `opt(T)` (or `bool`) and the reason for a
// failure is read with `fs::last_error()` right after the call,
// errno-style. Every fs call sets it, to `FsError_Ok` on success. Since
// 1.3 the calls that return a value also have a `_res` variant
// returning `res(T, FsError)`, which carries the error with the result
// (`if let ok(v) = fs::read_to_str_res(c, p) { ... } else err(e) { ... }`).

/// Why an fs call failed. Variants are spelled `FsError_NotFound`, etc.
/// The order matches the FC_FS_* codes in fastc_runtime.h.
enum FsError {
    Ok,
    NotFound,
    PermissionDenied,
    AlreadyExists,
    IsDirectory,
    NotDirectory,
    NotEmpty,
    TooLarge,
    InvalidPath,
    Unsupported,
    Other,
}

/// What a path names. `fs::stat` does not follow symlinks.
enum FileKind {
    File,
    Dir,
    Symlink,
    Other,
}

// Result of `fs::stat`: size in bytes and kind.
struct FileStat {
    size: u64,
    kind: FileKind,
}

mod fs {
    extern "C" {
        // `fc_fs_exists` / `fc_fs_size_bytes` defined in
        // `fastc_runtime.h`. Both wrap libc `access` / `stat`
        // respectively and widen to int32_t / int64_t so the
        // fastC bindings stay platform-independent.
        unsafe fn fc_fs_exists(path: raw(u8)) -> i32;
        unsafe fn fc_fs_size_bytes(path: raw(u8)) -> i64;
        // Whole-file and directory helpers (fastC#66, #67). Each
        // takes a path as (pointer, length), returns 0 or -1 and
        // records an FC_FS_* code for `fc_fs_last_error`.
        unsafe fn fc_fs_last_error() -> i32;
        unsafe fn fc_fs_read_file(p: rawm(u8), n: usize, max: usize, out: mref(rawm(u8)), out_len: mref(usize)) -> i32;
        unsafe fn fc_fs_write_file(p: rawm(u8), n: usize, data: rawm(u8), len: usize, append: i32) -> i32;
        unsafe fn fc_fs_stat(p: rawm(u8), n: usize, size: mref(u64), kind: mref(i32)) -> i32;
        unsafe fn fc_fs_mkdir(p: rawm(u8), n: usize) -> i32;
        unsafe fn fc_fs_rmdir(p: rawm(u8), n: usize) -> i32;
        unsafe fn fc_fs_unlink(p: rawm(u8), n: usize) -> i32;
        unsafe fn fc_fs_rename(p: rawm(u8), n: usize, q: rawm(u8), m: usize) -> i32;
        unsafe fn fc_fs_list_dir(p: rawm(u8), n: usize, out: mref(rawm(u8)), out_len: mref(usize)) -> i32;
        unsafe fn fc_rawm_null() -> rawm(u8);
    }

    /// Return 1 if `path` exists and is reachable, 0 otherwise.
    /// Requires `CapFsRead`. Doesn't distinguish between "missing"
    /// and "permission denied"; use `stat` and `last_error` for that.
    // Trusted: `fc_fs_exists` returns `1` or `0` and nothing else.
    @ensures((result == 0) || (result == 1))
    pub fn exists(_c: ref(CapFsRead), path: raw(u8)) -> i32 {
        unsafe {
            return fc_fs_exists(path);
        }
    }

    /// Return the byte size of a regular file at `path`, or -1 if
    /// the path doesn't stat or isn't a regular file (directory,
    /// socket, fifo, etc). Requires `CapFsRead`. Widened to i64
    /// so callers don't have to worry about platform off_t size.
    // Trusted: `fc_fs_size_bytes` returns -1 or a regular file's
    // `st_size`, which is never negative.
    @ensures(result >= -1)
    pub fn size_bytes(_c: ref(CapFsRead), path: raw(u8)) -> i64 {
        unsafe {
            return fc_fs_size_bytes(path);
        }
    }

    /// Why the most recent fs call failed (`FsError_Ok` if it
    /// succeeded). Read it straight after the call that failed.
    pub fn last_error() -> FsError {
        let code: i32 = 0;
        unsafe {
            code = fc_fs_last_error();
        }
        return error_of(code);
    }

    /// A short message for `e`, as a C string. The common errors use
    /// the POSIX `strerror` wording (`"No such file or directory"`),
    /// so `path: message` lines read like `perror`'s.
    pub fn error_message(e: FsError) -> raw(u8) {
        if (e == FsError_Ok) {
            return cstr("Success");
        }
        if (e == FsError_NotFound) {
            return cstr("No such file or directory");
        }
        if (e == FsError_PermissionDenied) {
            return cstr("Permission denied");
        }
        if (e == FsError_AlreadyExists) {
            return cstr("File exists");
        }
        if (e == FsError_IsDirectory) {
            return cstr("Is a directory");
        }
        if (e == FsError_NotDirectory) {
            return cstr("Not a directory");
        }
        if (e == FsError_NotEmpty) {
            return cstr("Directory not empty");
        }
        if (e == FsError_TooLarge) {
            return cstr("File too large");
        }
        if (e == FsError_InvalidPath) {
            return cstr("Invalid path");
        }
        if (e == FsError_Unsupported) {
            return cstr("Operation not supported");
        }
        return cstr("Input/output error");
    }

    /// Default ceiling for `read_bytes` and `read_to_str`: 64 MiB
    /// (67108864 bytes). Use `read_bytes_max` for another limit.
    @ensures(result == cast(usize, 67108864))
    pub fn read_limit() -> usize {
        return cast(usize, 67108864);
    }

    /// Read the whole file at `path`. Requires `CapFsRead`. `none` if
    /// it cannot be read (`last_error`: `NotFound`, `PermissionDenied`,
    /// `IsDirectory`, ...) or is larger than `read_limit()` bytes
    /// (`TooLarge`; nothing is allocated for it). The caller owns the
    /// result (`vec::release`).
    pub fn read_bytes(c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[u8]) {
        return read_bytes_max(c, path, read_limit());
    }

    /// `read_bytes` with a caller-chosen ceiling of `max` bytes.
    pub fn read_bytes_max(_c: ref(CapFsRead), path: ref(Str), max: usize) -> opt(Vec[u8]) {
        let buf: rawm(u8) = rawm_null();
        let n: usize = cast(usize, 0);
        let r: i32 = 0;
        unsafe {
            r = fc_fs_read_file((deref(path)).data.data, (deref(path)).data.len, max, addrm(buf), addrm(n));
        }
        if (r != 0) {
            return none(Vec[u8]);
        }
        return some(adopt(buf, n));
    }

    /// Read the whole file at `path` as a `Str` (bytes, not checked
    /// for UTF-8). Same rules as `read_bytes`.
    pub fn read_to_str(c: ref(CapFsRead), path: ref(Str)) -> opt(Str) {
        if let some(v) = read_bytes(c, path) {
            return some(Str { data: v });
        }
        return none(Str);
    }

    /// Create or truncate `path` and write `data` to it. Requires
    /// `CapFsWrite`. True when every byte was written; false otherwise
    /// (see `last_error`). New files get mode 0666 minus the umask.
    pub fn write_bytes(_c: ref(CapFsWrite), path: ref(Str), data: ref(Vec[u8])) -> bool {
        unsafe {
            return (fc_fs_write_file((deref(path)).data.data, (deref(path)).data.len, (deref(data)).data, (deref(data)).len, 0) == 0);
        }
    }

    /// `write_bytes` for the bytes of a `Str`.
    pub fn write_str(c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool {
        return write_bytes(c, path, addr((deref(data)).data));
    }

    /// Append `data` to `path`, creating it if missing. Requires
    /// `CapFsWrite`. True when every byte was written.
    pub fn append_bytes(_c: ref(CapFsWrite), path: ref(Str), data: ref(Vec[u8])) -> bool {
        unsafe {
            return (fc_fs_write_file((deref(path)).data.data, (deref(path)).data.len, (deref(data)).data, (deref(data)).len, 1) == 0);
        }
    }

    /// `append_bytes` for the bytes of a `Str`.
    pub fn append_str(c: ref(CapFsWrite), path: ref(Str), data: ref(Str)) -> bool {
        return append_bytes(c, path, addr((deref(data)).data));
    }

    /// Size and kind of `path`. Requires `CapFsRead`. Symlinks are
    /// reported as `FileKind_Symlink` (with the link's own size), not
    /// followed, so a listing never silently leaves the directory it
    /// walks. `none` if the path does not exist or cannot be reached.
    pub fn stat(_c: ref(CapFsRead), path: ref(Str)) -> opt(FileStat) {
        let size: u64 = cast(u64, 0);
        let kind: i32 = 0;
        let r: i32 = 0;
        unsafe {
            r = fc_fs_stat((deref(path)).data.data, (deref(path)).data.len, addrm(size), addrm(kind));
        }
        if (r != 0) {
            return none(FileStat);
        }
        let k: FileKind = FileKind_Other;
        if (kind == 0) {
            k = FileKind_File;
        } else if (kind == 1) {
            k = FileKind_Dir;
        } else if (kind == 2) {
            k = FileKind_Symlink;
        }
        return some(FileStat { size: size, kind: k });
    }

    /// `read_bytes` as a `res`: the bytes, or why they could not be
    /// read. Since 1.3.
    pub fn read_bytes_res(c: ref(CapFsRead), path: ref(Str)) -> res(Vec[u8], FsError) {
        if let some(v) = read_bytes(c, path) {
            return ok(v);
        }
        return err(last_error());
    }

    /// `read_bytes_res`, typed as what a file another party can write
    /// holds: `untrusted(Vec[u8])` (since 1.6, RFC 0025). Only a
    /// `@validator` can read the bytes; `.len` is trusted.
    pub fn read_bytes_untrusted(c: ref(CapFsRead), path: ref(Str)) -> res(untrusted(Vec[u8]), FsError) {
        return read_bytes_res(c, path);
    }

    /// `read_to_str` as a `res`: the text, or why it could not be
    /// read. Since 1.3.
    pub fn read_to_str_res(c: ref(CapFsRead), path: ref(Str)) -> res(Str, FsError) {
        if let some(v) = read_to_str(c, path) {
            return ok(v);
        }
        return err(last_error());
    }

    /// `stat` as a `res`: size and kind, or why `path` could not be
    /// reached. Since 1.3.
    pub fn stat_res(c: ref(CapFsRead), path: ref(Str)) -> res(FileStat, FsError) {
        if let some(st) = stat(c, path) {
            return ok(st);
        }
        return err(last_error());
    }

    /// True if `path` is a directory (not a symlink to one). False if
    /// it is anything else or cannot be reached. Requires `CapFsRead`.
    pub fn is_dir(c: ref(CapFsRead), path: ref(Str)) -> bool {
        if let some(st) = stat(c, path) {
            return (st.kind == FileKind_Dir);
        }
        return false;
    }

    /// The names in directory `path`, sorted by byte value, without
    /// `.` and `..`. Requires `CapFsRead`. Names only, not full paths.
    /// `none` if `path` cannot be opened as a directory. The caller
    /// owns the `Vec` and every `Str` in it.
    pub fn list_dir(_c: ref(CapFsRead), path: ref(Str)) -> opt(Vec[Str]) {
        let buf: rawm(u8) = rawm_null();
        let n: usize = cast(usize, 0);
        let r: i32 = 0;
        unsafe {
            r = fc_fs_list_dir((deref(path)).data.data, (deref(path)).data.len, addrm(buf), addrm(n));
        }
        if (r != 0) {
            return none(Vec[Str]);
        }
        let names: Vec[Str] = vec::new(str::make());
        let cur: Str = str::make();
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                let b: u8 = at(buf, i);
                if (b == cast(u8, 0)) {
                    vec::push(addrm(names), cur);
                    cur = str::make();
                } else {
                    str::push_byte(addrm(cur), b);
                }
            }
            i = (i + cast(usize, 1));
        }
        str::dispose(addrm(cur));
        mem::release_bytes(buf);
        return some(names);
    }

    /// `list_dir` as a `res`: the names, or why `path` could not be
    /// listed. Since 1.3. The caller owns the `Vec` and every `Str`.
    pub fn list_dir_res(c: ref(CapFsRead), path: ref(Str)) -> res(Vec[Str], FsError) {
        if let some(names) = list_dir(c, path) {
            return ok(names);
        }
        return err(last_error());
    }

    /// Create directory `path` (mode 0777 minus the umask). Its
    /// parent must exist. Requires `CapFsWrite`. False with
    /// `AlreadyExists` if something is already there.
    pub fn create_dir(_c: ref(CapFsWrite), path: ref(Str)) -> bool {
        unsafe {
            return (fc_fs_mkdir((deref(path)).data.data, (deref(path)).data.len) == 0);
        }
    }

    /// Remove the empty directory `path`. Requires `CapFsWrite`.
    /// False with `NotEmpty` if it still has entries (there is no
    /// recursive remove).
    pub fn remove_dir(_c: ref(CapFsWrite), path: ref(Str)) -> bool {
        unsafe {
            return (fc_fs_rmdir((deref(path)).data.data, (deref(path)).data.len) == 0);
        }
    }

    /// Remove the file (or symlink) `path`. Requires `CapFsWrite`.
    pub fn remove_file(_c: ref(CapFsWrite), path: ref(Str)) -> bool {
        unsafe {
            return (fc_fs_unlink((deref(path)).data.data, (deref(path)).data.len) == 0);
        }
    }

    /// Rename `from` to `to`, replacing a file at `to`. Requires
    /// `CapFsWrite`.
    pub fn rename(_c: ref(CapFsWrite), from: ref(Str), to: ref(Str)) -> bool {
        unsafe {
            return (fc_fs_rename((deref(from)).data.data, (deref(from)).data.len, (deref(to)).data.data, (deref(to)).data.len) == 0);
        }
    }

    fn error_of(code: i32) -> FsError {
        if (code == 0) {
            return FsError_Ok;
        }
        if (code == 1) {
            return FsError_NotFound;
        }
        if (code == 2) {
            return FsError_PermissionDenied;
        }
        if (code == 3) {
            return FsError_AlreadyExists;
        }
        if (code == 4) {
            return FsError_IsDirectory;
        }
        if (code == 5) {
            return FsError_NotDirectory;
        }
        if (code == 6) {
            return FsError_NotEmpty;
        }
        if (code == 7) {
            return FsError_TooLarge;
        }
        if (code == 8) {
            return FsError_InvalidPath;
        }
        if (code == 9) {
            return FsError_Unsupported;
        }
        return FsError_Other;
    }

    fn rawm_null() -> rawm(u8) {
        unsafe {
            return fc_rawm_null();
        }
    }

    // Wrap a malloc'd runtime buffer as a `Vec[u8]` the caller owns.
    @ensures(result.len == n)
    fn adopt(buf: rawm(u8), n: usize) -> Vec[u8] {
        return Vec { data: cast(rawm(u8), buf), len: n, cap: n };
    }
}

// --- proc: run a program with CapProcSpawn (fastC#68) ---
//
// `proc::run` and `proc::output` start a program with an explicit
// argument vector through posix_spawnp(3): no shell, so arguments are
// passed literally (`"; rm -rf /"` is one argument, not a command). The
// program is looked up on PATH like execvp. stdin and stderr are
// inherited; `run` inherits stdout too, `output` captures it. Both wait
// for the child. As in `mod fs`, failure is `none` plus
// `proc::last_error()`; since 1.3, `run_res` and `output_res` return
// `res(T, ProcError)` instead. wasm32-wasi cannot start processes: every
// call fails there with `ProcError_Unsupported`.

/// Why a proc call failed. The order matches the FC_PROC_* codes in
/// fastc_runtime.h.
enum ProcError {
    Ok,
    NotFound,
    PermissionDenied,
    TooLarge,
    InvalidArgument,
    Unsupported,
    Other,
}

// How a child ended. `signal` is 0 when it exited normally, and then
// `code` is its exit status (0 to 255). When a signal killed it,
// `signal` is the signal number and `code` is -1.
struct ProcStatus {
    code: i32,
    signal: i32,
}

// `proc::output`'s result: the exit status and everything the child
// wrote to stdout.
struct ProcOutput {
    status: ProcStatus,
    stdout: Str,
}

mod proc {
    extern "C" {
        unsafe fn fc_proc_last_error() -> i32;
        unsafe fn fc_proc_spawn(argv_buf: rawm(u8), argv_len: usize, argc: i32, keep_output: i32, max: usize, out: mref(rawm(u8)), out_len: mref(usize), code: mref(i32), sig: mref(i32)) -> i32;
        unsafe fn fc_rawm_null() -> rawm(u8);
    }

    /// Default ceiling for `output`'s captured stdout: 64 MiB.
    @ensures(result == cast(usize, 67108864))
    pub fn output_limit() -> usize {
        return cast(usize, 67108864);
    }

    /// Run `program` with arguments `args` (not including the program
    /// name itself) and wait for it. Requires `CapProcSpawn`. stdout
    /// is inherited. `none` if it could not be started (`last_error`:
    /// `NotFound`, `PermissionDenied`, `InvalidArgument` for a NUL
    /// byte in an argument, `Unsupported` on WASI).
    pub fn run(_c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> opt(ProcStatus) {
        let argv: Vec[u8] = pack(program, args);
        let buf: rawm(u8) = rawm_null();
        let n: usize = cast(usize, 0);
        let code: i32 = 0;
        let sig: i32 = 0;
        let r: i32 = 0;
        unsafe {
            r = fc_proc_spawn(argv.data, argv.len, cast(i32, ((deref(args)).len + cast(usize, 1))), 0, cast(usize, 0), addrm(buf), addrm(n), addrm(code), addrm(sig));
        }
        vec::release(addrm(argv));
        if (r != 0) {
            return none(ProcStatus);
        }
        return some(ProcStatus { code: code, signal: sig });
    }

    /// Like `run`, but captures the child's stdout (up to
    /// `output_limit()` bytes; beyond that the rest is discarded and
    /// the call fails with `TooLarge` once the child exits). The caller
    /// owns `stdout` (`str::dispose`).
    pub fn output(c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> opt(ProcOutput) {
        return output_max(c, program, args, output_limit());
    }

    /// `run` as a `res`: how the child ended, or why it could not be
    /// started. Since 1.3.
    pub fn run_res(c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> res(ProcStatus, ProcError) {
        if let some(st) = run(c, program, args) {
            return ok(st);
        }
        return err(last_error());
    }

    /// `output` as a `res`: the status and captured stdout, or why the
    /// child could not be started or its output was too large. Since
    /// 1.3. The caller owns `stdout` (`str::dispose`).
    pub fn output_res(c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> res(ProcOutput, ProcError) {
        if let some(o) = output(c, program, args) {
            return ok(o);
        }
        return err(last_error());
    }

    /// `output_res`, typed as what another process wrote:
    /// `untrusted(ProcOutput)` (since 1.6, RFC 0025). Its fields are
    /// untrusted too; `peer::release_str` frees the captured stdout.
    pub fn output_untrusted(c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str])) -> res(untrusted(ProcOutput), ProcError) {
        return output_res(c, program, args);
    }

    /// `output` with a caller-chosen ceiling of `max` bytes.
    pub fn output_max(_c: ref(CapProcSpawn), program: ref(Str), args: ref(Vec[Str]), max: usize) -> opt(ProcOutput) {
        let argv: Vec[u8] = pack(program, args);
        let buf: rawm(u8) = rawm_null();
        let n: usize = cast(usize, 0);
        let code: i32 = 0;
        let sig: i32 = 0;
        let r: i32 = 0;
        unsafe {
            r = fc_proc_spawn(argv.data, argv.len, cast(i32, ((deref(args)).len + cast(usize, 1))), 1, max, addrm(buf), addrm(n), addrm(code), addrm(sig));
        }
        vec::release(addrm(argv));
        if (r != 0) {
            return none(ProcOutput);
        }
        let text: Str = Str { data: Vec { data: cast(rawm(u8), buf), len: n, cap: n } };
        return some(ProcOutput { status: ProcStatus { code: code, signal: sig }, stdout: text });
    }

    /// True when the child exited normally with status 0.
    @ensures(result == ((s.code == 0) && (s.signal == 0)))
    pub fn success(s: ProcStatus) -> bool {
        return ((s.code == 0) && (s.signal == 0));
    }

    /// Why the most recent proc call failed (`ProcError_Ok` if it
    /// succeeded).
    pub fn last_error() -> ProcError {
        let code: i32 = 0;
        unsafe {
            code = fc_proc_last_error();
        }
        if (code == 0) {
            return ProcError_Ok;
        }
        if (code == 1) {
            return ProcError_NotFound;
        }
        if (code == 2) {
            return ProcError_PermissionDenied;
        }
        if (code == 3) {
            return ProcError_TooLarge;
        }
        if (code == 4) {
            return ProcError_InvalidArgument;
        }
        if (code == 5) {
            return ProcError_Unsupported;
        }
        return ProcError_Other;
    }

    /// A short message for `e`, as a C string.
    pub fn error_message(e: ProcError) -> raw(u8) {
        if (e == ProcError_Ok) {
            return cstr("Success");
        }
        if (e == ProcError_NotFound) {
            return cstr("No such file or directory");
        }
        if (e == ProcError_PermissionDenied) {
            return cstr("Permission denied");
        }
        if (e == ProcError_TooLarge) {
            return cstr("Output too large");
        }
        if (e == ProcError_InvalidArgument) {
            return cstr("Invalid argument");
        }
        if (e == ProcError_Unsupported) {
            return cstr("Operation not supported");
        }
        return cstr("Input/output error");
    }

    // The program and its arguments as NUL-terminated strings back to
    // back, the layout `fc_proc_spawn` takes. A NUL inside a string
    // makes the count mismatch, which the runtime rejects.
    fn pack(program: ref(Str), args: ref(Vec[Str])) -> Vec[u8] {
        let out: Vec[u8] = vec::new(cast(u8, 0));
        append_nul(addrm(out), program);
        let i: usize = cast(usize, 0);
        let n: usize = (deref(args)).len;
        while (i < n) {
            // Borrow the element in place: a `Str` can't be copied out.
            let buf: rawm(Str) = (deref(args)).data;
            unsafe {
                append_nul(addrm(out), addr(at(buf, i)));
            }
            i = (i + cast(usize, 1));
        }
        return out;
    }

    fn append_nul(out: mref(Vec[u8]), s: ref(Str)) -> void {
        let n: usize = (deref(s)).data.len;
        let src: rawm(u8) = (deref(s)).data.data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                vec::push(out, at(src, i));
            }
            i = (i + cast(usize, 1));
        }
        vec::push(out, cast(u8, 0));
    }

    fn rawm_null() -> rawm(u8) {
        unsafe {
            return fc_rawm_null();
        }
    }
}

mod rand {
    extern "C" {
        // Defined in `fastc_runtime.h`. `fc_rand_seed` / `fc_rand_u32`
        // drive a global 32-bit LCG (Numerical Recipes constants,
        // full period 2^32). `fc_os_entropy_fill` reads the operating
        // system's secure random source (getrandom(2) on Linux,
        // arc4random_buf(3) on macOS and the BSDs, random_get on WASI)
        // and traps if there is none.
        unsafe fn fc_rand_seed(seed: u32) -> void;
        unsafe fn fc_rand_u32() -> u32;
        unsafe fn fc_secure_u64() -> u64;
        unsafe fn fc_os_entropy_fill(buf: rawm(u8), n: usize) -> void;
    }

    /// Draw a full-width word from the OS source used by fill_bytes.
    pub fn secure_u64(_c: ref(CapRand)) -> u64 {
        unsafe {
            return fc_secure_u64();
        }
    }

    /// Re-seed the `next_u32` stream. Requires `CapRand`. After
    /// `seed(c, s)` the stream is reproducible, which is what tests
    /// want. Without a call to `seed`, the stream is seeded from OS
    /// entropy on first use, so separate runs differ. Has no effect on
    /// `fill_bytes`.
    pub fn seed(_c: ref(CapRand), s: u32) -> void {
        unsafe {
            fc_rand_seed(s);
        }
    }

    /// Draw the next u32 from the seedable stream. Requires
    /// `CapRand`. **Not cryptographically secure**: a 32-bit LCG whose
    /// outputs reveal its state. Fine for simulations, sampling and
    /// shuffling; use `fill_bytes` for anything that must be
    /// unpredictable (identifiers, tokens, keys).
    pub fn next_u32(_c: ref(CapRand)) -> u32 {
        unsafe {
            return fc_rand_u32();
        }
    }

    /// Fill `n` bytes at `buf` from the operating system's secure
    /// random source. Requires `CapRand`. Unaffected by `seed`; traps
    /// if the platform has no entropy source rather than return
    /// predictable bytes. `buf` must point to at least `n` writable
    /// bytes, which the compiler can't check: an `unsafe fn` since 1.5
    /// (#217). Safe code uses `random_bytes`.
    pub unsafe fn fill_bytes(_c: ref(CapRand), buf: rawm(u8), n: usize) -> void {
        unsafe {
            fc_os_entropy_fill(buf, n);
        }
    }

    /// `n` bytes of OS entropy in a fresh `Vec[u8]` (see `fill_bytes`).
    /// The caller owns the result.
    @ensures(result.len == n)
    pub fn random_bytes(c: ref(CapRand), n: usize) -> Vec[u8] {
        let out: Vec[u8] = vec::with_capacity(cast(u8, 0), n);
        unsafe {
            fill_bytes(c, out.data, n);
        }
        out.len = n;
        return out;
    }
}

// --- uuid: RFC 4122 / RFC 9562 identifiers (fastc-core preview) ---
//
// Since 1.1 in the prelude; the standalone
// `fastc-core-uuid` repository does not contain code yet.
//
// A `Uuid` is 128 bits held as two big-endian halves: `hi` is bytes
// 0..8 of the RFC layout, `lo` bytes 8..16. Only `v4` touches the
// outside world, and only through `CapRand`; `nil`, `parse`, `format`
// and `version` are pure.
//
// `v4` reads its random bits from the operating system's secure
// source through `rand::fill_bytes`, never from the seedable
// `rand::next_u32` LCG.

struct Uuid {
    hi: u64,
    lo: u64,
}

impl Eq for Uuid {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        return (((deref(self)).hi == (deref(other)).hi) && ((deref(self)).lo == (deref(other)).lo));
    }
}

mod uuid {
    /// The nil UUID, all 128 bits zero.
    pub fn nil() -> Uuid {
        return Uuid { hi: cast(u64, 0), lo: cast(u64, 0) };
    }

    /// True for the nil UUID.
    pub fn is_nil(u: Uuid) -> bool {
        return ((u.hi == cast(u64, 0)) && (u.lo == cast(u64, 0)));
    }

    /// True when `a` and `b` are the same 128 bits.
    pub fn equal(a: Uuid, b: Uuid) -> bool {
        return ((a.hi == b.hi) && (a.lo == b.lo));
    }

    /// The version field: the high nibble of byte 6 (4 for `v4`).
    pub fn version(u: Uuid) -> i32 {
        return cast(i32, ((u.hi >> cast(u64, 12)) & cast(u64, 15)));
    }

    /// Generate a random (version 4) UUID: 122 bits of OS entropy
    /// read through `CapRand` (`rand::fill_bytes`), with the version
    /// nibble set to 4 and the variant bits to `10` (RFC 4122 §4.4).
    /// The seedable `next_u32` stream is not used, so `rand::seed` does
    /// not make UUIDs repeat. Traps if the platform has no entropy
    /// source.
    @ensures(((result.hi >> cast(u64, 12)) & cast(u64, 15)) == cast(u64, 4))
    @ensures((result.lo >> cast(u64, 62)) == cast(u64, 2))
    pub fn v4(c: ref(CapRand)) -> Uuid {
        let buf: rawm(u8) = mem::alloc_array(cast(usize, 16), cast(usize, 1));
        unsafe {
            rand::fill_bytes(c, buf, cast(usize, 16));
        }
        let hi: u64 = cast(u64, 0);
        let lo: u64 = cast(u64, 0);
        let i: usize = cast(usize, 0);
        while (i < cast(usize, 8)) {
            unsafe {
                hi = ((hi << cast(u64, 8)) | cast(u64, at(buf, i)));
                lo = ((lo << cast(u64, 8)) | cast(u64, at(buf, (i + cast(usize, 8)))));
            }
            i = (i + cast(usize, 1));
        }
        mem::release_bytes(buf);
        // Version: clear bits 15..12 of `hi` (mask 0xF000 = 61440) and
        // set them to 0100 (0x4000 = 16384).
        hi = ((hi - (hi & cast(u64, 61440))) | cast(u64, 16384));
        // Variant: keep the low 62 bits of `lo`, set the top two to 10.
        lo = ((lo & ((cast(u64, 1) << cast(u64, 62)) - cast(u64, 1))) | (cast(u64, 1) << cast(u64, 63)));
        return Uuid { hi: hi, lo: lo };
    }

    /// Format as the canonical 36-byte `8-4-4-4-12` lowercase form,
    /// e.g. `"f81d4fae-7dec-11d0-a765-00a0c91e6bf6"`.
    @ensures(result.data.len == cast(usize, 36))
    pub fn format(u: Uuid) -> Str {
        let out: Str = str::with_cap(cast(usize, 36));
        let digits: raw(u8) = cstr("0123456789abcdef");
        let k: u64 = cast(u64, 0);
        while (k < cast(u64, 32)) {
            // Symbol k is nibble k of the 128-bit big-endian value.
            if ((k == cast(u64, 8)) || ((k == cast(u64, 12)) || ((k == cast(u64, 16)) || (k == cast(u64, 20))))) {
                str::push_byte(addrm(out), cast(u8, 45));   // '-'
            }
            let word: u64 = u.hi;
            let pos: u64 = k;
            if (k >= cast(u64, 16)) {
                word = u.lo;
                pos = (k - cast(u64, 16));
            }
            let nib: u64 = ((word >> (cast(u64, 60) - (pos * cast(u64, 4)))) & cast(u64, 15));
            unsafe {
                str::push_byte(addrm(out), at(digits, cast(usize, nib)));
            }
            k = (k + cast(u64, 1));
        }
        return out;
    }

    /// Parse the canonical `8-4-4-4-12` form. Hex digits may be upper
    /// or lower case (RFC 4122 §3); anything else returns `none`:
    /// wrong length, missing or misplaced hyphens, non-hex bytes,
    /// braces, a `urn:uuid:` prefix or surrounding whitespace.
    pub fn parse(s: ref(Str)) -> opt(Uuid) {
        let n: usize = (deref(s)).data.len;
        if (n != cast(usize, 36)) {
            return none(Uuid);
        }
        let src: rawm(u8) = (deref(s)).data.data;
        let hi: u64 = cast(u64, 0);
        let lo: u64 = cast(u64, 0);
        let nibbles: u64 = cast(u64, 0);
        let i: usize = cast(usize, 0);
        while (i < n) {
            let b: u8 = cast(u8, 0);
            unsafe {
                b = at(src, i);
            }
            let hyphen_slot: bool = ((i == cast(usize, 8)) || ((i == cast(usize, 13)) || ((i == cast(usize, 18)) || (i == cast(usize, 23)))));
            if (hyphen_slot) {
                if (b != cast(u8, 45)) {
                    return none(Uuid);
                }
            } else {
                let v: i32 = hex_value(b);
                if (v < 0) {
                    return none(Uuid);
                }
                if (nibbles < cast(u64, 16)) {
                    hi = ((hi << cast(u64, 4)) | cast(u64, v));
                } else {
                    lo = ((lo << cast(u64, 4)) | cast(u64, v));
                }
                nibbles = (nibbles + cast(u64, 1));
            }
            i = (i + cast(usize, 1));
        }
        return some(Uuid { hi: hi, lo: lo });
    }

    /// Value of an ASCII hex digit in either case, or -1.
    fn hex_value(b: u8) -> i32 {
        if ((b >= cast(u8, 48)) && (b <= cast(u8, 57))) {
            return cast(i32, (b - cast(u8, 48)));
        }
        if ((b >= cast(u8, 97)) && (b <= cast(u8, 102))) {
            return (cast(i32, (b - cast(u8, 97))) + 10);
        }
        if ((b >= cast(u8, 65)) && (b <= cast(u8, 70))) {
            return (cast(i32, (b - cast(u8, 65))) + 10);
        }
        return -1;
    }
}

// --- crypto: SHA-256, HMAC-SHA-256, constant-time compare, secure
//     random bytes (fastc-core-crypto-primitives preview) ---
//
// Since 1.2 in the prelude; the standalone
// `fastc-core-crypto-primitives` repository does not contain code yet.
//
// SECURITY NOTE. This code is NOT audited and NOT certified (no FIPS
// 140-3, no NIST CAVP validation). It follows FIPS 180-4 (SHA-256) and
// RFC 2104 (HMAC) and passes their published test vectors, but it makes
// no side-channel guarantee beyond best effort: `constant_time_compare`
// is written without data-dependent branches or table lookups, yet a C
// compiler is in principle free to turn branch-free source into
// branching machine code, and key material that is overwritten before
// it is freed may still be left in memory if the compiler removes the
// stores. For production secrets (keys, password hashes, tokens that
// guard money or data), call libsodium (or another vetted library)
// through fastC's FFI instead.
//
// Conventions, as in `mod base64`: bytes go in as `ref(Vec[u8])` (text
// is `addr(s.data)` for a `Str s`), digests come back as a fresh
// 32-byte `Vec[u8]` that the caller owns (`vec::release`). Everything
// is pure except `random_bytes`, which needs `CapRand`.

mod crypto {
    /// Streaming SHA-256 state: create with `sha256_new`, feed with
    /// `sha256_update`, finish with `sha256_finish`. `sha256_finish`
    /// releases the state's buffers, so a `Sha256` is used once.
    pub struct Sha256 {
        state: Vec[u32],
        sched: Vec[u32],
        block: Vec[u8],
        fill: usize,
        total: u64,
    }

    /// Rotate right by `n` bits. Only called with constant `n` in 1..31,
    /// so neither shift is by 0 or 32.
    fn rotr(x: u32, n: u32) -> u32 {
        return ((x >> n) | (x << (cast(u32, 32) - n)));
    }

    /// A `Vec[u8]` of `n` zero bytes.
    fn zeroed(n: usize) -> Vec[u8] {
        let v: Vec[u8] = vec::with_capacity(cast(u8, 0), n);
        v.len = n;
        return v;
    }

    /// Overwrite every byte of `v` with zero, then free it. Best effort:
    /// a C compiler may drop stores to memory that is freed right after.
    fn wipe(v: mref(Vec[u8])) -> void {
        let n: usize = (deref(v)).len;
        let p: rawm(u8) = (deref(v)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                at(p, i) = cast(u8, 0);
            }
            i = (i + cast(usize, 1));
        }
        vec::release(v);
    }

    /// `wipe` for `u32` buffers (the hash state and message schedule).
    fn wipe_words(v: mref(Vec[u32])) -> void {
        let n: usize = (deref(v)).len;
        let p: rawm(u32) = (deref(v)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                at(p, i) = cast(u32, 0);
            }
            i = (i + cast(usize, 1));
        }
        vec::release(v);
    }

    /// A fresh SHA-256 state (FIPS 180-4 §5.3.3 initial hash value).
    pub fn sha256_new() -> Sha256 {
        let st: Vec[u32] = vec::with_capacity(cast(u32, 0), cast(usize, 8));
        st.len = cast(usize, 8);
        let h: rawm(u32) = st.data;
        unsafe {
            at(h, cast(usize, 0)) = cast(u32, 0x6a09e667);
            at(h, cast(usize, 1)) = cast(u32, 0xbb67ae85);
            at(h, cast(usize, 2)) = cast(u32, 0x3c6ef372);
            at(h, cast(usize, 3)) = cast(u32, 0xa54ff53a);
            at(h, cast(usize, 4)) = cast(u32, 0x510e527f);
            at(h, cast(usize, 5)) = cast(u32, 0x9b05688c);
            at(h, cast(usize, 6)) = cast(u32, 0x1f83d9ab);
            at(h, cast(usize, 7)) = cast(u32, 0x5be0cd19);
        }
        // Words 0..64: the round constants K (FIPS 180-4 §4.2.2).
        // Words 64..128: the message schedule W of the current block.
        let sc: Vec[u32] = vec::with_capacity(cast(u32, 0), cast(usize, 128));
        sc.len = cast(usize, 128);
        let k: rawm(u32) = sc.data;
        unsafe {
            at(k, cast(usize, 0)) = cast(u32, 0x428a2f98);
            at(k, cast(usize, 1)) = cast(u32, 0x71374491);
            at(k, cast(usize, 2)) = cast(u32, 0xb5c0fbcf);
            at(k, cast(usize, 3)) = cast(u32, 0xe9b5dba5);
            at(k, cast(usize, 4)) = cast(u32, 0x3956c25b);
            at(k, cast(usize, 5)) = cast(u32, 0x59f111f1);
            at(k, cast(usize, 6)) = cast(u32, 0x923f82a4);
            at(k, cast(usize, 7)) = cast(u32, 0xab1c5ed5);
            at(k, cast(usize, 8)) = cast(u32, 0xd807aa98);
            at(k, cast(usize, 9)) = cast(u32, 0x12835b01);
            at(k, cast(usize, 10)) = cast(u32, 0x243185be);
            at(k, cast(usize, 11)) = cast(u32, 0x550c7dc3);
            at(k, cast(usize, 12)) = cast(u32, 0x72be5d74);
            at(k, cast(usize, 13)) = cast(u32, 0x80deb1fe);
            at(k, cast(usize, 14)) = cast(u32, 0x9bdc06a7);
            at(k, cast(usize, 15)) = cast(u32, 0xc19bf174);
            at(k, cast(usize, 16)) = cast(u32, 0xe49b69c1);
            at(k, cast(usize, 17)) = cast(u32, 0xefbe4786);
            at(k, cast(usize, 18)) = cast(u32, 0x0fc19dc6);
            at(k, cast(usize, 19)) = cast(u32, 0x240ca1cc);
            at(k, cast(usize, 20)) = cast(u32, 0x2de92c6f);
            at(k, cast(usize, 21)) = cast(u32, 0x4a7484aa);
            at(k, cast(usize, 22)) = cast(u32, 0x5cb0a9dc);
            at(k, cast(usize, 23)) = cast(u32, 0x76f988da);
            at(k, cast(usize, 24)) = cast(u32, 0x983e5152);
            at(k, cast(usize, 25)) = cast(u32, 0xa831c66d);
            at(k, cast(usize, 26)) = cast(u32, 0xb00327c8);
            at(k, cast(usize, 27)) = cast(u32, 0xbf597fc7);
            at(k, cast(usize, 28)) = cast(u32, 0xc6e00bf3);
            at(k, cast(usize, 29)) = cast(u32, 0xd5a79147);
            at(k, cast(usize, 30)) = cast(u32, 0x06ca6351);
            at(k, cast(usize, 31)) = cast(u32, 0x14292967);
            at(k, cast(usize, 32)) = cast(u32, 0x27b70a85);
            at(k, cast(usize, 33)) = cast(u32, 0x2e1b2138);
            at(k, cast(usize, 34)) = cast(u32, 0x4d2c6dfc);
            at(k, cast(usize, 35)) = cast(u32, 0x53380d13);
            at(k, cast(usize, 36)) = cast(u32, 0x650a7354);
            at(k, cast(usize, 37)) = cast(u32, 0x766a0abb);
            at(k, cast(usize, 38)) = cast(u32, 0x81c2c92e);
            at(k, cast(usize, 39)) = cast(u32, 0x92722c85);
            at(k, cast(usize, 40)) = cast(u32, 0xa2bfe8a1);
            at(k, cast(usize, 41)) = cast(u32, 0xa81a664b);
            at(k, cast(usize, 42)) = cast(u32, 0xc24b8b70);
            at(k, cast(usize, 43)) = cast(u32, 0xc76c51a3);
            at(k, cast(usize, 44)) = cast(u32, 0xd192e819);
            at(k, cast(usize, 45)) = cast(u32, 0xd6990624);
            at(k, cast(usize, 46)) = cast(u32, 0xf40e3585);
            at(k, cast(usize, 47)) = cast(u32, 0x106aa070);
            at(k, cast(usize, 48)) = cast(u32, 0x19a4c116);
            at(k, cast(usize, 49)) = cast(u32, 0x1e376c08);
            at(k, cast(usize, 50)) = cast(u32, 0x2748774c);
            at(k, cast(usize, 51)) = cast(u32, 0x34b0bcb5);
            at(k, cast(usize, 52)) = cast(u32, 0x391c0cb3);
            at(k, cast(usize, 53)) = cast(u32, 0x4ed8aa4a);
            at(k, cast(usize, 54)) = cast(u32, 0x5b9cca4f);
            at(k, cast(usize, 55)) = cast(u32, 0x682e6ff3);
            at(k, cast(usize, 56)) = cast(u32, 0x748f82ee);
            at(k, cast(usize, 57)) = cast(u32, 0x78a5636f);
            at(k, cast(usize, 58)) = cast(u32, 0x84c87814);
            at(k, cast(usize, 59)) = cast(u32, 0x8cc70208);
            at(k, cast(usize, 60)) = cast(u32, 0x90befffa);
            at(k, cast(usize, 61)) = cast(u32, 0xa4506ceb);
            at(k, cast(usize, 62)) = cast(u32, 0xbef9a3f7);
            at(k, cast(usize, 63)) = cast(u32, 0xc67178f2);
        }
        return Sha256 { state: st, sched: sc, block: zeroed(cast(usize, 64)), fill: cast(usize, 0), total: cast(u64, 0) };
    }

    /// Process the 64-byte block at `src[off..off + 64]` (FIPS 180-4
    /// §6.2.2). The rounds add modulo 2^32, so the function wraps (RFC
    /// 0033); its index arithmetic stays far below `usize`'s range
    /// (`t < 80`, `off + 64 <= n`).
    @overflow(wrap)
    fn compress(ctx: mref(Sha256), src: rawm(u8), off: usize) -> void {
        let h: rawm(u32) = (deref(ctx)).state.data;
        let k: rawm(u32) = (deref(ctx)).sched.data;
        let t: usize = cast(usize, 0);
        unsafe {
            while (t < cast(usize, 16)) {
                let j: usize = (off + (t * cast(usize, 4)));
                let w: u32 = ((((cast(u32, at(src, j)) << cast(u32, 24)) | (cast(u32, at(src, (j + cast(usize, 1)))) << cast(u32, 16))) | (cast(u32, at(src, (j + cast(usize, 2)))) << cast(u32, 8))) | cast(u32, at(src, (j + cast(usize, 3)))));
                at(k, (cast(usize, 64) + t)) = w;
                t = (t + cast(usize, 1));
            }
            while (t < cast(usize, 64)) {
                let w15: u32 = at(k, ((cast(usize, 64) + t) - cast(usize, 15)));
                let w2: u32 = at(k, ((cast(usize, 64) + t) - cast(usize, 2)));
                let s0: u32 = ((rotr(w15, cast(u32, 7)) ^ rotr(w15, cast(u32, 18))) ^ (w15 >> cast(u32, 3)));
                let s1: u32 = ((rotr(w2, cast(u32, 17)) ^ rotr(w2, cast(u32, 19))) ^ (w2 >> cast(u32, 10)));
                at(k, (cast(usize, 64) + t)) = (((at(k, ((cast(usize, 64) + t) - cast(usize, 16))) + s0) + at(k, ((cast(usize, 64) + t) - cast(usize, 7)))) + s1);
                t = (t + cast(usize, 1));
            }
            let a: u32 = at(h, cast(usize, 0));
            let b: u32 = at(h, cast(usize, 1));
            let c: u32 = at(h, cast(usize, 2));
            let d: u32 = at(h, cast(usize, 3));
            let e: u32 = at(h, cast(usize, 4));
            let f: u32 = at(h, cast(usize, 5));
            let g: u32 = at(h, cast(usize, 6));
            let hh: u32 = at(h, cast(usize, 7));
            t = cast(usize, 0);
            while (t < cast(usize, 64)) {
                let big1: u32 = ((rotr(e, cast(u32, 6)) ^ rotr(e, cast(u32, 11))) ^ rotr(e, cast(u32, 25)));
                let ch: u32 = ((e & f) ^ ((~e) & g));
                let t1: u32 = ((((hh + big1) + ch) + at(k, t)) + at(k, (cast(usize, 64) + t)));
                let big0: u32 = ((rotr(a, cast(u32, 2)) ^ rotr(a, cast(u32, 13))) ^ rotr(a, cast(u32, 22)));
                let maj: u32 = (((a & b) ^ (a & c)) ^ (b & c));
                let t2: u32 = (big0 + maj);
                hh = g;
                g = f;
                f = e;
                e = (d + t1);
                d = c;
                c = b;
                b = a;
                a = (t1 + t2);
                t = (t + cast(usize, 1));
            }
            at(h, cast(usize, 0)) = (at(h, cast(usize, 0)) + a);
            at(h, cast(usize, 1)) = (at(h, cast(usize, 1)) + b);
            at(h, cast(usize, 2)) = (at(h, cast(usize, 2)) + c);
            at(h, cast(usize, 3)) = (at(h, cast(usize, 3)) + d);
            at(h, cast(usize, 4)) = (at(h, cast(usize, 4)) + e);
            at(h, cast(usize, 5)) = (at(h, cast(usize, 5)) + f);
            at(h, cast(usize, 6)) = (at(h, cast(usize, 6)) + g);
            at(h, cast(usize, 7)) = (at(h, cast(usize, 7)) + hh);
        }
    }

    /// Feed `n` bytes at `src` into the state.
    fn absorb(ctx: mref(Sha256), src: rawm(u8), n: usize) -> void {
        (deref(ctx)).total = ((deref(ctx)).total + cast(u64, n));
        let blk: rawm(u8) = (deref(ctx)).block.data;
        let i: usize = cast(usize, 0);
        // Top up a partially filled block first.
        while ((i < n) && ((deref(ctx)).fill != cast(usize, 0))) {
            unsafe {
                at(blk, (deref(ctx)).fill) = at(src, i);
            }
            (deref(ctx)).fill = ((deref(ctx)).fill + cast(usize, 1));
            i = (i + cast(usize, 1));
            if ((deref(ctx)).fill == cast(usize, 64)) {
                compress(ctx, blk, cast(usize, 0));
                (deref(ctx)).fill = cast(usize, 0);
            }
        }
        // Whole blocks straight from the input.
        while ((n - i) >= cast(usize, 64)) {
            compress(ctx, src, i);
            i = (i + cast(usize, 64));
        }
        // Keep the tail for the next call.
        while (i < n) {
            unsafe {
                at(blk, (deref(ctx)).fill) = at(src, i);
            }
            (deref(ctx)).fill = ((deref(ctx)).fill + cast(usize, 1));
            i = (i + cast(usize, 1));
        }
    }

    /// Trap on a context `sha256_finish` already released: its buffers
    /// are gone (#217).
    fn live(ctx: ref(Sha256)) -> void {
        if ((deref(ctx)).block.len != cast(usize, 64)) {
            mem::trap();
        }
    }

    /// Append `data` to the message. FIPS 180-4 limits a message to
    /// 2^64 - 1 bits; the precondition keeps the total under 2^61 bytes.
    @requires((deref(ctx)).total <= (cast(u64, 2305843009213693951) - cast(u64, (deref(data)).len)))
    pub fn sha256_update(ctx: mref(Sha256), data: ref(Vec[u8])) -> void {
        live(addr(deref(ctx)));
        absorb(ctx, (deref(data)).data, (deref(data)).len);
    }

    /// Pad the message (FIPS 180-4 §5.1.1), return the 32-byte digest
    /// and release the state's buffers. Do not use `ctx` afterwards.
    @ensures(result.len == cast(usize, 32))
    pub fn sha256_finish(ctx: mref(Sha256)) -> Vec[u8] {
        live(addr(deref(ctx)));
        let bits: u64 = ((deref(ctx)).total << cast(u64, 3));
        let pad: Vec[u8] = zeroed(cast(usize, 72));
        let p: rawm(u8) = pad.data;
        unsafe {
            at(p, cast(usize, 0)) = cast(u8, 128);
        }
        // One 0x80 byte, then zeros up to 56 mod 64, then the length.
        let fill: usize = (deref(ctx)).fill;
        let zeros: usize = cast(usize, 55);
        if (fill <= cast(usize, 55)) {
            zeros = (cast(usize, 55) - fill);
        } else {
            zeros = (cast(usize, 119) - fill);
        }
        let j: usize = cast(usize, 0);
        while (j < cast(usize, 8)) {
            unsafe {
                at(p, ((cast(usize, 1) + zeros) + j)) = cast(u8, ((bits >> (cast(u64, 56) - (cast(u64, j) * cast(u64, 8)))) & cast(u64, 255)));
            }
            j = (j + cast(usize, 1));
        }
        absorb(ctx, p, ((cast(usize, 1) + zeros) + cast(usize, 8)));
        vec::release(addrm(pad));
        let out: Vec[u8] = zeroed(cast(usize, 32));
        let o: rawm(u8) = out.data;
        let h: rawm(u32) = (deref(ctx)).state.data;
        let i: usize = cast(usize, 0);
        while (i < cast(usize, 8)) {
            unsafe {
                let w: u32 = at(h, i);
                at(o, (i * cast(usize, 4))) = cast(u8, (w >> cast(u32, 24)));
                at(o, ((i * cast(usize, 4)) + cast(usize, 1))) = cast(u8, ((w >> cast(u32, 16)) & cast(u32, 255)));
                at(o, ((i * cast(usize, 4)) + cast(usize, 2))) = cast(u8, ((w >> cast(u32, 8)) & cast(u32, 255)));
                at(o, ((i * cast(usize, 4)) + cast(usize, 3))) = cast(u8, (w & cast(u32, 255)));
            }
            i = (i + cast(usize, 1));
        }
        wipe_words(addrm((deref(ctx)).state));
        wipe_words(addrm((deref(ctx)).sched));
        wipe(addrm((deref(ctx)).block));
        (deref(ctx)).fill = cast(usize, 0);
        (deref(ctx)).total = cast(u64, 0);
        return out;
    }

    /// SHA-256 (FIPS 180-4) of `data`: a fresh 32-byte digest.
    /// `sha256("abc")` is `ba7816bf...f20015ad`.
    @ensures(result.len == cast(usize, 32))
    pub fn sha256(data: ref(Vec[u8])) -> Vec[u8] {
        let ctx: Sha256 = sha256_new();
        absorb(addrm(ctx), (deref(data)).data, (deref(data)).len);
        return sha256_finish(addrm(ctx));
    }

    /// HMAC-SHA-256 (RFC 2104, FIPS 198-1) of `data` under `key`: a
    /// fresh 32-byte tag. Keys longer than the 64-byte block are hashed
    /// first; shorter keys are zero-padded. Compare tags with
    /// `constant_time_compare`, never with `str::eq` or a loop that
    /// stops at the first difference.
    @ensures(result.len == cast(usize, 32))
    pub fn hmac_sha256(key: ref(Vec[u8]), data: ref(Vec[u8])) -> Vec[u8] {
        let k0: Vec[u8] = zeroed(cast(usize, 64));
        let kp: rawm(u8) = k0.data;
        let klen: usize = (deref(key)).len;
        let ksrc: rawm(u8) = (deref(key)).data;
        let i: usize = cast(usize, 0);
        if (klen > cast(usize, 64)) {
            let kd: Vec[u8] = sha256(key);
            let kdp: rawm(u8) = kd.data;
            while (i < cast(usize, 32)) {
                unsafe {
                    at(kp, i) = at(kdp, i);
                }
                i = (i + cast(usize, 1));
            }
            wipe(addrm(kd));
        } else {
            while (i < klen) {
                unsafe {
                    at(kp, i) = at(ksrc, i);
                }
                i = (i + cast(usize, 1));
            }
        }
        let pad: Vec[u8] = zeroed(cast(usize, 64));
        let pp: rawm(u8) = pad.data;
        // Inner hash: H((K0 ^ ipad) || data).
        i = cast(usize, 0);
        while (i < cast(usize, 64)) {
            unsafe {
                at(pp, i) = (at(kp, i) ^ cast(u8, 54));
            }
            i = (i + cast(usize, 1));
        }
        let inner: Sha256 = sha256_new();
        absorb(addrm(inner), pp, cast(usize, 64));
        absorb(addrm(inner), (deref(data)).data, (deref(data)).len);
        let ih: Vec[u8] = sha256_finish(addrm(inner));
        // Outer hash: H((K0 ^ opad) || inner).
        i = cast(usize, 0);
        while (i < cast(usize, 64)) {
            unsafe {
                at(pp, i) = (at(kp, i) ^ cast(u8, 92));
            }
            i = (i + cast(usize, 1));
        }
        let outer: Sha256 = sha256_new();
        absorb(addrm(outer), pp, cast(usize, 64));
        absorb(addrm(outer), ih.data, ih.len);
        let tag: Vec[u8] = sha256_finish(addrm(outer));
        wipe(addrm(ih));
        wipe(addrm(pad));
        wipe(addrm(k0));
        return tag;
    }

    /// Byte-string equality whose running time depends only on the two
    /// lengths, never on the contents or on where the first difference
    /// is: every byte position up to `max(len(a), len(b))` is visited,
    /// differences are OR-ed into an accumulator, and the only branches
    /// test the loop index against the (public) lengths. Different
    /// lengths compare unequal. Best effort: see the security note at
    /// the top of `mod crypto`.
    pub fn constant_time_compare(a: ref(Vec[u8]), b: ref(Vec[u8])) -> bool {
        let la: usize = (deref(a)).len;
        let lb: usize = (deref(b)).len;
        let pa: rawm(u8) = (deref(a)).data;
        let pb: rawm(u8) = (deref(b)).data;
        let n: usize = la;
        if (lb > n) {
            n = lb;
        }
        let diff: u64 = cast(u64, (la ^ lb));
        let i: usize = cast(usize, 0);
        while (i < n) {
            let x: u8 = cast(u8, 0);
            let y: u8 = cast(u8, 0);
            unsafe {
                if (i < la) {
                    x = at(pa, i);
                }
                if (i < lb) {
                    y = at(pb, i);
                }
            }
            diff = (diff | cast(u64, (x ^ y)));
            i = (i + cast(usize, 1));
        }
        return (diff == cast(u64, 0));
    }

    /// `n` bytes from the operating system's secure random source, via
    /// `rand::fill_bytes` (requires `CapRand`; traps if the platform has
    /// no entropy source). Suitable for keys, nonces and tokens. The
    /// caller owns the result.
    @ensures(result.len == n)
    pub fn random_bytes(c: ref(CapRand), n: usize) -> Vec[u8] {
        let out: Vec[u8] = zeroed(n);
        unsafe {
            rand::fill_bytes(c, out.data, n);
        }
        return out;
    }
}

// --- regex: Thompson-NFA regular expressions (fastc-core-regex preview) ---
//
// Since 1.2 in the prelude; the standalone `fastc-core-regex`
// repository does not contain code yet.
//
// A pattern is compiled into a small instruction program (Thompson's
// construction) and run by a Pike VM: every NFA state is tracked at
// once, so matching never backtracks. `is_match`, `find` and `find_at`
// take O(n * m) time for an n-byte text and an m-instruction program
// (m is at most about twice the pattern length), whatever the pattern
// or the text. There are no backreferences, lookaround or lazy
// quantifiers: those are what make backtracking engines exponential.
//
// Supported syntax (byte-oriented; one byte is one character):
//
//   c        a literal byte: anything not listed below
//   .        any byte except `\n`
//   [abc]    a byte in the set; ranges `a-z`; a `]` right after `[` or
//            `[^` and a `-` first or last are literal; `\` escapes
//   [^abc]   a byte not in the set (this does match `\n`)
//   ^        start of the text (not of a line)
//   $        end of the text (not before a final `\n`)
//   x*       zero or more x, greedy
//   x+       one or more x, greedy
//   x?       zero or one x, greedy
//   xy       x followed by y
//   x|y      x or y; the left alternative is preferred
//   (x)      grouping (no capture is reported)
//   \n \t \r \f \v       newline, tab, CR, form feed, vertical tab
//   \ + any other byte that is not an ASCII letter or digit: that byte
//            literally (`\.`, `\*`, `\\`, `\(`, `\[`, `\{`, ...)
//
// Everything else is a compile error: `\` before any other letter or
// digit (`\d`, `\w`, `\b`, `\1`, ...), `{` and `}` (bounded repetition
// is not supported), a quantifier with nothing to repeat (`*a`, `(*a)`,
// `^*`) or after another quantifier (`a**`, `a*?`, `a+*`), unbalanced
// parentheses, an unterminated `[`, a reversed range (`[z-a]`),
// groups nested more than 256 deep and patterns over 16 MiB.
//
// Which match is reported follows Perl / Python `re.search`: the
// leftmost starting position, and among the matches that start there,
// the one a backtracking engine would find first (greedy quantifiers,
// left alternative first). `find_all` returns the non-overlapping
// matches left to right, with Python 3.7+ `re.finditer`'s handling of
// empty matches.
// One known difference from Python: when a repeated group can match the
// empty string, the end of a match can differ (`(a*|b)*` on "ab" is
// 0..2 here, 0..1 in Python), because the VM keeps one thread per NFA
// state rather than per backtracking path. Whether a match exists and
// where the leftmost one starts always agree.

mod regex {
    /// A compiled pattern. Build with `compile`, free with `release`.
    pub struct Regex {
        code: Vec[i32],
        classes: Vec[u8],
        ninst: usize,
    }

    /// A match: bytes `start..end` of the text (`end` exclusive).
    pub struct Match {
        start: usize,
        end: usize,
    }

    /// Why a pattern did not compile: `code` (0 for a valid pattern; see
    /// `error_message`) and the byte offset in the pattern.
    pub struct RegexError {
        code: i32,
        pos: usize,
    }

    // Instructions are three i32s: opcode, x, y. Jump targets are
    // relative to the instruction's own index.
    //
    //   0 MATCH
    //   1 CHAR  x = byte
    //   2 ANY   (any byte but `\n`)
    //   3 CLASS x = index of a 32-byte bitmap in `classes`
    //   4 SPLIT x, y: try pc + x first, then pc + y
    //   5 JMP   x
    //   6 BOL   (position 0)
    //   7 EOL   (position n)

    struct Parser {
        pat: rawm(u8),
        n: usize,
        pos: usize,
        code: Vec[i32],
        classes: Vec[u8],
        error: i32,
        err_pos: usize,
        depth: usize,
    }

    /// Human-readable text for `RegexError.code`.
    pub fn error_message(e: RegexError) -> raw(u8) {
        if (e.code == 0) {
            return cstr("no error");
        }
        if (e.code == 1) {
            return cstr("unbalanced ')'");
        }
        if (e.code == 2) {
            return cstr("missing ')'");
        }
        if (e.code == 3) {
            return cstr("nothing to repeat");
        }
        if (e.code == 4) {
            return cstr("multiple repeat");
        }
        if (e.code == 5) {
            return cstr("unterminated character class");
        }
        if (e.code == 6) {
            return cstr("bad character range");
        }
        if (e.code == 7) {
            return cstr("unsupported escape");
        }
        if (e.code == 8) {
            return cstr("'{' and '}' are not supported");
        }
        if (e.code == 9) {
            return cstr("groups nested too deeply");
        }
        return cstr("pattern too long");
    }

    fn fail(p: mref(Parser), code: i32, pos: usize) -> bool {
        (deref(p)).error = code;
        (deref(p)).err_pos = pos;
        return false;
    }

    fn peek(p: mref(Parser)) -> u8 {
        let b: u8 = cast(u8, 0);
        unsafe {
            b = at((deref(p)).pat, (deref(p)).pos);
        }
        return b;
    }

    fn ninst(p: mref(Parser)) -> usize {
        return ((deref(p)).code.len / cast(usize, 3));
    }

    fn emit(p: mref(Parser), op: i32, x: i32, y: i32) -> void {
        vec::push(addrm((deref(p)).code), op);
        vec::push(addrm((deref(p)).code), x);
        vec::push(addrm((deref(p)).code), y);
    }

    /// Insert an instruction before instruction `idx`, shifting the
    /// rest up by one. Relative jumps inside the shifted code keep
    /// their targets.
    fn insert_at(p: mref(Parser), idx: usize, op: i32, x: i32, y: i32) -> void {
        emit(p, 0, 0, 0);
        let c: rawm(i32) = (deref(p)).code.data;
        let i: usize = ((deref(p)).code.len - cast(usize, 1));
        let lo: usize = ((idx * cast(usize, 3)) + cast(usize, 3));
        while (i >= lo) {
            unsafe {
                at(c, i) = at(c, (i - cast(usize, 3)));
            }
            i = (i - cast(usize, 1));
        }
        unsafe {
            at(c, (idx * cast(usize, 3))) = op;
            at(c, ((idx * cast(usize, 3)) + cast(usize, 1))) = x;
            at(c, ((idx * cast(usize, 3)) + cast(usize, 2))) = y;
        }
    }

    fn set_x(p: mref(Parser), idx: usize, x: i32) -> void {
        let c: rawm(i32) = (deref(p)).code.data;
        unsafe {
            at(c, ((idx * cast(usize, 3)) + cast(usize, 1))) = x;
        }
    }

    fn is_quant(b: u8) -> bool {
        return (((b == cast(u8, 42)) || (b == cast(u8, 43))) || (b == cast(u8, 63)));
    }

    fn is_alnum(b: u8) -> bool {
        if ((b >= cast(u8, 48)) && (b <= cast(u8, 57))) {
            return true;
        }
        if ((b >= cast(u8, 65)) && (b <= cast(u8, 90))) {
            return true;
        }
        return ((b >= cast(u8, 97)) && (b <= cast(u8, 122)));
    }

    /// The byte an escape `\b` stands for, or -1 if unsupported.
    /// `p.pos` is on the byte after the backslash.
    fn escape_value(b: u8) -> i32 {
        if (b == cast(u8, 110)) {
            return 10;
        }
        if (b == cast(u8, 116)) {
            return 9;
        }
        if (b == cast(u8, 114)) {
            return 13;
        }
        if (b == cast(u8, 102)) {
            return 12;
        }
        if (b == cast(u8, 118)) {
            return 11;
        }
        if (is_alnum(b)) {
            return -1;
        }
        return cast(i32, b);
    }

    /// One byte of a character class, escapes included; -1 after an
    /// error.
    fn class_byte(p: mref(Parser)) -> i32 {
        let b: u8 = peek(p);
        if (b != cast(u8, 92)) {
            (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
            return cast(i32, b);
        }
        let at_esc: usize = (deref(p)).pos;
        (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
        if ((deref(p)).pos >= (deref(p)).n) {
            discard(fail(p, 5, at_esc));
            return -1;
        }
        let v: i32 = escape_value(peek(p));
        if (v < 0) {
            discard(fail(p, 7, at_esc));
            return -1;
        }
        (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
        return v;
    }

    /// `[...]` at `p.pos`.
    fn parse_class(p: mref(Parser)) -> bool {
        let open: usize = (deref(p)).pos;
        (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
        let negate: bool = false;
        if ((deref(p)).pos < (deref(p)).n) {
            if (peek(p) == cast(u8, 94)) {
                negate = true;
                (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
            }
        }
        let idx: usize = ((deref(p)).classes.len / cast(usize, 32));
        let k: usize = cast(usize, 0);
        while (k < cast(usize, 32)) {
            vec::push(addrm((deref(p)).classes), cast(u8, 0));
            k = (k + cast(usize, 1));
        }
        let bm: rawm(u8) = (deref(p)).classes.data;
        let base: usize = (idx * cast(usize, 32));
        let first: bool = true;
        while (true) {
            if ((deref(p)).pos >= (deref(p)).n) {
                return fail(p, 5, open);
            }
            if ((peek(p) == cast(u8, 93)) && (!first)) {
                (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
                break;
            }
            first = false;
            let lo_pos: usize = (deref(p)).pos;
            let lo: i32 = class_byte(p);
            if (lo < 0) {
                return false;
            }
            let hi: i32 = lo;
            // `a-z`, unless the `-` is the last byte before `]`.
            if (((deref(p)).pos + cast(usize, 1)) < (deref(p)).n) {
                let dash: u8 = peek(p);
                let after: u8 = cast(u8, 0);
                unsafe {
                    after = at((deref(p)).pat, ((deref(p)).pos + cast(usize, 1)));
                }
                if ((dash == cast(u8, 45)) && (after != cast(u8, 93))) {
                    (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
                    hi = class_byte(p);
                    if (hi < 0) {
                        return false;
                    }
                    if (hi < lo) {
                        return fail(p, 6, lo_pos);
                    }
                }
            }
            let c: i32 = lo;
            while (c <= hi) {
                let slot: usize = (base + cast(usize, (c / 8)));
                unsafe {
                    at(bm, slot) = (at(bm, slot) | cast(u8, (1 << (c % 8))));
                }
                c = (c + 1);
            }
        }
        if (negate) {
            k = cast(usize, 0);
            while (k < cast(usize, 32)) {
                unsafe {
                    at(bm, (base + k)) = (~at(bm, (base + k)));
                }
                k = (k + cast(usize, 1));
            }
        }
        emit(p, 3, cast(i32, idx), 0);
        return true;
    }

    /// One atom: a literal, `.`, `^`, `$`, a class or a group.
    fn parse_atom(p: mref(Parser)) -> bool {
        let start: usize = (deref(p)).pos;
        let b: u8 = peek(p);
        if (b == cast(u8, 40)) {
            (deref(p)).depth = ((deref(p)).depth + cast(usize, 1));
            if ((deref(p)).depth > cast(usize, 256)) {
                return fail(p, 9, start);
            }
            (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
            if (!parse_alt(p)) {
                return false;
            }
            if ((deref(p)).pos >= (deref(p)).n) {
                return fail(p, 2, start);
            }
            (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
            (deref(p)).depth = ((deref(p)).depth - cast(usize, 1));
            return true;
        }
        if (b == cast(u8, 91)) {
            return parse_class(p);
        }
        if ((b == cast(u8, 123)) || (b == cast(u8, 125))) {
            return fail(p, 8, start);
        }
        (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
        if (b == cast(u8, 46)) {
            emit(p, 2, 0, 0);
            return true;
        }
        if (b == cast(u8, 94)) {
            emit(p, 6, 0, 0);
            return true;
        }
        if (b == cast(u8, 36)) {
            emit(p, 7, 0, 0);
            return true;
        }
        if (b == cast(u8, 92)) {
            if ((deref(p)).pos >= (deref(p)).n) {
                return fail(p, 7, start);
            }
            let v: i32 = escape_value(peek(p));
            if (v < 0) {
                return fail(p, 7, start);
            }
            (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
            emit(p, 1, v, 0);
            return true;
        }
        emit(p, 1, cast(i32, b), 0);
        return true;
    }

    /// An atom and at most one quantifier.
    fn parse_repeat(p: mref(Parser)) -> bool {
        let start: usize = ninst(p);
        let b: u8 = peek(p);
        if (is_quant(b)) {
            return fail(p, 3, (deref(p)).pos);
        }
        let assertion: bool = ((b == cast(u8, 94)) || (b == cast(u8, 36)));
        if (!parse_atom(p)) {
            return false;
        }
        if ((deref(p)).pos >= (deref(p)).n) {
            return true;
        }
        let q: u8 = peek(p);
        if (!is_quant(q)) {
            return true;
        }
        if (assertion) {
            return fail(p, 3, (deref(p)).pos);
        }
        (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
        let len: i32 = cast(i32, (ninst(p) - start));
        if (q == cast(u8, 42)) {
            // L: SPLIT +1, +len+2; atom; JMP L
            insert_at(p, start, 4, 1, (len + 2));
            emit(p, 5, (0 - (len + 1)), 0);
        } else {
            if (q == cast(u8, 43)) {
                // atom; SPLIT -len, +1
                emit(p, 4, (0 - len), 1);
            } else {
                // SPLIT +1, +len+1; atom
                insert_at(p, start, 4, 1, (len + 1));
            }
        }
        if ((deref(p)).pos < (deref(p)).n) {
            if (is_quant(peek(p))) {
                return fail(p, 4, (deref(p)).pos);
            }
        }
        return true;
    }

    /// A possibly empty sequence, up to `|`, `)` or the end.
    fn parse_concat(p: mref(Parser)) -> bool {
        while ((deref(p)).pos < (deref(p)).n) {
            let b: u8 = peek(p);
            if ((b == cast(u8, 124)) || (b == cast(u8, 41))) {
                return true;
            }
            if (!parse_repeat(p)) {
                return false;
            }
        }
        return true;
    }

    /// `x|y|...`. Each branch but the last becomes
    /// `SPLIT +1, +len+2; branch; JMP end`.
    fn parse_alt(p: mref(Parser)) -> bool {
        let jumps: Vec[usize] = vec::new(cast(usize, 0));
        let good: bool = true;
        while (true) {
            let start: usize = ninst(p);
            if (!parse_concat(p)) {
                good = false;
                break;
            }
            if ((deref(p)).pos >= (deref(p)).n) {
                break;
            }
            if (peek(p) != cast(u8, 124)) {
                break;
            }
            (deref(p)).pos = ((deref(p)).pos + cast(usize, 1));
            let len: i32 = cast(i32, (ninst(p) - start));
            insert_at(p, start, 4, 1, (len + 2));
            vec::push(addrm(jumps), ninst(p));
            emit(p, 5, 0, 0);
        }
        if (good) {
            let end: usize = ninst(p);
            let j: usize = cast(usize, 0);
            while (j < jumps.len) {
                let at_j: usize = vec::get(addr(jumps), j);
                set_x(p, at_j, cast(i32, (end - at_j)));
                j = (j + cast(usize, 1));
            }
        }
        vec::release(addrm(jumps));
        return good;
    }

    /// Parse `pattern` into `p`; false (with `p.error` set) on error.
    fn parse_all(p: mref(Parser)) -> bool {
        // Keeps every jump offset well inside i32.
        if ((deref(p)).n > cast(usize, 16777216)) {
            return fail(p, 10, cast(usize, 0));
        }
        if (!parse_alt(p)) {
            return false;
        }
        if ((deref(p)).pos < (deref(p)).n) {
            // `parse_alt` stops early only at a `)` with no `(`.
            return fail(p, 1, (deref(p)).pos);
        }
        emit(p, 0, 0, 0);
        return true;
    }

    fn new_parser(pattern: ref(Str)) -> Parser {
        return Parser {
            pat: (deref(pattern)).data.data,
            n: (deref(pattern)).data.len,
            pos: cast(usize, 0),
            code: vec::new(cast(i32, 0)),
            classes: vec::new(cast(u8, 0)),
            error: 0,
            err_pos: cast(usize, 0),
            depth: cast(usize, 0),
        };
    }

    /// Compile `pattern`. Returns `none` if it is not valid in the
    /// syntax above; `check` says why. The caller owns the result and
    /// frees it with `release`.
    pub fn compile(pattern: ref(Str)) -> opt(Regex) {
        let p: Parser = new_parser(pattern);
        if (!parse_all(addrm(p))) {
            vec::release(addrm(p.code));
            vec::release(addrm(p.classes));
            return none(Regex);
        }
        let n: usize = (p.code.len / cast(usize, 3));
        return some(Regex { code: p.code, classes: p.classes, ninst: n });
    }

    /// Validate `pattern` without keeping the program: `code` is 0 for a
    /// valid pattern, else the error and the byte offset it was found
    /// at (`error_message` has the text).
    pub fn check(pattern: ref(Str)) -> RegexError {
        let p: Parser = new_parser(pattern);
        let good: bool = parse_all(addrm(p));
        vec::release(addrm(p.code));
        vec::release(addrm(p.classes));
        if (good) {
            return RegexError { code: 0, pos: cast(usize, 0) };
        }
        return RegexError { code: p.error, pos: p.err_pos };
    }

    /// Free a compiled pattern. Do not use `re` afterwards.
    pub fn release(re: mref(Regex)) -> void {
        vec::release(addrm((deref(re)).code));
        vec::release(addrm((deref(re)).classes));
        (deref(re)).ninst = cast(usize, 0);
    }

    /// Pike VM state for one search. `cur`/`nxt` are thread lists
    /// (pc, start) in priority order.
    struct Vm {
        code: rawm(i32),
        cls: rawm(u8),
        text: rawm(u8),
        n: usize,
        cur_pc: rawm(usize),
        cur_st: rawm(usize),
        cur_len: usize,
        nxt_pc: rawm(usize),
        nxt_st: rawm(usize),
        nxt_len: usize,
        mark: rawm(usize),
        exited: rawm(usize),
        stack: rawm(usize),
    }

    /// Add the thread at `pc0` (and everything reachable from it
    /// without consuming input) to the next list, in priority order.
    /// `gen` marks the states already on that list.
    ///
    /// Loop back edges (`JMP` back for `x*`, `SPLIT` back for `x+`) are
    /// handled apart. Reaching one whose loop start is already on the
    /// list means the iteration matched the empty string; like a
    /// backtracking engine, the thread then leaves the loop instead of
    /// iterating again (`(|a)*` on `"a"` matches the empty string at 0,
    /// as in Python). A back edge iterates at most once per call (its
    /// loop start is then marked) and leaves at most once (`exited`), and
    /// every other state is expanded once, so a call does O(m) work and
    /// pushes at most 2m + 4m + 1 entries.
    fn add_thread(vm: mref(Vm), pc0: usize, st: usize, pos: usize, gen: usize) -> void {
        let code: rawm(i32) = (deref(vm)).code;
        let mark: rawm(usize) = (deref(vm)).mark;
        let exited: rawm(usize) = (deref(vm)).exited;
        let stack: rawm(usize) = (deref(vm)).stack;
        let sp: usize = cast(usize, 1);
        unsafe {
            at(stack, cast(usize, 0)) = pc0;
            while (sp > cast(usize, 0)) {
                sp = (sp - cast(usize, 1));
                let pc: usize = at(stack, sp);
                let op: i32 = at(code, (pc * cast(usize, 3)));
                let x: i64 = cast(i64, at(code, ((pc * cast(usize, 3)) + cast(usize, 1))));
                let y: i64 = cast(i64, at(code, ((pc * cast(usize, 3)) + cast(usize, 2))));
                let back: bool = (((op == 5) || (op == 4)) && (x < cast(i64, 0)));
                if (!back) {
                    if (at(mark, pc) == gen) {
                        continue;
                    }
                    at(mark, pc) = gen;
                }
                if (back) {
                    let target: usize = cast(usize, (cast(i64, pc) + x));
                    let again: bool = (at(mark, target) != gen);
                    if (!again) {
                        // Leaving: only the first (highest-priority) time.
                        if (at(exited, pc) == gen) {
                            continue;
                        }
                        at(exited, pc) = gen;
                    }
                    if (op == 5) {
                        // `x*`: iterate again, or leave after an empty one.
                        if (again) {
                            at(stack, sp) = target;
                        } else {
                            at(stack, sp) = (pc + cast(usize, 1));
                        }
                        sp = (sp + cast(usize, 1));
                    } else {
                        // `x+`: SPLIT back, +1. Leaving is the second choice.
                        at(stack, sp) = cast(usize, (cast(i64, pc) + y));
                        sp = (sp + cast(usize, 1));
                        if (again) {
                            at(stack, sp) = target;
                            sp = (sp + cast(usize, 1));
                        }
                    }
                } else {
                    if (op == 5) {
                        at(stack, sp) = cast(usize, (cast(i64, pc) + x));
                        sp = (sp + cast(usize, 1));
                    } else {
                        if (op == 4) {
                            at(stack, sp) = cast(usize, (cast(i64, pc) + y));
                            at(stack, (sp + cast(usize, 1))) = cast(usize, (cast(i64, pc) + x));
                            sp = (sp + cast(usize, 2));
                        } else {
                            if (op == 6) {
                                if (pos == cast(usize, 0)) {
                                    at(stack, sp) = (pc + cast(usize, 1));
                                    sp = (sp + cast(usize, 1));
                                }
                            } else {
                                if (op == 7) {
                                    if (pos == (deref(vm)).n) {
                                        at(stack, sp) = (pc + cast(usize, 1));
                                        sp = (sp + cast(usize, 1));
                                    }
                                } else {
                                    let k: usize = (deref(vm)).nxt_len;
                                    at((deref(vm)).nxt_pc, k) = pc;
                                    at((deref(vm)).nxt_st, k) = st;
                                    (deref(vm)).nxt_len = (k + cast(usize, 1));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Make the next list current and empty the (old current) list.
    fn swap_lists(vm: mref(Vm)) -> void {
        let pc: rawm(usize) = (deref(vm)).cur_pc;
        let st: rawm(usize) = (deref(vm)).cur_st;
        (deref(vm)).cur_pc = (deref(vm)).nxt_pc;
        (deref(vm)).cur_st = (deref(vm)).nxt_st;
        (deref(vm)).cur_len = (deref(vm)).nxt_len;
        (deref(vm)).nxt_pc = pc;
        (deref(vm)).nxt_st = st;
        (deref(vm)).nxt_len = cast(usize, 0);
    }

    /// Search `text` from byte `from` for the leftmost-first match.
    /// An empty match at `no_empty_at` is skipped (pass a value above
    /// the text length for none). With `any`, stop at the first match
    /// found. O((n - from + 1) * ninst) time.
    fn search(re: ref(Regex), text: ref(Str), from: usize, no_empty_at: usize, any: bool, out: mref(Match)) -> bool {
        let m: usize = (deref(re)).ninst;
        // A released regex (`regex::release` empties it) matches nothing.
        if (m == cast(usize, 0)) {
            return false;
        }
        let n: usize = (deref(text)).data.len;
        // Zero-filled, so no state is marked at the first generation.
        let cur_pc: Vec[usize] = vec::with_capacity(cast(usize, 0), m);
        let cur_st: Vec[usize] = vec::with_capacity(cast(usize, 0), m);
        let nxt_pc: Vec[usize] = vec::with_capacity(cast(usize, 0), m);
        let nxt_st: Vec[usize] = vec::with_capacity(cast(usize, 0), m);
        let mark: Vec[usize] = vec::with_capacity(cast(usize, 0), m);
        let exited: Vec[usize] = vec::with_capacity(cast(usize, 0), m);
        // See `add_thread` for the bound on the stack.
        let stack: Vec[usize] = vec::with_capacity(cast(usize, 0), ((m * cast(usize, 6)) + cast(usize, 8)));
        let vm: Vm = Vm {
            code: (deref(re)).code.data,
            cls: (deref(re)).classes.data,
            text: (deref(text)).data.data,
            n: n,
            cur_pc: cur_pc.data,
            cur_st: cur_st.data,
            cur_len: cast(usize, 0),
            nxt_pc: nxt_pc.data,
            nxt_st: nxt_st.data,
            nxt_len: cast(usize, 0),
            mark: mark.data,
            exited: exited.data,
            stack: stack.data,
        };
        let found: bool = false;
        let pos: usize = from;
        while (true) {
            // Threads already in the list (from earlier starts) have
            // priority over a thread starting here.
            if (!found) {
                add_thread(addrm(vm), cast(usize, 0), pos, pos, (pos + cast(usize, 1)));
            }
            swap_lists(addrm(vm));
            if (vm.cur_len == cast(usize, 0)) {
                if (found) {
                    break;
                }
            }
            let i: usize = cast(usize, 0);
            while (i < vm.cur_len) {
                let pc: usize = cast(usize, 0);
                let st: usize = cast(usize, 0);
                let op: i32 = 0;
                let x: i32 = 0;
                unsafe {
                    pc = at(vm.cur_pc, i);
                    st = at(vm.cur_st, i);
                    op = at(vm.code, (pc * cast(usize, 3)));
                    x = at(vm.code, ((pc * cast(usize, 3)) + cast(usize, 1)));
                }
                if (op == 0) {
                    if (pos != no_empty_at) {
                        found = true;
                        (deref(out)).start = st;
                        (deref(out)).end = pos;
                        if (any) {
                            break;
                        }
                        // Lower-priority threads are cut.
                        break;
                    }
                } else {
                    if (pos < n) {
                        let c: u8 = cast(u8, 0);
                        let take: bool = false;
                        unsafe {
                            c = at(vm.text, pos);
                            if (op == 1) {
                                take = (cast(i32, c) == x);
                            } else {
                                if (op == 2) {
                                    take = (c != cast(u8, 10));
                                } else {
                                    let bits: u8 = at(vm.cls, ((cast(usize, x) * cast(usize, 32)) + cast(usize, (c / cast(u8, 8)))));
                                    take = ((bits & cast(u8, (1 << cast(i32, (c % cast(u8, 8)))))) != cast(u8, 0));
                                }
                            }
                        }
                        if (take) {
                            add_thread(addrm(vm), (pc + cast(usize, 1)), st, (pos + cast(usize, 1)), (pos + cast(usize, 2)));
                        }
                    }
                }
                i = (i + cast(usize, 1));
            }
            if ((pos >= n) || (found && any)) {
                break;
            }
            pos = (pos + cast(usize, 1));
        }
        vec::release(addrm(cur_pc));
        vec::release(addrm(cur_st));
        vec::release(addrm(nxt_pc));
        vec::release(addrm(nxt_st));
        vec::release(addrm(mark));
        vec::release(addrm(exited));
        vec::release(addrm(stack));
        return found;
    }

    /// True if `re` matches anywhere in `text`. O(n * m).
    pub fn is_match(re: ref(Regex), text: ref(Str)) -> bool {
        let m: Match = Match { start: cast(usize, 0), end: cast(usize, 0) };
        return search(re, text, cast(usize, 0), ((deref(text)).data.len + cast(usize, 1)), true, addrm(m));
    }

    /// The leftmost-first match in `text`, or `none`. O(n * m).
    pub fn find(re: ref(Regex), text: ref(Str)) -> opt(Match) {
        return find_at(re, text, cast(usize, 0));
    }

    /// The leftmost-first match starting at byte `start` or later (`^`
    /// still means position 0 of `text`). O((n - start) * m).
    @requires(start <= (deref(text)).data.len)
    pub fn find_at(re: ref(Regex), text: ref(Str), start: usize) -> opt(Match) {
        let m: Match = Match { start: cast(usize, 0), end: cast(usize, 0) };
        if (search(re, text, start, ((deref(text)).data.len + cast(usize, 1)), false, addrm(m))) {
            return some(m);
        }
        return none(Match);
    }

    /// Every non-overlapping match, left to right, as Python's
    /// `re.finditer` reports them: after an empty match the next one
    /// may not be empty at the same position. Each match costs one
    /// search, so the total is O(n * m) per match found; like other
    /// linear-time engines' iterators, the worst case over all matches
    /// is quadratic in n. The caller owns the vector (`vec::release`).
    pub fn find_all(re: ref(Regex), text: ref(Str)) -> Vec[Match] {
        let n: usize = (deref(text)).data.len;
        let out: Vec[Match] = vec::new(Match { start: cast(usize, 0), end: cast(usize, 0) });
        let pos: usize = cast(usize, 0);
        let no_empty_at: usize = (n + cast(usize, 1));
        while (pos <= n) {
            let m: Match = Match { start: cast(usize, 0), end: cast(usize, 0) };
            if (!search(re, text, pos, no_empty_at, false, addrm(m))) {
                break;
            }
            vec::push(addrm(out), m);
            if (m.end == m.start) {
                no_empty_at = m.end;
            } else {
                no_empty_at = (n + cast(usize, 1));
            }
            pos = m.end;
        }
        return out;
    }
}

// --- http: HTTP/1.1 client preview (fastc-core preview) ---
//
// Stage 1.8 launch-set member. v1 covers the smallest meaningful
// HTTP client: `get_status(c, host, port, path) -> i32` opens a TCP
// connection, sends a fixed GET request, reads the first response
// line, and parses the three-digit status code.
//
// Gated on `CapNetConnect`: every call site declares its intent to
// reach the network at the type level. That's the wedge — no
// `mod http` function can be invoked without holding the cap, and
// the cap can only be minted in `main`.
//
// What's out of scope until fastc-core/http graduates to its own
// vendor package: TLS, HTTP/2, chunked transfer encoding, redirect
// following, header introspection, body delivery to caller, request
// methods beyond GET. v1 is enough to verify "the network endpoint
// is up and returning 2xx" — the lowest-rung observability check.

mod http {
    extern "C" {
        // Defined in fastc_runtime.h. Each helper returns a status-
        // style i32: socket fd / bytes-transferred / -1 on error.
        unsafe fn fc_net_connect_tcp(host: raw(u8), port: i32) -> i32;
        unsafe fn fc_net_send(fd: i32, buf: raw(u8), len: i32) -> i32;
        unsafe fn fc_net_recv(fd: i32, buf: rawm(u8), cap: i32) -> i32;
        unsafe fn fc_net_close(fd: i32) -> void;
    }

    /// Open a TCP connection, send `GET <path> HTTP/1.1`, read the
    /// first response line, parse and return the HTTP status code.
    /// Returns -1 on connect / send / recv failure.
    ///
    /// Requires `CapNetConnect`. The cap is borrowed (`ref`) not
    /// consumed — one cap can fuel many requests.
    ///
    /// Builds the request request line by hand (no `Str` builder
    /// dependency) so this helper stays self-contained.
    pub fn get_status(_c: ref(CapNetConnect), host: raw(u8), port: i32, path: raw(u8)) -> i32 {
        mem::check_cstr(host);
        mem::check_cstr(path);
        unsafe {
            let fd: i32 = fc_net_connect_tcp(host, port);
            if (fd < 0) { return -1; }
            // Send the request in pieces — no string builder needed,
            // and the order is deterministic.
            if (send_chunk(fd, cstr("GET ")) < 0)        { fc_net_close(fd); return -1; }
            if (send_cstr(fd, path) < 0)                 { fc_net_close(fd); return -1; }
            if (send_chunk(fd, cstr(" HTTP/1.1\r\n")) < 0) { fc_net_close(fd); return -1; }
            if (send_chunk(fd, cstr("Host: ")) < 0)      { fc_net_close(fd); return -1; }
            if (send_cstr(fd, host) < 0)                 { fc_net_close(fd); return -1; }
            if (send_chunk(fd, cstr("\r\n")) < 0)        { fc_net_close(fd); return -1; }
            if (send_chunk(fd, cstr("Connection: close\r\n\r\n")) < 0) { fc_net_close(fd); return -1; }

            // Read the first 16 bytes — enough to cover "HTTP/1.1 NNN".
            let buf: rawm(u8) = mem::alloc_array(cast(usize, 32), cast(usize, 1));
            let got: i32 = fc_net_recv(fd, buf, 32);
            fc_net_close(fd);
            if (got < 12) {
                mem::release_bytes(buf);
                return -1;
            }
            let status: i32 = parse_status(buf);
            mem::release_bytes(buf);
            return status;
        }
    }

    /// Internal: count cstr length up to `max=8192`, then send.
    fn send_cstr(fd: i32, s: raw(u8)) -> i32 {
        unsafe {
            let len: i32 = cstr_len(s, 8192);
            return fc_net_send(fd, s, len);
        }
    }

    /// Internal: same as send_cstr, just a clearer name at call
    /// sites that are passing literal byte chunks.
    fn send_chunk(fd: i32, s: raw(u8)) -> i32 {
        unsafe {
            return send_cstr(fd, s);
        }
    }

    /// Internal: count bytes up to (but not including) the first null,
    /// capped at `max`. Returns the byte length as i32.
    fn cstr_len(s: raw(u8), max: i32) -> i32 {
        unsafe {
            let i: i32 = 0;
            while (i < max) {
                if (at(s, cast(usize, i)) == cast(u8, 0)) {
                    return i;
                }
                i = (i + 1);
            }
            return max;
        }
    }

    /// Internal: parse the HTTP status code from the first response
    /// line. Expects `HTTP/1.1 NNN ...` and reads three digits
    /// starting at byte 9. Returns -1 if the format doesn't match.
    fn parse_status(buf: rawm(u8)) -> i32 {
        unsafe {
            let h: u8 = at(buf, cast(usize, 0));
            if (h != cast(u8, 72)) { return -1; }
            let d0: u8 = at(buf, cast(usize, 9));
            let d1: u8 = at(buf, cast(usize, 10));
            let d2: u8 = at(buf, cast(usize, 11));
            if (d0 < cast(u8, 48)) { return -1; }
            if (d0 > cast(u8, 57)) { return -1; }
            if (d1 < cast(u8, 48)) { return -1; }
            if (d1 > cast(u8, 57)) { return -1; }
            if (d2 < cast(u8, 48)) { return -1; }
            if (d2 > cast(u8, 57)) { return -1; }
            let n: i32 = ((cast(i32, (d0 - cast(u8, 48))) * 100)
                + ((cast(i32, (d1 - cast(u8, 48))) * 10)
                + cast(i32, (d2 - cast(u8, 48)))));
            return n;
        }
    }
}

// --- net: TCP server and client sockets (since 1.5, fastC#69) ---
//
// Blocking TCP. `listen_tcp` binds a port and needs `CapNetListen`;
// `connect_tcp` dials out and needs `CapNetConnect`. Both return a
// handle (`TcpListener`, `TcpConn`) that later calls take instead of a
// capability: holding the handle is the permission to use that one
// socket, the way an open file would be. The handles can only be
// created inside `mod net` (the capability lint rejects a
// `TcpConn { ... }` literal anywhere else). Errors are `res(T,
// NetError)`. Async I/O, timeouts, UDP and TLS are out of scope (roadmap
// stage 2.3). wasm32-wasi has no sockets: every call fails with
// `NetError_Unsupported`.

/// Why a net call failed. The order matches the FC_NET_* codes in
/// fastc_runtime.h.
enum NetError {
    Ok,
    AddrInUse,
    AddrNotAvailable,
    PermissionDenied,
    InvalidAddress,
    ConnectionRefused,
    ConnectionReset,
    TimedOut,
    InvalidHandle,
    Unsupported,
    Other,
}

/// A listening TCP socket from `net::listen_tcp`. Close it with
/// `net::close_listener`. `handle` is -1 once closed.
struct TcpListener {
    handle: i64,
}

/// A connected TCP socket from `net::accept` or `net::connect_tcp`. Close
/// it with `net::close`. `handle` is -1 once closed.
struct TcpConn {
    handle: i64,
}

mod net {
    extern "C" {
        unsafe fn fc_net_listen(host: rawm(u8), host_len: usize, port: i32, out: mref(i64)) -> i32;
        unsafe fn fc_net_dial(host: rawm(u8), host_len: usize, port: i32, out: mref(i64)) -> i32;
        unsafe fn fc_net_local_port(h: i64, port: mref(i32)) -> i32;
        unsafe fn fc_net_accept(h: i64, out: mref(i64)) -> i32;
        unsafe fn fc_net_send_all(h: i64, buf: rawm(u8), len: usize, sent: mref(usize)) -> i32;
        unsafe fn fc_net_recv_some(h: i64, max: usize, out: mref(rawm(u8)), out_len: mref(usize)) -> i32;
        unsafe fn fc_net_close_socket(h: i64) -> void;
    }

    /// Largest `max` `recv` accepts: 16 MiB (16777216 bytes).
    @ensures(result == cast(usize, 16777216))
    pub fn recv_limit() -> usize {
        return cast(usize, 16777216);
    }

    /// Bind `host:port` and listen for TCP connections. Requires
    /// `CapNetListen`. `host` is an address or name: `127.0.0.1` or
    /// `::1` for this machine only, `0.0.0.0` for every IPv4 interface,
    /// `::` for every interface (IPv6, and IPv4 too: the socket is
    /// dual-stack on every platform). Port 0 picks a free port; read it
    /// back with `local_port`. SO_REUSEADDR is set (SO_EXCLUSIVEADDRUSE
    /// on Windows, where SO_REUSEADDR would let another process take
    /// the port over). Errors: `AddrInUse`, `PermissionDenied` (a
    /// privileged port), `InvalidAddress` (unresolvable host, empty or
    /// containing a NUL byte), `AddrNotAvailable`.
    pub fn listen_tcp(_c: ref(CapNetListen), host: ref(Str), port: u16) -> res(TcpListener, NetError) {
        let h: i64 = cast(i64, -1);
        let code: i32 = 0;
        unsafe {
            code = fc_net_listen((deref(host)).data.data, (deref(host)).data.len, cast(i32, port), addrm(h));
        }
        if (code != 0) {
            return err(error_of(code));
        }
        return ok(TcpListener { handle: h });
    }

    /// Open a TCP connection to `host:port`. Requires `CapNetConnect`.
    /// Every address `host` resolves to is tried in turn. Errors:
    /// `InvalidAddress`, `ConnectionRefused`, `TimedOut`, ...
    pub fn connect_tcp(_c: ref(CapNetConnect), host: ref(Str), port: u16) -> res(TcpConn, NetError) {
        let h: i64 = cast(i64, -1);
        let code: i32 = 0;
        unsafe {
            code = fc_net_dial((deref(host)).data.data, (deref(host)).data.len, cast(i32, port), addrm(h));
        }
        if (code != 0) {
            return err(error_of(code));
        }
        return ok(TcpConn { handle: h });
    }

    /// The port `l` is bound to: the one passed to `listen_tcp`, or the
    /// one the system chose for port 0.
    pub fn local_port(l: ref(TcpListener)) -> res(u16, NetError) {
        let p: i32 = 0;
        let code: i32 = 0;
        unsafe {
            code = fc_net_local_port((deref(l)).handle, addrm(p));
        }
        if (code != 0) {
            return err(error_of(code));
        }
        if ((p < 0) || (p > 65535)) {
            return err(NetError_Other);
        }
        return ok(cast(u16, p));
    }

    /// Wait for the next client and return its connection.
    pub fn accept(l: ref(TcpListener)) -> res(TcpConn, NetError) {
        let h: i64 = cast(i64, -1);
        let code: i32 = 0;
        unsafe {
            code = fc_net_accept((deref(l)).handle, addrm(h));
        }
        if (code != 0) {
            return err(error_of(code));
        }
        return ok(TcpConn { handle: h });
    }

    /// Send every byte of `data`, blocking until all are written.
    /// `ok(n)` has `n == data.len`. A peer that has gone away is
    /// `ConnectionReset` (never SIGPIPE).
    pub fn send(c: ref(TcpConn), data: ref(Str)) -> res(usize, NetError) {
        let sent: usize = cast(usize, 0);
        let code: i32 = 0;
        unsafe {
            code = fc_net_send_all((deref(c)).handle, (deref(data)).data.data, (deref(data)).data.len, addrm(sent));
        }
        if (code != 0) {
            return err(error_of(code));
        }
        return ok(sent);
    }

    /// Wait for data and return what arrived, at most `max` bytes (one
    /// read: a message may arrive in pieces). An empty `Str` means the
    /// peer closed the connection. The caller owns the result
    /// (`str::dispose`).
    @requires(((max > cast(usize, 0)) && (max <= cast(usize, 16777216))))
    pub fn recv(c: ref(TcpConn), max: usize) -> res(Str, NetError) {
        let buf: rawm(u8) = null(rawm(u8));
        let n: usize = cast(usize, 0);
        let code: i32 = 0;
        unsafe {
            code = fc_net_recv_some((deref(c)).handle, max, addrm(buf), addrm(n));
        }
        if (code != 0) {
            return err(error_of(code));
        }
        return ok(Str { data: Vec { data: buf, len: n, cap: n } });
    }

    /// `recv`, typed as what it is: bytes a peer sent, `untrusted(Str)`
    /// (since 1.6, RFC 0025). Only a `@validator` can read them; see
    /// `peer::str_len` and `peer::release_str`.
    @requires(((max > cast(usize, 0)) && (max <= cast(usize, 16777216))))
    pub fn recv_untrusted(c: ref(TcpConn), max: usize) -> res(untrusted(Str), NetError) {
        return recv(c, max);
    }

    /// Close the connection. Closing twice is harmless.
    @ensures((deref(c)).handle == cast(i64, -1))
    pub fn close(c: mref(TcpConn)) -> void {
        unsafe {
            fc_net_close_socket((deref(c)).handle);
        }
        (deref(c)).handle = cast(i64, -1);
    }

    /// Stop listening and release the port. Closing twice is harmless.
    @ensures((deref(l)).handle == cast(i64, -1))
    pub fn close_listener(l: mref(TcpListener)) -> void {
        unsafe {
            fc_net_close_socket((deref(l)).handle);
        }
        (deref(l)).handle = cast(i64, -1);
    }

    /// A short message for `e`, as a C string.
    pub fn error_message(e: NetError) -> raw(u8) {
        if (e == NetError_Ok) {
            return cstr("Success");
        }
        if (e == NetError_AddrInUse) {
            return cstr("Address already in use");
        }
        if (e == NetError_AddrNotAvailable) {
            return cstr("Cannot assign requested address");
        }
        if (e == NetError_PermissionDenied) {
            return cstr("Permission denied");
        }
        if (e == NetError_InvalidAddress) {
            return cstr("Invalid or unresolvable address");
        }
        if (e == NetError_ConnectionRefused) {
            return cstr("Connection refused");
        }
        if (e == NetError_ConnectionReset) {
            return cstr("Connection reset by peer");
        }
        if (e == NetError_TimedOut) {
            return cstr("Connection timed out");
        }
        if (e == NetError_InvalidHandle) {
            return cstr("Not an open socket");
        }
        if (e == NetError_Unsupported) {
            return cstr("Operation not supported");
        }
        return cstr("Input/output error");
    }

    fn error_of(code: i32) -> NetError {
        if (code == 1) {
            return NetError_AddrInUse;
        }
        if (code == 2) {
            return NetError_AddrNotAvailable;
        }
        if (code == 3) {
            return NetError_PermissionDenied;
        }
        if (code == 4) {
            return NetError_InvalidAddress;
        }
        if (code == 5) {
            return NetError_ConnectionRefused;
        }
        if (code == 6) {
            return NetError_ConnectionReset;
        }
        if (code == 7) {
            return NetError_TimedOut;
        }
        if (code == 8) {
            return NetError_InvalidHandle;
        }
        if (code == 9) {
            return NetError_Unsupported;
        }
        return NetError_Other;
    }
}

// --- csv: RFC 4180 reader and writer (since 1.5, fastC#74) ---
//
// Pure: no capability, no FFI. Fields are byte strings (`Str`); no
// character set is assumed. A record ends at LF or CRLF outside quotes.
// A quoted field may hold the delimiter, CR, LF and doubled quotes
// (`""` is one `"`). A quote inside an unquoted field is kept as data
// (`a"b` is the field `a"b`), like Python's `csv`. Blank lines are
// skipped by the reader. Errors carry the 1-based line and byte column.

/// What went wrong in a CSV record.
enum CsvErrorKind {
    // A quoted field is still open at the end of the input; the
    // position is its opening quote.
    UnterminatedQuote,
    // A byte other than the delimiter or a line end follows a closing
    // quote (`"a"b`); the position is that byte.
    JunkAfterQuote,
    // `csv::parse_line` found a second record after the first.
    TrailingData,
}

/// A CSV error: its kind and position (1-based line, 1-based byte
/// column within that line).
struct CsvError {
    kind: CsvErrorKind,
    line: usize,
    column: usize,
}

/// Reads records one at a time from a copy of the text. Build with
/// `csv::reader`, free with `csv::release_reader`.
struct CsvReader {
    text: Str,
    pos: usize,
    line: usize,
    line_start: usize,
    delim: u8,
    done: bool,
}

mod csv {
    /// Parse one record. A trailing LF or CRLF is allowed; anything after
    /// it is `CsvErrorKind_TrailingData`. An empty `line` is one empty
    /// field. The caller owns the fields (`release_record`).
    @requires(((delim != cast(u8, 34)) && ((delim != cast(u8, 10)) && (delim != cast(u8, 13)))))
    pub fn parse_line(line: ref(Str), delim: u8) -> res(Vec[Str], CsvError) {
        let n: usize = (deref(line)).data.len;
        let buf: rawm(u8) = (deref(line)).data.data;
        let pos: usize = cast(usize, 0);
        let ln: usize = cast(usize, 1);
        let ls: usize = cast(usize, 0);
        let r: res(Vec[Str], CsvError) = parse_record(buf, n, addrm(pos), addrm(ln), addrm(ls), delim);
        if let ok(rec) = r {
            if (pos < n) {
                release_record(addrm(rec));
                return err(CsvError { kind: CsvErrorKind_TrailingData, line: ln, column: ((pos - ls) + cast(usize, 1)) });
            }
            return ok(rec);
        }
        return r;
    }

    /// A reader over a copy of `text` (so `text` may be freed at once).
    /// Release it with `release_reader`.
    @requires(((delim != cast(u8, 34)) && ((delim != cast(u8, 10)) && (delim != cast(u8, 13)))))
    pub fn reader(text: ref(Str), delim: u8) -> CsvReader {
        return CsvReader {
            text: str::clone_str(text),
            pos: cast(usize, 0),
            line: cast(usize, 1),
            line_start: cast(usize, 0),
            delim: delim,
            done: false,
        };
    }

    /// The next record: `some(ok(fields))`, `some(err(e))` on malformed
    /// input (the reader then stops), or `none` at the end. Blank lines
    /// are skipped. The caller owns the fields (`release_record`).
    pub fn next_record(r: mref(CsvReader)) -> opt(res(Vec[Str], CsvError)) {
        if ((deref(r)).done) {
            return none(res(Vec[Str], CsvError));
        }
        let n: usize = (deref(r)).text.data.len;
        let buf: rawm(u8) = (deref(r)).text.data.data;
        // Skip blank lines (LF or CRLF with nothing before them).
        let skipping: bool = true;
        while (skipping) {
            let p: usize = (deref(r)).pos;
            if (p >= n) {
                (deref(r)).done = true;
                return none(res(Vec[Str], CsvError));
            }
            let b: u8 = cast(u8, 0);
            let b2: u8 = cast(u8, 0);
            unsafe {
                b = at(buf, p);
                if ((p + cast(usize, 1)) < n) {
                    b2 = at(buf, (p + cast(usize, 1)));
                }
            }
            if (b == cast(u8, 10)) {
                (deref(r)).pos = (p + cast(usize, 1));
                (deref(r)).line = ((deref(r)).line + cast(usize, 1));
                (deref(r)).line_start = (deref(r)).pos;
            } else if ((b == cast(u8, 13)) && (b2 == cast(u8, 10))) {
                (deref(r)).pos = (p + cast(usize, 2));
                (deref(r)).line = ((deref(r)).line + cast(usize, 1));
                (deref(r)).line_start = (deref(r)).pos;
            } else {
                skipping = false;
            }
        }
        let res_rec: res(Vec[Str], CsvError) = parse_record(buf, n, addrm((deref(r)).pos), addrm((deref(r)).line), addrm((deref(r)).line_start), (deref(r)).delim);
        if (is_err(res_rec)) {
            (deref(r)).done = true;
        }
        return some(res_rec);
    }

    /// Append one record to `out`, followed by CRLF (RFC 4180). A field
    /// is quoted only when it must be: it holds the delimiter, `"`, CR
    /// or LF, or it is the only field and empty (so the line is not
    /// blank). Inside quotes `"` is doubled. Reading the output back
    /// gives the same fields.
    @requires(((delim != cast(u8, 34)) && ((delim != cast(u8, 10)) && (delim != cast(u8, 13)))))
    @requires((deref(fields)).len > cast(usize, 0))
    pub fn write_record(out: mref(Str), fields: ref(Vec[Str]), delim: u8) -> void {
        let nf: usize = (deref(fields)).len;
        let i: usize = cast(usize, 0);
        while (i < nf) {
            if (i > cast(usize, 0)) {
                str::push_byte(out, delim);
            }
            // Borrow the field in place: a `Str` can't be copied out of
            // the vec (two owners of one buffer, #217).
            let fl: usize = cast(usize, 0);
            let fb: rawm(u8) = null(rawm(u8));
            unsafe {
                let f: ref(Str) = addr(at((deref(fields)).data, i));
                fl = f.data.len;
                fb = f.data.data;
            }
            let quote: bool = ((nf == cast(usize, 1)) && (fl == cast(usize, 0)));
            let j: usize = cast(usize, 0);
            while (j < fl) {
                let b: u8 = cast(u8, 0);
                unsafe {
                    b = at(fb, j);
                }
                if ((b == delim) || ((b == cast(u8, 34)) || ((b == cast(u8, 10)) || (b == cast(u8, 13))))) {
                    quote = true;
                }
                j = (j + cast(usize, 1));
            }
            if (quote) {
                str::push_byte(out, cast(u8, 34));
            }
            let k: usize = cast(usize, 0);
            while (k < fl) {
                let c: u8 = cast(u8, 0);
                unsafe {
                    c = at(fb, k);
                }
                if (c == cast(u8, 34)) {
                    str::push_byte(out, cast(u8, 34));
                }
                str::push_byte(out, c);
                k = (k + cast(usize, 1));
            }
            if (quote) {
                str::push_byte(out, cast(u8, 34));
            }
            i = (i + cast(usize, 1));
        }
        str::push_byte(out, cast(u8, 13));
        str::push_byte(out, cast(u8, 10));
    }

    /// Free a record: every field, then the `Vec`.
    pub fn release_record(rec: mref(Vec[Str])) -> void {
        vec::release_with(rec, str::dispose);
    }

    /// Free the reader's copy of the text.
    pub fn release_reader(r: mref(CsvReader)) -> void {
        str::dispose(addrm((deref(r)).text));
    }

    /// A short message for `k`, as a C string.
    pub fn error_message(k: CsvErrorKind) -> raw(u8) {
        if (k == CsvErrorKind_UnterminatedQuote) {
            return cstr("unterminated quoted field");
        }
        if (k == CsvErrorKind_JunkAfterQuote) {
            return cstr("unexpected byte after closing quote");
        }
        return cstr("more than one record");
    }

    // Parse the record starting at `deref(pos)`, which is below `n`
    // or equal to it (then: one empty field). Advances `pos` past the
    // record's line end, keeping `line` / `line_start` up to date.
    fn parse_record(buf: rawm(u8), n: usize, pos: mref(usize), line: mref(usize), line_start: mref(usize), delim: u8) -> res(Vec[Str], CsvError) {
        // The seed only fixes `T`; an empty `Str` allocates nothing (#269).
        let rec: Vec[Str] = vec::new(str::make());
        let more: bool = true;
        while (more) {
            let field: Str = str::make();
            let p: usize = deref(pos);
            let b: u8 = cast(u8, 0);
            if (p < n) {
                unsafe {
                    b = at(buf, p);
                }
            }
            if ((p < n) && (b == cast(u8, 34))) {
                // Quoted field.
                let open_line: usize = deref(line);
                let open_col: usize = ((p - deref(line_start)) + cast(usize, 1));
                p = (p + cast(usize, 1));
                let inside: bool = true;
                while (inside) {
                    if (p >= n) {
                        str::dispose(addrm(field));
                        release_record(addrm(rec));
                        return err(CsvError { kind: CsvErrorKind_UnterminatedQuote, line: open_line, column: open_col });
                    }
                    let c: u8 = cast(u8, 0);
                    let c2: u8 = cast(u8, 0);
                    unsafe {
                        c = at(buf, p);
                        if ((p + cast(usize, 1)) < n) {
                            c2 = at(buf, (p + cast(usize, 1)));
                        }
                    }
                    if (c == cast(u8, 34)) {
                        if (((p + cast(usize, 1)) < n) && (c2 == cast(u8, 34))) {
                            str::push_byte(addrm(field), c);
                            p = (p + cast(usize, 2));
                        } else {
                            p = (p + cast(usize, 1));
                            inside = false;
                        }
                    } else {
                        if (c == cast(u8, 10)) {
                            deref(line) = (deref(line) + cast(usize, 1));
                            deref(line_start) = (p + cast(usize, 1));
                        }
                        str::push_byte(addrm(field), c);
                        p = (p + cast(usize, 1));
                    }
                }
                vec::push(addrm(rec), field);
                // After the closing quote: delimiter, line end or end.
                if (p >= n) {
                    more = false;
                } else {
                    let d: u8 = cast(u8, 0);
                    let d2: u8 = cast(u8, 0);
                    unsafe {
                        d = at(buf, p);
                        if ((p + cast(usize, 1)) < n) {
                            d2 = at(buf, (p + cast(usize, 1)));
                        }
                    }
                    if (d == delim) {
                        p = (p + cast(usize, 1));
                    } else if (d == cast(u8, 10)) {
                        p = (p + cast(usize, 1));
                        more = false;
                    } else if ((d == cast(u8, 13)) && (((p + cast(usize, 1)) < n) && (d2 == cast(u8, 10)))) {
                        p = (p + cast(usize, 2));
                        more = false;
                    } else {
                        let col: usize = ((p - deref(line_start)) + cast(usize, 1));
                        let ln: usize = deref(line);
                        release_record(addrm(rec));
                        return err(CsvError { kind: CsvErrorKind_JunkAfterQuote, line: ln, column: col });
                    }
                    if (!more) {
                        deref(line) = (deref(line) + cast(usize, 1));
                        deref(line_start) = p;
                    }
                }
            } else {
                // Unquoted field: up to the delimiter, LF, CRLF or end.
                let scanning: bool = true;
                while (scanning) {
                    if (p >= n) {
                        scanning = false;
                        more = false;
                    } else {
                        let c: u8 = cast(u8, 0);
                        let c2: u8 = cast(u8, 0);
                        unsafe {
                            c = at(buf, p);
                            if ((p + cast(usize, 1)) < n) {
                                c2 = at(buf, (p + cast(usize, 1)));
                            }
                        }
                        if (c == delim) {
                            p = (p + cast(usize, 1));
                            scanning = false;
                        } else if (c == cast(u8, 10)) {
                            p = (p + cast(usize, 1));
                            scanning = false;
                            more = false;
                        } else if ((c == cast(u8, 13)) && (((p + cast(usize, 1)) < n) && (c2 == cast(u8, 10)))) {
                            p = (p + cast(usize, 2));
                            scanning = false;
                            more = false;
                        } else {
                            str::push_byte(addrm(field), c);
                            p = (p + cast(usize, 1));
                        }
                    }
                }
                vec::push(addrm(rec), field);
                if ((!more) && (p <= n)) {
                    if ((p > cast(usize, 0)) && (p <= n)) {
                        let last: u8 = cast(u8, 0);
                        unsafe {
                            last = at(buf, (p - cast(usize, 1)));
                        }
                        if (last == cast(u8, 10)) {
                            deref(line) = (deref(line) + cast(usize, 1));
                            deref(line_start) = p;
                        }
                    }
                }
            }
            deref(pos) = p;
        }
        return ok(rec);
    }
}

// --- toml: read-only flat-table parser (fastc-core preview) ---
//
// Stage 1.8 launch-set member. v1 covers what 80% of real-world
// configs need: `find_int(text, key, fallback)` and `find_bool(text,
// key, fallback)` over top-level `key = value` entries.
//
// Out of scope until fastc-core/toml graduates to its own vendor
// package: arrays of tables, inline tables, dotted-key paths, date /
// time values, multi-line strings, full RFC-compliant unicode escape
// handling. The discipline is the same as `json::find_int` — ship the
// common case; defer the rich AST to the vendor package.
//
// Section headers (`[package]`, `[dependencies]`) are tracked as a
// "current section" string and findings are scoped to either a named
// section (`find_int_in(text, "package", "version", -1)`) or the root
// table (`find_int(text, "n_workers", 4)`). v1 doesn't expose the
// `find_int_in` variant yet — it's a follow-up — but the parser walks
// section headers correctly so the root-only variant works on configs
// that have sections.

mod toml {
    extern "C" {
        unsafe fn fc_raw_null() -> raw(u8);
        unsafe fn fc_raw_is_null(p: raw(u8)) -> bool;
    }

    /// Scan a TOML document for a top-level `key = <integer>` and
    /// return the parsed value. Returns `fallback` if the key isn't
    /// at the top level (i.e. above any `[section]` header) or its
    /// value isn't a base-10 integer.
    ///
    /// Top-level = the bytes between the start of the document and
    /// the first `[section]` header (if any). Section-scoped lookups
    /// are a v1.1 follow-up.
    pub fn find_int(text: raw(u8), key: raw(u8), fallback: i64) -> i64 {
        mem::check_cstr(text);
        mem::check_cstr(key);
        unsafe {
            let i: usize = cast(usize, 0);
            let max: usize = cast(usize, 65536);
            let in_root: bool = true;
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 0)) { return fallback; }
                // Skip whitespace at line start (already handled by
                // the per-byte step; this is for clarity).
                if (b == cast(u8, 32)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 9))  { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 10)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 13)) { i = (i + cast(usize, 1)); continue; }
                // Comments — skip to end of line.
                if (b == cast(u8, 35)) {
                    i = skip_to_eol(text, i, max);
                    continue;
                }
                // Section header — flip out of root scope.
                if (b == cast(u8, 91)) {
                    in_root = false;
                    i = skip_to_eol(text, i, max);
                    continue;
                }
                // Try to match the key at byte i.
                if (in_root) {
                    let after_key: usize = match_bare_key(text, i, key, max);
                    if (after_key != cast(usize, 0)) {
                        let v_start: usize = skip_ws_eq_ws(text, after_key, max);
                        if (v_start < max) {
                            return parse_int_at(text, v_start, fallback);
                        }
                    }
                }
                i = skip_to_eol(text, i, max);
            }
            return fallback;
        }
    }

    /// Like `find_int` but for `key = true` / `key = false`.
    /// Returns `fallback` for absent / malformed / non-bool values.
    pub fn find_bool(text: raw(u8), key: raw(u8), fallback: bool) -> bool {
        mem::check_cstr(text);
        mem::check_cstr(key);
        unsafe {
            let i: usize = cast(usize, 0);
            let max: usize = cast(usize, 65536);
            let in_root: bool = true;
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 0)) { return fallback; }
                if (b == cast(u8, 32)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 9))  { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 10)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 13)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 35)) {
                    i = skip_to_eol(text, i, max);
                    continue;
                }
                if (b == cast(u8, 91)) {
                    in_root = false;
                    i = skip_to_eol(text, i, max);
                    continue;
                }
                if (in_root) {
                    let after_key: usize = match_bare_key(text, i, key, max);
                    if (after_key != cast(usize, 0)) {
                        let v_start: usize = skip_ws_eq_ws(text, after_key, max);
                        if (v_start < max) {
                            return parse_bool_at(text, v_start, fallback);
                        }
                    }
                }
                i = skip_to_eol(text, i, max);
            }
            return fallback;
        }
    }

    /// Internal: skip from `i` to the byte after the next newline (or
    /// to `max` if EOL never arrives). Used for comments, section
    /// headers, and mismatched key lines.
    fn skip_to_eol(text: raw(u8), start: usize, max: usize) -> usize {
        unsafe {
            let i: usize = start;
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 0)) { return i; }
                if (b == cast(u8, 10)) {
                    return (i + cast(usize, 1));
                }
                i = (i + cast(usize, 1));
            }
            return i;
        }
    }

    /// Internal: from `start`, attempt to match the bare key
    /// `key` followed by `=` or whitespace. Returns the index of
    /// the first byte AFTER `key` on a match, or 0 to signal no
    /// match. 0 is a safe sentinel because match_bare_key is
    /// only called from position >= 0 and the prefix check
    /// guarantees we advance at least one byte before returning
    /// success.
    fn match_bare_key(text: raw(u8), start: usize, key: raw(u8), max: usize) -> usize {
        unsafe {
            let i: usize = start;
            let j: usize = cast(usize, 0);
            while (i < max) {
                let k: u8 = at(key, j);
                if (k == cast(u8, 0)) {
                    let nb: u8 = at(text, i);
                    if (nb == cast(u8, 32)) { return i; }
                    if (nb == cast(u8, 9))  { return i; }
                    if (nb == cast(u8, 61)) { return i; }
                    return cast(usize, 0);
                }
                if (at(text, i) != k) {
                    return cast(usize, 0);
                }
                i = (i + cast(usize, 1));
                j = (j + cast(usize, 1));
            }
            return cast(usize, 0);
        }
    }

    /// Internal: walk past whitespace, require `=`, walk past more
    /// whitespace. Returns the index of the value start, or `max`
    /// to signal "malformed".
    fn skip_ws_eq_ws(text: raw(u8), start: usize, max: usize) -> usize {
        unsafe {
            let i: usize = start;
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 32)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 9))  { i = (i + cast(usize, 1)); continue; }
                break;
            }
            if (i >= max) { return max; }
            if (at(text, i) != cast(u8, 61)) { return max; }
            i = (i + cast(usize, 1));
            while (i < max) {
                let b: u8 = at(text, i);
                if (b == cast(u8, 32)) { i = (i + cast(usize, 1)); continue; }
                if (b == cast(u8, 9))  { i = (i + cast(usize, 1)); continue; }
                break;
            }
            return i;
        }
    }

    /// Internal: parse base-10 i64 at `text[start]`. Handles
    /// leading `-`. Stops at the first non-digit. Returns
    /// `fallback` when no digits are seen.
    fn parse_int_at(text: raw(u8), start: usize, fallback: i64) -> i64 {
        // Copy the optional `-` and the digit run that follows into a
        // `Str`, then let `str::parse_i64` do the arithmetic (one
        // implementation, MIN/MAX-exact). More than 20 digits (leading
        // zeros included) is treated as malformed.
        let num: Str = str::with_cap(cast(usize, 22));
        let i: usize = start;
        let digits: usize = cast(usize, 0);
        unsafe {
            if (at(text, i) == cast(u8, 45)) {
                str::push_byte(addrm(num), cast(u8, 45));
                i = (i + cast(usize, 1));
            }
            while (digits <= cast(usize, 20)) {
                let b: u8 = at(text, i);
                if ((b < cast(u8, 48)) || (b > cast(u8, 57))) {
                    break;
                }
                str::push_byte(addrm(num), b);
                digits = (digits + cast(usize, 1));
                i = (i + cast(usize, 1));
            }
        }
        let out: i64 = fallback;
        if (digits <= cast(usize, 20)) {
            if let ok(v) = str::parse_i64(addr(num)) {
                out = v;
            }
        }
        str::dispose(addrm(num));
        return out;
    }

    /// Internal: parse `true` / `false` at `text[start]`. Returns
    /// `fallback` for any other byte sequence.
    fn parse_bool_at(text: raw(u8), start: usize, fallback: bool) -> bool {
        unsafe {
            let i: usize = start;
            if (at(text, i) == cast(u8, 116)) {
                if (at(text, (i + cast(usize, 1))) == cast(u8, 114)) {
                    if (at(text, (i + cast(usize, 2))) == cast(u8, 117)) {
                        if (at(text, (i + cast(usize, 3))) == cast(u8, 101)) {
                            return true;
                        }
                    }
                }
            }
            if (at(text, i) == cast(u8, 102)) {
                if (at(text, (i + cast(usize, 1))) == cast(u8, 97)) {
                    if (at(text, (i + cast(usize, 2))) == cast(u8, 108)) {
                        if (at(text, (i + cast(usize, 3))) == cast(u8, 115)) {
                            if (at(text, (i + cast(usize, 4))) == cast(u8, 101)) {
                                return false;
                            }
                        }
                    }
                }
            }
            return fallback;
        }
    }
}

// --- cli: command-line argument parsing (fastc-core preview) ---
//
// Wraps the argv array the runtime stashes via `fc_args_init` (the
// emit pass inserts the call at the start of every binary's `main`
// wrapper). v1 covers argv access plus three high-level helpers:
// `has_flag(name)`, `flag_value(name)`, and `flag_int(name, default)`.
//
// Cap policy: argv is read-only process state that's already been
// dropped on you by the OS — there's nothing to mediate. We treat
// it as ambient like stdin and don't require a capability token. A
// future `CapEnvRead` extension may revisit this if the threat model
// for argv-injection tightens (e.g. a parent process passing flags
// the child trusts).
//
// `flag_value` and `flag_int` accept both `--name=value` and `--name
// value` shapes — common across coreutils, cargo, fastc itself, and
// most other CLI tools. The first matching occurrence wins; later
// duplicates are ignored. A future v1.1 will return a richer
// `opt(raw(u8))` to distinguish "absent" from "empty" once Option
// has nicer ergonomics across module boundaries.

mod cli {
    extern "C" {
        // Defined in fastc_runtime.h. `fc_args_init(argc, argv)` is
        // called by the auto-generated `int main(int argc, char**
        // argv)` wrapper the emit pass inserts; user code only sees
        // the read-side helpers below.
        unsafe fn fc_args_count() -> i32;
        unsafe fn fc_args_at(i: i32) -> raw(u8);
        // Null-pointer plumbing. fastC has no `cast(raw(u8), 0)`
        // syntax — see fastc_runtime.h for the rationale.
        unsafe fn fc_raw_null() -> raw(u8);
        unsafe fn fc_raw_is_null(p: raw(u8)) -> bool;
    }

    /// Return a NULL raw(u8) pointer. Use this as the "argument
    /// absent" sentinel for `flag_value`. Exposed so callers can
    /// pattern-match without dropping into unsafe / extern blocks.
    pub fn null_arg() -> raw(u8) {
        unsafe {
            return fc_raw_null();
        }
    }

    /// True when `p` is the NULL pointer. Pair with `flag_value`
    /// to test for "flag was absent" cleanly.
    pub fn is_null(p: raw(u8)) -> bool {
        unsafe {
            return fc_raw_is_null(p);
        }
    }

    /// Number of command-line arguments, including argv[0] (the
    /// program path). Always >= 1 for a normal invocation.
    // Trusted: `argc`, never negative (C11 5.1.2.2.1); 0 before `main`
    // records it.
    @ensures(result >= 0)
    pub fn count() -> i32 {
        unsafe {
            return fc_args_count();
        }
    }

    /// Argument at index `i` as a null-terminated cstr. Returns a
    /// NULL pointer if `i` is out of range. Check the result with
    /// `cli::is_null` before dereferencing. argv[0] is
    /// the program path. Named `arg_at` rather than `at` because
    /// `at` is a reserved keyword (raw-pointer indexing).
    pub fn arg_at(i: i32) -> raw(u8) {
        unsafe {
            return fc_args_at(i);
        }
    }

    /// Program name (argv[0]). The OS chooses the form — relative
    /// path, absolute path, or basename depending on how the binary
    /// was invoked. Useful for usage messages.
    pub fn program_name() -> raw(u8) {
        unsafe {
            return fc_args_at(0);
        }
    }

    /// True if `--name` appears anywhere in argv (anywhere after
    /// argv[0]). The `--name=value` form also matches — the flag
    /// is present, the value is discarded by this helper. Use
    /// `flag_value` to get the value back.
    ///
    /// Strict prefix match: `name` must be a complete word. `-n` is
    /// not implemented in v1 (single-dash short flags are deferred
    /// until a real user asks).
    pub fn has_flag(name: raw(u8)) -> bool {
        mem::check_cstr(name);
        let n: i32 = count();
        let i: i32 = 1;
        while (i < n) {
            let arg: raw(u8) = arg_at(i);
            if (arg_matches(arg, name)) {
                return true;
            }
            i = (i + 1);
        }
        return false;
    }

    /// Look up `--name=value` (one-token form) or `--name value`
    /// (two-token form). Returns the value as a cstr, or a NULL
    /// pointer if the flag isn't present.
    ///
    /// The two-token form consumes the next argv slot, so callers
    /// can't use the same arg for both a flag and a positional
    /// value. That's standard for argv parsers and matches how
    /// fastc / cargo / coreutils behave.
    pub fn flag_value(name: raw(u8)) -> raw(u8) {
        mem::check_cstr(name);
        let n: i32 = count();
        let i: i32 = 1;
        while (i < n) {
            let arg: raw(u8) = arg_at(i);
            // One-token form: --name=value
            let eq_idx: i32 = find_eq_after_match(arg, name);
            if (eq_idx >= 0) {
                unsafe {
                    return raw_offset(arg, cast(usize, (eq_idx + 1)));
                }
            }
            // Two-token form: --name (consume next arg)
            if (arg_matches(arg, name)) {
                if ((i + 1) < n) {
                    return arg_at((i + 1));
                }
                return null_arg();
            }
            i = (i + 1);
        }
        return null_arg();
    }

    /// Convenience: parse `--name=N` or `--name N` as a base-10
    /// integer. Returns `fallback` if the flag is absent or its
    /// value doesn't parse cleanly (leading minus is allowed; any
    /// trailing non-digit ends the parse).
    pub fn flag_int(name: raw(u8), fallback: i32) -> i32 {
        let v: raw(u8) = flag_value(name);
        if (is_null(v)) {
            return fallback;
        }
        return parse_i32(v, fallback);
    }

    /// Internal: does the argv element `arg` exactly equal the
    /// double-dashed form of `name`? `name` is passed without the
    /// leading `--` so callers write `has_flag(cstr("verbose"))`
    /// not `has_flag(cstr("--verbose"))`.
    // Trusted @terminates (#294): it reads up to the NUL that ends a C string.
    @terminates
    fn arg_matches(arg: raw(u8), name: raw(u8)) -> bool {
        unsafe {
            if (at(arg, cast(usize, 0)) != cast(u8, 45)) { return false; }
            if (at(arg, cast(usize, 1)) != cast(u8, 45)) { return false; }
            let i: usize = cast(usize, 2);
            let j: usize = cast(usize, 0);
            while (true) {
                let a: u8 = at(arg, i);
                let b: u8 = at(name, j);
                if (b == cast(u8, 0)) {
                    return (a == cast(u8, 0));
                }
                if (a != b) { return false; }
                i = (i + cast(usize, 1));
                j = (j + cast(usize, 1));
            }
            return false;
        }
    }

    /// Internal: if `arg` is `--<name>=<...>`, return the byte
    /// index of the `=`; otherwise return -1.
    // Trusted @terminates (#294): it reads up to the NUL that ends a C string.
    @terminates
    fn find_eq_after_match(arg: raw(u8), name: raw(u8)) -> i32 {
        unsafe {
            if (at(arg, cast(usize, 0)) != cast(u8, 45)) { return -1; }
            if (at(arg, cast(usize, 1)) != cast(u8, 45)) { return -1; }
            let i: usize = cast(usize, 2);
            let j: usize = cast(usize, 0);
            while (true) {
                let a: u8 = at(arg, i);
                let b: u8 = at(name, j);
                if (b == cast(u8, 0)) {
                    if (a == cast(u8, 61)) {
                        return cast(i32, i);
                    }
                    return -1;
                }
                if (a != b) { return -1; }
                i = (i + cast(usize, 1));
                j = (j + cast(usize, 1));
            }
            return -1;
        }
    }

    /// Internal: parse a base-10 i32 from a cstr. Empty / unparseable
    /// input returns `default`. A leading `-` is honored; subsequent
    /// non-digit characters terminate the scan (so `42xyz` parses
    /// as 42, matching how strtol behaves).
    // Trusted @terminates (#294): it reads up to the first non-digit, at the latest the NUL that ends a C string.
    @terminates
    fn parse_i32(s: raw(u8), fallback: i32) -> i32 {
        unsafe {
            let i: usize = cast(usize, 0);
            let negative: bool = false;
            let first: u8 = at(s, i);
            if (first == cast(u8, 0)) { return fallback; }
            if (first == cast(u8, 45)) {
                negative = true;
                i = (i + cast(usize, 1));
            }
            // Accumulate the negated value: the negative range is one
            // wider, so i32::MIN parses, and a value out of range falls
            // back before it overflows (#154).
            let min: i32 = (-2147483647 - 1);
            let acc: i32 = 0;
            let saw_digit: bool = false;
            while (true) {
                let b: u8 = at(s, i);
                if (b < cast(u8, 48)) { break; }
                if (b > cast(u8, 57)) { break; }
                let d: i32 = cast(i32, (b - cast(u8, 48)));
                if (acc < ((min + d) / 10)) { return fallback; }
                acc = ((acc * 10) - d);
                saw_digit = true;
                i = (i + cast(usize, 1));
            }
            if (saw_digit == false) { return fallback; }
            if (negative) { return acc; }
            if (acc == min) { return fallback; }
            return (0 - acc);
        }
    }

    /// Internal: pointer arithmetic on a `raw(u8)`. fastC doesn't
    /// expose pointer-add on raw types directly today; this isolates
    /// the unsafe cast so the call sites above stay readable.
    fn raw_offset(p: raw(u8), n: usize) -> raw(u8) {
        unsafe {
            let i: usize = cast(usize, 0);
            let cur: raw(u8) = p;
            while (i < n) {
                cur = step_one(cur);
                i = (i + cast(usize, 1));
            }
            return cur;
        }
    }

    /// Internal: advance a raw(u8) pointer by exactly one byte.
    /// Implemented as a tiny extern "C" helper so we don't need
    /// pointer-add inside fastC.
    fn step_one(p: raw(u8)) -> raw(u8) {
        unsafe {
            return fc_raw_step(p);
        }
    }

    extern "C" {
        unsafe fn fc_raw_step(p: raw(u8)) -> raw(u8);
    }
}

// --- Vec[T]: the first generic container ---
//
// Heap-backed dynamic array. v1 is fixed-capacity (no automatic growth);
// growth lives in a follow-up slice once `realloc` and capability-aware
// allocators are in. Drop integration is also a follow-up — generic impls
// (`impl Drop for Vec[T]`) need parser/desugar/mono support that we have
// not built yet. Today callers free the buffer manually with `vec::free`.

/// Why a fallible allocation (`vec::try_push`, `str::try_push_byte`,
/// `hashmap::try_insert`, ... since 1.6, #295) failed. Variants are
/// spelled `AllocError_OutOfMemory`, etc.
enum AllocError {
    // The allocator returned no memory.
    OutOfMemory,
    // The size asked for does not fit `usize`.
    CapacityOverflow,
}

struct Vec[T] {
    data: rawm(T),
    len: usize,
    cap: usize,
}

mod vec {

    /// Allocate a vec with the given capacity. `seed` is written into every
    /// slot so the buffer is fully initialized (no UB on later reads); it
    /// also fixes `T` at the call site, which v1 type-arg inference needs
    /// because the bare `cap: usize` argument carries no `T`. Returned vec
    /// has `len = 0`; values become observable only via `vec::push`.
    ///
    /// A capacity of 0 allocates nothing (a null buffer, as after
    /// `release`; the first `push` allocates). So an empty seed such as
    /// `str::make()` or `vec::new(0)` owns no memory, and
    /// `vec::new(str::make())` builds a `Vec[Str]` without leaking (#269).
    /// The seed itself is never stored or released: pass an empty value.
    @ensures(result.len == 0)
    @verify(V3)
    @panics(never)
    pub fn with_capacity[T](seed: T, cap: usize) -> Vec[T] {
        if cap > ((~cast(usize, 0)) / cast(usize, 2)) {
            mem::capacity_overflow();
        }
        if (cap == cast(usize, 0)) {
            return Vec {
                data: cast(rawm(T), null(rawm(u8))),
                len: cast(usize, 0),
                cap: cast(usize, 0),
            };
        }
        let raw_buf: rawm(u8) = mem::alloc_array(cap, sizeof(T));
        let buf: rawm(T) = cast(rawm(T), raw_buf);
        let i: usize = cast(usize, 0);
        while (i < cap) {
            mem::write_at(buf, i, seed);
            i = (i + cast(usize, 1));
        }
        // Explicit cast on `data` so the struct-mono pass can infer T from
        // the field value (approx_field_type only inspects Cast nodes).
        return Vec {
            data: cast(rawm(T), raw_buf),
            len: cast(usize, 0),
            cap: cap,
        };
    }

    /// Build an empty vec. `seed` exists only to fix `T` at the call site;
    /// the vec allocates nothing until the first `push`, so an empty seed
    /// (`str::make()`, `vec::new(0)`) leaks nothing (#269).
    @verify(V3)
    @panics(never)
    pub fn new[T](seed: T) -> Vec[T] {
        return with_capacity(seed, cast(usize, 0));
    }

    /// Append `x` to the vec, growing the backing buffer if `len == cap`.
    /// Growth doubles the capacity (initial 4 if cap was 0), matching
    /// libc's amortized-O(1) idiom and Rust's std `Vec` policy. Reads
    /// after a successful push see `x` at index `old_len`. A vec holds
    /// at most `isize::MAX` elements (Rust's limit too): growing past
    /// that is an allocation failure.
    // Proven when fastC is built (RFC 0033): the length and growth
    // arithmetic can't overflow, whatever the fields hold.
    @verify(V3)
    @panics(never)
    pub fn push[T](v: mref(Vec[T]), x: T) -> void {
        let cur: usize = (deref(v)).len;
        let cap_v: usize = (deref(v)).cap;
        if (cur >= cap_v) {
            if (cur >= ((~cast(usize, 0)) / cast(usize, 2))) {
                mem::capacity_overflow();
                return;
            }
            let new_cap: usize = next_cap(cur);
            let old_raw: rawm(u8) = cast(rawm(u8), (deref(v)).data);
            let new_raw: rawm(u8) = mem::resize_array(old_raw, new_cap, sizeof(T));
            (deref(v)).data = cast(rawm(T), new_raw);
            (deref(v)).cap = new_cap;
        }
        mem::write_at((deref(v)).data, cur, x);
        (deref(v)).len = (cur + cast(usize, 1));
    }

    /// Make room for at least `extra` more elements, so that many pushes
    /// (or `insert_at`s) do not reallocate. Capacity at least doubles
    /// when it grows. The length and contents are unchanged. Since 1.5.
    /// Room for more than `isize::MAX` elements in all is an allocation
    /// failure (since 1.6).
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn reserve[T](v: mref(Vec[T]), extra: usize) -> void {
        let cur: usize = (deref(v)).len;
        let cap_v: usize = (deref(v)).cap;
        if (extra > ((~cast(usize, 0)) - cur)) {
            mem::capacity_overflow();
            return;
        }
        let need: usize = (cur + extra);
        if (need <= cap_v) {
            return;
        }
        if (need > ((~cast(usize, 0)) / cast(usize, 2))) {
            mem::capacity_overflow();
            return;
        }
        let new_cap: usize = need;
        if (((need - cap_v) <= cap_v) && (cap_v <= ((~cast(usize, 0)) / cast(usize, 2)))) {
            new_cap = (cap_v * cast(usize, 2));
        }
        let new_raw: rawm(u8) = mem::resize_array(cast(rawm(u8), (deref(v)).data), new_cap, sizeof(T));
        (deref(v)).data = cast(rawm(T), new_raw);
        (deref(v)).cap = new_cap;
    }

    /// Like `with_capacity`, but `err(AllocError_OutOfMemory)` (or
    /// `CapacityOverflow`) instead of a trap when the buffer can't be
    /// allocated. Since 1.6 (#295).
    @verify(V3)
    @panics(never)
    pub fn try_with_capacity[T](seed: T, cap: usize) -> res(Vec[T], AllocError) {
        // Match reserve's length limit even if the optimizer elides an
        // allocation whose result is used only to check for failure.
        if cap > ((~cast(usize, 0)) / cast(usize, 2)) {
            return err(AllocError_CapacityOverflow);
        }
        let raw_buf: rawm(u8) = mem::try_alloc_array(cap, sizeof(T));
        if (mem::failed(raw_buf)) {
            return err(AllocError_OutOfMemory);
        }
        let buf: rawm(T) = cast(rawm(T), raw_buf);
        let i: usize = cast(usize, 0);
        while (i < cap) {
            mem::write_at(buf, i, seed);
            i = (i + cast(usize, 1));
        }
        return ok(Vec {
            data: cast(rawm(T), raw_buf),
            len: cast(usize, 0),
            cap: cap,
        });
    }

    /// Like `reserve`, but returns `err(..)`, with the vec unchanged, when
    /// the memory can't be had; `ok(capacity)` otherwise. After `ok`, that
    /// many pushes in total never allocate. Since 1.6 (#295). More than
    /// `isize::MAX` elements in all is `err(AllocError_CapacityOverflow)`.
    // Proven when fastC is built (RFC 0033): no trap, only `err`.
    @verify(V3)
    @panics(never)
    pub fn try_reserve[T](v: mref(Vec[T]), extra: usize) -> res(usize, AllocError) {
        let cur: usize = (deref(v)).len;
        let cap_v: usize = (deref(v)).cap;
        let max: usize = (~cast(usize, 0));
        if (extra > (max - cur)) {
            return err(AllocError_CapacityOverflow);
        }
        let need: usize = (cur + extra);
        if (need <= cap_v) {
            return ok(cap_v);
        }
        if (need > (max / cast(usize, 2))) {
            return err(AllocError_CapacityOverflow);
        }
        let new_cap: usize = need;
        if (((need - cap_v) <= cap_v) && (cap_v <= (max / cast(usize, 2)))) {
            new_cap = (cap_v * cast(usize, 2));
        }
        let old_raw: rawm(u8) = cast(rawm(u8), (deref(v)).data);
        let new_raw: rawm(u8) = mem::try_resize_array(old_raw, new_cap, sizeof(T));
        if (mem::failed(new_raw)) {
            return err(AllocError_OutOfMemory);
        }
        (deref(v)).data = cast(rawm(T), new_raw);
        (deref(v)).cap = new_cap;
        return ok(new_cap);
    }

    /// Like `push`, but returns `err(AllocError_OutOfMemory)`, with the vec
    /// unchanged, when growing it fails; `ok(new length)` otherwise. On
    /// `err`, `x` is not stored: for a value that owns memory, call
    /// `try_reserve` first and then `push`. Since 1.6 (#295). Past
    /// `isize::MAX` elements, `err(AllocError_CapacityOverflow)`.
    // Proven when fastC is built (RFC 0033): no trap, only `err`.
    @verify(V3)
    @panics(never)
    pub fn try_push[T](v: mref(Vec[T]), x: T) -> res(usize, AllocError) {
        let cur: usize = (deref(v)).len;
        let cap_v: usize = (deref(v)).cap;
        if (cur >= cap_v) {
            if (cur >= ((~cast(usize, 0)) / cast(usize, 2))) {
                return err(AllocError_CapacityOverflow);
            }
            let new_cap: usize = next_cap(cur);
            let old_raw: rawm(u8) = cast(rawm(u8), (deref(v)).data);
            let new_raw: rawm(u8) = mem::try_resize_array(old_raw, new_cap, sizeof(T));
            if (mem::failed(new_raw)) {
                return err(AllocError_OutOfMemory);
            }
            (deref(v)).data = cast(rawm(T), new_raw);
            (deref(v)).cap = new_cap;
        }
        mem::write_at((deref(v)).data, cur, x);
        (deref(v)).len = (cur + cast(usize, 1));
        return ok((cur + cast(usize, 1)));
    }

    /// Append `x` to a vec that has room for it (`len < cap`, from
    /// `with_capacity` or `reserve`): it never allocates. The precondition
    /// is checked on entry (a trap, never a reallocation) unless every
    /// call proves it. The push `@alloc(bounded)` code uses. Since 1.6.
    @requires((deref(v)).len < (deref(v)).cap)
    @verify(V3)
    @panics(never)
    @alloc(none)
    pub fn push_within[T](v: mref(Vec[T]), x: T) -> void {
        let cur: usize = (deref(v)).len;
        let buf: rawm(T) = (deref(v)).data;
        mem::write_at(buf, cur, x);
        (deref(v)).len = (cur + cast(usize, 1));
    }

    /// Growth policy: start at 4 (so the first push of an empty vec
    /// allocates a useful amount), then double. Kept as a free function so
    /// the policy is testable and overridable without rewriting `push`.
    /// Past `SIZE_MAX / 2` there is no double: `SIZE_MAX`, a size no
    /// allocation provides (`push` stops before it).
    @verify(V3)
    @panics(never)
    fn next_cap(cur: usize) -> usize {
        if (cur == cast(usize, 0)) {
            return cast(usize, 4);
        }
        if (cur > ((~cast(usize, 0)) / cast(usize, 2))) {
            return (~cast(usize, 0));
        }
        return (cur * cast(usize, 2));
    }

    /// Read the element at index `i`, which must be below `vec::len(v)`.
    /// The precondition is proven at the call site or checked at runtime
    /// (an out-of-range index traps, like `at()` on a slice).
    @requires(i < (deref(v)).len)
    @alloc(none)
    @verify(V3)
    @panics(never)
    pub fn get[T](v: ref(Vec[T]), i: usize) -> T {
        return mem::read_at((deref(v)).data, i);
    }

    /// A copy of element `i`, made by its `Clone` impl. `vec::get` copies
    /// an element bit for bit, so it can't read an element that owns heap
    /// memory (a `Str`, a struct holding one); this allocates a copy the
    /// caller owns instead. Since 1.5 (#217).
    @requires(i < (deref(v)).len)
    pub fn get_clone[T: Clone](v: ref(Vec[T]), i: usize) -> T {
        let buf: rawm(T) = (deref(v)).data;
        unsafe {
            let e: ref(T) = addr(at(buf, i));
            return e.clone();
        }
    }

    /// Overwrite the element at index `i`, which must be below
    /// `vec::len(v)`, with `x`. The precondition is proven at the call
    /// site or checked at runtime (an out-of-range index traps). The old
    /// element is overwritten, so for an element type that owns memory
    /// (a `Str`, a `Vec`) `set` is not available: use `vec::replace`,
    /// which hands the old element back to be released. Since 1.6 (#250).
    @requires(i < (deref(v)).len)
    @verify(V3)
    @panics(never)
    pub fn set[T](v: mref(Vec[T]), i: usize, x: T) -> void {
        let buf: rawm(T) = (deref(v)).data;
        // Keep the copy visible to ownership checking: overwriting an
        // owning T would leak its old storage. Use replace for that case.
        let old: T = mem::read_at(buf, i);
        discard(old);
        mem::write_at(buf, i, x);
    }

    /// Put `x` at index `i`, which must be below `vec::len(v)`, and
    /// return the element that was there. `x` is moved in and the old
    /// element moved out, so this works for element types that own memory
    /// too (release what it returns, e.g. with `str::dispose`). Since 1.6
    /// (#250).
    @requires(i < (deref(v)).len)
    @verify(V3)
    @panics(never)
    pub fn replace[T](v: mref(Vec[T]), i: usize, x: T) -> T {
        let buf: rawm(T) = (deref(v)).data;
        let old: T = mem::read_at(buf, i);
        mem::write_at(buf, i, x);
        return old;
    }

    @alloc(none)
    @verify(V3)
    @panics(never)
    pub fn len[T](v: ref(Vec[T])) -> usize {
        return (deref(v)).len;
    }

    /// True when the vec holds zero elements. Cheaper than `len(v) == 0`
    /// at the call site because callers don't have to write the cast.
    @verify(V3)
    @panics(never)
    pub fn is_empty[T](v: ref(Vec[T])) -> bool {
        return ((deref(v)).len == cast(usize, 0));
    }

    /// Drop the last element and return it. Returns `none(T)` when the
    /// vec was empty. The backing buffer is *not* shrunk — keeping the
    /// capacity around makes a subsequent `push` allocation-free.
    @verify(V3)
    @panics(never)
    pub fn pop[T](v: mref(Vec[T])) -> opt(T) {
        let cur: usize = (deref(v)).len;
        if (cur == cast(usize, 0)) {
            return none(T);
        }
        let new_len: usize = (cur - cast(usize, 1));
        let buf: rawm(T) = (deref(v)).data;
        (deref(v)).len = new_len;
        return some(mem::read_at(buf, new_len));
    }

    /// Reset the vec to empty without freeing the buffer. Subsequent
    /// pushes reuse the existing allocation up to `cap`.
    @verify(V3)
    @panics(never)
    pub fn clear[T](v: mref(Vec[T])) -> void {
        (deref(v)).len = cast(usize, 0);
    }

    /// Return the position of the first element equal to `target`
    /// via the `Eq` trait, or `none(usize)` if absent. Sibling of
    /// `contains` that surfaces the location for callers that need
    /// it.
    pub fn find_index[T: Eq](v: ref(Vec[T]), target: ref(T)) -> opt(usize) {
        let i: usize = cast(usize, 0);
        let n: usize = (deref(v)).len;
        let buf: rawm(T) = (deref(v)).data;
        while (i < n) {
            unsafe {
                let cur: T = at(buf, i);
                if (cur.eq(target)) {
                    return some(i);
                }
            }
            i = (i + cast(usize, 1));
        }
        return none(usize);
    }

    /// Linear search: returns true when any element compares equal to
    /// `target` via the `Eq` trait. Bounded on `T: Eq` so the body can
    /// dispatch through `T_eq(&cur, target)` — same machinery that
    /// `math::min[T: Ord]` uses on `Ord`.
    pub fn contains[T: Eq](v: ref(Vec[T]), target: ref(T)) -> bool {
        let i: usize = cast(usize, 0);
        let n: usize = (deref(v)).len;
        let buf: rawm(T) = (deref(v)).data;
        while (i < n) {
            unsafe {
                let cur: T = at(buf, i);
                if (cur.eq(target)) {
                    return true;
                }
            }
            i = (i + cast(usize, 1));
        }
        return false;
    }

    /// Swap two elements by index. Both indices must be below
    /// `vec::len(v)`; the precondition is proven at the call site or
    /// checked at runtime (an out-of-range index traps).
    @requires(i < (deref(v)).len)
    @requires(j < (deref(v)).len)
    @verify(V3)
    @panics(never)
    pub fn swap[T](v: mref(Vec[T]), i: usize, j: usize) -> void {
        let buf: rawm(T) = (deref(v)).data;
        let tmp: T = mem::read_at(buf, i);
        mem::write_at(buf, i, mem::read_at(buf, j));
        mem::write_at(buf, j, tmp);
    }

    /// Insert `x` at index `i`, shifting the elements at `i` and after
    /// one place to the right. `i` may equal `vec::len(v)` (the same as
    /// `push`); a larger index fails the `@requires`. O(len - i).
    /// Since 1.5.
    @requires(i <= (deref(v)).len)
    pub fn insert_at[T](v: mref(Vec[T]), i: usize, x: T) -> void {
        // Grow by one (the pushed value is overwritten below).
        push(v, x);
        let buf: rawm(T) = (deref(v)).data;
        let k: usize = ((deref(v)).len - cast(usize, 1));
        while (k > i) {
            unsafe {
                at(buf, k) = at(buf, (k - cast(usize, 1)));
            }
            k = (k - cast(usize, 1));
        }
        unsafe {
            at(buf, i) = x;
        }
    }

    /// Remove and return the element at index `i`, shifting the elements
    /// after it one place to the left (order is kept). `i` must be below
    /// `vec::len(v)`. O(len - i). Since 1.5.
    @verify(V3)
    @panics(never)
    @requires(i < (deref(v)).len)
    pub fn remove_at[T](v: mref(Vec[T]), i: usize) -> T {
        let buf: rawm(T) = (deref(v)).data;
        let n: usize = (deref(v)).len;
        let out: T = mem::read_at(buf, i);
        // k is the vacant slot. Stop at the last element, where the
        // vacancy becomes the new end of the initialized prefix.
        let k: usize = i;
        while (k < n) {
            let next: usize = k + cast(usize, 1);
            if (next == n) { break; }
            mem::write_at(buf, k, mem::read_at(buf, next));
            k = next;
        }
        (deref(v)).len = k;
        return out;
    }

    /// Shorten the vec to its first `n` elements. Does nothing when it
    /// already has `n` or fewer. The capacity is kept. Since 1.5.
    @verify(V3)
    @panics(never)
    pub fn truncate[T](v: mref(Vec[T]), n: usize) -> void {
        if (n < (deref(v)).len) {
            (deref(v)).len = n;
        }
    }

    /// Search a vec sorted in ascending `Ord` order for `target`.
    /// `ok(i)` when `get(v, i)` equals `target` (any one of several equal
    /// elements); `err(i)` when absent, where `i` is the index at which
    /// `insert_at(v, i, target)` keeps the vec sorted. On an unsorted vec
    /// the result is unspecified (but always an index <= len). O(log n).
    /// Since 1.5.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn binary_search[T: Ord](v: ref(Vec[T]), target: ref(T)) -> res(usize, usize) {
        let lo: usize = cast(usize, 0);
        let hi: usize = (deref(v)).len;
        let buf: rawm(T) = (deref(v)).data;
        @invariant(lo <= hi)
        while (lo < hi) {
            let mid: usize = (lo + ((hi - lo) / cast(usize, 2)));
            let cur: T = mem::read_at(buf, mid);
            let below: bool = cur.less_than(target);
            let above: bool = target.less_than(addr(cur));
            if (below) {
                lo = (mid + cast(usize, 1));
            } else if (above) {
                hi = mid;
            } else {
                return ok(mid);
            }
        }
        return err(lo);
    }

    /// Remove consecutive duplicates (by `Eq`), keeping the first of each
    /// run: `[1, 1, 2, 2, 2, 1]` becomes `[1, 2, 1]`. On a sorted vec
    /// this removes every duplicate. The capacity is kept. Since 1.5.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn dedup[T: Eq](v: mref(Vec[T])) -> void {
        let n: usize = (deref(v)).len;
        if (n < cast(usize, 2)) {
            return;
        }
        let buf: rawm(T) = (deref(v)).data;
        // `kept` elements are final; `buf[kept - 1]` is the last one.
        let kept: usize = cast(usize, 1);
        let i: usize = cast(usize, 1);
        @invariant((kept >= cast(usize, 1)) && (kept <= i))
        while (i < n) {
            let cur: T = mem::read_at(buf, i);
            let last: T = mem::read_at(buf, (kept - cast(usize, 1)));
            if (!cur.eq(addr(last))) {
                mem::write_at(buf, kept, cur);
                kept = (kept + cast(usize, 1));
            }
            i = (i + cast(usize, 1));
        }
        (deref(v)).len = kept;
    }

    /// A new vec holding a copy of elements `start` (inclusive) to `end`
    /// (exclusive), packed (`cap == end - start`). Both bounds must be
    /// in range and in order. The caller owns the result (`vec::release`).
    /// Since 1.5.
    @requires(start <= end)
    @requires(end <= (deref(v)).len)
    @ensures(result.len == (end - start))
    @verify(V3)
    @panics(never)
    pub fn copy_range[T](v: ref(Vec[T]), start: usize, end: usize) -> Vec[T] {
        let n: usize = (end - start);
        if (n == cast(usize, 0)) {
            return Vec { data: cast(rawm(T), null(rawm(u8))), len: cast(usize, 0), cap: cast(usize, 0) };
        }
        let raw_buf: rawm(u8) = mem::alloc_array(n, sizeof(T));
        let dst: rawm(T) = cast(rawm(T), raw_buf);
        let i: usize = cast(usize, 0);
        while (i < n) {
            mem::write_at(dst, i, get(v, start + i));
            i = (i + cast(usize, 1));
        }
        return Vec {
            data: cast(rawm(T), raw_buf),
            len: n,
            cap: n,
        };
    }

    /// Return the smallest element by `Ord`, or `none(T)` on an empty
    /// vec. Linear scan keeping a running best — same shape as the
    /// idiomatic Rust `iter().min()`. Named `min_of` instead of `min`
    /// to avoid colliding with `math::min` in mono's bare-name
    /// generic-fn table; qualified-call resolution would let us drop
    /// the suffix.
    pub fn min_of[T: Ord](v: ref(Vec[T])) -> opt(T) {
        let n: usize = (deref(v)).len;
        if (n == cast(usize, 0)) {
            return none(T);
        }
        let buf: rawm(T) = (deref(v)).data;
        unsafe {
            let best: T = at(buf, cast(usize, 0));
            let i: usize = cast(usize, 1);
            while (i < n) {
                let cur: T = at(buf, i);
                if (cur.less_than(addr(best))) {
                    best = cur;
                }
                i = (i + cast(usize, 1));
            }
            return some(best);
        }
    }

    /// Return the largest element by `Ord`, or `none(T)` on an empty
    /// vec. Suffix matches `min_of` for the same naming-collision
    /// reason.
    pub fn max_of[T: Ord](v: ref(Vec[T])) -> opt(T) {
        let n: usize = (deref(v)).len;
        if (n == cast(usize, 0)) {
            return none(T);
        }
        let buf: rawm(T) = (deref(v)).data;
        unsafe {
            let best: T = at(buf, cast(usize, 0));
            let i: usize = cast(usize, 1);
            while (i < n) {
                let cur: T = at(buf, i);
                if (best.less_than(addr(cur))) {
                    best = cur;
                }
                i = (i + cast(usize, 1));
            }
            return some(best);
        }
    }

    /// Build a fresh vec containing `a`'s elements followed by `b`'s.
    /// Both inputs are read-only; the caller still owns each. The
    /// returned vec is packed (cap = a.len + b.len). Useful for
    /// non-destructive concatenation — `extend(dst, src)` is the
    /// in-place sibling.
    @ensures(result.len == ((deref(a)).len + (deref(b)).len))
    @verify(V3)
    @panics(never)
    pub fn concat[T](a: ref(Vec[T]), b: ref(Vec[T])) -> Vec[T] {
        let na: usize = (deref(a)).len;
        let nb: usize = (deref(b)).len;
        let n: usize = (na + nb);
        if (n == cast(usize, 0)) {
            return Vec { data: cast(rawm(T), null(rawm(u8))), len: cast(usize, 0), cap: cast(usize, 0) };
        }
        if (n > ((~cast(usize, 0)) / cast(usize, 2))) {
            mem::capacity_overflow();
        }
        let raw_buf: rawm(u8) = mem::alloc_array(n, sizeof(T));
        let dst_buf: rawm(T) = cast(rawm(T), raw_buf);
        let i: usize = cast(usize, 0);
        while (i < na) {
            mem::write_at(dst_buf, i, get(a, i));
            i = (i + cast(usize, 1));
        }
        let j: usize = cast(usize, 0);
        while (j < nb) {
            mem::write_at(dst_buf, na + j, get(b, j));
            j = (j + cast(usize, 1));
        }
        return Vec {
            data: cast(rawm(T), raw_buf),
            len: n,
            cap: n,
        };
    }

    /// Allocate a fresh vec with the same contents and length. Capacity
    /// is set to `len` (packed) rather than copied from the source so
    /// the clone doesn't carry over any slack. The clone is fully
    /// independent — `release`ing either does not affect the other.
    @ensures(result.len == (deref(src)).len)
    @verify(V3)
    @panics(never)
    pub fn clone[T](src: ref(Vec[T])) -> Vec[T] {
        let n: usize = (deref(src)).len;
        if (n == cast(usize, 0)) {
            return Vec { data: cast(rawm(T), null(rawm(u8))), len: cast(usize, 0), cap: cast(usize, 0) };
        }
        let raw_buf: rawm(u8) = mem::alloc_array(n, sizeof(T));
        let dst_buf: rawm(T) = cast(rawm(T), raw_buf);
        let i: usize = cast(usize, 0);
        while (i < n) {
            mem::write_at(dst_buf, i, get(src, i));
            i = (i + cast(usize, 1));
        }
        return Vec {
            data: cast(rawm(T), raw_buf),
            len: n,
            cap: n,
        };
    }

    /// Sort the vec in place using the `Ord` trait. Insertion sort —
    /// O(n²), but simple, stable, and adequate for the small-vec
    /// workloads v1 stdlib targets. A quicksort / introsort path will
    /// replace this once generic recursion is well-exercised. Bounded
    /// on `T: Ord` so the body can call `cur.less_than(addr(prev))`
    /// which mono lowers to `T_less_than(&cur, &prev)`.
    pub fn sort[T: Ord](v: mref(Vec[T])) -> void {
        let n: usize = (deref(v)).len;
        if (n < cast(usize, 2)) {
            return;
        }
        let buf: rawm(T) = (deref(v)).data;
        let i: usize = cast(usize, 1);
        while (i < n) {
            let j: usize = i;
            while (j > cast(usize, 0)) {
                let prev_idx: usize = (j - cast(usize, 1));
                let did_swap: bool = false;
                unsafe {
                    let cur: T = at(buf, j);
                    let prev: T = at(buf, prev_idx);
                    if (cur.less_than(addr(prev))) {
                        at(buf, j) = prev;
                        at(buf, prev_idx) = cur;
                        did_swap = true;
                    }
                }
                if (did_swap) {
                    j = prev_idx;
                } else {
                    // Reached the first slot that is <= cur — element is
                    // in position. Exit the inner loop by clamping j to
                    // zero so the `j > 0` guard fails on the next check.
                    j = cast(usize, 0);
                }
            }
            i = (i + cast(usize, 1));
        }
    }

    /// Reverse the vec in place. O(n/2). No allocation; reuses the
    /// existing buffer.
    @alloc(none)
    @verify(V3)
    @panics(never)
    pub fn reverse[T](v: mref(Vec[T])) -> void {
        let n: usize = (deref(v)).len;
        if (n < cast(usize, 2)) {
            return;
        }
        let buf: rawm(T) = (deref(v)).data;
        let i: usize = cast(usize, 0);
        let j: usize = (n - cast(usize, 1));
        @invariant(j < n)
        while (i < j) {
            @assert((i < n) && (j < n));
            let tmp: T = mem::read_at(buf, i);
            mem::write_at(buf, i, mem::read_at(buf, j));
            mem::write_at(buf, j, tmp);
            i = (i + cast(usize, 1));
            j = (j - cast(usize, 1));
        }
    }

    /// True when at least one element matches `pred`. Short-circuits
    /// on the first match — does not touch later elements.
    pub fn any[T](src: ref(Vec[T]), pred: fn(T) -> bool) -> bool {
        let n: usize = (deref(src)).len;
        let buf: rawm(T) = (deref(src)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                if (pred(at(buf, i))) {
                    return true;
                }
            }
            i = (i + cast(usize, 1));
        }
        return false;
    }

    /// True when every element matches `pred`. Vacuously true on an
    /// empty vec. Short-circuits on the first mismatch.
    pub fn all[T](src: ref(Vec[T]), pred: fn(T) -> bool) -> bool {
        let n: usize = (deref(src)).len;
        let buf: rawm(T) = (deref(src)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                if (!pred(at(buf, i))) {
                    return false;
                }
            }
            i = (i + cast(usize, 1));
        }
        return true;
    }

    /// Build a fresh vec containing every element of `src` for which
    /// `pred` returns true, preserving insertion order. The returned vec
    /// is heap-allocated independently of `src`; both must be released.
    /// First higher-order using a `fn(T) -> bool` predicate.
    pub fn filter[T](src: ref(Vec[T]), pred: fn(T) -> bool) -> Vec[T] {
        let n: usize = (deref(src)).len;
        let src_buf: rawm(T) = (deref(src)).data;
        // Start from zero capacity. The explicit cast on `data` lets the
        // struct-mono pass infer T at this literal — `approx_field_type`
        // only inspects Cast nodes.
        let empty_buf: rawm(u8) = mem::alloc_array(cast(usize, 0), sizeof(T));
        let dst: Vec[T] = Vec {
            data: cast(rawm(T), empty_buf),
            len: cast(usize, 0),
            cap: cast(usize, 0),
        };
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                let cur: T = at(src_buf, i);
                if (pred(cur)) {
                    push(addrm(dst), cur);
                }
            }
            i = (i + cast(usize, 1));
        }
        return dst;
    }

    /// Append every element of `src` to `dst`, reserving space once.
    @verify(V3)
    @panics(never)
    pub fn extend[T](dst: mref(Vec[T]), src: ref(Vec[T])) -> void {
        let n: usize = (deref(src)).len;
        // Make room first, then read `src`'s buffer: `dst` and `src` may
        // be the same vec, whose buffer a growing push would free (#217).
        reserve(dst, n);
        let base: usize = (deref(dst)).len;
        if n > ((~cast(usize, 0)) - base) {
            mem::capacity_overflow();
            return;
        }
        let from: rawm(T) = (deref(src)).data;
        let to: rawm(T) = (deref(dst)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            mem::write_at(to, base + i, mem::read_at(from, i));
            i = (i + cast(usize, 1));
        }
        (deref(dst)).len = base + n;
    }

    /// Sum every element starting from 0. Specialized for `i32` so
    /// the body uses native `+`. A bounded-generic `sum[T: Add]`
    /// would supersede this once a numeric `Add` trait lands.
    pub fn sum_i32(v: ref(Vec[i32])) -> i32 {
        let acc: i32 = 0;
        let n: usize = (deref(v)).len;
        let buf: rawm(i32) = (deref(v)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                acc = (acc + at(buf, i));
            }
            i = (i + cast(usize, 1));
        }
        return acc;
    }

    /// Multiply every element starting from 1. Same caveat as `sum_i32`.
    pub fn product_i32(v: ref(Vec[i32])) -> i32 {
        let acc: i32 = 1;
        let n: usize = (deref(v)).len;
        let buf: rawm(i32) = (deref(v)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                acc = (acc * at(buf, i));
            }
            i = (i + cast(usize, 1));
        }
        return acc;
    }

    /// Left fold: thread `init` through every element via `f`. First
    /// stdlib API to take a two-argument fn pointer; exercises the
    /// fn-ptr typedef pre-pass on arity > 1 and `unify_generic`'s Fn
    /// recursion across both parameter positions.
    pub fn reduce[T, U](src: ref(Vec[T]), init: U, f: fn(U, T) -> U) -> U {
        let acc: U = init;
        let n: usize = (deref(src)).len;
        let buf: rawm(T) = (deref(src)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                acc = f(acc, at(buf, i));
            }
            i = (i + cast(usize, 1));
        }
        return acc;
    }

    /// Visit each element in insertion order. `f` is called by-value
    /// with each element; its return is discarded. First stdlib API to
    /// take a `fn(T) -> void` pointer — exercises void-returning fn
    /// types end-to-end through the typedef pre-pass.
    pub fn for_each[T](src: ref(Vec[T]), f: fn(T) -> void) -> void {
        let n: usize = (deref(src)).len;
        let src_buf: rawm(T) = (deref(src)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                f(at(src_buf, i));
            }
            i = (i + cast(usize, 1));
        }
    }

    /// Map every element through `f` into a fresh vec. `dst` is sized
    /// exactly to `src.len`, so the result is fully packed (no extra
    /// capacity). The caller owns both vecs and must release each
    /// independently. v1 takes a plain fn pointer; closures with captured
    /// state arrive when the closure slice lands.
    pub fn map[T, U](src: ref(Vec[T]), f: fn(T) -> U) -> Vec[U] {
        let n: usize = (deref(src)).len;
        let raw_buf: rawm(u8) = mem::alloc_array(n, sizeof(U));
        let buf: rawm(U) = cast(rawm(U), raw_buf);
        let src_buf: rawm(T) = (deref(src)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                at(buf, i) = f(at(src_buf, i));
            }
            i = (i + cast(usize, 1));
        }
        return Vec {
            data: cast(rawm(U), raw_buf),
            len: n,
            cap: n,
        };
    }

    /// The bytes of `v` as a slice (RFC 0017, since 1.6), so a function
    /// over `slice(u8)` (a spec, say) can run on runtime data. The slice
    /// points into `v`'s buffer, which a `push` may move, so it may only be
    /// passed straight to a call: `parse(vec::as_bytes(addrm(line)))`, where
    /// no other argument can change `v` and the result holds no reference.
    /// An `mref`, because a slice can be written through.
    pub fn as_bytes(v: mref(Vec[u8])) -> slice(u8) {
        return view_u8((deref(v)).data, (deref(v)).len);
    }

    /// Internal: the slice over `len` bytes at `data` (`str::as_bytes`).
    fn view_u8(data: rawm(u8), len: usize) -> slice(u8) {
        unsafe {
            return fc_vec_view_u8(data, len);
        }
    }

    extern "C" {
        unsafe fn fc_vec_view_u8(data: rawm(u8), len: usize) -> slice(u8);
    }

    /// Release the heap buffer. Replaces the missing Drop integration; the
    /// name avoids `free` so the P10-3 (no-runtime-alloc) rule does not
    /// flag every vec destructor as a libc allocator call. Since 1.5 the
    /// vec is left empty (null buffer, `len` and `cap` 0), so a later
    /// `get` traps on its bounds contract, a `push` allocates afresh and
    /// a second `release` frees nothing, instead of touching freed memory
    /// (#207). Since 1.5 (#217) a `release` of a local consumes it: the
    /// compiler rejects a later use until it is assigned again. The
    /// elements are not released: for elements that own memory (`Str`),
    /// use `release_with`.
    @alloc(none)
    @verify(V3)
    @panics(never)
    pub fn release[T](v: mref(Vec[T])) -> void {
        let buf: rawm(T) = (deref(v)).data;
        mem::release_bytes(cast(rawm(u8), buf));
        (deref(v)).data = cast(rawm(T), null(rawm(u8)));
        (deref(v)).len = cast(usize, 0);
        (deref(v)).cap = cast(usize, 0);
    }

    /// `vec::release` under the name `str::dispose` uses: agents guessed
    /// it (#281). Since 1.6.
    @verify(V3)
    @panics(never)
    pub fn dispose[T](v: mref(Vec[T])) -> void {
        release(v);
    }

    /// A new vec holding a copy of every element of `s`, in order:
    /// `vec::from_slice(bytes("abc"))`. Since 1.6.
    @ensures(result.len == s.len)
    @verify(V3)
    @panics(never)
    pub fn from_slice[T](s: slice(T)) -> Vec[T] {
        let n: usize = s.len;
        if (n == cast(usize, 0)) {
            return Vec { data: cast(rawm(T), null(rawm(u8))), len: cast(usize, 0), cap: cast(usize, 0) };
        }
        // Every slot is written before the vector becomes observable.
        let raw_buf: rawm(u8) = mem::alloc_array(n, sizeof(T));
        let dst: rawm(T) = cast(rawm(T), raw_buf);
        let i: usize = cast(usize, 0);
        while (i < n) {
            mem::write_at(dst, i, at(s, i));
            i = (i + cast(usize, 1));
        }
        return Vec { data: cast(rawm(T), raw_buf), len: n, cap: n };
    }

    /// Release every element with `f` (`str::dispose` for a `Vec[Str]`),
    /// then the buffer, leaving the vec empty. Since 1.5 (#217).
    pub fn release_with[T](v: mref(Vec[T]), f: fn(mref(T)) -> void) -> void {
        let n: usize = (deref(v)).len;
        let buf: rawm(T) = (deref(v)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                f(addrm(at(buf, i)));
            }
            i = (i + cast(usize, 1));
        }
        release(v);
    }
}

// --- HashMap[K, V]: open-addressing hash table (stage 1.1 slice 18) ---
//
// v1 uses linear probing on a single power-of-two slot array. Each slot
// has a `state` byte: 0 = empty, 1 = occupied, 2 = tombstone (set on
// remove; ignored by lookup, reclaimed on rehash). Resize doubles the
// capacity once load exceeds 75% (occupied + tombstones).
//
// Bounded on `K: Hash + Eq`: insertions hash to find the start bucket,
// then walk linearly via Eq until either an empty slot (insert here) or
// a matching key (overwrite). This is the first stdlib type that uses
// two trait bounds on the same type parameter, exercising the bounds
// parser path `K: Hash + Eq`.
//
// The slot layout is three parallel raw buffers rather than a single
// struct-of-fields buffer. That keeps `sizeof(slot)` independent of
// alignment fiddliness across `K` and `V` choices, and lets each
// buffer grow independently for any future SIMD probing path.

struct HashMap[K, V] {
    salt0: u64,
    salt1: u64,
    keys: rawm(K),
    values: rawm(V),
    state: rawm(u8),
    len: usize,
    tombstones: usize,
    cap: usize,
}

mod hashmap {
    extern "C" {
        unsafe fn fc_hm_seed(second: bool) -> u64;
        unsafe fn fc_hm_bytes(p: rawm(u8), n: usize, a: u64, b: u64) -> usize;
        unsafe fn fc_hm_word(x: u64, a: u64, b: u64) -> usize;
        unsafe fn fc_hm_data(key: slice(u8)) -> rawm(u8);
    }

    fn hm_hash[K: Hash](key: ref(K), a: u64, b: u64) -> usize {
        unsafe {
            return fc_hm_word(cast(u64, key.hash()), a, b);
        }
    }

    // Selected by specialize_fn for Str, before the unkeyed hash loses information.
    fn hm_str_hash(key: ref(Str), a: u64, b: u64) -> usize {
        unsafe {
            return fc_hm_bytes((deref(key)).data.data, (deref(key)).data.len, a, b);
        }
    }

    fn hm_u64_hash(key: ref(u64), a: u64, b: u64) -> usize {
        unsafe {
            return fc_hm_word(deref(key), a, b);
        }
    }

    fn hm_i64_hash(key: ref(i64), a: u64, b: u64) -> usize {
        unsafe {
            return fc_hm_word(cast(u64, deref(key)), a, b);
        }
    }

    /// Initial bucket count. Power of two so `hash % cap` reduces to
    /// `hash & (cap - 1)` once we want to optimize. 8 is the smallest
    /// non-trivial size; smaller arrays don't justify the open-
    /// addressing overhead over a flat scan.
    fn hm_initial_cap() -> usize {
        return cast(usize, 8);
    }

    /// Slot states. Kept as plain u8 constants rather than an enum so
    /// the state buffer is a packed `rawm(u8)` with no padding.
    fn hm_st_empty() -> u8 {
        return cast(u8, 0);
    }

    fn hm_st_occupied() -> u8 {
        return cast(u8, 1);
    }

    fn hm_st_tombstone() -> u8 {
        return cast(u8, 2);
    }

    /// Derive a distinct SipHash-1-3 key from the process seed.
    /// Allocate three parallel buffers (keys, values, state) sized for
    /// `cap` slots, zero the state buffer so every slot starts empty.
    /// `k_seed` and `v_seed` fix `K` and `V` at the call site — v1
    /// generic-fn inference can't recover them from `cap: usize` alone.
    pub fn with_cap_map[K: Hash + Eq, V](k_seed: K, v_seed: V, cap: usize) -> HashMap[K, V] {
        unsafe {
            return hm_alloc(k_seed, v_seed, cap, fc_hm_seed(false), fc_hm_seed(true));
        }
    }

    /// New SipHash-1-3 map using the supplied OS randomness capability. Traps if unavailable.
    @ensures(result.len == 0)
    pub fn random_map[K: Hash + Eq, V](c: ref(CapRand), k_seed: K, v_seed: V) -> HashMap[K, V] {
        return hm_alloc(k_seed, v_seed, hm_initial_cap(), rand::secure_u64(c), rand::secure_u64(c));
    }

    /// Reproducible SipHash keys for tests. Avoid fixed keys for untrusted input.
    @ensures(result.len == 0)
    pub fn seeded_map[K: Hash + Eq, V](k_seed: K, v_seed: V, a: u64, b: u64) -> HashMap[K, V] {
        return hm_alloc(k_seed, v_seed, hm_initial_cap(), a, b);
    }

    fn hm_alloc[K: Hash + Eq, V](k_seed: K, v_seed: V, cap: usize, a: u64, b: u64) -> HashMap[K, V] {
        let kb_raw: rawm(u8) = mem::alloc_array(cap, sizeof(K));
        let vb_raw: rawm(u8) = mem::alloc_array(cap, sizeof(V));
        let sb: rawm(u8) = mem::alloc_array(cap, sizeof(u8));
        let i: usize = cast(usize, 0);
        while (i < cap) {
            unsafe {
                at(sb, i) = hm_st_empty();
            }
            i = (i + cast(usize, 1));
        }
        // Discard the seeds — they only existed to fix K, V at the call
        // site. The slot contents stay uninitialized until a successful
        // insert writes them; the state buffer is what readers consult.
        discard(k_seed);
        discard(v_seed);
        return HashMap {
            salt0: a,
            salt1: b,
            keys: cast(rawm(K), kb_raw),
            values: cast(rawm(V), vb_raw),
            state: sb,
            len: cast(usize, 0),
            tombstones: cast(usize, 0),
            cap: cap,
        };
    }

    /// Build a map with a key derived from the process seed.
    pub fn new_map[K: Hash + Eq, V](k_seed: K, v_seed: V) -> HashMap[K, V] {
        return with_cap_map(k_seed, v_seed, hm_initial_cap());
    }

    /// Reduce a hash to a slot index for the current capacity.
    fn hm_bucket_of(h: usize, cap: usize) -> usize {
        return (h - ((h / cap) * cap));
    }

    /// Walk slots starting at the natural bucket. Returns the first
    /// matching or empty index, skipping tombstones. Returns cap if
    /// there is no such slot.
    fn hm_find_slot[K: Hash + Eq, V](m: ref(HashMap[K, V]), key: ref(K)) -> usize {
        let cap: usize = (deref(m)).cap;
        // A released (or zero-capacity) map has no slots.
        if (cap == cast(usize, 0)) {
            return cap;
        }
        let h: usize = hm_hash(key, (deref(m)).salt0, (deref(m)).salt1);
        let start: usize = hm_bucket_of(h, cap);
        let i: usize = cast(usize, 0);
        let kb: rawm(K) = (deref(m)).keys;
        let sb: rawm(u8) = (deref(m)).state;
        while (i < cap) {
            let idx: usize = hm_bucket_of((start + i), cap);
            unsafe {
                let s: u8 = at(sb, idx);
                if (s == hm_st_empty()) {
                    return idx;
                }
                if (s == hm_st_occupied()) {
                    let stored: K = at(kb, idx);
                    if (stored.eq(key)) {
                        return idx;
                    }
                }
            }
            i = (i + cast(usize, 1));
        }
        // Map is full — shouldn't happen because `insert` rehashes
        // before this returns. Return cap as a sentinel.
        return cap;
    }

    /// Number of currently-occupied slots. Tombstones are *not*
    /// counted because they represent removed keys.
    @ensures(result == (deref(m)).len)
    pub fn count_map[K: Hash + Eq, V](m: ref(HashMap[K, V])) -> usize {
        return (deref(m)).len;
    }

    /// True when no entries are reachable. Cheap because we track len
    /// directly rather than scanning the state buffer.
    @ensures(result == ((deref(m)).len == 0))
    pub fn empty_map[K: Hash + Eq, V](m: ref(HashMap[K, V])) -> bool {
        return ((deref(m)).len == cast(usize, 0));
    }

    /// True when `key` resolves to an occupied slot.
    pub fn has_key[K: Hash + Eq, V](m: ref(HashMap[K, V]), key: ref(K)) -> bool {
        let idx: usize = hm_find_slot(m, key);
        let cap: usize = (deref(m)).cap;
        if (idx >= cap) {
            return false;
        }
        let sb: rawm(u8) = (deref(m)).state;
        unsafe {
            return (at(sb, idx) == hm_st_occupied());
        }
    }

    /// Lookup the value associated with `key`. Returns `none(V)` when
    /// the key is absent, `some(value)` otherwise. The returned value
    /// is a copy of the slot contents.
    pub fn lookup[K: Hash + Eq, V](m: ref(HashMap[K, V]), key: ref(K)) -> opt(V) {
        let idx: usize = hm_find_slot(m, key);
        let cap: usize = (deref(m)).cap;
        if (idx >= cap) {
            return none(V);
        }
        let sb: rawm(u8) = (deref(m)).state;
        let vb: rawm(V) = (deref(m)).values;
        unsafe {
            if (at(sb, idx) == hm_st_occupied()) {
                return some(at(vb, idx));
            }
        }
        return none(V);
    }

    /// A copy of the value mapped to `key`, made by its `Clone` impl, or
    /// `none(V)`. `lookup` copies the value bit for bit, so it can't read
    /// a value that owns heap memory (a `Str`); this allocates a copy the
    /// caller owns instead. Since 1.5 (#217).
    pub fn lookup_clone[K: Hash + Eq, V: Clone](m: ref(HashMap[K, V]), key: ref(K)) -> opt(V) {
        let idx: usize = hm_find_slot(m, key);
        let cap: usize = (deref(m)).cap;
        if (idx >= cap) {
            return none(V);
        }
        let sb: rawm(u8) = (deref(m)).state;
        let vb: rawm(V) = (deref(m)).values;
        unsafe {
            if (at(sb, idx) == hm_st_occupied()) {
                let e: ref(V) = addr(at(vb, idx));
                return some(e.clone());
            }
        }
        return none(V);
    }

    fn hm_prepare[K: Hash + Eq, V](m: mref(HashMap[K, V])) -> void {
        // Grow first so we always have a free slot to write into.
        // 75% load = 3 * (occupied + tombstones) >= 4 * cap.
        let cap: usize = (deref(m)).cap;
        let load: usize = ((deref(m)).len + (deref(m)).tombstones);
        if ((load * cast(usize, 4)) >= (cap * cast(usize, 3))) {
            // At least 8 slots, so a released (empty) map grows again.
            let grown: usize = (cap * cast(usize, 2));
            if (grown < cast(usize, 8)) {
                grown = cast(usize, 8);
            }
            hm_rehash(m, grown);
        }
    }

    // hm_find_slot skips tombstones until rehash, so a vacant slot is empty.
    fn hm_store[K: Hash + Eq, V](m: mref(HashMap[K, V]), idx: usize, key: K, value: V) -> void {
        unsafe {
            at((deref(m)).keys, idx) = key;
            at((deref(m)).values, idx) = value;
            at((deref(m)).state, idx) = hm_st_occupied();
        }
        (deref(m)).len = ((deref(m)).len + cast(usize, 1));
    }

    /// Insert `key -> value`, overwriting any existing mapping. Returns
    /// the previous value as `some(old)`, or `none(V)` if the key was
    /// new. Triggers a rehash when load (occupied + tombstones) would
    /// exceed 75% of capacity, doubling the array.
    @ensures((deref(m)).len > 0)
    pub fn put[K: Hash + Eq, V](m: mref(HashMap[K, V]), key: K, value: V) -> opt(V) {
        hm_prepare(m);
        let idx: usize = hm_find_slot(addr(deref(m)), addr(key));
        unsafe {
            if (at((deref(m)).state, idx) == hm_st_occupied()) {
                let prev: V = at((deref(m)).values, idx);
                at((deref(m)).values, idx) = value;
                return some(prev);
            }
        }
        hm_store(m, idx, key, value);
        return none(V);
    }

    /// Probe a Str map with borrowed bytes, including embedded NULs.
    /// No allocation. V must be copyable.
    pub fn get[V](m: ref(HashMap[Str, V]), key: slice(u8)) -> opt(V) {
        unsafe {
            // Non-owning stack view only. Never mutate, store or release it.
            let buf: Vec[u8] = Vec { data: fc_hm_data(key), len: key.len, cap: key.len };
            let k: Str = Str { data: buf };
            let idx: usize = hm_find_slot(m, addr(k));
            if ((idx < (deref(m)).cap) && (at((deref(m)).state, idx) == hm_st_occupied())) {
                return some(at((deref(m)).values, idx));
            }
            return none(V);
        }
    }

    /// Run f on the stored value under the exclusive map borrow. False on miss.
    pub fn get_mut[K: Hash + Eq, V](m: mref(HashMap[K, V]), key: ref(K), f: fn(mref(V)) -> void) -> bool {
        let idx: usize = hm_find_slot(addr(deref(m)), key);
        unsafe {
            if ((idx < (deref(m)).cap) && (at((deref(m)).state, idx) == hm_st_occupied())) {
                f(addrm(at((deref(m)).values, idx)));
                return true;
            }
        }
        return false;
    }

    /// Insert on miss. On hit update borrows the stored value and takes
    /// ownership of both unused inputs. Returns membership after the operation.
    @ensures((deref(m)).len > 0)
    pub fn entry[K: Hash + Eq, V](m: mref(HashMap[K, V]), key: K, value: V, update: fn(mref(V), K, V) -> void) -> bool {
        hm_prepare(m);
        let idx: usize = hm_find_slot(addr(deref(m)), addr(key));
        unsafe {
            if (at((deref(m)).state, idx) == hm_st_occupied()) {
                update(addrm(at((deref(m)).values, idx)), key, value);
            } else {
                hm_store(m, idx, key, value);
            }
            return has_key(addr(deref(m)), addr(at((deref(m)).keys, idx)));
        }
    }

    /// Remove a pair, handing both owners to take. Returns membership after removal.
    pub fn remove_with[K: Hash + Eq, V](m: mref(HashMap[K, V]), key: ref(K), take: fn(K, V) -> void) -> bool {
        let idx: usize = hm_find_slot(addr(deref(m)), key);
        unsafe {
            if ((idx < (deref(m)).cap) && (at((deref(m)).state, idx) == hm_st_occupied())) {
                let k: K = at((deref(m)).keys, idx);
                let v: V = at((deref(m)).values, idx);
                hm_vacate(m, idx);
                take(k, v);
            }
        }
        return has_key(addr(deref(m)), key);
    }

    /// Visit occupied slots in unspecified order with a mutable accumulator.
    pub fn for_each_ctx[K: Hash + Eq, V, C](m: ref(HashMap[K, V]), ctx: mref(C), f: fn(mref(C), ref(K), ref(V)) -> void) -> void {
        let i: usize = cast(usize, 0);
        while (i < (deref(m)).cap) {
            unsafe {
                if (at((deref(m)).state, i) == hm_st_occupied()) {
                    f(ctx, addr(at((deref(m)).keys, i)), addr(at((deref(m)).values, i)));
                }
            }
            i = (i + cast(usize, 1));
        }
    }

    /// Like `put`, but returns `err(AllocError_OutOfMemory)`, with the map
    /// unchanged, when growing it fails; `ok(previous value)` otherwise.
    /// On `err`, `key` and `value` are not stored. Since 1.6 (#295).
    pub fn try_insert[K: Hash + Eq, V](m: mref(HashMap[K, V]), key: K, value: V) -> res(opt(V), AllocError) {
        let cap: usize = (deref(m)).cap;
        let load: usize = ((deref(m)).len + (deref(m)).tombstones);
        if ((load * cast(usize, 4)) >= (cap * cast(usize, 3))) {
            let grown: usize = (cap * cast(usize, 2));
            if (grown < cast(usize, 8)) {
                grown = cast(usize, 8);
            }
            let kb_raw: rawm(u8) = mem::try_alloc_array(grown, sizeof(K));
            let vb_raw: rawm(u8) = mem::try_alloc_array(grown, sizeof(V));
            let sb: rawm(u8) = mem::try_alloc_array(grown, sizeof(u8));
            if (mem::failed(kb_raw) || mem::failed(vb_raw) || mem::failed(sb)) {
                mem::release_bytes(kb_raw);
                mem::release_bytes(vb_raw);
                mem::release_bytes(sb);
                return err(AllocError_OutOfMemory);
            }
            hm_rehash_into(m, grown, kb_raw, vb_raw, sb);
        }
        return ok(put(m, key, value));
    }

    /// Delete `key`, returning the removed value as `some(v)` or
    /// `none(V)` when it wasn't present. Slot transitions to tombstone
    /// so probe chains through it stay intact until the next rehash.
    @ensures((deref(m)).len <= (deref(m)).cap)
    pub fn drop_key[K: Hash + Eq, V](m: mref(HashMap[K, V]), key: ref(K)) -> opt(V) {
        let idx: usize = hm_find_slot(addr(deref(m)), key);
        let cap: usize = (deref(m)).cap;
        if (idx >= cap) {
            return none(V);
        }
        let sb: rawm(u8) = (deref(m)).state;
        let vb: rawm(V) = (deref(m)).values;
        unsafe {
            if (at(sb, idx) != hm_st_occupied()) {
                return none(V);
            }
            let prev: V = at(vb, idx);
            hm_vacate(m, idx);
            return some(prev);
        }
    }

    fn hm_vacate[K: Hash + Eq, V](m: mref(HashMap[K, V]), idx: usize) -> void {
        unsafe {
            at((deref(m)).state, idx) = hm_st_tombstone();
        }
        (deref(m)).len = ((deref(m)).len - cast(usize, 1));
        (deref(m)).tombstones = ((deref(m)).tombstones + cast(usize, 1));
    }

    /// Re-allocate to `new_cap` slots and re-insert every occupied
    /// entry. Drops tombstones, so post-rehash `tombstones == 0`.
    fn hm_rehash[K: Hash + Eq, V](m: mref(HashMap[K, V]), new_cap: usize) -> void {
        // Allocate the new buffers.
        let kb_raw: rawm(u8) = mem::alloc_array(new_cap, sizeof(K));
        let vb_raw: rawm(u8) = mem::alloc_array(new_cap, sizeof(V));
        let sb: rawm(u8) = mem::alloc_array(new_cap, sizeof(u8));
        hm_rehash_into(m, new_cap, kb_raw, vb_raw, sb);
    }

    /// `hm_rehash` into buffers already allocated for `new_cap` slots.
    fn hm_rehash_into[K: Hash + Eq, V](m: mref(HashMap[K, V]), new_cap: usize, kb_raw: rawm(u8), vb_raw: rawm(u8), sb: rawm(u8)) -> void {
        let old_cap: usize = (deref(m)).cap;
        let old_keys: rawm(K) = (deref(m)).keys;
        let old_values: rawm(V) = (deref(m)).values;
        let old_state: rawm(u8) = (deref(m)).state;
        let i: usize = cast(usize, 0);
        while (i < new_cap) {
            unsafe {
                at(sb, i) = hm_st_empty();
            }
            i = (i + cast(usize, 1));
        }
        // Swap in the new buffers so hm_find_slot uses the new sizing.
        (deref(m)).keys = cast(rawm(K), kb_raw);
        (deref(m)).values = cast(rawm(V), vb_raw);
        (deref(m)).state = sb;
        (deref(m)).cap = new_cap;
        (deref(m)).len = cast(usize, 0);
        (deref(m)).tombstones = cast(usize, 0);
        // Re-insert every occupied slot from the old arrays. The
        // arrays still exist independently of the map at this point
        // because we only swapped the pointers above.
        let j: usize = cast(usize, 0);
        while (j < old_cap) {
            unsafe {
                if (at(old_state, j) == hm_st_occupied()) {
                    let k: K = at(old_keys, j);
                    let v: V = at(old_values, j);
                    discard(put(m, k, v));
                }
            }
            j = (j + cast(usize, 1));
        }
        // Free the old buffers.
        mem::release_bytes(cast(rawm(u8), old_keys));
        mem::release_bytes(cast(rawm(u8), old_values));
        mem::release_bytes(old_state);
    }

    /// Allocate a fresh map with the same capacity and contents as
    /// `src`. Slot allocations are bit-copies — for primitive keys
    /// and values that means a fully independent map; for owned types
    /// like `Str` the .data pointers are aliased, so releasing both
    /// without per-entry deep-clone would double-free the inner
    /// buffers. Document this aliasing in calling code; the v1 stdlib
    /// has no `clone[K: Clone, V: Clone]` because there is no `Clone`
    /// trait yet.
    pub fn clone_map[K: Hash + Eq, V](src: ref(HashMap[K, V])) -> HashMap[K, V] {
        let cap: usize = (deref(src)).cap;
        let kb_raw: rawm(u8) = mem::alloc_array(cap, sizeof(K));
        let vb_raw: rawm(u8) = mem::alloc_array(cap, sizeof(V));
        let sb: rawm(u8) = mem::alloc_array(cap, sizeof(u8));
        let src_keys: rawm(K) = (deref(src)).keys;
        let src_vals: rawm(V) = (deref(src)).values;
        let src_state: rawm(u8) = (deref(src)).state;
        let dst_keys: rawm(K) = cast(rawm(K), kb_raw);
        let dst_vals: rawm(V) = cast(rawm(V), vb_raw);
        let i: usize = cast(usize, 0);
        while (i < cap) {
            unsafe {
                let st: u8 = at(src_state, i);
                at(sb, i) = st;
                if (st == hm_st_occupied()) {
                    at(dst_keys, i) = at(src_keys, i);
                    at(dst_vals, i) = at(src_vals, i);
                }
            }
            i = (i + cast(usize, 1));
        }
        return HashMap {
            salt0: (deref(src)).salt0,
            salt1: (deref(src)).salt1,
            keys: cast(rawm(K), kb_raw),
            values: cast(rawm(V), vb_raw),
            state: sb,
            len: (deref(src)).len,
            tombstones: (deref(src)).tombstones,
            cap: cap,
        };
    }

    /// Visit every `(key, value)` pair in occupancy order — i.e. the
    /// underlying bucket order, which is not insertion order. `f`
    /// receives copies of the key and value, so for owned-buffer
    /// types like `Str` the visitor sees aliased pointers (same
    /// ownership rule as the map itself). First stdlib API to take a
    /// two-argument fn pointer on a generic container.
    pub fn for_each_entry[K: Hash + Eq, V](m: ref(HashMap[K, V]), f: fn(K, V) -> void) -> void {
        let cap: usize = (deref(m)).cap;
        let kb: rawm(K) = (deref(m)).keys;
        let vb: rawm(V) = (deref(m)).values;
        let sb: rawm(u8) = (deref(m)).state;
        let i: usize = cast(usize, 0);
        while (i < cap) {
            unsafe {
                if (at(sb, i) == hm_st_occupied()) {
                    f(at(kb, i), at(vb, i));
                }
            }
            i = (i + cast(usize, 1));
        }
    }

    /// Release every internal buffer. The map value must not be used
    /// after this returns.
    pub fn release_map[K: Hash + Eq, V](m: mref(HashMap[K, V])) -> void {
        let kb: rawm(K) = (deref(m)).keys;
        let vb: rawm(V) = (deref(m)).values;
        let sb: rawm(u8) = (deref(m)).state;
        mem::release_bytes(cast(rawm(u8), kb));
        mem::release_bytes(cast(rawm(u8), vb));
        mem::release_bytes(sb);
        // Leave the map empty (since 1.5, #217): no slots, so a later
        // lookup finds nothing, a `put` allocates afresh and a second
        // release frees nothing.
        (deref(m)).keys = cast(rawm(K), null(rawm(u8)));
        (deref(m)).values = cast(rawm(V), null(rawm(u8)));
        (deref(m)).state = null(rawm(u8));
        (deref(m)).len = cast(usize, 0);
        (deref(m)).tombstones = cast(usize, 0);
        (deref(m)).cap = cast(usize, 0);
    }

    /// Release every key with `fk` and every value with `fv` (pass
    /// `str::dispose` for `Str`s, and a function that does nothing for
    /// the side that owns no memory), then the table. Since 1.5 (#217).
    pub fn release_map_with[K: Hash + Eq, V](m: mref(HashMap[K, V]), fk: fn(mref(K)) -> void, fv: fn(mref(V)) -> void) -> void {
        let cap: usize = (deref(m)).cap;
        let kb: rawm(K) = (deref(m)).keys;
        let vb: rawm(V) = (deref(m)).values;
        let sb: rawm(u8) = (deref(m)).state;
        let i: usize = cast(usize, 0);
        while (i < cap) {
            unsafe {
                if (at(sb, i) == hm_st_occupied()) {
                    fk(addrm(at(kb, i)));
                    fv(addrm(at(vb, i)));
                }
            }
            i = (i + cast(usize, 1));
        }
        release_map(m);
    }
}

// --- HashSet[T]: a set of distinct values (since 1.5) ---
//
// A `HashMap[T, bool]` underneath: the same open addressing, the same
// `T: Hash + Eq` bound (the integer types and `Str`), and the same
// ownership rule. Storing a `Str` stores the struct, so the set and the
// caller share its buffer; dispose such elements once, after
// `hashset::release`. Iteration order (`for_each`, `to_vec`) is bucket
// order, not insertion order.

struct HashSet[T] {
    map: HashMap[T, bool],
}

mod hashset {
    /// An empty set. `seed` only fixes `T` at the call site (like
    /// `vec::new`); it is not added. Free with `hashset::release`.
    pub fn new_set[T: Hash + Eq](seed: T) -> HashSet[T] {
        return HashSet { map: hashmap::new_map(seed, false) };
    }

    /// Add `x`. True if it was not in the set yet; false (and the set is
    /// unchanged) if an equal value already was.
    pub fn insert[T: Hash + Eq](s: mref(HashSet[T]), x: T) -> bool {
        if (hashmap::has_key(addr((deref(s)).map), addr(x))) {
            return false;
        }
        discard(hashmap::put(addrm((deref(s)).map), x, true));
        return true;
    }

    /// True if a value equal to `x` is in the set.
    pub fn has[T: Hash + Eq](s: ref(HashSet[T]), x: ref(T)) -> bool {
        return hashmap::has_key(addr((deref(s)).map), x);
    }

    /// Remove the value equal to `x`. True if there was one.
    pub fn remove[T: Hash + Eq](s: mref(HashSet[T]), x: ref(T)) -> bool {
        return is_some(hashmap::drop_key(addrm((deref(s)).map), x));
    }

    /// Number of values in the set.
    // Like every length: the set's slots were allocated, and no
    // allocation is larger than `isize::MAX` bytes.
    @ensures(result <= ((~cast(usize, 0)) >> cast(usize, 1)))
    pub fn count[T: Hash + Eq](s: ref(HashSet[T])) -> usize {
        return hashmap::count_map(addr((deref(s)).map));
    }

    /// True when the set holds no values.
    pub fn is_empty[T: Hash + Eq](s: ref(HashSet[T])) -> bool {
        return hashmap::empty_map(addr((deref(s)).map));
    }

    /// Call `f` once with each value, in bucket order.
    pub fn for_each[T: Hash + Eq](s: ref(HashSet[T]), f: fn(T) -> void) -> void {
        let m: ref(HashMap[T, bool]) = addr((deref(s)).map);
        let cap: usize = m.cap;
        let i: usize = cast(usize, 0);
        while (i < cap) {
            unsafe {
                if (at(m.state, i) == cast(u8, 1)) {
                    f(at(m.keys, i));
                }
            }
            i = (i + cast(usize, 1));
        }
    }

    /// The values as a new vec, in bucket order (`vec::sort` it for a
    /// stable order). `seed` only fixes `T`, as in `new_set`. The caller
    /// owns the vec (`vec::release`); `Str` values are shared with the
    /// set, not copied.
    @ensures(result.len == (deref(s)).map.len)
    pub fn to_vec[T: Hash + Eq](s: ref(HashSet[T]), seed: T) -> Vec[T] {
        let m: ref(HashMap[T, bool]) = addr((deref(s)).map);
        let out: Vec[T] = vec::with_capacity(seed, m.len);
        let i: usize = cast(usize, 0);
        while (i < m.cap) {
            unsafe {
                if (at(m.state, i) == cast(u8, 1)) {
                    vec::push(addrm(out), at(m.keys, i));
                }
            }
            i = (i + cast(usize, 1));
        }
        return out;
    }

    /// Free the set's buffers, leaving it empty (since 1.5). The values
    /// are not released: for values that own memory (`Str`), use
    /// `release_with`.
    pub fn release[T: Hash + Eq](s: mref(HashSet[T])) -> void {
        hashmap::release_map(addrm((deref(s)).map));
    }

    /// Release every value with `f` (`str::dispose` for a
    /// `HashSet[Str]`), then the set. Since 1.5 (#217).
    pub fn release_with[T: Hash + Eq](s: mref(HashSet[T]), f: fn(mref(T)) -> void) -> void {
        let m: mref(HashMap[T, bool]) = addrm((deref(s)).map);
        let cap: usize = m.cap;
        let i: usize = cast(usize, 0);
        while (i < cap) {
            unsafe {
                if (at(m.state, i) == cast(u8, 1)) {
                    f(addrm(at(m.keys, i)));
                }
            }
            i = (i + cast(usize, 1));
        }
        hashmap::release_map(m);
    }
}

// --- Deque[T]: double-ended queue on a ring buffer (since 1.5) ---
//
// Push and pop at both ends in amortised O(1), and O(1) indexed reads.
// Element `i` (0 is the front) lives at `data[(head + i) % cap]`; when
// the buffer is full it is copied, in order, into one twice the size.
// Like `Vec`, the fields are plain struct fields: change a deque only
// through `mod deque`.

struct Deque[T] {
    data: rawm(T),
    head: usize,
    len: usize,
    cap: usize,
}

mod deque {

    /// An empty deque. `seed` only fixes `T` (like `vec::new`). Free with
    /// `deque::release`.
    @verify(V3)
    @panics(never)
    pub fn new[T](seed: T) -> Deque[T] {
        discard(seed);
        // No buffer until the first push (like `vec::new`, #269).
        return Deque {
            data: cast(rawm(T), null(rawm(u8))),
            head: cast(usize, 0),
            len: cast(usize, 0),
            cap: cast(usize, 0),
        };
    }

    /// Number of elements.
    @verify(V3)
    @panics(never)
    pub fn len[T](d: ref(Deque[T])) -> usize {
        return (deref(d)).len;
    }

    /// True when the deque holds no elements.
    @verify(V3)
    @panics(never)
    pub fn is_empty[T](d: ref(Deque[T])) -> bool {
        return ((deref(d)).len == cast(usize, 0));
    }

    // Buffer slot of element `i` (0 is the front): `(head + i) % cap`.
    // The capacity is 0 or a power of two, so `& (cap - 1)` is `% cap`
    // without a division (and always below `cap` when `cap > 0`, whatever
    // the fields hold).
    //
    // The sum wraps on purpose (`math::add_wrap_usize`): it is only ever
    // taken modulo `cap`, and a power of two divides 2^N, so
    // `((head + i) mod 2^N) & (cap - 1)` is exactly `(head + i) % cap`.
    // A ring buffer's index is modular arithmetic; nothing here is lost
    // when the sum passes `SIZE_MAX`.
    @verify(V3)
    @panics(never)
    fn slot[T](d: ref(Deque[T]), i: usize) -> usize {
        let cap: usize = (deref(d)).cap;
        if (cap == cast(usize, 0)) {
            // No buffer, so no element to find (`len` is 0).
            return cast(usize, 0);
        }
        return (math::add_wrap_usize((deref(d)).head, i) & (cap - cast(usize, 1)));
    }

    // Make room for one more element: copy into a buffer twice the size
    // (4 when empty), front first, so `head` becomes 0. A deque holds at
    // most `isize::MAX` elements (its capacity, a power of two, at most
    // half of 2^N): growing past that is an allocation failure.
    @verify(V3)
    @panics(never)
    fn grow[T](d: mref(Deque[T])) -> void {
        let cap: usize = (deref(d)).cap;
        if ((deref(d)).len < cap) {
            return;
        }
        if (cap > ((~cast(usize, 0)) / cast(usize, 4))) {
            mem::capacity_overflow();
            return;
        }
        let new_cap: usize = cast(usize, 4);
        if (cap > cast(usize, 0)) {
            new_cap = (cap * cast(usize, 2));
        }
        let new_raw: rawm(u8) = mem::alloc_array(new_cap, sizeof(T));
        let dst: rawm(T) = cast(rawm(T), new_raw);
        let src: rawm(T) = (deref(d)).data;
        let n: usize = (deref(d)).len;
        let i: usize = cast(usize, 0);
        while (i < n) {
            let k: usize = slot(addr(deref(d)), i);
            mem::write_at(dst, i, mem::read_at(src, k));
            i = (i + cast(usize, 1));
        }
        mem::release_bytes(cast(rawm(u8), src));
        (deref(d)).data = dst;
        (deref(d)).head = cast(usize, 0);
        (deref(d)).cap = new_cap;
    }

    /// Add `x` at the back.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn push_back[T](d: mref(Deque[T]), x: T) -> void {
        grow(d);
        let n: usize = (deref(d)).len;
        if (n >= (deref(d)).cap) {
            // `grow` made room or stopped the program: not reached.
            mem::capacity_overflow();
            return;
        }
        let k: usize = slot(addr(deref(d)), n);
        mem::write_at((deref(d)).data, k, x);
        (deref(d)).len = (n + cast(usize, 1));
    }

    /// Add `x` at the front; it becomes element 0.
    // Proven when fastC is built (RFC 0033). `head - 1` wraps on purpose,
    // as in `slot`: it is taken modulo the power-of-two capacity, where
    // the wrapped value is exactly `(head - 1) % cap`.
    @verify(V3)
    @panics(never)
    pub fn push_front[T](d: mref(Deque[T]), x: T) -> void {
        grow(d);
        let n: usize = (deref(d)).len;
        let cap: usize = (deref(d)).cap;
        if (n >= cap) {
            // `grow` made room or stopped the program: not reached.
            mem::capacity_overflow();
            return;
        }
        let h: usize = (math::sub_wrap_usize((deref(d)).head, cast(usize, 1)) & (cap - cast(usize, 1)));
        mem::write_at((deref(d)).data, h, x);
        (deref(d)).head = h;
        (deref(d)).len = (n + cast(usize, 1));
    }

    /// Remove and return the back element, or `none` when empty.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn pop_back[T](d: mref(Deque[T])) -> opt(T) {
        let n: usize = (deref(d)).len;
        if (n == cast(usize, 0)) {
            return none(T);
        }
        let k: usize = slot(addr(deref(d)), (n - cast(usize, 1)));
        let buf: rawm(T) = (deref(d)).data;
        (deref(d)).len = (n - cast(usize, 1));
        return some(mem::read_at(buf, k));
    }

    /// Remove and return the front element, or `none` when empty.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn pop_front[T](d: mref(Deque[T])) -> opt(T) {
        let n: usize = (deref(d)).len;
        if (n == cast(usize, 0)) {
            return none(T);
        }
        let h: usize = (deref(d)).head;
        let buf: rawm(T) = (deref(d)).data;
        (deref(d)).head = slot(addr(deref(d)), cast(usize, 1));
        (deref(d)).len = (n - cast(usize, 1));
        return some(mem::read_at(buf, h));
    }

    /// Element `i`, counting from the front (0). `i` must be below
    /// `deque::len(d)`.
    @requires(i < (deref(d)).len)
    @verify(V3)
    @panics(never)
    pub fn get[T](d: ref(Deque[T]), i: usize) -> T {
        let k: usize = slot(d, i);
        return mem::read_at((deref(d)).data, k);
    }

    /// The front element without removing it, or `none` when empty.
    @verify(V3)
    @panics(never)
    pub fn front[T](d: ref(Deque[T])) -> opt(T) {
        if ((deref(d)).len == cast(usize, 0)) {
            return none(T);
        }
        return some(mem::read_at((deref(d)).data, (deref(d)).head));
    }

    /// The back element without removing it, or `none` when empty.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn back[T](d: ref(Deque[T])) -> opt(T) {
        let n: usize = (deref(d)).len;
        if (n == cast(usize, 0)) {
            return none(T);
        }
        let k: usize = slot(d, (n - cast(usize, 1)));
        return some(mem::read_at((deref(d)).data, k));
    }

    /// Remove every element. The buffer is kept for reuse.
    @verify(V3)
    @panics(never)
    pub fn clear[T](d: mref(Deque[T])) -> void {
        (deref(d)).len = cast(usize, 0);
        (deref(d)).head = cast(usize, 0);
    }

    /// Release every element with `f` (`str::dispose` for a
    /// `Deque[Str]`), then the buffer. Since 1.5 (#217).
    pub fn release_with[T](d: mref(Deque[T]), f: fn(mref(T)) -> void) -> void {
        let n: usize = (deref(d)).len;
        let buf: rawm(T) = (deref(d)).data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            let k: usize = slot(addr(deref(d)), i);
            unsafe {
                f(addrm(at(buf, k)));
            }
            i = (i + cast(usize, 1));
        }
        release(d);
    }

    /// Free the buffer, leaving the deque empty (since 1.5, #217): a
    /// later push allocates afresh and a second release frees nothing.
    @verify(V3)
    @panics(never)
    pub fn release[T](d: mref(Deque[T])) -> void {
        mem::release_bytes(cast(rawm(u8), (deref(d)).data));
        (deref(d)).data = cast(rawm(T), null(rawm(u8)));
        (deref(d)).head = cast(usize, 0);
        (deref(d)).len = cast(usize, 0);
        (deref(d)).cap = cast(usize, 0);
    }
}

// --- Str: owned byte string built on Vec[u8] (stage 1.1 slice 10) ---
//
// `Str` is a wrapper around `Vec[u8]`. We use a wrapper rather than a
// type alias because aliases aren't a thing in fastC v1, and because a
// nominal type lets future string methods stay separate from generic
// vec methods. The function names avoid collisions with `vec::*`
// (`make` / `dispose` / `byte_count`) because fastC v1 lacks `use X as
// Y`; once aliases land, these can rename back to `new` / `release` /
// `len` for ergonomics.

struct Str {
    data: Vec[u8],
}

/// Why `str::parse_i64` / `str::parse_u64` rejected their input (since
/// 1.5).
enum ParseIntError {
    // The input has no bytes.
    Empty,
    // A byte is not an ASCII digit (after an optional sign), or there are
    // no digits at all (`"-"`).
    InvalidDigit,
    // Every byte is a digit but the value is outside the type's range.
    Overflow,
}

// Keep the legacy djb2 digest for direct Hash callers. Map probes
// use hm_str_hash on the full byte sequence instead.

// `Clone` for `Str`: a new buffer with the same bytes (`str::clone_str`).
// `vec::get_clone` and `hashmap::lookup_clone` use it (since 1.5, #217).
impl Clone for Str {
    fn clone(self: ref(Self)) -> Self {
        return str::clone_str(self);
    }
}

impl Hash for Str {
    fn hash(self: ref(Self)) -> usize {
        let h: usize = cast(usize, 5381);
        let n: usize = (deref(self)).data.len;
        let buf: rawm(u8) = (deref(self)).data.data;
        let i: usize = cast(usize, 0);
        while (i < n) {
            unsafe {
                // djb2 step: h = (h * 33) + byte
                h = ((h * cast(usize, 33)) + cast(usize, at(buf, i)));
            }
            i = (i + cast(usize, 1));
        }
        return h;
    }
}

impl Eq for Str {
    fn eq(self: ref(Self), other: ref(Self)) -> bool {
        let na: usize = (deref(self)).data.len;
        let nb: usize = (deref(other)).data.len;
        if (na != nb) {
            return false;
        }
        let ba: rawm(u8) = (deref(self)).data.data;
        let bb: rawm(u8) = (deref(other)).data.data;
        let i: usize = cast(usize, 0);
        while (i < na) {
            unsafe {
                if (at(ba, i) != at(bb, i)) {
                    return false;
                }
            }
            i = (i + cast(usize, 1));
        }
        return true;
    }
}

mod str {
    use vec::new;
    use vec::with_capacity;
    use vec::push;
    use vec::get;
    use vec::len;
    use vec::is_empty;
    use vec::release;
    use io::put_char;

    /// Construct an empty Str. Equivalent to `vec::new(0u8)` wrapped; it
    /// allocates nothing until the first byte is pushed (#269).
    @verify(V3)
    @panics(never)
    pub fn make() -> Str {
        return Str { data: new(cast(u8, 0)) };
    }

    /// Pre-allocate `cap` bytes so subsequent pushes don't reallocate
    /// until exceeding that ceiling.
    @verify(V3)
    @panics(never)
    pub fn with_cap(cap: usize) -> Str {
        return Str { data: with_capacity(cast(u8, 0), cap) };
    }

    /// Append a single byte. Grows the backing vec when necessary.
    @verify(V3)
    @panics(never)
    pub fn push_byte(s: mref(Str), b: u8) -> void {
        push(addrm((deref(s)).data), b);
    }

    /// Like `with_cap`, but `err(..)` instead of a trap when the buffer
    /// can't be allocated. Since 1.6 (#295).
    @verify(V3)
    @panics(never)
    pub fn try_with_cap(cap: usize) -> res(Str, AllocError) {
        if let ok(v) = vec::try_with_capacity(cast(u8, 0), cap) {
            return ok(Str { data: v });
        } else err(e) {
            return err(e);
        }
    }

    /// Like `push_byte`, but `err(AllocError_OutOfMemory)`, with `s`
    /// unchanged, when growing it fails; `ok(new length)` otherwise.
    /// Since 1.6 (#295).
    @verify(V3)
    @panics(never)
    pub fn try_push_byte(s: mref(Str), b: u8) -> res(usize, AllocError) {
        return vec::try_push(addrm((deref(s)).data), b);
    }

    /// Append a byte to a `Str` that has room (`with_cap`): it never
    /// allocates; the precondition is checked on entry unless proven.
    /// Since 1.6 (#295).
    @requires((deref(s)).data.len < (deref(s)).data.cap)
    @alloc(none)
    @verify(V3)
    @panics(never)
    pub fn push_byte_within(s: mref(Str), b: u8) -> void {
        vec::push_within(addrm((deref(s)).data), b);
    }

    /// The bytes of `s` as a slice (RFC 0017, since 1.6), under the same
    /// rule as `vec::as_bytes`: only as a call's argument.
    pub fn as_bytes(s: mref(Str)) -> slice(u8) {
        return vec::view_u8((deref(s)).data.data, (deref(s)).data.len);
    }

    /// Byte length (not character count - Str is byte-oriented in v1).
    @alloc(none)
    @verify(V3)
    @panics(never)
    pub fn byte_count(s: ref(Str)) -> usize {
        return len(addr((deref(s)).data));
    }

    /// Read byte `i`. The index must be below the string's byte count.
    /// A call proves this bound or checks it on entry.
    @requires(i < s.len)
    @verify(V3)
    @panics(never)
    @alloc(none)
    pub fn byte_at(s: ref(Str), i: usize) -> u8 {
        return get(addr((deref(s)).data), i);
    }

    /// Read byte `i`, or `none` if the index is outside the string.
    @verify(V3)
    @panics(never)
    @alloc(none)
    pub fn get_byte(s: ref(Str), i: usize) -> opt(u8) {
        if (i >= byte_count(s)) {
            return none(u8);
        }
        let b: u8 = byte_at(s, i);
        return some(b);
    }

    /// True when the Str has zero bytes.
    @verify(V3)
    @panics(never)
    pub fn empty(s: ref(Str)) -> bool {
        return is_empty(addr((deref(s)).data));
    }

    /// Release the backing heap allocation. Mirrors `vec::release`.
    @verify(V3)
    @panics(never)
    pub fn dispose(s: mref(Str)) -> void {
        release(addrm((deref(s)).data));
    }

    /// Append every byte of a null-terminated C-style buffer to `s`.
    /// Like `from_cstr` but writes into an existing `Str` rather than
    /// allocating a fresh one — useful for building up a string with
    /// multiple literal fragments without intermediate allocations.
    // Trusted @terminates (#294): it reads up to the NUL that ends a C string.
    @terminates
    pub fn push_cstr(s: mref(Str), c: raw(u8)) -> void {
        mem::check_cstr(c);
        let i: usize = cast(usize, 0);
        let done: bool = false;
        while (!done) {
            unsafe {
                let b: u8 = at(c, i);
                if (b == cast(u8, 0)) {
                    done = true;
                } else {
                    push_byte(s, b);
                    i = (i + cast(usize, 1));
                }
            }
        }
    }

    extern "C" {
        unsafe fn fc_str_find_byte(data: rawm(u8), n: usize, start: usize, byte: u8) -> usize;
    }

    // The runtime searches the initialized prefix, returning its length
    // on a miss. Callers validate the offset before indexing.
    @alloc(none)
    fn scan_byte(s: ref(Str), start: usize, byte: u8) -> usize {
        unsafe {
            return fc_str_find_byte((deref(s)).data.data, (deref(s)).data.len, start, byte);
        }
    }

    /// Return the index of the first occurrence of `byte` in `s`, or
    /// `none(usize)` when not present. Linear scan. Useful for cheap
    /// tokenizers — split on a delimiter, find the next quote, etc.
    @verify(V3)
    @panics(never)
    pub fn byte_search(s: ref(Str), byte: u8) -> opt(usize) {
        let n: usize = byte_count(s);
        let i = scan_byte(s, 0, byte);
        if i < n {
            return some(i);
        }
        return none(usize);
    }

    /// Find the first occurrence of `needle` in `haystack`. Returns
    /// `some(index)` with the starting byte position, or `none(usize)`
    /// when the needle is absent. An empty needle returns
    /// `some(cast(usize, 0))` — every string contains the empty
    /// string at position 0.
    ///
    /// Check the endpoints and the most recent mismatch before scanning
    /// the interior. Uses constant space and O(haystack.len * needle.len)
    /// time in the worst case.
    // Trusted @terminates (#294): end advances to hn, j up to last.
    @terminates
    @verify(V3)
    @panics(never)
    pub fn find(haystack: ref(Str), needle: ref(Str)) -> opt(usize) {
        let hn: usize = byte_count(haystack);
        let nn: usize = byte_count(needle);
        if (nn == cast(usize, 0)) {
            return some(cast(usize, 0));
        }
        if (nn > hn) {
            return none(usize);
        }
        let first: u8 = byte_at(needle, 0);
        if nn == 1 {
            return byte_search(haystack, first);
        }
        let last: usize = nn - 1;
        let final_byte: u8 = byte_at(needle, last);
        let penultimate: u8 = byte_at(needle, last - 1);
        let end: usize = last;
        // On repetitive input, checking the byte that just failed can
        // avoid rescanning a long common prefix at every position.
        let probe: usize = last;
        let expected: u8 = final_byte;
        // Each end is in bounds. end >= last, so the start is valid
        // and every interior index is strictly below end.
        @invariant(end >= last)
        @invariant(probe <= last)
        while end < hn {
            let offset = last - probe;
            let pos = end - offset;
            if byte_at(haystack, pos) != expected {
                // Check the next candidate inline for dense delimiters.
                end += 1;
                if end >= hn {
                    return none(usize);
                }
                if byte_at(haystack, end - offset) != expected {
                    let found = scan_byte(haystack, end - offset, expected);
                    if (found < (end - offset)) || (found >= (hn - offset)) {
                        return none(usize);
                    }
                    end = found + offset;
                }
            }
            // Let a failed endpoint select the next scan too. Searching
            // for a common suffix can otherwise visit every occurrence
            // even when the prefix is rare.
            if byte_at(haystack, end) != final_byte {
                probe = last;
                expected = final_byte;
            } else if byte_at(haystack, end - last) != first {
                probe = 0;
                expected = first;
            } else {
                let i: usize = end - last;
                if byte_at(haystack, end - 1) != penultimate {
                    probe = last - 1;
                    expected = penultimate;
                    end += 1;
                    continue;
                }
                let j: usize = 1;
                @invariant(j <= last)
                while (j < last) && (byte_at(haystack, i + j) == byte_at(needle, j)) {
                    j += 1;
                }
                if j == last {
                    return some(i);
                }
                probe = j;
                expected = byte_at(needle, j);
            }
            end += 1;
        }
        return none(usize);
    }

    /// True when `haystack` contains `needle` somewhere. Thin
    /// wrapper around `find` that discards the position. Useful
    /// when you only care about membership.
    @verify(V3)
    @panics(never)
    pub fn contains_str(haystack: ref(Str), needle: ref(Str)) -> bool {
        let pos: opt(usize) = find(haystack, needle);
        let found: bool = false;
        if let some(_idx) = pos {
            found = true;
        }
        return found;
    }

    /// True when `haystack` ends with `needle`'s bytes. Empty needle
    /// returns true vacuously. Mirror of `starts_with` walking from
    /// the end.
    @verify(V3)
    @panics(never)
    pub fn ends_with(haystack: ref(Str), needle: ref(Str)) -> bool {
        let hn: usize = byte_count(haystack);
        let nn: usize = byte_count(needle);
        if (nn > hn) {
            return false;
        }
        let offset: usize = (hn - nn);
        let i: usize = cast(usize, 0);
        while (i < nn) {
            if (byte_at(haystack, offset + i) != byte_at(needle, i)) {
                return false;
            }
            i = (i + cast(usize, 1));
        }
        return true;
    }

    /// True when `haystack` begins with `needle`'s bytes. An empty
    /// needle returns true vacuously. Linear-time byte compare.
    @verify(V3)
    @panics(never)
    pub fn starts_with(haystack: ref(Str), needle: ref(Str)) -> bool {
        let hn: usize = byte_count(haystack);
        let nn: usize = byte_count(needle);
        if (nn > hn) {
            return false;
        }
        let i: usize = cast(usize, 0);
        while (i < nn) {
            if (byte_at(haystack, i) != byte_at(needle, i)) {
                return false;
            }
            i = (i + cast(usize, 1));
        }
        return true;
    }

    /// True for the four common ASCII whitespace bytes: space, tab,
    /// newline, carriage return. Helper for the trim family. Kept
    /// private to mod str — exposing a per-byte classification needs
    /// a fuller Unicode story than v1 has.
    @verify(V3)
    @panics(never)
    fn is_ws(b: u8) -> bool {
        if (b == cast(u8, 32)) {
            return true;
        }
        if (b == cast(u8, 9)) {
            return true;
        }
        if (b == cast(u8, 10)) {
            return true;
        }
        if (b == cast(u8, 13)) {
            return true;
        }
        return false;
    }

    // Trusted @terminates (#294): i moves up to n.
    @terminates
    @ensures(result <= s.len)
    @verify(V3)
    @panics(never)
    fn trim_begin(s: ref(Str)) -> usize {
        let n: usize = byte_count(s);
        let i: usize = cast(usize, 0);
        while (i < n) {
            if (!is_ws(byte_at(s, i))) { return i; }
            i = (i + cast(usize, 1));
        }
        return n;
    }

    // Trusted @terminates (#294): last moves down to start.
    @terminates
    @requires(start <= s.len)
    @ensures(start <= result)
    @ensures(result <= s.len)
    @verify(V3)
    @panics(never)
    fn trim_limit(s: ref(Str), start: usize) -> usize {
        let last: usize = byte_count(s);
        @invariant(last <= s.len)
        while (last > start) {
            let prev: usize = (last - cast(usize, 1));
            if (!is_ws(byte_at(s, prev))) { return last; }
            last = prev;
        }
        return start;
    }

    /// Return a fresh `Str` without leading spaces, tabs, LF or CR.
    @verify(V3)
    @panics(never)
    pub fn trim_start(s: ref(Str)) -> Str {
        let start: usize = trim_begin(s);
        return Str { data: vec::copy_range(addr((deref(s)).data), start, byte_count(s)) };
    }

    /// Return a fresh `Str` without trailing spaces, tabs, LF or CR.
    @verify(V3)
    @panics(never)
    pub fn trim_end(s: ref(Str)) -> Str {
        let end: usize = trim_limit(s, 0);
        return Str { data: vec::copy_range(addr((deref(s)).data), 0, end) };
    }

    /// Strip spaces, tabs, LF and CR from both ends and copy the retained
    /// bytes once. The caller owns the original and the result.
    @verify(V3)
    @panics(never)
    pub fn trim(s: ref(Str)) -> Str {
        let start: usize = trim_begin(s);
        let end: usize = trim_limit(s, start);
        return Str { data: vec::copy_range(addr((deref(s)).data), start, end) };
    }

    /// Deep-copy a `Str`: allocate a fresh byte buffer and bit-copy
    /// every byte. Source and result are fully independent — calling
    /// `dispose` on either does not affect the other. A future
    /// `impl Clone for Str` will route `s.clone()` through this same
    /// code path once mod-scoped impl blocks are fully wired through
    /// the desugar+mono pipeline.
    @ensures(result.data.len == s.len)
    @verify(V3)
    @panics(never)
    pub fn clone_str(s: ref(Str)) -> Str {
        return Str { data: vec::clone(addr((deref(s)).data)) };
    }

    /// Concatenate `a` and `b` into a fresh `Str`. Allocates exactly
    /// `a.len + b.len` bytes; the result is packed (no trailing
    /// slack). Source strings are unchanged. Named `concat_str` to
    /// avoid the same mono naming-collision the hashmap rename did:
    /// `vec::concat[T]` already owns the bare name in `generic_fns`.
    @ensures(result.data.len == (a.len + b.len))
    @verify(V3)
    @panics(never)
    pub fn concat_str(a: ref(Str), b: ref(Str)) -> Str {
        return Str { data: vec::concat(addr((deref(a)).data), addr((deref(b)).data)) };
    }

    /// Split a Str on newline (`\n` = 10) into a `Vec[Str]`. Thin
    /// wrapper around `split` with the most common delimiter. CR
    /// bytes are kept as part of the preceding line — a stricter
    /// CRLF-aware variant arrives once locale handling lands.
    @verify(V3)
    @panics(never)
    pub fn lines(s: ref(Str)) -> Vec[Str] {
        return split(s, cast(u8, 10));
    }

    /// Build a fresh `Str` that contains `s` repeated `count` times.
    /// Count zero yields an empty Str. Useful for building separators,
    /// padding, banners, etc.
    @verify(V3)
    @panics(never)
    pub fn repeat(s: ref(Str), count: usize) -> Str {
        let out: Str = make();
        let inner_n: usize = byte_count(s);
        if ((inner_n == cast(usize, 0)) || (count == cast(usize, 0))) {
            return out;
        }
        let limit: usize = ((~cast(usize, 0)) / cast(usize, 2));
        if (count > (limit / inner_n)) {
            mem::capacity_overflow();
            return out;
        }
        vec::reserve(addrm(out.data), count * inner_n);
        let i: usize = cast(usize, 0);
        while (i < count) {
            push_str(addrm(out), s);
            i = (i + cast(usize, 1));
        }
        return out;
    }

    // ASCII case mapping preserves the byte count. Initialize every slot
    // before publishing the packed vector, as in vec::from_slice.
    @ensures(result.len == (deref(s)).len)
    @verify(V3)
    @panics(never)
    fn upper_bytes(s: ref(Vec[u8])) -> Vec[u8] {
        let n: usize = (deref(s)).len;
        if n == 0 {
            return Vec { data: null(rawm(u8)), len: cast(usize, 0), cap: cast(usize, 0) };
        }
        let dst: rawm(u8) = mem::alloc_array(n, sizeof(u8));
        let i: usize = cast(usize, 0);
        while (i < n) {
            let b: u8 = get(s, i);
            if (b >= cast(u8, 97)) && (b <= cast(u8, 122)) {
                b = (b - cast(u8, 32));
            }
            mem::write_at(dst, i, b);
            i = (i + cast(usize, 1));
        }
        return Vec { data: dst, len: n, cap: n };
    }

    /// Return a fresh `Str` with every ASCII letter mapped to its
    /// uppercase form. Non-letter bytes pass through unchanged.
    /// Locale-agnostic; non-ASCII bytes are left untouched.
    @ensures(result.data.len == s.len)
    @verify(V3)
    @panics(never)
    pub fn to_upper(s: ref(Str)) -> Str {
        return Str { data: upper_bytes(addr((deref(s)).data)) };
    }

    /// Split `s` into byte-equal-delimited segments. Each segment is a
    /// fresh `Str` allocation; the returned `Vec[Str]` and every
    /// element must be released independently. Empty segments are
    /// preserved — `"a,,b"` split on `,` yields three strings.
    /// Always returns at least one element (possibly the empty Str
    /// when input is empty or starts with delim).
    @verify(V3)
    @panics(never)
    pub fn split(s: ref(Str), delim: u8) -> Vec[Str] {
        // `make()` allocates nothing, so the seed leaks nothing (#269).
        let result: Vec[Str] = new(make());
        let n: usize = byte_count(s);
        let start: usize = cast(usize, 0);
        let i: usize = cast(usize, 0);
        @invariant(start <= i)
        @invariant(i <= n)
        while (i < n) {
            if (byte_at(s, i) == delim) {
                let seg: Str = Str { data: vec::copy_range(addr((deref(s)).data), start, i) };
                push(addrm(result), seg);
                start = (i + cast(usize, 1));
            }
            i = (i + cast(usize, 1));
        }
        // Trailing segment after the last delimiter (or the whole
        // input if no delimiter was found).
        let tail: Str = Str { data: vec::copy_range(addr((deref(s)).data), start, n) };
        push(addrm(result), tail);
        return result;
    }

    /// Build a `Str` by walking a null-terminated C-style buffer and
    /// pushing every byte until the terminator. Useful for bridging
    /// `cstr("...")` literals (and FFI `const char*` returns) into the
    /// owned-byte world. The terminating nul is *not* copied into the
    /// `Str`. Caller-supplied length: walks until a zero byte, so a
    /// non-null-terminated input is UB in v1.
    // Trusted @terminates (#294): it reads up to the NUL that ends a C string.
    @terminates
    pub fn from_cstr(c: raw(u8)) -> Str {
        mem::check_cstr(c);
        let s: Str = make();
        let i: usize = cast(usize, 0);
        let done: bool = false;
        while (!done) {
            unsafe {
                let b: u8 = at(c, i);
                if (b == cast(u8, 0)) {
                    done = true;
                } else {
                    push_byte(addrm(s), b);
                    i = (i + cast(usize, 1));
                }
            }
        }
        return s;
    }

    /// Write every byte of `s` to stdout, including embedded NUL bytes,
    /// followed by one newline.
    @verify(V3)
    @panics(never)
    pub fn write_line(s: ref(Str)) -> void {
        io::print_str(s);
        put_char(cast(i32, 10));
    }

    /// Byte-wise equality. Two strings are equal when they have the
    /// same length and every byte matches in order. O(n) compare —
    /// no early hash check yet because str doesn't memoize a hash.
    @verify(V3)
    @panics(never)
    pub fn eq(a: ref(Str), b: ref(Str)) -> bool {
        let na: usize = byte_count(a);
        let nb: usize = byte_count(b);
        if (na != nb) {
            return false;
        }
        let i: usize = cast(usize, 0);
        while (i < na) {
            if (byte_at(a, i) != byte_at(b, i)) {
                return false;
            }
            i = (i + cast(usize, 1));
        }
        return true;
    }

    // --- Building strings: append text and integers (since 1.5) ---
    //
    // Explicit pushes instead of format strings: each call appends to an
    // existing `Str`, so a line is built in order with no varargs and no
    // format language to get wrong. The destination is exclusively
    // borrowed; use a separate source string.

    /// Append every byte of `src` to `s`. Since 1.5.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn push_str(s: mref(Str), src: ref(Str)) -> void {
        vec::extend(addrm((deref(s)).data), addr((deref(src)).data));
    }

    /// Append the bytes of a slice (for example `bytes("...")`, which,
    /// unlike `cstr`, may contain NUL bytes). Since 1.5.
    // Reserve once and publish the new length after the copy, as in
    // push_str. The exclusive destination cannot alias the input slice.
    @verify(V3)
    @panics(never)
    pub fn push_bytes(s: mref(Str), b: slice(u8)) -> void {
        vec::reserve(addrm((deref(s)).data), b.len);
        let base: usize = (deref(s)).data.len;
        if (b.len > ((~cast(usize, 0)) - base)) {
            mem::capacity_overflow();
            return;
        }
        let to: rawm(u8) = (deref(s)).data.data;
        let i: usize = cast(usize, 0);
        while (i < b.len) {
            mem::write_at(to, (base + i), at(b, i));
            i = (i + cast(usize, 1));
        }
        (deref(s)).data.len = (base + b.len);
    }

    /// Like `push_str`, but `err(..)`, with `s` unchanged, when growing
    /// it fails; `ok(new length)` otherwise. Since 1.6 (#295).
    @verify(V3)
    @panics(never)
    pub fn try_push_str(s: mref(Str), src: ref(Str)) -> res(usize, AllocError) {
        let n: usize = (deref(src)).data.len;
        if let err(e) = vec::try_reserve(addrm((deref(s)).data), n) {
            return err(e);
        }
        push_str(s, src);
        return ok((deref(s)).data.len);
    }

    /// Like `push_bytes`, but `err(..)`, with `s` unchanged, when growing
    /// it fails; `ok(new length)` otherwise. Since 1.6 (#295).
    @verify(V3)
    @panics(never)
    pub fn try_push_bytes(s: mref(Str), b: slice(u8)) -> res(usize, AllocError) {
        if let err(e) = vec::try_reserve(addrm((deref(s)).data), b.len) {
            return err(e);
        }
        push_bytes(s, b);
        return ok((deref(s)).data.len);
    }

    /// A new `Str` holding the bytes of `b`. Since 1.5.
    @ensures(result.data.len == b.len)
    @verify(V3)
    @panics(never)
    pub fn from_bytes(b: slice(u8)) -> Str {
        return Str { data: vec::from_slice(b) };
    }

    /// Append `n` in base 10: digits only, no leading zeros, `0` for
    /// zero. `push_u64(s, 18446744073709551615)` appends all 20 digits.
    /// Since 1.5.
    // Trusted @terminates (#294): scan shrinks by 10000 and the write
    // cursor moves back by two bytes per iteration.
    // Proven when fastC is built (RFC 0033).
    @terminates
    @verify(V3)
    @panics(never)
    pub fn push_u64(s: mref(Str), n: u64) -> void {
        // A u64 has at most five groups of four digits.
        let scan = n;
        let count: usize = 1;
        @invariant(count <= 17)
        while (scan >= 10000) && (count <= 13) {
            scan = scan / 10000;
            count += 4;
        }
        if scan >= 1000 {
            count += 3;
        } else if scan >= 100 {
            count += 2;
        } else if scan >= 10 {
            count += 1;
        }
        vec::reserve(addrm((deref(s)).data), count);
        let base = (deref(s)).data.len;
        if count > ((~cast(usize, 0)) - base) {
            mem::capacity_overflow();
            return;
        }
        let buf: rawm(u8) = (deref(s)).data.data;
        let end = base + count;
        let pos = end;
        let rest = n;
        @invariant(pos >= base)
        while (pos - base) >= 2 {
            let pair = cast(u8, rest % 100);
            rest = rest / 100;
            pos -= 1;
            mem::write_at(buf, pos, cast(u8, 48) + (pair % 10));
            pos -= 1;
            mem::write_at(buf, pos, cast(u8, 48) + (pair / 10));
        }
        if pos > base {
            mem::write_at(buf, base, cast(u8, 48) + cast(u8, rest % 10));
        }
        (deref(s)).data.len = end;
    }

    /// Append `n` in base 10 with a leading `-` when negative. Exact for
    /// the whole range, `i64` minimum included
    /// (`-9223372036854775808`). Since 1.5.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn push_i64(s: mref(Str), n: i64) -> void {
        if (n < cast(i64, 0)) {
            push_byte(s, cast(u8, 45));   // '-'
            // |n| as `-(n + 1) + 1`, exact for every negative n, the
            // minimum included, where negating n itself would overflow.
            push_u64(s, (cast(u64, (-(n + cast(i64, 1)))) + cast(u64, 1)));
        } else {
            push_u64(s, cast(u64, n));
        }
    }

    /// Append `n` in lower-case hexadecimal, no `0x` prefix, padded with
    /// `0` to at least `min_width` digits (`push_hex_u64(s, 255, 4)`
    /// appends `00ff`; a `min_width` of 0 or 1 gives the shortest form).
    /// Since 1.5.
    // Trusted @terminates (#294): both output loops count down.
    // Proven when fastC is built (RFC 0033).
    @terminates
    @verify(V3)
    @panics(never)
    pub fn push_hex_u64(s: mref(Str), n: u64, min_width: usize) -> void {
        // A field of at least 16 bytes fits every u64 without a scan.
        let count: usize = min_width;
        if count < 16 {
            // Count significant nibbles in groups of eight, four, two
            // and one, including one digit for zero.
            let scan: u64 = n;
            let digits: usize = 1;
            if scan >= cast(u64, 4294967296) {
                digits += 8;
                scan = scan / cast(u64, 4294967296);
            }
            if scan >= cast(u64, 65536) {
                digits += 4;
                scan = scan / cast(u64, 65536);
            }
            if scan >= cast(u64, 256) {
                digits += 2;
                scan = scan / cast(u64, 256);
            }
            if scan >= cast(u64, 16) {
                digits += 1;
            }
            if digits > count {
                count = digits;
            }
        }
        vec::reserve(addrm((deref(s)).data), count);
        let base: usize = (deref(s)).data.len;
        if count > ((~cast(usize, 0)) - base) {
            mem::capacity_overflow();
            return;
        }
        let buf: rawm(u8) = (deref(s)).data.data;
        let end: usize = base + count;
        let pos: usize = end;
        let rest: u64 = n;
        while (pos > base) && (rest > 0) {
            pos -= 1;
            let nib: usize = cast(usize, (rest % cast(u64, 16)));
            mem::write_at(buf, pos, at(bytes("0123456789abcdef"), nib));
            rest = (rest / cast(u64, 16));
        }
        // Includes the single zero digit when both arguments are zero.
        while pos > base {
            pos -= 1;
            mem::write_at(buf, pos, cast(u8, 48));
        }
        (deref(s)).data.len = end;
    }

    /// Append `src` padded with `fill` bytes to at least `width` bytes:
    /// on the left when `right_align` is true (numbers in a column), on
    /// the right otherwise. A `src` already `width` bytes or longer is
    /// appended whole, never cut. Widths count bytes, not characters.
    /// Since 1.5.
    // Proven when fastC is built (RFC 0033).
    @verify(V3)
    @panics(never)
    pub fn push_padded(s: mref(Str), src: ref(Str), width: usize, fill: u8, right_align: bool) -> void {
        let n: usize = (deref(src)).data.len;
        let pad: usize = cast(usize, 0);
        if (n < width) {
            pad = (width - n);
        }
        let count: usize = n + pad;
        vec::reserve(addrm((deref(s)).data), count);
        let base: usize = (deref(s)).data.len;
        if count > ((~cast(usize, 0)) - base) {
            mem::capacity_overflow();
            return;
        }
        // Capture both buffers after growth. The original prefix stays
        // intact even when the source and destination are the same Str.
        let from: rawm(u8) = (deref(src)).data.data;
        let to: rawm(u8) = (deref(s)).data.data;
        let text: usize = base;
        let padding: usize = base + n;
        if right_align {
            text = base + pad;
            padding = base;
        }
        let i: usize = cast(usize, 0);
        while i < pad {
            mem::write_at(to, padding + i, fill);
            i += 1;
        }
        let j: usize = cast(usize, 0);
        while j < n {
            mem::write_at(to, text + j, mem::read_at(from, j));
            j += 1;
        }
        (deref(s)).data.len = base + count;
    }

    /// A new `Str` holding `n` in base 10 (`push_i64` into an empty
    /// string). Since 1.5.
    @verify(V3)
    @panics(never)
    pub fn from_i64(n: i64) -> Str {
        let out: Str = with_cap(cast(usize, 20));
        push_i64(addrm(out), n);
        return out;
    }

    // --- Parsing integers (since 1.5) ---
    //
    // The whole string must be the number: an optional sign, then one or
    // more ASCII digits, nothing else (no spaces, `_`, `0x` or trailing
    // text). Leading zeros are allowed. When a string both has a bad byte
    // and is out of range, the error is `InvalidDigit`.

    /// Parse a base-10 `i64`: optional `+` or `-`, then digits. Accepts
    /// exactly the range `-9223372036854775808` to `9223372036854775807`;
    /// outside it the result is `err(ParseIntError_Overflow)`. Since 1.5.
    @ensures((s.len > cast(usize, 0)) || is_err(result))
    @verify(V3)
    @panics(never)
    pub fn parse_i64(s: ref(Str)) -> res(i64, ParseIntError) {
        let n: usize = byte_count(s);
        if (n == cast(usize, 0)) {
            return err(ParseIntError_Empty);
        }
        let i: usize = cast(usize, 0);
        let negative: bool = false;
        let first = byte_at(s, 0);
        if ((first == cast(u8, 45)) || (first == cast(u8, 43))) {
            negative = (first == cast(u8, 45));
            i = cast(usize, 1);
        }
        if (i == n) {
            return err(ParseIntError_InvalidDigit);
        }
        // Accumulate the negated value: the negative range is one wider,
        // so the minimum parses, and a step that would leave the range
        // is caught before it overflows.
        let min: i64 = (cast(i64, -9223372036854775807) - cast(i64, 1));
        let acc: i64 = cast(i64, 0);
        let overflow: bool = false;
        @invariant(acc <= 0)
        while (i < n) {
            let b = byte_at(s, i);
            if ((b < cast(u8, 48)) || (b > cast(u8, 57))) {
                return err(ParseIntError_InvalidDigit);
            }
            let d: i64 = cast(i64, (b - cast(u8, 48)));
            if (!overflow) {
                // Compare with the quotient and last digit of |i64::MIN|.
                if (acc < -922337203685477580) || ((acc == -922337203685477580) && (d > 8)) {
                    overflow = true;
                } else {
                    acc = ((acc * cast(i64, 10)) - d);
                }
            }
            i = (i + cast(usize, 1));
        }
        if (overflow) {
            return err(ParseIntError_Overflow);
        }
        if (negative) {
            return ok(acc);
        }
        if (acc == min) {
            return err(ParseIntError_Overflow);
        }
        return ok((cast(i64, 0) - acc));
    }

    /// Parse a base-10 `u64`: optional `+`, then digits (a `-` is
    /// `InvalidDigit`, even in `"-0"`). Accepts `0` to
    /// `18446744073709551615`. Since 1.5.
    @ensures((s.len > cast(usize, 0)) || is_err(result))
    @verify(V3)
    @panics(never)
    pub fn parse_u64(s: ref(Str)) -> res(u64, ParseIntError) {
        let n: usize = byte_count(s);
        if (n == cast(usize, 0)) {
            return err(ParseIntError_Empty);
        }
        let i: usize = cast(usize, 0);
        let first = byte_at(s, 0);
        if (first == cast(u8, 43)) {
            i = cast(usize, 1);
        }
        if (i == n) {
            return err(ParseIntError_InvalidDigit);
        }
        let cutoff: u64 = cast(u64, 1844674407370955161);
        let acc: u64 = cast(u64, 0);
        let overflow: bool = false;
        while (i < n) {
            let b = byte_at(s, i);
            if ((b < cast(u8, 48)) || (b > cast(u8, 57))) {
                return err(ParseIntError_InvalidDigit);
            }
            let d: u64 = cast(u64, (b - cast(u8, 48)));
            if (!overflow) {
                if (acc > cutoff) || ((acc == cutoff) && (d > 5)) {
                    overflow = true;
                } else {
                    acc = ((acc * cast(u64, 10)) + d);
                }
            }
            i = (i + cast(usize, 1));
        }
        if (overflow) {
            return err(ParseIntError_Overflow);
        }
        return ok(acc);
    }

    /// A short message for `e`, as a C string. Since 1.5.
    @verify(V3)
    @panics(never)
    pub fn parse_error_message(e: ParseIntError) -> raw(u8) {
        if (e == ParseIntError_Empty) {
            return cstr("cannot parse integer from empty string");
        }
        if (e == ParseIntError_InvalidDigit) {
            return cstr("invalid digit found in string");
        }
        return cstr("number too large or too small to fit in target type");
    }
}

// --- Unicode text: code points, UTF-8, UTF-16 / WTF-16, one-byte strings
// (since 1.6, RFC 0021, #323) ---
//
// `unicode::CodePoint` is a scalar value; `utf8::` and `utf16::` decode
// and encode at an index of a slice. Every function marked `@verify(V3)`
// here is proven at V3, `@panics(never)` included, from this source when
// fastC is built (`tests/text_codecs.rs`), and compiled without its
// safety and contract checks (its `@requires` stay checked on entry,
// since a caller may not prove them). `unicode::Str16` (WTF-16) and
// `unicode::Latin1` (one byte per character) are owned strings on `Vec`,
// with conversions to and from `Str` (UTF-8) in `str16::` and `latin1::`.
mod unicode {
    /// A Unicode scalar value: a code point (at most `0x10FFFF`) that is not
    /// a surrogate (`0xD800` to `0xDFFF`). Every character of well-formed
    /// UTF-8, UTF-16 or UTF-32 text is one.
    pub type CodePoint = u32 where (self <= 1114111) && ((self < 55296) || (self > 57343));

    /// The last code point, `0x10FFFF`.
    pub const MAX: u32 = 1114111;

    /// U+FFFD REPLACEMENT CHARACTER, what a lossy decoder writes for bytes
    /// or units that are not well-formed.
    pub const REPLACEMENT: u32 = 65533;

    /// A 16-bit string: a sequence of UTF-16 code units, as JavaScript
    /// strings and the DOM hold text. It may hold lone surrogates (WTF-16);
    /// `str16::is_well_formed` says whether it is UTF-16. Made and changed
    /// through `str16::` functions.
    pub struct Str16 {
        data: Vec[u16],
    }

    /// A one-byte string: each byte is one code point, U+0000 to U+00FF
    /// (Latin-1), the compact form engines keep for text that fits. Made and
    /// changed through `latin1::` functions.
    pub struct Latin1 {
        data: Vec[u8],
    }

    /// Is `c` a code point (at most `0x10FFFF`)?
    @verify(V3)
    @panics(never)
    @ensures(result == (c <= 1114111))
    pub fn is_code_point(c: u32) -> bool {
        return c <= 1114111;
    }

    /// Is `c` a surrogate code point (`0xD800` to `0xDFFF`)?
    @verify(V3)
    @panics(never)
    @ensures(result == ((c >= 55296) && (c <= 57343)))
    pub fn is_surrogate(c: u32) -> bool {
        return (c >= 55296) && (c <= 57343);
    }

    /// Can `c` be a character of a one-byte (`Latin1`) string, U+0000 to
    /// U+00FF?
    @verify(V3)
    @panics(never)
    @ensures(result == (c <= 255))
    pub fn is_latin1(c: u32) -> bool {
        return c <= 255;
    }

    /// Is `c` a Unicode scalar value, a `CodePoint`?
    @verify(V3)
    @panics(never)
    @ensures(result == ((c <= 1114111) && ((c < 55296) || (c > 57343))))
    pub fn is_scalar(c: u32) -> bool {
        return (c <= 1114111) && ((c < 55296) || (c > 57343));
    }
}

mod utf8 {
    use unicode::CodePoint;

    /// Not a code point (`0x110000`): what `decode_at` returns where the
    /// bytes are not well-formed UTF-8.
    pub const INVALID: u32 = 1114112;

    /// The number of bytes UTF-8 encodes `cp` in: 1 to 4.
    @verify(V3)
    @panics(never)
    @ensures((result >= 1) && (result <= 4))
    @ensures((result == 1) == (cp < 128))
    @ensures((result == 2) == ((cp >= 128) && (cp < 2048)))
    @ensures((result == 3) == ((cp >= 2048) && (cp < 65536)))
    @ensures((result == 4) == (cp >= 65536))
    pub fn len_of(cp: CodePoint) -> usize {
        if cp < 128 {
            return 1;
        }
        if cp < 2048 {
            return 2;
        }
        if cp < 65536 {
            return 3;
        }
        return 4;
    }

    /// The code point of the well-formed UTF-8 sequence that starts at
    /// `s[i]`, or `INVALID` when the bytes there are not one (a stray
    /// continuation byte, an overlong form, a surrogate, a value past
    /// `0x10FFFF`, or a sequence cut short by the end of `s`). Follows the
    /// Unicode Standard's table of well-formed byte sequences (Table 3-7).
    @verify(V3)
    @panics(never)
    @requires(i < s.len)
    @ensures((result == 1114112) || ((result <= 1114111) && ((result < 55296) || (result > 57343))))
    @ensures((at(s, i) >= 128) || (result == cast(u32, at(s, i))))
    pub fn decode_at(s: slice(u8), i: usize) -> u32 {
        let b0 = at(s, i);
        if b0 < 128 {
            return cast(u32, b0);
        }
        let avail = s.len - i;
        // The sequence's length by its first byte, and the range of its
        // second byte (Table 3-7).
        let need: usize = 0;
        let lo: u8 = 128;
        let hi: u8 = 191;
        if (b0 >= 194) && (b0 <= 223) {
            need = 2;
        } else if (b0 >= 224) && (b0 <= 239) {
            need = 3;
            if b0 == 224 {
                lo = 160;
            }
            if b0 == 237 {
                hi = 159;
            }
        } else if (b0 >= 240) && (b0 <= 244) {
            need = 4;
            if b0 == 240 {
                lo = 144;
            }
            if b0 == 244 {
                hi = 143;
            }
        }
        if (need == 0) || (avail < need) {
            return INVALID;
        }
        let b1 = at(s, i + 1);
        if (b1 < lo) || (b1 > hi) {
            return INVALID;
        }
        let cp: u32 = cast(u32, b1 & 63);
        if need == 2 {
            cp = (cast(u32, b0 & 31) << 6) | cp;
        } else {
            let b2 = at(s, i + 2);
            if (b2 < 128) || (b2 > 191) {
                return INVALID;
            }
            cp = (cp << 6) | cast(u32, b2 & 63);
            if need == 3 {
                cp = (cast(u32, b0 & 15) << 12) | cp;
            } else {
                let b3 = at(s, i + 3);
                if (b3 < 128) || (b3 > 191) {
                    return INVALID;
                }
                cp = (cp << 6) | cast(u32, b3 & 63);
                cp = (cast(u32, b0 & 7) << 18) | cp;
            }
        }
        // The byte ranges above already exclude these; the test makes the
        // result's range evident to the verifier.
        if (cp > 1114111) || ((cp >= 55296) && (cp <= 57343)) {
            return INVALID;
        }
        return cp;
    }

    /// How many bytes from `s[i]` one step of decoding consumes: the
    /// length of the well-formed sequence there (1 to 4), or else of its
    /// longest well-formed prefix (the "maximal subpart", at least 1),
    /// which one U+FFFD replaces in lossy decoding (the Unicode Standard's
    /// recommended practice, U+FFFD substitution of maximal subparts).
    @verify(V3)
    @panics(never)
    @requires(i < s.len)
    @ensures((result >= 1) && (result <= 4))
    @ensures(result <= (s.len - i))
    @ensures((at(s, i) >= 128) || (result == 1))
    pub fn len_at(s: slice(u8), i: usize) -> usize {
        let b0 = at(s, i);
        if b0 < 128 {
            return 1;
        }
        let avail = s.len - i;
        let need: usize = 0;
        let lo: u8 = 128;
        let hi: u8 = 191;
        if (b0 >= 194) && (b0 <= 223) {
            need = 2;
        } else if (b0 >= 224) && (b0 <= 239) {
            need = 3;
            if b0 == 224 {
                lo = 160;
            }
            if b0 == 237 {
                hi = 159;
            }
        } else if (b0 >= 240) && (b0 <= 244) {
            need = 4;
            if b0 == 240 {
                lo = 144;
            }
            if b0 == 244 {
                hi = 143;
            }
        }
        if (need == 0) || (avail < 2) {
            return 1;
        }
        let b1 = at(s, i + 1);
        if (b1 < lo) || (b1 > hi) {
            return 1;
        }
        if (need == 2) || (avail < 3) {
            return 2;
        }
        let b2 = at(s, i + 2);
        if (b2 < 128) || (b2 > 191) {
            return 2;
        }
        if (need == 3) || (avail < 4) {
            return 3;
        }
        let b3 = at(s, i + 3);
        if (b3 < 128) || (b3 > 191) {
            return 3;
        }
        return 4;
    }

    /// Write the UTF-8 encoding of `cp` into `out` from `out[i]`, and
    /// return how many bytes it took (1 to 4); 0, writing nothing, when
    /// they don't fit before the end of `out`.
    @verify(V3)
    @panics(never)
    @requires(i <= out.len)
    @ensures(result <= 4)
    @ensures((result == 0) || (result <= (out.len - i)))
    @ensures((result != 1) || (at(out, i) == cast(u8, cp)))
    @ensures((result != 2) || ((at(out, i) == cast(u8, cast(u32, 192) | (cp >> cast(u32, 6)))) && (at(out, i + cast(usize, 1)) == cast(u8, cast(u32, 128) | (cp & cast(u32, 63))))))
    pub fn encode_into(cp: CodePoint, out: slice(u8), i: usize) -> usize {
        let room = out.len - i;
        if cp < 128 {
            if room < 1 {
                return 0;
            }
            at(out, i) = cast(u8, cp);
            return 1;
        }
        if cp < 2048 {
            if room < 2 {
                return 0;
            }
            at(out, i) = cast(u8, 192 | (cp >> 6));
            at(out, i + 1) = cast(u8, 128 | (cp & 63));
            return 2;
        }
        if cp < 65536 {
            if room < 3 {
                return 0;
            }
            at(out, i) = cast(u8, 224 | (cp >> 12));
            at(out, i + 1) = cast(u8, 128 | ((cp >> 6) & 63));
            at(out, i + 2) = cast(u8, 128 | (cp & 63));
            return 3;
        }
        if room < 4 {
            return 0;
        }
        at(out, i) = cast(u8, 240 | (cp >> 18));
        at(out, i + 1) = cast(u8, 128 | ((cp >> 12) & 63));
        at(out, i + 2) = cast(u8, 128 | ((cp >> 6) & 63));
        at(out, i + 3) = cast(u8, 128 | (cp & 63));
        return 4;
    }

    /// Append the UTF-8 encoding of `cp` to `out` (1 to 4 bytes).
    pub fn push(out: mref(Vec[u8]), cp: CodePoint) {
        if cp < 128 {
            vec::push(out, cast(u8, cp));
            return;
        }
        if cp < 2048 {
            vec::push(out, cast(u8, 192 | (cp >> 6)));
        } else {
            if cp < 65536 {
                vec::push(out, cast(u8, 224 | (cp >> 12)));
            } else {
                vec::push(out, cast(u8, 240 | (cp >> 18)));
                vec::push(out, cast(u8, 128 | ((cp >> 12) & 63)));
            }
            vec::push(out, cast(u8, 128 | ((cp >> 6) & 63)));
        }
        vec::push(out, cast(u8, 128 | (cp & 63)));
    }

    /// Is all of `s` well-formed UTF-8?
    @verify(V3)
    @panics(never)
    pub fn is_valid(s: slice(u8)) -> bool {
        let i: usize = 0;
        @invariant(i <= s.len)
        while i < s.len {
            if decode_at(s, i) == INVALID {
                return false;
            }
            i = i + len_at(s, i);
        }
        return true;
    }

    /// The number of code points of `s` decoded lossily: each well-formed
    /// sequence, and each maximal subpart of an ill-formed one, counts once.
    @verify(V3)
    @panics(never)
    @ensures(result <= s.len)
    pub fn count(s: slice(u8)) -> usize {
        let i: usize = 0;
        let n: usize = 0;
        @invariant(i <= s.len)
        @invariant(n <= i)
        while i < s.len {
            i = i + len_at(s, i);
            n = n + 1;
        }
        return n;
    }
}

mod utf16 {
    /// The number of UTF-16 code units `cp` takes: 2 above `0xFFFF`, else
    /// 1. A surrogate code point (WTF-16) takes one unit, itself.
    @verify(V3)
    @panics(never)
    @requires(cp <= 1114111)
    @ensures((result == 1) || (result == 2))
    @ensures((result == 2) == (cp > 65535))
    pub fn len_of(cp: u32) -> usize {
        if cp > 65535 {
            return 2;
        }
        return 1;
    }

    /// Is `u` a high (leading) surrogate, `0xD800` to `0xDBFF`?
    @verify(V3)
    @panics(never)
    @ensures(result == ((u >= 55296) && (u <= 56319)))
    pub fn is_high(u: u16) -> bool {
        return (u >= 55296) && (u <= 56319);
    }

    /// Is `u` a low (trailing) surrogate, `0xDC00` to `0xDFFF`?
    @verify(V3)
    @panics(never)
    @ensures(result == ((u >= 56320) && (u <= 57343)))
    pub fn is_low(u: u16) -> bool {
        return (u >= 56320) && (u <= 57343);
    }

    /// The code point at `s[i]`, read as WTF-16: a high surrogate followed
    /// by a low one is the supplementary code point they encode; any other
    /// unit, a lone surrogate included, is its own value. So every
    /// sequence of `u16`s decodes, and encoding the result again gives the
    /// same units back.
    @verify(V3)
    @panics(never)
    @requires(i < s.len)
    @ensures(result <= 1114111)
    @ensures((result > 65535) || (result == cast(u32, at(s, i))))
    pub fn decode_at(s: slice(u16), i: usize) -> u32 {
        let u = at(s, i);
        if (u >= 55296) && (u <= 56319) && ((s.len - i) >= 2) {
            let v = at(s, i + 1);
            if (v >= 56320) && (v <= 57343) {
                return 65536 + ((cast(u32, u - 55296) << 10) | cast(u32, v - 56320));
            }
        }
        return cast(u32, u);
    }

    /// How many units from `s[i]` `decode_at` read: 2 for a surrogate
    /// pair, else 1.
    @verify(V3)
    @panics(never)
    @requires(i < s.len)
    @ensures((result == 1) || (result == 2))
    @ensures(result <= (s.len - i))
    pub fn len_at(s: slice(u16), i: usize) -> usize {
        let u = at(s, i);
        if (u >= 55296) && (u <= 56319) && ((s.len - i) >= 2) {
            let v = at(s, i + 1);
            if (v >= 56320) && (v <= 57343) {
                return 2;
            }
        }
        return 1;
    }

    /// Write the WTF-16 encoding of `cp` (any code point, a surrogate
    /// written as itself) into `out` from `out[i]`; how many units it took
    /// (1 or 2), or 0, writing nothing, when they don't fit.
    @verify(V3)
    @panics(never)
    @requires(cp <= 1114111)
    @requires(i <= out.len)
    @ensures(result <= 2)
    @ensures((result == 0) || (result <= (out.len - i)))
    @ensures((result != 1) || (at(out, i) == cast(u16, cp)))
    pub fn encode_into(cp: u32, out: slice(u16), i: usize) -> usize {
        let room = out.len - i;
        if cp <= 65535 {
            if room < 1 {
                return 0;
            }
            at(out, i) = cast(u16, cp);
            return 1;
        }
        if room < 2 {
            return 0;
        }
        let c = cp - 65536;
        at(out, i) = cast(u16, 55296 | (c >> 10));
        at(out, i + 1) = cast(u16, 56320 | (c & 1023));
        return 2;
    }

    /// Append the WTF-16 encoding of `cp` to `out` (1 or 2 units; a
    /// surrogate code point is written as itself).
    @requires(cp <= 1114111)
    pub fn push(out: mref(Vec[u16]), cp: u32) {
        if cp <= 65535 {
            vec::push(out, cast(u16, cp));
            return;
        }
        let c = cp - 65536;
        vec::push(out, cast(u16, 55296 | (c >> 10)));
        vec::push(out, cast(u16, 56320 | (c & 1023)));
    }

    /// Is `s` well-formed UTF-16: no lone surrogate?
    @verify(V3)
    @panics(never)
    pub fn is_well_formed(s: slice(u16)) -> bool {
        let i: usize = 0;
        @invariant(i <= s.len)
        while i < s.len {
            let n = len_at(s, i);
            if (n == 1) && (at(s, i) >= 55296) && (at(s, i) <= 57343) {
                return false;
            }
            i = i + n;
        }
        return true;
    }
}

mod str16 {
    use unicode::{CodePoint, Str16};

    // A slice over `s`'s units or bytes, for the codecs: made inside one
    // function, while nothing changes the buffer, and never returned to a
    // caller (a slice can be written through).
    fn units(s: ref(Str16)) -> slice(u16) {
        unsafe {
            return fc_text_view_u16((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    fn str_bytes(s: ref(Str)) -> slice(u8) {
        unsafe {
            return fc_text_view_u8((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    extern "C" {
        unsafe fn fc_text_view_u8(data: rawm(u8), len: usize) -> slice(u8);
        unsafe fn fc_text_view_u16(data: rawm(u16), len: usize) -> slice(u16);
    }

    /// An empty 16-bit string.
    pub fn make() -> Str16 {
        return Str16 { data: vec::new(cast(u16, 0)) };
    }

    /// Release the buffer.
    pub fn dispose(s: mref(Str16)) {
        vec::release(addrm((deref(s)).data));
    }

    /// The number of code units.
    // A `Vec`'s length (see `vec::len`): at most `isize::MAX`.
    @ensures(result <= ((~cast(usize, 0)) >> cast(usize, 1)))
    pub fn unit_count(s: ref(Str16)) -> usize {
        return (deref(s)).data.len;
    }

    /// Code unit `i`.
    @requires(i < (deref(s)).data.len)
    pub fn unit_at(s: ref(Str16), i: usize) -> u16 {
        return vec::get(addr((deref(s)).data), i);
    }

    /// Append one code unit (any value: a lone surrogate makes WTF-16).
    pub fn push_unit(s: mref(Str16), u: u16) {
        vec::push(addrm((deref(s)).data), u);
    }

    /// Append the code point `cp` (1 or 2 units; a surrogate code point is
    /// appended as itself).
    @requires(cp <= 1114111)
    pub fn push_code_point(s: mref(Str16), cp: u32) {
        utf16::push(addrm((deref(s)).data), cp);
    }

    /// The code point at unit `i`, read as WTF-16 (`utf16::decode_at`).
    @requires(i < (deref(s)).data.len)
    @ensures(result <= 1114111)
    pub fn code_point_at(s: ref(Str16), i: usize) -> u32 {
        return utf16::decode_at(units(s), i);
    }

    /// How many units the code point at unit `i` takes: 1 or 2.
    @requires(i < (deref(s)).data.len)
    @ensures((result == 1) || (result == 2))
    pub fn code_point_len_at(s: ref(Str16), i: usize) -> usize {
        return utf16::len_at(units(s), i);
    }

    /// Does `s` hold well-formed UTF-16 (no lone surrogate)?
    pub fn is_well_formed(s: ref(Str16)) -> bool {
        return utf16::is_well_formed(units(s));
    }

    /// Do `a` and `b` hold the same units?
    pub fn eq(a: ref(Str16), b: ref(Str16)) -> bool {
        let n = (deref(a)).data.len;
        if n != (deref(b)).data.len {
            return false;
        }
        let i: usize = 0;
        while i < n {
            if vec::get(addr((deref(a)).data), i) != vec::get(addr((deref(b)).data), i) {
                return false;
            }
            i += 1;
        }
        return true;
    }

    /// The UTF-16 form of the UTF-8 text `s`. Bytes that are not well-formed
    /// UTF-8 become U+FFFD, one for each maximal subpart (as WHATWG's and
    /// the Unicode Standard's decoders do).
    pub fn from_str(s: ref(Str)) -> Str16 {
        let buf = str_bytes(s);
        let out = Str16 { data: vec::with_capacity(cast(u16, 0), buf.len) };
        let i: usize = 0;
        while i < buf.len {
            let cp = utf8::decode_at(buf, i);
            if cp == utf8::INVALID {
                cp = unicode::REPLACEMENT;
            }
            utf16::push(addrm(out.data), cp);
            i = i + utf8::len_at(buf, i);
        }
        return out;
    }

    /// The UTF-8 form of `s`. A lone surrogate becomes U+FFFD (UTF-8 can't
    /// hold one).
    pub fn to_str(s: ref(Str16)) -> Str {
        let units = units(s);
        let out = str::with_cap(units.len);
        let i: usize = 0;
        while i < units.len {
            let cp = utf16::decode_at(units, i);
            if unicode::is_surrogate(cp) {
                cp = unicode::REPLACEMENT;
            }
            utf8::push(addrm(out.data), cp);
            i = i + utf16::len_at(units, i);
        }
        return out;
    }
}

mod latin1 {
    use unicode::{Latin1, Str16};

    // Slices over the buffers, as in `str16`.
    fn units(s: ref(Str16)) -> slice(u16) {
        unsafe {
            return fc_text_view_u16((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    fn own_bytes(s: ref(Latin1)) -> slice(u8) {
        unsafe {
            return fc_text_view_u8((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    fn str_bytes(s: ref(Str)) -> slice(u8) {
        unsafe {
            return fc_text_view_u8((deref(s)).data.data, (deref(s)).data.len);
        }
    }

    extern "C" {
        unsafe fn fc_text_view_u8(data: rawm(u8), len: usize) -> slice(u8);
        unsafe fn fc_text_view_u16(data: rawm(u16), len: usize) -> slice(u16);
    }

    /// An empty one-byte string.
    pub fn make() -> Latin1 {
        return Latin1 { data: vec::new(cast(u8, 0)) };
    }

    /// Release the buffer.
    pub fn dispose(s: mref(Latin1)) {
        vec::release(addrm((deref(s)).data));
    }

    /// The number of characters (one byte each).
    // A `Vec`'s length (see `vec::len`): at most `isize::MAX`.
    @ensures(result <= ((~cast(usize, 0)) >> cast(usize, 1)))
    pub fn len(s: ref(Latin1)) -> usize {
        return (deref(s)).data.len;
    }

    /// Character `i`: its code point, U+0000 to U+00FF.
    @requires(i < (deref(s)).data.len)
    @ensures(result <= 255)
    pub fn code_point_at(s: ref(Latin1), i: usize) -> u32 {
        return cast(u32, vec::get(addr((deref(s)).data), i));
    }

    /// Append the character `cp`, which must fit.
    @requires(cp <= 255)
    pub fn push(s: mref(Latin1), cp: u32) {
        vec::push(addrm((deref(s)).data), cast(u8, cp));
    }

    /// Do `a` and `b` hold the same characters?
    pub fn eq(a: ref(Latin1), b: ref(Latin1)) -> bool {
        let n = (deref(a)).data.len;
        if n != (deref(b)).data.len {
            return false;
        }
        let i: usize = 0;
        while i < n {
            if vec::get(addr((deref(a)).data), i) != vec::get(addr((deref(b)).data), i) {
                return false;
            }
            i += 1;
        }
        return true;
    }

    /// The one-byte form of `s`, when every unit of it is at most `0xFF`;
    /// otherwise none.
    pub fn from_str16(s: ref(Str16)) -> opt(Latin1) {
        let units = units(s);
        let i: usize = 0;
        while i < units.len {
            if at(units, i) > 255 {
                return none(Latin1);
            }
            i += 1;
        }
        let out = Latin1 { data: vec::with_capacity(cast(u8, 0), units.len) };
        let j: usize = 0;
        while j < units.len {
            vec::push(addrm(out.data), cast(u8, at(units, j)));
            j += 1;
        }
        return some(out);
    }

    /// The 16-bit form of `s`: one unit per character.
    pub fn to_str16(s: ref(Latin1)) -> Str16 {
        let buf = own_bytes(s);
        let out = Str16 { data: vec::with_capacity(cast(u16, 0), buf.len) };
        let i: usize = 0;
        while i < buf.len {
            vec::push(addrm(out.data), cast(u16, at(buf, i)));
            i += 1;
        }
        return out;
    }

    /// The one-byte form of the UTF-8 text `s`, when it is well-formed and
    /// every code point is at most U+00FF; otherwise none.
    pub fn from_str(s: ref(Str)) -> opt(Latin1) {
        let buf = str_bytes(s);
        let out = Latin1 { data: vec::with_capacity(cast(u8, 0), buf.len) };
        let i: usize = 0;
        while i < buf.len {
            let cp = utf8::decode_at(buf, i);
            if cp > 255 {
                vec::release(addrm(out.data));
                return none(Latin1);
            }
            vec::push(addrm(out.data), cast(u8, cp));
            i = i + utf8::len_at(buf, i);
        }
        return some(out);
    }

    /// The UTF-8 form of `s` (1 or 2 bytes per character).
    pub fn to_str(s: ref(Latin1)) -> Str {
        let buf = own_bytes(s);
        let out = str::with_cap(buf.len);
        let i: usize = 0;
        while i < buf.len {
            utf8::push(addrm(out.data), cast(u32, at(buf, i)));
            i += 1;
        }
        return out;
    }
}

// --- peer: untrusted data (since 1.6, RFC 0025) ---
//
// `untrusted(T)` is data a peer controls. Only a `@validator` reads it;
// these helpers measure and free it without reading it, and
// `assume_valid` is the escape hatch the assumptions ledger lists.

mod peer {
    /// The length in bytes of an untrusted string: the size of the
    /// buffer the runtime filled, so it is trusted.
    // A `Vec`'s length (see `vec::len`): at most `isize::MAX`.
    @ensures(result <= ((~cast(usize, 0)) >> cast(usize, 1)))
    pub fn str_len(s: untrusted(ref(Str))) -> usize {
        return str::byte_count(s);
    }

    /// Free an untrusted string without reading it.
    pub fn release_str(s: mref(untrusted(Str))) -> void {
        str::dispose(s);
    }

    /// Free untrusted bytes without reading them.
    pub fn release_bytes(v: mref(untrusted(Vec[u8]))) -> void {
        vec::release(v);
    }

    /// Use `x` as trusted without validating it. The escape hatch of
    /// RFC 0025: every call is listed in the assumptions ledger (kind
    /// `assumed_valid`) and by `fastc caps`. Prefer a `@validator`.
    pub fn assume_valid[T](x: untrusted(T)) -> T {
        return x;
    }
}
"#;

/// Prelude structs whose fields agree with each other in a way the
/// prelude's raw-pointer code relies on, other than the ones that hold a
/// raw pointer themselves (see [`is_sealed_struct`]): a `Regex`'s
/// instruction count and jump targets index its `code`; a `TcpListener`'s
/// or `TcpConn`'s `handle` is a socket some call opened with a capability
/// (rewriting it would reach another socket); a `CsvReader`'s position
/// and line fields describe its text; a `Sha256`'s `fill` indexes its
/// 64-byte `block` (since 1.5, #217).
const SEALED_EXTRA: &[&str] = &[
    "regex::Regex",
    "TcpListener",
    "TcpConn",
    "CsvReader",
    "crypto::Sha256",
];

/// Is the struct `name` (qualified, `regex::Regex`) declared by `decl`
/// a prelude struct whose fields only the prelude may write (#208)?
/// Those are the prelude's structs with a raw-pointer field (`Vec`,
/// `HashMap`, `Deque` and the regex engine's internals), whose length and
/// capacity fields describe the memory behind it, and
/// a short list (`SEALED_EXTRA`: `regex::Regex`, the socket handles,
/// `CsvReader`). Outside the prelude, their fields can be read but
/// not assigned or borrowed with `addrm`, and a struct literal of one is
/// an error, except in `unsafe` code.
pub fn is_sealed_struct(name: &str, decl: &crate::ast::StructDecl) -> bool {
    use crate::ast::TypeExpr;
    if decl.span.start < crate::diag::files::PRELUDE_BASE {
        return false;
    }
    SEALED_EXTRA.contains(&name)
        || decl
            .fields
            .iter()
            .any(|f| matches!(f.ty, TypeExpr::Raw(_) | TypeExpr::Rawm(_)))
}

/// Is `f` a prelude function proven when fastC is built (since 1.6, RFC
/// 0021)? Those are the prelude's functions that declare `@verify(V3)`:
/// `tests/text_codecs.rs` proves every one of them at V3 from this very
/// source (each safety check and contract clause but `@requires`, and
/// `@panics(never)` where declared), so lowering leaves those checks out
/// of their C, and the panics analysis takes them at their word. Their
/// `@requires` stay checked on entry: a caller may not prove them.
pub fn is_proven_by_build(f: &crate::ast::FnDecl) -> bool {
    f.span.start >= crate::diag::files::PRELUDE_BASE
        && f.verify == Some(crate::verify::VerifyLevel::V3)
}

/// The mangled names (`mod__fn`) of the prelude functions in `items`
/// proven when fastC is built ([`is_proven_by_build`]).
pub fn proven_by_build_names(items: &[crate::ast::Item]) -> std::collections::BTreeSet<String> {
    fn walk(
        items: &[crate::ast::Item],
        path: &mut Vec<String>,
        out: &mut std::collections::BTreeSet<String>,
    ) {
        for item in items {
            match item {
                crate::ast::Item::Fn(f) if is_proven_by_build(f) => {
                    let mut segs = path.clone();
                    segs.push(f.name.clone());
                    out.insert(segs.join("__"));
                }
                crate::ast::Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = std::collections::BTreeSet::new();
    walk(items, &mut Vec::new(), &mut out);
    out
}

/// Parse the prelude into a `Vec<Item>` ready to be prepended to a user
/// file. Parse errors here are programmer bugs in this file — they panic
/// rather than surface as user diagnostics.
///
/// Caching note: an earlier experiment cached the parsed `Vec<Item>`
/// behind a `OnceLock`. Empirically the AST clone (walks ~100 items
/// with deeply nested children, reallocates every string) is *more*
/// expensive than re-parsing for the current ~76 KB `PRELUDE_SRC`. The
/// cache regressed hello.fc compile time from 17.1ms±2.6 to 32.0ms±20
/// over hyperfine N=10. Revisit once (a) the prelude grows past
/// ~200 KB, (b) the daemon (stage A6) is the primary caller, or
/// (c) we move caching to the query layer via Salsa rather than the
/// function layer.
///
/// Spans start at [`crate::diag::files::PRELUDE_BASE`], so they never
/// collide with the user's (#43): `#line` directives in the C name
/// `<prelude>` and diagnostics are not reported against the user's file.
pub fn prelude_items() -> Vec<crate::ast::Item> {
    use crate::diag::files::{PRELUDE_BASE, PRELUDE_FILE, shift_tokens};
    let mut tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(PRELUDE_SRC).collect());
    shift_tokens(&mut tokens, PRELUDE_BASE);
    let file = crate::parser::Parser::new(&tokens, PRELUDE_SRC, PRELUDE_FILE)
        .with_base(PRELUDE_BASE)
        .parse_file()
        .expect("prelude must always parse — fix prelude.rs");
    file.items
}

/// Top-level module names reserved by the built-in prelude.
pub fn is_module(name: &str) -> bool {
    static MODULES: std::sync::OnceLock<std::collections::HashSet<String>> =
        std::sync::OnceLock::new();
    MODULES
        .get_or_init(|| {
            prelude_items()
                .into_iter()
                .filter_map(|item| match item {
                    crate::ast::Item::Mod(m) => Some(m.name),
                    _ => None,
                })
                .collect()
        })
        .contains(name)
}

/// Mangled names (`mod__fn`, the names the discharge pass uses) of the
/// functions declared in prelude `items`. The driver skips these in
/// discharge: the prelude's own contracts (`base64::encode`'s length
/// postcondition, `uuid::v4`'s version bits, ...) are library
/// obligations. They keep their runtime checks in the generated C, but
/// are never proven, listed in a user's report or counted against a
/// user's V3 build. Call-site obligations at the user's own calls into
/// the prelude are kept.
pub fn fn_names(items: &[crate::ast::Item]) -> std::collections::HashSet<String> {
    mangled_fn_names(items, false)
}

/// The mangled names of the prelude's generic functions (`vec__get`).
/// Monomorphisation names each specialisation `<name>_<type args>`
/// (`vec__get_u8`); see [`is_prelude_fn`].
pub fn generic_fn_names(items: &[crate::ast::Item]) -> std::collections::HashSet<String> {
    mangled_fn_names(items, true)
}

/// Is `name` (a function of the monomorphised program) a prelude
/// function: one of `names` ([`fn_names`]), or a specialisation of one
/// of `generic` ([`generic_fn_names`])? A user function cannot have such
/// a name: the prelude's generics all live in prelude modules, and a
/// user module of the same name is a redefinition.
pub fn is_prelude_fn(
    names: &std::collections::HashSet<String>,
    generic: &std::collections::HashSet<String>,
    name: &str,
) -> bool {
    names.contains(name)
        || name
            .match_indices('_')
            .any(|(i, _)| generic.contains(&name[..i]))
}

fn mangled_fn_names(
    items: &[crate::ast::Item],
    generic_only: bool,
) -> std::collections::HashSet<String> {
    fn walk(
        items: &[crate::ast::Item],
        path: &mut Vec<String>,
        generic_only: bool,
        out: &mut std::collections::HashSet<String>,
    ) {
        for item in items {
            match item {
                crate::ast::Item::Fn(f) if !generic_only || !f.generics.is_empty() => {
                    let mut segs = path.clone();
                    segs.push(f.name.clone());
                    out.insert(segs.join("__"));
                }
                crate::ast::Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, generic_only, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = std::collections::HashSet::new();
    walk(items, &mut Vec::new(), generic_only, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Item;

    #[test]
    fn prelude_parses_into_items() {
        let items = prelude_items();
        // Three traits + 13 primitives × ~3 impls each. Sanity-check we get
        // a non-trivial number without pinning a brittle exact count.
        assert!(items.len() >= 30, "got {} items", items.len());
        // First three should be the trait declarations.
        let mut trait_names: Vec<String> = items
            .iter()
            .filter_map(|i| match i {
                Item::Trait(t) => Some(t.name.clone()),
                _ => None,
            })
            .collect();
        trait_names.sort();
        assert_eq!(
            trait_names,
            vec!["Clone", "Copy", "Drop", "Eq", "Hash", "Ord"]
        );
    }

    #[test]
    fn prelude_has_i32_eq_impl() {
        let items = prelude_items();
        let found = items.iter().any(|i| match i {
            Item::Impl(b) => b.target == "i32" && b.trait_name.as_deref() == Some("Eq"),
            _ => false,
        });
        assert!(found, "expected impl Eq for i32 in prelude");
    }

    #[test]
    fn prelude_has_math_module() {
        let items = prelude_items();
        let found = items
            .iter()
            .any(|i| matches!(i, Item::Mod(m) if m.name == "math" && m.body.is_some()));
        assert!(found, "expected `mod math` (inline) in prelude");
    }

    #[test]
    fn prelude_has_mem_module() {
        let items = prelude_items();
        let found = items
            .iter()
            .any(|i| matches!(i, Item::Mod(m) if m.name == "mem" && m.body.is_some()));
        assert!(found, "expected `mod mem` (inline) in prelude");
    }

    #[test]
    fn prelude_has_io_module() {
        let items = prelude_items();
        let found = items
            .iter()
            .any(|i| matches!(i, Item::Mod(m) if m.name == "io" && m.body.is_some()));
        assert!(found, "expected `mod io` (inline) in prelude");
    }

    #[test]
    fn prelude_has_rfc4648_uuid_and_time_modules() {
        let items = prelude_items();
        for name in ["base64", "base32", "hex", "uuid", "time"] {
            let found = items
                .iter()
                .any(|i| matches!(i, Item::Mod(m) if m.name == name && m.body.is_some()));
            assert!(found, "expected `mod {name}` (inline) in prelude");
        }
    }

    #[test]
    fn prelude_has_fs_and_proc_modules() {
        let items = prelude_items();
        for name in ["fs", "proc", "io"] {
            let found = items
                .iter()
                .any(|i| matches!(i, Item::Mod(m) if m.name == name && m.body.is_some()));
            assert!(found, "expected `mod {name}` (inline) in prelude");
        }
        let names = fn_names(&items);
        for f in [
            "fs__read_bytes",
            "fs__write_bytes",
            "fs__list_dir",
            "fs__stat",
            "io__read_line",
            "io__eprintln",
            "proc__run",
            "proc__output",
        ] {
            assert!(names.contains(f), "missing {f}");
        }
    }

    #[test]
    fn prelude_has_crypto_and_regex_modules() {
        let items = prelude_items();
        for name in ["crypto", "regex"] {
            let found = items
                .iter()
                .any(|i| matches!(i, Item::Mod(m) if m.name == name && m.body.is_some()));
            assert!(found, "expected `mod {name}` (inline) in prelude");
        }
        let names = fn_names(&items);
        for f in [
            "crypto__sha256",
            "crypto__hmac_sha256",
            "crypto__constant_time_compare",
            "crypto__random_bytes",
            "regex__compile",
            "regex__is_match",
            "regex__find",
            "regex__find_all",
        ] {
            assert!(names.contains(f), "missing {f}");
        }
    }

    #[test]
    fn prelude_generic_specialisations_are_prelude_fns() {
        let items = prelude_items();
        let (names, generic) = (fn_names(&items), generic_fn_names(&items));
        assert!(generic.contains("vec__get"));
        assert!(!generic.contains("base64__encode"));
        for f in [
            "vec__get_u8",
            "vec__get_Str",
            "hashmap__put_Str_i32",
            "base64__encode",
        ] {
            assert!(is_prelude_fn(&names, &generic, f), "{f}");
        }
        for f in ["main", "get_u8", "vec_get_u8", "vec__getx"] {
            assert!(!is_prelude_fn(&names, &generic, f), "{f}");
        }
    }

    #[test]
    fn prelude_fn_names_are_mangled() {
        let names = fn_names(&prelude_items());
        assert!(names.contains("base64__encode"));
        assert!(names.contains("uuid__v4"));
        assert!(!names.contains("main"));
    }

    #[test]
    fn prelude_has_vec_struct_and_module() {
        let items = prelude_items();
        let has_struct = items
            .iter()
            .any(|i| matches!(i, Item::Struct(s) if s.name == "Vec" && !s.generics.is_empty()));
        assert!(has_struct, "expected `struct Vec[T]` in prelude");
        let has_mod = items
            .iter()
            .any(|i| matches!(i, Item::Mod(m) if m.name == "vec" && m.body.is_some()));
        assert!(has_mod, "expected `mod vec` (inline) in prelude");
    }

    #[test]
    fn prelude_has_1_5_collections_and_str_functions() {
        let items = prelude_items();
        for name in ["HashSet", "Deque"] {
            let found = items
                .iter()
                .any(|i| matches!(i, Item::Struct(s) if s.name == name && !s.generics.is_empty()));
            assert!(found, "expected `struct {name}[T]` in prelude");
        }
        let names = fn_names(&items);
        for f in [
            "str__push_i64",
            "str__push_u64",
            "str__push_hex_u64",
            "str__push_padded",
            "str__push_str",
            "str__parse_i64",
            "str__parse_u64",
            "json__i64_value",
            "hashset__insert",
            "hashset__to_vec",
            "deque__push_front",
            "deque__pop_back",
            "vec__insert_at",
            "vec__remove_at",
            "vec__binary_search",
            "vec__dedup",
            "vec__copy_range",
        ] {
            assert!(names.contains(f), "missing {f}");
        }
    }
}
