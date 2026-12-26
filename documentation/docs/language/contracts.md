# Contracts

!!! info "What a proof gets you"
    A proven `@ensures` holds on every return, so callers may rely on it, and its runtime check is removed; an unproven clause keeps a check that aborts. Each kind of proof, its outcome and its limits are in [What proofs guarantee](what-proofs-guarantee.md).

`@requires(<expr>)` and `@ensures(<expr>)` are first-class function
annotations. Every clause is checked. Some are proven at compile time
via SMT and cost zero at runtime. The rest fall back to a runtime trap.

The model is simple: the signature is the operating manual, and the
compiler is the verifier. A `@requires` clause is a promise the caller
makes to the function. An `@ensures` clause is a promise the function
makes back to the caller. fastC enforces both, statically where it can,
dynamically where it must.

For worked recipes (bounds, unsigned wraparound, relating the result to
the inputs, what the verifier can prove), see the
[contracts cookbook](contracts-cookbook.md).

## The basic shape

```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return (value / divisor);
}

@ensures(result >= 0)
fn abs(x: i32) -> i32 {
    if (x < 0) { return (0 - x); }
    return x;
}
```

A few rules to keep in mind:

- Multiple `@requires` clauses on the same function are an implicit
  `AND`. All of them must hold on entry.
- `@ensures` exposes a special `result` identifier bound to the
  function's return value.
- `@requires` is checked at function entry. `@ensures` is checked at
  every `return` site in the body, including early returns.
- Clauses are pure boolean expressions over the function's parameters
  (plus `result` for `@ensures`). No side effects and no allocation.
  Since 1.6 a clause may call a named predicate or a
  `@purity(pure)` function that only reads its arguments and always
  returns ([Calls in contracts](#calls-in-contracts)).

The same annotation works on void functions, where `@ensures` can
constrain global state observable through reference parameters. The
`result` identifier is unavailable in that case.

## The three-tier discharge pipeline

Every obligation runs through three tiers in order. The first tier
that discharges it wins; everything else falls through to the next.

### Tier 1: syntactic

Always on. Walks the AST and tries to fold the clause to literal
`true` using cheap structural pattern matches:

- Constant folding (`@requires(1 + 1 == 2)`).
- Tautology detection (`@requires((x > 0) || (x == 0) || (x < 0))`
  collapses to `true`).
- Identity arithmetic (`@ensures(x + 0 == x)`).
- Unsigned-parameter shortcuts (`@requires(n >= 0)` for a parameter
  declared `n: u64` is true by construction).

If the clause folds to `true`, the runtime check is elided entirely.
Zero cost. Tier 1 runs even with `--no-prove` because there is no
failure mode to surface and no external dependency.

### Tier 2: SMT

Before Z3 runs, an interval analysis over the same verification IR
(#21) tries to prove the clause without a solver, with the same trap
rules. Its proofs report tier `interval`.

Opt-in via `--prove`. Shells out to `z3 -smt2 -in`. Each query is
bounded by Z3's deterministic resource limit (`(set-option :rlimit
N)`), and by a wall-clock safety net enforced by killing the process.
See [Proof budget](#proof-budget) below.

The encoding is body-aware:

- Every parameter becomes a Z3 constant of the matching sort: a
  bitvector of the type's width for 32- and 64-bit integers
  (`QF_BV`, so arithmetic wraps or traps exactly as in the emitted
  C), `Bool` for `bool`.
- For `@ensures`, an additional `result` constant of the return
  type is declared.
- The function's `@requires` clauses are fed in as assumptions so
  the postcondition can lean on the precondition.
- When the verification IR models the body (loop-free code: `if` /
  `else`, `let`, assignments to locals, calls and multiple returns;
  see [docs/vir.md](https://github.com/fastc-lang/fastC/blob/main/docs/vir.md)),
  every path to a `return` must establish the clause, with branch
  conditions as assumptions. Otherwise `result` is unconstrained and
  the obligation stays a runtime check.

The pipeline `assert (not <clause>)` and checks for `unsat`. `unsat`
means no counterexample exists; the clause is proven and the
runtime trap is elided. `sat` means Z3 found a counterexample and
the runtime trap stays in. `unknown` (the resource limit ran out) or a
wall-clock timeout drops to tier 3.

### Tier 3: runtime trap

The fallback. Anything tier 1 and tier 2 couldn't prove lowers to
`if (!cond) fc_trap()` in the generated C. This is the v1.5
baseline; later tiers are pure optimization. The proof gap stays
observable in the binary and in `discharge.json`, so a failed
proof never silently weakens the program.

## --prove / --no-prove / --prove-rlimit

The discharge pass is configured at the CLI:

- `--prove` enables tier 2. Z3 must be on `PATH`; if it isn't,
  fastC degrades to a warning plus tier-3 fallback rather than
  failing the build.
- `--no-prove` (the default for `fastc check`) skips tier 2
  entirely. Tier 1 still runs because it's free.
- `--prove-rlimit=<N>` and `--prove-timeout-ms=<ms>` override the
  per-query solver bounds; see [Proof budget](#proof-budget).
- `--discharge-output=<path>` writes the report JSON to that path.
  Passing `-` writes the report to stderr instead, which is
  useful for piping into other tooling.

The intended split is `fastc check --no-prove` for the inner
loop and `fastc compile --prove` (or a dedicated CI job) for the
full discharge run. The same source compiles under both modes;
only the report and the elision pattern differ.

## Proof budget

Since 1.3, whether an obligation is proven does not
depend on how busy the machine is (#141). Each Z3 query has two
bounds:

| Bound | Flag | `[verification]` key | Default | Decides |
|---|---|---|---|---|
| Resource limit | `--prove-rlimit <N>` | `prove_rlimit` | 10000000 | the verdict |
| Ceiling of adaptive effort | `--prove-rlimit-max <N>` | `prove_rlimit_max` | 16 x `prove_rlimit` | how far an `unknown` is retried |
| Wall-clock safety net | `--prove-timeout-ms <MS>` | `prove_timeout_ms` | 60000 | nothing; it only stops a starved or wedged solver |

The resource limit counts Z3's own units of work, not time. The same
source, the same Z3 binary and the same limit give the same answer
(`proven`, `disproved` or `unknown`) on any machine, under any load,
on every run. Before 1.3 the budget was 500 ms of wall-clock time, so
a correct program could fail `--level V3` on a busy machine: 4 of 24
parallel builds of the agent-bug showcase did.

The flags are the same on `fastc build`, `run`, `compile`, `prove`,
`obligations`, `mutate` and `review`. The flag wins over fastc.toml,
which wins over the default:

```toml
[verification]
default = "V3"
prove_rlimit = 20000000      # raise for projects with costly proofs
prove_timeout_ms = 120000    # raise on slow or heavily shared CI runners
```

The default limit was calibrated on the test suite, the examples, the
showcase and the agent-harness tasks with Z3 5.5.0. Half of all
queries need under 1,000 units and nine in ten under 30,000. The
costliest query any of them must prove needs about 1.5 million
(`examples/refinements_demo.fc`; the showcase's needs about 150,000),
and the costliest answer of any kind, a counterexample, about 2.4
million. The default leaves a margin of about 4 to 7 times. Spending all 10
million units takes Z3 roughly 2 to 9 seconds on an idle machine;
almost every query finishes in milliseconds.

### Adaptive effort

Since 1.6, an obligation Z3 answers `unknown` at the resource limit is
tried again at 4 times the limit, then 4 times that, up to the ceiling
(`prove_rlimit_max`, default 16 times `prove_rlimit`: 10, 40 and 160
million units). Only `unknown` moves to the next step; a proof, a
counterexample or a wall-clock timeout is final. Every step is an
ordinary, deterministic query with its limit in the script, so the same
source and settings give the same verdict at the same effort on every
run, and each step is cached on its own: the second build of an
unchanged function runs no solver at all.

The report says when an obligation needed more than the limit:

```json
{"id": "PO-01669b1827", "function": "seq_count", "clause": "invariant_preserved",
 "status": "proven", "effort": {"rlimit": 160000000, "base": 10000000},
 "expensive": "expensive: @invariant[2] in seq_count was proven only at 16x the resource limit ..."}
```

`expensive` names the obligation and what makes it cheaper (for a loop
invariant: state it against values the body changes in the same step,
add the bounds it relies on as invariants of their own, split
conjunctions). `fastc prove` prints `[effort 16x: rlimit 160000000]`
after the status, and `fastc verify` shows the hint for an obligation
that is still `unknown` at the ceiling.

Why: natural invariants over counters, such as `count <= pos - start`
across a recursive call, need about 10 times the default limit. Before
1.6 they came back `unknown`, and coding agents rewrote proofs for 40 to
70 turns; with adaptive effort 41 of the 43 such versions from those
runs are decided. The cost is paid only by obligations that would
otherwise be `unknown`: one that stays `unknown` at the ceiling costs
about 21 times one query, once.

The ceiling is approved with the specs, like the other gate settings
([fastc spec](../cli/spec.md#the-gate-settings)): it decides what a
build proves. `prove_rlimit_max = 10000000` (equal to the limit) turns
escalation off.

The two ways a query can run out are reported differently:

- **Resource limit spent:** `status: "unknown"`, with a reason that
  names the last limit tried (`Z3 spent its resource limit (rlimit
  160000000, adaptive effort included) ...`). This is a property of the
  clause: it happens on every run. At V3 it fails the build (unless
  `allow_unknown = true`); split the clause or add the facts it needs.
- **Safety net fired:** `status: "unknown"` with `"timed_out": true`,
  and the reason starts `solver timed out (machine load?)`. The
  machine was too busy for Z3 to finish within the safety net. Such a
  verdict is never written to the proof caches, and a build that had
  one is not stored in the build cache, so the next run tries again. At
  V3 the error says so; re-run, or raise `--prove-timeout-ms`.

`--prove-budget` (`compile`) and `--budget` (`prove`, `mutate`)
still parse, as deprecated aliases of `--prove-timeout-ms`.

The resource limit is part of every proof-cache key. Z3's unit counts
can change between Z3 releases, so a Z3 upgrade may move a borderline
query across the limit; the cache keys include the Z3 binary too.

## Choosing a solver

*Since 1.6, #90.* The SMT tier can use
[cvc5](https://cvc5.github.io/) as well as Z3. `solver` under
`[verification]` picks the mode, and `--solver` overrides it on every
command that proves (`build`, `run`, `compile`, `test`, `prove`,
`obligations`, `mutate`, `review`):

```toml
[verification]
solver = "cross-check"   # "z3" (default), "cvc5", "portfolio" or "cross-check"
```

| Mode | Proven when | Use it for |
|---|---|---|
| `z3` | Z3 answers `unsat` | the default, as before |
| `cvc5` | cvc5 answers `unsat` | checking a project with the other solver |
| `portfolio` | Z3 answers `unsat`, or Z3 gives no verdict and cvc5 answers `unsat` | proving more: cvc5 decides some bit-vector queries, products in particular, that Z3 gives up on |
| `cross-check` | both answer `unsat` | relying on two independent solvers instead of one |

Under `cross-check`, a `sat` from either solver is a counterexample and no
verdict from either is `unknown`. If one solver answers `unsat` and the
other `sat`, one of them has a bug: the obligation is not proven, its
check stays, and the build fails at every level with `the solvers
disagree: PO-...`, naming where both forms of the query were saved
(`.fastc/disagreements/`). Report it; until it is fixed, build with the
solver you trust. `portfolio` is reproducible because its rule is fixed,
Z3 first, not "whichever finishes first". THREAT_MODEL.md (*Two solvers*)
says what each mode trusts.

cvc5 is found through `FASTC_CVC5`, else as `cvc5` on `PATH`; a mode that
needs it fails when it is missing. Its budget is deterministic too: the
same `prove_rlimit`, counted in cvc5's own resource units
(`--rlimit-per`). On the examples, the showcase and the test suite, every
query either solver can answer needs under a million cvc5 units, so a
budget that is enough for Z3 is enough for cvc5. cvc5 counts a SAT
conflict as one unit, so a query that spends the whole budget in SAT
search can take cvc5 longer than Z3; the wall-clock safety net bounds
it. Each solver's answers are cached under its own version, so switching
modes never reuses another solver's verdict, in the project's cache or a
shared one (`FASTC_CACHE_DIR`).

In a project with specs, `solver` is one of the gate's approved settings
(like `allow_unknown`): changing it fails `fastc build` until `fastc spec
approve` records it, and leaving `cross-check` counts as a weakening.

With a mode other than `z3`, `fastc prove --output-format json` and
`discharge.json` record who decided: a top-level `solver` object (`mode`,
both versions, both budgets) and, on each obligation and safety check the
SMT tier ran, `solvers`, for example `{"z3": "unsat", "cvc5": "unsat"}`.
See [fastc prove](../cli/prove.md#solvers).

## The discharge.json artifact

Every build emits a structured report. The shape:

```c
{
  "proven": 7,
  "runtime": 3,
  "unknown": 1,
  "obligations": [
    {
      "function": "safe_div",
      "clause": "requires",
      "index": 0,
      "status": "proven",
      "tier": 1
    },
    {
      "function": "abs",
      "clause": "ensures",
      "index": 0,
      "status": "proven",
      "tier": 2
    },
    {
      "function": "complex_pred",
      "clause": "requires",
      "index": 0,
      "status": "unknown",
      "reason": "Z3 spent its resource limit (rlimit 10000000) ..."
    }
  ]
}
```

The aggregate counts at the top are the headline number. Each
entry in `obligations` records:

- `function` — the mangled, module-qualified function name.
- `clause` — one of `requires`, `ensures`, or `call_site`. The
  last is the N1 call-site discharge (covered below) for direct
  calls, method dispatch, and fn-pointer bindings.
- `index` — zero-based position of the clause inside the
  function's clause list. `@requires[0]`, `@requires[1]`, etc.
- `status` — `proven`, `runtime`, or `unknown`.
- `tier` — `syntactic`, `interval` or `smt`, present only for `proven`.
- `reason` — a kind-aware diagnostic hint, present for `runtime`
  and `unknown`.

The schema is stable across the v1 to v2 path: consumers of
`discharge.json` (the `cert-report` tool, `fastc-mcp`, agent
tooling) never have to handle a shape change.

## The on-disk caches

Proof results are cached inside the project, in `.fastc/` next to
`fastc.toml`, at two levels. A file outside any project uses
`fastc/proofs/.fastc/` in the user cache directory (`$XDG_CACHE_HOME`,
`~/.cache` or `~/Library/Caches`). The paths below are relative to that
root.

**Per function.** Each function's finished obligation records are stored
whole:

```c
.fastc/cache/queries/discharge/<key>.json
```

A record holds every obligation of the function: ID, status, tier,
counterexample, suggested `@requires`, level and span. On a hit fastC
neither encodes the function nor starts Z3. The key is a SHA-256 over
the function's canonical source and contracts (formatted, so whitespace,
comments and positions don't count), the types the typechecker gave its
expressions (so a struct field or const that changes type elsewhere
re-proves it), the signatures and contracts of the functions it calls,
its verification level, the solver setup (tiers,
budget, the Z3 binary) and the compiler identity (version plus the
executable's size and mtime).

Editing a function's body re-proves that function only. Changing its
signature or a contract also re-proves its callers, because their
call-site obligations depend on it. Moving code around changes nothing.

**Per SMT query.** Underneath, each solver query is cached by the
SHA-256 of its SMT-LIB text, so identical queries in different functions
are solved once:

```c
.fastc/cache/discharge/<sha256-of-smt-text>.json
```

Unreadable or mismatched entries count as misses. Old entries pile up;
`rm -rf .fastc/cache/` is always safe and only costs a full re-prove.

## When the solver runs out

If Z3 spends its resource limit, the obligation gets
`status: "unknown"` and the runtime trap stays in. The report's
`reason` field looks like:

```text
Z3 spent its resource limit (rlimit 160000000, adaptive effort
included) on @ensures[0] in complex_pred without an answer. Try
splitting the clause into smaller conjuncts (each is discharged
independently) or adding the facts it needs as @invariant / @requires
clauses; raising --prove-rlimit-max / `prove_rlimit_max` under
[verification] in fastc.toml rarely helps. The runtime check is still
emitted.
```

Two ways to react:

1. **Split the clause.** Multiple `@requires` are an implicit
   `AND`, but each clause is discharged independently. A single
   complex predicate `@requires(p1 && p2 && p3)` can become
   three smaller clauses that the tier-1 syntactic pass can
   often catch piecemeal.
2. **Raise the limit.** Adaptive effort already tries up to 16 times
   the limit. `--prove-rlimit-max=500000000` lets it go further, and
   `--prove-rlimit=50000000` starts every obligation at five times the
   default. Useful for clauses that genuinely need more; less useful as
   a blanket fix.

A failed proof is never silently fatal. The runtime check is
emitted regardless of whether tier 2 ran, returned `sat`, or
timed out.

## Call-site discharge

Tier 2 proves clauses that are *universally true* over their
parameters. A precondition like `@requires(x > 0)` isn't
universally true — it depends on what the caller passed — so by
itself it would always fall to runtime.

The N1 call-site pass closes that gap. For every call site
`caller(args)` to a function `f` with `@requires`, fastC
substitutes the call's arguments for `f`'s parameters in each
`@requires` clause and runs the resulting expression through the
same three-tier pipeline. Direct calls, method dispatch, and
bound fn-pointers (`let g = f; apply(g, x)`) all discharge. Since 1.4
(#169) every such call gets one obligation per clause,
wherever the call is and whatever the clause contains (a `cast`, a
call, a field); one the verifier can't encode is listed as `runtime`
with the reason, never left out.

A small example:

```fastc
@requires(divisor != 0)
fn safe_div(value: i32, divisor: i32) -> i32 {
    return (value / divisor);
}

fn use_it() -> i32 {
    return safe_div(10, 5);
}
```

At the call site `safe_div(10, 5)`, `divisor` substitutes to `5`,
the clause becomes `5 != 0`, and tier 1 constant-folds it to
`true`. The call-site obligation is reported with
`"clause": "call_site"` and `"status": "proven"`. The callee's
own `@requires` runtime trap stays in for defense in depth, but
the report shows that this specific call site is statically safe.

Caller `@requires` clauses are also passed in as assumptions, so
a call like `safe_div(x, 2)` inside a function declared
`@requires(x > 0)` discharges both the substituted clause and any
postcondition the caller may want to prove over the call's
result.

Opaque fn-pointer parameters — `fn apply(f: fn(i32) -> i32, x: i32)`
where the callee isn't statically known — fall through to runtime.
Whole-program callee inference is a v2.x follow-up; for now the
call-site report flags those as `runtime` with a hint pointing at
the parameter.

## Stateful functions

*Since 1.6 ([#271](https://github.com/fastc-lang/fastC/issues/271)).*
A clause can read the memory behind a reference parameter: the pointee
`deref(n)` of an `mref(u32)`, a field `deref(g).tokens` (or
`g.tokens`) of a struct, a `Vec` field's length `deref(s).data.len`. The
verifier tracks them through the body, binds them at call sites and
assumes a callee's `@ensures` about them after the call, so the
functions that change a module's state can carry proven contracts:

<!-- doc-test: verdicts -->
```fastc
struct Guard {
    tokens: u32,
    failures: u32,
}

@requires(deref(g).tokens <= 10)
@ensures(deref(g).tokens < 10)
fn take(g: mref(Guard)) -> bool {
    if deref(g).tokens == 0 {
        return false;
    }
    deref(g).tokens = deref(g).tokens - 1;
    return true;
}

@requires(deref(g).tokens <= 10)
@ensures(deref(g).tokens < 10)
fn take_two(g: mref(Guard)) -> bool {
    if !take(g) {
        return false;
    }
    return take(g);
}

fn main() -> i32 {
    return 0;
}
```

```text
take requires[0] runtime
take ensures[0] proven interval
take_two requires[0] runtime
take_two ensures[0] proven interval
take_two::call0->take call_site[0] proven interval
take_two::call1->take call_site[0] proven interval
```

An `@ensures` reads them at the `return`; `@requires`, on entry. Past
the `@requires` a parameter's state is tracked only when nothing else can
change it: no `unsafe` code, no second parameter that may point at the
same struct (or into it), the parameter not reassigned, and used only as
`deref(g)`, a field, or passed straight to a call that does not return a
reference. Otherwise an `@ensures` over it stays a runtime check. A call
that gets the struct mutably (`g`, `addrm(deref(g))`, `addrm(deref(g).f)`)
forgets what it may change, except what the callee's `@ensures` say. See
[VIR: places](https://github.com/fastc-lang/fastC/blob/main/docs/vir.md#places-behind-reference-parameters-271-since-16).

## Contracts that mislead

*Since 1.4.* A contract can verify and still say much less than it appears to. A tautology is proven by the syntactic tier. An `@ensures` that the return type already implies is proven by Z3 without looking at the body. Every `@ensures` of a function whose `@requires` can never hold is proven vacuously. None of this is unsound, which is why fastC warns about it rather than rejecting it. The person who owns the contract decides what it should say.

| Code | Name | Warns about | Example | Needs Z3 |
|---|---|---|---|---|
| `MC001` | `unsatisfiable-requires` | No input satisfies the `@requires` (with refined parameter types), so every `@ensures` is proven vacuously and every call is rejected | `@requires(x > 10)` and `@requires(x < 5)` | yes |
| `MC002` | `type-implied` | An `@ensures` implied by the `@requires` and the parameter and return types alone (the body isn't needed), or a `@requires` implied by the parameter types | `@ensures(result <= 255)` on a `u8` result; `@requires(n >= 0)` on a `u32` | for all but unsigned `>= 0` |
| `MC003` | `tautology` | A clause true by its shape (since 1.6, `x == x` only when `x` is not a float: a NaN is not equal to itself) | `@ensures(result >= result)` on an integer, `@ensures(true)` | no |
| `MC004` | `constrains-nothing` | An `@ensures` that mentions neither `result`, an `mref` parameter nor (since 1.6) the elements of a slice parameter: it promises nothing about what the function produces | `@requires(x > 0)` with `@ensures(x > 0)` | no |
| `MC005` | `unconstrained-output` | A function with `@ensures` that leaves an output unmentioned: its result, a field of its struct result, or an `mref` parameter (since 1.6, a slice parameter's elements) the body writes | `@ensures(result.count >= 1)` on a struct with a `total` field too | no |
| `MC006` | `wrapping-arithmetic` | Unsigned `+` or `-` in a clause that can overflow within the `@requires` range: since 1.6 (RFC 0033) checking the clause traps there, and in an `@overflow(wrap)` function the clause holds (or fails) about the wrapped value | `@ensures(result == (a - b))` on `u32` without `@requires(a >= b)` | yes |
| `MC007` | `refinement-implied-by-base` | A refinement predicate its base type already implies | `type Byte = u8 where self <= 255;` | yes |
| `MC008` | `empty-range` | Since 1.6: a [quantifier](#bounded-quantifiers) whose range is empty whenever the `@requires` hold, so its `forall` is true (its `exists` false) whatever its condition says | `@requires(n == 0)` with `@ensures(forall(k in 0..n, at(s, k) == 5))` | yes |

`MC006` skips a sum or difference that the clause also compares with one of its own operands (`(a + b) >= a`), because that is the idiom for testing for wrapping. `MC005` reports a result that no `@ensures` mentions only when the `@ensures` don't describe an `mref` parameter either: a function that updates its argument often returns just a status.

Where they show up:

- `fastc check` runs the lints that need no solver and prints them as `warning[MC003] f: @ensures(result >= result): ...`. Its JSON status line (and the MCP `check` tool) gets a `lints` array.
- `fastc prove` (and the MCP `prove` tool) runs all of them when Z3 is available. Text output prints the warnings after the summary; JSON gets a top-level `lints` array of `{code, name, severity, function, clause, index, goal, message, method, counterexample?}`. `method` is `syntactic` or `smt`. The array is left out when there are no lints.
- `fastc build` prints them.
- `fastc review` lists them in a "Contracts that mislead" section and in each function's spec-strength line (see [fastc review](../cli/review.md)).

Lints are warnings and never change a verdict. To make them fail `fastc build`, `fastc run`, `fastc check` and `fastc prove`:

```toml
[lints]
misleading_contracts = "deny"   # default "warn"
```

When an agent sees one of these warnings, it should report it to the person who owns the contract, with the code and the clause. It should not "fix" it by editing the contract on its own: strengthening a contract is a specification change. `fastc mutate` is the complement: it finds bodies the contract does not rule out.

## Calls in contracts

*Since 1.6, [#324](https://github.com/fastc-lang/fastC/issues/324), [RFC 0023](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0023-contract-expressiveness.md).*
A condition used in many contracts can be named once, as a predicate,
and called from `@requires`, `@ensures`, `@assert` and `@invariant`:

```fastc
pred in_range(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);
pred all_pos(s: slice(i32)) = forall(i in 0..s.len, at(s, i) > 0);

@requires(in_range(cp, 0, 1114111))
@ensures(in_range(result, 0, 1114111))
fn keep(cp: u32) -> u32 {
    return cp;
}

@requires(all_pos(s))
@requires(s.len > 0)
@ensures(result > 0)
fn first(s: slice(i32)) -> i32 {
    return at(s, 0);
}
```

`pred name(params) = e;` is a `@purity(pure)` function returning `bool`
whose body is the specification expression `e` (quantifiers allowed, an
integer literal typed by the operand it meets). Code may call it too.

A contract may also call a `@purity(pure)` function when it

- returns a value, is not generic, `unsafe` or `extern`;
- only reads its arguments: no `mref`, raw pointer, `own` or function
  pointer parameter, and no store through an index, a field or a
  pointer;
- always returns: no loop, no `unsafe` block, and no recursion, through
  its body or its own contracts;
- calls only functions that meet the same rules, by name (a call
  through a parameter, a local or a `match` binder that holds a function
  is refused).

Its body may `match` on an enum, use `if let` and `is(e, E_V)`, and build
variants. The verifier inlines such a body when it reads only tags (arms
without binders, `is`); one that reads a payload is checked at runtime.

```fastc
@purity(pure)
@requires(d != 0)
fn quot(x: i32, d: i32) -> i32 {
    if (x < 0) {
        return 0;
    }
    return x / d;
}

@requires(quot(x, 2) > 3)
@ensures(result > 7)
fn big(x: i32) -> i32 {
    return x;
}
```

Any other call is a compile error that names the rule it breaks. At
runtime the call runs as written, and the callee checks its own
`@requires` on entry (a function a contract calls never loses that
check). The verifier inlines the callee's body, so a proof about
`in_range(cp, 0, 1114111)` is a proof about `(cp >= 0) && (cp <=
1114111)`; a call that could trap (on the callee's `@requires`, an
argument that overflows, a division in its body) is never proven not
to. A callee the verifier can't inline (a refined parameter, a body over
4000 nodes, a construct VIR does not model) leaves the clause a runtime
check, with the reason in the report. Calls stay out of refinement
predicates (`where`) and `ghost let` initializers.

## Bounded quantifiers

*Since 1.6, [#89](https://github.com/fastc-lang/fastC/issues/89), [RFC 0012](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0012-bounded-quantifiers.md).*
A contract can state a property of every index in a range, or of some
index in it:

```fastc
@ensures(forall(k in 0..s.len, at(s, k) == v))
fn fill(s: slice(i32), v: i32) -> void {
    let i: usize = cast(usize, 0);
    @invariant(i <= s.len)
    @invariant(forall(k in 0..i, at(s, k) == v))
    while (i < s.len) {
        at(s, i) = v;
        i = i + cast(usize, 1);
    }
    return;
}

@ensures(result == exists(k in 0..s.len, at(s, k) == x))
fn contains(s: slice(i32), x: i32) -> bool {
    for (let i: usize = cast(usize, 0); i < s.len; i = i + cast(usize, 1)) {
        if (at(s, i) == x) {
            return true;
        }
    }
    return false;
}
```

- `forall(k in lo..hi, p)` is true when `p` holds for every integer `k`
  with `lo <= k < hi`, and `exists(k in lo..hi, p)` when it holds for at
  least one. The range is **half-open**: `0..s.len` is every index of
  `s`, and a range with `hi <= lo` is empty (`forall` true, `exists`
  false).
- `k` has the type of the bounds: they must be one integer type, an
  integer literal takes the other bound's type (`0..s.len` is `usize`),
  and two literals make the range `usize`. Use `cast(i32, 0)..n` for
  another type. `k` must not shadow a parameter, a local, a constant or
  `result`.
- `p` is a `bool` condition with the usual contract rules: no calls,
  integer literals take their type from the other operand. It usually
  reads elements with `at(s, k)`, and can use other quantifiers.
- Quantifiers are allowed in `@requires`, `@ensures`, `@assert`,
  `@invariant` and the clauses of a [spec file](spec-files.md); not in
  code, and not in a refinement predicate.
- `forall`, `exists` and `in` are not keywords: a function named
  `exists` is still called as `exists(x)`.

**At runtime** a quantifier is a loop. `lo` and `hi` are evaluated once,
then `p` for `k = lo, lo + 1, ...` until the answer is known: the first
`k` where `p` is false (for `forall`) or true (for `exists`). Each
iteration keeps every check of `p`, so `forall(k in 0..(s.len + 1),
at(s, k) > 0)` traps on reading `s[s.len]` rather than reading out of
bounds. A check costs O(hi - lo) evaluations of `p`, and an unproven
`@invariant` runs at the head of every iteration, so a quantified
invariant can make its loop O(n^2) at V1. A proven clause has no check
at V2 and V3, which is where quantifiers are meant to be paid for.

**What the verifier models.** Since 1.6 a slice is modelled by its
length and, when they are integers, its elements (an SMT array):
`at(s, i)` reads them in code and contracts, `at(s, i) = v` writes them,
and an `@ensures` reads them as they are at the `return`. Slices may
overlap, and a pointer or a field can point into one, so a write through
any other slice, pointer or field forgets the elements of every slice in
scope; a call forgets them too, unless the callee never writes memory
(no store through an index, a pointer or a field, and calls only to such
functions). After a call, the callee's `@ensures` describe the
argument's elements as they are when it returns. A body the verifier
does not model says nothing about the elements at its `return`. The
elements of arrays (`arr(T, N)`) and of `Vec[T]` are not modelled yet:
a clause about them stays a runtime check.

**How it is proven.** A quantified goal (`forall` in an `@ensures`) is
proven at a *witness*: one unknown index stands for all of them, and a
counterexample names it (`k (witness)`), with the slice's first elements
(`s[0]`, `s[1]`, ...). An assumed `exists` gets an unknown index of its
own. An assumed `forall` (a `@requires`, an `@invariant` at the loop
head, a callee's `@ensures`) and a goal `exists` are tried at a few
candidate indexes: the range's ends, the witnesses, and the indexes the
function reads. That keeps the query quantifier-free, which Z3 decides
quickly. When the candidates are not enough, fastC asks the query again
with SMT quantifiers, which can still prove it, within the same
[resource limit](#proof-budget). An `@ensures` with a quantifier is
checked one `return` at a time. Loops need `@invariant`s as usual
([recipe 19](contracts-cookbook.md#19-prove-a-loop-with-invariant)): for
array code, the invariant says what is true of the part of the slice
the loop has done (`forall(k in 0..i, ...)`). The interval tier proves a
quantifier only when its range is empty or its condition holds for every
index; the rest is Z3's.

[Recipe 22](contracts-cookbook.md#22-every-element-forall-and-exists)
proves a fill, a linear search, a sortedness check and a maximum;
`examples/quantifiers.fc` has all four.

## Contracts over floats

*Since 1.6, [#322](https://github.com/fastc-lang/fastC/issues/322), [RFC 0020](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0020-ieee-floats.md).*
The verifier models floats bit-precisely, with IEEE 754 semantics, so a
float contract is proven or disproved like an integer one. `is_nan(x)`,
`is_finite(x)`, `signbit(x)` and `bit_cast(T, x)` are usable in clauses.

<!-- doc-test: traps -->
```fastc
// Disproved: `-0.0 < 0.0` is false, so y = -0.0 gets through and
// 1.0 / -0.0 is -inf.
@ensures(is_nan(result) || (result >= 0.0))
fn ratio(x: f64ieee, y: f64ieee) -> f64ieee {
    if ((x < 0.0) || (y < 0.0)) {
        return 0.0;
    }
    return x / y;
}

fn main() -> i32 {
    return 0;
}
```

Test the sign with `signbit(y)` instead and it is proven. Things to know:

- `x == x` is false for a NaN: `@ensures(result == result)` on a float is disproved, not a tautology.
- `0.1 + 0.2 == 0.3` is false (rounding to nearest gives `0.30000000000000004`); the verifier computes exactly what the C does.
- A NaN's sign after an operation depends on the machine, so the verifier assumes any; a counterexample shows a NaN as `"-NaN (bits 0xfff8000000000001)"`.
- A float literal next to an `f64ieee` takes its type; next to an `f32`, write `cast(f32, 0.1)`.
- An `f32` / `f64` division is a `div_by_zero` check (it traps on `0.0` and `-0.0`), and a float converted to an integer an `overflow` check; V3 needs them proven, by `@requires(y != 0.0)` or a range for the conversion. An `f32ieee` / `f64ieee` division has no check.

## Vectors and strings in contracts

*Since 1.6* ([RFC 0017](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0017-specs-over-runtime-data.md)).
A clause reads a vector's or string's length and elements, through any
`ref` / `mref`: `v.len`, `s.len` (a `Str`'s length in bytes, also usable
in code), and `at(v, i)` / `at(s, i)` for vectors of integers or `bool`
and for strings (clauses only; in code, `vec::get` and `str::byte_at`).
An `at` past the end traps, like a slice's. For `str::byte_at(s, i)`,
prove `i < s.len` with a guard or a precondition. This also works inside
`@panics(never)` functions. When a missing byte is expected, use
`str::get_byte(s, i)`: it returns `none` outside the string and `some(b)`
for every byte in range, including a zero byte.

The verifier models a `ref(Vec[T])` or `ref(Str)` parameter's length and
integer elements, and `vec::len`, `vec::get`, `str::byte_count` and
`str::byte_at` of it:

<!-- doc-test: verdicts -->
```fastc
@ensures(result == forall(k in 0..v.len, at(v, k) != 0))
fn all_nonzero(v: ref(Vec[u8])) -> bool {
    let i: usize = 0;
    @invariant(i <= v.len)
    @invariant(forall(k in 0..i, at(v, k) != 0))
    while (i < vec::len(v)) {
        if (vec::get(v, i) == 0) {
            return false;
        }
        i = i + 1;
    }
    return true;
}

fn main() -> i32 {
    return 0;
}
```

```text
all_nonzero ensures[0] proven smt
all_nonzero invariant_entry[0] proven smt
all_nonzero invariant_preserved[0] proven smt
all_nonzero invariant_entry[1] proven smt
all_nonzero invariant_preserved[1] proven smt
all_nonzero::call0->vec__get_u8 call_site[0] proven smt
```

Past its `@requires`, a parameter's view holds only when nothing in the
function can write the vector: no `unsafe`, no reassigned parameter, no
parameter of a writable type (an `mref`, a raw pointer, a slice, a
function pointer, a struct or vector by value) and no raw pointer read
from the vector. Otherwise an `@ensures` over it stays a runtime check.
A local vector's length and elements are not modelled.

## Spec examples: `@example`

*Since 1.5, #180.* A proof shows the body meets the contract, not that the contract says what you meant. `@example(f(args) == value)` states a concrete input/output pair, and fastC checks that the contract *entails* it: every implementation that meets the `@ensures` (given the `@requires`) must return `value` for `args`. Only the contract is read, never the body.

A weak clamp contract allows `return lo;`, and an example shows it:

<!-- doc-test: expect-error "underdetermined: the contract also allows" -->
```fastc
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@example(clamp(5, 0, 3) == 3)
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
    return clamp(1, 0, 3) - 1;
}
```

```text
Verification error: example not entailed by the contract of `clamp`:
@example(clamp(5, 0, 3) == 3): underdetermined: the contract also allows
result = 0, so an implementation returning that would verify
```

With an `@ensures` that pins the result down, both examples are entailed:

```fastc
@requires(lo <= hi)
@ensures((result >= lo) && (result <= hi))
@ensures((x < lo) || ((x > hi) || (result == x)))
@ensures((x >= lo) || (result == lo))
@ensures((x <= hi) || (result == hi))
@example(clamp(5, 0, 3) == 3)
@example(clamp(-1, 0, 3) == 0)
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
    return clamp(1, 0, 3) - 1;
}
```

Rules:

- The clause is `name(arg, ...) == value`, where `name` is the function's own name (or, on an implementation, the name of the spec it implements).
- The arguments and the value are literals or expressions over literals (`-1`, `(2 * 3)`, `true`, `cast(i64, 7)`), evaluated with fastC's rules at the parameter's (or the return) type.
- Parameters and the result must be integers or `bool`.

Each example gets one status:

| Status | Meaning | Fails the build |
|---|---|---|
| `entailed` | the contract pins the result down to the expected value | no |
| `underdetermined` | `@ensures` also allow another result, reported as `alternative` | yes |
| `contradicted` | `@ensures` rule the expected value out | yes |
| `violates_requires` | the arguments do not satisfy `@requires` | yes |
| `malformed` | not a checkable example; the `reason` says why | yes |
| `unknown` | Z3 is missing, a clause is outside what the verifier models, or the resource limit ran out | at V3, unless `allow_unknown` |

A file with an `@example` runs the SMT tier. `fastc prove` lists the results (JSON: an `examples` array, and `verdict.examples_blocking`) and exits 1 when one fails; `fastc review` shows each function's examples. Examples in spec files are covered in [Spec files](spec-files.md).

An underdetermined example means the contract is weaker than its owner thinks. The fix is a stronger `@ensures`, decided by whoever owns the contract; deleting or editing the example to make the build pass is weakening the specification.

For `@panics(never)`, which proves that a function cannot trap at all, see [Annotations](annotations.md). Since 1.6 V3 asks the same of a function's own code: every safety check and every call into the standard library must be proven ([`fastc prove`](../cli/prove.md#safety-checks)); `@panics(never)` adds its callees.

## Cross-links

- [Contracts cookbook](contracts-cookbook.md) gives recipes for common
  intents, with the verdict fastC reaches for each one and how it
  differs from 1.0.
- [Annotations](annotations.md) covers the full annotation set
  (`@purity`, `@mem`, `@panics`, `@complexity`) that `@requires`
  and `@ensures` are part of.
- [CLI: fastc compile](../cli/compile.md) documents the
  `--prove`, `--no-prove`, `--prove-rlimit`, `--prove-timeout-ms` and
  `--discharge-output` flags in context.
- [Certification reference](../reference/certification.md)
  explains how `discharge.json` plugs into DO-178C and IEC 62304
  evidence packs.
- [Power-of-10 reference](../reference/power-of-10.md) covers the
  related static-analysis rules that contracts complement.
