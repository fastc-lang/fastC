# `fastc prove --output-format json` report

Same shape from `fastc prove`, `fastc obligations` and the MCP `prove` tool.

```json
{
  "proven": 2,
  "runtime": 2,
  "unknown": 0,
  "disproved": 1,
  "obligations": [
    {"id": "PO-333f10f161", "function": "transfer", "clause": "requires", "index": 0,
     "status": "runtime", "goal": "balance >= 0", "reason": "..."},
    {"id": "PO-40be07478c", "function": "transfer", "clause": "ensures", "index": 0,
     "status": "disproved", "goal": "result >= 0", "reason": "...",
     "suggestion": {"requires": "((balance - amount)) >= 0"},
     "counterexample": {"amount": 268697602, "balance": 0, "result": -268697602}},
    {"id": "PO-66d8070c4a", "function": "main::call0->transfer", "clause": "call_site",
     "index": 0, "status": "proven", "tier": "syntactic", "goal": "10 >= 0"}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Stable `PO-` + 10 hex digits from function, clause kind and clause text (plus an occurrence index when one function has several identical obligations). Unique within a report; survives unrelated edits and reordering. |
| `function` | Owning function. For `call_site`: `caller::callN->callee`. |
| `clause` | `requires`, `ensures` or `call_site`. |
| `status` | `proven`, `runtime`, `unknown` or `disproved`. |
| `tier` | For `proven`: `syntactic`, `interval` (interval analysis, no solver) or `smt`. |
| `goal` | The clause as fastC source (for call sites, with arguments substituted). |
| `counterexample` | For `disproved`: parameter values (and `result`) that violate the goal. |
| `suggestion` | For a disproved `@ensures` on a modelled (loop-free) body: `{"requires": "<expr>"}`, checked by Z3 before it is offered. |
| `reason` | Human-readable explanation. |
| `runtime_check` | Whether the generated C still checks the clause. A `@requires` proven at every call site has `false` and `"proven_at_call_sites": true` (since 1.3). |
| `prelude_callee` | On a `call_site` into a standard-library (prelude) function: `true` (since 1.4). The prelude always checks its own `@requires` on entry. Since 1.6 (unreleased) such a call site blocks V3 like any other unless it is `proven` (before, only when `disproved`), unless the project sets `allow_runtime_checks = true`. |
| `assumes` | Callee `@ensures` clauses the proof may use (since 1.3), each with `holds_by` (`proof` or `runtime_check`). |
| `timed_out` | Only on an `unknown` that hit the wall-clock safety net (machine load), not the resource limit. |
| `unencoded_assumptions` | Since 1.6 (#386): on an obligation that is not `proven`, the function's `@requires` clauses the verifier can't encode (for example one reading a field of a struct passed by value), so the query was checked without them: `[{"clause": "requires", "index": 0, "goal": "p.x > 0", "reason": "..."}]`. A goal Z3 finds a model for while such a clause is left out is `unknown`, never `disproved`, with a `reason` starting `not disproved:`: the model may be an input the precondition excludes, so there is no `counterexample` or `suggestion`. It still blocks V3, even with `allow_unknown` or `allow_runtime_checks`. To have the clause assumed, restate it over what the verifier models (integer and bool parameters, `.len`, fields behind a `ref`). |
| `solvers` | Only with `--solver` other than `z3` (since 1.6): what each solver answered, e.g. `{"z3": "unsat", "cvc5": "unsat"}`. An `unknown` whose `reason` starts `solver disagreement` means Z3 and cvc5 gave opposite answers under `--solver cross-check`: the build fails at every level. Do not work around it; report it with the saved query the reason names. |
| `effort`, `expensive` | Since 1.6: the obligation needed more than the resource limit (`{"rlimit": N, "base": B}`), or is still `unknown` at the ceiling; `expensive` says what makes it cheaper. |

Since 1.3 the report also lists overflow, division-by-zero and bounds checks
(and since 1.4 shift checks, `kind: "shift"`)
under `checks` (with `kind`, `status` and `check_removed`) and counts them in
`safety_checks`. They are informational: never a failure, never `disproved`.

The report also has a top-level `verdict`: `{level, level_source, passes,
blocking: [{id, function, clause, goal, status}]}`. `passes` says whether
`fastc build` at that level (`--level`, else the project's) would pass
verification; `blocking` is what stops it. Run `fastc prove --level V3
--output-format json` to ask about V3.

Since 1.6 the verdict also has `assumptions`, each `{kind, function, subject,
detail, via?}` (`function` is `null` for a package-wide one), and `trusted`,
each `{component, detail}`. Kinds: `extern_call` (subject: the extern
function; `via: "indirect"` when reached through other functions),
`unsafe_block` (`block 1`, ...), `unsafe_fn`, `reaches_unsafe`,
`runtime_check` and `unchecked` (subject: an obligation ID),
`callee_runtime_check` (`callee@ensures[i]`), `callee_level_v0`,
`callee_level_v1`, `allow_unknown`, `dependency_level` and `panics_assumes`.
Report them with the verdict.

| Status | Meaning | What to do |
|---|---|---|
| `proven` | Holds on every execution; runtime check removed | Nothing |
| `runtime` | Not proven; checked at runtime. Normal for `@requires` and for `@ensures` on bodies with loops or other unmodelled code | Nothing required |
| `unknown` | Z3 spent its resource limit (the same on every run), or, with `"timed_out": true`, hit the wall-clock safety net on a busy machine | It was already retried at 16x the limit: follow its `expensive` hint (split the clause, add `@invariant` bounds); for `timed_out`, run it again |
| `unknown`, `reason` starting `not disproved:` | Z3 found a model, but a `@requires` the verifier can't encode was left out of the query (listed in `unencoded_assumptions`), so the model may break it | Do not act on the model. Restate that `@requires` over what the verifier models so it is assumed |
| `disproved` | Z3 found a counterexample | Fix code or add `@requires` (see SKILL.md) |

Since 1.5, a file with `@panics(never)` functions has a `panics` array:

```json
"panics": [
  {"function": "add", "status": "not_proven", "assumes": [],
   "blocking": [{"kind": "overflow", "id": "PO-1c27266380", "goal": "a + b",
                 "status": "runtime", "detail": "...", "counterexample": {"a": 1, "b": 2147483647}}]}
]
```

Each `blocking` site has a `kind` (a safety check `overflow` / `div_by_zero` /
`bounds` / `shift`, a contract check `ensures` / `assert` / `call_site` / ...,
or `callee`, `indirect_call`, `unmodelled_body`, `missing_return`,
`generated_c`), the obligation `id` when there is one, and a `counterexample`
when Z3 found one. `assumes` lists what the claim trusts (`allocation`,
`runtime: ...`, `ffi: ...`, `unsafe: ...`). A file with `@example`s has an
`examples` array of `{function, example, status, alternative?, reason?}`,
`status` one of `entailed`, `underdetermined`, `contradicted`,
`violates_requires`, `malformed`, `unknown`. Failing ones are also in
`verdict.panics_blocking` / `verdict.examples_blocking`. Since 1.6 a claim
that waits for an unfinished `@stub` function has `"status": "deferred"`
(its sites have `"status": "stub"`); it is in `verdict.panics_deferred` and
blocks nothing below V3, and at V3 `verdict.stubs_blocking` names the stubs.

Exit codes: `fastc prove` exits 1 if anything is disproved, if an obligation
at V3 is not proven, if a `@panics(never)` function is not proven, or if an
`@example` is not entailed; otherwise 0.
`fastc obligations` exits 0 unless compilation fails.
