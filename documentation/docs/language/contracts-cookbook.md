# Contracts cookbook

[Contracts](contracts.md) explains the syntax and the discharge tiers.
This page is a set of recipes: for a common intent, the clause to write,
a complete program that compiles with fastC 1.0, and what fastC 1.0
does with the clause: prove it, or keep it as a runtime check.

Every `fastc` block on this page is compiled in CI, and the verdicts
and runtime messages shown below are checked against the real compiler
(see [How this page is tested](#how-this-page-is-tested)). If a recipe
says "proven", it is proven by the current release.

## Before you start

Three facts about fastC 1.0 shape every recipe:

- **Every clause is checked.** A clause that is not proven stays in the
  program as a runtime check. A failing check prints
  `fastc: contract violated: <clause> in <function>` on stderr and
  aborts. Release builds keep the checks.
- **Proof is opt-in.** The syntactic tier always runs. The SMT tier (Z3)
  runs only with `fastc compile --prove`, and only if `z3` is on `PATH`.
  `fastc build` does not run Z3 in 1.0.
- **What Z3 can see is small.** Clauses may use parameters, `result`,
  integer and boolean literals, `+`, `-`, `*` by a constant, comparisons,
  `&&`, `||` and `!`. A postcondition can only use the body if the body
  is a single `return <expr>;` over that same subset. Unsigned
  arithmetic is never sent to Z3 (see [THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md)).

To see the verdicts for any recipe, save it as `main.fc` and run:

```bash
fastc compile main.fc -o main.c --prove --discharge-output=discharge.json
jq -r '.obligations[] | [.function, "\(.clause)[\(.index)]", .status, .tier // empty] | join(" ")' discharge.json
cc main.c -o main && ./main
```

The verdict listings below are the output of that `jq` line.

## 1. Reject a negative input

**Problem.** A function takes a signed count that must not be negative.

**Pattern.** `@requires(n >= 0)` on the parameter. Callers that pass a
negative value are buggy, so the program should stop rather than
continue with a nonsense value.

<!-- doc-test: verdicts run-stderr -->
```fastc
@requires(n >= 0)
fn blocks_needed(n: i64) -> i64 {
    return (n / cast(i64, 512));
}

fn main() -> i32 {
    let a: i64 = blocks_needed(cast(i64, 4096));
    let b: i64 = blocks_needed(cast(i64, -1));
    return cast(i32, (a + b));
}
```

```text
blocks_needed requires[0] runtime
```

**What fastC 1.0 does.** A precondition is not true for every
possible argument, so Z3 cannot prove it on its own, and the check stays
at the top of `blocks_needed`. There are no `call_site` entries: the
call-site pass only looks at calls whose arguments are in the provable
subset, and `cast(...)` is not. The second call violates the clause,
and the program stops:

```text
fastc: contract violated: @requires(n >= 0) in blocks_needed
```

## 2. Bound an input, and promise a range back

**Problem.** A setting is only meaningful in a range, and callers want
to know the range of the result.

**Pattern.** One `@requires` per bound and one `@ensures` per bound.
Separate clauses are discharged separately and report separately.

<!-- doc-test: verdicts -->
```fastc
@requires(level >= 0)
@requires(level <= 9)
@ensures(result >= 10)
@ensures(result <= 19)
fn window_bits(level: i32) -> i32 {
    return (level + 10);
}

fn main() -> i32 {
    return window_bits(6);
}
```

```text
window_bits requires[0] runtime
window_bits requires[1] runtime
window_bits ensures[0] proven smt
window_bits ensures[1] proven smt
main::call0->window_bits call_site[0] proven syntactic
main::call1->window_bits call_site[1] proven syntactic
```

**What fastC 1.0 does.** The body is a single `return` over linear
arithmetic, so Z3 sees `result = level + 10` and, assuming the two
preconditions, proves both postconditions. Their runtime checks are
removed from the generated C. The preconditions stay checked at entry.
At the call site the argument is the literal `6`, so `6 >= 0` and
`6 <= 9` fold to `true` syntactically. In 1.0 that is reported but the
callee's own check still runs (see [recipe 10](#10-a-guard-in-the-caller-is-not-a-precondition)).

## 3. Unsigned parameters: `>= 0` says nothing

**Problem.** You want to say "a non-negative length" about a `u32`.

**Pattern.** Don't. An unsigned value is always `>= 0`, so the clause
is proven, and it is proven because it is empty. State the bound you
actually rely on, usually an upper one.

<!-- doc-test: verdicts -->
```fastc
@requires(n >= 0)
fn vacuous(n: u32) -> u32 {
    return n;
}

@requires(n <= 4096)
fn page_bytes(n: u32) -> u32 {
    return n;
}

fn main() -> i32 {
    let a: u32 = vacuous(cast(u32, 7));
    let b: u32 = page_bytes(cast(u32, 7));
    return cast(i32, (a + b));
}
```

```text
vacuous requires[0] proven syntactic
page_bytes requires[0] runtime
```

**What fastC 1.0 does.** The syntactic tier knows `n` is unsigned and
folds `n >= 0` to `true`; the check is removed and nothing was gained.
A proven clause in `discharge.json` is only as useful as the clause
itself: review what a contract says, not only whether it is proven.

## 4. Unsigned wraparound in a postcondition

**Problem.** `@ensures(result >= x)` on `x + y` looks obviously true.

**Pattern.** Recognise that it is false for unsigned types. fastC's
signed arithmetic traps on overflow, but unsigned arithmetic wraps
(as in C), so `4000000000 + 500000000` on `u32` is `205032704`.

<!-- doc-test: verdicts run-stderr -->
```fastc
@ensures(result >= x)
fn add_sizes(x: u32, y: u32) -> u32 {
    return (x + y);
}

fn main() -> i32 {
    let big: u32 = add_sizes(cast(u32, 4000000000), cast(u32, 500000000));
    return cast(i32, (big % cast(u32, 2)));
}
```

```text
add_sizes ensures[0] runtime
```

```text
fastc: contract violated: @ensures(result >= x) in add_sizes
```

**What fastC 1.0 does.** The obligation does arithmetic on unsigned
values, so it is not proven, and the runtime check catches the wrap.
That is the contract doing its job. Bounding the inputs with
`@requires(x <= 1000000)` does not change the verdict in 1.0: anything
that does unsigned arithmetic stays a runtime check until bit-precise
encoding lands ([#13](https://github.com/fastc-lang/fastC/issues/13)).

## 5. Get a proof for arithmetic: use a signed type

**Problem.** You want the "sum is at least each part" property proven,
not just checked.

**Pattern.** Do the arithmetic in a signed type and state the
non-negativity you need as preconditions. Signed overflow traps before
the postcondition is reached, so modelling integers as unbounded is
sound for signed types.

<!-- doc-test: verdicts -->
```fastc
@requires(x >= 0)
@requires(y >= 0)
@ensures(result >= x)
@ensures(result >= y)
fn add_sizes(x: i64, y: i64) -> i64 {
    return (x + y);
}

fn main() -> i32 {
    let a: i64 = cast(i64, 4000000000);
    let b: i64 = cast(i64, 500000000);
    let total: i64 = add_sizes(a, b);
    return cast(i32, (total % cast(i64, 2)));
}
```

```text
add_sizes requires[0] runtime
add_sizes requires[1] runtime
add_sizes ensures[0] proven smt
add_sizes ensures[1] proven smt
main::call0->add_sizes call_site[0] runtime
main::call1->add_sizes call_site[1] runtime
```

**What fastC 1.0 does.** Both postconditions are proven and their
checks removed. A proof is about partial correctness: if `x + y`
overflowed `i64`, the overflow trap would fire first and the
postcondition would never be reached with a wrong value.

The `call_site` entries stay `runtime` because the arguments are local
variables. The 1.0 call-site encoder does not declare caller locals for
Z3 (the full `reason` in `discharge.json` shows the Z3 error), so it
can only use literals and the caller's own parameters.

## 6. Relate the result to the inputs

**Problem.** "Returns the new balance" is a promise about the
relationship between inputs and output, not about the output alone.

**Pattern.** Write the relationship as an equation in `@ensures`, and
the conditions that make it valid as `@requires`.

<!-- doc-test: verdicts -->
```fastc
@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
@ensures(result == (balance - amount))
fn withdraw(balance: i64, amount: i64) -> i64 {
    return (balance - amount);
}

fn main() -> i32 {
    let left: i64 = withdraw(cast(i64, 100), cast(i64, 30));
    return cast(i32, left);
}
```

```text
withdraw requires[0] runtime
withdraw requires[1] runtime
withdraw ensures[0] proven smt
withdraw ensures[1] proven smt
```

**What fastC 1.0 does.** Both postconditions are proven from the body
and the preconditions. Drop `@requires(amount <= balance)` and
`result >= 0` is no longer provable: the check stays and fires on an
overdraft.

## 7. Two-sided results: `max` and `clamp`

**Problem.** `max(a, b)` must return something at least as large as
both arguments, and `clamp` must return a value inside the bounds.

**Pattern.** Same shape as recipe 6. With branches in the body, 1.0
cannot see the body, so the postcondition is checked at runtime rather
than proven.

<!-- doc-test: verdicts -->
```fastc
@ensures(result >= a)
@ensures(result >= b)
fn max2(a: i32, b: i32) -> i32 {
    if (a > b) {
        return a;
    }
    return b;
}

@requires(lo <= hi)
@ensures(result >= lo)
@ensures(result <= hi)
fn clamp(x: i32, lo: i32, hi: i32) -> i32 {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

fn main() -> i32 {
    return (max2(3, 9) + clamp(42, 0, 10));
}
```

```text
max2 ensures[0] runtime
max2 ensures[1] runtime
clamp requires[0] runtime
clamp ensures[0] runtime
clamp ensures[1] runtime
```

**What fastC 1.0 does.** The SMT tier models a body only when it is a
single `return <expr>;`. For these bodies Z3 treats `result` as
unknown, finds a "counterexample", and the checks stay. That costs
completeness, never soundness. Path-sensitive verification of branching
bodies is planned for 1.x (see [DIRECTION.md](https://github.com/fastc-lang/fastC/blob/main/DIRECTION.md#where-it-is-going)).

## 8. `abs` and `i32::MIN`

**Problem.** `@ensures(result >= 0)` on `abs` is false for one input:
`-2147483648` has no positive `i32` counterpart.

**Pattern.** Exclude it in the precondition, so the failure is reported
as the caller's bug rather than as an arithmetic trap inside `abs`.

<!-- doc-test: verdicts run-stderr -->
```fastc
@requires(x > -2147483648)
@ensures(result >= 0)
fn abs32(x: i32) -> i32 {
    if (x < 0) {
        return (0 - x);
    }
    return x;
}

fn main() -> i32 {
    let min: i32 = (-2147483647 - 1);
    return abs32(min);
}
```

```text
abs32 requires[0] runtime
abs32 ensures[0] runtime
main::call0->abs32 call_site[0] runtime
```

```text
fastc: contract violated: @requires(x > -2147483648) in abs32
```

**What fastC 1.0 does.** Without the precondition, the same call would
stop inside the body with the generic overflow trap
(`fastc: runtime safety check failed (integer overflow, ...)`), which
names no function and no clause. With it, the message names the clause
the caller broke.

## 9. Slice bounds and non-empty input

**Problem.** A function indexes a slice, or needs at least one element.

**Pattern.** `@requires(i < s.len)` and `@requires(s.len > 0)`. `at()`
is bounds-checked anyway; the contract moves the failure to the
function boundary, documents it in the signature, and shows up in
`fastc explain`.

<!-- doc-test: verdicts run-stderr -->
```fastc
@requires(s.len > 0)
fn first(s: slice(u8)) -> u8 {
    return at(s, cast(usize, 0));
}

@requires(i < s.len)
fn nth(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}

fn main() -> i32 {
    let s: slice(u8) = bytes("abc");
    let a: u8 = first(s);
    let b: u8 = nth(s, cast(usize, 3));
    return cast(i32, (a + b));
}
```

```text
first requires[0] runtime
nth requires[0] runtime
```

```text
fastc: contract violated: @requires(i < s.len) in nth
```

**What fastC 1.0 does.** Field access (`s.len`) is outside the SMT
subset, so slice-length clauses are always runtime checks in 1.0. Write
`s.len`, not `len(s)`: a call is not allowed in a clause (recipe 12).
There is no way to name a `Vec[T]` length in a clause without a call,
so for `Vec` arguments pass the length you rely on as a parameter or
check it in the body.

## 10. A guard in the caller is not a precondition

**Problem.** The caller checks `if (x > 0)` before calling a function
with `@requires(x > 0)`. Is the call proven safe?

**Pattern.** In 1.0, only the caller's own `@requires` count as known
facts at a call site. An `if` in the body does not.

<!-- doc-test: verdicts -->
```fastc
@requires(x > 0)
fn positive(x: i32) -> i32 {
    return x;
}

fn guarded(x: i32) -> i32 {
    if (x > 0) {
        return positive(x);
    }
    return 0;
}

@requires(x > 0)
fn contracted(x: i32) -> i32 {
    return positive(x);
}

fn main() -> i32 {
    return (guarded(5) + contracted(5));
}
```

```text
positive requires[0] runtime
contracted requires[0] runtime
guarded::call0->positive call_site[0] runtime
contracted::call0->positive call_site[0] proven smt
main::call0->contracted call_site[0] proven syntactic
```

**What fastC 1.0 does.** The call in `contracted` is proven from the
caller's precondition. The call in `guarded` is reported as
`caller context does not statically guarantee positive's @requires[0]`,
because the call-site pass is not path-sensitive. Either way the check
at the top of `positive` stays in: in 1.0, call-site results are
reported but never used to remove the callee's check (THREAT_MODEL
known hole 4). The guard is still good code; it just is not a proof.

## 11. Contracts on capability-taking functions

**Problem.** A function takes `ref(CapFsRead)` and you want to state
what it promises.

**Pattern.** Contract the plain-data parameters and the result. The
capability itself is a zero-size token; there is nothing to say about
it in a clause, and the signature already says what the function may
do. Do not promise things about the outside world (that a file exists,
or has a given size): no contract can make that true, so report it
with the return value instead.

<!-- doc-test: verdicts -->
```fastc
use caps::init;
use fs::size_bytes;

/// Size of `path`, capped at `limit`; -1 if it is not a regular file.
@requires(limit > 0)
@ensures(result <= limit)
@ensures(result >= -1)
fn capped_size(rd: ref(CapFsRead), path: raw(u8), limit: i64) -> i64 {
    let n: i64 = size_bytes(rd, path);
    if (n > limit) {
        return limit;
    }
    return n;
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = capped_size(addr(caps.fs_read), cstr("/etc/hostname"), cast(i64, 1024));
    if (n < cast(i64, 0)) {
        return 1;
    }
    return 0;
}
```

```text
capped_size requires[0] runtime
capped_size ensures[0] runtime
capped_size ensures[1] runtime
```

**What fastC 1.0 does.** The body calls `size_bytes` and branches, so
it is not modelled and all three clauses stay as runtime checks. That
is the right outcome: the I/O result is only known at runtime. The
contracts still tell a reviewer, and `fastc explain`, the range of the
result without reading the body.

## 12. Keep calls out of contracts

**Problem.** It is tempting to write `@requires(exists(rd, path) == 1)`.

**Pattern.** Don't call functions in clauses. Check in the body and
return a status, or require the caller to pass a value it has already
checked.

<!-- doc-test: verdicts -->
```fastc
use caps::init;
use fs::exists;
use fs::size_bytes;

@requires(exists(rd, path) == 1)
fn must_exist(rd: ref(CapFsRead), path: raw(u8)) -> i64 {
    return size_bytes(rd, path);
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = must_exist(addr(caps.fs_read), cstr("/"));
    return cast(i32, (n % cast(i64, 2)));
}
```

```text
must_exist requires[0] runtime
```

**What fastC 1.0 does.** It compiles, and that is the problem. Contract
expressions are not type-checked in 1.0 (THREAT_MODEL known hole 2),
so the call is emitted as-is in the runtime check: the precondition
itself performs file-system I/O on every call, and its result can
change between the check and the body. The `reason` in
`discharge.json` is "expression uses operators outside the
SMT-supported subset", so it can never be proven either. Calls to
`@pure` functions in contracts are an open design question, not a 1.0
feature.

## 13. Status returns: `opt` and `res`

**Problem.** You want to promise "returns `some` when the input is
valid".

**Pattern.** In 1.0 you cannot: `result is some` does not parse. Use
contracts for caller bugs (abort), and `opt` / `res` for conditions
the caller is expected to handle (return).

<!-- doc-test: expect-error -->
```fastc
@ensures(result is some)
fn parse_digit(c: u8) -> opt(i32) {
    return some(cast(i32, c));
}

fn main() -> i32 {
    return 0;
}
```

The compiler rejects it with `Parse error: expected ')' to close
'@ensures'`. What works today is to contract the inputs and leave the
outcome to the return type:

```fastc
@requires(c >= 0)
@requires(c <= 255)
fn parse_digit(c: i32) -> opt(i32) {
    if ((c >= 48) && (c <= 57)) {
        return some((c - 48));
    }
    return none(i32);
}

fn main() -> i32 {
    if let d = unwrap_checked(parse_digit(55)) {
        return d;
    }
    return 1;
}
```

## 14. Writing contracts the Z3 tier can prove

**Problem.** You want proofs, not runtime checks, and need to know what
is in reach.

**Pattern.** Keep the function and its clauses inside the supported
subset:

| In the subset | Outside it (stays a runtime check) |
|---|---|
| parameters of integer or `bool` type, `result` | struct parameters, field access (`s.len`, `p.x`) |
| integer and boolean literals | casts (`cast(i64, 0)`), calls, `at(...)`, `old(...)` |
| `+`, `-`, unary `-`, `*` by a literal | `x * y` (nonlinear), `/`, `%`, bit operations |
| `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `\|\|`, `!` | arithmetic on unsigned values |
| a body that is one `return <expr>;` in this subset | loops, branches, `let`, calls in the body |

<!-- doc-test: verdicts -->
```fastc
// Proven: linear, straight-line, signed.
@requires(w >= 0)
@requires(h >= 0)
@ensures(result >= w)
fn perimeter_half(w: i32, h: i32) -> i32 {
    return (w + h);
}

// Proven: multiplication by a constant is linear.
@requires(n >= 0)
@ensures(result >= n)
fn triple(n: i32) -> i32 {
    return (3 * n);
}

// Not proven: division is outside the subset, so the body is opaque.
@requires(n >= 0)
@ensures(result <= n)
fn half(n: i32) -> i32 {
    return (n / 2);
}

// Not proven: x * y is nonlinear; Z3's linear logic rejects it.
@ensures((x * y) >= 0)
fn area(x: i32, y: i32) -> i32 {
    return (x * y);
}

fn main() -> i32 {
    return (((perimeter_half(3, 4) + triple(2)) + half(8)) + area(2, 3));
}
```

```text
perimeter_half requires[0] runtime
perimeter_half requires[1] runtime
perimeter_half ensures[0] proven smt
triple requires[0] runtime
triple ensures[0] proven smt
half requires[0] runtime
half ensures[0] runtime
area ensures[0] runtime
main::call0->perimeter_half call_site[0] proven syntactic
main::call1->perimeter_half call_site[1] proven syntactic
main::call2->triple call_site[0] proven syntactic
main::call3->half call_site[0] proven syntactic
```

Some practical rules:

- **Split conjunctions.** `@requires(a)` and `@requires(b)` are
  discharged and reported separately; `@requires(a && b)` is one
  obligation that succeeds or fails as a whole.
- **Factor the arithmetic out.** If a function does I/O or loops, put
  the arithmetic you care about in a small straight-line helper and
  contract that. Recipe 5 is the pattern.
- **Parenthesise.** fastC has no operator precedence: `a + b * c` is a
  parse error in a clause just as in code.
- **Use `--prove-budget=<ms>`** only for clauses that time out (status
  `unknown`); it does not help a clause that is outside the subset.

## 15. Anti-patterns

These compile, or nearly do, and give you nothing.

**A clause that is always true.** `@ensures(true)` (and `n >= 0` on an
unsigned `n`, recipe 3) is proven syntactically and checks nothing.

**A precondition nobody can satisfy.** fastC 1.0 does not warn about
it; every call traps.

<!-- doc-test: verdicts run-stderr -->
```fastc
@ensures(true)
fn noop(x: i32) -> i32 {
    return x;
}

@requires((x > 0) && (x < 0))
fn unreachable_fn(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return (noop(1) + unreachable_fn(1));
}
```

```text
noop ensures[0] proven syntactic
unreachable_fn requires[0] runtime
main::call0->unreachable_fn call_site[0] runtime
```

```text
fastc: contract violated: @requires((x > 0) && (x < 0)) in unreachable_fn
```

**A contract inside the body.** Contracts go before `fn`. Inside a
body, `@requires` is a parse error (`expected expression`); a dedicated
diagnostic is tracked in [#96](https://github.com/fastc-lang/fastC/issues/96).

<!-- doc-test: expect-error -->
```fastc
fn f(x: i32) -> i32 {
    @requires(x > 0)
    return x;
}

fn main() -> i32 {
    return f(1);
}
```

**`old(...)` in a postcondition.** It is described in the design notes
but not implemented in 1.0. fastC accepts the clause and emits a call
to a C function named `old`, which the C compiler rejects. Don't use it.

<!-- doc-test: expect-cc-error -->
```fastc
@ensures(result == (old(x) + 1))
fn bump(x: i32) -> i32 {
    return (x + 1);
}

fn main() -> i32 {
    return bump(1);
}
```

**Calls with side effects in a clause.** See recipe 12.

## 16. Reading `discharge.json`

`fastc compile --discharge-output=<path>` writes the report (`-` sends
it to stderr). It has three counters and one entry per obligation:

```json
{
  "proven": 2,
  "runtime": 4,
  "unknown": 0,
  "obligations": [
    {"function": "withdraw", "clause": "requires", "index": 0, "status": "runtime", "reason": "Z3 found a counterexample ..."},
    {"function": "withdraw", "clause": "ensures", "index": 1, "status": "proven", "tier": "smt"}
  ]
}
```

| Field | Meaning |
|---|---|
| `function` | The function; for a call-site entry, `caller::callN->callee`, where `N` counts the call-site obligations in the caller |
| `clause` | `requires`, `ensures` or `call_site` |
| `index` | Position among that function's `@requires` or `@ensures` clauses, from 0 |
| `status` | `proven` (check removed), `runtime` (check kept) or `unknown` (Z3 timed out; check kept) |
| `tier` | `syntactic` or `smt`; present only when `proven` |
| `reason` | Why a clause was not proven; present when not `proven` |

How to read it:

- **`runtime` is not a failure.** It means "checked on every call".
  Only `proven` removes a check.
- **Read `reason` for the next step.** "outside the SMT-supported
  subset" means rewrite the clause or the body (recipe 14). "Z3 found a
  counterexample" on a `@requires` is expected (recipe 1); on an
  `@ensures` it means the clause is false, or the body was not modelled
  (recipe 7). "unexpected z3 output" on a `call_site` means the encoder
  could not express the caller's context (recipe 5).
- **`call_site` entries never remove a check in 1.0.** They tell you
  which calls are statically safe; the callee keeps its own check.
- **Verdicts are cached** in `.fastc/cache/discharge/` in the input
  file's directory (when the input path has one, as in
  `fastc compile src/main.fc`), keyed by the SMT query, so a rebuild
  only runs Z3 on clauses that changed. A cached result says so at the
  start of its `reason`. The cache is part
  of the trusted base: anyone who can write to it can make fastC drop
  checks.

## 17. What changes in 1.1 (upcoming)

!!! note "Upcoming, not in 1.0"
    Everything in this section is planned for the
    [1.1 milestone](https://github.com/fastc-lang/fastC/milestone/2)
    and is **not** in the current release. The recipes above describe
    1.0 only.

- **`fastc prove` and `fastc obligations`** ([#16](https://github.com/fastc-lang/fastC/issues/16)):
  a dedicated command instead of `fastc compile --prove`.
- **Stable obligation IDs** ([#12](https://github.com/fastc-lang/fastC/issues/12)):
  each obligation gets a `PO-<hash>` ID that survives edits elsewhere
  in the file.
- **Counterexamples** ([#14](https://github.com/fastc-lang/fastC/issues/14))
  and **suggested repairs** ([#15](https://github.com/fastc-lang/fastC/issues/15))
  in `discharge.json`: today a `reason` says Z3 found a counterexample
  but does not show it.
- **Bit-precise integers** ([#13](https://github.com/fastc-lang/fastC/issues/13)):
  unsigned arithmetic (recipes 3 and 4) becomes provable, with explicit
  overflow obligations.
- **Verification levels** ([#18](https://github.com/fastc-lang/fastC/issues/18)):
  V1 runtime, V2 static plus runtime, V3 everything proven, configured
  in `fastc.toml`.
- **MCP tools** for proving and listing obligations ([#17](https://github.com/fastc-lang/fastC/issues/17)).

Later 1.x releases plan path-sensitive verification (recipes 7 and 10),
loop invariants and refinement types; see
[DIRECTION.md](https://github.com/fastc-lang/fastC/blob/main/DIRECTION.md#where-it-is-going).
Contracts written against 1.0 keep their meaning: new tiers can only
turn `runtime` into `proven`.

## How this page is tested

`crates/fastc/tests/doc_guides.rs` extracts every block fenced as
` ```fastc ` from this page, the [porting guide](../examples/porting-c-utility.md)
and the [capability audit](capability-audit.md), and compiles it. By
default a block must pass `fastc compile`, and the generated C must
build with `cc -std=c11 -Wall -Werror`. An HTML comment on the line
before the fence changes the expectation:

| Marker | Meaning |
|---|---|
| `<!-- doc-test: expect-error -->` | fastC must reject the block |
| `<!-- doc-test: expect-cc-error -->` | fastC accepts it, the C compiler must reject the C |
| `<!-- doc-test: verdicts -->` | compiled with `--prove`; the next `text` block must equal the verdict list (checked when `z3` is on `PATH`) |
| `<!-- doc-test: run-stderr -->` | the program is run; the next `text` block must equal its stderr |

Markers can be combined (`verdicts run-stderr`). Code that is not a
complete program, or that is not fastC, uses another fence language
(`c`, `text`, `bash`). This is a first step towards checking every page
of the site ([#78](https://github.com/fastc-lang/fastC/issues/78)).
