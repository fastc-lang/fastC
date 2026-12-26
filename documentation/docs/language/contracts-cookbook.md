# Contracts cookbook

[Contracts](contracts.md) explains the syntax and the discharge tiers.
This page is a set of recipes: for a common intent, the clause to write,
a complete program that compiles, and what fastC does with the clause:
prove it, disprove it, or keep it as a runtime check.

Every `fastc` block on this page is compiled in CI, and the verdicts
and runtime messages shown below are checked against the compiler on
`main` (see [How this page is tested](#how-this-page-is-tested)).

!!! note "Releases"
    This page describes `main`; the current release is 1.5. A recipe
    or behaviour marked "since 1.x" needs that release, and one marked
    "since 1.6 (unreleased)" needs a build from `main`.
    Where 1.0 behaves
    differently, a recipe says "since 1.1" and what 1.0
    did. The short version: 1.0 proved only clauses over a function whose
    body is a single `return`, never touched unsigned arithmetic, and did
    not check what a clause contains; 1.1 models branching bodies and
    unsigned arithmetic, reports counterexamples, and rejects calls in
    clauses ([section 18](#18-what-is-new-since-10)).

## Before you start

Four facts shape every recipe:

- **Every clause is checked.** A clause that is not proven stays in the
  program as a runtime check. A failing check prints
  `fastc: contract violated: <id>: <clause> in <function>` on stderr and
  aborts. Release builds keep the checks. (The `PO-...` obligation ID
  is in the message since 1.1; 1.0 printed
  `fastc: contract violated: <clause> in <function>`.)
- **A clause ends up proven, disproved or checked at runtime.**
  `proven` removes the runtime check. `disproved` means the verifier
  found inputs that break the clause, and shows them; the check stays.
  Anything else (`runtime`, `unknown`) keeps the check too. At the
  default verification level, V2, none of these fails the build;
  `fastc prove` exits 1 on a disproved clause, and a V3 build fails
  unless every `@ensures` and call site is proven
  ([verification levels](../cli/prove.md#verification-levels); since 1.1).
  Since 1.6 (RFC 0014) V3 also requires every overflow,
  bounds, division and shift check to be proven, so no runtime trap is
  left in V3 code
  ([What proofs guarantee](what-proofs-guarantee.md)).
- **Proof runs where you ask for it.** The syntactic tier always runs.
  The interval tier and Z3 run with `fastc compile --prove` and
  `fastc prove`, and, when `z3` is on `PATH`, with
  `fastc compile --level V2` or `V3` and `fastc build`. Z3 itself always
  needs `z3` on `PATH`. In 1.0 there was no interval tier, and only
  `fastc compile --prove` ran Z3.
- **What the verifier can see is bounded.** It models integer and
  `bool` parameters and locals, `result`, `if`/`else`, `let`,
  assignments, calls and several `return`s, with fixed-width integers
  that wrap or trap exactly as the generated C does, and loops (proving
  relations across iterations needs `@invariant`s). Fields, structs and
  slices are not modelled
  ([recipe 14](#14-writing-contracts-the-verifier-can-prove)). In 1.0 it
  saw only a body that is a single `return <expr>;`, and never sent
  unsigned arithmetic to Z3.

To see the verdicts for any recipe, save it as `main.fc` and run:

```bash
fastc compile main.fc -o main.c --prove --discharge-output=discharge.json
jq -r '.obligations[] | [.function, "\(.clause)[\(.index)]", .status, .tier // empty] | join(" ")' discharge.json
cc main.c -o main && ./main
```

The verdict listings below are the output of that `jq` line.
`fastc prove main.fc` (since 1.1) prints the same verdicts
with each obligation's ID, goal and counterexample.

## 1. Reject a negative input

**Problem.** A function takes a signed count that must not be negative.

**Pattern.** `@requires(n >= 0)` on the parameter. Callers that pass a
negative value are buggy, so the program should stop rather than
continue with a nonsense value.

<!-- doc-test: verdicts run-stderr traps -->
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
main::call0->blocks_needed call_site[0] proven interval
main::call1->blocks_needed call_site[0] disproved
```

**What fastC does.** A precondition is not true for every possible
argument, so it cannot be proven on its own, and the check stays at the
top of `blocks_needed`. Each call is also checked where it happens, with
its arguments substituted in: the first call is proven, and the second,
`blocks_needed(cast(i64, -1))`, is disproved. (Before 1.4 the call-site
pass skipped a call whose arguments used `cast(...)`, and these two
entries were missing.) The second call violates the clause,
and the program stops:

```text
fastc: contract violated: PO-6d540bd0de: @requires(n >= 0) in blocks_needed
```

`PO-6d540bd0de` is the clause's stable ID: `fastc prove` and
`discharge.json` report the same one, and it survives edits elsewhere in
the file (since 1.1).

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
window_bits ensures[0] proven interval
window_bits ensures[1] proven interval
main::call0->window_bits call_site[0] proven syntactic
main::call1->window_bits call_site[1] proven syntactic
```

**What fastC does.** Assuming the two preconditions, `level` is in
`[0, 9]`, so `level + 10` is in `[10, 19]`, and both postconditions are
proven. Their runtime checks are removed from the generated C. The
preconditions stay checked at entry. Since 1.1 the interval
tier proves this without a solver; 1.0 needed Z3 (`proven smt`). At the
call site the argument is the literal `6`, so `6 >= 0` and `6 <= 9` fold
to `true` syntactically. That is reported, but the callee's own check
still runs (see [recipe 10](#10-a-guard-in-the-caller)).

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
main::call0->vacuous call_site[0] proven interval
main::call1->page_bytes call_site[0] proven interval
```

**What fastC does.** The syntactic tier knows `n` is unsigned and
folds `n >= 0` to `true`; the check is removed and nothing was gained.
A proven clause in `discharge.json` is only as useful as the clause
itself: review what a contract says, not only whether it is proven.

## 4. Unsigned overflow in a postcondition

**Problem.** `@ensures(result >= x)` on `x + y` looks obviously true.

**Pattern.** It holds on every run that returns, because the sum can't
silently wrap: since 1.6 (unreleased, [RFC 0033](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0033-checked-unsigned.md))
unsigned `+ - *` trap on overflow like signed ones, so `4000000000 +
500000000` on `u32` aborts instead of giving `205032704`. The overflow
check is an obligation of its own, so proving the clause is not the end:
at V3 the unproven check fails the build, with a counterexample.

<!-- doc-test: verdicts run-stderr traps -->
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
add_sizes ensures[0] proven smt
```

```text
fastc: runtime safety check failed (integer overflow, out-of-bounds index, division by zero or failed unwrap); aborting
```

**What fastC does.** The SMT tier is bit-precise
([#13](https://github.com/fastc-lang/fastC/issues/13)) and knows the
`+` traps when the sum doesn't fit: a run that returns has `result = x +
y`, exactly, so the `@ensures` is proven. The overflow check stays in the
C and `fastc prove --level V3` reports it as blocking. Bound the inputs
(`@requires(x <= 1000000)` and `@requires(y <= 1000000)`) and the check
is proven and removed too. If the sum is meant to wrap (a hash), say so
with `math::add_wrap_u32(x, y)` or `@overflow(wrap)`: then the clause is
about the wrapped value, and Z3 disproves it with a counterexample such
as `x = 1, y = 4294967295, result = 0`.

Before 1.6 unsigned arithmetic wrapped, as in C: the clause was disproved
and its runtime check caught the wrap, but a function without such a
clause wrapped silently and still passed V3 (#403). In 1.0 the verdict
was `runtime`: unsigned arithmetic was never sent to Z3.

## 5. Get a proof for arithmetic: use a signed type

**Problem.** You want the "sum is at least each part" property proven,
not just checked.

**Pattern.** Do the arithmetic in a signed type and state the
non-negativity you need as preconditions. Signed overflow traps before
the postcondition is reached, so modelling integers as unbounded is
sound for signed addition and, since 1.6, checked unsigned addition
(section 4). Upper bounds on the inputs keep the sum inside the type,
so the overflow check is proven too.

<!-- doc-test: verdicts -->
```fastc
@requires(x >= 0)
@requires(y >= 0)
@requires(x <= 4000000000000000000)
@requires(y <= 4000000000000000000)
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
add_sizes requires[2] runtime
add_sizes requires[3] runtime
add_sizes ensures[0] proven smt
add_sizes ensures[1] proven smt
main::call0->add_sizes call_site[0] proven interval
main::call1->add_sizes call_site[1] proven interval
main::call2->add_sizes call_site[2] proven interval
main::call3->add_sizes call_site[3] proven interval
```

**What fastC does.** Both postconditions are proven and their checks
removed. A proof is about partial correctness: if `x + y` overflowed
`i64`, the overflow trap would fire first and the postcondition would
never be reached with a wrong value. The upper bounds rule that out:
two values up to `4000000000000000000` add up to less than the largest
`i64`, so the overflow check is proven and removed as well, and the
function meets V3, which since 1.6 needs every safety check proven
(without the bounds the postconditions are still proven, but the
overflow check stays).

The call sites are proven too. A local that is declared once, never
reassigned and initialised without calls holds its initialiser at the
call, and a cast of a literal that fits the target type is that value
(since 1.3; before, `cast(i64, 4000000000)` was not modelled because the
literal does not fit `i32`). So `a` and `b` are known to be non-negative
where `add_sizes` is called. In a caller the verifier models, call sites
on locals are proven from the caller's code (recipe 10).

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
main::call0->withdraw call_site[0] proven interval
main::call1->withdraw call_site[1] proven interval
```

**What fastC does.** Both postconditions are proven from the body
and the preconditions. Drop `@requires(amount <= balance)` and
`result >= 0` is disproved, with a counterexample in which `amount`
exceeds `balance`, and `discharge.json` suggests the missing
`@requires(amount <= balance)` (since 1.1). The check stays
and fires on an overdraft.

## 7. Two-sided results: `max` and `clamp`

**Problem.** `max(a, b)` must return something at least as large as
both arguments, and `clamp` must return a value inside the bounds.

**Pattern.** Same shape as recipe 6, with one `@ensures` per promise.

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
max2 ensures[0] proven smt
max2 ensures[1] proven smt
clamp requires[0] runtime
clamp ensures[0] proven smt
clamp ensures[1] proven smt
main::call0->clamp call_site[0] proven syntactic
```

**What fastC does.** Since 1.1 the verifier models
branching bodies ([#20](https://github.com/fastc-lang/fastC/issues/20)):
every `return` must satisfy each `@ensures`, with the conditions of the
branches it sits in as assumptions. All four postconditions are proven
and their checks removed. The call site checks `lo <= hi` with the
literals `0` and `10`.

In 1.0 the SMT tier modelled a body only when it was a single
`return <expr>;`. For these bodies Z3 treated `result` as unknown and
the four checks stayed (`runtime`).

## 8. `abs` and `i32::MIN`

**Problem.** `@ensures(result >= 0)` on `abs` is false for one input:
`-2147483648` has no positive `i32` counterpart.

**Pattern.** Exclude it in the precondition, so the failure is reported
as the caller's bug rather than as an arithmetic trap inside `abs`.

<!-- doc-test: verdicts run-stderr traps -->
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
abs32 ensures[0] proven interval
main::call0->abs32 call_site[0] disproved
```

```text
fastc: contract violated: PO-f8aac14a23: @requires(x > -2147483648) in abs32
```

**What fastC does.** Without the precondition, the same call would
stop inside the body with the generic overflow trap
(`fastc: runtime safety check failed (integer overflow, ...)`), which
names no function and no clause. With it, the message names the clause
the caller broke.

Since 1.1 the verifier also proves the postcondition from
the two branches and the precondition, and it disproves the call in
`main`, which really does pass `-2147483648`: `fastc prove` reports the
bug, and a V3 build fails, before the program runs. In 1.0 all three
verdicts were `runtime`.

## 9. Length bounds and non-empty input

**Problem.** A function indexes a `Vec` or a slice, or needs at least
one element.

**Pattern.** `@requires(i < deref(v).len)` and
`@requires(deref(v).len > 0)` for a `v: ref(Vec[T])` (or `v.len`; and,
since 1.6, `s.len` for a `Str`). `vec::get` is
bounds-checked anyway; the contract moves the failure to the function
boundary, documents it in the signature, and shows up in
`fastc explain`.

<!-- doc-test: verdicts run-stderr traps -->
```fastc
@requires(deref(v).len > 0)
fn first(v: ref(Vec[u8])) -> u8 {
    return vec::get(v, cast(usize, 0));
}

@requires(i < deref(v).len)
fn nth(v: ref(Vec[u8]), i: usize) -> u8 {
    return vec::get(v, i);
}

fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), cast(u8, 97));
    vec::push(addrm(v), cast(u8, 98));
    let a: u8 = first(addr(v));
    let b: u8 = nth(addr(v), cast(usize, 3));
    return (cast(i32, a) + cast(i32, b));
}
```

```text
first requires[0] runtime
nth requires[0] runtime
first::call0->vec__get_u8 call_site[0] proven interval
nth::call0->vec__get_u8 call_site[0] proven smt
main::call0->first call_site[0] proven interval
main::call1->nth call_site[0] disproved
```

```text
fastc: contract violated: PO-7ec29fd104: @requires(i < deref(v).len) in nth
```

**What fastC does.** Since 1.6 the verifier models the length of a
`ref(Vec[T])` or `ref(Deque[T])` parameter (#245), as long as nothing the
function receives could change it: no `mref`, raw pointer or user struct
parameter, and no `unsafe` code. `deref(v).len`, `v.len` and
`vec::len(v)` are then that length, so `first` and `nth` prove their calls
to `vec::get` from their own `@requires`. The length of a local `Vec`
that is only lent to calls (`addr(v)`, `addrm(v)`) is followed through
`vec::push`, `vec::pop`, `vec::clear` and the other `vec::` calls that
change it (since 1.6), so `main`'s call to `first` is
proven, and its call `nth(addr(v), 3)` on a two-element vector is
disproved: `fastc prove` reports the bug before the program runs (and
the runtime check fails when it does). A call left to its entry check
fails V3 (since 1.6), as does any call into the standard library whose precondition
is left to its entry check (RFC 0014); before, a call marked
`"prelude_callee": true` did not block V3 unless it was disproved.
Write the field (or `vec::len(v)` in the body), not a call in a clause
(recipe 12).
Since 1.6 (RFC 0017) a `ref(Str)` parameter is modelled the same way
(`s.len`), and so are the integer elements of both (`at(v, i)` in a
clause, `vec::get` / `str::byte_at` in the body).

A slice's length is different (since 1.4): `s.len` is a read-only
`usize` that the verifier models. Callers are checked against
`@requires(i < s.len)`, and the index in the body is proven in bounds,
so at V2 its check is gone:

<!-- doc-test: verdicts run-stderr traps -->
```fastc
@requires(i < s.len)
fn byte_at(s: slice(u8), i: usize) -> u8 {
    return at(s, i);
}

fn main() -> i32 {
    let s: slice(u8) = bytes("hello");
    let a: u8 = byte_at(s, cast(usize, 1));
    let b: u8 = byte_at(s, cast(usize, 5));
    return cast(i32, a) + cast(i32, b);
}
```

```text
byte_at requires[0] runtime
main::call0->byte_at call_site[0] proven interval
main::call1->byte_at call_site[0] disproved
```

```text
fastc: contract violated: PO-d389c6d680: @requires(i < s.len) in byte_at
```

The second call reads one past the end, and its call site is disproved
(`s.len` is 5). Before 1.4 a slice had no length expression; since 1.1
`@requires(s.len > 0)` was a type error.

## 10. A guard in the caller

**Problem.** The caller checks `if (x > 0)` before calling a function
with `@requires(x > 0)`. Is the call proven safe?

**Pattern.** Since 1.1, yes: in a caller the verifier
models, the branch conditions on the way to a call are known facts at
that call, like the caller's own `@requires`. In 1.0 only the caller's
`@requires` counted.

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
guarded::call0->positive call_site[0] proven interval
contracted::call0->positive call_site[0] proven interval
main::call0->contracted call_site[0] proven syntactic
```

**What fastC does.** The call in `contracted` is proven from the
caller's precondition, and the call in `guarded` from the `if` around
it. In 1.0 the call in `guarded` stayed `runtime` ("caller context does
not statically guarantee positive's @requires[0]"), because the
call-site pass was not path-sensitive, and the call in `contracted` was
proven by Z3.

Until 1.2 the check at the top of `positive` always stayed in: call-site
results were reported, and a V3 build requires them, but they never
removed the callee's check. Since 1.3, when every call site
proves the precondition and nothing else can enter the function, the
entry check goes (recipe 20). Here both calls are proven, so `fastc
compile` drops it; `fastc build` emits a C header, which keeps every
entry check.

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
capped_size ensures[0] proven smt
capped_size ensures[1] proven interval
main::call0->capped_size call_site[0] proven interval
```

**What fastC does.** Since 1.1 the verifier models the
body, branches and call included. Of the value a call returns it
assumes only what the callee's `@ensures` promise: since 2.0,
`fs::size_bytes` promises `result >= -1` (it returns -1 or a regular
file's size, never negative; a promise the prelude trusts of the C
library's `stat`, and checks at its `return`, so the proof lists it as
an assumption). `result <= limit` holds on both paths and is proven, and
so is `result >= -1`. In 1.0 the body was not modelled at all and all
three clauses were `runtime`. The call site in `main` is proven: `main`
takes the address of a capability (`addr(caps.fs_read)`), a value the
verifier does not model, so its body is still modelled (since 1.6;
before, any `addr` left the body unmodelled and the call site
`runtime`).

A callee that promises nothing about its result (no `@ensures`, as
`size_bytes` had none before 2.0) could return any `i64` as far as the
verifier knows: Z3 then finds a value that breaks `result >= -1`, a
large negative number, which is not necessarily one the callee returns,
so the obligation is `runtime` (inconclusive) rather than disproved
(#147). To get the proof without relying on the callee, make the body
establish the range itself:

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
    if (n < cast(i64, -1)) {
        return cast(i64, -1);
    }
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
capped_size ensures[0] proven smt
capped_size ensures[1] proven interval
main::call0->capped_size call_site[0] proven interval
```

The contracts tell a reviewer, and `fastc explain`, the range of the
result without reading the body; with the extra branch, they also cost
nothing at runtime.

## 12. Keep calls out of contracts

**Problem.** It is tempting to write `@requires(exists(rd, path) == 1)`.

**Pattern.** Don't call functions that do I/O in clauses. Check in the
body and return a status, or require the caller to pass a value it has
already checked. (Since 1.6 a clause may call a predicate or a pure
function that always returns; see
[Calls in contracts](contracts.md#calls-in-contracts).)

<!-- doc-test: expect-error "it is not `@purity(pure)`" -->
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

**What fastC does.** Since 1.1 the compiler rejects it; since 1.6 the
message names the rule the call breaks:

```text
Resolution error: @requires of `must_exist` calls `fs::exists`, which a
specification can't call: it is not `@purity(pure)`
```

with a hint to check the condition in the body instead. A clause is
evaluated by the runtime check, so a call would run there, here doing
file-system I/O on every call, with a result that can change between
the check and the body. Since 1.6 (RFC 0023) a clause may call only a
`pred` or a `@purity(pure)` function that only reads its arguments and
always returns, which the verifier inlines.

In 1.0 this compiled, and that was the problem: clauses were not
checked, so the call was emitted as-is in the runtime check, and it
could never be proven either.

Check in the body and report the outcome with the return value:

```fastc
use caps::init;
use fs::exists;
use fs::size_bytes;

/// Size of `path`, or -1 if it does not exist.
fn size_if_exists(rd: ref(CapFsRead), path: raw(u8)) -> i64 {
    if (exists(rd, path) != 1) {
        return cast(i64, -1);
    }
    return size_bytes(rd, path);
}

fn main() -> i32 {
    let caps: Caps = init();
    let n: i64 = size_if_exists(addr(caps.fs_read), cstr("/"));
    if (n < cast(i64, 0)) {
        return 1;
    }
    return 0;
}
```

## 13. Status returns: `opt` and `res`

**Problem.** You want to promise "returns `some` when the input is
valid".

**Pattern.** Since 1.3, say it with `is_some(result)` (or
`is_ok(result)` for a `res`), usually as an equality with the condition
that makes the input valid. The verifier models which variant a value
holds, so the clause is proven from the body. Keep contracts for caller
bugs (abort), and `opt` / `res` for conditions the caller is expected
to handle (return).

<!-- doc-test: verdicts -->
```fastc
@ensures(is_some(result) == ((c >= 48) && (c <= 57)))
fn parse_digit(c: i32) -> opt(i32) {
    if ((c >= 48) && (c <= 57)) {
        return some((c - 48));
    }
    return none(i32);
}

fn main() -> i32 {
    if let some(d) = parse_digit(55) {
        return d - 7;
    }
    return 1;
}
```

```text
parse_digit ensures[0] proven smt
```

Since 2.0 the value inside is modelled too when it is an integer or
`bool` (#285), so a clause about the payload (`unwrap_or(result, -1) <
10`) is proven from the body. `main`'s `d - 7` needs to know `d`
exactly: `fastc fix --v3` states the exact result,
`@ensures(!((c >= 48) && (c <= 57)) || (is_some(result) &&
(unwrap_or(result, 0) == (c - 48))))`, and then it is proven. The
infix spelling `result is some` from early design notes does not parse;
the `is_*` forms replace it. In 1.2 and earlier none of this was
available: contract the inputs and leave the outcome to the return type.

## 14. Writing contracts the verifier can prove

**Problem.** You want proofs, not runtime checks, and need to know what
is in reach.

**Pattern.** Keep the function and its clauses inside what the verifier
models ([docs/vir.md](https://github.com/fastc-lang/fastC/blob/main/docs/vir.md)).
This is the 1.1 model. 1.0's was much smaller: signed
parameters, literals, `+`, `-` and `*` by a literal, comparisons and
boolean operators, and a body that is a single `return <expr>;`.

| Modelled | Not modelled (stays a runtime check) |
|---|---|
| parameters, locals and `result` of type `i8` to `i64`, `u8` to `u64`, `usize` (at both of its widths, since 1.3) and `bool`; which variant an `opt` / `res` holds (`is_some`, `is_ok`, since 1.3) | `isize`, floats, pointers, structs, slices, the payload of an `opt` / `res`; field access (`deref(v).len`, `p.x`) |
| integer and boolean literals; casts between those integer types | narrowing casts to a signed type (except of a literal that fits) |
| `+`, `-`, `*`, `/`, `%`, unary `-`: signed overflow (and, since 1.3, signed `MIN / -1`) traps, unsigned wraps at its type's width, `u8`/`u16` included (since 1.3, #149), `usize` wraps at its width on each target (both are checked) | bit operations and shifts |
| `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `\|\|`, `!` | |
| `if`/`else`, `let`, assignments to locals, several `return`s, calls (their result satisfies the callee's `@ensures`, recipe 20, since 1.3; otherwise it is unconstrained); loops, with `@invariant` clauses (recipe 19, since 1.2) or without (since 1.3); index reads `at(a, i)` (any element value, since 1.3); `if let` and `match` on an `opt` / `res` (since 1.3; the bound payload is its value since 2.0, #285) | loops whose condition calls a function, `switch`, `defer`, `unsafe` blocks, stores through pointers, fields or indexes |

<!-- doc-test: verdicts traps -->
```fastc
// Proven: linear, straight-line, signed.
@requires(w >= 0)
@requires(h >= 0)
@ensures(result >= w)
fn perimeter_half(w: i32, h: i32) -> i32 {
    return (w + h);
}

// Proven: overflow traps, so 3 * n is at least n when n >= 0.
@requires(n >= 0)
@ensures(result >= n)
fn triple(n: i32) -> i32 {
    return (3 * n);
}

// Proven since 1.1: division is modelled.
@requires(n >= 0)
@ensures(result <= n)
fn half(n: i32) -> i32 {
    return (n / 2);
}

// The bound is proven by the interval tier (since 1.3); the relation to
// `n` needs an @invariant (recipe 19).
@requires(n >= 0)
@requires(n <= 1000)
@ensures(result >= 0)
@ensures(result >= n)
fn sum_to(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    while (i < n) {
        i = (i + 1);
        total = (total + i);
    }
    return total;
}

fn main() -> i32 {
    return (((perimeter_half(3, 4) + triple(2)) + half(8)) + sum_to(3));
}
```

```text
perimeter_half requires[0] runtime
perimeter_half requires[1] runtime
perimeter_half ensures[0] proven smt
triple requires[0] runtime
triple ensures[0] proven smt
half requires[0] runtime
half ensures[0] proven smt
sum_to requires[0] runtime
sum_to requires[1] runtime
sum_to ensures[0] proven interval
sum_to ensures[1] runtime
main::call0->perimeter_half call_site[0] proven syntactic
main::call1->perimeter_half call_site[1] proven syntactic
main::call2->triple call_site[0] proven syntactic
main::call3->half call_site[0] proven syntactic
main::call4->sum_to call_site[0] proven syntactic
main::call5->sum_to call_site[1] proven syntactic
```

The interval tier runs the loop to a fixpoint: `i` and `total` never go
below 0, so `result >= 0` is proven without an invariant. `result >= n`
relates two variables, which ranges can't express; Z3 knows nothing
about what the loop changed (it has no invariant), so its `reason` says
the model is a loop state that may not be reachable. Recipe 19 adds the
invariants that prove such relations. Multiplying two
variables (`x * y`) is modelled, but nonlinear queries are hard for Z3
and can run out of time: the verdict is then `unknown`, and the check
stays.

Some practical rules:

- **Split conjunctions.** `@requires(a)` and `@requires(b)` are
  discharged and reported separately; `@requires(a && b)` is one
  obligation that succeeds or fails as a whole.
- **Factor the arithmetic out.** If a function loops, or works on
  structs or slices, put the arithmetic you care about in a small helper
  over integers and contract that. Recipe 5 is the pattern.
- **Parenthesise.** fastC has no operator precedence: `a + b * c` is a
  parse error in a clause just as in code.
- **Use `--prove-rlimit=<N>`** only for clauses that run out of solver
  budget (status `unknown`); it does not help a clause that is not
  modelled. The limit is deterministic, so an `unknown` reproduces on
  every machine (see [Proof budget](contracts.md#proof-budget)).

## 15. Anti-patterns

These compile, or nearly do, and give you nothing.

**A clause that is always true.** `@ensures(true)` (and `n >= 0` on an
unsigned `n`, recipe 3) is proven syntactically and checks nothing.

**A precondition nobody can satisfy.** fastC does not warn about the
clause itself, and every call traps. Since 1.1 each call
site is disproved, so `fastc prove` reports every call; in 1.0 they were
`runtime`.

<!-- doc-test: verdicts run-stderr traps -->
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
main::call0->unreachable_fn call_site[0] disproved
```

```text
fastc: contract violated: PO-0378f3122c: @requires((x > 0) && (x < 0)) in unreachable_fn
```

**A contract inside the body.** Contracts go before `fn`. Inside a
body, `@requires` is a parse error (`expected expression`); a dedicated
diagnostic is tracked in [#96](https://github.com/fastc-lang/fastC/issues/96).

<!-- doc-test: expect-error "must come before the function signature" -->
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
but not implemented. Since 1.1 fastC rejects it
(`` `old(...)` is not supported in @ensures yet ``); in 1.0 it accepted
the clause and emitted a call to a C function named `old`, which the C
compiler rejected.

<!-- doc-test: expect-error "is not supported in @ensures yet" -->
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

## 16. Is my spec strong enough?

**Problem.** Every clause is proven. Does that mean the function is
right?

**Pattern.** Only if the contract says what "right" is. A proof shows the
body satisfies the `@ensures`; a weak `@ensures` is satisfied by wrong
bodies too. `fastc mutate` measures this: it makes small changes to a
proven function's body and re-proves each one. A changed body that still
verifies is a spec gap.

<!-- doc-test: verdicts -->
```fastc
@requires(a >= 0)
@requires(b >= 0)
@requires(a <= 1000)
@requires(b <= 1000)
@ensures(result >= 0)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(2, 3);
}
```

```text
add requires[0] runtime
add requires[1] runtime
add requires[2] runtime
add requires[3] runtime
add ensures[0] proven interval
main::call0->add call_site[0] proven syntactic
main::call1->add call_site[1] proven syntactic
main::call2->add call_site[2] proven syntactic
main::call3->add call_site[3] proven syntactic
```

Everything is proven, and `fastc mutate` shows how little that says
(each survivor also prints its diff; two of the four are shown):

```text
$ fastc mutate main.fc
add: 6 mutants: 2 killed, 4 survived, 0 inconclusive, 0 stillborn; score 33% (2/6)
  SURVIVED add#2 return-parameter (line 7): return `a` instead of `(a + b)`
    @@ -7 +7 @@
    -    return (a + b);
    +    return a;
    still proven: @ensures(result >= 0) [PO-d378e29d7c]
  ...
  SURVIVED add#6 replace-operand (line 7): operand `b` to `a`
    @@ -7 +7 @@
    -    return (a + b);
    +    return (a + a);
    still proven: @ensures(result >= 0) [PO-d378e29d7c]
1 function(s) mutated: 2 killed, 4 survived; mutation score 33%
```

`return a;`, `return b;`, `(b + b)` and `(a + a)` all satisfy
`result >= 0`. Only the two mutants that can go negative (`a - b`) or
fall off the end of the function (the dropped `return`) are killed. Say
what the function computes, and every mutant is killed:

<!-- doc-test: verdicts -->
```fastc
@requires(a >= 0)
@requires(b >= 0)
@requires(a <= 1000)
@requires(b <= 1000)
@ensures(result == (a + b))
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(2, 3);
}
```

```text
add requires[0] runtime
add requires[1] runtime
add requires[2] runtime
add requires[3] runtime
add ensures[0] proven smt
main::call0->add call_site[0] proven syntactic
main::call1->add call_site[1] proven syntactic
main::call2->add call_site[2] proven syntactic
main::call3->add call_site[3] proven syntactic
```

```text
$ fastc mutate main.fc --fail-on-survivors
add: 6 mutants: 6 killed, 0 survived, 0 inconclusive, 0 stillborn; score 100% (6/6)
1 function(s) mutated: 6 killed, 0 survived; mutation score 100%
```

**What fastC does.** `fastc mutate` only mutates functions whose
`@ensures` are all proven, and only counts mutants it can judge: one
that no longer compiles is `stillborn`, one whose `@ensures` the
verifier can no longer decide is `inconclusive`. The score is
`killed / (killed + survived)`; `--fail-on-survivors` turns it into a CI
gate. A survivor is a question, not always a bug: some mutants are
equivalent to the original (flipping `>` to `>=` where both branches
return the same value on equality), and some behaviour is deliberately
left open. The operators and the JSON report are described in
[fastc mutate](../cli/mutate.md). For the reviewer's side, see
[fastc review](../cli/review.md): one page with every function's
capabilities and contracts, and what changed since a git ref.

## 17. Reading `discharge.json`

`fastc compile --discharge-output=<path>` writes the report (`-` sends
it to stderr); `fastc prove --output-format json` prints the same
obligations. It has counters and one entry per obligation (this is
recipe 6 with `@requires(amount <= balance)` dropped):

```json
{
  "proven": 1,
  "runtime": 1,
  "unknown": 0,
  "disproved": 1,
  "tiers": {"syntactic": 0, "interval": 0, "smt": 1},
  "obligations": [
    {"id": "PO-c1542c0d86", "function": "withdraw", "clause": "requires", "index": 0, "status": "runtime", "level": "V2", "runtime_check": true, "goal": "amount >= 0", "reason": "precondition: checked at runtime on entry ..."},
    {"id": "PO-2ff093e061", "function": "withdraw", "clause": "ensures", "index": 0, "status": "disproved", "level": "V2", "runtime_check": true, "goal": "result >= 0", "reason": "Z3 found a counterexample ...", "counterexample": {"amount": 524287, "balance": -2, "result": -524289}, "suggestion": {"requires": "amount <= balance"}},
    {"id": "PO-a260f8d010", "function": "withdraw", "clause": "ensures", "index": 1, "status": "proven", "level": "V2", "runtime_check": false, "tier": "smt", "goal": "result == (balance - amount)"}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Stable obligation ID, `PO-` and 10 hex digits: a hash of the function, clause kind and clause text (and, for a repeat of an identical obligation in the same function, its occurrence number), so it survives reordering and edits elsewhere. The runtime message prints it |
| `function` | The function; for a call-site entry, `caller::callN->callee`, where `N` counts the call-site obligations in the caller |
| `clause` | `requires`, `ensures` or `call_site` |
| `index` | Position among that function's `@requires` or `@ensures` clauses, from 0 |
| `status` | `proven` (check removed), `runtime` (check kept), `disproved` (counterexample found; check kept) or `unknown` (Z3 timed out; check kept) |
| `level` | The verification level that applied (`V0` to `V3`) |
| `runtime_check` | Whether the generated C still checks the clause |
| `tier` | `syntactic`, `interval` or `smt`; present only when `proven` |
| `goal` | The clause, with arguments substituted for a call site |
| `reason` | Why a clause was not proven; present when not `proven` |
| `counterexample` | For `disproved`: values of the parameters and `result` that break the clause |
| `suggestion` | For some `disproved` `@ensures`: a `@requires` that Z3 checked makes it hold |

`id`, `level`, `runtime_check`, `goal`, `counterexample`, `suggestion`,
the `disproved` status and counter, the `interval` tier and `tiers` are
new since 1.1. 1.0 reports have `proven`, `runtime`,
`unknown` and the `function`, `clause`, `index`, `status`, `tier` and
`reason` fields.

How to read it:

- **`runtime` is not a failure.** It means "checked on every call".
  Only `proven` removes a check.
- **`disproved` is a finding.** On an `@ensures`, the clause is false
  for the `counterexample` inputs: fix the clause or the body, or add the
  `suggestion` as a `@requires` if callers really never pass such
  values. On a `call_site`, that call can break the callee's
  `@requires`. A function's own `@requires` is not expected to hold for
  every input, so it stays `runtime` (recipe 1) unless it is trivially
  true (recipe 3).
- **Read `reason` for the next step.** "not modelled" or "not encodable"
  means rewrite the clause or the body (recipe 14). An `unknown` whose
  reason names the resource limit may need `--prove-rlimit`; one with
  `"timed_out": true` hit the wall-clock safety net on a busy machine,
  so run it again.
- **`call_site` entries remove a check only together.** They tell you
  which calls are statically safe, and V3 requires them. Since 1.3
  , when every call of a function proves a `@requires`
  clause and nothing else can enter it, that clause's entry check goes:
  it shows `"runtime_check": false, "proven_at_call_sites": true`
  (recipe 20).
- **`assumes`** (since 1.3) lists the callees' `@ensures` clauses an
  obligation's proof could use, and whether each holds by `proof` or by
  its `runtime_check` at the callee's `return`.
- **`checks`** (since 1.3) lists the overflow, division-by-zero and
  bounds checks the verifier tried to prove, with `check_removed`, and
  `safety_checks` counts them (recipe 21). Below V3 they fail nothing;
  since 1.6 an unproven one fails V3 (RFC 0014), unless
  `allow_runtime_checks = true`.
- **Verdicts are cached** in `.fastc/cache/` at the project root (next
  to `fastc.toml`), or in the user cache directory for a file outside a
  project: per SMT query, and since 1.1
  per function, so a rebuild only re-proves functions that changed or
  whose callees' contracts changed. The cache is part of the trusted
  base: anyone who can write to it can make fastC drop checks.

## 18. What is new since 1.0

Everything in this list shipped in 1.1:

- **`fastc prove` and `fastc obligations`** ([#16](https://github.com/fastc-lang/fastC/issues/16)),
  and MCP tools for proving and listing obligations
  ([#17](https://github.com/fastc-lang/fastC/issues/17)).
- **Stable obligation IDs** ([#12](https://github.com/fastc-lang/fastC/issues/12)),
  also in the runtime message (recipe 1).
- **Counterexamples** ([#14](https://github.com/fastc-lang/fastC/issues/14))
  and **suggested repairs** ([#15](https://github.com/fastc-lang/fastC/issues/15))
  for disproved clauses (recipes 4 and 6).
- **Bit-precise integers** ([#13](https://github.com/fastc-lang/fastC/issues/13)):
  unsigned arithmetic wraps as in C and is provable (recipe 4).
- **Path-sensitive verification** ([#20](https://github.com/fastc-lang/fastC/issues/20)):
  branching bodies (recipes 7, 8 and 11) and guarded call sites
  (recipe 10), and an interval tier that needs no solver
  ([#21](https://github.com/fastc-lang/fastC/issues/21)).
- **Verification levels** ([#18](https://github.com/fastc-lang/fastC/issues/18)):
  V0 unchecked, V1 runtime, V2 (default) proven checks removed, V3
  every contract, assertion, invariant, refinement and call-site
  obligation proven or the build fails (since 1.6, every
  safety check too, RFC 0014); configured in `fastc.toml`, with
  `--level`, or per function with `@verify(V3)`.
- **Clauses are checked** ([#19](https://github.com/fastc-lang/fastC/issues/19),
  [#119](https://github.com/fastc-lang/fastC/issues/119)): they are
  typechecked like the body, and calls, `old(...)` and unknown names are
  compile errors (recipes 9, 12 and 15).

Since 1.2: refinement types and loop invariants
([#22](https://github.com/fastc-lang/fastC/issues/22),
[#23](https://github.com/fastc-lang/fastC/issues/23); recipes 18 and 19).
Since 1.3: `is_some` / `is_ok` in clauses
([#137](https://github.com/fastc-lang/fastC/issues/137); recipe 13).
The 2.1 preview supports `a ==> b` in contracts and named predicates.
It evaluates `b` only when `a` holds. For an ASCII whitespace test write
`pred is_ascii_ws(b: u8) = b in {0x09, 0x0A, 0x0C, 0x0D, 0x20};`.
For decimal digits use `b in 48..=57`. Both tests expand to ordinary
comparisons in the canonical specification. `old(...)` is still planned; see
[DIRECTION.md](https://github.com/fastc-lang/fastC/blob/main/DIRECTION.md#where-it-is-going).
New tiers only turn `runtime` into `proven` or `disproved`. A contract
written against 1.0 keeps its meaning, unless it is one 1.1 rejects:
one with a call, `old(...)`, or `.len` on a slice.

## 18. Refine a type instead of repeating a precondition

*Since 1.2.*

**Problem.** Several functions take the same constrained value (a
compression level, a port, a non-zero divisor), and each would repeat
the same `@requires`.

**Pattern.** Name the constraint once with a refinement type. Every
value that flows into it is checked or proven where it is created, and
functions that take it may rely on it without a clause of their own
([Refinement types and invariants](refinements.md)).

<!-- doc-test: verdicts -->
```fastc
type Level = i32 where (self >= 0) && (self <= 9);

fn window_bits(level: Level) -> i32 {
    return (level + 10);
}

fn from_flag(flag: i32) -> i32 {
    if ((flag < 0) || (flag > 9)) {
        return window_bits(6);
    }
    return window_bits(flag);
}

fn main() -> i32 {
    return (from_flag(42) - 16);
}
```

```text
from_flag refinement[0] proven syntactic
from_flag refinement[1] proven interval
```

**What fastC does.** Each call is a flow into `Level`: the literal is
proven by constant folding, and the guarded `flag` by the interval tier.
Both checks disappear, and `window_bits` has none of its own. A flow
that is not proven keeps a check at the call; one that is false is
`disproved`, and a V3 build rejects it.

## 19. Prove a loop with `@invariant`

*Since 1.2.*

**Problem.** A function with a loop has an `@ensures` the verifier
leaves to runtime (recipe 14's `sum_to`).

**Pattern.** State what is true at the top of every iteration with
`@invariant` clauses above the loop: bounds for the loop variable and the
relation each accumulator keeps to it. With the exit condition, the
invariants give the postcondition.

<!-- doc-test: verdicts -->
```fastc
@requires((n >= 0) && (n <= 1000))
@ensures(result == (n * 3))
fn triple_by_adding(n: i32) -> i32 {
    let total: i32 = 0;
    @invariant((i >= 0) && (i <= n))
    @invariant(total == (i * 3))
    for (let i: i32 = 0; i < n; i = (i + 1)) {
        total = (total + 3);
    }
    return total;
}

fn main() -> i32 {
    return (triple_by_adding(7) - 21);
}
```

```text
triple_by_adding requires[0] runtime
triple_by_adding ensures[0] proven smt
triple_by_adding invariant_entry[0] proven smt
triple_by_adding invariant_preserved[0] proven smt
triple_by_adding invariant_entry[1] proven smt
triple_by_adding invariant_preserved[1] proven smt
main::call0->triple_by_adding call_site[0] proven syntactic
```

**What fastC does.** Each invariant is two obligations: it holds on
entry, and one iteration preserves it. Everything is proven, so the C
has neither the invariant checks nor the `@ensures` check. An invariant
that is not proven is checked at the head of every iteration instead,
and a wrong one stops the program there.

## 20. Lean on what a callee promises

*Since 1.3.*

**Problem.** A function calls another whose `@ensures` says exactly what
the caller needs, and the callee's `@requires` holds at every call.

**Pattern.** Nothing to write: after a call returns, the verifier assumes
the callee's `@ensures`, with the arguments for its parameters and the
call's value for `result`. That holds because the clause is checked at
the callee's every `return`, or proven. When every call of a function
proves one of its `@requires`, and nothing else can call it, its entry
check goes.

<!-- doc-test: verdicts -->
```fastc
@ensures(result >= 0)
fn magnitude(x: i32) -> i32 {
    if (x < 0) {
        if (x < (0 - 2147483647)) {
            return 0;
        }
        return 0 - x;
    }
    return x;
}

@requires(total >= 0)
@requires(d > 0)
@ensures(result >= 0)
fn per_person(total: i32, d: i32) -> i32 {
    return total / d;
}

@ensures(result >= 0)
fn share(total: i32, people: i32) -> i32 {
    let t: i32 = magnitude(total);
    if (people > 0) {
        return per_person(t, people);
    }
    return t;
}

fn main() -> i32 {
    return share(10, 2) - 5;
}
```

```text
magnitude ensures[0] proven interval
per_person requires[0] runtime
per_person requires[1] runtime
per_person ensures[0] proven interval
share ensures[0] proven interval
share::call0->per_person call_site[0] proven interval
share::call1->per_person call_site[1] proven interval
```

**What fastC does.** `t >= 0` at the call comes from `magnitude`'s
`@ensures`, so both of `per_person`'s preconditions are proven at its
only call, and `share`'s `@ensures` follows from `per_person`'s. In the
C, `per_person` is just `return (total / d);`: no entry checks, no
`@ensures` check, and no zero-divisor check, since `d > 0` is now
known. The two `@requires` entries say `runtime` but carry
`"runtime_check": false` in `discharge.json`.

A callee's clause is assumed only when it holds whenever the call
returns: the callee runs at V1 or above, never changes its parameters,
returns a value, and is not generic or `unsafe`. An entry check stays
when the function is `main`, is used as a value (a function pointer
could reach it), any call isn't proven (or isn't analysed: a call in a
`for` loop, say), or a C header is emitted (`fastc build` always emits
one). The rules are in [docs/vir.md](https://github.com/fastc-lang/fastC/blob/main/docs/vir.md#modular-verification-87).

## 21. Plain arithmetic for proven operations

*Since 1.3.*

**Problem.** Signed arithmetic, division and indexing carry runtime
traps, and in a hot loop they cost time and block vectorisation.

**Pattern.** Bound the operands with `@requires`, a guard, or loop
`@invariant`s. At V2 and V3, an overflow, division-by-zero or bounds
check the verifier proves can't fire is left out of the C.

<!-- doc-test: verdicts -->
```fastc
@requires((n >= 0) && (n <= 1000))
fn scaled(n: i32) -> i32 {
    return (n * 1000) + 7;
}

fn digit(i: i32) -> i32 {
    let digits: slice(u8) = bytes("0123456789");
    if ((i >= 0) && (i < 10)) {
        return cast(i32, at(digits, cast(usize, i))) - 48;
    }
    return 0 - 1;
}

fn main() -> i32 {
    return (scaled(3) - 3007) + digit(0);
}
```

```text
scaled requires[0] runtime
main::call0->scaled call_site[0] proven syntactic
```

**What fastC does.** The C for `scaled` is `return (((n * 1000)) + 7);`
with no `__builtin_*_overflow` call, and `digit` reads
`digits.data[((size_t)i)]` with no bounds check. `discharge.json` lists
each such check under `checks` (`"kind": "overflow"`, `"div_by_zero"`,
`"bounds"` or `"shift"`, with `"check_removed": true`), and `fastc prove` prints
how many were removed. The arithmetic in `main` mixes call results the
verifier knows nothing about, so its overflow checks stay.

A check stays when it isn't proven, at V0 and V1, and inside contract
clauses, `@assert`s and invariants. An index into a slice is proven
against its length, `s.len` (since 1.4; before, only a local bound to
`bytes("...")` had a known length). Arrays (`arr(T, N)`) are
bounds-checked since 1.3, and their checks can be proven the same way.
Since 1.4 a shift's count check (`"kind": "shift"`) can be proven and
removed too.

## 22. Every element: `forall` and `exists`

*Since 1.6.*

**Problem.** The contract of array code is about every element of a
slice (all written, none equal to `x`, sorted), or about one element
(`result` is in the slice). Without quantifiers it can only bound the
length.

**Pattern.** State it with `forall(k in lo..hi, p)` or
`exists(k in lo..hi, p)` over the half-open range of indexes, reading
elements with `at(s, k)` (see
[Bounded quantifiers](contracts.md#bounded-quantifiers)). A loop gets an
`@invariant` about the part of the slice it has done, `forall(k in 0..i,
...)`, which grows by one element per iteration; on exit, `i == s.len`
makes it the `@ensures`.

<!-- doc-test: verdicts -->
```fastc
@ensures(forall(k in 0..s.len, at(s, k) == v))
fn fill(s: slice(u8), v: u8) -> u8 {
    let i: usize = cast(usize, 0);
    @invariant(i <= s.len)
    @invariant(forall(k in 0..i, at(s, k) == v))
    while (i < s.len) {
        at(s, i) = v;
        i = i + cast(usize, 1);
    }
    return v;
}

@ensures(result == exists(k in 0..s.len, at(s, k) == x))
fn contains(s: slice(u8), x: u8) -> bool {
    let i: usize = cast(usize, 0);
    @invariant(i <= s.len)
    @invariant(forall(k in 0..i, at(s, k) != x))
    while (i < s.len) {
        if (at(s, i) == x) {
            return true;
        }
        i = i + cast(usize, 1);
    }
    return false;
}

@requires(forall(k in 0..s.len, at(s, k) == cast(u8, 120)))
fn all_x(s: slice(u8)) -> usize {
    return s.len;
}

fn main() -> i32 {
    let s: slice(u8) = bytes("fastc");
    discard(fill(s, cast(u8, 120)));
    discard(all_x(s));
    if (contains(s, cast(u8, 116))) {
        return 1;
    }
    return 0;
}
```

```text
fill ensures[0] proven smt
fill invariant_entry[0] proven smt
fill invariant_preserved[0] proven smt
fill invariant_entry[1] proven smt
fill invariant_preserved[1] proven smt
contains ensures[0] proven smt
contains invariant_entry[0] proven smt
contains invariant_preserved[0] proven smt
contains invariant_entry[1] proven smt
contains invariant_preserved[1] proven smt
all_x requires[0] runtime
main::call0->all_x call_site[0] proven smt
```

**What fastC does.** Every clause is proven, so at V2 the C has neither
the quantifier loops nor the bounds checks of `at(s, i)`. In `main`,
`fill`'s `@ensures` describes `s` after the call, which proves the call
site of `all_x`: its precondition, a `forall` over the elements, is
checked where `s` was filled. (`fill` returns a value: a callee's
`@ensures` is assumed only when it does, recipe 20.) The `@requires` of
`all_x` keeps its own entry check, as every `@requires` does, unless
every call site proves it and the function can't be entered otherwise.

`is_sorted` and `max` follow the same pattern; `examples/quantifiers.fc`
proves all four at V3:

```fastc
@ensures(result == forall(k in 1..s.len, at(s, k - cast(usize, 1)) <= at(s, k)))
fn is_sorted(s: slice(u8)) -> bool {
    let i: usize = cast(usize, 1);
    @invariant(i >= cast(usize, 1))
    @invariant((s.len == cast(usize, 0)) || (i <= s.len))
    @invariant(forall(k in 1..i, at(s, k - cast(usize, 1)) <= at(s, k)))
    while (i < s.len) {
        if (at(s, i - cast(usize, 1)) > at(s, i)) {
            return false;
        }
        i = i + cast(usize, 1);
    }
    return true;
}

@requires(s.len > 0)
@ensures(forall(k in 0..s.len, at(s, k) <= result))
@ensures(exists(k in 0..s.len, at(s, k) == result))
fn max(s: slice(u8)) -> u8 {
    let m: u8 = at(s, 0);
    let i: usize = cast(usize, 1);
    @invariant((i >= cast(usize, 1)) && (i <= s.len))
    @invariant(forall(k in 0..i, at(s, k) <= m))
    @invariant(exists(k in 0..i, at(s, k) == m))
    while (i < s.len) {
        if (at(s, i) > m) {
            m = at(s, i);
        }
        i = i + cast(usize, 1);
    }
    return m;
}

fn main() -> i32 {
    let s: slice(u8) = bytes("abc");
    if (is_sorted(s) && (max(s) == cast(u8, 99))) {
        return 0;
    }
    return 1;
}
```

A wrong contract gets a counterexample that names the index:

```fastc
@requires(forall(k in 0..s.len, at(s, k) < cast(u8, 200)))
@ensures(forall(k in 0..s.len, at(s, k) < cast(u8, 200)))
fn cap(s: slice(u8)) -> void {
    if (s.len > cast(usize, 1)) {
        at(s, 1) = cast(u8, 250);
    }
    return;
}
```

```text
PO-...  cap  ensures  forall(k in 0..s.len, at(s, k) < cast(u8, 200)) DISPROVED: k (witness)=1 s.len=2 s[0]=0 s[1]=0
```

`k (witness)` is the index that breaks the clause, and `s[0]`, `s[1]`
are the elements on entry (up to the length, and at most eight). What is not modelled yet: the elements of `arr(T, N)` and of
`Vec[T]`, which stay runtime checks, and any element after a call to a
function that may write memory.

## How this page is tested

Every page under `documentation/docs/` and `docs/` is checked
([#78](https://github.com/fastc-lang/fastC/issues/78)) by
[`crates/fastc/tests/doc_guides.rs`](https://github.com/fastc-lang/fastC/blob/main/crates/fastc/tests/doc_guides.rs),
which runs in CI. It compiles every block fenced as ` ```fastc `; by
default the block must pass `fastc compile`, and the generated C must
build with `cc -std=c11 -Wall -Werror`. fastC code in a ` ```c ` or
unlabelled fence is an error. An HTML comment on the line before the
fence changes the expectation:

| Marker | Meaning |
|---|---|
| `<!-- doc-test: expect-error "text" -->` | fastC must reject the block, with a diagnostic containing `text` |
| `<!-- doc-test: expect-cc-error -->` | fastC accepts it, the C compiler must reject the C |
| `<!-- doc-test: fragment -->` | the block is statements, compiled as the body of `fn main() -> i32` (leading `use` lines stay at the top) |
| `<!-- doc-test: level "V3" -->` | compiled with `--level V3` |
| `<!-- doc-test: verdicts -->` | compiled with `--prove`; the next `text` block must equal the verdict list (checked when `z3` is on `PATH`) |
| `<!-- doc-test: run-stdout -->` | the program is run; the next `text` block must equal its stdout |
| `<!-- doc-test: run-stderr -->` | the program is run; the next `text` block must equal its stderr |
| `<!-- doc-test: tests -->` | `fastc test` is run on the block (since 1.5); it must find a test and every test must pass |
| `<!-- doc-test: file "src/util.fc" -->` | before a fence of any language: the fence is that file of the page's example project, not a test of its own |
| `<!-- doc-test: spec "math" -->` | the same, for `specs/math.fcs` |
| `<!-- doc-test: project -->` | compiled as `src/main.fc` of a project with a `fastc.toml` and the page's `file` / `spec` fences, so `mod util;` and `@implements` work |
| `<!-- doc-test: traps -->` | the block deliberately keeps a check that can fail (a trap, a disproved call, a failing contract), so it is not expected to pass V3; the [V3 adoption benchmark](https://github.com/fastc-lang/fastC/blob/main/benchmarks/v3-adoption/RESULTS.md) leaves it out |

Markers can be combined (`verdicts run-stderr`). Generated C, shell
sessions, output and syntax sketches use another fence language (`c`,
`bash`, `text`).
