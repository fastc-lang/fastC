# RFC: Bounded quantifiers in contracts, `forall(i in lo..hi, p)` and `exists(i in lo..hi, p)`

- Author(s): fastC maintainers
- Discussion: [#89](https://github.com/fastc-lang/fastC/issues/89) (with [#23](https://github.com/fastc-lang/fastC/issues/23), loop invariants, and [#71](https://github.com/fastc-lang/fastC/issues/71), `vec::sort`)
- Status: draft (implemented for 1.6 on the `feat/bounded-quantifiers` branch for review)

## Summary

A contract clause, `@assert` or `@invariant` can state a property of every integer in a half-open range, or of some integer in it:

```fastc
@ensures(forall(k in 0..s.len, at(s, k) == v))
fn fill(s: slice(u8), v: u8) -> void {
    let i: usize = cast(usize, 0);
    @invariant(i <= s.len)
    @invariant(forall(k in 0..i, at(s, k) == v))
    while (i < s.len) {
        at(s, i) = v;
        i = i + cast(usize, 1);
    }
    return;
}

@ensures(result == exists(k in 0..s.len, at(s, k) == x))
fn contains(s: slice(u8), x: u8) -> bool {
    let i: usize = cast(usize, 0);
    @invariant(i <= s.len)
    @invariant(forall(k in 0..i, at(s, k) != x))
    while (i < s.len) {
        if (at(s, i) == x) {
            return true;
        }
        i = i + cast(usize, 1);
    }
    return false;
}
```

At runtime a quantifier is a loop over the range. To prove one, the verifier now models a slice's elements (an SMT array) besides its length, and encodes quantifiers so that the usual array algorithms (fill, linear search, a sortedness check, a maximum) are proven at V3 in a few hundred thousand Z3 resource units each.

## Motivation

Contracts have been quantifier-free. The properties people most want for collection code can't be written:

- "every element is now `v`" (`fill`, `memset`, a zeroing routine);
- "the result is whether `x` occurs" (`contains`, `find_index`, `str::find`);
- "the output is sorted" (`vec::sort`, a merge step);
- "`result` is the largest element" (`max`, an argmax).

Without them a contract can bound a length and nothing more, so `fastc mutate` finds that almost any body satisfies the contract of an array function, and an agent asked to write `contains` has nothing to be checked against. These are also exactly the loops where a check that can't be removed costs most.

A *bounded* quantifier, over a range of integers, stays inside DIRECTION.md's "not a theorem prover": the range is finite, the runtime check is a plain loop, and the proof is automatic or there is none.

## Design

### Syntax

```text
quantifier ::= ( "forall" | "exists" ) "(" IDENT "in" expr ".." expr "," expr ")"
```

- `forall(i in lo..hi, p)` is true when `p` holds for every integer `i` with `lo <= i < hi`; `exists(i in lo..hi, p)` when it holds for at least one. A range with `hi <= lo` is empty: `forall` is true and `exists` false.
- **Half-open**, because indexes are: `0..s.len` is every index of `s`, `0..i` the part a loop has done, `1..s.len` every adjacent pair. There is no inclusive form; `lo..(hi + 1)` is one, with its overflow visible.
- **A function-call shape**, like every other builtin form of a contract (`at(s, i)`, `is_some(o)`, `cast(T, x)`): one construct agents already generate, with the variable first so the clause reads left to right.
- **`..`** is a new token, only meaningful in a quantifier. `0..n` lexes as `0`, `..`, `n` (a float needs a digit after its `.`), and `...` stays the variadic token.
- **No new keywords.** `forall`, `exists` and `in` are recognised only as `forall (` / `exists (` followed by a name and `in`, which no call's arguments start with. A function named `exists` (`fs::exists`, or a user's) is still called as `exists(x)`, and every program that compiles today keeps its meaning. This is the same rule as `null(T)` (RFC 0004) and `test "name"`.

### Typing

- The bounds have one integer type, which is the variable's. An integer literal takes the other bound's type (`0..s.len` is `usize`), and two literals make the range `usize`, the type of an index. Another type needs a cast: `cast(i32, 0)..n`. A type annotation on the variable (`forall(i: i64 in ...)`) is left out: the bounds already say the type, and a second place to say it is a second place to disagree.
- The body is a `bool` condition under the existing contract rules: no calls, none of RFC 0010's body shorthand (each operator keeps its parentheses, `((a + b) + c)`), literals take the type of the other operand, `at(s, i)` reads an element. It can use another quantifier.
- The variable must be a new name: shadowing a parameter, local, constant, `result` or `self` is an error. Every later pass (the C lowering, VIR, the spec gate) can then treat it as a plain name.
- Allowed in `@requires`, `@ensures`, `@assert`, `@invariant`, and in the clauses of a spec file (`.fcs`), which are contract clauses. Not in code (`let b: bool = forall(...)` is "only allowed in a specification": write the loop), and not in a refinement predicate, whose base is a scalar and whose checks run at every flow into the type.

### Runtime semantics

A quantifier lowers to a loop in the clause's check, with the C fastC already emits for each operation of the body:

```c
size_t lo_ = 0; size_t hi_ = s.len; bool q = true;   /* false for exists */
size_t k = lo_;
while (k < hi_) {
    if (k >= s.len) fc_trap();                        /* at(s, k)'s bounds check */
    if (!(s.data[k] == v)) { q = false; break; }       /* if (body) { q = true; break; } */
    k = (size_t)(k + 1);
}
if (!q) fc_contract_fail("PO-...: @ensures(forall(k in 0..s.len, at(s, k) == v)) in fill");
```

- `lo` and `hi` are evaluated once, left to right, then the body for `k = lo, lo + 1, ...` until the answer is known. `k < hi` makes `k + 1` impossible to overflow.
- Every check of the body stays in the loop: an index out of range traps rather than reading past the end. A quantifier on the right of `&&` / `||` runs only when that side does, like any other operand.
- The cost is O(hi - lo) evaluations of the body per check. An unproven `@invariant` runs at the head of every iteration, so a quantified invariant can make its loop O(n^2) at V1. This is the documented price of an unproven quantified clause; at V2 and V3 a proven one has no check at all. Quantifier checks follow the levels like every other check (none at V0, all at V1, unproven ones at V2), with no separate switch: the range is always finite, so the check always ends.

### Verification

**Slice elements.** A slice was modelled by its length only (RFC 0003). It is now modelled by its length and, when they are integers, its elements: an SMT array from a 64-bit index to the element type, `p.s/elems` beside `p.s/len`. `at(s, i)` reads it (in code and in clauses, with the bounds check as a trap fact), `at(s, i) = v` writes it (`store`), and an `@ensures` reads it at the `return`.

Slices are views: two may overlap, and a pointer or a struct field can point into one. So the model is conservative where memory can be shared:

- a write `at(t, i) = v` forgets the elements of every other slice in scope (they are havocked), and a store through a pointer, a field or an untracked element forgets all of them;
- a call forgets the elements of every slice in scope, unless the callee is known never to write memory (no store through an index, a pointer or a field, no `unsafe`, and calls only to such functions, computed over the whole program);
- a callee's `@ensures` about a slice parameter's elements describes the argument's elements after the call, and its `@requires` is checked against them before;
- a body the verifier does not model says nothing about the elements at its `return`: an `@ensures` over them is not proven from the `@requires` (as a parameter an unmodelled body may change already isn't, #20);
- `unsafe` functions, whose indexing is unchecked, model no elements.

Two element reads of a modelled slice now agree, so a model of a body that reads elements is a real run of the program (it was only inconclusive before), and the inputs of a counterexample include the elements: `s[0]`, `s[1]`, ... up to the length, for the first eight. A counterexample with a longer slice is reported as inconclusive. Arrays (`arr(T, N)`) and `Vec[T]` keep unmodelled elements for now.

**Encoding.** Elements are SMT arrays rather than uninterpreted functions, because a write is a `store` that the theory of arrays decides; with functions, every write would need a quantified or case-split update. Each quantifier is encoded according to where it sits in the verification condition, which must be valid:

- a `forall` in a goal (an `@ensures`, the preservation of an `@invariant`) holds at a fresh **witness** constant: the condition is valid for every value of every constant, so this is the same formula, and the goal stays quantifier-free. A counterexample names the witness (`k (witness)=1`), the index that breaks the clause. An `exists` that is assumed gets a fresh **skolem** constant the same way. Two assumptions never share one, and witness and skolem constants are distinct, so the replacement is exact;
- a `forall` that is assumed (a `@requires`, an `@invariant` at the loop head, a callee's `@ensures`) and an `exists` in a goal are **instantiated**: replaced by their body at a bounded set of candidate indexes (the range's ends, the witnesses made so far, the indexes the function reads and the variables in them, the skolem constants), as a conjunction or a disjunction. Instantiating an assumption only weakens it, and instantiating a goal only strengthens it, so a proof of the instantiated condition is a proof of the original; an assumption's instances that read no element the rest of the condition reads are left out, which keeps the query small;
- a quantifier in a position that is both (inside `a == b`, whose two sides are split into the two implications instead, or a short-circuit guard) stays an SMT quantifier.

The query is then quantifier-free (`QF_ABV`), which Z3 decides fast. When it is not proven and something was instantiated, the candidates may simply have been the wrong ones: fastC asks the same query with SMT quantifiers instead of instances (Z3's model-based instantiation), within the same deterministic resource limit, and takes that answer. A clause that holds is therefore proven whenever Z3 can prove it either way, and a counterexample always comes from a query without instances, so it is a real one. An `@ensures` with a quantifier over a body with several exits is checked one exit at a time: each query carries only the instances its path needs.

A quantifier's body may trap (an index out of range, an overflow). Code that ran without trapping says nothing about the iterations the loop did not reach, so the body's trap facts are assumed nowhere; a goal must show that the body traps for no index in the range, which only asks more than the loop does.

**Interval tier.** It proves a quantifier only when its range is empty or its condition holds for every index in it (`forall(k in 0..n, (k * k) < 10000)` under `n <= 100`); elements are any value of their type. Everything else goes to Z3.

**Reference evaluator** (#187). The VIR evaluator runs quantifiers as the C does, with slice elements when the run is given them, and the differential harness gives them: a slice input is filled by one of five patterns (rising, zero, constant, falling, scattered), or by the exact elements of a counterexample it replays.

### Lint: an empty range

`MC008 empty-range` warns about a quantifier whose range is empty whenever the `@requires` hold: its `forall` is true and its `exists` false whatever the body says, so the clause promises less than it reads. `MC004` and `MC005` count a slice parameter's elements as an output.

### Diagnostics

| Case | Message |
|---|---|
| In code | `` `forall(...)` is only allowed in a specification `` |
| In a refinement or ghost initializer | `` `forall(...)` is not allowed in a refinement predicate `` |
| Shadowing | `` the variable `k` of `forall(...)` shadows a name in scope `` |
| Bounds of two types | `` the range of `forall` goes from i32 to i64 `` |
| Non-integer range, non-bool body | `` the range of `exists` must be integers ``, `` the condition of `exists` must be a bool `` |
| `forall(k in 0, p)` | `` expected `..` in the range of a quantifier `` |

## Verification and soundness

What is assumed, and why nothing unproven loses its check:

- **The model of memory** is the part that is new. Elements are forgotten at every write that could reach them and at every call that could write, so the only facts kept about an element are ones the code in between could not change. The `@ensures` of an unmodelled body reads unknown elements.
- **The quantifier encoding** replaces a quantifier by an equivalent formula (witness, skolem constant) or by one that only weakens an assumption or strengthens a goal (instances), so a proof of the encoded condition is a proof of the original. A counterexample comes from an exact query.
- **Traps in a quantifier** are never assumed, and a goal requires every iteration to be trap-free.
- **The planted faults** (`src/fault.rs`) cover each of these: an element read without its bounds fact, `<=` for `<` in that fact, an inclusive range, `forall` encoded as `exists`, a goal's body traps dropped, two assumptions sharing a skolem constant, an assumed `exists` tried only at the candidates, a store that keeps the other slices, a call that keeps every slice, an unmodelled body's `@ensures` reading the entry elements, an interval-tier element read assumed in range, and a model of an instantiated query taken as a counterexample. Tests in `tests/quantifiers.rs`, the adversarial corpus and the differential harness kill each; the run is recorded in `docs/soundness-record.md`.
- **The differential harness** generates programs with quantified `@requires`, `@ensures`, `@assert` and fill loops with their `@invariant`s (some wrong on purpose), runs them on slices with known elements at V1, V2 and V3, compares them with the VIR evaluator, and replays every counterexample with its elements.

## Fit with DIRECTION.md

- **Specify once.** The properties a reviewer wants to read in a collection function's signature can now be written there.
- **Verify independently, soundness over completeness.** Every fact the model keeps about memory is justified above, and a quantifier is never assumed beyond what a check established. What is not proven keeps its runtime loop.
- **Not a theorem prover.** Ranges are bounded and finite, there are no user-written triggers, lemmas or proof hints, and the proof is automatic within the solver budget or there is none. Recursive definitions (a number spelled by digits, a permutation) remain out of scope.
- **Cheap feedback.** The four example functions take 0.1 to 1.4 million Z3 resource units per query (the default limit is 10 million), with Z3 4.8.12 and 5.5 alike. Programs without quantifiers are affected only where slice elements are read: those reads are now array terms instead of unknown values (see *Cost*).
- **Machine-readable before human-pretty.** A counterexample names the witness index and the elements in the same `model` object of `discharge.json`.

## Compatibility

Additive, for 1.6, per VERSIONING.md:

- `forall`, `exists` and `in` are not reserved; no program changes meaning. The 2.0 stability RFC, which freezes the grammar, should decide whether to reserve them. This RFC recommends reserving `forall` and `exists` (and keeping `in` contextual), since a reader can then never mistake a call for a quantifier.
- `..` is a new token. No valid program had two consecutive dots outside a float literal.
- Modelling elements proves more and changes some verdicts: an element read no longer makes a counterexample inconclusive, so a model that used to be `runtime` can now be `disproved`; and since a call forgets elements, nothing that was proven before stops being proven (elements were never modelled). `fastc mutate` kills more mutants (the parser tutorial's `find_eq` now kills two).
- The JSON gains model keys (`k (witness)`, `s[0]`) and a lint code (`MC008`); no key changes.
- Tooling: the tree-sitter grammar (`fastc-lang/tree-sitter-fastc`) needs the `quantifier` rule and the `..` token; the LSP's syntax highlighting follows it.

## Cost

- **Language surface:** one expression form and one token.
- **Runtime:** O(hi - lo) per unproven quantified check, documented above.
- **Compile time:** nothing for programs without quantifiers beyond the element arrays of slice code; for quantified clauses, the measurements above. A failing quantified obligation can cost two queries (the instantiated one, then the exact one), both within the per-query resource limit. Measured on the generated 10K-line fixture of #30 (no quantifiers; 5,114 obligations): the same verdicts as 1.5 for every obligation (2,762 proven: 606 syntactic, 1,568 interval, 588 by Z3), a cold `fastc prove` of 6.8 to 7.2 s against 1.5's 7.8 to 8.5 s, and `incremental_prove_10k` at 651 ms against 789 ms, on the same loaded machine (load average 40 to 50), so within noise.
- **Implementation:** the AST node and every pass that walks expressions; the typing rule; a C lowering; in VIR, element arrays, three expression forms (`Select`, `Store`, `Quant`), the polarity-aware encoder, the split by exit and the exact fallback; the interval tier, the evaluator, the harness and the corpus.

## Alternatives

- **`forall i: usize :: p` or `forall i in lo..hi { p }`.** Closer to Dafny or Rust, but a new statement-like shape inside an expression language that has none; the call shape matches every other contract builtin.
- **Combinators over a slice: `all(s, |x| x > 0)`.** Reads well for one slice, but loses the index (sortedness compares `s[k - 1]` with `s[k]`, `contains` relates the index to `result`), and contracts don't allow closures or calls.
- **An inclusive range.** Off-by-one prone exactly where loops are half-open; one form is easier to generate correctly.
- **Unbounded quantifiers.** No runtime check is possible, which breaks "whatever is not proven stays checked".
- **Uninterpreted functions instead of arrays.** Writes would need a quantified or case-split update per store.
- **Plain SMT quantifiers with triggers** (Dafny, Boogie). Tried first: Z3 decides the same verification conditions 10 to 100 times slower with the quantifiers in, and old Z3 releases often not at all (an `is_sorted` loop spent its whole resource limit). Witnesses, skolem constants and instances keep the common case quantifier-free and fall back to the quantified query only when they are not enough. No user-written triggers, which agents would get wrong.
- **Quantifiers over `Vec[T]` now.** A clause can't reach a `Vec`'s elements (calls are not allowed, and its buffer is a raw pointer), so this needs pure accessor calls in contracts or an `at` on `Vec` first. Deferred, with `vec::sort`'s sortedness `@ensures` (#71), whose element type is generic and compared through `Ord`, a call.

## Unresolved questions

- `vec::sort` sortedness: needs pure calls in contracts (`less_than`), or a per-type `@ensures`. The issue's acceptance criterion for it is deferred to that change; the insertion-sort loop itself also needs a permutation property for a full specification.
- Insertion sort over a slice, as a sortedness proof: with the usual invariants (the prefix `0..i` sorted, the inner loop's two sorted runs and the bridge between them) 13 of its 15 obligations prove within the default limit, and the inner invariant's preservation needs about 19 million resource units with Z3 5.5, and more than 100 million with Z3 4.8.12. A sort is the next benchmark for the candidate selection (shifted indexes `j - 1`, `j + 1` of the inner loop) and for whether to raise the limit for quantified obligations.
- Modelling the elements of `arr(T, N)` (values, so aliasing is simpler) and of a `Vec[T]` through a slice view.
- Whether to keep an opt-out for the O(n) runtime checks in release builds before 2.0 makes V3 the default.
- Whether the candidate set should learn from the body's loops (indexes `i - 1`, `i + 1`) before falling back to the exact query.
