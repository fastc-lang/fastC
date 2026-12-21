# RFC: Token-efficient bodies, explicit specs

- Author(s): Dipankar Sarkar
- Discussion: [#139](https://github.com/fastc-lang/fastC/pull/139)
- Status: accepted for trial. The "trial first" bundle (C1, C2, C3, C4, C5,
  C9) is implemented, additively, for 1.6 (unreleased); see
  [Implementation in 1.6](#implementation-in-16). Evaluation pending: a first
  run with one model at N = 10 per cell (see
  [Evaluation with Claude Code](#evaluation-with-claude-code-2026-12-21)) is
  below the sample size the measurement plan requires, and misses the
  pre-registered code-token criterion.

## Summary

Split fastC's syntax into two layers and treat them differently. The
**spec layer** (signatures, capability parameters, `@requires` / `@ensures`,
refinement types, `@verify`) stays explicit and stable: it is what people and
agents read to decide whether to trust code. The **body layer** is optimised
for tokens times correctness, because agents now write and read bodies far
more often than people do. This RFC lists eleven candidate shorthands for
bodies, measures their static token savings over the examples and the prelude,
and proposes a pre-registered model evaluation that decides which ones ship.
Nothing is adopted on taste. A shorthand ships in a 1.x minor only if it cuts
tokens by a set amount without a statistically significant drop in first-pass
compile or verify rates. Removing the old forms, if ever, waits for 2.0 and
ships with the V3-default change (#50), so users migrate once.

## Motivation

"Nobody is going to read the code anymore" is close to true for bodies, and
false for specifications:

- **Cost per verified function.** The goal in DIRECTION.md is correctness per
  dollar. In the first local verify-mode runs (benchmarks/cross-lang/first-compile)
  a verified function cost 25,000 to 39,000 tokens. Every turn re-sends and
  re-generates the body, so body tokens are paid on every repair iteration.
- **Context-window pressure.** An agent working on a project reads many more
  bodies than it writes. Each body token it does not need is room for a spec, a
  diagnostic or a counterexample.
- **Agents read code more than people do.** The people who still read fastC
  read signatures and contracts. `fastc explain`, `context` and `diff` already
  give them the spec layer without the bodies.

The body syntax of 1.5 was verbose on purpose, and some of that verbosity does
safety work. The rule that allows only one binary operator per level stops
precedence bugs. Explicit integer widths stop width bugs. But much of it does
not. Counting the comment-free corpus (the prelude and every example):

```text
// 1.1: 88 o200k tokens
fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = cast(i64, 0);
    let i: usize = cast(usize, 0);
    while (i < vec::len(v)) {
        total = (total + cast(i64, vec::get(v, i)));
        i = (i + cast(usize, 1));
    }
    return total;
}

// compact: 69 o200k tokens (-22%); desugar.py turns it back into exactly the 1.1 text
fn sum(v: ref(Vec[i32])) -> i64 {
    let total: i64 = 0;
    let i: usize = 0;
    while i < vec::len(v) {
        total += cast(i64, vec::get(v, i));
        i += 1;
    }
    return total;
}
```

The `cast(usize, 1)` adds nothing: a literal that fits has only one possible
meaning in that position. The `cast(i64, vec::get(v, i))` stays, because it
converts a value. That is a width decision and it should be visible.

There is a counterweight, and it is why this RFC is about measuring. Models are
trained on C-like text. A compact syntax that looks unfamiliar can cost more in
first-try failures and repair turns than it saves in tokens. fastC already has
evidence of how sensitive this is: its first-compile score went from 0/9 to
12/12 only by fixing the cheatsheet. The skill text, not the language, was the
bottleneck. One data point favours some of the candidates. In the first local
verify run, granite4:micro-h failed mostly by writing `let result = f(...)`
without a type, and kept writing it after the compiler error. Models already
write some of this shorthand, and today it is an error.

## Design

### Two layers

| Layer | What | Rule |
|---|---|---|
| Spec | `fn` signatures (names, parameter and return types), capability parameters, `@requires`, `@ensures`, refinement types, `@verify`, `@noalloc`, struct and enum declarations | Stays explicit. No candidate may make it less explicit. Changes need their own RFC. |
| Body | Statements and expressions inside function bodies | May gain shorthand, if the measurement plan below says it pays. |

Contract expressions are spec layer, even though they are expressions. A
model-written body is checked against a contract, and the "proved the wrong
thing" failure (a proof of a specification nobody meant) is only caught if
people can read the contract. Chained operators, inferred types and implicit
literal types stay out of `@requires` / `@ensures`. The harness enforces this:
no transform touches annotation arguments.

### Candidates

Token deltas come from the static study (see Evidence so far), measured with
`o200k_base` on the comment-free corpus (54,768 tokens, 76% of them in
function bodies). "Ex." is the saving on `examples/` without the prelude, which
is half the corpus and written in one uniform style. Every candidate is
additive: existing 1.x code keeps compiling with the same meaning. Making any
of them the *only* form would be a 2.0 change.
The code blocks in this RFC are plain text, not `fastc`: they show syntax
that 1.x does not parse, so the documentation test does not compile them.

#### C1: `let` type inference

```text
let total: i64 = cast(i64, 0);   // 1.1
let total = cast(i64, 0);        // C1
let n = vec::len(v);             // usize, from vec::len's signature
let k = 0;                       // i32: a bare literal defaults to i32
```

- **Semantics.** `let x = e;` gives `x` the type of `e`, inferred locally
  from `e` alone. Unlike Rust, there is no inference from later uses: `let k = 0;`
  is `i32` even if `k` is later compared with a `usize`, which is then a type
  error, as it is today (since 1.6 its hint says to write `let k: usize = 0;`).
  LSP hover shows the inferred type.
- **Tokens.** Full inference: 646 sites, 1,863 tokens, 3.4% of code (Ex. 3.9%).
  Only where the initializer itself shows the type (C1a: literal, cast, struct
  literal): 274 sites, 737 tokens, 1.3%.
- **Safety.** No new conversions. A wrong guess fails to type-check rather
  than converting silently. The loss is that a reader no longer sees the type at
  the binding, which matters less in bodies than in signatures.
- **Verification.** None. The checker and the prover see the same typed IR.
- **Compatibility.** Additive (1.x).

#### C2: contextual literal typing

```text
let t: i64 = cast(i64, 0);       // 1.1
let t: i64 = 0;                  // C2
i = (i + cast(usize, 1));        // 1.1
i = (i + 1);                     // C2: the other operand is usize
```

- **Semantics.** An integer or float literal takes the type its context
  requires: an annotated `let`, an assignment, a `return`, the other operand of
  a binary operator, a parameter of a non-generic function, an `at` index. With
  no context it is `i32` / `f64`, as today. A literal that does not fit the type
  (`let b: u8 = 300;`, `-1` as `usize`) is a compile error. Only literals are
  affected: `cast` is still required for every non-literal value. As
  implemented in 1.6, an integer literal takes integer types only and a float
  literal `f32` only (never an integer literal as a float), a parameter of
  a generic function types a literal once the other arguments fix it, and an
  `at` index is not a context (see [Implementation in 1.6](#implementation-in-16)).
- **1.1 already does this in places.** `const` initializers adapt literals, and
  the round-trip test shows `at(s, 0)` and `put_char(10)` are accepted with a
  bare literal today. C2 makes the rule uniform instead of a list of exceptions.
- **Tokens.** 764 sites, 3,103 tokens, 5.7% of code: the largest single
  candidate. On the examples alone it is 1.7%. The prelude writes
  `cast(i64, 0)` everywhere, and model code will probably look more like the
  examples.
- **Safety.** Widths stay explicit for values, so the width-bug protection
  stays. A literal that would wrap or truncate is rejected instead of being cast,
  which is stricter than writing `cast(u8, 300)` today.
- **Verification.** None. A literal has one value at one type either way.
- **Compatibility.** Additive (1.x).

#### C3: left-to-right chains of one associative operator

```text
return ((a + b) + c);            // 1.1
return a + b + c;                // C3
if (x > 0) && (y > 0) && ok {    // C3 with C5; mixed operators keep parens
```

- **Semantics.** A chain of one repeated operator from `+ * && || & | ^` needs
  no parentheses and groups left to right: `a + b + c` is `(a + b) + c`. Mixed
  operators still need parentheses (`a + b * c` stays an error), and so do
  `-`, `/`, `%`, shifts and comparisons, where a reader can disagree about the
  grouping. The C3b variant also allows mixing `+` and `-`.
- **Tokens.** 32 sites, 32 tokens, 0.1%. The corpus almost never chains one
  operator, because today it costs parentheses. Model code may chain more.
- **Safety.** The precedence protection is untouched. Only left grouping is
  implied, which is also the order evaluation and overflow checks follow.
  `a + (b + c)` keeps its parentheses because it can overflow where
  `(a + b) + c` does not.
- **Verification.** None. The same IR, so the same overflow obligations.
- **Compatibility.** Additive (1.x).

#### C4: optional `-> void`

```text
fn log_line(msg: raw(u8)) -> void { ... }   // 1.1
fn log_line(msg: raw(u8)) { ... }           // C4
```

- **Semantics.** A function or closure with no return type returns `void`.
  `fn main` must still say `-> i32` (1.6 makes a `void` main a type error; it
  never produced valid C).
- **Tokens.** 82 sites, 175 tokens, 0.3%.
- **Safety.** This edits a signature, so it is a spec-layer change in form. It
  loses no information: leaving out the return type can only mean "returns
  nothing". A function that forgets its return type and then returns a value
  fails to compile.
- **Verification.** None.
- **Compatibility.** Additive (1.x).

#### C5: parentheses-free conditions

```text
while (i < n) { ... }            // 1.1
while i < n { ... }              // C5
```

- **Semantics.** `if`, `while` and `switch` take a bare expression before the
  mandatory `{`. Struct literals are not allowed at the top level of a bare
  condition (Rust's rule), so `if x == P { ... }` is never ambiguous.
- **Tokens.** 587 sites, 898 tokens, 1.6%.
- **Safety.** Braces stay mandatory, so the dangling-`else` and `goto fail`
  class of bugs stays impossible. The condition is still a single-operator
  expression unless parenthesized.
- **Verification.** None.
- **Compatibility.** Additive (1.x). Both forms are accepted.

#### C6: compact `for` over ranges

```text
for (let i: i32 = 0; (i < n); i = (i + 1)) { ... }   // 1.1
for i in 0..n { ... }                                 // C6 (..= for inclusive)
```

- **Semantics.** `i` has the type of the bounds and cannot be assigned in the
  body. The end bound is evaluated once.
- **Tokens.** 1 site, 16 tokens. The corpus has 1 counted `for` loop and 114
  `while` loops, most of them counters that a range loop would replace. That
  rewrite is not mechanical, so the static study cannot count it. The real
  saving is larger than shown, and unknown.
- **Verification.** Positive. A loop variable that cannot be assigned and has
  known bounds gives the prover the loop's range for free, which matters when
  loop invariants arrive.
- **Compatibility.** Additive (1.x). Needs `..` / `..=` tokens.

#### C7: `ref` / `mref` ergonomics at call sites

Auto-deref for field access through a reference is handled by #131. This
candidate is the other direction: an implicit `addr` at call sites.

```text
print_vec(addr(v));              // 1.1
print_vec(v);                    // C7: parameter is ref(Vec[i32])
vec::push(addrm(v), 1);          // C7m would allow vec::push(v, 1)
```

- **Tokens.** `addr` only: 273 sites, 282 tokens, 0.5% (Ex. 0.9%). With
  `addrm` too: 554 sites, 844 tokens, 1.5% (Ex. 2.6%).
- **Safety.** An implicit `addrm` hides the fact that a call mutates its
  argument, which is the one thing a reader of a body most needs to see. The
  RFC proposes at most the `addr` form, and only for non-generic parameters,
  where the parameter type removes any doubt between `T` and `ref(T)`.
- **Verification.** None for `addr`. For `addrm`, the frame of a call (what it
  may modify) becomes less visible to people, not to the prover.
- **Compatibility.** Additive (1.x).

#### C8: shorter capability parameters

```text
fn stamp(clock: ref(CapTimeRead)) -> i64      // 1.1
fn stamp(clock: CapTimeRead) -> i64           // C8
stamp(addr(caps.time_read));                  // 1.1
stamp(caps.time_read);                        // C8
```

- **Tokens.** 33 sites, 54 tokens, 0.1%.
- **Safety.** This changes the spec layer. It still names the capability,
  but hides that capabilities are borrowed, never moved.
- **Recommendation.** Decline. The saving is negligible and it changes the
  trust surface.
- **Compatibility.** Additive (1.x), but it is a signature change.

#### C9: compound assignment (found by the hotspot scan)

```text
i = (i + 1);                     // 1.1
i += 1;                          // C9; also -= *= /= %= &= |= ^= <<= >>=
```

- **Tokens.** 287 sites, 902 tokens, 1.6%.
- **Safety.** None. `x op= y` is `x = (x op y)` with the same overflow check.
  It is a statement, not an expression, like assignment today.
- **Compatibility.** Additive (1.x).

#### C10: `a[i]` for `at(a, i)` (found by the hotspot scan)

- **Tokens.** 176 sites, 319 tokens, 0.6% (Ex. 0.1%).
- **Safety.** It reuses `[` `]`, which today mean generic arguments (`Vec[T]`).
  That would block explicit type arguments at call sites later. The cheatsheet
  lists `v[i]` as a common mistake, so models clearly want to write it.
- **Recommendation.** Defer to its own RFC: it is a grammar question first.

#### C11: implicit `deref` on reads (found by the hotspot scan)

- **Tokens.** 269 sites, 577 tokens, 1.1%, almost all in the prelude
  (Ex. 0.1%).
- **Safety.** `a == b` on two `ref(i32)` would compare values while looking
  like it compares references. That is the reference/value confusion the
  explicit `deref` exists to prevent.
- **Recommendation.** Decline.

### Recommendation

| Group | Candidates | Why |
|---|---|---|
| Trial first, as one bundle | C1, C2, C9, C5, C4, C3 | Most of the measured saving (C2 and C1), forms models already write (`let x = f()`, `x += 1`, `if x > 0`), purely local meaning, no effect on proofs. C3 and C4 save little but cost nothing and remove two listed "common mistakes". `desugar.py` handles the whole bundle, so it can be evaluated with today's compiler. |
| Separate RFC or later | C6 (with loop invariants), C10 (grammar of `[ ]`), C7 `addr` only | Each needs design work beyond sugar; C7's saving is small. |
| Decline | C7m (implicit `addrm`), C8 (capability sugar), C11 (implicit `deref`) | Each hides something a reader needs: mutation, the capability's borrow, or value vs reference. |

### Not candidates

The hotspot scan found that parentheses are 27.6% of all lexical tokens in
bodies (`(` and `)` are the two most frequent tokens). Most of them come from
the one-operator rule and from builtins written as calls (`cast`, `addr`, `at`,
`deref`). Dropping the precedence rule would be the largest saving available. It
is not a candidate, because that rule does the safety work described above.
C3 and C5 take the parentheses that do no work; the rest stay.

## Verification and soundness

Every candidate is resolved by the parser or type checker into the IR that 1.1
produces for the long form, before discharge sees it. The harness checks this
for the candidates it can desugar (C1 to C5 and C9). Every example that
compiles today, rewritten into the compact dialect and desugared back, emits
the same C, apart from how a literal's cast is spelled (`((size_t)0)` vs `0`),
for all 88 such files. No candidate changes what an obligation means, where
runtime checks go or what `fastc prove` reports. None of them applies inside a
contract. C6 can make loops easier to prove. Nothing becomes harder to prove,
and nothing unproven can lose its runtime check, because no candidate adds or
removes an operation.

## Fit with DIRECTION.md

- **Readable signatures over clever bodies** (principle 2) is the rule this
  RFC follows: the signature stays as it is and the body gets cheaper.
- **Not a large language.** Each shorthand grows the surface. The measurement
  plan makes "it must pay for itself in what an agent can generate correctly"
  a number, not an argument.
- **Honesty in claims** (principle 6). The static savings are an estimate on
  this corpus, and the pilot is labelled as a pilot.
- **No silent weakening of guarantees.** No candidate removes a check or a
  conversion that would otherwise be visible. C2 is stricter than writing
  `cast` by hand, and C7 is limited to `addr` so that mutation stays visible.

## Compatibility

All candidates are additive and can ship in a 1.x minor, per VERSIONING.md:
1.x source keeps compiling with the same meaning. Within 1.x, `fastc fmt`
keeps whichever form the author wrote and does not rewrite.

**The canonical form (decided for 1.x).** `fastc fmt` keeps whichever form
each line is written in, so formatting never churns a diff. `fastc fmt
--compact` (with `--check`, a CI gate) rewrites bodies into the compact form
wherever the program stays identical; projects and agents that want one form
opt in. Whether 2.0 makes the compact form the default of `fastc fmt`, and
whether any long form becomes an error, is left to the 2.0 stability RFC that
freezes the grammar. `fmt --compact` is the mechanical migration either way.

Removing a long form (for example, rejecting `cast(T, literal)` where a bare
literal works, or making `-> void` an error) is breaking and waits for 2.0. It
should happen only if having two forms measurably hurts, for instance if models
mix them and fail. It should ship with the V3-default change (#50), so there
is one migration. `fastc-migrate` (or `fastc fix --edition 2`) rewrites the old
forms mechanically. `compact.py` here is a prototype of that rewrite, and the
round-trip test shows it is mechanical on the corpus. A precondition: today
`fastc fmt` and `fastc fix` drop `@requires` / `@ensures` lines (see the skill),
so the migration tool must preserve contracts and be tested on them first.

| Candidate | 1.x (additive) | 2.0 (if the long form is removed) |
|---|---|---|
| C1 let inference | yes | not proposed: annotations stay legal |
| C2 literal typing | yes | possible: reject `cast(T, literal)` where a literal works |
| C3 chains | yes | not proposed |
| C4 `-> void` | yes | possible: `fastc fmt` drops it |
| C5 conditions | yes | possible: one canonical form |
| C6 `for .. in` | yes | not proposed |
| C7 implicit `addr` | yes (ref only) | not proposed |
| C9 compound assignment | yes | not proposed |

## Cost

- **Compiler.** C3, C4, C5, C6 and C9 are parser-only and small. C1 is local
  inference: the type of the initializer, already computed. C2 needs an
  expected type passed down into literal checking, which already exists for
  `const` and `at`. No global inference, so the compile-time budget
  (`compile-time-budget.toml`) should not move. `fastc bench` would confirm it.
- **Surface.** Six shorthands, each one line in the cheatsheet. The compact
  reference used by the eval is 2,387 o200k tokens against 2,009 for the
  current skill: +378 tokens, because it teaches the shorthand on top of the
  long forms. That cost is paid on every request, and the eval measures it.
- **Maintenance.** Two accepted forms for the same thing in 1.x. Docs and
  examples should pick one.

## Measurement plan

The decision rule is fixed before any model results are in.

**Metrics** per (task, arm, model), all recorded by
`benchmarks/token-efficiency/eval_compact.py`:

1. Tokens per verified function: provider-reported input plus output tokens
   for the whole trial, failed trials included, divided by trials that passed.
2. Code tokens: `o200k_base` tokens in the first answer's program (the static
   effect, measured on model output rather than our corpus).
3. First-pass compile rate: turn 0 compiles.
4. First-pass verify rate: turn 0 compiles, `fastc prove` reports nothing
   disproved, the required contracts are intact and the program prints the
   expected output. When V3 is available, "verified" means V3 (everything
   proven).
5. Repair iterations and wall-clock time to pass.

**Tokenizers.** Static estimates use tiktoken `o200k_base` and `cl100k_base`
(public stand-ins, not any one model's tokenizer). Without tiktoken the harness
falls back to characters and fastC lexical tokens, and labels them as proxies.
Model runs use the token counts the provider reports.

**Design.**

- Two arms that differ only in the reference text appended to the prompt:
  `current` (skills/fastc/SKILL.md) and `compact` (the same text with the
  syntax section rewritten). Compact-arm answers go through `desugar.py` and
  then the real `fastc compile` / `prove`. Current-arm answers are compiled as
  written, so shorthand there fails, as it does today.
- The same tasks in both arms: T1..T5 (first-compile) and V1..V3 (contracts),
  more as they are written.
- At least two models: a cheap local one (granite4:micro-h, qwen3.5 9.7B) and
  a frontier one (Claude Sonnet or GPT-class, run by a maintainer with an API
  budget).
- N >= 10 per (task, arm, model) cell. Up to 2 repair turns.
- Bundle first (C1, C2, C3, C4, C5, C9 together). If the bundle fails, ablate
  one candidate at a time to find which one costs correctness.

**Adoption criteria** (pre-registered; `TOKEN_DROP_MIN`, `ALPHA` and
`NI_MARGIN` in `eval_compact.py`). Adopt the bundle, or a candidate, only if,
pooled over tasks, for every model:

1. mean code tokens in first answers drop by at least **10%**; and
2. the first-pass compile rate and first-pass verify rate show **no
   statistically significant drop** (Fisher's exact test, two-sided, alpha 0.05);
   and
3. the lower bound of the 95% confidence interval (Newcombe) for the
   compact-minus-current first-pass verify rate is above **-10 percentage
   points**.

Criterion 3 exists because "no significant drop" is easy to meet with too few
trials. At a 90% base rate, showing non-inferiority at a 10-point margin with
80% power and a two-sided 95% interval needs about 140 trials per arm per
model, for example 8 tasks at N >= 18. Below that, the verdict is
"inconclusive", not "adopt".

## Evidence so far

### Static token study

Re-measured on 2026-12-21, after the implementation, on the current corpus:
the prelude plus 117 files under `examples/` (the corpus grew with 1.5),
comments removed, 827 function bodies. Baseline is 99,819 `o200k_base`
tokens (99,704 `cl100k_base`), of which 75,616 (76%) are in function bodies
and 55,493 (56%) are the prelude. Each candidate is applied alone to the
baseline by `benchmarks/token-efficiency/token_study.py` (`compact.py`, with
a type oracle). Full report: `benchmarks/token-efficiency/results/static-study.md`.
The draft's numbers (90 examples, 54,768 tokens) are in the git history of
this file; every row moved by less than a percentage point. `compact.py` now
follows the implementation in two places: it keeps `ghost let` types, and it
no longer drops a cast on an `at` index (see Implementation in 1.6), which
takes 0.4 points off C2.

| ID | Candidate | Sites | Saved (o200k) | % of code | % of bodies | % of code, examples only | Saved (cl100k) |
|---|---|---:|---:|---:|---:|---:|---:|
| C2 | contextual literal typing | 1,483 | 6,032 | 6.0% | 8.0% | 2.6% | 6,032 |
| C1 | `let` inference (full) | 1,051 | 3,053 | 3.1% | 4.0% | 3.7% | 3,043 |
| C7m | implicit `addr` and `addrm` | 1,037 | 1,647 | 1.6% | 2.2% | 2.8% | 1,645 |
| C5 | parentheses-free conditions | 1,016 | 1,506 | 1.5% | 2.0% | 1.3% | 1,509 |
| C9 | compound assignment | 433 | 1,506 | 1.5% | 2.0% | 1.3% | 1,505 |
| C11 | implicit `deref` on reads | 624 | 1,290 | 1.3% | 1.7% | 0.1% | 1,290 |
| C1a | `let` inference (initializer shows the type) | 477 | 1,240 | 1.2% | 1.6% | 1.3% | 1,241 |
| C10 | `a[i]` indexing | 431 | 701 | 0.7% | 0.9% | 0.2% | 735 |
| C7 | implicit `addr` (ref only) | 443 | 458 | 0.5% | 0.6% | 0.9% | 457 |
| C4 | optional `-> void` | 156 | 328 | 0.3% | 0.4% | 0.2% | 328 |
| C8 | capability parameter sugar | 82 | 139 | 0.1% | 0.2% | 0.1% | 139 |
| C3b | chains, `+`/`-` mixed | 64 | 45 | 0.0% | 0.1% | 0.1% | 45 |
| C3 | chains, one operator | 48 | 37 | 0.0% | 0.0% | 0.1% | 37 |
| C6 | `for i in a..b` | 2 | 35 | 0.0% | 0.0% | 0.1% | 35 |

| Bundle | Saved (o200k) | % of code | % of bodies | % of code, examples only | Tokens per function |
|---|---:|---:|---:|---:|---|
| eval: C1, C2, C3, C4, C5, C9 | 10,703 | 10.7% | 14.2% | 8.3% | 121 -> 108 |
| all: plus C3b, C6, C7m, C8, C10, C11 | 14,431 | 14.5% | 19.1% | 11.5% | 121 -> 103 |

**What 1.6 actually saves.** `compact.py` is an estimate. The implemented
compiler was measured with `benchmarks/token-efficiency/fmt_compact_study.py`:
every corpus file formatted with `fastc fmt` (the baseline) and with
`fastc fmt --compact`, comments removed. `fmt --compact` only makes rewrites
the compiler elaborates back into the same program, using what one file says
about types, so this is a lower bound; for the 116 examples that compile,
`tests/body_shorthand.rs` checks the compact file gives byte-identical C.

| Corpus | Files | `fastc fmt` (o200k) | `fastc fmt --compact` (o200k) | Saved (o200k) | Saved (cl100k) |
|---|---:|---:|---:|---:|---:|
| all | 118 | 100,279 | 89,821 | 10,458 (10.4%) | 10,459 (10.4%) |
| examples | 117 | 44,694 | 40,905 | 3,789 (8.5%) | 3,790 (8.5%) |
| prelude | 1 | 55,585 | 48,916 | 6,669 (12.0%) | 6,669 (12.0%) |

The implementation reaches 97% of the estimated bundle (10.4% of 10.7%), and
slightly more than it on the examples (8.5% against 8.3%: the oracle-free
rewrite and the estimate count a few sites differently). The prelude itself
is not rewritten in this change.

The two BPEs agree to within a few tokens on every row, so the result does not
depend on the tokenizer choice between these two.

What this says, with caveats:

- The ceiling is modest. Everything together, including the candidates this
  RFC recommends declining, saves 14.5% of code tokens. The eval bundle
  saves 11.3% on the full corpus and 9.0% on the examples alone. That is real
  money at scale but not a different language. Most of the remaining cost is
  names, types in signatures and the parentheses that do safety work.
- Two candidates carry the bundle: C2 (literal casts) and C1 (`let` types).
  C3 and C6 barely register in a corpus written under today's rules: people do
  not write the chains that cost parentheses, or `for` loops.
- The prelude is half the corpus and dominates C2 and C11. On the examples
  alone, C2 falls from 5.7% to 1.7%, and C1 becomes the largest candidate.
- Static counts measure our code, not model code. Models may use these forms
  more (they already try `let x = ...`) or less.
- On short tasks the prompt side wins. The compact reference is 378 tokens
  longer than the current one, and is sent with every request. (The skill
  that ships with 1.6 teaches the compact form and is 442 tokens longer
  than 1.5's: 7,884 against 7,442 `o200k_base` tokens.) A 100-token
  function saving 11% saves 11 output tokens, so for short tasks the bundle
  is net negative per request. It pays off when bodies dominate the context
  (agents reading and rewriting real files), when the reference is cached, or
  once the shorthand replaces the long forms in the reference instead of being
  taught alongside them. The eval's "tokens per verified function" metric
  includes this effect.

The harness also shows the eval bundle can be desugared mechanically: the
round-trip through `desugar.py` emits the same C for all 88 examples that
compile today (see Verification and soundness).

### Pilot model run

**This is a pilot and proves nothing about the shorthand.** It was run to check
the scaffold against a real model, with no paid API. Setup: granite4:micro-h
(3.2B, Q4_K_M) on a local Ollama on a CPU, tasks T1, V1 and V2, N = 3 per cell,
up to 2 repair turns, 18 trials, on 2026-12-20. Records and raw answers are in
`benchmarks/token-efficiency/results/pilot-granite4-micro-h/`.

| Arm | First-try compile | First-try pass | Pass within 2 repairs | Code tokens, first answer (o200k, mean) |
|---|---|---|---|---:|
| current | 4/9 [19-73%] | 1/9 [2-44%] | 1/9 [2-44%] | 108 |
| compact | 0/9 [0-30%] | 0/9 [0-30%] | 0/9 [0-30%] | 121 |

Brackets are Wilson 95% intervals. Compact minus current, first-try pass rate:
-11 pp [-44, +20], Fisher p = 1.00, verdict "insufficient N".

What happened:

- The model is below the capability floor for these tasks in either syntax
  (1 pass in 18 trials). Most failures in both arms had nothing to do with the
  shorthand: printing a newline (`println("")`, `print_char('\n')`,
  `print_string`), a reserved word as a name (`let res = ...`), and Rust forms
  (`let mut`, `0i64`, `for (let n in v)`).
- The model did use the shorthand in the compact arm: 7 inferred `let`s, 5
  compound assignments and 2 bare conditions over 9 first answers, all
  desugared correctly. No compact failure came from the desugaring shim. In two
  T1 answers the shim could not type `let total = 0i64;` (invalid either way)
  and reported that instead of the compiler's own error. That is a
  feedback-quality confound to fix before a real run.
- In the **current** arm, 3 of 9 first answers failed with "expected ':' after
  variable name": the model wrote `let x = ...` although the skill text says
  every `let` needs a type. It is the same signal as the earlier granite run,
  and the strongest argument for C1.
- Code was not shorter in the compact arm: V1 and V2 are one-line functions,
  so answer length depends mostly on what the model put in `main`. The tasks
  need bodies with loops and locals (T1-like) for the token effect to show.
- Input tokens were 95.5% of everything spent (141,997 in, 6,640 out): the
  reference text and repair context, re-sent every turn. In this setting,
  body shorthand can move the cost per verified function by a few percent at
  most, unless the reference text shrinks too.

Next steps before the real run: fix the shim's feedback, add body-heavy tasks,
then run qwen3.5 9.7B and a frontier model at N >= 10 per cell.

### Evaluation with Claude Code (2026-12-21)

**A first run, at modest scale. It does not decide adoption.** Setup:
Claude Code 2.1.292 headless (`claude -p`), default model (it reported
`claude-opus-5-5`), with no tools, no CLAUDE.md, skills, plugins or MCP
servers (`--safe-mode`), and a one-line system prompt; repair turns resume
the session. Tasks T1 (sum an array), T5 (sum 1..100000) and V1 (withdraw,
with contracts to prove), N = 10 per cell, up to 2 repair turns, 60 trials.
The arms follow the pre-registration, updated for an implemented feature:

- `current`: the 1.5 compiler (`origin/main` at eb6dadb) and the 1.5 skill;
  shorthand fails, as it does in 1.5.
- `compact`: the 1.6 compiler of this change and the 1.6 skill, which teaches
  the compact form. Answers are compiled as written (`eval_compact.py
  --native`), not desugared.

Records and raw answers: `benchmarks/token-efficiency/results/eval-claude-code/`.

| Arm | First-try compile | First-try pass | Pass within 2 repairs | Code tokens, first answer (o200k, mean) | Tokens per verified function |
|---|---|---|---|---:|---:|
| current | 23/30 [59-88%] | 23/30 [59-88%] | 30/30 [89-100%] | 226 | 15,123 |
| compact | 29/30 [83-99%] | 29/30 [83-99%] | 30/30 [89-100%] | 219 | 13,200 |

Brackets are Wilson 95% intervals. Compact minus current, first-try pass rate:
+20 pp [+2, +38] (Newcombe), Fisher p = 0.05. Per task (current / compact
first-try pass): T1 9/10 and 10/10, T5 9/10 and 10/10, V1 5/10 and 9/10.

Against the pre-registered criteria:

1. Code tokens in first answers fell 3% (226 to 219), short of the 10%
   threshold, so the harness's verdict is "reject: token drop below
   threshold". Most of the gap is between-arm variance, not the syntax:
   answers differ in algorithm (T5 has loops and closed forms), helper
   functions and comments. Two post-hoc measures (`paired_sizes.py`,
   `paired-sizes.md`): without comments the drop is 6% (194 to 182); and
   the same programs, the 30 current-arm first answers formatted with
   `fastc fmt` and with `fastc fmt --compact`, shrink by 12.7% (194 to 169).
   The compact-arm answers were already compact (`--compact` saves 0.7% more
   on them): the model wrote 48 inferred `let`s, 55 compound assignments, 68
   bare conditions and no `cast(T, literal)`, against 100 `cast(T, literal)`
   and no shorthand in the current arm.
2. No drop in first-try compile or pass rate: both rose.
3. The lower bound of the 95% interval is +2 pp, above the -10 pp margin.

Not enough to decide: 30 trials per arm against the ~140 the plan calls for,
one model instead of at least two, and three short tasks. Tokens per
verified function, which includes the prompt and repairs, fell 12.7% (13,200
against 15,123), mostly because the compact arm needed fewer repair turns.
That effect has one cause: every current-arm first-try failure (7 of 7) was
the same type error, `put_char(cast(u8, 10))` for a parameter of type `i32`,
a habit of writing `cast` around every literal that the 1.5 skill teaches.
With C2 the model writes `put_char(10)`. A better 1.5 cheatsheet could
remove that error too, so the pass-rate gain is evidence for C2's
ergonomics, not for the syntax in general.

The status stays "accepted for trial, evaluation pending" until a run at
the planned size, with a second model and body-heavy tasks, decides the
criteria.

## Alternatives

- **Do nothing.** Keep paying about 11% more tokens per body, and keep
  rejecting `let x = f();`, which models already write. Defensible if the eval
  shows the shorthand hurts correctness. That is why the decision waits for it.
- **Teach the long forms better instead.** The 0/9 to 12/12 cheatsheet story
  says this works for correctness, and it is cheaper than language changes. It
  does nothing for tokens. Both can be done: the eval compares against the best
  current skill text.
- **A separate terse surface syntax** (a different grammar that compiles to the
  same AST). Larger savings are possible, but it is far from C-like training
  data, makes diffs harder to review and is a second language to document.
  Rejected under the non-goals.
- **Rely on prompt caching and smaller models.** Caching reduces the cost of
  the reference text, not of bodies the agent writes and reads back. It
  complements this RFC.

### Non-goals

- Nothing in the spec layer becomes less explicit: no inferred parameter or
  return types, no implicit capabilities, no shorthand inside contracts.
- No significant whitespace or layout rules that make diffs harder to review.
- No symbol soup: no new sigils or operator glyphs where a C-like keyword or
  form exists (`+=` is C; `..` is Rust, Swift and Kotlin).
- No implicit conversions between values of different types, and no
  precedence-based parsing of mixed operators.

## Implementation in 1.6

The bundle C1, C2, C3, C4, C5 and C9 is implemented in 1.6 (unreleased).
Everything is additive: a 1.5 program parses to the same tree, type-checks
the same way and compiles to the same C.

**How it works.** The purely syntactic forms are parsed into the long form's
tree: `x op= e` into `x = (x op e)`, `a + b + c` into `(a + b) + c`, a bare
condition into the same node as a parenthesised one, a missing return type
into `void`. Two parentheses the parser makes up (the grouping of a chain,
the right side of `x += e`) are `Expr::Paren` nodes whose span equals their
contents', which is how `fastc fmt` knows to print them as written. C1 and C2
need types: the type checker records what each `let x = e;` and each
context-typed literal means, the driver rewrites the program into the long
form (`let x: T = e;`, `cast(T, 3)`, `crate::elaborate`) and checks it again,
and every later pass (monomorphization, verification, lowering) sees only
that tree. A program without such shorthand is checked once, as before.

**Evidence that the proofs are the same.** `tests/body_shorthand.rs`
compiles pairs of programs written in both forms, line for line, and
requires byte-identical C and an identical `fastc prove` report (obligation
IDs, goals, tiers, statuses). Every example that compiles today compiles to
the same C after `fastc fmt --compact`, and so does every program of the
soundness generator (`tests/soundness_differential.rs`), with identical
verdicts when Z3 is on PATH (80 generated programs checked locally).

**Decisions made while implementing it:**

- *Contracts take none of it.* `@requires`, `@ensures`, `@assert`,
  `@invariant`, `@example`, `@panics(on = ...)` and `where` reject chains,
  and their literals keep the clause rule of 1.0. `ghost let` keeps its type.
  Spec files (`.fcs`) keep `-> void`.
- *Generic calls* (the open question below): a literal argument waits for the
  others. If they fix its parameter's type, the literal takes it
  (`vec::push(addrm(v), 1)` for a `Vec[u8]`); if only the literal decides,
  it keeps its own type (`vec::new(0)` is a `Vec[i32]`). This is the binary
  operator rule applied to arguments, and it is what models write.
- *Compound assignment's target* is evaluated twice in the long form, so a
  target containing a call is an error with a hint.
- *Bare conditions* follow Rust: no struct literal at the top level; `for`
  keeps its parentheses.
- *An `at` index is not a context.* `at(a, i)` accepts an index of any
  integer type, and `at(a, 0)` already compiled in 1.5 with an `i32` index;
  typing that literal as `usize` would change the C and the obligations of
  existing programs. So `at(a, 0)` keeps its 1.5 meaning.
- *`fn main() { }`* is a type error ("`fn main` must return `i32`"): with
  `-> void` optional it became easy to write, and a `void` main never
  produced valid C.
- *Closure captures.* Desugar inlines a `let` bound to a literal into a
  closure body. It now does so only when the binding has the literal's own
  type (or none): `let k: u64 = 5;` is `cast(u64, 5)`, which was never
  inlined, and an inlined `i32` constant does not take a `u8` type from the
  closure's arithmetic.
- *Messages.* "expected ':' after variable name" is gone; the numeric
  mismatch hint mentions that a literal takes its type from the context; a
  mismatch on `let k = 0;` says to write `let k: usize = 0;`; a chain error
  says which operators chain.
- *Tooling.* `fastc fmt` keeps the written form; `fastc fmt --compact`
  rewrites (see Compatibility); LSP hover shows an inferred `let` type;
  `fastc doc` is unchanged (it shows prelude signatures, which keep
  `-> void`). The tree-sitter grammar (fastc-lang/tree-sitter-fastc) needs
  the same changes to highlight the new forms.

## Unresolved questions

- Is 10% the right token threshold, and should it be measured on code tokens
  or on tokens per verified function (which includes prompt and repair costs)?
- Should both forms stay legal forever, or should 2.0 make the shorthand
  canonical where the eval shows mixing hurts? Two forms raise variance for
  models and reviewers.
- ~~C2's rule for generic calls~~: answered in 1.6, a literal adapts when the
  other arguments fix its parameter's type (see Implementation in 1.6).
- Should the 2.0 stability RFC make the compact form the default of
  `fastc fmt` (and `--check`), or keep both forms canonical? The evidence to
  weigh: whether models mix forms and fail, and diff churn on existing code.
- Should `fastc context` and `fastc explain` render bodies in the compact form
  for agents, independently of what the source uses?
- Claude's tokenizer is not public. Is provider-reported usage from the eval
  enough, or should the static study add a third tokenizer?
- C6 and loop invariants: should range `for` wait for the invariant RFC, so the
  two are designed together?
