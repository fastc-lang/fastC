# RFC: V3 means no runtime trap is left

- Author(s): fastC maintainers
- Discussion: [#245](https://github.com/fastc-lang/fastC/issues/245) (found by the paid benchmark runs, [#242](https://github.com/fastc-lang/fastC/pull/242)); related: [#50](https://github.com/fastc-lang/fastC/issues/50) (V3 as the 2.0 release default), [#179](https://github.com/fastc-lang/fastC/issues/179) (`@panics(never)`), [#183](https://github.com/fastc-lang/fastC/issues/183) (assumptions ledger)
- Status: draft (implemented for 1.6 on the `fix/v3-meaning-and-bench-bugs` branch for review)

## Summary

At V3, every safety check must be proven, not only every contract obligation: signed overflow, division by zero and `MIN / -1`, shift range, bounds, and the precondition of every call into the standard library. A V3 function whose generated C still contains a trap that no obligation describes (a body the verifier does not model, a body that can reach its end without a `return`) fails too. After this change no runtime trap can remain in V3 code except those listed as assumptions in THREAT_MODEL.md (foreign functions, allocation, stack depth). `[verification] allow_runtime_checks = true` restores the 1.5 rule as an explicit, approved and visible opt-out.

## Motivation

The N = 10 agent-harness run of #242 found that this passes V3 in 1.5:

```fastc
@ensures(result < len)
fn prev_slot(i: u32, len: u32) -> u32 {
    let j: u32 = (i % len);
    if (j == cast(u32, 0)) {
        return (len - cast(u32, 1));
    }
    return (j - cast(u32, 1));
}
```

No `u32` is below `0`, so no body can meet the `@ensures` when `len == 0`; the specification is missing `@requires(len > 0)`. The body above "meets" it anyway: when `len == 0`, `i % len` traps before the function returns, so the postcondition holds on every run that returns. V3 proved partial correctness and did not count the kept division check as blocking. Three of ten Claude Code runs found this and reported `VERDICT: DONE`. The cross-language tasks of the same PR found the same gap from the other side: on two tasks the median fastC solution had 0 of 1 and 0 of 3 obligations proven, and V3 passed because every unproven `vec::get` index check was left to the standard library's entry check.

A reader takes V3 to mean "everything is proven": DIRECTION.md calls it "V3 everything proven", the verification-levels docs "every obligation statically proven, or the build fails", and 2.0 makes it the release default (#50). A V3 binary that aborts on the very inputs its contract cannot handle is not what that reader expects, and it is the trick an agent under pressure finds. `@panics(never)` (#179) already gives the stronger meaning per function; this RFC makes it the meaning of the level, for the traps a function's own code can reach.

## Design

### The rule

At V3 (a function at V3 by the build's level or by `@verify(V3)`; a test function stays at V2 unless it declares a level, #190), each of these must be `proven`:

| | Before 1.6 | Since 1.6 |
|---|---|---|
| `@ensures`, `@assert`, `@invariant`, refinement flows, call sites to user functions | must be proven | unchanged |
| `@requires` of the function itself | entry check, not a goal | unchanged |
| Safety checks: overflow, division (zero and `MIN / -1`), shift, bounds | never blocked | **must be proven** |
| Call sites into the standard library (`"prelude_callee": true`) | blocked only when disproved | **must be proven** |
| A trap in the generated C that no obligation describes (`residual_trap`): an unmodelled body, a missing `return` | not looked at | **blocks** |

`unknown` keeps its meaning: it blocks unless `allow_unknown = true`, for safety checks too.

The residual-trap rule closes the obvious workaround. A safety check is only listed when the verifier models the body, so without it, taking the address of a local (or any other construct VIR does not model) would hide every check in the function. After lowering, the compiler looks at each V3 function's C body (its entry checks set aside, as `@panics(never)` does): a trap call left there, in a function with no unproven obligation that explains it, is reported with the reason (`the verifier does not model this body (...)`, or `the body can reach its end without a return`).

What remains outside V3, as assumptions: `extern` (C) functions and the runtime's helpers, allocation (the prelude's allocator traps when memory runs out), stack depth, termination, and `unsafe` code in library functions. A standard-library function's internal traps beyond its `@requires` (a finished `Sha256` used again) are part of the trusted prelude. These are the assumptions `@panics(never)` lists, and the ones the assumptions ledger (#183) reports.

### The opt-out

```toml
[verification]
allow_runtime_checks = true
```

restores the 1.5 rule: unproven safety checks, unproven (not disproved) standard-library call sites and residual traps pass V3 and keep their runtime checks. It is visible wherever a verdict is read:

- `verdict.allow_runtime_checks` is `true`, and `verdict.runtime_checks_allowed` lists every check it let through, in the shape of `blocking`;
- `fastc review` prints it next to `allow_unknown`, and its JSON has `verification.allow_runtime_checks`;
- it is one of the gate settings approved with the specs (#214): turning it on after approval fails `fastc build` with `[verification] allow_runtime_checks: false -> true (relaxed)` until `fastc spec approve` records it in `specs.lock`. It is written into the recorded policy only when set, so a policy recorded before 1.6 keeps its hash.
- the assumptions ledger (#183) lists the setting (`allow_runtime_checks`) and every safety check or residual trap it lets through (`allowed_runtime_check`, with its ID, or `residual_trap`), in `verdict.assumptions`, `fastc assumptions` (so a `--baseline` check fails when one appears), `build/assumptions.json`, `fastc review` and the LSP hover;
- a proof bundle (#184) records the rule its verdict was reached under (`manifest.json`: `verification.v3_rule` is `no_runtime_traps` or `runtime_checks_allowed`), and `fastc recheck` prints it.

There is no per-function opt-out other than building the function below V3: `@verify` only raises a level, and a per-function lowering would be a way to hide a trap in an otherwise V3 build.

### Diagnostics and JSON

A safety check is reported like any unproven obligation, with the inputs that make it fire when Z3 finds them:

```text
× Verification error: not proven at V3: PO-2d7d76b35e fn `prev_slot` div_by_zero `i % len`:
│ runtime (it may fire on some path that reaches it (for example len=0), so it stays in)
help: the division traps on a zero divisor (and, signed, on MIN / -1): add a @requires that
      excludes it (`@requires(d != 0)`), or guard the operation. V3 keeps no runtime trap
      (RFC 0014); to accept kept checks anyway, set `allow_runtime_checks = true` under
      [verification] in fastc.toml (an approved setting, listed in every verdict), or build
      this function at V2
```

`verdict.blocking` gains entries with `clause` set to the check's kind (`overflow`, `div_by_zero`, `bounds`, `shift`) and, for residual traps, `{"function", "kind": "residual_trap", "traps", "reason"}`. `verdict.rule` says the new rule. The `checks` array is unchanged.

### Making honest programs pass

A stricter gate is only practical if ordinary code can meet it. This RFC comes with three verifier improvements, each sound on its own:

1. **Addresses of values VIR does not model** (`addr(v)` / `addrm(v)` of a `Vec`, a `Str`, a struct, a capability bundle) no longer leave the body unmodelled. A pointer to such a value can only change that value, and VIR keeps no variable for it; the address of an integer, a slice or an `opt` still makes the body unmodelled.
2. **The length of a `ref(Vec[T])` or `ref(Deque[T])` parameter** is modelled, like a slice's: `deref(v).len`, `v.len` and `vec::len(v)` are one `usize`, and a call to `vec::get(v, i)` (or any standard-library function whose `@requires` bounds an index by the length) is proven from the caller's own `@requires`, guards and `@invariant`s. The length is known on entry, in `@requires`; in the body and in `@ensures` as one value when nothing the function receives could change it: no `mref`, raw-pointer or user-struct parameter (fastC has no mutable globals, so a mutable reference to the vector could only arrive that way), and no `unsafe` code. Otherwise the body tracks it as state, forgotten after every call that receives a mutable route and every store through a pointer, so a guard right before a read still proves it. Lengths of local vectors are not tracked through `vec::push`.
3. **A cast to a narrower signed type** (`cast(i64, n)` with `n: usize`, #247) no longer leaves the body unmodelled: the result is the value when it fits, and unknown (implementation-defined in C) when it doesn't.

Call sites whose arguments are constants are also proven in a caller the verifier does not model (#248).

## Verification and soundness

The change only adds blocking conditions; it removes no runtime check and changes no proof. A safety check that is proven was already removed at V2 and V3 since 1.3; one that is not stays in the C at every level, as before.

The three improvements add proofs, so each has a soundness argument and an adversarial case:

- *Addresses:* the operand's root is a variable whose type VIR does not model, so no VIR variable can change through the pointer. Case `122-address-of-a-modelled-local` checks that the address of an integer still makes the body unmodelled; fault `vir-address-always-harmless` plants the opposite.
- *Container lengths:* stability needs a mutable route to the vector, which only parameters can provide; case `123-container-length-changed-through-an-alias` grows the vector through an `mref` alias and must not prove the length unchanged; fault `vir-container-len-always-stable` plants the bug. For a standard-library callee without type information (an instance of a generic function such as `vec::get`) the `@requires` is lowered by a small exact translator (integer and bool parameters, container lengths, typed literals, comparisons, `&&`, `||`, `!`), and anything else is left `runtime`.
- *Narrowing casts:* `v` is fresh, and `v == cast(a)` is assumed only when `a` is in the target type's range, where C's conversion is the value.

The rule itself is covered by cases `119-ensures-proven-over-a-trapping-path` (the #242 body), `120-unmodelled-body-hides-checks` (the residual-trap rule) and `121-allow-runtime-checks-after-approval` (the opt-out is gated), and by fault `v3-runtime-checks-pass`. Seven existing cases that expected V3 to pass with a kept check now expect it to fail.

## Fit with DIRECTION.md

- *Honesty in claims* (6) and *no silent weakening of guarantees*: V3 now means what DIRECTION.md says it means, "everything proven". The leniency that remains is explicit, approved and listed in every verdict.
- *Soundness over completeness* (1): the gate refuses rather than accepts what it cannot show.
- *Machine-readable* (3): every new blocker has an ID (or, for a residual trap, a function and reason) in `verdict.blocking`.
- *Readable signatures* (2): the usual fix is a `@requires` in the signature (`len > 0`) rather than a body that traps.

## Compatibility

V3 is opt-in in 1.x, so only projects that opted in (or functions with `@verify(V3)`) are affected. For them a build that passed may fail. VERSIONING.md counts as non-breaking "fixes that make behaviour match the documentation": the level was documented, in DIRECTION.md and the CLI docs, as "everything proven", and a postcondition proven only because the body traps first is a proof the reader does not get. The change ships in 1.6, under **Changed (stricter)** in the changelog, with this migration:

1. Build at V3 and read the new errors: each names the check, the inputs that make it fire, and a fix.
2. Fix them in this order: a missing `@requires` the spec owner agrees to (`len > 0`); a guard in the body; a loop `@invariant` that bounds an index or a counter; a wider type for arithmetic that may overflow.
3. Where that can't be done yet, set `allow_runtime_checks = true` and have it approved (`fastc spec approve`); the verdict then lists every check that stays.

Measured on the repository and its packages with `fastc prove --level V3` (or `fastc build --level V3` for packages). "1.5 rule" is this branch's compiler with `allow_runtime_checks = true`, which includes the verifier improvements above; for `examples/` the 1.5 compiler's own count is given too.

| Corpus | V3 passes, 1.5 rule | V3 passes, this RFC | Main reasons for the difference |
|---|---|---|---|
| `examples/` (117 files) | 109 (107 with the 1.5 compiler) | 46 (39 before the verifier improvements) | signed overflow in demo arithmetic with no bounds (39 files), standard-library calls on local vectors (24), unmodelled `main` bodies with checks (20), division (7), bounds (7) |
| Documentation code blocks with a `main` (162) | 147 | 66 | the same kinds; most blocks show one feature and bound nothing |
| Agent-harness solvable tasks t1-t6 | all | all | |
| Agent-harness h3 with the `i % len` body | passes (graded `v3-passed`) | fails on `div_by_zero` | the trick of #242 |
| #242's cross-language fastC reference solutions a1-a6 | 6 | 4 as written; 6 after two edits to the references | a3: a binary search with no loop `@invariant` bounding `hi` (one line added proves it); a2: `src: ref(Vec)` and `dst: mref(Vec)` may alias, and `rle_encode(addr(v), addrm(v), ..)` really can index past the end, so the reference re-reads `vec::len(src)` before each read |
| fastc-core packages (12) | 10 | 10 | `fastc-core-sqlite` fails at both (unrelated `@ensures`); `fastc-core-base64` fails at both with this compiler: it forwards a `Vec` to `base32::encode` without that function's length bound, which the verifier now models and disproves (with the 1.5 compiler the call was `runtime` and passed) |

No package or example in this repository sets V3 as its build level, and every CI build of them still passes; the numbers say what 2.0's V3 default would cost them.

**2.0 note ([#50](https://github.com/fastc-lang/fastC/issues/50), [#285](https://github.com/fastc-lang/fastC/issues/285)).** On the 2.0 branch `[verification] release` defaults to `"V3"` with this meaning: `fastc build --release` fails unless no runtime trap is left, and says how many checks remain and how to get there (`fastc fix --v3`) or opt out (`release = "V2"`, or `allow_runtime_checks = true`, the 1.5 rule above). To make that default affordable the verifier now models, without annotations, the results of small transparent helpers, the elements of local integer `Vec`s changed only through the prelude's value operations, and `math::min` / `max` / `clamp` on integers; the current adoption numbers are in `benchmarks/v3-adoption/RESULTS.md`. The parallel-development benchmark (`benchmarks/parallel-dev`, #232) builds its fastC project at V3 and keeps the rule it was piloted with by setting `allow_runtime_checks = true`: its reference modules index vectors through out-parameters (`addrm` of an integer) the verifier does not model, and the ledger lists every check that setting accepts.

### Release migration check (#50)

The [Windows integration measurement](../../benchmarks/v3-adoption/RESULTS.md)
through #474 passed the independent 90% thresholds after `fix --v3`:
114/124 examples and 176/188 documentation programs. The unchanged
sources in that run passed 259/312 before automatic annotation.
These numbers include manual improvements to the corpus. They do not
establish that arbitrary existing projects will pass on upgrade.

On the [fastc-core integration](https://github.com/fastc-lang/fastc-core/pull/25)
at `7d023ad`, `fastc migrate --trials 0` passed 13 of 14 library entry
files without edits. SQLite retained three range obligations:
`parameter_count`, `column_count` and `column_type`. The 14 consumer
scripts passed separately. These are package counts, not a percentage
of all obligations or a proof of the foreign implementation.

Use `fastc migrate` to compare the entry point before and after proposed
annotations. Its exit status tracks the source on disk, including
unfinished stubs and other non-clause failures. Review the diff after
`--write` and confirm with `fastc build --release`. The migration command
does not choose verification opt-outs. See the
[migration guide](../../documentation/docs/guides/getting-to-v3.md).

## Cost

One more pass over the generated C of V3 functions (the trap scan `@panics(never)` already does), plus re-proving nothing: safety checks were already discharged at V2 and V3. The verifier improvements add a few hundred lines in `vir/lower.rs`.

## Alternatives

- **A warning instead of an error** ("ensures holds only because the body traps", as #242 suggested). It keeps V3's meaning partial and leaves agents a green build; a reader of "V3 passed" still gets the wrong idea.
- **Total correctness for `@ensures` only:** require each `@ensures` to hold on all inputs, treating a trap as a violation. That is the same as proving every trap on the path unreachable, but reported as a confusing `@ensures` failure.
- **Make `@panics(never)` implicit at V3.** It would also require every user callee to be `@panics(never)` and every library callee to be trap-free, which rejects most programs (any allocation, any `vec::push`). This RFC asks each V3 function to prove its own traps, and callees are held to their own level.
- **Keep the old rule and document it.** It fails the honesty principle at the moment V3 becomes the default.

## Unresolved questions

- Whether `allow_runtime_checks` should also be settable per function, for code that wraps an unmodelled body; this RFC says no.
- Tracking the length of local vectors through `vec::push` would let most `main` functions that build a vector and index it pass; it needs a model of the prelude's effects on its arguments.
