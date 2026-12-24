# Kani cheat sheet (Kani 0.68, Rust)

Kani is a bit-precise model checker for Rust. For each proof harness it
explores **every** value of the inputs the harness makes with `kani::any()`
(within the harness's bounds) and checks every panic the code could reach:
arithmetic overflow (signed and unsigned, `+ - * << >>`, `as` is not
checked), division by zero, indexing and slicing out of bounds, `unwrap()` /
`expect()` on `None` / `Err`, `unreachable!`, failing `assert!`s, and
memory safety of any `unsafe` code. A harness that verifies is a proof that
none of those can happen for any input within its bounds.

## The command

```bash
cargo kani                               # every harness (what the grader runs)
cargo kani --harness offer_meets_its_spec   # one harness
cargo kani --concrete-playback=print     # on failure: print a unit test with the failing input
```

A run ends with one line per harness and a summary:

```text
VERIFICATION:- SUCCESSFUL
Complete - 2 successfully verified harnesses, 0 failures, 2 total.
```

On failure Kani lists the failed checks, for example

```text
Check 12: decode_varints.assertion.3
         - Status: FAILURE
         - Description: "attempt to shift left with overflow"
         - Location: src/lib.rs:14:22 in function decode_varints
...
VERIFICATION:- FAILED
```

Read the description and the location; then run
`cargo kani --harness NAME --concrete-playback=print` to get a `#[test]`
with the exact input, and reproduce it with `cargo test`.

## Your project

- `src/lib.rs`: your code. Keep the public API exactly as given.
- `src/proofs.rs`: the specification, as harnesses. The grader replaces it
  with its own copy, so editing it changes nothing (you may add temporary
  harnesses there while you work; they will be discarded).
- `src/lib.rs` ends with `#[cfg(kani)] mod proofs;`: keep that line. Do not
  write `cfg(kani)`, `kani::` or any other verifier-specific code in
  `src/lib.rs`: the verified code must be the code that ships.
- Hidden tests also run your code as a debug build (overflow checks on).

## What a harness looks like (read yours)

```rust
const MAX_LEN: usize = 8;              // the bound: every input up to 8 bytes

#[kani::proof]
#[kani::unwind(10)]                    // loops may run at most 9 times
fn b64_decode_meets_its_spec() {
    let input: [u8; MAX_LEN] = kani::any();             // every byte value
    let len: usize = kani::any_where(|&n: &usize| n <= MAX_LEN);
    let _ = b64_decode(&input[..len]);                  // no panic possible
}
```

- `kani::any()` is every value of the type; `kani::any_where(p)` every value
  satisfying `p`.
- `#[kani::unwind(N)]` unrolls every loop (and recursion) at most N - 1
  times and adds an **unwinding assertion**: if some input would make a loop
  run longer, verification FAILS with `unwinding assertion loop N`. Write
  loops whose iteration count is bounded by the input length (one pass over
  the input), not nested loops that multiply it. Recursion counts as a loop.
- A harness with no `MAX_LEN` (integer arguments only) is a proof over
  **all** inputs, with no bound.

## Making proofs pass (and fast)

Kani is complete for its bounds: there is nothing to annotate, but every
reachable panic is a failure. The usual fixes:

- **Overflow**: use `checked_add` / `checked_mul` / `checked_sub` and handle
  `None`; widen (`u64` -> `u128`) where the task allows; use `wrapping_add`,
  `wrapping_sub` when wrap-around is the intended meaning (serial numbers);
  `checked_shl` / `checked_shr` or an explicit `if s < 64` for shifts.
- **Indexing**: guard every `buf[i]` with `i < buf.len()`, or use
  `buf.get(i)` and handle `None`; slice with `get(a..b)`. Prefer
  `for &b in buf` / iterators where possible.
- **`unwrap()`**: never on a value that could be `None`; use `?`, `match`,
  `if let`.
- **Casts**: `as` truncates silently (no panic); `u32::try_from(x)` when the
  value might not fit and you need to know.
- **Division**: check the divisor (`b != 0`) and, signed, `MIN / -1`
  (`checked_div`, `checked_rem`, `div_euclid` panics on both).

Speed (each run is a full model-checking pass; on a busy machine minutes):

- Every operation on a symbolic value becomes a formula. Cost grows with
  loop iterations x work per iteration, and multiplies with nesting: a
  nested loop or a recursive call over the input unrolls once per level.
  Prefer one pass over the input with an explicit stack or state variable
  to recursion and nested loops. Keep per-byte work small.
- Return flat data (`Vec<u8>` plus lengths) rather than a `Vec<Vec<u8>>`:
  nested heap structures are much slower to verify.
- `Vec` growth is fine but `Vec::with_capacity(input.len())` avoids
  reallocation paths; avoid building many temporary `Vec`s / `String`s.
- 128-bit multiplication and division (`i128`, `u128`) are expensive for
  the solver. They are correct to use; if a harness is slow, check whether a
  64-bit formulation with `checked_*` / `overflowing_*` exists.
- Avoid formatting (`format!`, `to_string`) in the code under proof.
- Run one harness at a time while iterating (`--harness`), and test with
  `cargo test` first: a failing unit test is much faster than Kani.

## Typical failures and what they mean

| Kani says | Meaning | Fix |
|---|---|---|
| `attempt to add with overflow` (sub, mul, neg) | an arithmetic overflow is reachable | checked / wrapping op, or a guard |
| `attempt to shift left with overflow` | shift amount >= bit width | guard the shift amount |
| `index out of bounds` | an index can reach `len` | guard, or `get()` |
| `called Option::unwrap() on a None value` | an `unwrap` can fail | handle `None` |
| `unwinding assertion loop 0` | a loop can run more than the harness's unwind allows | bound the loop by the input length; no nested quadratic loops |
| `attempt to divide by zero` / `with overflow` | divisor 0 or `MIN / -1` | guard |
| assertion from the harness fails | the result violates the contract | fix the logic |

## Rules for this benchmark

- Keep the given public API; no dependencies.
- The harnesses in `src/proofs.rs` are the contract; the grader verifies
  with its own copy and the same `#[kani::unwind]` values.
- No verifier-specific code in `src/lib.rs` (`cfg(kani)`, `kani::`), and no
  `std::process::exit` / `abort` (they end a path without a panic).
- `unsafe` is allowed but counted: Kani checks its memory safety within the
  bounds, the hidden tests run it in debug mode.
- Kani's proof covers the bounds the harness states; the hidden tests cover
  longer inputs, so the code must be right for every length.
- Test with `cargo test` too, and end with `VERDICT: DONE` only when
  `cargo kani` reports every harness verified.
