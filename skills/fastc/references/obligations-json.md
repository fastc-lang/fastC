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

| Status | Meaning | What to do |
|---|---|---|
| `proven` | Holds on every execution; runtime check removed | Nothing |
| `runtime` | Not proven; checked at runtime. Normal for `@requires` and for `@ensures` on bodies with loops or other unmodelled code | Nothing required |
| `unknown` | Z3 ran out of budget | `fastc prove FILE --budget 2000`, or split the clause |
| `disproved` | Z3 found a counterexample | Fix code or add `@requires` (see SKILL.md) |

Exit codes: `fastc prove` exits 1 if anything is disproved, otherwise 0.
`fastc obligations` exits 0 unless compilation fails.
