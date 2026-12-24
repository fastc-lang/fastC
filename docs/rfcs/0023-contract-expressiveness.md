# RFC: Contract expressiveness: calls to pure functions in contracts, named predicates, and constants and predicates in spec files

- Author(s): fastC maintainers
- Discussion: [#324](https://github.com/fastc-lang/fastC/issues/324) (from rbrowse, [#307](https://github.com/fastc-lang/fastC/issues/307) item 3); interacts with termination ([#294](https://github.com/fastc-lang/fastC/issues/294), RFC 0018) and specs over runtime data ([#270](https://github.com/fastc-lang/fastC/issues/270), RFC 0017)
- Status: draft (implemented for 1.6 on the `feat/contract-expressiveness` branch for review)

## Summary

Three additions, all additive, that let a contract say a condition once and use it everywhere:

1. **Calls in specifications.** A `@requires`, `@ensures`, `@assert` or `@invariant` may call a *specification function*: a `@purity(pure)` function that returns a value, only reads its arguments, terminates, and calls only other specification functions. The runtime check calls it like any other expression; the verifier inlines its body, so a proof about a clause that calls `in_range(x, lo, hi)` is the same as a proof about the clause with the body written out.
2. **Named predicates**, `pred name(params) = e;`, in source files and spec files: a pure function returning `bool` whose body is one specification expression (quantifiers allowed).
3. **Constants and predicates in spec files**, so a spec file can name `MAX_CP` and `scalar(cp)` instead of restating them in every clause. They are expanded where they are used, approved like every other spec item, and a change to one is weighed by the specs it changes.

```fastc
pred in_range(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);
pred all_pos(s: slice(i32)) = forall(i in 0..s.len, at(s, i) > 0);

@purity(pure)
@requires(d != 0)
fn quot(x: i32, d: i32) -> i32 {
    if (x < 0) {
        return 0;
    }
    return x / d;
}

@requires(in_range(cp, 0, 1114111))
@ensures(in_range(result, 0, 1114111))
fn push(cp: u32) -> u32 { return cp; }

@requires(all_pos(s))
@requires(s.len > 0)
@ensures(result > 0)
fn first(s: slice(i32)) -> i32 { return at(s, 0); }

@requires(quot(x, 2) > 3)
@ensures(result > 7)
fn big(x: i32) -> i32 { return x; }
```

```text
// specs/text.fcs
const MAX_CP: u32 = 0x10FFFF;
pred in(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);
pred scalar(cp: u32) = (cp <= MAX_CP) && !in(cp, 0xD800, 0xDFFF);

@requires(scalar(cp))
@ensures(scalar(result))
spec fn keep(cp: u32) -> u32;
```

Opaque types in spec files, the third part of #307 item 3, are RFC 0017's (#287): this RFC adds nothing to them.

## Motivation

rbrowse's browser contracts restate the same sub-conditions many times (#307 item 3), because a contract could not call anything and a spec file could not declare a constant or a named condition. "A Unicode scalar value" appears as `(cp <= 1114111) && ((cp < 55296) || (cp > 57343))` in every text spec; the same five-line saturating ledger appears in five specs (#308). Restated conditions drift apart, are hard to review, and make a spec weaker by accident when one copy is edited. Every other verification language has a way to name a specification-level function: Dafny `function` and `predicate`, SPARK expression functions, Why3 `predicate`, Verus `spec fn`, Frama-C/ACSL `predicate` and `logic`. fastC needs the syntax before the 2.0 grammar freeze (#244).

## Design

### Specification functions

A call `f(a1, ..., an)` may appear in `@requires`, `@ensures`, `@assert`, `@invariant` and in the expression of a `pred` when `f`:

- is named directly (a function, or a `m::f` path; not a function pointer, a local, a parameter, a `match` binder or a method call, even when the local is named like a specification function);
- is `@purity(pure)` (a `pred` is), so its call allocates nothing and performs no I/O (`annotation_check`);
- is a free, non-generic, safe (`unsafe fn` is refused) fastC function that returns a value and is not a test; `extern` and prelude functions are not specification functions;
- only reads its arguments: no parameter is, or holds, an `mref`, a raw pointer, an `own` or a function pointer, and its body writes nothing but its own locals (`at(s, i) = v`, `deref(p) = v` and `x.f = v` are refused);
- terminates: no `while` or `for`, no `unsafe` block, and every function it calls, in its body or in its own clauses, is a specification function too, with no cycle among them (a function whose `@ensures` calls a function whose `@ensures` calls it back would recurse at runtime). A guaranteed tail call (`become f(args);`, RFC 0024) is a call like any other: to another specification function it is inlined like `return f(args);`, and to the function itself, or around a cycle, it is recursion and refused.

A body may use sum types (RFC 0011): `match`, `if let`, `is(e, E_V)` and variant constructors `E_V(..)`, which build a value and are not calls. The rules above see a `match`'s scrutinee and every arm. The verifier inlines a body that reads only tags (`is`, arms without binders or with `_`); a body that reads a payload through a binder reads a value VIR doesn't model, so it is not inlined, and a clause that calls it stays a runtime check.

Anything else is a compile error at the call (`fastc check` reports it), naming the rule: `@requires of 'f' calls 'g', which a specification can't call: it has a loop, and a specification must terminate`. A call in a refinement predicate (`where`) or a `ghost let` initializer is still refused.

Arguments follow the clause rules: an integer literal takes its parameter's type (`in_range(cp, 0, 1114111)` for `u32` parameters), and must fit it.

**Termination.** Without RFC 0018 merged, the only termination argument is the syntactic one above: a body without loops whose call graph is acyclic always returns or traps. When RFC 0018 lands, a function proven to terminate (`@terminates`, `@decreases`) may be allowed too; see *Unresolved questions*.

### Named predicates

```text
item      ::= ... | 'pub'? 'pred' IDENT '(' params ')' '=' expr ';'
spec_item ::= ... | 'pred' IDENT '(' params ')' '=' expr ';' | const_decl
```

`pred` is a contextual keyword: an identifier followed by a name and `(` at item position. It stays usable as a name everywhere else, so no program changes meaning. A predicate takes no annotations, cannot be generic and has no return type: it is a `bool`. Its expression is a specification, typed and resolved like a contract clause: it may use its parameters, constants, quantifiers (RFC 0012) and calls to specification functions, and an integer literal takes the type of the operand it meets.

In source, a predicate is a function: `pred p(x: u32) = e;` is `@purity(pure) fn p(x: u32) -> bool { return e; }`, callable from code too, with `e` checked as a specification (so a quantifier is allowed in it; the C evaluates one as a loop, as in a contract). `fastc fmt` prints it back as a `pred`; consecutive predicates may stay grouped without blank lines, like constants.

As a function, a predicate's body is code, and its C has the checks of its operations (a quantifier's index checks included). It gets one obligation of kind `assert` at its expression: the expression never traps (VIR's goal is `e == e`, whose side facts are exactly `e`'s). Once that is proven at V2 or V3, lowering emits the expression without its checks, so a predicate such as `all_pos` above leaves no trap in the C and passes V3 (RFC 0014); until then every check stays and the unproven obligation explains them.

### Constants and predicates in spec files

A spec file may now hold `const NAME: T = e;` (an integer or `bool` type; a value fastC computes from literals and the file's other constants, as for a source constant) and `pred` items, besides `spec fn` and `type`. Names are unique within the file. A spec file still imports nothing, so a spec still depends on nothing in `src/`.

They are expanded where a spec uses them, when the spec is bound to an implementation (`specfile::expand`): a constant becomes `(cast(T, value))`, so it keeps its type, and a predicate call becomes its expression with each parameter replaced by `(argument)`, after its quantifier variables are renamed apart so an argument never falls under one. The implementation's clauses are therefore ordinary expressions; nothing from a spec file becomes a function in the program. A predicate that reaches itself is an error, as is a predicate parameter of a refined type. Before expansion the file is type-checked as a whole (constants, predicates and spec fns together), so a predicate's arguments must have its parameters' types.

**Approval.** Constants and predicates are spec items: `specs.lock` records them (kinds `const` and `pred`, alongside `fn` and `type`), `fastc spec check` and `fastc build` report them, and `fastc spec list` lists them (Markdown section "Constants and predicates", JSON field `definitions`). Because they are expanded into specs, the gate weighs a change to one by the specs it changes: it compares every spec fn of the file, expanded with the approved and with the current definitions, and reports the change as `weakened` when any spec fn is weaker (an `@ensures` no longer implied, a `@requires` tightened), else `changed`.

### What the runtime check does

Nothing new: the clause is lowered to C as an expression, so `in_range(cp, 0, 1114111)` calls the function. A callee's own `@requires` are checked on its entry, and a function a specification calls never loses that entry check (RFC #87's removal skips it, since a call in a clause has no call-site obligation). A spec-file predicate has already been expanded, so its expression is checked in place.

## Verification and soundness

### Decision: inline the callee, not an uninterpreted function

The verifier models a call in a specification by **inlining the callee's body**. VIR gains three expression forms, used only for this (`docs/vir.md`):

```text
Expr ::= ... | let x = e1 in e2 | ite(c, e1, e2) | guard(c, e)
T(let x = e1 in e2) = T(e1) ∧ T(e2)[x := e1]
T(ite(c, a, b))     = T(c) ∧ (c → T(a)) ∧ (¬c → T(b))
T(guard(c, e))      = T(c) ∧ c ∧ T(e)               (traps unless c)
```

A call `f(a1, ..., an)` becomes `let p1 = a1 in ... let pn = an in guard(req1, ... guard(reqk, body))`: the arguments are evaluated first, in order, as the C does; each `@requires` of `f` is checked on entry (only when `f` runs at V1 or above: at V0 the C checks nothing, so nothing is assumed); then the body, with `let` for each assignment and `ite` for each branch (the rest of the body copied into both). A predicate's body is its expression. Every variable of the copy is renamed apart, so two calls never share one. Arguments VIR does not model must be variables, fields, addresses or literals, which can't trap.

We chose inlining over an uninterpreted function constrained by the callee's `@ensures` because:

- **It is exact, so it is sound without new assumptions.** The inlined term has the C's value and the C's traps. An uninterpreted `F(a)` with the callee's `@ensures` assumed is unsound in a goal whenever `f` could trap on `a`: the caller would prove `G(F(a))` for a value `F` never returns, and a callee whose `@ensures` is unsatisfiable at `a` (`result > x` at `x = MAX`) makes every goal vacuous. Making that sound needs a proof that `f` never traps under its `@requires` (V3, proven `@ensures`, proven termination) and an ordering between proofs that discharge does not have today.
- **It proves what users write.** `@requires(in_range(cp, 0, 0x10FFFF))` at a call site with `cp < 128` known is proven by inlining; with an uninterpreted function, only if `in_range` carried `@ensures(result == ((x >= lo) && (x <= hi)))`, which restates the body.
- **Every specification function can be inlined today.** Without loops or recursion a body is a finite tree of `let`s and branches (capped at 4000 nodes; a larger body, a parameter of a refined type, or a construct the inliner refuses leaves the clause unmodelled, so it stays a runtime check, with the reason in the report).

**A call in code** to a specification function stays an ordinary call, with its call-site obligation; after it returns, the caller assumes the result equals the inlined body over the arguments (the callee is a deterministic function of them). So `@ensures(result == utf8_len(cp))` on a function that returns `utf8_len(cp)` is proven.

When RFC 0018 lets a proven-terminating function with a loop or recursion into specifications, its body can't be inlined, and the uninterpreted-function form becomes necessary for those functions only, with the conditions above (V3, proven `@ensures`, proven termination). That is future work, not part of this RFC.

### Soundness argument

- **Values and traps.** The inlined term is built from the callee's own VIR lowering, which is exact for every construct it accepts (`docs/vir.md`). `let` evaluates the argument first, so its traps are never moved under a branch of the callee; `guard` traps where the callee's entry check traps; `ite` guards each branch's traps by the condition, like the right side of `&&`. In a goal the whole call must be trap-free, its callee's `@requires` included, as for a clause whose check is removed. In an assumption, a call that ran returned, so its `@requires` held and its body did not trap.
- **Entry checks.** The guard is assumed only where the C checks it: a callee at V1 or above, whose entry check is never removed (`discharge/entry.rs` skips every function a specification calls).
- **Termination.** Without loops and with an acyclic call graph through bodies and clauses, every call in a specification returns or traps, so a clause is never a non-terminating computation.
- **No effects.** A specification function writes nothing but its locals and takes no writable parameter, and its callees are specification functions, so evaluating a clause changes no state any proof tracks; `Ctx::pure_fns` keeps slice elements across it.
- **Proof cache.** A function's proof cache key includes the definition of every function inlined into its clauses, so editing a predicate re-proves its users (`fncache`, format v10).
- **Spec files.** Expansion is the definition of a spec-file predicate: the C and VIR see the same expanded clause. Quantifier variables are renamed before substitution, so an argument can't be captured.

Each rule is guarded by a planted fault (`src/fault.rs`, layer `spec-calls`) that a test kills: recursion or a loop allowed, the callee's `@requires` dropped or not a trap, a V0 callee's `@requires` assumed, arguments substituted instead of evaluated, a predicate change never a weakening, a captured quantifier variable, and a predicate's checks dropped without a proof. Adversarial cases 190 to 194 attack the boundary (a recursive "pure" function, a "pure" function with a loop, one that writes through a slice, a call that skips its callee's precondition, and a predicate weakened without approval).

## Fit with DIRECTION.md

Specs that say a condition once are smaller and easier for a person to review, which is the point of spec files (principle: "only the specifications need review"). Nothing is trusted that wasn't before: the verifier inlines, it does not assume. The Pancake backend (#234) keeps refusing a call in a contract clause, so the verified-compiler fragment is unchanged.

## Compatibility

Additive (1.6). `pred` is contextual, so every existing program means the same. `specs.lock` gains the kinds `const` and `pred`; an older fastC reading a lock that has them fails with "unknown kind", which is the intended behaviour for a spec it can't check. `fastc spec list --json` gains a `definitions` field. The proof cache format is bumped, so existing caches miss once.

## Cost

Inlining grows a query by the size of the callee for each call (bounded by the 4000-node cap and the 1 MiB VC limit). The checks are a linear pass over the call graph. The language grows by one contextual keyword and two spec-file items.

## Alternatives

- **Uninterpreted functions constrained by the callee's contract**: see the decision above; deferred to functions RFC 0018 proves terminating.
- **Macros** (textual expansion everywhere, as spec files do). In source a predicate is also useful in code (`if (scalar(cp))`), and a real function keeps one runtime evaluation of each argument.
- **`spec fn` bodies in spec files** instead of `pred`. A spec fn is a contract to implement, not a definition; mixing the two would blur what an implementation must provide.
- **Doing nothing.** Specs keep restating conditions, and a predicate edited in one place but not another weakens a spec silently.

## Unresolved questions

- Once RFC 0018 merges: allow `@terminates`-proven functions (loops, recursion with `@decreases`) as specification functions, modelled as uninterpreted functions with their `@ensures` only when they run at V3?
- Should prelude functions that meet the rules (`math::abs_i32`, `math::min_*`) be marked `@purity(pure)` so specifications can call them?
- Should `pred` accept `@requires` (a predicate defined only on part of its domain)?
