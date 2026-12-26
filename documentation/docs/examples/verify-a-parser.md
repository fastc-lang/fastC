# Tutorial: verify a parser

This tutorial takes a small parser from "compiles and passes its tests"
to "every contract proven at V3", one step at a time, using `fastc
prove`, its counterexamples and `fastc mutate`. Parsers are a good
target: every index needs a bound and every accumulator can overflow.

The parser reads a `key=value` line such as `port=8080` and returns the
port number, or `-1` if the line is malformed or the number is above
65535. It has four functions:

| Function | Job |
|---|---|
| `push_digit(value, c)` | `value * 10` plus the digit in the ASCII byte `c` |
| `parse_port(s, start, end)` | the port number in bytes `start..end` of `s` |
| `find_eq(s, n)` | the index of the first `=` in the first `n` bytes of `s` |
| `port_setting(s, n)` | `find_eq`, then `parse_port` on what follows the `=` |

Each step is a complete file in
[`examples/tutorials/verify_parser/`](https://github.com/fastc-lang/fastC/tree/main/examples/tutorials/verify_parser).
Every command output below comes from running those files, and the
test `crates/fastc/tests/tutorial_verify_parser.rs` re-runs each command
in CI and fails if its output changes. It also checks each step's
`fastc prove --output-format json` summary against
`examples/tutorials/verify_parser/expected/`.

You need fastC 1.3 or later (loop invariants, verification levels and
modular verification, where a caller uses its callee's `@ensures`), a C
compiler, and [Z3](https://github.com/Z3Prover/z3) on `PATH` for `fastc
prove` and `fastc mutate`. Run the commands from
`examples/tutorials/verify_parser/`.

## Step 1: write it plainly

The first version has no contracts. The input is a byte slice `s` and
`n`, the number of its bytes to read. `main` runs a few inputs and
prints each result to stderr.

<!-- doc-test: traps -->
```fastc
// Step 1: the parser as first written. No contracts: fastC's runtime
// checks (signed overflow, bounds) are the only safety net.
use io::eprint_i64;
use io::eprintln;

// Append one decimal digit (an ASCII byte '0'..'9') to `value`.
fn push_digit(value: i32, c: u8) -> i32 {
    return ((value * 10) + (cast(i32, c) - 48));
}

// Parse the port number in s[start..end). Returns -1 if the text is
// empty, has a non-digit, or is above 65535.
fn parse_port(s: slice(u8), start: usize, end: usize) -> i32 {
    if (start >= end) {
        return -1;
    }
    let value: i32 = 0;
    let i: usize = start;
    while (i < end) {
        let c: u8 = at(s, i);
        if ((c < cast(u8, 48)) || (c > cast(u8, 57))) {
            return -1;
        }
        value = push_digit(value, c);
        i = (i + cast(usize, 1));
    }
    if (value > 65535) {
        return -1;
    }
    return value;
}

// Index of the first '=' in s[0..n), or n if there is none.
fn find_eq(s: slice(u8), n: usize) -> usize {
    let i: usize = cast(usize, 0);
    while (i < n) {
        if (at(s, i) == cast(u8, 61)) {
            return i;
        }
        i = (i + cast(usize, 1));
    }
    return i;
}

// Parse a `key=value` line whose value is a port, such as `port=8080`.
// Returns the port, or -1 if there is no key, no `=` or no valid port.
fn port_setting(s: slice(u8), n: usize) -> i32 {
    let eq: usize = find_eq(s, n);
    if ((eq == cast(usize, 0)) || (eq == n)) {
        return -1;
    }
    return parse_port(s, (eq + cast(usize, 1)), n);
}

fn show(s: slice(u8), n: usize) -> void {
    eprint_i64(cast(i64, port_setting(s, n)));
    eprintln(cstr(""));
}

fn main() -> i32 {
    show(bytes("port=8080"), cast(usize, 9));
    show(bytes("port=65535"), cast(usize, 10));
    show(bytes("port=65536"), cast(usize, 10));
    show(bytes("port=80a0"), cast(usize, 9));
    show(bytes("port"), cast(usize, 4));
    show(bytes("=80"), cast(usize, 3));
    show(bytes("port=99999999999"), cast(usize, 16));
    return 0;
}
```

Build and run it:

```text
$ fastc compile step1_runtime.fc -o step1_runtime.c
$ cc step1_runtime.c -o step1_runtime
$ ./step1_runtime
8080
65535
-1
-1
-1
-1
fastc: runtime safety check failed (integer overflow, out-of-bounds index, division by zero or failed unwrap); aborting
$ echo $?
134
```

The first six inputs give the right answers. The last one,
`port=99999999999`, overflows `value * 10` on its tenth digit. In C that
is undefined behaviour; fastC's signed overflow check stops the program
instead of returning a wrapped number. Runtime checks make the bug loud,
but only for inputs someone thought to try.

`fastc prove` with no contracts has no obligations to prove, but it
reports the safety checks it looked at:

```text
$ fastc prove step1_runtime.fc
0 obligations: 0 proven (0 syntactic, 0 interval, 0 smt), 0 runtime, 0 unknown, 0 disproved
8 safety checks (overflow, division, bounds, shifts): 3 removed as proven, 5 kept
Termination: 2/2 function(s) with loops or recursion proven to terminate
  find_eq: proven to terminate
  parse_port: proven to terminate
What this run guarantees (V2, does not meet V3):
  - Contracts: no goal to prove.
  - Removed from the C as proven (can't fire): 3 safety.
  - Runtime checks left: 5 safety; each aborts the program if it fails.
  - Assumptions: none listed; the trusted base still applies.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
```

The checks are the two operations in `push_digit` that can overflow
(`value * 10`, and the sum), `cast(i32, c) - 48`, which can't (the
subtraction is removed), the bounds checks on `at(s, i)` in
`parse_port` and `find_eq`, which stay: nothing says yet that `i` is
below `s.len`, the slice's length, and three unsigned `+ 1`s (unsigned
arithmetic is checked too, since 1.6): the loop steps `i + 1` in
`parse_port` and `find_eq` are proven (`i` is below a length when they
run), and `eq + 1` in `port_setting` stays until step 2's `@ensures` on
`find_eq` bounds `eq`.

## Step 2: say what the functions promise

Add an `@ensures` to each function. For `push_digit`, the obvious claim
is that the result is never negative:

```fastc
// Append one decimal digit (an ASCII byte '0'..'9') to `value`.
@ensures(result >= 0)
fn push_digit(value: i32, c: u8) -> i32 {
    return ((value * 10) + (cast(i32, c) - 48));
}
```

The other three get `@ensures((result >= -1) && (result <= 65535))`
(`parse_port` and `port_setting`) and `@ensures(result <= n)`
(`find_eq`). Then:

```text
$ fastc prove step2_prove.fc
PO-d6f739c131  push_digit                   ensures   result >= 0                      DISPROVED: c=0 result=-48 value=0  (suggest @requires(((value * 10) + (cast(i32, c) - 48)) >= 0))
PO-b7cdc2044c  parse_port                   ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-c59ade5b04  find_eq                      ensures   result <= n                      runtime check
PO-db26dd38e1  port_setting                 ensures   (result >= -1) && (result <= 65535) proven (interval)
4 obligations: 2 proven (0 syntactic, 2 interval, 0 smt), 1 runtime, 0 unknown, 1 disproved
8 safety checks (overflow, division, bounds, shifts): 4 removed as proven, 4 kept
Termination: 2/2 function(s) with loops or recursion proven to terminate
  find_eq: proven to terminate
  parse_port: proven to terminate
Assumptions (4): 2 callee_runtime_check, 2 runtime_check
  fn find_eq: runtime_check PO-c59ade5b04: ensures `result <= n`: not proven, checked at runtime
  fn parse_port: callee_runtime_check push_digit@ensures[0]: the proof assumes a callee `@ensures` that is checked at its `return`, not proven
  fn port_setting: callee_runtime_check find_eq@ensures[0]: the proof assumes a callee `@ensures` that is checked at its `return`, not proven
  fn push_digit: runtime_check PO-d6f739c131: ensures `result >= 0`: disproved, checked at runtime
What this run guarantees (V2, does not meet V3):
  - Contracts: 2 of 4 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - Removed from the C as proven (can't fire): 2 contract, 4 safety.
  - Runtime checks left: 2 contract, 4 safety; each aborts the program if it fails.
  - Rests on 4 assumption(s) (listed above) and the trusted base.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
$ echo $?
1
```

`fastc prove` exits with status 1 because one obligation is disproved,
and it gives the input that breaks it: `value=0` and `c=0` (a NUL byte)
give `-48`. Nothing in `push_digit` says `c` is a digit. The suggested
`@requires` is correct, but it restates the body; the next step writes
the precondition in terms a reader can check.

The `parse_port` and `port_setting` clauses are proven by the interval
tier: every `return` is `-1`, or a value checked against 65535. The
`find_eq` clause is left as a runtime check. Its loop has no invariant,
so the verifier knows nothing about `i` after the loop. The JSON output
says so in the obligation's `reason`:

```text
$ fastc prove --output-format json step2_prove.fc | grep '"find_eq", "clause": "ensures"'
    {"id": "PO-c59ade5b04", "function": "find_eq", "clause": "ensures", "index": 0, "status": "runtime", "level": "V2", "display_function": "find_eq", "runtime_check": true, "goal": "result <= n", "reason": "the model is a loop state the invariants allow, which may not be reachable; strengthen the @invariant clauses (solver model: loop.i=3272907190 n=547099363 result=3272907190 s.len=3642767566 s[0]=61 s[1]=61 s[2]=61 s[3]=61 s[4]=61 s[5]=61 s[6]=61 s[7]=61 usize_bits=32); the runtime check stays", "solver_model": {"loop.i":3272907190,"n":547099363,"result":3272907190,"s.len":3642767566,"s[0]":61,"s[1]":61,"s[2]":61,"s[3]":61,"s[4]":61,"s[5]":61,"s[6]":61,"s[7]":61,"usize_bits":32}},
```

## Step 3: write the preconditions

`push_digit` is only correct for a digit byte, and only if `value * 10 +
9` can't overflow. A port needs at most five digits, so this tutorial
asks for `value <= 6553` (anything larger can't be a port after one more
digit):

```fastc
// Append one decimal digit (an ASCII byte '0'..'9') to `value`.
@requires((value >= 0) && (value <= 6553))
@requires((c >= 48) && (c <= 57))
@ensures((result >= 0) && (result <= 65539))
fn push_digit(value: i32, c: u8) -> i32 {
    return ((value * 10) + (cast(i32, c) - 48));
}
```

The literals in the clauses are plain `48` and `57`, not `cast(u8, 48)`:
in a contract an integer literal takes the type of the other operand.
(Writing the cast currently stops fastC from checking the clause at
call sites; that is [#169](https://github.com/fastc-lang/fastC/issues/169).)

The upper bound of the `@ensures` was not 65539 at first. A first
attempt, `step3a_bound.fc`, said `result <= 65535`, and Z3 found the
one input that breaks it:

```text
$ fastc prove step3a_bound.fc
PO-e5ab45bf5b  push_digit                   requires  (value >= 0) && (value <= 6553)  runtime check
PO-8bf5e2a2e4  push_digit                   requires  (c >= 48) && (c <= 57)           proven at every call site (entry check removed)
PO-23ab668eef  push_digit                   ensures   (result >= 0) && (result <= 65535) DISPROVED: c=54 result=65536 value=6553  (suggest @requires((((value * 10) + (cast(i32, c) - 48)) >= 0) && (((value * 10) + (cast(i32, c) - 48)) <= 65535)))
PO-b7cdc2044c  parse_port                   ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-c59ade5b04  find_eq                      ensures   result <= n                      runtime check
PO-db26dd38e1  port_setting                 ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-3917de8945  parse_port::call0->push_digit call_site (value >= 0) && (value <= 6553)  runtime check
PO-dbca8d4ea1  parse_port::call1->push_digit call_site (c >= 48) && (c <= 57)           proven (interval)
8 obligations: 3 proven (0 syntactic, 3 interval, 0 smt), 1 proven at call sites, 3 runtime, 0 unknown, 1 disproved
8 safety checks (overflow, division, bounds, shifts): 6 removed as proven, 2 kept
Termination: 2/2 function(s) with loops or recursion proven to terminate
  find_eq: proven to terminate
  parse_port: proven to terminate
Assumptions (5): 2 callee_runtime_check, 3 runtime_check
  fn find_eq: runtime_check PO-c59ade5b04: ensures `result <= n`: not proven, checked at runtime
  fn parse_port: callee_runtime_check push_digit@ensures[0]: the proof assumes a callee `@ensures` that is checked at its `return`, not proven
  fn parse_port: runtime_check PO-3917de8945: call_site `(value >= 0) && (value <= 6553)`: not proven, the callee's entry check stays
  fn port_setting: callee_runtime_check find_eq@ensures[0]: the proof assumes a callee `@ensures` that is checked at its `return`, not proven
  fn push_digit: runtime_check PO-23ab668eef: ensures `(result >= 0) && (result <= 65535)`: disproved, checked at runtime
What this run guarantees (V2, does not meet V3):
  - Contracts: 3 of 6 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 1 (no caller passes bad input, entry check removed for this run; header builds keep it).
  - Removed from the C as proven (can't fire): 2 contract, 6 safety.
  - Runtime checks left: 2 contract, 1 entry, 2 safety; each aborts the program if it fails.
  - Rests on 5 assumption(s) (listed above) and the trusted base.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
```

`value=6553`, `c=54` (`'6'`) gives 65536. That is not an artefact of the
solver: it is exactly what `port=65536` does. Running `step3a_bound`
shows the runtime check on the `@ensures` stopping that input:

```text
$ fastc compile step3a_bound.fc -o step3a_bound.c
$ cc step3a_bound.c -o step3a_bound
$ ./step3a_bound
8080
65535
fastc: contract violated: PO-23ab668eef: @ensures((result >= 0) && (result <= 65535)) in push_digit
```

`parse_port` already rejects 65536 after the loop, so the bug was in the
contract, not the parser. With `result <= 65539` (`step3_requires.fc`):

```text
$ fastc prove step3_requires.fc
PO-e5ab45bf5b  push_digit                   requires  (value >= 0) && (value <= 6553)  runtime check
PO-8bf5e2a2e4  push_digit                   requires  (c >= 48) && (c <= 57)           proven at every call site (entry check removed)
PO-a2052603cf  push_digit                   ensures   (result >= 0) && (result <= 65539) proven (interval)
PO-b7cdc2044c  parse_port                   ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-c59ade5b04  find_eq                      ensures   result <= n                      runtime check
PO-db26dd38e1  port_setting                 ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-3917de8945  parse_port::call0->push_digit call_site (value >= 0) && (value <= 6553)  runtime check
PO-dbca8d4ea1  parse_port::call1->push_digit call_site (c >= 48) && (c <= 57)           proven (interval)
8 obligations: 4 proven (0 syntactic, 4 interval, 0 smt), 1 proven at call sites, 3 runtime, 0 unknown, 0 disproved
8 safety checks (overflow, division, bounds, shifts): 6 removed as proven, 2 kept
Termination: 2/2 function(s) with loops or recursion proven to terminate
  find_eq: proven to terminate
  parse_port: proven to terminate
Assumptions (3): 1 callee_runtime_check, 2 runtime_check
  fn find_eq: runtime_check PO-c59ade5b04: ensures `result <= n`: not proven, checked at runtime
  fn parse_port: runtime_check PO-3917de8945: call_site `(value >= 0) && (value <= 6553)`: not proven, the callee's entry check stays
  fn port_setting: callee_runtime_check find_eq@ensures[0]: the proof assumes a callee `@ensures` that is checked at its `return`, not proven
What this run guarantees (V2, does not meet V3):
  - Contracts: 4 of 6 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 1 (no caller passes bad input, entry check removed for this run; header builds keep it).
  - Removed from the C as proven (can't fire): 3 contract, 6 safety.
  - Runtime checks left: 1 contract, 1 entry, 2 safety; each aborts the program if it fails.
  - Rests on 3 assumption(s) (listed above) and the trusted base.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
```

Three things changed:

- The overflow checks in `push_digit` are proven and removed (`6
  removed as proven`, with `cast(i32, c) - 48`, the two loop steps and
  `eq + 1`): the new `@requires` rule out overflow. The two checks kept are the bounds
  checks; step 4 deals with them.
- `parse_port` calls `push_digit`, so each `@requires` is now a
  call-site obligation owned by `parse_port`. The digit clause is
  proven at the only call (the `if` before it returned on a non-digit),
  so `push_digit`'s entry check for it is removed.
- The `value` clause is not proven: nothing stops `value` from passing
  6553 in a long input. It stays a runtime check, at the call and on
  entry to `push_digit`, and `port=99999999999` now stops there instead
  of at an overflow. (`find_eq`'s `@ensures` is still a runtime check;
  step 4 deals with it.)

```text
$ fastc compile step3_requires.fc -o step3_requires.c
$ cc step3_requires.c -o step3_requires
$ ./step3_requires
8080
65535
-1
-1
-1
-1
fastc: contract violated: PO-e5ab45bf5b: @requires((value >= 0) && (value <= 6553)) in push_digit
```

## Step 4: guard the loop, give it an invariant, bound the lengths

Three changes in `step4_loops.fc`. First, `parse_port` rejects a number
before it grows past what `push_digit` accepts (and says that its `end`
fits the slice; see the third change):

```fastc
// Append one decimal digit (an ASCII byte '0'..'9') to `value`.
@requires((value >= 0) && (value <= 6553))
@requires((c >= 48) && (c <= 57))
@ensures((result >= 0) && (result <= 65539))
fn push_digit(value: i32, c: u8) -> i32 {
    return ((value * 10) + (cast(i32, c) - 48));
}

// Parse the port number in s[start..end). Returns -1 if the text is
// empty, has a non-digit, or is above 65535.
@requires(end <= s.len)
@ensures((result >= -1) && (result <= 65535))
fn parse_port(s: slice(u8), start: usize, end: usize) -> i32 {
    if (start >= end) {
        return -1;
    }
    let value: i32 = 0;
    let i: usize = start;
    while (i < end) {
        let c: u8 = at(s, i);
        if ((c < cast(u8, 48)) || (c > cast(u8, 57))) {
            return -1;
        }
        if (value > 6553) {
            return -1;
        }
        value = push_digit(value, c);
        i = (i + cast(usize, 1));
    }
    if (value > 65535) {
        return -1;
    }
    return value;
}
```

No invariant is needed for `value`: the interval tier works out that
`value` stays in `0..65539` (`push_digit`'s `@ensures` bounds it after
each call), and the new `if` gives `value <= 6553` at the call.

Second, `find_eq` gets an `@invariant`. When the loop ends, `i < n` is
false; with `i <= n` at the head of every iteration, `i == n`, and the
`@ensures` follows:

<!-- doc-test: verdicts -->
```fastc
// Index of the first '=' in s[0..n), or n if there is none.
@requires(n <= s.len)
@ensures(result <= n)
fn find_eq(s: slice(u8), n: usize) -> usize {
    let i: usize = cast(usize, 0);
    @invariant(i <= n)
    while (i < n) {
        if (at(s, i) == cast(u8, 61)) {
            return i;
        }
        i = (i + cast(usize, 1));
    }
    return i;
}
```

```text
find_eq requires[0] runtime
find_eq ensures[0] proven smt
find_eq invariant_entry[0] proven smt
find_eq invariant_preserved[0] proven smt
```

An invariant is itself two obligations: it holds on entry, and one
iteration preserves it. Both are proven.

Third, the bounds checks. `at(s, i)` traps unless `i < s.len`, and
`s.len` (a slice's length, since fastC 1.4) can be named in a contract.
`find_eq` reads `s` below `n`, and `parse_port` below `end`, so each
says that the length it is given fits the slice: `@requires(n <=
s.len)` above, and `@requires(end <= s.len)` on `parse_port`. Then
`i < n <= s.len` proves every index in bounds. `port_setting` passes its
own `n` on to both, so it states the same `@requires(n <= s.len)`, and
`show` now asks for the whole line, `port_setting(s, s.len)`, so `main`
passes just the byte literals.

Now every obligation is proven, the bounds checks included (the 5 `runtime` in the count are the `@requires`, whose entry checks are removed because every call site proves them):

```text
$ fastc prove step4_loops.fc
PO-e5ab45bf5b  push_digit                   requires  (value >= 0) && (value <= 6553)  proven at every call site (entry check removed)
PO-8bf5e2a2e4  push_digit                   requires  (c >= 48) && (c <= 57)           proven at every call site (entry check removed)
PO-a2052603cf  push_digit                   ensures   (result >= 0) && (result <= 65539) proven (interval)
PO-f77017407b  parse_port                   requires  end <= s.len                     proven at every call site (entry check removed)
PO-b7cdc2044c  parse_port                   ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-8fe6563785  find_eq                      requires  n <= s.len                       proven at every call site (entry check removed)
PO-c59ade5b04  find_eq                      ensures   result <= n                      proven (smt)
PO-6a1d717c47  find_eq                      invariant_entry i <= n                           proven (smt)
PO-a54c402618  find_eq                      invariant_preserved i <= n                           proven (smt)
PO-1cdd55e9f2  port_setting                 requires  n <= s.len                       proven at every call site (entry check removed)
PO-db26dd38e1  port_setting                 ensures   (result >= -1) && (result <= 65535) proven (interval)
PO-3917de8945  parse_port::call0->push_digit call_site (value >= 0) && (value <= 6553)  proven (interval)
PO-dbca8d4ea1  parse_port::call1->push_digit call_site (c >= 48) && (c <= 57)           proven (interval)
PO-e64c60a4e6  port_setting::call0->find_eq call_site n <= s.len                       proven (smt)
PO-32f551ddcc  port_setting::call1->parse_port call_site n <= s.len                       proven (smt)
PO-ac9adc1eb4  show::call0->port_setting    call_site s.len <= s.len                   proven (smt)
16 obligations: 11 proven (0 syntactic, 5 interval, 6 smt), 5 proven at call sites, 0 runtime, 0 unknown, 0 disproved
8 safety checks (overflow, division, bounds, shifts): 8 removed as proven, 0 kept
Termination: 2/2 function(s) with loops or recursion proven to terminate
  find_eq: proven to terminate
  parse_port: proven to terminate
What this run guarantees (V2, meets V3):
  - Contracts: 11 of 11 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 5 (no caller passes bad input, entry check removed for this run; header builds keep it).
  - Removed from the C as proven (can't fire): 5 contract, 8 safety.
  - Runtime checks left: none in the bodies the verifier models.
  - Assumptions: none listed; the trusted base still applies.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
```

The `requires` lines count as `runtime` in the summary because a
precondition is always the caller's to prove, but each says `proven at
every call site (entry check removed)`: no check is left for them in
the C. The safety-check line counts all eight checks, the two bounds
checks included, as removed.

## Step 5: find what the contracts don't say

Everything is proven, but proven contracts can still be weak. `fastc
mutate` changes the body of each function whose `@ensures` are all
proven (flip a comparison, change a constant by one, return a parameter
instead, ...) and re-proves. A mutant that still proves is a change the
contract does not rule out:

```text
$ fastc mutate step4_loops.fc --function push_digit
push_digit: 8 mutants: 6 killed, 2 survived, 0 inconclusive, 0 stillborn; score 75% (6/8)
  SURVIVED push_digit#2 return-parameter (line 12): return `value` instead of `((value * 10) + (cast(i32, c) - 48))`
    @@ -12 +12 @@
    -    return ((value * 10) + (cast(i32, c) - 48));
    +    return value;
    still proven: @ensures((result >= 0) && (result <= 65539)) [PO-a2052603cf]
  SURVIVED push_digit#4 constant (line 12): constant `10` - 1 (to `9`)
    @@ -12 +12 @@
    -    return ((value * 10) + (cast(i32, c) - 48));
    +    return ((value * 9) + (cast(i32, c) - 48));
    still proven: @ensures((result >= 0) && (result <= 65539)) [PO-a2052603cf]
1 function(s) mutated: 6 killed, 2 survived; mutation score 75%
Each survivor is a change to the body that the contract does not rule out. Strengthen the @ensures (ask before changing a contract), or confirm the behaviour really is unspecified.
```

`return value;` and `value * 9` both satisfy `0 <= result <= 65539`.
The range was all the callers needed for their proofs, but it does not
say what `push_digit` computes. `step5_mutate.fc` says it exactly:

```fastc
// Append one decimal digit (an ASCII byte '0'..'9') to `value`.
@requires((value >= 0) && (value <= 6553))
@requires((c >= 48) && (c <= 57))
@ensures(result == ((value * 10) + (cast(i32, c) - 48)))
fn push_digit(value: i32, c: u8) -> i32 {
    return ((value * 10) + (cast(i32, c) - 48));
}
```

```text
$ fastc mutate step5_mutate.fc --function push_digit
push_digit: 8 mutants: 8 killed, 0 survived, 0 inconclusive, 0 stillborn; score 100% (8/8)
1 function(s) mutated: 8 killed, 0 survived; mutation score 100%
```

The other three functions score low, and that is expected:

```text
$ fastc mutate step5_mutate.fc | grep -E '^[a-z_]+: '
push_digit: 8 mutants: 8 killed, 0 survived, 0 inconclusive, 0 stillborn; score 100% (8/8)
parse_port: 47 mutants: 0 killed, 33 survived, 14 inconclusive, 0 stillborn; score 0% (0/33)
find_eq: 17 mutants: 2 killed, 12 survived, 3 inconclusive, 0 stillborn; score 14% (2/14)
port_setting: 13 mutants: 0 killed, 11 survived, 2 inconclusive, 0 stillborn; score 0% (0/11)
```

Their contracts only bound the result. (`find_eq` kills two mutants
since 1.6, when the verifier began to model the elements of a slice: a
mutant's counterexample is then a run of the program rather than
inconclusive.) Saying that `parse_port` returns *the number the digits
spell* needs the bytes of `s` in the contract. Since 1.6 a contract can
read them, `at(s, i)`, and quantify over them (see
[Contracts](../language/contracts.md#bounded-quantifiers)), but that
contract is a recursive definition of a number, which is outside what
fastC states. Those behaviours are covered by the inputs `main` runs,
not by proof.

## Step 6: V3

`@verify(V3)` on a function makes its build fail unless every
`@ensures`, `@invariant` and call-site obligation in it is proven
(see [Verification levels](../cli/prove.md#verification-levels)). `step6_v3.fc`
puts it on all four parser functions; nothing else changes:

```text
$ fastc prove step6_v3.fc
PO-e5ab45bf5b  push_digit                   requires  (value >= 0) && (value <= 6553)  proven at every call site (entry check removed)  [V3]
PO-8bf5e2a2e4  push_digit                   requires  (c >= 48) && (c <= 57)           proven at every call site (entry check removed)  [V3]
PO-273a20c40a  push_digit                   ensures   result == ((value * 10) + (cast(i32, c) - 48)) proven (smt)  [V3]
PO-f77017407b  parse_port                   requires  end <= s.len                     proven at every call site (entry check removed)  [V3]
PO-b7cdc2044c  parse_port                   ensures   (result >= -1) && (result <= 65535) proven (interval)  [V3]
PO-8fe6563785  find_eq                      requires  n <= s.len                       proven at every call site (entry check removed)  [V3]
PO-c59ade5b04  find_eq                      ensures   result <= n                      proven (smt)  [V3]
PO-6a1d717c47  find_eq                      invariant_entry i <= n                           proven (smt)  [V3]
PO-a54c402618  find_eq                      invariant_preserved i <= n                           proven (smt)  [V3]
PO-1cdd55e9f2  port_setting                 requires  n <= s.len                       proven at every call site (entry check removed)  [V3]
PO-db26dd38e1  port_setting                 ensures   (result >= -1) && (result <= 65535) proven (interval)  [V3]
PO-3917de8945  parse_port::call0->push_digit call_site (value >= 0) && (value <= 6553)  proven (interval)  [V3]
PO-dbca8d4ea1  parse_port::call1->push_digit call_site (c >= 48) && (c <= 57)           proven (interval)  [V3]
PO-e64c60a4e6  port_setting::call0->find_eq call_site n <= s.len                       proven (smt)  [V3]
PO-32f551ddcc  port_setting::call1->parse_port call_site n <= s.len                       proven (smt)  [V3]
PO-ac9adc1eb4  show::call0->port_setting    call_site s.len <= s.len                   proven (smt)
16 obligations: 11 proven (0 syntactic, 4 interval, 7 smt), 5 proven at call sites, 0 runtime, 0 unknown, 0 disproved
8 safety checks (overflow, division, bounds, shifts): 8 removed as proven, 0 kept
Termination: 2/2 function(s) with loops or recursion proven to terminate
  find_eq: proven to terminate
  parse_port: proven to terminate
What this run guarantees (V2, meets V3):
  - Contracts: 11 of 11 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 5 (no caller passes bad input, entry check removed for this run; header builds keep it).
  - Removed from the C as proven (can't fire): 5 contract, 8 safety.
  - Runtime checks left: none in the bodies the verifier models.
  - Assumptions: none listed; the trusted base still applies.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
$ echo $?
0
```

`fastc compile` checks the same thing and fails the build if a V3
obligation is not proven. Here it passes, and the C shows what is left:

```text
$ fastc compile step6_v3.fc -o step6_v3.c
$ grep -c fc_contract_fail step6_v3.c
0
$ grep -c 'fc_trap();' step6_v3.c
0
```

No contract check is left in the C, and no `fc_trap()`: the overflow
checks and the bounds checks on `at(s, i)` were all proven. Since 1.6
(RFC 0014) V3 requires that: a V3 build fails while any
safety check is unproven, so no runtime trap is left in V3 code. For
comparison, `push_digit` compiles to a single unchecked expression:

```text
$ grep -A4 'int32_t push_digit(int32_t value, uint8_t c) {' step6_v3.c | grep -v '^#line'
FC_INTERNAL int32_t push_digit(int32_t value, uint8_t c) {
    int32_t __ensures_result = ((((value * 10)) + ((((int32_t)c) - 48))));
    return __ensures_result;
}
```

The program behaves as before, except that the long input is now
rejected instead of stopping the program:

```text
$ cc step6_v3.c -o step6_v3
$ ./step6_v3
8080
65535
-1
-1
-1
-1
-1
$ echo $?
0
```

## What is left, and why

- **The bounds checks rest on `n <= s.len`.** They were removed because
  every call proves the length it passes fits the slice (`show` passes
  `s.len` itself). With a C header (see the next point) a C caller
  could pass a larger `n`, and the entry check on `n <= s.len` would
  stay to stop it. A slice's `len` is trusted to describe its data: a
  slice made by C code carries whatever length C gave it (known
  limitation 8 in the
  [threat model](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#known-holes)).
  Before fastC 1.4 a slice's length could not be named, so the two
  bounds checks stayed, and `fastc prove` left them out of its count
  ([#168](https://github.com/fastc-lang/fastC/issues/168)).
- **Entry checks depend on how the code is built.** The `@requires`
  entry checks were removed because every call is a proven direct call
  and nothing else can enter `push_digit`. With a C header
  (`--emit-header`, and every `fastc build`), any C code could call it,
  so the entry checks stay. See *Contracts* in the threat model.
- **What is proven is the contracts, no more.** `parse_port`'s
  `@ensures` bounds its result but does not say it is the right number
  (step 5). Proofs are partial correctness: they don't show that a loop
  terminates. And "proven" means Z3, or the syntactic or interval tier,
  said so; the trusted components are listed in the threat model.

## See also

- [`fastc prove` and obligations](../cli/prove.md)
- [What proofs guarantee](../language/what-proofs-guarantee.md)
- [`fastc mutate`](../cli/mutate.md)
- [Contracts](../language/contracts.md),
  [Refinement types and invariants](../language/refinements.md) and the
  [Contracts cookbook](../language/contracts-cookbook.md)
