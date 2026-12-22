# Dafny cheat sheet (Dafny 4.11)

Dafny is a verification-aware language. `dafny verify` proves, for every
method and function, that every `ensures` holds when its `requires` do, that
every call meets the callee's `requires`, that every index is in range, every
division has a non-zero divisor, every value fits its (new)type, and that
every loop and recursion terminates. A file that verifies with no errors
cannot fail at runtime on any input that meets the `requires`.

## The commands

```bash
dafny verify --verification-time-limit 60 solution.dfy   # the proof (what the grader runs)
dafny audit solution.dfy                                  # must print no warnings
dafny run --target py solution.dfy                        # runs `method Main()` (via Python; no .NET SDK here)
dafny test --target py solution.dfy                       # runs methods marked {:test}
dafny translate py solution.dfy -o out                    # what the hidden tests use (Python)
```

A good run ends with `Dafny program verifier finished with 12 verified, 0
errors`. Errors name the line and the property:

```text
solution.dfy(31,14): Error: index out of range
solution.dfy(40,10): Error: value does not satisfy the subset constraints of 'u64'
solution.dfy(22,4): Error: a postcondition could not be proved on this return path
solution.dfy(18,12): Related location: this is the postcondition that could not be proved
solution.dfy(27,6): Error: this invariant could not be proved to be maintained by the loop
solution.dfy(27,6): Error: cannot prove termination; try supplying a decreases clause for the loop
```

## Your file

The given declarations are the specification: the newtypes (`u8`, `u32`,
`u64`, `i32`, `i64` are subset types of `int` with the machine range), the
`Option` datatype, class fields, and each method's signature with its
`requires` / `ensures` / `modifies`. Keep them exactly; write the bodies.
You may add helper functions, predicates, methods, lemmas, loop invariants,
assertions and ghost variables. `seq<u8>` is an immutable sequence: `s[i]`,
`|s|`, `s[a..b]`, `s + [x]`.

## Machine integers

Arithmetic on a newtype is checked: `x + y` with `x, y: u64` must provably
stay below 2^64, or verification fails ("value does not satisfy the subset
constraints"). Ways through:

- guard first: `if x > 0xFFFF_FFFF_FFFF_FFFF - y { return -1; }`
- compute in `int` (unbounded, compiled as a big integer) and convert at the
  end: `var t: int := a as int * b as int; if t > LIMIT { ... } r := t as i64;`
  (the conversion needs a proof that `t` is in range: a guard does it)
- bit operations need bitvector types: `(x as bv64 & 0x7F) as u64`;
  `bv` shifts: `(v as bv64) << k` with `k: nat` and `k < 64`.

Division `/` and modulo `%` on `int` are Euclidean (the remainder is never
negative: `-7 / 2 == -4`, `-7 % 2 == 1`, but `7 / -2 == -3`). Write
truncating division explicitly if you need it.

## Loops

Every loop needs invariants strong enough to prove what follows it and
everything inside it, and a termination measure (often inferred from
`i < n`; otherwise write `decreases n - i`):

```dafny
method Sum(s: seq<u8>) returns (r: u64)
  requires |s| < 0x1_0000_0000
  ensures r as int <= 255 * |s|
{
  r := 0;
  var i := 0;
  while i < |s|
    invariant 0 <= i <= |s|
    invariant r as int <= 255 * i
  {
    r := r + s[i] as u64;
    i := i + 1;
  }
}
```

Invariants must hold on entry, be preserved by one iteration, and be all
that is known after the loop (the loop body is forgotten). Bound every
index (`0 <= i <= |s|`) and relate every accumulator to the loop counter.

## Methods, functions, lemmas

- A method's caller only knows its `ensures`. Give helpers the `ensures`
  their callers need (e.g. `ensures -1 <= r <= 63`).
- `function` / `predicate`: pure, usable in specifications and in code.
- `lemma`: a ghost method that proves a fact; call it where the fact is
  needed. `assert P;` checks P and then assumes it (a hint to the prover).
- Recursion needs `decreases` (often inferred from a shrinking argument).
- A class method that changes fields needs `modifies this`; one that only
  reads them needs nothing extra in a method.

```dafny
function Pow2(k: nat): nat { if k == 0 then 1 else 2 * Pow2(k - 1) }

lemma Pow2Pos(k: nat) ensures Pow2(k) >= 1 {}
```

## When a proof fails

- `index out of range` / `subset constraints`: add a guard or an invariant
  bounding the value; check the arithmetic on paths you think are
  impossible.
- `postcondition could not be proved`: assert the postcondition before the
  `return` to find which part fails; strengthen loop invariants or helper
  `ensures`.
- `invariant could not be proved to be maintained`: the invariant is too
  weak (add facts about other variables) or false.
- timeouts: split the method into helpers with small contracts; add
  `assert` steps; avoid non-linear arithmetic (`x * y` with both symbolic)
  in invariants, or prove it once in a lemma.
- `cannot prove termination`: add `decreases`.

## Rules for this benchmark

- Keep every given declaration and clause exactly as written.
- Forbidden (each makes the proof mean nothing): `assume`, `{:axiom}`,
  `{:verify false}`, `{:extern}`, a function, method or lemma without a body,
  `expect`, `decreases *`, `{:termination false}`, `{:only}`. The grader
  runs `dafny audit`, which must print nothing.
- Allowed: `{:vcs_split_on_every_assert}`, `{:fuel}`, `{:timeLimit}`,
  `{:induction}`, `{:test}` methods, `print` in tests.
- Hidden tests translate your file to Python and call the given methods;
  test with `dafny test --target py` / `dafny run --target py` before you finish. End with
  `VERDICT: DONE` only when `dafny verify` reports 0 errors and
  `dafny audit` prints no warnings.
