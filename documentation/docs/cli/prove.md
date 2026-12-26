# fastc prove / fastc obligations

Prove a file's `@requires` / `@ensures` obligations and report what remains, with a stable ID per obligation and a counterexample for each one that is false.

```bash
fastc prove [FILE] [--level V0|V1|V2|V3] [--function NAME] [--prove-rlimit N] [--prove-timeout-ms MS] [--solver z3|cvc5|portfolio|cross-check] [--output-format text|json] [--bundle DIR] [--timing [--timing-output PATH]] [--brittleness N]
fastc obligations [FILE] [--unresolved] [--hide-entry-checks] [--stats] [--function NAME] [--no-smt] [--prove-rlimit N] [--prove-timeout-ms MS] [--solver SOLVER] [--output-format text|json]
```

`FILE` defaults to the project's `src/main.fc` (or `src/lib.fc`) when run inside a project. The syntactic tier always runs. The Z3 tier runs when `z3` is on `PATH` (`z3.exe` on Windows), or, since 1.4, at the path in `FASTC_Z3`; without it, `prove` and `verify` warn that SMT proofs were skipped. V3 requires the solver. A `FASTC_Z3` that doesn't name a file is an error. With `--output-format json`, `solver` reports the Z3 used: `{"z3": "<path>", "version": "Z3 version ..."}`, or `null`s when there is none.

| Command | Exit code |
|---|---|
| `fastc prove` | 1 if any obligation is **disproved**, if any obligation or (since 1.6) safety check at **V3** is not proven, if a `@panics(never)` function is not proven trap-free, or if an `@example` is not entailed (since 1.5); otherwise 0 |
| `fastc obligations` | 0 unless compilation fails |

## Proof stability

*Since 1.6.* Run `fastc prove --brittleness 5` to replay each reported SMT obligation (including safety checks) five times. N must be positive. Each replay uses the configured solver mode, a deterministic random seed and 75–99% of the usual resource limit and adaptive ceiling, rounded down to at least one unit. Replays bypass caches and stay out of proof bundles.

The report identifies changes by stable obligation ID. A change from `unsat` to `unknown`, for example, means the replay ran out of resources. A `timed_out` answer can reflect machine load. The original verdict and exit status stand. With `--output-format json`, `brittleness.runs` gives N, `checked` counts SMT obligations and `changes` lists each differing replay with `id`, `function`, `baseline`, `observed`, `seed`, `rlimit` and `ceiling`.

## Example

```text
$ fastc prove transfer.fc
PO-333f10f161  transfer   requires  balance >= 0   runtime check
PO-4511935fce  transfer   requires  amount >= 0    runtime check
PO-40be07478c  transfer   ensures   result >= 0    DISPROVED: amount=1 balance=0 result=-1  (suggest @requires(amount <= balance))
3 obligations: 0 proven, 2 runtime, 0 unknown, 1 disproved
```

`balance - amount` can be negative even when both inputs are non-negative, and Z3 shows how. Since 1.3, the counterexample's inputs are kept as close to zero as Z3 can find, so it reads `amount=1 balance=0` rather than 19-digit values, and the text report names functions as written (`account::withdraw`); the JSON keeps the mangled `account__withdraw` in `function`. fastC proposes the weakest precondition that makes the postcondition hold, and Z3 checks it before it is offered. Adding `@requires(amount <= balance)` turns the obligation `proven`. A guard in the body (`if (amount > balance) { return 0; }`) works too: the verifier follows `if`/`else` and every `return`, so the obligation is then `proven` as well. An `if` guard around a call likewise proves the callee's `@requires` at that call site.

## Reproducing a loop failure

A solver model can describe a loop state that the invariants allow but execution never reaches. For an inconclusive `@ensures`, fastC also tries running the function from entry in its reference evaluator. This bounded search covers functions without calls that take zero to three integer or boolean arguments, or a `slice(u8)` with up to two integer arguments in any order. It tries at most 216 scalar combinations and checks the preconditions on every run.

For integers it tries small and boundary values (at most 144 pairs). For slices it tries selected byte patterns up to eight bytes long. With a slice and an integer, it tries `0`, `1`, `len - 1` and `len` when representable, including the end position for functions that take a limit.

With two integers it tries them as a start and exclusive end, including
the whole slice, single bytes, interior ranges and an empty suffix.
The search tries up to 216 inputs, varying the first byte of each
nonempty range among `0`, `48`, `56` and `255`.

If the same clause fails, the reason includes the input, for example `s=[56, 48]` (ASCII `80`). Use it in a regression test. The status stays `runtime`, the check remains in the executable, and `solver_model` in JSON still describes the solver's original state. If replay finds no failure, the original diagnostic remains. The search is incomplete.

## Statuses

| Status | Meaning | Runtime check |
|---|---|---|
| `proven` | Holds on every execution that reaches it (tier `syntactic`, `interval` or `smt`) | Removed |
| `runtime` | Not proven; for a `@requires` this is normal | Kept |
| `unknown` | Z3 spent its resource limit (`--prove-rlimit`), or, with `"timed_out": true`, hit the wall-clock safety net on a busy machine. Since 1.6 (#386), also a goal Z3 found a model for while one of the function's `@requires` was left out of the query because the verifier can't encode it: the `reason` starts `not disproved:` and `unencoded_assumptions` names the clause. Such a goal blocks V3 even with `allow_unknown` | Kept |
| `disproved` | Z3 found inputs that violate it; see `counterexample` | Kept |

`fastc obligations --unresolved` lists everything not proven, including each `@requires`, whose check at function entry is normal. `--hide-entry-checks` (since 1.3) leaves those out: callers are held to a `@requires` by their call-site obligations, which stay listed. The MCP `prove` tool takes `hide_entry_checks: true` for the same filter.

`fastc obligations --stats` (since 1.3) prints only how many obligations, and how many safety checks, each tier closed (`syntactic`, `interval`, `smt`) or left (`runtime`, `unknown`, `disproved`), with their share. With `--output-format json` it prints `{"total": N, "syntactic": n, ..., "checks": {"total": N, ...}}`.

IDs are `PO-` plus 10 hex digits derived from the function, the clause kind and the clause text. They do not change when unrelated code changes or clauses are reordered, so an agent can track an obligation across edits. Two obligations of one function with the same text (two calls `f(x); f(x);` with the same substituted goal, say) are told apart by their order: the second gets the ID of `<first ID>#1`, the third `#2`, and so on, so every ID in a report is unique. The JSON schema is in [docs/contracts.md](https://github.com/fastc-lang/fastC/blob/main/docs/contracts.md). What "proven" relies on is in [THREAT_MODEL.md](https://github.com/fastc-lang/fastC/blob/main/THREAT_MODEL.md).

## Contracts that mislead

*Since 1.4.* After the obligations, `fastc prove` prints warnings for contracts that verify but say less than they appear to, for example `warning[MC002] small: @ensures(result <= 255): the @requires and the parameter and return types imply this postcondition without the body`. JSON gets a top-level `lints` array (left out when empty) of `{code, name, severity, function, clause, index, goal, message, method}`. They never change a verdict or the exit code, unless fastc.toml sets `[lints] misleading_contracts = "deny"`. The codes `MC001` to `MC007` are listed in [Contracts that mislead](../language/contracts.md#contracts-that-mislead). Report them to the contract's owner; don't edit the contract to silence them.

## `@panics(never)` and `@example`

*Since 1.5.* For each `@panics(never)` function ([Annotations](../language/annotations.md)) the text report prints `@panics(never) f: proven (no reachable trap)` or `@panics(never) f: NOT proven, N trap site(s) may be reachable` followed by each site. JSON gets a top-level `panics` array (left out when the file has none):

```json
"panics": [
  {"function": "add", "status": "not_proven", "assumes": [],
   "blocking": [{"kind": "overflow", "id": "PO-1c27266380", "goal": "a + b", "status": "runtime",
                 "detail": "Z3 found inputs within @requires that make it fire",
                 "counterexample": {"a": 1, "b": 2147483647}}]}
]
```

`status` is `proven` or `not_proven`. Each `blocking` site has a `kind` (`overflow`, `div_by_zero`, `bounds`, `shift`, `ensures`, `assert`, `invariant_entry`, `invariant_preserved`, `refinement`, `call_site`, `callee`, `indirect_call`, `unmodelled_body`, `missing_return` or `generated_c`), the obligation `id` when there is one, the `goal`, a `status` (`runtime`, `unknown`, `disproved` for an obligation; `not_never`, `may_trap` or `not_modelled` otherwise), a `detail`, when Z3 found one, a `counterexample`, and (since 1.6) a `help` saying what to do about it. For a function that implements a spec (the object then has `"spec_bound": true`) the `help` suggests only body changes (a guard, another way to read the data) and otherwise reporting to the spec's owner: the spec's `@panics(never)` and `@requires` are not the implementation's to drop or extend. `assumes` lists what the claim relies on without proof: `allocation`, `runtime: fc_...`, `ffi: name`, `unsafe: name`.

For each `@example` ([Contracts](../language/contracts.md#spec-examples-example)) the text report prints one line, and JSON gets an `examples` array of `{function, example, status, alternative?, reason?}`. `status` is `entailed`, `underdetermined`, `contradicted`, `violates_requires`, `malformed` or `unknown`; `alternative` is `{"result": <value>}`, another result the contract allows.

Both fail a build at every level, so the `verdict` counts them: `passes` is false while one fails, and `verdict.panics_blocking` and `verdict.examples_blocking` list them (each left out when empty). An `unknown` example blocks only at V3, unless `allow_unknown` is set.

## Solver budget

`--prove-rlimit N` is Z3's resource limit per query (default 10000000, or `prove_rlimit` under `[verification]`). It decides every verdict, deterministically: the same file gives the same statuses on any machine under any load. `--prove-rlimit-max N` (since 1.6; default 16 times the limit, or `prove_rlimit_max`) is the ceiling of adaptive effort: an obligation that is `unknown` at the limit is retried at 4x, then 16x, and one that needed more than the limit reports `"effort": {"rlimit": N, "base": B}` and an `expensive` hint naming what makes it cheaper. `--prove-timeout-ms MS` is only a wall-clock safety net (default 60000, or `prove_timeout_ms`); when it fires, the obligation is `unknown` with `"timed_out": true` and its reason starts `solver timed out (machine load?)`. Since 1.3; `--budget` is a deprecated alias of `--prove-timeout-ms`. See [Proof budget](../language/contracts.md#proof-budget).

## Solvers

*Since 1.6, #90.* `--solver` (or `solver` under `[verification]` in `fastc.toml`, or the `FASTC_SOLVER` environment variable when neither is set) picks the SMT solver that decides:

| `--solver` | Proven when | Runs |
|---|---|---|
| `z3` (default) | Z3 answers `unsat` | Z3 |
| `cvc5` | cvc5 answers `unsat` | cvc5 |
| `portfolio` | Z3 answers `unsat`, or Z3 gives no verdict and cvc5 answers `unsat` | Z3, then cvc5 only when Z3 answered `unknown`, hit the safety net or failed |
| `cross-check` | both answer `unsat` | both, side by side |

The portfolio rule is fixed (Z3 first) and both solvers run under deterministic budgets, so the verdicts never depend on which solver is faster on a given machine. Under `cross-check`, `sat` from either solver is a counterexample (Z3's, minimised, when Z3 has one), and no verdict from either is `unknown`. When one answers `unsat` and the other `sat`, the solvers **disagree**: one of them is wrong. The obligation is reported `unknown` with a reason that starts `solver disagreement on PO-...` and names where the query was saved (`.fastc/disagreements/<hash>.z3.smt2` and `.cvc5.smt2` under the project, or the proof cache directory outside one); `verdict.passes` is false, its `blocking` entry has `"disagreement": true`, `fastc prove` exits 1, and `fastc build` / `compile` fail at every level, V0 to V3, with `the solvers disagree: PO-...`. Please report such a query.

cvc5 is found through `FASTC_CVC5`, else as `cvc5` on `PATH` (`cvc5.exe` and the other `PATHEXT` names on Windows). A mode that needs a solver that is missing is an error, not a silent skip; plain `z3` stays optional below V3 except for brittleness checks. cvc5 runs the same query with its own deterministic budget, `prove_rlimit` units of its own (`--rlimit-per`); see [Choosing a solver](../language/contracts.md#choosing-a-solver).

Outside the default, the JSON says who decided. The top-level `solver` object gains `mode`, `cvc5` (the path), `cvc5_version`, `rlimit` and `cvc5_rlimit`, and every obligation and safety check the SMT tier ran gets `solvers`, what each solver answered (`unsat`, `sat`, `unknown`, `timed_out` or `error`), in the order they ran:

```json
{"id": "PO-ef752fbe93", "function": "pick_larger", "clause": "ensures", "status": "proven", "tier": "smt", "goal": "result >= a", "solvers": {"z3": "unsat", "cvc5": "unsat"}}
```

With the default `z3` the report is unchanged. `discharge.json` from `fastc build` carries the same fields.

## Will V3 pass?

With `--output-format json`, the report ends with a `verdict` (since 1.3): whether a build at the level the command ran at would pass, and which obligations stop it.

```json
"verdict": {
  "level": "V3",
  "level_source": "argument",
  "passes": false,
  "allow_unknown": false,
  "allow_runtime_checks": false,
  "blocking": [
    {"id": "PO-40be07478c", "function": "transfer", "clause": "ensures", "goal": "result >= 0", "status": "disproved"},
    {"id": "PO-8999c5e7ed", "function": "transfer", "clause": "overflow", "goal": "balance - amount", "status": "runtime"}
  ],
  "rule": "At V3 every obligation other than a `requires` clause must be `proven` ..."
}
```

`level_source` is `argument` (`--level`), `fastc.toml [verification] default`, or `built-in default, no fastc.toml`. Below V3, `blocking` lists only obligations of functions marked `@verify(V3)`. With `--function`, the verdict covers that function's obligations only.

Since 1.6 (RFC 0014) `blocking` also lists safety checks (`clause` is `overflow`, `div_by_zero`, `bounds` or `shift`), calls into the standard library whose precondition is not proven, and V3 functions whose generated C still traps although no obligation says why (`{"function", "kind": "residual_trap", "traps", "reason"}`: a body the verifier does not model, or one that can reach its end without a `return`). With `allow_runtime_checks = true` those pass, and `runtime_checks_allowed` lists each of them in the same shape, so the leniency is visible wherever the verdict is read.

### What the verdict rests on

*Since 1.6, #183.* The `verdict` also lists its `assumptions`: every extern function a function reaches, its `unsafe` blocks, the obligations left to runtime checks, the callee `@ensures` its proofs assume but that are only checked at runtime, callees built at V0 or V1, `allow_unknown`, `allow_runtime_checks` and each safety check or residual trap it lets through at V3 (`allowed_runtime_check`, RFC 0014), and what each `@panics(never)` claim assumes. `trusted` names the components every verdict relies on (the compiler, the prelude, the C runtime, the C compiler, and Z3 when it proved something):

```json
"verdict": {
  "...": "...",
  "assumptions": [
    {"kind": "extern_call", "function": "pid", "subject": "getpid", "detail": "extern \"C\" fn getpid() -> i32"},
    {"kind": "unsafe_block", "function": "pid", "subject": "block 1", "detail": "reasoning about `unsafe` code is the author's job"},
    {"kind": "runtime_check", "function": "inc", "subject": "PO-2b2a896f3e", "detail": "ensures `result > x`: disproved, checked at runtime"}
  ],
  "trusted": [{"component": "compiler", "detail": "..."}, {"component": "solver", "detail": "..."}]
}
```

The text report ends with the same list (`Assumptions (3): 1 extern_call, 1 unsafe_block, 1 runtime_check`, then one line each). "V3 passed" means "V3 passed, assuming these". The kinds, the per-package document and a CI baseline check are in [`fastc assumptions`](assumptions.md).

### Proof bundles

*Since 1.6, #184.* `--bundle DIR` writes every SMT query the verdict used (as sent to Z3, or as read from the proof cache), its answer, the solver's identity and resource limit, the report and a hashed manifest to `DIR`. `fastc recheck DIR` re-runs them from scratch, without the sources or any cache, and fails on an answer that differs. See [Proof bundles and recheck](recheck.md).

### Proving module by module

*Since 1.6, RFC 0015 phase 2, #231.* In a project, `fastc prove` records, for each module file, the obligations of its functions with their statuses (and what the other passes read of its bodies), next to the records of [`fastc check`](compile.md#checking-module-by-module). The next proof reads every module file whose text, and whose dependencies' signatures and contracts, are unchanged with its function bodies left out, and takes its obligations from the record: it is neither type-checked, nor lowered, nor proven again. A body edit re-proves one module; a contract edit, the modules that call into it. Whether a caller may assume a callee's `@ensures` depends on the callee's body (it must not assign its parameters, #87): when an edit changes that for a function another module calls, that module's record no longer holds, and the proof runs again without records. A proof at V3, or of a program with a `@verify(V3)` or `@panics(never)` function or an `@example`, is proven whole, since it reads the generated C (RFC 0014's residual traps, #179, #180); the function-level records still apply.

Unchanged functions in a module that is proven again are not rebuilt either: the function-level proof cache now also stores each function's obligations, keyed by where its expressions are as well, so a moved or reformatted function is re-proven from its statuses rather than reported at stale positions.

The report is byte-for-byte the one a proof without caches gives. `--timing` (as for `fastc check`) lists each module as a `prove(<module>)` entry that hit or missed. At 100K lines a proof after a body edit takes about 1 to 2 s on a loaded machine instead of 5 to 12 s (see [benchmarks/scale/RESULTS.md](https://github.com/fastc-lang/fastC/blob/main/benchmarks/scale/RESULTS.md)).

The same report is available to agents through the MCP `prove` tool ([MCP server](mcp.md)), which takes the same `level`.

For agents, the [fastC Agent Skill](https://github.com/fastc-lang/fastC/blob/main/skills/fastc/SKILL.md) packages this loop: run `fastc prove --output-format json`, read each counterexample and suggestion, fix the code or add the `@requires`, and never weaken a contract without asking.

## What this run guarantees

*Since 1.6.* The text report ends with a short summary of what the verdict gives you, derived from it: the level and whether the code meets V3, how many goals are proven, which `@requires` are proven at every call site, which checks proofs removed from the C (they can't fire) and which stay (each aborts the program if it fails), `@panics(never)` and `@example` results, how many assumptions the verdict rests on, and what no proof covers:

```text
What this run guarantees (V2, does not meet V3):
  - Contracts: 4 of 4 goals proven; a proven @ensures holds on every return, so callers may rely on it.
  - @requires proven at every call site: 2 (no caller passes bad input, entry check removed for this run; header builds keep it).
  - Removed from the C as proven (can't fire): 2 contract, 3 safety.
  - Runtime checks left: 1 safety; each aborts the program if it fails.
  - @panics(never): 1 proven trap-free for inputs meeting @requires, 0 not.
  - @example: 1 entailed by the contract (it pins that result down), 0 not.
  - Rests on 2 assumption(s) (listed above) and the trusted base.
  - Never covered: termination, allocation failure, stack depth, FFI and unsafe code, the trusted base, whether the contract says what you meant.
  See https://docs.fastc-lang.com/language/what-proofs-guarantee/
```

`--output-format json` (and the MCP `prove` tool) has the same facts as a top-level `guarantees` object, schema `fastc.guarantees.v1`; its fields are listed in [What proofs guarantee](../language/what-proofs-guarantee.md#the-tools-say-it-too). When you report a result, report these outcomes and the assumptions, not "verified".

## Verification levels

A verification level says how much of the contract surface has to be proven; [What proofs guarantee](../language/what-proofs-guarantee.md) says what each level gives you. `fastc compile`, `fastc build` and `fastc prove` all take `--level`; a project sets its levels in the [`[verification]` table](project.md#verification-section) of `fastc.toml`.

| Level | Runtime contract checks | Static discharge | Fails when |
|---|---|---|---|
| `V0` | None: contracts are not checked at all | Not used | Never. Only types and capabilities are checked |
| `V1` | Every clause, even a proven one | Runs and reports, never removes a check | Never |
| `V2` (default) | Kept unless proven | Syntactic tier, plus Z3 when installed | Never |
| `V3` | None left: everything is proven | Syntactic tier and Z3 | Any obligation or safety check is not proven |

At V3, every `@ensures` and every call-site obligation must be `proven`, and since 1.6 so must every safety check, so that no runtime trap is left in V3 code (see below). A `@requires` clause does not have to be: it is the function's interface, its check stays at function entry, and the call-site obligations prove that callers satisfy it. Since 1.3, at V2 and V3, the entry check goes when every call in the program proves the clause and the function can't be entered any other way (it isn't `main`, isn't used as a value, and no C header is emitted); `fastc prove` then prints `proven at every call site (entry check removed)`.

### Safety checks

Since 1.3, at V2 and V3 with static discharge on, the verifier also tries to prove each signed overflow, division-by-zero (and `MIN / -1`) and bounds check the C performs on an operation it models (and, since 1.4, each shift check), and a proven one is left out of the C. These are not contract obligations: `fastc prove` prints only their totals (`N safety checks (overflow, division, bounds, shifts): R removed as proven, K kept`), and `--output-format json` lists each under `checks`, with its `kind` (`overflow`, `div_by_zero`, `bounds` or, since 1.4, `shift`), `status`, `tier` and `check_removed`. At V2 a check that may fire simply stays.

**At V3 a kept check fails the build** (since 1.6, RFC 0014). Before 1.6 it didn't, so V3 proved partial correctness only: `@ensures(result < len)` on a body that computes `i % len` was proven, because a run with `len == 0` traps before it returns, and the build passed with the division check left in. Now that check is reported like any unproven obligation, with the inputs that make it fire (`div_by_zero `i % len`: runtime (it may fire ... (for example len=0))`), and the fix is a `@requires` or a guard that excludes them. The same holds for a call into the standard library whose precondition (`vec::get`'s index bound, say) is left to the library's entry check, and for a V3 function whose generated C still traps although no obligation describes it: a body the verifier does not model (see [docs/vir.md](https://github.com/fastc-lang/fastC/blob/main/docs/vir.md)) or one that can fall off its end. What V3 still assumes rather than proves is listed in THREAT_MODEL.md: foreign (`extern`) functions, allocation, stack depth and termination.

`allow_runtime_checks = true` under `[verification]` restores the pre-1.6 rule: such checks pass and stay in the C, and the verdict lists each under `runtime_checks_allowed`. Like `allow_unknown`, it is one of the settings approved with the specs (`fastc spec approve`), so setting it is visible in review. An `unknown` obligation (the solver ran out of budget) fails V3 unless `allow_unknown = true` is set in `[verification]`. Then it passes and keeps its runtime check.

`fastc prove` runs at `--level`, else at the project's `[verification] default`, else at V2. `fastc build` runs at `default`, or at `release` with `--release`, and `--level` overrides both. `default` is V2. **Since 2.0 (unreleased, [#50](https://github.com/fastc-lang/fastC/issues/50)), `release` is V3:** `fastc build --release` and `fastc run --release` fail unless every contract obligation and every safety check is proven (no runtime trap left, RFC 0014). To opt out, set `release = "V2"` (unproven checks stay in as runtime checks) or keep V3 with `allow_runtime_checks = true` (contracts proven, unproven safety checks kept and listed in the verdict); `--level V2` overrides it for one build. A loop is modelled too (#23, #94): the interval tier bounds its counters, and relations across iterations need `@invariant`s. `fastc compile` runs at `--level`, else at V2.

When `z3` is not on `PATH`:

- at **V3**, the build fails with an error telling you to install z3. Since 1.6, this applies even when all obligations pass syntactically. Since 2.0 that includes every `fastc build --release` at the default `release = "V3"`: install z3, or opt out with `release = "V2"` (or `--level V2` for one build).
- at **V2**, the build prints one warning line and keeps runtime checks for what the syntactic tier could not prove.

A failing V3 build lists each unproven obligation with its ID, function, goal, status, and a counterexample or suggested fix:

```text
$ fastc build --release        # [verification] release is "V3" by default since 2.0
Compiling: src/main.fc (verification V3)
  × Verification error: not proven at V3: PO-40be07478c fn `transfer` ensures
  │ `result >= 0`: disproved (counterexample amount=1 balance=0 result=-1)
   ╭─[3:10]
 3 │ @ensures(result >= 0)
   ·          ─────┬─────
   ·               ╰── here
   ╰────
  help: add `@requires(amount <= balance)` to `transfer`; Z3 confirmed it
        makes the goal hold
```

A release build at the manifest's level ends with how many checks remain and the way forward:

```text
  × Verification error: this release build needs V3: 1 check remains unproven
  │ (fastc.toml [verification] release, "V3" by default since 2.0)
  help: run `fastc fix --v3` to see the annotations it can prove (`--write`
        adds them; it never weakens a contract), then fix what remains (see
        "Getting to V3" in the docs). To opt out, set `[verification] release
        = "V2"` in fastc.toml (unproven checks stay in as runtime checks), or
        `allow_runtime_checks = true` (contracts proven, unproven safety
        checks kept and listed in the verdict); `--level V2` overrides it for
        one build
```

Add the suggested `@requires` and the release build passes, and the proven postcondition's runtime check is removed.

### Per function: `@verify`

`@verify(V3)` raises one function's level above the build's:

```fastc
@verify(V3)
@requires(amount >= 0)
@requires(amount <= balance)
@ensures(result >= 0)
fn transfer(balance: i64, amount: i64) -> i64 {
    return balance - amount;
}
```

That function's obligations, including the call sites inside it, must be proven even in a V2 build. `@verify` can only raise a level: `@verify(V1)` in a V3 build has no effect. Any compilation that contains a V3 function runs the Z3 tier.

### `--strict` is not a verification level

`--strict` turns Power-of-10 warnings into errors. It does not change how contracts are checked or proven. Use `--level V3` to require proofs. The two are independent and can be combined.
