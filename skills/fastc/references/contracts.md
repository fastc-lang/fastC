# Contracts, invariants and spec strength

Every `fastc` block here is compiled (and, where marked, proved) by
`scripts/check_skill.py`.

<!-- guide:contracts -->
## Contracts

- `@requires(p)` is what callers must guarantee. Several are ANDed.
- `@ensures(p)` is what the function guarantees; `result` is the return value.
- Clauses are pure: parameters, `result`, arithmetic, comparisons, `&&`,
  `||`, `!`, `is_some(x)` / `is_ok(x)`, `at(s, i)`, and (since 1.6) calls to
  a `pred` or a pure helper. Parenthesize every operator: contracts take
  none of the body shorthand (`((a + b) + c)`, never `a + b + c`).
- Since 1.6, name a repeated condition once:
  `pred in_range(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);` and
  write `@requires(in_range(cp, 0, 1114111))`. A contract may also call a
  `@purity(pure)` function that returns a value, has no loop, recursion or
  `unsafe`, writes nothing but its locals, takes no `mref` / raw pointer,
  and calls only such functions; anything else is a compile error naming the
  rule. The prover inlines the callee (its `@requires` included), so these
  prove like the expanded condition. A spec file may declare
  `const NAME: T = v;` and `pred`s for its clauses (approved like specs).
- Since 1.6, `forall(k in lo..hi, p)` / `exists(k in lo..hi, p)` state `p`
  for every / some `k` with `lo <= k < hi` (half-open; `k` takes the bounds'
  type, `usize` for literals, and must be a new name). Use them for array
  contracts: `@ensures(forall(k in 0..s.len, at(s, k) == v))`,
  `@ensures(result == exists(k in 0..s.len, at(s, k) == x))`. Only in
  `@requires`, `@ensures`, `@assert` and `@invariant`, and `p` follows the
  same contract rules; at runtime each is a loop (O(n) per check). A slice's
  elements are modelled, but a call to a function that writes memory, or a
  write through another slice, forgets them.
- Floats are modelled bit-precisely (since 1.6): `is_nan`, `is_finite`,
  `signbit` and `bit_cast` work in clauses. `result == result` is false for a
  NaN, `x < 0.0` misses `-0.0` (test `signbit(x)`), and a float literal next
  to an `f32` needs `cast(f32, 0.1)`. V3 needs every `f32` / `f64` division
  proven (`@requires(y != 0.0)`, or use `f64ieee`) and every float-to-int
  `cast` bounded.
- Since 1.6, vectors and strings too: `v.len`, `s.len` (a `Str`'s bytes) and,
  in clauses only, `at(v, i)` / `at(s, i)` for integer elements:
  `@ensures(result == forall(k in 0..v.len, at(v, k) != 0))`. A `ref(Vec[T])`
  / `ref(Str)` parameter is modelled (with `vec::len`, `vec::get`,
  `str::byte_count`, `str::byte_at` of it) unless the function could write
  it (an `mref` / raw pointer / slice / by-value struct parameter, `unsafe`,
  reassigning it): then only its `@requires` see it. In code, pass a byte
  view straight to a call: `parse(str::as_bytes(addrm(line)))`.
- Each call to a function with `@requires` creates a **call-site
  obligation** owned by the caller (`caller::callN->callee`). The caller's own
  `@requires` are assumptions when it is proved.
- State behind a reference parameter goes in contracts too (since 1.6):
  `@requires(deref(g).tokens <= 10)` / `@ensures(deref(g).tokens < 10)` for
  `g: mref(Guard)`, `deref(n)` for `n: mref(u32)`. It is proven when nothing
  else can change it: no second parameter that may point at the same struct,
  no `unsafe`, and the reference passed only straight to calls.
- After a call, the caller may assume the callee's `@ensures` (since 1.3):
  a strong `@ensures` on a helper helps prove its callers. When every call
  proves a `@requires`, its entry check is dropped (`fastc prove` says
  `proven at every call site`).

## Refinement types, asserts and loop invariants

Prefer a refined type to repeating the same `@requires` on many functions,
and add `@invariant` clauses to loops whose function has an `@ensures`:

<!-- expect-prove: pass -->
```fastc
type NonZero = i64 where self != 0;

fn div(a: i64, b: NonZero) -> i64 {
    return a / b;
}

fn ratio(a: i64, b: i64) -> i64 {
    if b == 0 {
        return 0;
    }
    return div(a, b);
}

@requires((n >= 0) && (n <= 1000))
@ensures(result == (n * 3))
fn triple(n: i32) -> i32 {
    let total = 0;
    @invariant((i >= 0) && (i <= n))
    @invariant(total == (i * 3))
    for (let i = 0; i < n; i += 1) {
        total += 3;
    }
    return total;
}

fn main() -> i32 {
    return cast(i32, ratio(9, 3)) + triple(2);
}
```

- `type Name = Base where pred;` (pred over `self`). Every value flowing into
  `Name` (let, assignment, return, argument, struct field) is an obligation
  with clause `refinement`; reading one gives the prover the fact for free.
  A refined type may only be a parameter, return, local or field type.
- `@assert(cond);` is an obligation at that point (clause `assert`).
- `@invariant(cond)` lines go directly above `while`/`for`. Each gives two
  obligations, `invariant_entry` and `invariant_preserved`. Bound the loop
  variable and relate every accumulator to it. A loop **without** invariants
  stays unmodelled.
- `ghost let x: T = e;` (always with its type) is erased from the C; only `@assert`, `@invariant`
  and other ghost initializers may read it. Use it to remember an entry value.
- A `refinement` or `invariant_preserved` that is `runtime` means the fact is
  not strong enough yet: strengthen the invariant or guard the value. Never
  weaken a refinement predicate to get a pass without asking the user.
<!-- /guide -->

## Is the spec strong enough?

A proof only shows the body meets the contract. `@ensures(result >= 0)` on a
sum is proven for `return a;` too. Once `fastc prove` passes, run:

```bash
fastc mutate path/to/file.fc                      # survivors, with diffs
fastc mutate path/to/file.fc --function add --json
fastc mutate path/to/file.fc --fail-on-survivors  # exit 1 on any survivor
```

It changes the body of each function whose `@ensures` are all proven (flips a
comparison, changes a constant by one, swaps `+`/`-`, replaces an operand with
another parameter, drops a statement, negates an `if`, returns a parameter)
and re-proves it. A **survivor** is a wrong body the contract still accepts.
Report each survivor to the user with its diff and propose a stronger
`@ensures`; do not change a contract without asking. Some survivors are
equivalent to the original (`>` to `>=` where both branches agree), so say so
when that is the case. `inconclusive` and `stillborn` mutants are not counted.

`fastc check` and `fastc prove` also warn about contracts that verify but say
little: `warning[MC00N] ...` lines (JSON: `lints`). `MC001` means no input
satisfies the `@requires`, `MC002` that the types alone imply the clause,
`MC003` a tautology, `MC004` an `@ensures` that mentions neither `result` nor
an `mref` parameter, `MC005` an output no `@ensures` mentions, `MC006`
unsigned arithmetic that can overflow (or wrap) in a clause, and `MC007` a refinement its
base type implies. **Report each one to the user, with its code and clause.
Do not "fix" it by editing the contract yourself**: strengthening a contract
is a specification change for its owner, and deleting a clause to silence a
warning is weakening it.

## `@panics(never)` and `@example`

Since 1.5, `@panics(never)` means the function cannot trap on any input its
`@requires` allow, and the build fails (at every level) until that is proven:

<!-- expect-prove: pass -->
```fastc
@requires((a >= 0) && (a <= 1000))
@requires((b >= 0) && (b <= 1000))
@ensures(result == (a + b))
@example(add(2, 3) == 5)
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn main() -> i32 {
    return add(2, 3) - 5;
}
```

When it fails, read `panics[].blocking` in `fastc prove --output-format json`:
each trap site has a `kind`, an obligation `id` and often a `counterexample`.
Fix it the way you fix a disproved obligation: add a `@requires` that
excludes the counterexample, guard the operation, or add `@panics(never)` to
a user callee it names (that callee is then proven too). A `callee ... may
trap` on a standard-library function means that function keeps its runtime
checks: avoid the call or ask the user. **Never drop or weaken
`@panics(never)` (to `@panics(no_explicit)` or nothing) to get a pass.**

`@example(f(args) == value)` is a claim the contract must entail. An
`underdetermined` example (JSON `examples[].alternative`) means the
`@ensures` also allow another result: the specification is too weak.
Report it to the user with the alternative and propose a stronger `@ensures`;
`contradicted` and `violates_requires` mean the example and the contract
disagree, which only the owner can settle. **Never delete or edit an
`@example`.** If an example would help, propose it to the user; do not add
examples to `specs/` yourself.

## Allocation: `try_` APIs and `@alloc`

Since 1.6, `vec::push`, `str::push_str` and the other growing prelude
functions trap when memory runs out (listed as `allocation` in the
assumptions ledger). To handle it, use the `try_` variants, which return
`res(_, AllocError)` and leave the container unchanged on `err`:

<!-- expect-prove: pass -->
```fastc
fn add(v: mref(Vec[i32]), x: i32) -> i32 {
    if let err(e) = vec::try_push(v, x) {
        discard(e);
        return -1;
    }
    return 0;
}

@alloc(none)
fn first(v: ref(Vec[i32])) -> i32 {
    if (vec::len(v) == 0) {
        return 0;
    }
    return vec::get(v, 0);
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let r: i32 = add(addrm(v), 5);
    let f: i32 = first(addr(v));
    vec::release(addrm(v));
    return (r + f) - 5;
}
```

`@alloc(none)`: nothing reachable allocates. `@alloc(bounded)`: only
pre-sized containers (`vec::with_capacity`, ...) created outside loops, filled
with `vec::push_within`. Both fail the build when they don't hold; fix the
code (or ask the user), never drop the claim to get a pass.

## Termination: `@decreases` and `@terminates`

Since 1.6, `fastc prove` also says which functions are proven to terminate
(JSON `termination.verdicts`). A counted loop (`while (i < n) { ...; i = i
+ 1; }`) is proven by itself. Any other loop, and every recursive function,
needs a measure: an integer that is non-negative and gets smaller every
iteration or call. `@terminates` makes the build fail until it is proven.

<!-- expect-prove: pass -->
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
@decreases(n)
fn fact(n: i32) -> i32 {
    if (n <= 1) {
        return 1;
    }
    return n * fact(n - 1);
}

fn main() -> i32 {
    return gcd(12, 18) - 6;
}
```

List several components for a lexicographic order: `@decreases(m, n)`.
Every function of a mutually recursive cycle needs its own `@decreases`.
A `decreases_*` obligation that is disproved comes with inputs that break
the measure: fix the measure or the loop, never delete the `@decreases` or
`@terminates` to get a pass (a measure has no runtime check, so V3 needs
its proof). Calls through function pointers are never proven to terminate.

## Untrusted data

Data a peer controls is `untrusted(T)` (`net::recv_untrusted`,
`fs::read_bytes_untrusted`, `io::read_line_untrusted`, an extern declared
`-> untrusted(T)`). Outside a `@validator` you may copy it, pass it where
`untrusted(...)` is expected, read `.len` (trusted) and project it (a
field or element is untrusted too); everything else (a condition, an
operator, an index, a cast, a call taking `T`, a generic call) is an
error that names the validator to call. A validator takes untrusted
input, returns a trusted type and has an `@ensures` saying what valid
means; inside it the value reads as `T`.

```fastc
@validator
@ensures(unwrap_or(result, cast(u32, 0)) < 64)
fn tab_id(msg: untrusted(ref(Str))) -> opt(u32) {
    if str::byte_count(msg) < 1 {
        return none(u32);
    }
    let t: u32 = cast(u32, str::byte_at(msg, 0));
    if t < 64 {
        return some(t);
    }
    return none(u32);
}

fn on_message(msg: untrusted(Str)) -> u32 {
    let m: untrusted(Str) = msg;
    let t = tab_id(addr(m));
    peer::release_str(addrm(m));
    return unwrap_or(t, 64);
}

fn main() -> i32 {
    return cast(i32, on_message(str::make()));
}
```

Call the validator the error names. If none fits, write one, or ask the
user: `peer::assume_valid(x)` skips validation and is listed in every
verdict's assumptions (`assumed_valid`) and by `fastc caps`. Never use it,
or weaken a validator's `@ensures`, to get a pass.
