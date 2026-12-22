# RFC: `@panics(never)` backed by proofs, and spec examples (`@example`)

- Author(s): fastC maintainers
- Discussion: [#179](https://github.com/fastc-lang/fastC/issues/179) (`@panics(never)`), [#180](https://github.com/fastc-lang/fastC/issues/180) (spec examples)
- Status: draft (implemented for 1.5 on the `feat/panics-never-examples` branch for review)

## Summary

Two verifier features that close gaps between "the contract is proven" and "the code does what the reader thinks":

1. **`@panics(never)` means no reachable trap.** A function marked `@panics(never)` must be proven unable to trap on any input that satisfies its `@requires`: every safety check in its body (overflow, division by zero, `MIN / -1`, shift range, bounds), every contract check it runs (`@ensures`, `@assert`, `@invariant`, refinement flows), every call-site precondition, and every callee. Anything unproven is an error at every verification level, listing each remaining trap site with its obligation ID and counterexample. The pre-1.5 meaning ("calls no explicit trap") is still available as `@panics(no_explicit)`.
2. **`@example(f(args) == value)`** on a function or a `spec fn`. Z3 checks that the contract *entails* the example: every implementation that meets the `@ensures` (given the `@requires`) must return `value` for `args`. An example the contract does not pin down is an error that shows another result the contract allows.

```fastc
@requires((a >= -1000) && (a <= 1000))
@requires((b >= -1000) && (b <= 1000))
@ensures(result == (a + b))
@example(add_small(2, 3) == 5)
@panics(never)
fn add_small(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add_small(1, 2) - 3;
}
```

> **Amendment (1.6, [RFC 0014](0014-v3-no-runtime-traps.md), #245).** Since 1.6 (unreleased) V3 itself requires every safety check and every standard-library precondition in a V3 function's own code to be proven, and fails on a trap left in its generated C that no obligation describes. `@panics(never)` keeps the stronger claim described here: it holds at every level, and it also covers the function's callees (each user callee must be `@panics(never)`, each library callee trap-free). At V3 the two differ only in callees. The motivation below describes 1.5, where a V3 build passed with safety checks kept.

## Motivation

**Abort-freedom.** At V3 every contract is proven, but "Safety checks never fail a build" (THREAT_MODEL.md, before 1.6): a V3 function can still abort on an overflow its proofs assumed away, and a program that aborts trivially "satisfies" any postcondition it never reaches. Rattle separates "the result is right when it returns" from "it does not abort" with `#[never_panics]`; its threat model says plainly that without the mark a panicking build can satisfy a contract. fastC already generates an obligation for every overflow, division, shift, bounds and call-site check (#63, #87, #88, #163), so `@panics(never)` can carry the stronger meaning. Before 1.5 it only meant that no `panic` / `abort` / `exit` / `fc_trap` call was reachable, which `annotation_check.rs` documented as a limitation; `@panics(never)` on `fn add(a: i32, b: i32) -> i32 { return (a + b); }` was accepted.

**Weak specifications.** A proof shows the body meets the contract, not that the contract says what its owner meant. `@ensures((result >= lo) && (result <= hi))` for a clamp is met by `return lo;`. `fastc mutate` attacks the implementation; nothing attacked the specification from the owner's side without a body. Rattle's threat model admits that "no command prints what a clause resolves to", and its ray tracer found scene bugs by proving theorems about its own spec. Examples are the low-ceremony version: "here are input/output pairs I care about; does the spec pin them down?"

## Design

### `@panics(never)`

`@panics(never)` on `f` claims: no execution of `f` that starts in a state satisfying `f`'s `@requires` (and its refined parameters' predicates) reaches a trap. The compiler lists every trap site `f` can reach and requires each to be proven unreachable:

| Trap site | Required |
|---|---|
| Safety checks in `f`'s body: signed overflow, `/` and `%` by zero and `MIN / -1`, shift count and signed `<<` overflow, bounds | the check obligation is `proven` |
| `@ensures` checks at each `return`, `@assert`, `@invariant` (entry and preservation), refinement flows | the obligation is `proven` |
| Every call's callee `@requires` (call-site obligations), prelude callees included | the call-site obligation is `proven` |
| A user function `g` that `f` calls | `g` is itself `@panics(never)` (and so proven the same way) |
| A prelude or compiler-generated function `p` that `f` calls | `p` is trap-free in the generated C: no trap call in its body, and every function it calls is trap-free and checks nothing on entry |
| `f`'s own `@requires` | none: they are the claim's assumption; callers are held to them by their call-site obligations |

**Calls to functions without `@panics(never)`.** The claim is modular: a user callee must carry the annotation itself, rather than being proven in place. The call-site obligation proves the callee is entered within its `@requires`, under which the callee's own claim holds, so the composition is sound and each function is proven once. Requiring the annotation also makes the property visible at every signature on the path, which is principle 2 of DIRECTION.md. The prelude is never discharged (its checks always stay), so it cannot carry proofs; a prelude function is accepted only when its generated C has no reachable trap at all, and is otherwise reported as `callee ... may trap` with the reason (for example `its body calls fc_trap`).

**The generated C as a cross-check.** At V2 and V3, after lowering, the C body of a `@panics(never)` function must contain no trap call (`fc_trap`, `fc_contract_fail`, `fc_shl` / `fc_shr`, `abort`, ...) once its own entry checks are set aside. This catches a trap that no obligation describes, such as the trap lowering adds when a non-void body can fall off its end, or a proven check that lowering could not match to its proof. With the obligation rules above it should never fire; it is a soundness net. At V1 proven checks stay in the C (that is what V1 means), so only the obligation rules apply; the verdict is the same at every level.

**A body VIR does not model** (a `switch`, an `unsafe` block, a store through a pointer) has no list of trap sites, so the claim fails outright with `unmodelled_body` and the reason. A non-void body that can reach its end without a `return` traps there (lowering adds the trap, and VIR does not model that path), so it fails with `missing_return` unless every path ends in a `return`.

**Outside the claim, listed as assumptions:** `extern` C functions and the runtime's helpers (trusted not to trap; reported as `ffi: name` and `runtime: fc_name`), allocation (reported as `allocation`: the allocator returns null rather than trapping; what fastC code does with a null result is checked like any other code), stack overflow, and termination (a function that loops forever never traps, but never returns either; `@decreases` is future work).

**Diagnostics.** One error per blocking trap site, at every level:

```text
× Verification error: `add` is @panics(never), but a trap may be reachable:
│ PO-1c27266380 overflow `a + b`: Z3 found inputs within @requires that make it fire (counterexample a=1 b=2147483647)
help: add a @requires that excludes the counterexample, or guard the operation; or drop @panics(never)
```

**JSON.** `fastc prove --output-format json` (and the MCP `prove` and `review` tools) gain a `panics` array when the file has a `@panics(never)` function:

```json
"panics": [
  {"function": "add", "status": "not_proven", "assumes": [],
   "blocking": [{"kind": "overflow", "id": "PO-1c27266380", "goal": "a + b", "status": "runtime",
                 "detail": "...", "counterexample": {"a": 1, "b": 2147483647}}]}
]
```

`verdict.passes` is false while any claim is unproven, and `verdict.panics_blocking` lists them. `fastc review` shows `Panics: never (proven ...)` or the blocking sites for each function.

**`@panics(no_explicit)`** keeps the 1.4 meaning for code that cannot be proven yet: no explicit trap call is reachable (checked by `fastc check`, as before).

**Spec files.** A `spec fn` may carry `@panics(never)`. Every implementation inherits it and must prove it; an implementation with another `@panics` annotation is rejected. Removing it from a spec, or from a function, is flagged `panics-removed` by `fastc diff`, `fastc review --since` and the spec approval gate.

### `@example`

```fastc
@requires(lo <= hi)
@ensures(((x < lo) && (result == lo)) || (((x > hi) && (result == hi)) || (((x >= lo) && (x <= hi)) && (result == x))))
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

`@example(name(arg, ...) == value)` may appear any number of times on a function or a `spec fn`. `name` is the function's own name (or, on an implementation, its spec's). The arguments and the value are literals or expressions over literals, evaluated with fastC's rules at the parameter's (or the return) type; parameters and the result must be integers or `bool`.

Each example is checked against the contract only, never the body, with three Z3 queries over the parameters fixed to the arguments:

| Status | Meaning |
|---|---|
| `violates_requires` | the arguments do not satisfy `@requires` (or a refined parameter's predicate) |
| `contradicted` | `@ensures` rule the expected value out: every implementation that meets the contract fails the example |
| `underdetermined` | `@ensures` also allow another result; the report gives one as `alternative` |
| `entailed` | the contract pins the result down to the expected value |
| `malformed` | not a checkable example (shape, a non-literal argument, an unsupported type) |
| `unknown` | Z3 is missing, a clause is outside what VIR models, or the resource limit ran out |

`malformed`, `violates_requires`, `contradicted` and `underdetermined` fail the build at every level; `unknown` fails it at V3 unless `allow_unknown` is set. `fastc prove` reports them (text, and an `examples` array in JSON with `verdict.examples_blocking`), and `fastc review` lists each function's examples with their status.

With the weaker clamp contract of #180, `clamp(5, 0, 3) == 3` is `underdetermined` with `alternative: {"result": 0}`; with the contract above both examples are `entailed`.

**Spec files.** Examples in `specs/*.fcs` are part of the spec text, so `specs.lock` covers them: adding, editing or removing one is a spec change the approval gate stops, and removing or editing one is a weakening (`example-removed`). `fastc spec check` checks each spec's examples against the spec's own contract, and every implementation inherits its spec's examples. `fastc spec check --run-examples` also compiles the entry file with a generated `main` that calls each implementation on each example's arguments, runs it and fails on a different result or a trap; this catches a body at V1 or V2 whose proofs are incomplete. A V3-verified implementation that fails an entailed example would be a soundness bug, and a test asserts it does not happen.

## Verification and soundness

`@panics(never)` adds no assumption: it only asks for proofs the pipeline already produces, at every level, and the generated C is checked against them. A claim that cannot be proven is an error; nothing loses a runtime check because of it (a proven check is removed at V2 and V3 exactly as before). The trusted base grows by the list of runtime helpers that can trap (`TRAP_CALLS` in `panics.rs`), which a test checks against `fastc_runtime.h`, and by the C-level analysis of prelude functions. The soundness harness gains a mode that marks every generated function `@panics(never)` and fails if one that is accepted traps (or hits undefined behaviour under UBSan) on inputs that satisfy its `@requires`.

`@example` only reads the contract. It cannot make anything proven or remove a check. An `entailed` example plus a proven `@ensures` is a proof that the body returns the expected value; an example at V1 or V2 is still a claim about the contract, which `--run-examples` tests against the body.

## Fit with DIRECTION.md

- *Soundness over completeness*: `@panics(never)` is rejected unless every trap site is proven; library code that cannot be proven is reported, not assumed.
- *Readable signatures*: both annotations sit on the signature, and `@panics(never)` must appear on every user function on the path.
- *Machine-readable*: stable obligation IDs, counterexamples and statuses in JSON.
- *Honesty in claims*: the assumptions (FFI, runtime, allocation, stack, termination) are listed in the report and in THREAT_MODEL.md.

## Compatibility

`@example` is additive. `@panics(never)` is stricter: a 1.4 program whose `@panics(never)` function can overflow no longer compiles. The annotation was documented as checking explicit trap calls only, and the stronger meaning is what readers assumed; code that needs the old check writes `@panics(no_explicit)`. This is called out in the CHANGELOG. `fastc check` still runs only the explicit-trap half (it does not prove), so a `fastc check`-only workflow sees no change until it builds or proves.

**Measured.** With `@panics(never)` added to every function of the single-file programs in `examples/` (and so to their callees), 76 of 175 functions (43%) are proven trap-free. The blockers: bodies VIR does not model (71 functions), unproven call-site preconditions (42 sites), prelude callees that keep their checks (34), overflow (32), bounds and division (4), and one missing `return`. Of the 318 prelude (fastc-core) functions, 225 (71%) have no reachable trap in their generated C, many only because their arithmetic sits in `unsafe` blocks (listed as `unsafe: ...` assumptions).

## Cost

A file with `@panics(never)` or `@example` switches the SMT tier on, as `@verify(V3)` does. `@panics(never)` adds the safety-check obligations of its function at V1 (they exist already at V2 and V3) and one C walk per function. Each example costs three small Z3 queries over constants (milliseconds; cached on disk with the other queries). The language grows by one annotation (`@example`) and one `@panics` argument (`no_explicit`).

## Alternatives

- **Prove callees in place** instead of requiring `@panics(never)` on them: proves more without annotations, but makes the claim depend on bodies a reader does not see at the signature, and repeats work per caller. It can be added later for private functions without breaking anything.
- **Treat the prelude as trusted not to trap**: simpler, but false (prelude functions keep overflow and bounds checks).
- **Examples as runtime tests only**: catches bugs in bodies but says nothing about the specification, which is what #180 is about; both are offered.
- **Keep the old meaning of `@panics(never)`**: leaves a name that promises more than it checks.

## Unresolved questions

- `@decreases` for termination (Rattle's `#[total]`), so `@panics(never)` can also promise a return.
- Examples over slices, `opt` / `res` and structs, and examples with named constants.
- Running examples from `fastc test` once the test runner lands, rather than only from `fastc spec check --run-examples`.
- Proving prelude functions trap-free (discharging the prelude) so more of it can be called from `@panics(never)` code.

## Amendment (1.6): `@stub` defers the claim of an unfinished implementation

*[#268](https://github.com/fastc-lang/fastC/issues/268), found by the parallel-development benchmark (#232).* Because every implementation inherits its spec's `@panics(never)`, and the claim is checked at every level, a program with one unfinished implementation of such a spec failed every build, test and proof, at V0 as well. In parallel development that is the normal state: each agent implements one module while the others are stubs until they are merged, so no agent could build or test its own module.

**The annotation.** `@stub` (a flag, like `@pure`; not allowed on a `spec fn`) marks a function as an unfinished implementation.

- Its `@panics(never)` claim (its own or its spec's) is **deferred**: not checked, reported as `deferred` with one `stub` site, and no error. A `@panics(never)` function whose only blocking sites are calls to deferred claims is deferred too; one with any other blocking site fails as before, and a deferred claim is re-examined when a callee turns out to fail, so a stub never hides a failure.
- Nothing else changes: the stub's contract obligations are generated and reported as for any function, every unproven one keeps its runtime check (so a stub that breaks its `@ensures` traps rather than returns a wrong value), and callers rely on its `@ensures` as before. Deferring removes no check.
- **A build at V3 fails on every `@stub`**, as does every **release build** whatever its level (checked before the build cache), so a deferred claim can't ship. `fastc spec check` reports a stub implementation as `stub` (accepted below V3), `fastc review` flags it, and `fastc prove`'s verdict lists deferred claims (`panics_deferred`) and, at V3, the stubs (`stubs_blocking`).

**Alternatives considered.** Checking `@panics(never)` only for functions reachable from the selected tests (`fastc test --filter`) fixes `fastc test` but not `fastc build`, and makes a verdict depend on a filter. Checking it only at V3 or in release builds would weaken the annotation for every finished function. A per-module test mode (`fastc test src/a.fc`) still links the other modules' stubs. An explicit mark keeps the claim's meaning for every finished function, is visible in review, and is blocked at the two points where unfinished code must not pass.

**Soundness.** `@stub` adds no assumption: a deferred claim is never reported as proven and removes no runtime check; the stub's `@ensures`, which callers' proofs may assume, are checked at its `return` unless proven, exactly as for an unmarked function. Three planted faults (a deferred claim that hides a failing callee, a stub passing V3, a stub in a release build) are killed by `tests/stubs.rs`, golden diagnostics and the adversarial corpus (cases 130, 131).

