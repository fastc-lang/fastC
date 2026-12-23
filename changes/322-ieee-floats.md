### Added
- IEEE 754 floats that verification can see (#322, RFC 0020): the types `f32ieee` and `f64ieee`, whose division gives an infinity or a NaN instead of trapping, and the builtins `is_nan(x)`, `is_finite(x)`, `signbit(x)` and `bit_cast(T, x)` (between `f64` / `f64ieee` and `u64`, `f32` / `f32ieee` and `u32`), usable in code and contracts. The verifier models floats bit-precisely with the SMT floating-point theory (`QF_BVFP`, Z3 and cvc5), rounding to nearest, with a NaN's sign and payload unknown: float `@requires`, `@ensures`, `@assert`s, divisions and conversions are proven or disproved, and counterexamples show float values (`"y": -0.0`, `"x": "NaN (bits 0x7ff8000000000000)"`). A V3 function with floats can pass.
- The generated C of a program with floats refuses fast-math options and x87 excess precision with an `#error`, and turns off fused multiply-add contraction with a pragma; `fastc build` passes `-ffp-contract=off` (gcc, clang, `zig cc`) or `/fp:precise` (MSVC).
- `Eq`, `Ord` and `Copy` for `f32ieee` and `f64ieee`; `fastc doc is_nan` (and the other float builtins) says what each is.

### Changed (stricter)
- A float converted to an integer type traps in safe code when the truncated value doesn't fit or is a NaN (#322); it was undefined behaviour in the C. It is an `overflow` safety check, proven and removed like the others, and required at V3.
- An `f32` / `f64` division and a float-to-integer conversion are safety checks the verifier now models, so at V3 they must be proven (RFC 0014): `@requires(y != 0.0)`, a range for the conversion, or an IEEE type for the division.
- `f32ieee`, `f64ieee`, `is_nan`, `is_finite`, `signbit` and `bit_cast` are keywords; a name spelled like one gets a hint to rename it.
- `%` and the bitwise operators on floats are type errors (they failed in the C compiler), and so is a float literal too large for `f64` (`1e999`).
- `math::abs_f32` / `math::abs_f64` return `0.0` for `-0.0` and clear a NaN's sign, like C's `fabs` (they returned `-0.0`), and promise `!signbit(result)`.

### Fixed
- `@ensures(result == result)` (and `x <= x`, `x >= x`) on a float was proven by the syntactic tier, and its check removed, although it is false for a NaN; MC003 reported it as a tautology (#308 B.3). Only names of a non-float type count as tautologies now; the SMT tier decides the rest and disproves it with `x = NaN`.
- `result` inside any sub-expression of an `@ensures` (a float builtin's operand, a `deref`, ...) is renamed to the returned value in the C; some forms were emitted as a bare `result`, which did not compile.
- A float literal with digit separators (`1_000.5`) is emitted without them in the C.

### Documentation
- RFC 0020 (IEEE 754 floats), and floats in "What proofs guarantee", the language reference (the compiler settings IEEE semantics needs, per compiler), the contracts guide, `docs/vir.md`, THREAT_MODEL.md (known hole 15: floats rest on the C compiler's floating-point settings), the soundness record (two bugs, seven faults) and the skill.
