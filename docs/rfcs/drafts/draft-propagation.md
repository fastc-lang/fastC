# RFC: Propagating failures with postfix `?`

- Discussion: [#332](https://github.com/fastc-lang/fastC/issues/332)
- Status: draft (2.1)

## Summary and motivation

One DOM binding in #332 spends five branches forwarding errors. Give each
forwarding site one spelling and one visible return edge. Keep [RFC 0001](../0001-res-inspection.md)
patterns for recovery.

## Design

```fastc
fn parse(s: slice(u8)) -> res(u32, u16) {
    let n = decode(s)?[wire_error];
    return ok(validate(n)?);
}

fn first(s: slice(u8)) -> opt(u8) {
    let i = find_start(s)?;
    return some(at(s, i));
}
```

Here `decode` returns `res(u32, u8)`, `wire_error` maps `u8` to
`u16`, `validate` returns `res(u32, u16)` and `find_start` returns
`opt(usize)`. The last example still needs a bounds proof or check.

- Evaluate the operand once. For `res(T,E)` yield the active `ok` payload
  or return `err(e)` from the nearest function or closure returning
  `res(U,E)`. For `opt(T)` yield the present payload or return `none(U)`
  from an `opt(U)` body. A void success is statement-only.
- `?[path]` calls one statically resolved, safe `fn(E) -> F` on the
  error edge only, then returns `err` in `res(U,F)`. No implicit
  conversions, family changes, capability injection or overloaded propagation.
  For a mapper requiring more arguments use an explicit branch.
- Parse in the left-to-right call/field postfix loop, tighter than unary
  and binary operators. A bracket immediately following the operator
  (ignoring trivia) belongs to it. Group `(f()?)` before a separate
  bracket suffix. Two question marks are two applications.
- In executable bodies sequence participating expressions in source order,
  including arguments, preserving conditional and short-circuit evaluation.
  Failure skips remaining operands. Reject in contracts, constants, ghost
  expressions and deferred actions where a return cannot occur.

## Reservations for 2.0

- #332 propagation — earmark postfix `?` including `?[path]` for error conversion. No new keywords, annotations or capabilities. Leave `try` available.
- Keep `?` out of identifiers and other competing operators. No valid production needs removal or migration. Preserve the `opt` and `res` constructor identities through #330.

## Verification and soundness

Elaborate before move checking and VIR into a hygienic temporary and
exhaustive tag split. For example, the first binding runs the equivalent of
`if let ok(n) = decode(s) { ... } else err(e) { return err(wire_error(e)); }`.
Use a continuation block so later statements occur once. Both exits follow
ordinary return rules for refinements, postconditions, defers and drops.
Move an owning operand once, transfer only the active field and clean up
already evaluated argument temporaries on failure. Reject extraction of
an owner through a borrow. Carry payload loans through both continuations,
including mapper results. Apply RFCs 0007 and 0016 to implicit returns,
pending arguments and mapper calls exactly as for explicit source.

In SMT use the same discriminant as `is_ok` or `is_some`. Guard mapper
preconditions by failure and later calls by success. An unmodelled payload
is fresh and type-correct. Never infer its bounds from the tag. Only assume
eligible callee clauses under the normal verification-level rules. V1 checks
contracts at runtime, V2 retains all unresolved checks, strict V3 rejects
unresolved obligations. The split itself is ordinary control flow at every
level. An early error must refute an unconditional `@ensures(is_ok(result))`
when reachable.

For #307 item 8, keep roots live through conversion and cleanup, reject a
returned handle tied to a closing scope. For #345 a task returns its own
failure. A parent can propagate a joined result only after required joins.

## Lowering, cost and diagnostics

On gcc, clang and MSVC emit C11 statements, a typed local, a tag test and
the existing return cleanup path. Never read an inactive union arm or rely
on argument order in C. Cost is one split per site without heap storage.
Keep mapper calls visible to review and capability reporting.

Use `E_TYPE` with both error types, the enclosing return span and a
`?[path]` hint. For mixed families suggest `if let`. Attribute stable
obligation IDs to the operator and edge (mapper call or early return),
with the original clause as related context. This lets agents repair the
specific failing path without reading generated temporaries.

## Compatibility and alternatives

Under [VERSIONING.md](../../../VERSIONING.md) only formerly invalid
expressions gain meaning. Existing evaluation and ABI stay fixed. A
conversion trait makes dependencies harder to audit. A general exception
mechanism adds unwinding where a local branch suffices.

## Staging and acceptance

1. Reserve the token shape, then add parsing, formatting and type checks.
   Round-trip chained calls and reject mixed families and wrong mapper arity.
2. Share the branch lowering across analysis and C. Compare handwritten
   and new forms on all three compilers. Count calls, defers and owner
   drops on first failure, second failure, success and a skipped RHS.
3. Check a proven success contract, a counterexample on early return and
   an unknown mapper precondition at V2 and strict V3. Snapshot source
   locations and reject a local borrow escaping in an error.
