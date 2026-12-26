# Contracts

This document specifies fastC's contract system: `@requires` and `@ensures` annotations on function signatures that become compile-time obligations the compiler discharges or enforces at runtime. The signature is the operating manual; the compiler is the verifier.

!!! note "Status"
    This is the original design document. Contracts shipped in 1.0 and
    SMT discharge in 1.1; the language guide's
    [Contracts](../documentation/docs/language/contracts.md) page
    describes what is implemented. Some forms below (`result is some =>`,
    `.val`, `slice_from`, `.len` on a slice) are not implemented.

Contracts ship in two stages:

- **Stage 1.5 — Runtime tier.** `@requires` and `@ensures` parse, resolve, and lower to runtime checks that stay in every build, debug and release. No SMT. Ships the surface syntax and the diagnostic story.
- **Stage 2.1 — SMT discharge.** Three-tier pipeline adds Z3-backed proof for obligations the compiler can express in SMT-LIB. Runtime fallback remains for everything else. `--no-prove` flag lets the agent inner loop skip SMT.

The v1 → v2 path is non-breaking: every contract written against 1.5 will be proof-discharged automatically in 2.1 with no source change.

## Why runtime-first, SMT-later

We considered shipping three-tier discharge in stage 1.5 (the original plan from the strategy discussion). We rejected that for three reasons:

1. **SMT performance is the make-or-break factor.** Z3 timeouts and incompleteness messages must be readable by agents, and getting that UX right is a UX problem nobody has solved well at industrial scale. SPARK Ada is the closest existence proof, and SPARK had decades to tune it. We do not want to gamble the launch on a UX research problem.
2. **The surface syntax can ship without proofs.** A contract that lowers to `assert()` is already useful: it catches violations in tests and at runtime, it documents the API for agents, it gives `cert-report` something to count. The proof is a quality upgrade, not a load-bearing feature for the initial pitch.
3. **Stage 1.5 contracts make stage 2.1 cheap.** When SMT discharge lands in 2.1, every contract written against 1.5 source becomes proof-eligible automatically — the source does not change, only the build pipeline. We get to test the SMT pipeline against a real corpus of contracts written by humans and agents in the wild.

## Surface syntax

`@requires` and `@ensures` are part of the annotation set defined in [docs/annotations.md](annotations.md). They appear on function signatures. This design example uses forms the parser rejects (see the status note):

<!-- doc-test: expect-error "expected ')' to close '@ensures'" -->
```fastc
@requires(s.len > 0)
@requires(needle.len > 0)
@ensures(result is some => at(s, result.val) == at(needle, 0))
pub fn find_byte(s: slice(u8), needle: slice(u8)) -> opt(usize) {
    for (let i: usize = 0; i + needle.len <= s.len; i = i + 1) {
        if memcmp_slice(slice_from(s, i, needle.len), needle) == 0 {
            return some(i);
        }
    }
    return none(usize);
}
```

Three things to note in the example:

1. Multiple `@requires` are conjoined — all must hold on entry.
2. `result` is bound to the function's return value inside `@ensures`.
3. `at(s, i)` is the bounds-checked slice index — the same expression used in safe code. Contract predicates use the same expression sublanguage as runtime code, restricted to pure operations.

The example shows the intended surface. 1.x does not accept all of it: `=>` is not implemented yet, `result is some` is written `is_some(result)` (since 1.3), and there is no `slice_from` in the prelude. A slice's `.len` works since 1.4 ( see the next section).

## Predicate sublanguage

Contract predicates are a restricted, side-effect-free expression sublanguage. What fastC 1.x accepts:

- **Names:** the function's parameters, constants (and enum variants), and, in `@ensures` only, `result` (the return value). Any other name is an error.
- **Arithmetic:** `+`, `-`, `*`, `/`, `%` on integer and float types. Bounds and overflow follow the same rules as safe-mode runtime code.
- **Comparison:** `==`, `!=`, `<`, `<=`, `>`, `>=`.
- **Boolean:** `&&`, `||`, `!`, short-circuit semantics.
- **Field access:** `s.field` on a struct; through a `ref` or `mref`, `deref(p).field`.
- **Length:** `s.len` for a `slice(T)` (since 1.4, #155; also `p.len` through a `ref` / `mref` to a slice), and the `.len` field of a `Vec`: `deref(v).len > 0` for a `v: ref(Vec[T])`, `v.len > 0` for a `Vec` passed by value, and `s.data.len` for a `Str`. A slice's length is a read-only `usize`, in a contract or in code; the verifier models it, so `@requires(i < s.len)` is proven at call sites and proves `at(s, i)` in bounds. A `Vec`'s `.len` is not modelled (fields are not), so a clause over it stays a runtime check.
- **Slice index:** `at(s, i)` — the compiler emits a bounds-check obligation alongside the contract obligation.
- **Casts:** `cast(T, e)`.
- **Variant tests** (since 1.3): `is_some(o)`, `is_none(o)` on an `opt`, `is_ok(r)`, `is_err(r)` on a `res`, and `unwrap_or(x, d)`. The verifier models the variant, not the payload ([vir.md](vir.md#opt-and-res-137-since-13)).
- **Float tests** (since 1.6, RFC 0020): `is_nan(x)`, `is_finite(x)`, `signbit(x)` and `bit_cast(T, x)`. See *Contracts over floats* below.

Rejected in 1.x, each with a diagnostic that names the supported form:

- **Function calls**, including `len(s)` (write `s.len` for a slice, `deref(v).len` for a `Vec`), method calls, and calls to `@purity(pure)` functions. The check runs at runtime, so a call would execute there; and the discharger can't reason about it. Stage 2.1 may allow calls to `@pure` functions if the SMT integration can handle them cleanly.
- **`old(<expr>)`**, the pre-state value of an expression. Planned; not implemented in 1.x. State the postcondition in terms of the parameters and `result`.
- **`result` in `@requires`**: there is no return value on entry.

Not implemented yet (they fail to parse): implication `p => q` (write `!p || q`), the infix pattern checks `result is ok` / `o is some` (write `is_ok(result)` / `is_some(o)`), and quantifiers (`forall`, `exists`; stage 2.1 may add bounded forms such as `forall i in 0..s.len, P(i)`). Pointer arithmetic stays out: pointers are checked at the type level, not the contract level.

The sublanguage is small enough that the v1 lowering (to runtime checks) is mechanical, and small enough that the v2 SMT encoding is tractable.

## Stage 1.5 — Runtime tier

The v1 implementation lowers every contract obligation that wasn't proven to a runtime check:

```c
/* Generated C for `@requires(x > 0) @ensures(result >= x) fn f(x: i32) -> i32` */
int32_t f(int32_t x) {
    if (!(x > 0)) {
        fc_contract_fail("@requires(x > 0) in f");
    }
    /* ... body; each `return e;` becomes: */
    int32_t __ensures_result = e;
    if (!(__ensures_result >= x)) {
        fc_contract_fail("@ensures(result >= x) in f");
    }
    return __ensures_result;
}
```

`fc_contract_fail` is in the runtime header: it prints `fastc: contract violated: <clause> in <function>` to stderr and aborts. The check is the same in every build: `fastc build --release` only changes the C compiler's optimization flags, and no contract is turned into an optimizer assumption (there is no `__builtin_assume` lowering). The only obligations without a runtime check are those the discharger proved (tier 1 always; tier 2 with `--prove`).

### discharge.json as emitted (authoritative)

`fastc compile --discharge-output <path|->` writes the report below. The two "v1 form" and "v2 form" blocks further down are the original design sketch; they never matched the implementation and are kept only for history.

```json
{
  "proven": 0,
  "runtime": 2,
  "unknown": 0,
  "disproved": 1,
  "tiers": {"syntactic": 0, "interval": 0, "smt": 0},
  "obligations": [
    {"id": "PO-333f10f161", "function": "transfer", "clause": "requires", "index": 0,
     "status": "runtime", "goal": "balance >= 0", "reason": "..."},
    {"id": "PO-40be07478c", "function": "transfer", "clause": "ensures", "index": 0,
     "status": "disproved", "goal": "result >= 0", "reason": "...",
     "suggestion": {"requires": "amount <= balance"},
     "counterexample": {"amount": 1, "balance": 0, "result": -1}}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Stable identity: `PO-` plus 10 hex digits of sha256(function, clause kind, canonical clause text). Unchanged by edits elsewhere or by reordering clauses. |
| `clause` | `requires`, `ensures` or `call_site` (`function` is then `caller::callN->callee`); `assert`, `invariant_entry`, `invariant_preserved` (#23) or `refinement` (#22), owned by the function they are in. |
| `index` | Position in the function's clause list (secondary; prefer `id`). |
| `status` | `proven` (check removed at V2/V3), `runtime` (check kept), `unknown` (solver gave up; check kept) or `disproved`. |
| `level` | The owning function's effective [verification level](#verification-levels), `V0`..`V3`. |
| `runtime_check` | Whether the clause's check is in the emitted C (`true`/`false`). Absent for `call_site`, whose guard is the callee's `@requires` check. A `refinement` check is kept at every level below V2 (V0 included); an invariant's check goes only when both its `invariant_entry` and `invariant_preserved` are proven. |
| `tier` | For `proven`: `syntactic`, `interval` or `smt`. |
| `goal` | The clause as canonical fastC source. |
| `counterexample` | For `disproved`: concrete parameter values (and `result`) that satisfy the assumptions and violate the goal. |
| `proven_at_call_sites` | Since 1.3: on a `requires` entry whose check was removed because every call site in the program proves it and nothing else can enter the function (`runtime_check` is then `false`, `status` stays `runtime`). |
| `assumes` | Since 1.3: the callees' `@ensures` clauses the function's model assumes after calls, as `{"callee": "<fn>", "ensures": <index>, "holds_by": "proof" \| "runtime_check"}`. |
| `unencoded_assumptions` | Since 1.6 (#386): on an obligation that is not `proven`, the function's `@requires` clauses the verifier can't encode (for example one reading a field of a struct passed by value), so the query was checked without them: `[{"clause": "requires", "index": 0, "goal": "p.x > 0", "reason": "..."}]`. A goal Z3 finds a model for while such a clause is left out is `unknown`, never `disproved`, with a `reason` starting `not disproved:`: the model may be an input the precondition excludes, so there is no `counterexample` or `suggestion`. It still blocks V3, even with `allow_unknown` or `allow_runtime_checks`. To have the clause assumed, restate it over what the verifier models (integer and bool parameters, `.len`, fields behind a `ref`). |
| `suggestion` | For a disproved `@assert` or `refinement` whose condition reads only parameters: that condition as `{"requires": "<expr>"}`. For a disproved `@ensures` on a body VIR models (straight-line or branchy): `{"requires": "<expr>"}`, built from the weakest precondition (for each return path, "path condition implies the goal with `result` replaced by the returned expression", keeping only the paths the proof needs). Included only when Z3 confirms it makes the goal hold and it is satisfiable with the existing `@requires`. |

`"level"` and `"runtime_check"` appear on every `requires`/`ensures` entry (`runtime_check` is omitted for call sites); the example above omits them for brevity.

Since 1.3 the report also has `"safety_checks": {"removed": R, "kept": K}` after `tiers`, and a `"checks"` array after `obligations`: one entry per signed overflow (`"kind": "overflow"`), division-by-zero (`"div_by_zero"`), bounds (`"bounds"`) or, since 1.4, shift (`"shift"`) check the verifier tried to prove, with `id`, `function`, `status`, `tier`, `check_removed`, `level` and `goal` (the operation). Safety checks are only generated at V2 and V3 with static discharge on. They are not counted in `proven`/`runtime`, never fail a build, and are never `disproved`: a check that may fire just stays.

A `@requires` that is not universally true is reported as `runtime`, not `disproved`: preconditions constrain callers, so a "counterexample" to one is expected, not a bug. Call-site obligations are where a caller may violate a precondition, and they are reported as `disproved` with a model.

### Per-build discharge.json (v1 form)

Every build emits `discharge.json` recording the status of every contract obligation:

```json
{
  "version": "1.0",
  "summary": {
    "total_obligations": 412,
    "proven_syntactic": 0,
    "proven_smt": 0,
    "runtime_checked": 412,
    "deferred": 0
  },
  "obligations": [
    {
      "function": "find_byte",
      "kind": "requires",
      "predicate": "s.len > 0",
      "status": "runtime_checked",
      "location": "src/string.fc:14"
    },
    ...
  ]
}
```

In v1, `proven_syntactic` and `proven_smt` are always zero — every obligation is runtime-checked. The structure exists so that v2 only fills in the columns; no consumer of `discharge.json` (cert-report, MCP, agent tooling) has to change shape between v1 and v2.

### Diagnostics in v1

A contract violation at runtime traps with a structured message via `fc_trap`. The trap message includes the function name, the violated predicate as written in source, and the source location. `fastc fmt --debug-traps` (already shipped in 0.4) can pretty-print these.

A contract that fails to parse, or that references undefined names, is a compile-time error using the existing miette diagnostic surface — same quality as type errors.

## Stage 2.1 — SMT discharge

The v2 implementation adds a three-tier discharge pipeline. Every obligation runs through the tiers in order; the first tier that discharges it wins:

### Tier 1 — Syntactic discharge

Pattern-matching against the caller's known facts. Examples:

- The caller has `if x > 0 { f(x) }`, and `f` declares `@requires(x > 0)`. Syntactically discharged at the call site.
- The caller has `let s = vec_new(); s.push(1)`, and `push` declares `@requires(self.len < self.cap)`. The compiler tracks `len = 0, cap = 4` from `vec_new` and discharges.

Tier 1 is cheap: linear-time pattern matching on the AST. It discharges 50–70% of obligations in typical fastC code, based on prior-art numbers from SPARK Ada.

### Tier 2 — SMT discharge (Z3)

For obligations that survive tier 1, encode the predicate into SMT-LIB and submit to Z3 with a deterministic resource limit (`rlimit`, default 10,000,000 units per query) and a wall-clock safety net (default 60 s) that never decides a verdict (#141). The encoding goes through the verification IR ([vir.md](vir.md)): bit-precise integers with C's trap, wrap and undefined-behaviour rules, and weakest preconditions over bodies (loops by their invariants), so each `return` path of an `@ensures` and each call site is checked under the branch conditions that lead to it. Three outcomes:

- **Proven.** SMT returns unsat for the negation. Marked `proven_smt` in `discharge.json`.
- **Counter-example.** SMT returns sat for the negation, with a model. Compiler emits a structured diagnostic: "contract may be violated when `x = 0, y = -1`. Strengthen `@requires`?" with the counter-example as a fix-it hint.
- **Unknown.** Z3 spends its resource limit (the same on every run), or the wall-clock safety net fires on a busy machine (`"timed_out": true`, never cached). The obligation drops to tier 3.

### Proof caches

Discharge results are cached at two levels, both inside the project (the
directory that holds the file, for `fastc prove <file>`):

- **Per function**, in `.fastc/cache/queries/discharge/<key>.json`. A hit
  restores every obligation record of the function (ID, status, tier,
  counterexample, suggested `@requires`, level) without encoding anything
  or starting Z3.
- **Per SMT query**, in `.fastc/cache/discharge/<sha256>.json`, keyed by
  the solver (Z3's version and binary size) and the SMT-LIB text. This
  catches identical queries across functions.

The function key is a SHA-256 over:

- the compiler identity: the version, plus the size and mtime of the
  `fastc` executable, so a rebuilt compiler never trusts an older one's
  verdicts;
- the solver setup: whether the Z3 and syntactic tiers run, the resource limit,
  and the Z3 binary (the first line of `z3 --version` and its size, not its
  path, so the same Z3 found through `PATH` or `FASTC_Z3` shares entries,
  while another version, or no Z3 at all, never does);
- the function's effective verification level;
- the function's name and canonical source (the formatter's output, so
  spans, whitespace and comments don't matter), its `@requires` /
  `@ensures` and its `@verify`;
- the types the typechecker gave the function's expressions, in order
  (a struct field or const that changes type elsewhere changes them);
- the signature and contracts of every function whose name appears in
  the body.

So editing one function re-proves that function, plus its callers only if
the edit changed its signature or contracts. Moving code around keeps
every hit, and spans in the report always come from the current source.
A record that doesn't match the obligations the function produces now
counts as a miss. Deleting `.fastc/cache/` is always safe; the next run
re-proves everything.

The build caches (`fastc compile`'s per-file cache and `fastc build`'s
project cache, under the user cache directory) store the emitted C of a
compile that passed verification. Their keys include the same solver
identity, the verification level, `allow_unknown`, the resource limit and
which tiers ran, so C cached by a build without Z3 is never replayed by a
build with it (where an `@example` may now be refuted), nor the reverse
(where a `@panics(never)` may no longer be proven) (#226).

Anyone who can write to `.fastc/cache/` can make fastC drop runtime
checks, so treat it like the build output it is (see `THREAT_MODEL.md`).

### Tier 2a — Interval analysis

Before Z3 runs, an interval analysis over the verification IR tries each obligation ([vir.md](vir.md#interval-tier)). It needs no solver. Obligations it proves report `"tier": "interval"`, and the report's `"tiers"` object counts proofs by tier.

### Tier 3 — Runtime fallback

Anything that survives tiers 1 and 2 lowers to a runtime assert, exactly as in v1.

### Flags

- `--no-prove` — skip tier 2 entirely, run tier 1 + tier 3. Default in `fastc check` for fast inner-loop development. Agent workflows use this.
- `--prove-rlimit=<N>` — Z3's deterministic resource limit per query (default 10000000; `prove_rlimit` under `[verification]`). It decides every verdict. An obligation that is `unknown` at it is retried at 4x and 16x, up to `--prove-rlimit-max=<N>` (default 16 x the limit; `prove_rlimit_max`), and reports the `effort` it needed (since 1.6). `--prove-timeout-ms=<ms>` is the wall-clock safety net (default 60000; `prove_timeout_ms`); a query that hits it is `unknown` with `"timed_out": true`, never cached. `--prove-budget` is a deprecated alias of `--prove-timeout-ms` (#141).
- `--solver=<z3|cvc5|portfolio|cross-check>` — which SMT solver decides (#90, since 1.6; `solver` under `[verification]`, or `FASTC_SOLVER`). `cross-check` proves an obligation only when Z3 and cvc5 both answer `unsat`, and fails the build on a disagreement; `portfolio` asks cvc5 only when Z3 gives no verdict. See documentation/docs/cli/prove.md#solvers.
- `--prove-cache=<dir>` — override the cache directory.

CI runs full discharge (no `--no-prove`). Developer inner loops use `--no-prove`. SMT discharge runs as a separate CI job in parallel with tests.

### Per-build discharge.json (v2 form)

```json
{
  "version": "1.0",
  "summary": {
    "total_obligations": 412,
    "proven_syntactic": 287,
    "proven_smt": 89,
    "runtime_checked": 32,
    "deferred": 4
  },
  "obligations": [
    {
      "function": "find_byte",
      "kind": "requires",
      "predicate": "s.len > 0",
      "status": "proven_syntactic",
      "discharged_at": "src/string.fc:14",
      "location": "src/string.fc:14"
    },
    {
      "function": "binary_search",
      "kind": "ensures",
      "predicate": "result is some => at(s, result.val) == target",
      "status": "proven_smt",
      "z3_time_ms": 127,
      "location": "src/algorithms.fc:42"
    },
    {
      "function": "complex_pred",
      "kind": "requires",
      "predicate": "...",
      "status": "deferred",
      "reason": "z3_timeout",
      "location": "src/foo.fc:88"
    }
  ]
}
```

The `summary` is the headline number. A real fastC project at maturity should have >80% of obligations proven (tiers 1+2), with the rest either runtime-checked or deferred (with a documented reason).

## Verification levels

A verification level fixes how much of the contract surface must be proven. It is set per build (`[verification]` in `fastc.toml`, or `--level` on `fastc compile`, `fastc build` and `fastc prove`) and can be raised per function with `@verify(V3)`.

| Level | Runtime checks | Static discharge | Build fails when |
|---|---|---|---|
| `V0` | None emitted | Not used | Never (types and capabilities only) |
| `V1` | Every clause, proven or not | Runs and reports; never removes a check | Never |
| `V2` (default) | Kept unless proven | Syntactic tier, plus Z3 when it is installed | Never |
| `V3` | Kept unless proven | Syntactic tier and Z3 | Any `@ensures` or call-site obligation is not proven, and since 1.6 (RFC 0014) any safety check |

```toml
[verification]
default = "V2"        # fastc build
release = "V3"        # fastc build --release (V3 by default since 2.0; "V2" opts out)
allow_unknown = false # at V3, accept `unknown` (solver budget exhausted); the check stays in
allow_runtime_checks = false # at V3, accept unproven safety checks (the 1.5 rule; since 1.6)
```

Rules:

- **Levels only rise.** A function runs at the higher of the build's level and its own `@verify(..)`. `@verify(V1)` in a V3 build has no effect.
- **At V3, `@requires` is the interface, not a goal.** Its check stays at function entry unless the clause is universally true, or (since 1.3, at V2 too) every call in the program proves it and nothing else can enter the function. In-program callers prove it through call-site obligations, which V3 does require.
- **Proven safety checks go at V2 and V3** (since 1.3). A signed overflow, division-by-zero or bounds check the verifier proves can't fire is left out of the C. They are reported under `checks`; below V3 an unproven one stays in the C and fails nothing.
- **`unknown` fails V3** unless `allow_unknown = true`. The obligation then keeps its runtime check.
- **Safety checks fail V3 too** (since 1.6, [RFC 0014](rfcs/0014-v3-no-runtime-traps.md)): an unproven overflow, division, shift or bounds check, an unproven call into the standard library, and a V3 function whose C keeps a trap no obligation describes. `allow_runtime_checks = true` accepts them (the 1.5 rule) and lists them in the verdict.
- **Z3.** V3 needs Z3 for anything the syntactic tier cannot prove. Without it, the build fails with an "install z3" error, unless every V3 obligation is syntactically proven. At V2, a missing Z3 is a one-line warning.
- **V3 is opt-in for now.** Both `default` and `release` default to V2. Path-sensitive verification (#20) now models loop-free bodies, branchy ones included ([vir.md](vir.md)), so moving the `release` default to V3 is the next step. That is a separate change. An `@ensures` that relates variables a loop changes stays inconclusive, and fails V3, unless the loop has `@invariant` clauses (#23) that state the relation; bounds on loop counters are inferred by the interval tier (#94).
- **`--strict` is unrelated.** It turns Power-of-10 warnings into errors and does not change contract handling.

V0 is a real "unchecked" level, not an alias of V1. Contracts in fastC are pure assertions. At V0 and V1 bounds, overflow and null checks are all emitted, and nothing relies on a V0 function's contracts: a caller assumes a callee's `@ensures` only when the callee runs at V1 or above, and checks are removed only in V2 and V3 functions, on the strength of contracts that are checked or proven. So removing contract checks loses the contract guarantee and nothing else. What each level guarantees is in [THREAT_MODEL.md](../THREAT_MODEL.md#verification-levels), summarised with every other kind of proof in [What proofs guarantee](https://docs.fastc-lang.com/language/what-proofs-guarantee/).

## Contracts over floats

Since 1.6 ([RFC 0020](rfcs/0020-ieee-floats.md)) the verifier models floats bit-precisely, so float contracts are proven or disproved like integer ones, with IEEE 754 semantics (rounding to nearest, ties to even):

```fastc
// `-0.0 < 0.0` is false: test the sign bit to keep `-0.0` out.
@ensures(is_nan(result) || (result >= 0.0))
fn ratio(x: f64ieee, y: f64ieee) -> f64ieee {
    if (signbit(x) || signbit(y)) {
        return 0.0;
    }
    return x / y;
}

// `fabs`: proven, NaN included (`-x` flips the sign bit).
@ensures(!signbit(result))
fn magnitude(x: f64ieee) -> f64ieee {
    if (signbit(x)) {
        return -x;
    }
    return x;
}
```

Things that hold for integers and not for floats:

- **`x == x` is not a tautology.** It is false for a NaN. `@ensures(result == result)` is disproved with `x = NaN` (before 1.6 it was proven by its shape, and reported as `MC003`); write `@ensures(!is_nan(result))` when that is what you mean, which needs a reason in the body or a `@requires(!is_nan(x))`.
- **`x < 0.0` misses `-0.0`**, and `x != x` is how a NaN compares to itself. Use `signbit(x)` and `is_nan(x)`.
- **Rounding.** `0.1 + 0.2 == 0.3` is false (it is `0.30000000000000004`), and the verifier says so.
- **A NaN's sign and payload** after an operation depend on the machine; the verifier assumes any NaN, so a clause about the sign of a NaN result is disproved, and a counterexample may show a NaN sign your machine doesn't produce (`"x": "-NaN (bits 0xfff8000000000001)"`).
- **Literals.** A float literal is an `f64`; next to an `f64ieee` operand it takes that type, but next to an `f32` write `cast(f32, 0.1)` (the C would compare in `double`).

The safety checks of floats are obligations like the integer ones (`div_by_zero` for an `f32` / `f64` division, which traps on `0.0` and `-0.0`; `overflow` for a float converted to an integer, which traps unless the truncated value fits), proven and removed at V2 and V3, and required at V3: `@requires(y != 0.0)` proves a division, `@requires((x > -2147483649.0) && (x < 2147483648.0))` a `cast(i32, x)`. An `f32ieee` / `f64ieee` division has no check. Float arithmetic inside a quantifier is not modelled (the obligation says so).

## What contracts cover, what they do not

Contracts are about *what the caller must guarantee and what the function will then guarantee in return*. They do not cover:

- **What the function can do.** That is `@caps`. A function with `@requires(x > 0)` is still permitted to read the filesystem if it holds `cap.fs.read`.
- **How much memory the function allocates.** That is `@mem`. A contract on `result is ok` does not constrain allocation.
- **Termination.** A contract is checked at the start (`@requires`) or end (`@ensures`) of execution. A function that does not terminate never reaches `@ensures`. `@panics(never)` (proof-backed since 1.5) rules out traps, not non-termination; termination measures (`@decreases`) are future work.
- **Concurrency.** Contracts assume single-threaded execution within the function. A `thread-safe` module's contracts hold per call, not across concurrent calls; the module is responsible for serializing where contracts depend on shared state.

## Integration with the rest of fastC

- **`cert-report`** (already shipped, 0.5) consumes `discharge.json` and produces certification evidence. In v1 form, evidence is "this function has 4 contract obligations, all runtime-checked." In v2 form, evidence is "this function has 4 contract obligations, 3 proven by Z3 in <500ms, 1 runtime-checked." DO-178C / IEC 62304 auditors prefer the v2 form.
- **`fastc-mcp`** (stage 1.6) serves `discharge.json` as an MCP resource. An agent can query "what obligations did the build prove for `find_byte`?" and get a typed response.
- **`fastc explain`** (stage 1.6) includes contract status in its per-function output.
- **Spec files** (since 1.4, #24, #62): contracts can live in `specs/*.fcs` as `spec fn` declarations, apart from the code. A function with `@implements(module::name)` gets the spec's contracts as its own, any number of functions can implement one spec, and `specs.lock` records the approved version of each spec so a weakened spec fails the build until a person approves it. See [documentation/docs/language/spec-files.md](../documentation/docs/language/spec-files.md) and [RFC 0002](rfcs/0002-spec-files.md).
- **`fastc check --no-prove`** (stage 1.6) runs the type checker + capability checker + contract syntactic check, but skips SMT. The standard agent inner loop.

## Open questions

These are flagged for the 1.5 and 2.1 implementation:

- **Quantifiers in v1.** Currently disallowed. The minimum viable form is `forall i in 0..s.len, P(i)`. Decision: revisit after 1.5 ships and we see how often users want it. If it lands, syntax should not allow unbounded quantification.
- **Predicate functions.** A `@pure` function with a `bool` return type could be called inside a contract predicate. Decision: not in v1, evaluate for v2 once SMT integration is real (calls complicate SMT encoding significantly). *Since 1.6, RFC 0023:* a contract may call a named predicate (`pred name(args) = e;`) or a `@purity(pure)` function that returns a value, only reads its arguments and has no loop or recursion; the verifier inlines it.
- **`old()` semantics.** In v1, `old(e)` is captured at function entry. In v2 with SMT, `old(e)` becomes an explicit existential in the encoding. Verify the v1 → v2 path leaves user code unchanged.
- **Contract inheritance through trait methods.** When traits land (stage 1.0), should a `trait Foo { fn bar(...); }` impl carry the contract from the trait declaration? Decision: yes; trait declarations can include contracts, implementations must satisfy them. Implementation detail for the 1.0 → 1.5 integration pass.
- **Counter-example quality.** When Z3 returns a counter-example, the variable values may not map cleanly back to source-visible names. UX work needed in stage 2.1.
