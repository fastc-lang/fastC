# VIR: the verification IR

VIR is a small, typed, loop-free IR that fastC builds only to verify
contracts. The C backend never sees it. It keeps lowering from the AST, so
VIR can't change the code a program compiles to. It can only change which
contract checks a proof lets the compiler remove (V2) or which builds V3
accepts.

The code lives in `crates/fastc/src/vir/`:

- `mod.rs` defines the IR.
- `lower.rs` builds VIR from the typed AST and refuses anything it can't
  model exactly.
- `vc.rs` generates weakest-precondition verification conditions.

`discharge/bv.rs` encodes VIR expressions as `QF_BV` bitvector terms for Z3.

## Pipeline

1. **Typecheck** records every expression's type in a side table, keyed by
   function, span and expression kind (`typecheck::TypeTable`, #19).
   Contract clauses are typechecked too.
2. **Lower** each function to VIR. A function has parameters, `result`,
   `@requires` and `@ensures` (each lowered on its own), and a body. If
   any part can't be lowered, it carries the reason instead.
3. **Generate a VC** per obligation: each `@requires` (is it true for every
   input?), each `@ensures` (does every `return` satisfy it?), and each
   call site (does the caller satisfy the callee's `@requires` there?).
4. **Ask Z3** whether the VC can be false. `unsat` means proven. `sat`
   comes with a counterexample, which is a real execution unless the VC
   left some state unconstrained (see *Inconclusive* below).

## The IR

```text
Ty    ::= bool | iN | uN                      N ∈ {8, 16, 32, 64}
Expr  ::= true | false | k : Ty               (k fits Ty)
        | x                                    (a parameter, local or `result`)
        | !e | -e | e1 op e2                   op ∈ { + - * / % }
        | e1 cmp e2                            cmp ∈ { == != < <= > >= }
        | e1 && e2 | e1 || e2                  (short-circuit)
        | cast(Ty, e)
Stmt  ::= x := e                               (`let` or assignment to a local)
        | d := callee(a1, ..., an)            (d optional; ai may be opaque)
        | eval e                               (`discard(e)`)
        | if e { Stmt* } else { Stmt* }
        | return e?
        | assume e                             (a `@requires`, checked on entry)
```

Every variable has a unique name. Locals are renamed apart, parameters
keep their names, and `result` is its own symbol.

## Semantics

### Widths

Integers are fixed-width bitvectors of their declared type. `usize` and
`isize` are not modelled: they are 32-bit on wasm32 and 64-bit elsewhere,
and a proof must hold on every target. Pointers, floats, structs, slices,
`opt` and `res` aren't modelled either. A variable of such a type is
*opaque*: it can't appear in a modelled expression, and it never affects
modelled state.

Integer literals take the type the typechecker recorded. In a body that is
`i32`. In a contract a literal takes the type of the operand it meets
(`balance >= 0` for an `i64` `balance`), and must fit that type.

### Trap, wrap, or undefined

Each operation is one of three kinds, matching the C that fastC emits:

| Operation | Behaviour on overflow / bad operand | VC treatment |
|---|---|---|
| signed `+ - *` (all widths) | **traps** (`__builtin_*_overflow` check) | trap-freedom is assumed for code that ran; required for a goal |
| `/` `%` by zero (32/64-bit) | **traps** (zero check) | as above |
| unsigned `+ - *` (32/64-bit) | **wraps** mod 2^N | bitvector arithmetic, no side condition |
| signed `MIN / -1`, `MIN % -1` | **undefined** in C, not trapped | must be proven not to happen, everywhere |
| signed `-x` at `MIN` (32/64-bit) | **traps** since v1.0 (#40), outside `unsafe`; a negated literal is not checked | treated as undefined: must be proven not to happen, everywhere (conservative: costs proofs, never soundness) |
| `u8` / `u16` `+ - *`, any 8/16-bit `-x`, `/`, `%` | computed in C `int`, not at the narrow width | **not modelled** |
| narrowing cast to a signed type | implementation-defined | **not modelled** |
| cast to an unsigned type | mod 2^N | `extract` / extension |
| widening cast | exact | sign or zero extension, by source signedness |

Trap facts are conditions under which an expression doesn't trap.
Definedness facts are conditions under which it isn't undefined. An
operation runs only after its operands, so its definedness fact applies
only when its operands didn't trap. `(MAX + 1) % y` is never undefined,
because the addition always traps first.

C evaluates the right side of `&&` and `||` only when the left side
doesn't decide the result. Before v1.0, lowering hoisted the right side's
overflow and division checks in front of the `if` that implements the
short circuit, so they ran either way; since v1.0 (#56) they run only
when the right side does. VIR stays correct under both behaviours:

- trap facts it *assumes* are guarded by the left side's value;
- trap facts a goal must *meet*, and all definedness facts, are unguarded.
  With v1.0's lowering these could be guarded too; keeping them unguarded
  is conservative (it can cost a proof, never make one wrong).

Lowering to C picks the type of an overflow check from the left operand
(`Lower::infer_expr_type`), where an integer literal is `i32`. VIR refuses
arithmetic where that type differs from the typechecker's type. That
can't happen in a body, which the typechecker already constrains. In a
contract the typechecker rejects it (`0 - result` for an `i64` `result`
is an error), so a trap is never assumed that the C doesn't perform.

### Weakest preconditions

`T(e)` means `e` doesn't trap, and `U(e)` means `e` is defined. For a goal
`G` at a program point:

```text
wp(x := e, Q)          = U(e) ∧ (T(e) → Q[x := e])
wp(assume e, Q)        = U(e) ∧ (T(e) ∧ e → Q)
wp(eval e, Q)          = U(e) ∧ (T(e) → Q)
wp(if c S1 S2, Q)      = U(c) ∧ (T(c) → (c → wp(S1, Q)) ∧ (¬c → wp(S2, Q)))
wp(d := f(a..), Q)     = U(a..) ∧ (T(a..) → Q[d := fresh])
wp(S1; S2, Q)          = wp(S1, wp(S2, Q))
```

The goal itself is required with its own side facts: `U(G) ∧ T(G) ∧ G`.
Removing a clause's runtime check removes that check's overflow traps
too, so a goal that could trap is not proven.

- **`@ensures`.** `wp(return e, _) = U(e) ∧ (T(e) → (result = e → G))`.
  `return` ignores its continuation, so each return path is checked
  separately and branch conditions are assumptions. The clause reads the
  parameters' *current* values at the `return`, as the runtime check
  does. Falling off the end of a function that returns a value is not a
  valid execution. A void function falling off the end must also satisfy
  the clause, so a proof covers every exit.
- **`@requires` obligation.** Is the clause true for every input? No
  assumptions. A proof removes the entry check.
- **Call site.** At the call: the callee's `@requires`, with its
  parameters bound to the arguments. `return` before the call gives
  `true`, since that path never reaches the call.

Substitution is SMT `let`, so straight-line code gives a VC linear in its
size. Each `if` duplicates its continuation; VCs over 1 MiB are refused.

### Assumptions

- On entry, every `@requires` VIR can lower holds, and didn't trap. The
  entry check guarantees this at V1 and above. A clause VIR can't lower is
  simply not assumed.
- Code that ran didn't trap (see the table above).
- **Not assumed:** a callee's `@ensures`. A call's result is any value of
  its type. A call can't change a modelled local, because a function that
  takes an address isn't modelled. It can trap or not return, which only
  removes paths.

### Inconclusive

When VIR doesn't model a body, an `@ensures` is still sent to Z3 with
`result` unconstrained. That still proves clauses that hold for any
result, like `result == result`. A model then shows only that *some*
value violates the clause, not that the function returns it, so it is
reported as a runtime check, never "disproved". If such a body also
changes or shadows a parameter, the clause's parameters are unconstrained
too, and no `@requires` is assumed.

A call site in a caller VIR doesn't model falls back to the caller's
`@requires` alone. This needs the caller never to assign or shadow a
parameter, and the call not to sit in an `unsafe` block, where arithmetic
is unchecked. Otherwise the obligation isn't encoded.

## What is not modelled

A body is unmodelled, so its `@ensures` stay runtime checks (inconclusive,
never disproved), when it contains:

- loops (`while`, `for`). These need invariants (#23).
- `switch`, `if let`, `defer`, `unsafe` blocks, `break` / `continue`.
- a store through a pointer, field or index (`deref(p) = ..`,
  `at(a, i) = ..`).
- `addr` / `addrm` anywhere, since locals could alias.
- a name declared twice, or a `let` shadowing a parameter. Lowering to C
  types overflow checks through a flat name map, so reuse could change a
  check's type.
- a call on the right of `&&` / `||`, an indirect call, or a call
  argument of a modelled type that VIR can't lower.
- generic functions. They are verified per instantiation, after mono,
  where they currently have no type table entry and stay unmodelled.

An expression is unmodelled if it uses globals or constants, bitwise
operators, floats, or any of the integer cases the table above marks *not
modelled*.

## Interval tier

Before Z3, an interval analysis over VIR (`vir/interval.rs`, #21) tries
each obligation. It needs no solver, and runs whenever static discharge
is on.

It tracks each integer as a range of values and each bool as "may be
true / may be false", and runs the body forward once. A branch condition
of the form `x op e`, `!c`, `a && b` or `a || b` narrows the ranges on
each side of an `if`, and the two sides are joined afterwards. The rules
mirror the VC rules:

- code that ran didn't trap, so a signed result is clamped to its type;
- a goal must not trap;
- nothing may be undefined;
- the right side of `&&` / `||` is checked in the state before
  narrowing.

An obligation is proven when its goal is definitely true everywhere it
is checked. The analysis is not relational: `result >= a` after
`return a` goes to Z3.

Proofs report `"tier": "interval"`. `discharge.json` and `fastc prove`
show the tier distribution:
`"tiers": {"syntactic": .., "interval": .., "smt": ..}`.

## Suggestions

For a disproved `@ensures` on a modelled body, fastC runs the body
symbolically. That gives each `return` as path conditions plus a returned
expression, over the parameters' entry values. Each path contributes
`!c1 || ... || G[result := e]`. Paths are then dropped one at a time
while Z3 still confirms the rest proves the goal. The suggestion is
offered only if Z3 confirms it, and only if it is satisfiable together
with the existing `@requires`.
