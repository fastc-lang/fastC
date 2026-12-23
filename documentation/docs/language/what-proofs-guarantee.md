# What proofs guarantee

A fastC proof is only worth what it lets you do or stop worrying about. This page maps each kind of proof or check to that outcome, to its limits, to where you see it, and to the release it shipped in. When you report a result to someone, report the outcome and its scope ("`parse` meets V3; its `@ensures` hold on every return; it rests on one extern call, `getpid`"), never "verified" on its own.

The precise rules, the trusted computing base and the known holes are in [THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md). This page is the reader's summary of it; where the two differ, THREAT_MODEL.md is right and this page is a bug.

**Status labels.** A release number (**1.3**) means shipped in that release. **Unreleased (1.6)** means merged on `main` and in the next release, not in any release yet. **Planned** means designed, possibly implemented in an open pull request, but not on `main`: do not rely on it.

## The tools say it too

Since 1.6 (unreleased), `fastc prove` and `fastc verify` end their text output with a short summary derived from the verdict, and their JSON has a stable `guarantees` object:

```text
What this run guarantees (V2, does not meet V3):
  - Contracts: 4 of 4 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 2 (no caller passes bad input; `fastc build` keeps the entry check, as it emits a C header).
  - Removed from the C as proven (can't fire): 2 contract, 3 safety.
  - Runtime checks left: 1 safety; each aborts the program if it fails.
  - @panics(never): 1 proven trap-free for inputs meeting @requires, 0 not.
  - @example: 1 entailed by the contract (it pins that result down), 0 not.
  - Rests on 2 assumption(s) (listed above) and the trusted base.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
```

A "goal" is every obligation except a `@requires`: `@ensures`, `@assert`, `@invariant`, refinement flows and call sites. A `@requires` is the function's interface; it is either checked on entry or proven at every call site.

| JSON field (`guarantees`) | Meaning |
|---|---|
| `schema` | `fastc.guarantees.v1` |
| `level`, `passes` | The level the verdict is for, and whether a build at it passes verification |
| `meets_v3`, `level_reached` | Whether the code meets V3; the highest level it meets (`V3`, else `level` when it passes, else `null`) |
| `contracts` | `proven` and `total` goals (every obligation but a `@requires`); `unchecked` clauses (functions at V0) |
| `requires` | `total` `@requires` clauses, and `proven_at_call_sites` (entry check removed in `fastc compile`; `fastc build` keeps entry checks, since it emits a C header) |
| `checks_removed` | Runtime checks left out of the C because they are proven: `contract`, `entry` (`@requires`), `safety` (overflow, division, shift, bounds), `total` |
| `runtime_checks_kept` | Checks still in the C, same keys: each one can abort the program |
| `runtime_checks_allowed` | Unproven checks V3 accepts only because `allow_runtime_checks = true` (RFC 0014) |
| `panics_never`, `examples` | `@panics(never)` functions proven / not; `@example`s entailed / not |
| `assumptions` | How many entries the assumptions ledger has (the list is `verdict.assumptions`) |
| `not_covered`, `doc` | What no proof covers, and this page |

`fastc prove --output-format json` and the MCP `prove` tool put it at the top level, next to `verdict`; `fastc verify --output-format json` copies the prove step's. Safety checks are only listed for bodies the verifier models: a body it does not model keeps all of its checks, and they are not counted.

## Outcomes, one row per kind of proof

| Proof or check | What it gives you | What it does not give you | Where it shows up | Since |
|---|---|---|---|---|
| **`@ensures` proven** | The clause holds on every return of the function, for every input meeting its `@requires`; its runtime check is removed (V2, V3). Callers' proofs may assume it (modular verification), so you reason about a call from its contract, not its body. | Partial correctness only: a run that traps or never returns earlier is not a counterexample. Nothing about clauses that stay `runtime`. | `fastc prove` (`proven (smt)`), `obligations[].status`, `discharge.json` | **1.0** (proofs), **1.3** (callers use it) |
| **`@requires` proven at call sites** | Every caller is shown to pass arguments that meet it, and when every call in a closed program does, the entry check is removed. A caller can't hand the function bad input. | The entry check stays whenever the function can be entered another way: `main`, used as a value, or a C header (every `fastc build` emits one). C calling fastC directly is not held to it. | `call_site` obligations; `proven at every call site (entry check removed)`; `discharge.json` `proven_at_call_sites` | **1.3** |
| **Safety checks proven** (signed overflow, division by zero and `MIN / -1`, shift range, bounds) | That operation can't trap on any path that reaches it, and its check is removed from the C, so proofs make the binary faster: in #150, 28 overflow, 15 division and 11 entry checks removed across `examples/`, 588 of 1,372 safety checks in a 10,000-line program, and a loop with an unprovable invariant went from 0.88 s to 0.70 s from its body's removed checks. | Unproven checks stay and may abort. Unsigned arithmetic wraps by design; a wrap is not a trap. Nothing at V0 or V1 is removed. Bodies the verifier does not model keep every check. | `N safety checks ...: R removed as proven, K kept`; JSON `checks[]` with `check_removed`; `guarantees.checks_removed.safety` | **1.3** (shifts **1.4**) |
| **V3 build** | Every `@ensures`, `@assert`, `@invariant`, refinement flow and call-site obligation of a V3 function is proven, or the build fails (since 1.1). V2 proves what it can and keeps checks for the rest; V1 checks everything at run time; V0 checks no contract. | `allow_unknown = true` weakens it (an `unknown` passes with its check kept). Partial correctness: before 1.6, a body could meet its `@ensures` by trapping first (the gap #242 found). | `verdict.passes`, `verdict.blocking`, `guarantees.meets_v3`, `fastc build --level V3` | **1.1** |
| **V3 means no runtime trap** (RFC 0014) | No runtime trap is left in V3 code except the listed assumptions (FFI, allocation, stack, termination, `unsafe` library code): every safety check and standard-library precondition is proven too, and a trap in the C that no obligation explains (`residual_trap`) fails the build. So a V3 body can no longer meet its contract by aborting. | `[verification] allow_runtime_checks = true` restores the 1.5 rule; it is an approved gate setting, and every check it lets through is listed (`verdict.runtime_checks_allowed`, ledger `allowed_runtime_check`, `guarantees.runtime_checks_allowed`). | `verdict.blocking` (`overflow`, `bounds`, ... and `residual_trap` entries) | **Unreleased (1.6)** |
| **[`@stack(<= N)`](../cli/stack.md)** | At most N bytes for the function and its synchronous callees in the Linux x86-64 analysis build. | Requires static frames and resolved acyclic calls. The caller provides the space. Other compiler configurations need new evidence. | `fastc stack FILE`, JSON `bytes` | **Planned** |
| **`@panics(never)`** | No input meeting `@requires` can make the function trap: every check in it, and every callee, is proven trap-free. Fails the build at every level otherwise. | Assumes allocation succeeds, the stack does not overflow, `extern` and runtime C helpers don't trap; says nothing about termination. These are listed under `assumes`. | `@panics(never) f: proven (no reachable trap); assumes ...`; `panics[]`, `verdict.panics_blocking` | **1.5** |
| **`@example` entailed** | The contract pins that call's result down to the stated value: any body meeting the spec returns it. With the `@ensures` proven, the body does too. | Says nothing about the body on its own; never removes a check or proves an obligation. `underdetermined` means the spec allows another result. | `f @example(...): entailed`; `examples[]`; `fastc test` runs them | **1.5** |
| **Refinement types** (`type Port = u16 where self > 0`) | Every value of the type that fastC code creates satisfies the predicate, at every level including V0; proofs elsewhere may assume it. Proven flows cost nothing at run time. | Not values written by `unsafe` code, raw pointers or FFI, nor C calling fastC without a header. Struct fields are checked on write but not assumed. | `refinement` obligations | **1.2** |
| **Loop invariants** (`@invariant`) | Proven at entry and preserved by each iteration, so facts about the loop hold after it; the check goes when both are proven. | Partial correctness: a loop is not proven to terminate. A model the invariants allow may be unreachable, so it is reported as a runtime check, not a counterexample. | `invariant_entry` / `invariant_preserved` obligations | **1.2** |
| **Quantified contracts** (`forall` / `exists` over a half-open range) | A clause about every (or some) element of a range, proven like any other; slice elements of integer type are modelled. | Array and `Vec` elements are still unconstrained values, so such clauses about them stay runtime checks. | obligations whose goal has `forall` / `exists` | **Unreleased (1.6)** |
| **Floats** (RFC 0020, `f32ieee` / `f64ieee`, `is_nan`, `signbit`, `bit_cast`) | Float `@ensures`, `@assert`s and refinements, `f32` / `f64` divisions (they trap on a zero divisor) and float-to-integer conversions (they trap when the value doesn't fit) are proven or disproved bit-precisely, as IEEE 754 with rounding to nearest; a proven check is removed. `f32ieee` / `f64ieee` divide without trapping. `x == x` is no longer taken for a tautology (it is false for a NaN). | Rests on the C compiler computing IEEE 754 binary32 / binary64 with `FLT_EVAL_METHOD == 0`, no fast-math and no fused multiply-add contraction (the C checks what it can; THREAT_MODEL hole 15), and on the default floating-point environment. A NaN's sign and payload are unspecified, so nothing that depends on them is proven. Float arithmetic inside a quantifier, float slices and float fields are not modelled. | obligations over floats; `div_by_zero` / `overflow` checks with detail `type f64` / `type i32 from f64`; counterexamples such as `"y": -0.0` | **Unreleased (1.6)** |
| **Spec files and the approval gate** | The contract an implementation is held to is the one in `specs/*.fcs`; a new, changed, weakened or removed spec fails the build until a person approves it in `specs.lock`. Every spec must be implemented (1.5). | A record, not access control: anyone who can write the repository and run `fastc spec approve --yes` can approve. Single-file `compile` / `check` / `prove` apply no gate. A spec proves only what it says. | `fastc spec check`, `fastc build` errors, `fastc review` | **1.4** |
| **Signed approvals** (`[specs] approvers`) | The contract the agent met is the one a listed person signed: each lock entry carries an SSH signature by a listed key, and the gate's own settings are approved too. | A key the agent can use is a key the agent can approve with; locally the list is read from the working tree (`--since` against a protected base catches a change); a project with no approvers has the unsigned gate. | `fastc spec check` (`unattested`), `fastc spec check --since` | **1.5** |
| **Escape analysis** | In safe code, no reference to a local outlives it: no dangling stack pointer. | `unsafe` code and C; raw pointers are not tracked. | Compile errors | **1.5** |
| **Move semantics for owners** (`Vec`, `Str`, `HashMap`, ...) | In safe code, no use after move, use after release or double free; raw memory needs `unsafe`. With escape analysis, safe code has no known use-after-free (THREAT_MODEL hole 11). | Leaks are possible and are not a safety violation. The prelude and runtime are trusted; `unsafe` and FFI are outside. | Compile errors | **1.5** |
| **No-alias `mref`** (RFC 0016) | While an `mref` to a place is in use, no other reference to it exists, so distinct `mref` parameters don't alias and the verifier may assume so. | Lexical and per call; `unsafe` and raw pointers are outside. | Compile errors | **Planned** (PR #291) |
| **Capabilities** | A function that takes no capability, and calls nothing that does, can't open files, list directories, spawn processes or reach the network through the prelude. | It can still read stdin and print. `extern` and `unsafe` code can do anything. No transitive effects summary yet. | `fastc caps`, `caps.json`, `fastc caps --baseline` | **1.0** |
| **Misleading-contract lints** (MC001-MC007) and **`fastc mutate`** | Spec strength: a contract that proves but says nothing (a tautology, a type-implied `@ensures`, an unsatisfiable `@requires`, an output no clause mentions) is flagged; a mutant body that still verifies shows behaviour the contract does not pin down. | A proof only says the code meets the contract. A merely weak contract passes every lint; mutation finds some gaps, a person reading the spec finds the rest. | `fastc check` / `prove` / `review` warnings; `fastc mutate` survivors; review's mutation score | **1.2** (`mutate`), **1.4** (lints) |
| **Assumptions ledger** | Exactly what a verdict rests on: each `extern` function reached, `unsafe` block, check left to run time, callee `@ensures` only checked at run time, callee at V0/V1, `allow_unknown`, and what `@panics(never)` assumes. `fastc assumptions --baseline` fails CI when one appears. | Only as complete as the compiler's walk of the program; it lists conditions, it does not discharge them. | `verdict.assumptions`, end of `fastc prove`, `build/assumptions.json`, `fastc review`, LSP hover | **Unreleased (1.6)** |
| **Proof bundles and `fastc recheck`** | Anyone can re-run every SMT query a verdict used, from scratch and without the sources or a cache; a poisoned proof cache or a forged answer is caught. | The compiler that generated the queries is still trusted, and the syntactic and interval tiers send no query, so nothing of theirs is rechecked. Hashes are integrity, not authenticity. | `fastc prove --bundle`, `fastc build --bundle`, `fastc recheck` | **Unreleased (1.6)** |
| **Second solver: cvc5** | With `solver = "cross-check"` (or `--solver cross-check`) an obligation is proven only when Z3 and cvc5 both answer `unsat`, and a disagreement fails the build at every level, so a wrong `unsat` from one solver alone proves nothing. `fastc recheck --solver cvc5` confirms a bundle's Z3 answers the same way. | A bug in fastC's encoding is shared by both solvers; `portfolio` (cvc5 only when Z3 has no verdict) trusts each solver on what it decides, and proves more, not more surely. | `solvers` per obligation in JSON, `.fastc/disagreements/`, `fastc recheck --solver cvc5` | **Unreleased (1.6)** |
| **Deterministic budget** (`rlimit`) | The same source, Z3 binary and limit give the same verdict on every machine and under any load: a V3 build that passes on a laptop passes in CI. | A Z3 upgrade may move a borderline proof; a spent budget is `unknown`, never a proof. | `prove_rlimit`, `unknown` with or without `timed_out` | **1.3** |
| **Verified compiler** (RFC 0013, the 2.0 goal) | Nothing yet. The target is a HOL4 theorem that the machine code only behaves as the fastC semantics allows, and that no obligation reported proven fails at run time. | Today the compiler, the verifier and the C compiler are trusted. The Pancake backend (M0) takes gcc and clang out of the path for the verified integer core, but the fastC-to-Pancake step is **tested, not proven** (only its unsigned division routine is proven, the first piece of M2). VIR's semantics is formalised in Rocq and, since M1, in HOL4 (with evaluators proven sound for it), but no guarantee depends on either. | `--backend pancake`, `formal/`, `formal-hol4/` | M0 and M1 **unreleased (1.6)**; theorem **planned** (2.0) |

## What proofs never cover

Whatever the verdict, no fastC proof says anything about these:

- **Termination**, unless a claim says so (none does today): proofs are about partial correctness, so a function that loops forever never violates its `@ensures`.
- **Allocation failure.** The prelude's allocator traps when memory runs out or a size overflows; `@panics(never)` assumes allocation succeeds.
- **Available stack space.** A [static bound](../cli/stack.md) applies only to its analysis build. Deep recursion can still overflow the stack.
- **FFI and `unsafe` code.** An `extern` function's behaviour is an axiom; `unsafe` blocks are the author's responsibility. Both are listed in the assumptions ledger.
- **The trusted base**: the fastC compiler, the prelude and runtime, the C compiler and libc, Z3 (and cvc5 when used), the proof and build caches, and the release infrastructure ([THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md#trusted-computing-base)). A bug in any of them can break any guarantee.
- **Whether the spec says what you meant.** A proof shows the body meets the contract. If the contract is weak or wrong, so is what was proven; lints, `fastc mutate`, `@example` and a person reading the spec are the defences.
- **Timing and side channels.** Nothing models them.

## Reporting a result

- Say what was proven and at which level: "V3 passes", "`@ensures` of `withdraw` proven", "`parse` is `@panics(never)`".
- Name the assumptions ("assuming `getpid` (extern)") and any runtime checks left.
- Say what the contract covers, not that the program "is correct".
- "No runtime trap" holds for V3 code only since 1.6 (unreleased) and only without `allow_runtime_checks`; for code built with 1.5 or earlier, or below V3, use `@panics(never)` for that claim.

See also: [Contracts](contracts.md), [Verification levels](../cli/prove.md#verification-levels), [fastc review](../cli/review.md), [fastc assumptions](../cli/assumptions.md), [Proof bundles and recheck](../cli/recheck.md).
