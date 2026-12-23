# RFC: Termination: `@decreases`, `@terminates` and `require_termination`

- Author(s): fastC maintainers
- Discussion: [#294](https://github.com/fastc-lang/fastC/issues/294)
- Status: draft (implemented for 1.6 on the `feat/294-termination` branch for review)

## Summary

Proofs in fastC have been about partial correctness: a function that loops forever never violates its `@ensures`. This RFC adds what turns that into total correctness for the code that asks for it:

1. **`@decreases(e1, ..., en)`** on a `while` or `for` loop, and on a recursive function: a measure, a tuple of integer expressions compared lexicographically, that is non-negative where it is compared and gets strictly smaller on every iteration or recursive call. The verifier proves it (Z3 over VIR); it is never a runtime check.
2. **Measures for free.** A loop without `@decreases` whose condition is a comparison (`i < n`, `i >= lo`, or the first conjunct of an `&&` chain starting with one) gets the measure the comparison gives. A counted loop (`while (i < n) { ...; i = i + 1; }`, `for (...; i < n; i = i + 1)`) is proven by a syntactic rule without a solver.
3. **`@terminates`** on a function claims it always returns (or traps): its loops and recursion are proven, it makes no call through a function pointer, and everything it calls is proven to terminate too. `extern` functions are assumed to return, and listed. An unproven claim fails the build at every level, like `@panics(never)`.
4. **`[verification] require_termination = true`** makes V3 require every function to be proven to terminate. It is part of the approved gate policy (#229): turning it off is a relaxation the spec gate reports.

```fastc
@requires(a >= 0)
@requires(b >= 0)
fn gcd(a: i32, b: i32) -> i32 {
    @invariant(a >= 0)
    @invariant(b >= 0)
    @decreases(b)
    while (b != 0) {
        let t: i32 = b;
        b = a % b;
        a = t;
    }
    return a;
}

@terminates
@requires(m >= 0)
@requires(n >= 0)
@ensures(result >= 1)
@decreases(m, n)
fn ackermann(m: i32, n: i32) -> i32 {
    if (m == 0) {
        return n + 1;
    }
    if (n == 0) {
        return ackermann(m - 1, 1);
    }
    return ackermann(m - 1, ackermann(m, n - 1));
}
```

## Motivation

"What proofs never cover" lists termination first: a proven `@ensures` says what holds *if* the function returns. A loop that never ends satisfies every postcondition. Agents write loops with off-by-one steps, conditions that never become false and counters that wrap; those are exactly the bugs a contract proof does not see. Power of 10 rule 2 (P10-002) asks for loop bounds but checks only the syntax (`while (true)` is flagged, `while (i != n) { i = i + 2; }` is not). Dafny, F\*, Why3 and Verus all have `decreases`; fastC needs the syntax before the 2.0 grammar freeze (#244).

## Design

### Syntax

```text
loop      ::= ( '@invariant' '(' expr ')' | '@decreases' '(' measure ')' )* ( while | for )
fn_attr   ::= ... | '@decreases' '(' measure ')' | '@terminates'
measure   ::= expr ( ',' expr )*
```

A loop takes at most one `@decreases`, in any order with its `@invariant`s; a function at most one. Each component is a specification expression (no calls, like an `@invariant`) of an integer type. On a loop it may read anything in scope at the loop head, ghost variables included; on a function, its parameters. `@terminates` is a flag. `fastc fmt` prints a loop's invariants first, then its `@decreases`, and a function's `@decreases` after its `@ensures`.

**Tree-sitter grammar.** Two new attribute tokens, `@decreases` (with a parenthesised, comma-separated expression list) and `@terminates` (a bare flag), in the two places attributes go: before `fn` (with the other function attributes) and before `while` / `for` (with `@invariant`).

### Semantics of a measure

Components are compared lexicographically at their own types: the first component that differs decides, and it must be smaller (`<` at its type). A measure is checked where it is compared:

- **A loop with `@decreases(m)`.** Two obligations. `decreases_bound`: `m` is defined (evaluating it does not trap) where each iteration's body starts, and every component is `>= 0` at each back edge (an iteration that goes around again started with a non-negative measure). `decreases_step`: at every back edge (the end of the body and step, or a `continue` and the step), `m` is lexicographically below its value where the iteration's body started. Together: the measures of the iterations that go around again form a strictly decreasing sequence of non-negative tuples, which is finite.
- **A loop without one** whose condition gives `lo < hi` (or `<=`, or `hi > lo`, `hi >= lo`): one `decreases_step` obligation for the gap `hi - lo`, without arithmetic (nothing to overflow): at every back edge `lo` has not gone down, `hi` has not gone up, and one of them moved. While the body runs the gap is positive (`<`) or non-negative (`<=`), as unbounded integers, so it can't shrink forever.
- **The counted-loop rule** (no solver, no VIR model needed, so it covers bodies with `unsafe` blocks and pointers): a strict comparison `x < e` / `e > x` with the integer counter `x` stepped `x = x + 1` (or `x > e` with `x = x - 1`) exactly once on every path to a back edge (a `continue` counts as one), `e` built from literals, constants, locals the loop never assigns and a slice's `.len`, nothing in the loop redeclaring `x`, and no address taken of `x` or of anything `e` reads. While the body runs `x < e <= MAX`, so `x + 1` cannot wrap or overflow; the gap drops by one per iteration.
- **A recursive function.** The call graph's strongly connected components with a cycle (a function calling itself, or a cycle through several) are recursive. Every function of one needs a `@decreases` over its parameters, all with the same number and types of components. At each call into the cycle, a `decreases_call` obligation: the caller's measure on entry is defined, non-negative, and lexicographically above the callee's measure over the arguments, on every path that reaches the call. A function in a cycle without a measure is not proven.

### Verdicts

Each function gets a verdict, `proven` or `not_proven`, with what blocks it (`loop`, `recursion`, `indirect_call`, `callee`, `level`) and what it assumes (`ffi: name` for each C function it reaches, which is assumed to return; `prelude: name` for a trusted prelude claim, below). A function is proven when its own loops and recursive calls are, it calls nothing through a function pointer, every fastC function it calls is proven (a callee's failure reaches its callers), and, if it has `@requires`, it runs at V1 or above (the proofs assume the `@requires` on entry; V0 does not check them).

**The prelude** is not discharged, so its loops count only when the counted-loop rule proves them. A prelude function may say `@terminates` where the rules can't prove it (a loop up to the NUL of a C string, digit loops, scanning flags); that claim is trusted, like the prelude's contracts, and every verdict that relies on it lists `prelude: name (trusted @terminates)`.

### Counterexamples

A recursive call's obligation has no loop in its way, so a Z3 model is a real input. A loop's obligation goes through the loop's havoc, so Z3's model is only a state the invariants allow. It is reported **disproved** only when running the function (the reference evaluator, `vir/eval.rs`, watching the loop's measure) on the model's inputs, or on a few small and extreme ones, breaks the measure; those inputs are the counterexample. Otherwise the obligation is `not_proven`.

### Gates

| What | Fails the build |
|---|---|
| `@terminates` not proven | at every level (`fastc build`, `fastc compile`) |
| a written `@decreases` with an unproven obligation | at V3 (it has no runtime check to fall back on; `allow_unknown` does not accept it) |
| `require_termination = true` | at V3, every user function not proven to terminate |

P10-002 accepts a loop with a `@decreases` (its measure is its bound).

### Reports

- `discharge.json` / `fastc prove --output-format json`: a `termination` object (only when a user function has a loop, recursion or `@terminates`): `functions_with_loops_or_recursion` and `functions` counts, `library_functions_with_loops_or_recursion` (`proven`, `trusted`, `total`), `obligations` (`kind` `decreases_bound` / `decreases_step` / `decreases_call`, `status`, `tier`, `detail`: `explicit measure`, `inferred measure` or `counted loop`, `counterexample`) and `verdicts`. The verdict gains `termination_blocking` and `require_termination`.
- `fastc prove` text: a `Termination: N/M` block.
- The assumptions ledger: kind `termination`, subject `assumed` for every function not proven to terminate (its proofs are partial correctness), and `ffi: f` for what a `@terminates` claim assumes. A `@panics(never)` function proven to terminate no longer lists `termination` under `panics_assumes`.
- `fastc review`: a `Termination` line per function with a loop, recursion or claim. The LSP hover: **termination:** proven, or what blocks it.

## Verification and soundness

Nothing a measure says reaches the C: lowering ignores it, so an unproven measure cannot remove a check. A proof of termination assumes what every fastC proof assumes (the `@requires` on entry, code that ran did not trap, callee `@ensures` that hold whenever execution continues), and a trap is a way to stop, not divergence. What stays outside: C functions (assumed to return, listed), trusted prelude claims (listed), the stack (deep recursion can still overflow it; `@panics(never)` lists `stack`), and anything reached through a function pointer (never proven). Concurrency is out of scope.

Tests: `tests/termination.rs` (a generator of loops with random conditions, steps and measures: a proven measure must hold on every run of the reference evaluator, a function proven to terminate must end within a fuel bound on small inputs, and the generator must produce both proofs and disproofs), adversarial cases 220-230 (a growing measure, a negative one, `<=` on a `u8` up to 255, a `continue` that skips the step, a double step that wraps, a bound that grows, a counter reset through a pointer, an unmeasured recursion, mutual recursion with one measure, `@terminates` through a function pointer or over a callee that loops), and fault-injection faults (`term-*` in `fault.rs`).

## Fit with DIRECTION.md

Proof outcomes must be explicit: termination moves from "never covered" to "covered where proven, listed where assumed". The syntax is small, additive, and written where the reader looks (before the loop or the function).

## Compatibility

Additive. `@decreases` and `@terminates` are new tokens; programs without them compile to the same C. `@nodiverg` stays an unchecked documentation flag; `@terminates` is the checked claim. Reports gain a `termination` section and the ledger a `termination` kind (both unreleased before 1.6). `require_termination` defaults to `false`, and the recorded gate policy only mentions it when set, so existing `specs.lock` hashes are unchanged.

## Cost

Per loop, one or two small Z3 queries (none for a counted loop), and one per recursive call; the whole-program call graph is linear. Prelude functions get no queries. Measured on the 113 example programs: 39 of the 69 functions with loops or recursion are proven to terminate with no annotation (36 of the 60 loops by the counted-loop rule or an inferred measure); with `@decreases` added to the recursive examples and Euclid's algorithm, 52 of 69 (46 of 60 loops, 7 of 11 recursive functions), and 173 of all 213 user functions. Of the prelude's 85 functions with loops or recursion (as instantiated in a small program), 47 are proven by the rules and 12 more carry a trusted `@terminates`.

## Alternatives

- **Runtime-checked measures** (trap when a measure fails to decrease): turns divergence into a trap, but adds code to every loop and gives no proof. Possible later as an opt-in.
- **Fuel / iteration limits**: changes semantics.
- **Requiring a measure on every loop**: too noisy; the inferred measures and the counted-loop rule cover most loops.
- **Bounding measures on entry** (each iteration starts with a non-negative measure) rather than where the loop goes around again: rejects `factorial(-1)`-style inputs that never recurse, and needs extra `@requires`.

## Unresolved questions

- Should `@nodiverg` become an alias of `@terminates` at 2.0?
- Termination of `vec::map` and other higher-order prelude functions needs effects on function pointers (`fn(...) @terminates`).
