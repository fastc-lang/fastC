# RFC: Refinement types, `@assert`, loop invariants and ghost code

- Author(s): fastC maintainers
- Discussion: [#22](https://github.com/fastc-lang/fastC/issues/22), [#23](https://github.com/fastc-lang/fastC/issues/23)
- Status: draft (implemented behind no flag on the `feat/refinements-invariants` branch for review)

## Summary

Four additions to the specification language, all checked the way contracts are (proven, or a runtime check that aborts):

1. **Type aliases**, plain or refined: `type Count = i32;` and `type Port = u16 where self > 0;`. A value flowing into a refined type is an obligation at that point. Reading a refined parameter, local or call result gives the verifier an assumption.
2. **`@assert(e);`**: an obligation at a program point.
3. **`@invariant(e)`** on `while` and `for`: the loop is modelled by the standard invariant rule, so code with loops can be verified. A loop without invariants stays unmodelled, as today.
4. **`ghost let x: T = e;`**: a verification-only local, erased from the C.

No dependent types and no proof scripts: a refinement is a predicate over one value, every obligation goes through the existing tiers (syntactic, interval, Z3), and whatever is not proven keeps a runtime check.

## Motivation

`@requires(b != 0)` on every function that divides by `b` repeats the same fact, and every caller re-proves it. A refined type states it once and carries it: `fn div(a: i64, b: NonZero) -> i64 { return a / b; }` needs no zero check at all, because every `NonZero` was checked or proven where it was made. A function returning `Port` promises its callers a non-zero value without an `@ensures` they would have to read.

Loops are the main reason `@ensures` clauses stay runtime checks today (THREAT_MODEL known hole 3). The textbook remedy is a loop invariant. `@assert` and ghost variables are the two small tools that make invariants practical: an assertion to check an intermediate fact, and a ghost copy of an entry value to state "the loop only grows `total`".

## Design

### Syntax

```
type Name = Type;                       // plain alias
type Name = Type where pred;            // refined alias; pred is over `self`

@assert(cond);                          // statement

@invariant(cond)                        // one or more, right before the loop
@invariant(cond)
while (c) { ... }                       // or for (init; c; step) { ... }

ghost let name: Type = init;            // statement
```

`type`, `where` and `ghost` are contextual keywords: `type` only at item position followed by `Name =`, `where` only after an alias's type, `ghost` only before `let`. Existing programs that use these words as names keep compiling. `@assert` and `@invariant` are new attribute tokens.

The formatter prints aliases grouped like `const`s, each `@invariant` on its own line above its loop, and the rest verbatim.

### Aliases

Aliases are transparent: `crate::refine::prepare` replaces uses of an alias by its base type before reference resolution. An alias may name another alias; a chain of refined aliases conjoins their predicates (`type Small = Port where self < 100;` is `self > 0 && self < 100`). Cycles are rejected.

**Module amendment (#323).** Alias names must be unique within their module, including against structs, enums, opaque types and traits. When a name occurs in more than one module, expansion uses the resolver's declarations and imports to identify the binding. Each alias chain resolves in its declaration scope. The legacy bare spelling remains available for globally unique aliases.

A refined alias must refine an integer or `bool` type. Its predicate is a contract expression over `self` and constants: no calls, typechecked like `@requires` (literals take the type of the operand they meet), with its own type-table entry (`type#Name`).

### Where a refined type may appear

To keep the invariant "every value of a refined type satisfies its predicate" closed, a refined alias may only be the type of:

- a function parameter or return value (non-generic functions),
- a local variable (`let`, a `for` initializer),
- a field of a non-generic struct.

It is rejected inside another type (`ref(Port)`, `opt(Port)`, `arr(Port, 4)`, `fn(Port) -> i32`), in `cast`, in a `const`, an `extern` signature, a trait method or a generic function. A refined local or field can't be borrowed mutably (`addrm`). A ghost variable can't be refined.

### Flows (obligations)

Each of these is a *flow point*, reported as a `refinement` obligation with a stable ID, and checked at runtime unless proven:

| Flow | Example | Checked |
|---|---|---|
| `let` / `for` init | `let p: Port = x;` | before the binding |
| assignment to a refined local or parameter | `p = x;` | before the store |
| `return` from a function with a refined return type | `return x;` | before `@ensures` and `defer`s |
| struct literal field | `Conn { port: x }` | when the field is evaluated |
| assignment to a refined field | `c.port = x;` | before the store |
| argument for a refined parameter of a direct call | `div(a, x)` | at the call, after all arguments are evaluated left to right |

The check captures the value in a temporary, tests the predicate with checked arithmetic (even inside `unsafe`) and on failure calls `fc_contract_fail("PO-...: refinement Port (self > 0) violated by `x` in f")`.

A function with refined parameters relies on its callers' checks. When it can be entered any other way it also checks them on entry: when its name is used as a value (a function pointer), when it is `main`, or when a C header is emitted (`--emit-header`: C code may call it). To keep "direct call" unambiguous, a function that calls a refined-parameter function by name cannot also declare a local of that name.

Refinement checks are emitted **at every verification level, V0 included**, because other functions' proofs rely on them. At V2 and V3 a proven flow loses its check; at V0 and V1 none is removed.

### Assumptions

Because every flow is checked or proven, the verifier assumes the predicate of a refined parameter on entry, of a refined local after every assignment and at a loop head, and of the result of a direct call to a function with a refined return type. Struct fields are not modelled, so nothing is assumed about them. A division whose divisor is a refined variable whose predicate rules out zero (syntactically: `self != 0`, `self > 0`, `self >= 1`, ...) has no zero check; this needs no solver, so the C does not depend on Z3. `MIN / -1` is unaffected: it is still undefined and must be proven not to happen wherever VIR models the division. (Since 1.3, #149, signed `MIN / -1` traps instead, and such a division keeps that check.)

### `@assert`

`@assert(e)` is an obligation (`assert`) at its statement, and a fact for every goal after it: its check traps if it fails, or it is proven. The condition is a contract expression over parameters, locals, ghost variables and constants. It is checked at runtime at V1-V3 unless proven, and not at V0 (like a contract).

### Loop invariants

Each `@invariant(I)` gives two obligations: `invariant_entry` (holds when the loop is entered) and `invariant_preserved` (an iteration starting from a state satisfying every invariant and the condition re-establishes `I`, through `continue` too). The C checks each invariant at the head of every iteration, before the condition, unless both of its obligations are proven (at V1-V3; not at V0).

In VIR a loop with invariants is `havoc(vars the loop changes); assume refinements of refined vars; assume invariants; if c { body; step } else { exit }`, with `break` leading to the code after the loop. In weakest-precondition form, for a goal `Q` after the loop:

```text
wp(loop, Q) = ∀ havoc. I → U(c) ∧ (T(c) → (c → wp(body; step, true)) ∧ (¬c → Q))
```

and for the preservation goal of `I_k`, the end of an iteration (and `continue`) must give `U ∧ T ∧ I_k`. A loop without invariants is not modelled, so a function containing one stays unmodelled (its `@ensures` inconclusive), exactly as before. A model of a VC that went through a loop is only a state the invariants allow, not necessarily a reachable one, so it is reported as inconclusive (`runtime`), never as `disproved`. Termination is not proven: every proof is about partial correctness, as before.

### Ghost code

`ghost let x: T = e;` binds a verification-only integer or `bool`. Only `@assert`, `@invariant` and other ghost initializers may read it; it can't be assigned; its initializer may only use literals, variables, operators and casts. Lowering erases ghost code unless a runtime check that stays in reads a ghost variable (then the function's ghost code is kept, with checked arithmetic, so the check means what it says). Because ghost code may be erased, VIR assumes nothing about it: a goal after `ghost let x = e` is proven only if `e` can't trap or be undefined.

### Reports, levels and caching

- `discharge.json` and `fastc prove` gain the clause kinds `assert`, `invariant_entry`, `invariant_preserved` and `refinement`. `runtime_check` is `true` for a refinement flow at V0, and for an invariant unless both of its obligations are proven.
- **V3:** every new obligation must be proven (only `@requires` stays exempt), so calling `div` with a literal zero fails a V3 build.
- **Suggestions:** a disproved `@assert` or refinement flow whose condition can be stated over the parameters gets a `@requires` suggestion that Z3 confirmed proves it and is satisfiable with the existing preconditions.
- **Proof cache:** the function-level cache key includes the refinements the function depends on (its own signature and flows, its callees' signatures, each alias's base type and predicate text) and the value of every literal constant (VIR now reads constants by value).
- **`fastc diff`:** a new finding, `refinement-weakened`, when an alias's new predicate does not imply its old one (Z3, with a counterexample), or syntactically when a conjunct is gone, the refinement is removed or the base type changes.

### Constants in proofs

VIR now reads integer and `bool` constants whose initializer is a literal, so `where self < MAX`, `@invariant(i <= N)` and contracts over constants can be proven. Before, any clause mentioning a constant was unmodelled.

## Verification and soundness

Nothing unproven loses a check:

- every flow point has an obligation and a runtime check; only a proven obligation at V2/V3 removes the check, matched by function, kind and source span, and only if exactly one obligation has that key;
- invariants lose their single check only when both entry and preservation are proven;
- ghost code is erased only when no kept check reads it, and VIR never assumes anything about it;
- a refined parameter is assumed only because every way into the function is checked: direct calls at the call site, everything else on entry. C code calling a fastC function compiled without `--emit-header` is outside the guarantee, like any FFI;
- an assertion or invariant that VIR cannot lower is simply not assumed (weaker), and its own obligation is not proven;
- the predicate evaluated at runtime is the same AST the verifier lowers, with checked arithmetic.

Tests: near misses for every proof form (an invariant not preserved; one not established on entry; a refinement violated on one path; a failing assert; a loop without invariants), runtime traps for unproven points, and a seeded differential test that compiles generated programs at V1 (every check kept) and runs them on boundary and random inputs: no proven point may fail, and every counterexample outside a loop must reproduce.

## Fit with DIRECTION.md

- *Soundness over completeness*: everything above errs towards keeping a check; refinements are only assumed where every flow is checked.
- *Readable signatures*: a refined parameter or return type states its range in the signature.
- *Not a theorem prover*: no dependent types (a predicate is over one value of a base type), no proof scripts (invariants are assertions, discharged automatically or checked at runtime).
- *Cheap feedback*: the interval tier handles flows of constants and simple ranges without Z3; the division-check removal is syntactic.

## Compatibility

Additive, for the next minor ([VERSIONING.md](../../VERSIONING.md)). `type`, `where` and `ghost` are contextual, so no existing identifier breaks. `discharge.json` gains new `clause` values; consumers that switch on `clause` must accept them. Programs that use constants in contracts may see more clauses proven (and their checks removed at V2) than with 1.1.

## Cost

One AST walk in `refine::prepare` (skipped when a file has no aliases, asserts, invariants or ghost code), a few map lookups in lowering, and one VC per new obligation. The tree-sitter grammar needs `type_alias_item` (`type` NAME `=` type (`where` expression)? `;`), `assert_statement`, an `invariant_clause` list before `while_statement`/`for_statement`, and `ghost_let_statement`; that is out of scope for this change.

## Alternatives

- **Treat a refined parameter as an implicit `@requires`** (always checked on entry). Simpler, but never zero-cost: the issue asks for no runtime cost once proven.
- **Nominal refined types** (a `Port` is not a `u16`). Safer against accidental mixing, but every use of a base-type operation would need a cast; transparency plus flow checks gives the same guarantee.
- **Refinements on any type position** (`opt(Port)`, `ref(Port)`). Writes through pointers, casts and FFI would need checks everywhere; deferred until there is a demand and a design for them.
- **Invariants as runtime-only assertions.** Would not help the verifier model loops.

## Unresolved questions

- Bounded quantifiers ([#89](https://github.com/fastc-lang/fastC/issues/89)) would let invariants and refinements talk about arrays (`forall i in 0..n, at(a, i) >= 0`); this design leaves room for them (an invariant is any contract expression) but does not add them.
- Should `where` predicates be allowed to mention other refined aliases' predicates by name?
- Should a function used only through a pointer inside the same program be able to skip its entry check (whole-program reasoning about function-pointer targets)?
