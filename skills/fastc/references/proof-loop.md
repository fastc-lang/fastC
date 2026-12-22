# The proof loop, worked through

## 1. A postcondition that does not hold

<!-- guide:loop -->
## The proof loop

`fastc verify` runs all of it; the steps, one at a time:

1. `fastc prove --level V3` (`--output-format json` for JSON). Exit code 1 means something is
   disproved or blocks V3. `fastc obligations --unresolved` lists only what
   is not proven.
2. For each `disproved` obligation read the `counterexample` (inputs that
   break it) and the `suggestion` (a `@requires` Z3 checked). Fix the body,
   or add the suggestion to your own function when the counterexample is an
   input it should not accept. A `call_site` obligation is the caller's:
   guard the call (`if x > 0 { f(x); }`) or give the caller that `@requires`.
3. Repeat until nothing is `disproved` and the V3 `verdict` has `passes:
   true`.

`runtime` is not a failure below V3: the check stays in the C. At V3 every
obligation except a `@requires` must be `proven`, and (since 1.6) every
safety check too (`overflow`, `div_by_zero`, `bounds`, `shift`): no runtime
trap may remain, so `i % len` "meeting" `@ensures(result < len)` by
trapping on `len == 0` fails. A `call_site` left `runtime` blocks, stdlib
calls (`vec::get`) included; its `reason` says why (guard the call, or take
the vector as a `ref(Vec[T])` parameter). Exclude a blocking check's inputs
with a guard or a `@requires` you may add, or report its ID; a
`residual_trap` is an unmodelled body. Never set `allow_runtime_checks` or
`allow_unknown` to get a pass. Loops need
`@invariant` clauses for anything that relates variables across
iterations. `unknown` (Z3's resource limit, already retried at 16x): follow
its `expensive` hint; `"timed_out": true` means a
busy machine, run it again. Below V3 a safety check left `runtime`
never fails `fastc prove`.

Report outcomes, not "verified" alone (`fastc prove` / `verify` end
with them; `guarantees` in JSON): a proven `@ensures` holds at every
return; a removed safety check can't trap, a kept one may abort; V3 =
every goal and safety check proven; `@panics(never)` = no trap on inputs
meeting `@requires`; an entailed `@example` is pinned down by the spec.
Name the `assumptions` ("V3 passes, assuming `getpid` (extern)"), never
add one to pass. A proof says the code meets the contract, not that the
contract is right ([outcomes.md](outcomes.md)).
If `fastc assumptions --baseline FILE` fails in CI, report the new
assumption; refreshing it is the user's call. Worked examples below; JSON fields:
[obligations-json.md](obligations-json.md).
**Counting.** Bound a counter by what was consumed, so its `+=` can't
overflow: `@invariant(count <= cast(i64, i))` over the loop index, and on a
helper that returns a count, `@ensures(result <= cast(i64, end - start))`
(two clauses, not one with `&&`). Every length is at most `isize::MAX`, so
the cast keeps its value; a caller may assume the helper's clause.

<!-- /guide -->


<!-- expect-prove: disproved -->
```fastc
@requires(balance >= 0)
@requires(amount >= 0)
@ensures(result >= 0)
fn transfer(balance: i32, amount: i32) -> i32 {
    return (balance - amount);
}

fn main() -> i32 {
    return transfer(10, 3);
}
```

`fastc prove transfer.fc --output-format json` exits 1. The relevant entry:

```json
{"id": "PO-40be07478c", "function": "transfer", "clause": "ensures", "index": 0,
 "status": "disproved", "goal": "result >= 0",
 "suggestion": {"requires": "((balance - amount)) >= 0"},
 "counterexample": {"amount": 268697602, "balance": 0, "result": -268697602}}
```

Read it as: with `balance = 0` and a positive `amount`, the function returns
a negative number, so `result >= 0` is false. The exact numbers Z3 picks
vary; the shape of the problem does not.

The specification says a transfer never goes negative, so the bug is that
`transfer` accepts an `amount` larger than `balance`. The suggested
precondition is equivalent to `amount <= balance`; add it:

<!-- expect-prove: pass -->
```fastc
@requires(balance >= 0)
@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
fn transfer(balance: i32, amount: i32) -> i32 {
    return (balance - amount);
}

fn main() -> i32 {
    return transfer(10, 3);
}
```

Re-run: `PO-40be07478c` is now `proven` (tier `smt`) and the exit code is 0.
The ID did not change, because it is derived from the function, the clause
kind and the clause text, so you can track it across edits.

What you must **not** do without asking: change the `@ensures` to something
that happens to hold (for example `result <= balance`) or delete it. That
makes the check pass by changing what the code promises.

## 2. A call site that breaks a precondition

<!-- expect-prove: disproved -->
```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return (value / divisor);
}

fn ratio(x: i32) -> i32 {
    return safe_div(100, x);
}

fn main() -> i32 {
    return ratio(4);
}
```

`fastc prove` reports `ratio::call0->safe_div  call_site  x != 0  DISPROVED: x=0`.
`ratio` passes its argument straight through, so it has to promise the same
thing. Add the precondition to the caller:

<!-- expect-prove: pass -->
```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return (value / divisor);
}

@requires(x != 0)
fn ratio(x: i32) -> i32 {
    return safe_div(100, x);
}

fn main() -> i32 {
    return ratio(4);
}
```

Now the call inside `ratio` is proven by Z3 (the caller's `@requires` is an
assumption), and the new obligation in `main` (`4 != 0`) is proven
syntactically. The problem has moved up to the place where the value is
known, which is the point.

Do not remove `@requires(divisor != 0)` from `safe_div` to make the report
clean: that is loosening a contract and needs the user's approval.

When the caller can't promise `x != 0`, guard the call instead. The branch
condition is an assumption at the call site, so this passes too:

<!-- expect-prove: pass -->
```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return (value / divisor);
}

fn ratio(x: i32) -> i32 {
    if (x != 0) {
        return safe_div(100, x);
    }
    return 0;
}

fn main() -> i32 {
    return ratio(4);
}
```

Prefer the `@requires` when the value comes from a caller that can check
it; prefer the guard when `0` is a real input.

## 3. Let the compiler add what it can prove

When V3 is blocked, `fastc verify` and `fastc prove --level V3` list
proven suggestions: loop `@invariant`s, exact `@ensures` of helpers, and
`@requires` on your own functions without a contract. Each was proven to
unblock something before it is shown. `fastc fix --v3 --write FILE` adds
them; it never changes a contract.

## 4. When to stop and ask

- The counterexample is an input the function is supposed to handle, and
  the only way to pass is to change an `@ensures`.
- The `suggestion` would forbid inputs real callers pass.
- A call site stays disproved even though the code guards it (for example,
  the guard is inside a loop, which is not modelled yet).
- An obligation stays `unknown` (it was already retried at 16 times the limit) after you followed its `expensive` hint.

Quote the obligation ID, the goal and the counterexample when you ask.
