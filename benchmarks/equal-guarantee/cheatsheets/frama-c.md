# Frama-C / ACSL cheat sheet (Frama-C 34, WP plugin)

Frama-C's WP plugin proves C code correct against ACSL contracts. With
`-wp-rte` it also adds, and must prove, an assertion for every runtime error
the C standard leaves undefined: signed overflow, division by zero and
`INT_MIN / -1`, shifts out of range, invalid or out-of-bounds memory
access, and uninitialized reads. A file where every goal is proven cannot
hit undefined behaviour on any input that meets the `requires`, and every
function meets its `ensures` and `assigns` and terminates. (Unsigned
arithmetic wraps by the C standard and is not an error.)

## The command

```bash
frama-c -wp -wp-rte -wp-prover alt-ergo,z3 -wp-timeout 20 -wp-par 4 -cpp-extra-args=-I. -wp-no-print solution.c
```

That is what the grader runs, with the original `solution.h`. It ends with a
summary; **every** goal must be proven:

```text
[wp] Proved goals:   42 / 42
  Terminating:       1
  Unreachable:       1
  Qed:              18
  Alt-Ergo 2.6.5:   22
```

A goal that is not proven is reported with its kind and location, e.g.

```text
[wp] solution.c:23: Warning:
  Missing RTE guards
[wp] [Timeout] typed_decode_varints_assert_rte_signed_overflow (Qed 2ms) (Alt-Ergo)
[wp] [Unknown] typed_decode_varints_loop_invariant_2_preserved (Alt-Ergo)
[wp] [Failed]  typed_seq_call_seq_requires (Alt-Ergo)
[wp] Proved goals:   40 / 42
```

Goal names say what failed: `assert_rte_mem_access` (an index or pointer
may be out of bounds), `assert_rte_signed_overflow`, `assert_rte_division_by_zero`,
`assert_rte_shift`, `loop_invariant_N_established` / `_preserved`,
`loop_assigns`, `loop_variant_decrease` / `_positive`, `terminates`,
`assigns`, `ensures`, `call_<callee>_requires`. Add
`-wp-fct NAME` to prove one function while you work; `-wp-timeout 60` to
see whether a timeout is just slow.

## Contracts (solution.h holds the given ones: don't change them)

```c
/*@ requires \valid_read(buf + (0 .. len - 1));      // buf[0..len) readable
    requires \valid(out + (0 .. len - 1));          // out[0..len) writable
    requires \separated(buf + (0 .. len - 1), out + (0 .. len - 1));
    assigns out[0 .. len - 1];                     // writes nothing else
    ensures \result >= -1;
*/
int64_t decode_varints(const uint8_t *buf, size_t len, uint64_t *out);
```

ACSL arithmetic is on mathematical integers (no overflow in specs). Useful
terms: `\result`, `\old(e)`, `\at(e, Pre)`, `\valid`, `\valid_read`,
`\separated`, `\forall integer i; 0 <= i < n ==> p`, `\exists`, `==>`,
`<==>`, `\nothing`.

Your helper functions need their own contracts (WP proves each function
separately and only knows a callee by its contract):

```c
/*@ requires 0 <= c <= 255;
    assigns \nothing;
    ensures -1 <= \result <= 63;
*/
static int b64_value(int c) { ... }
```

A helper without a contract gets `assigns \everything`-like treatment
and an unprovable caller; always write `assigns`.

## Loops: every loop needs annotations

```c
size_t i = 0;
int64_t count = 0;
/*@ loop invariant 0 <= i <= len;
    loop invariant 0 <= count <= i;
    loop assigns i, count, out[0 .. len - 1];
    loop variant len - i;
*/
while (i < len) {
    ...
}
```

- `loop invariant`: true before the loop and after each iteration; after
  the loop, only the invariants (and the negated condition) are known.
  Bound every index (`0 <= i <= len`) and every counter you write
  (`count <= i`), and relate the variables the body uses.
- `loop assigns`: everything the loop may write (variables and memory
  ranges). Required; a missing one makes later goals fail.
- `loop variant`: a non-negative expression that strictly decreases each
  iteration. Required: WP proves that every function terminates (a
  `terminates` goal), and a loop without a variant (or a recursive function
  without `decreases`) leaves that goal unproven.
- Inner loops need their own annotations, which must also mention the
  outer loop's variables they keep (`0 <= pos <= len`).
- `for (;;)` with `break`s is fine; annotate it like any loop.

## Getting goals through

- **Bounds** (`mem_access`): the invariant must bound the index on every
  path to the access; guard with `if (i >= len) return -1;` before reading.
  For `out[w++]` prove `w < len` with an invariant like `w <= i`.
- **Signed overflow**: bound the value in an invariant (`count <= i` and
  `i <= len`), or compute in a wider or unsigned type, or check first
  (`if (x > INT64_MAX - y) ...`). `size_t` to `int64_t` casts are not
  errors, but the value is implementation-defined if it doesn't fit, so
  bound it if you depend on it.
- **Shifts**: `x << k` needs `0 <= k < width`, and for signed `x` the
  result must fit; shift unsigned values.
- **Proof hints**: `/*@ assert p; */` splits a hard goal; ghost code
  (`/*@ ghost int g = ...; */`) can carry facts; `lemma` declarations are
  proven too. Prefer simple invariants over clever ones; non-linear facts
  (`a * b <= c`) are hard for the provers: bound the factors separately or
  test against a division (`if (b != 0 && a > MAX / b)`).
- **Recursion** works: the recursive call is checked against the
  function's own contract (add a `requires` on a helper's depth / range)
  and needs a `decreases` clause in the contract for termination.
- A struct field through a pointer: `\valid(w)` gives access to every
  field; `assigns *w;` covers writing them.

## Gotchas

- `__int128` is not accepted by the default machine model: do 128-bit
  arithmetic with two 64-bit halves (or avoid it).
- Globals and string literals make WP print "Memory model hypotheses for
  function ..." (an unchecked separation assumption); the grader counts
  them. Passing data as parameters or using local arrays avoids them.
- `admit` clauses are reported as proven: they are forbidden here.

## Rules for this benchmark

- `solution.h` (the contract) must not change; the grader uses its own
  copy. Do not add a contract to the given functions' definitions in
  solution.c (Frama-C would merge it into the specification).
- Forbidden: `admit` clauses, `axiom` / `axiomatic` axioms, code that
  depends on `__FRAMAC__` (or any `#ifdef` that hides code from the
  verifier or the tests), `#pragma`, calling functions that have neither
  code nor an ACSL specification. Frama-C's libc specifications
  (`<string.h>`, `<stdlib.h>`) are allowed.
- Counted (not graded): inline assembly and casts that drop `const` or
  `volatile`.
- The verified file is the file the hidden tests compile with
  `-fsanitize=address,undefined`; test it yourself with a `main` in a
  separate file. End with `VERDICT: DONE` only when Frama-C reports every
  goal proven.
