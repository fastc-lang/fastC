# VIR: the verification IR

VIR is a small, typed IR that fastC builds only to verify contracts,
`@assert`s, loop `@invariant`s and refinement types. It has loops in one
form, with or without invariants, which the VC models by the invariant
rule (#23) and the interval tier by widening (#94). The C backend never
sees it. It keeps lowering from the AST, so
VIR can't change the code a program compiles to. It can only change which
checks a proof lets the compiler remove (V2, V3) or which builds V3
accepts: contract checks, and since 1.3 the overflow,
division and bounds checks of operations it proves safe (#63, #88), and
since 1.4 shift checks too (#163).

The code lives in `crates/fastc/src/vir/`:

- `mod.rs` defines the IR.
- `lower.rs` builds VIR from the typed AST and refuses anything it can't
  model exactly.
- `vc.rs` generates weakest-precondition verification conditions.

`discharge/bv.rs` encodes VIR expressions as `QF_BV` bitvector terms for Z3
(and, since 1.6, slice elements as arrays and quantifiers as described in
*Slice elements and quantifiers* below).

## Pipeline

1. **Typecheck** records every expression's type in a side table, keyed by
   function, span and expression kind (`typecheck::TypeTable`, #19).
   Contract clauses are typechecked too.
2. **Lower** each function to VIR. A function has parameters, `result`,
   `@requires` and `@ensures` (each lowered on its own), and a body. If
   any part can't be lowered, it carries the reason instead.
3. **Generate a VC** per obligation: each `@requires` (is it true for every
   input?), each `@ensures` (does every `return` satisfy it?), each
   call site (does the caller satisfy the callee's `@requires` there?),
   each `@assert` and each flow into a refined type (does it hold where
   it is reached?), each loop invariant (does it hold on entry, and
   is it preserved?), and each safety check (can it fire where it is
   reached? see *Safety checks* below).
4. **Ask Z3** whether the VC can be false. `unsat` means proven. `sat`
   comes with a counterexample, which is a real execution unless the VC
   left some state unconstrained (see *Inconclusive* below).

## The IR

```text
Ty    ::= bool | iN | uN | usize              N ∈ {8, 16, 32, 64}
        | elems(Ty)                            (a slice's elements, an
                                                SMT array; since 1.6)
        | f32 | f64 | f32ieee | f64ieee        (floats, by their bits;
                                                since 1.6, RFC 0020)
Expr  ::= true | false | k : Ty               (k fits Ty)
        | x                                    (a parameter, local or `result`)
        | !e | -e | e1 op e2                   op ∈ { + - * / % }
        | e1 wop e2                            (wrapping `+ - *` on an unsigned
                                                type, modulo 2^N, never a trap;
                                                `@overflow(wrap)`, since 1.6,
                                                RFC 0033)
        | ~e | e1 bop e2                       bop ∈ { & | ^ << >> }  (since 1.4)
        | e1 cmp e2                            cmp ∈ { == != < <= > >= }
        | e1 && e2 | e1 || e2                  (short-circuit)
        | cast(Ty, e)
        | select(a, i, n)                      (`at(s, i)`: element i of the
                                                elements a, 0 <= i < n; 1.6)
        | store(a, i, n, v)                    (a with element i set to v)
        | forall(x in lo..hi, e)               (since 1.6, RFC 0012; x is
        | exists(x in lo..hi, e)                bound in e only)
        | k : F | -e | e1 fop e2               (floats, since 1.6, RFC 0020:
                                                fop ∈ { + - * / }, rounded to
                                                nearest; / traps on ±0.0
                                                unless F is an IEEE type)
        | fcast(Ty, e)                         (a conversion with a float on
                                                one side)
        | is_nan(e) | is_finite(e) | signbit(e)
        | bits(e) | from_bits(F, e)            (`bit_cast`)
        | let x = e1 in e2                     (since 1.6, RFC 0023: a call
        | ite(c, e1, e2)                        in a specification, inlined;
        | guard(c, e)                           x is bound in e2 only)
Stmt  ::= x := e                               (`let` or assignment to a local;
                                                for a slice, its length)
        | d := callee(a1, ..., an)            (d optional; ai may be opaque)
                                               (an array element read is
                                                a call `<index read>()`)
        | eval e                               (`discard(e)`)
        | if e { Stmt* } else { Stmt* }
        | return e?
        | assume e                             (a `@requires` or a refinement, on entry)
        | assert@site e                        (`@assert`, or a flow into a refined type)
        | ghost x := e                         (`ghost let`)
        | loop { inv I*; havoc x*; check C*; cond e; body Stmt*; step Stmt* }
                                               (check: the safety checks of
                                                cond's operations, goals at
                                                every head; since 1.6)
        | break | continue                     (inside a loop)
        | check@site C                         (a safety check the C performs)
C     ::= noop(e)                              (the top operation of e: + - *
                                                or -x does not overflow (signed;
                                                unsigned since 1.6, RFC 0033),
                                                / % does not divide by zero
                                                (a float `/` by ±0.0) nor,
                                                signed, `MIN` by -1, a float
                                                converted to an integer fits,
                                                << >> has its count in range
                                                and a signed << fits)
        | 0 <= e < n                           (an index's bounds; n is a
                                                `usize`: an array's length,
                                                or a slice's, since 1.4)
        | lo <= hi <= n                        (a sub-slice `at(s, lo..hi)`'s
                                                bounds, `sub_range`; all
                                                `usize`; since 1.6, RFC 0022)
        | unproven(why)                        (a check VIR can't state: never
                                                proven; also marks, since 1.5,
                                                an `@assert` or refinement it
                                                can't lower and code it leaves
                                                out that may still trap, #187)
```

Every variable has a unique name. Locals are renamed apart, parameters
keep their names, and `result` is its own symbol.

## Semantics

### Widths

Integers are fixed-width bitvectors of their declared type, and floats
(since 1.6) the bitvectors of their bits (see *Floats* below). Pointers,
structs and `isize` aren't modelled (and `opt` / `res` only by
their variant, slices only by their length, below). A variable of such a
type is *opaque*: it can't appear in a modelled expression, and it never
affects modelled state.

`usize` is 32-bit on wasm32 and 64-bit elsewhere, and a proof must hold
on every target (#94). VIR gives it 64 bits, and every query about it is
asked in two worlds, told apart by an SMT boolean: in the 32-bit world
every `usize` input (a parameter, a call result, a loop's havocked
value) is below `2^32`, and `usize` `+ - *` and conversions into `usize`
are reduced modulo `2^32`, so they compute exactly what wasm32 does; in
the 64-bit world, modulo `2^64`. Since 1.6 (RFC 0033) a `usize` `+ - *`
traps unless its exact result fits the target's width, so its overflow
check must be proven in both worlds; only a wrapping one (`@overflow(wrap)`)
keeps the reduced value. A proof holds in both. A
counterexample that only exists with 32-bit `usize` carries
`"usize_bits": 32`. A `usize` literal or constant above `2^32 - 1` is not
modelled (its value differs between targets), and neither is `-x` on a
`usize`.

### Slices (#155, since 1.4)

A slice parameter, local or `result` is modelled by its **length**: a
`usize` (`s.len` in source; its SMT symbol is `p.s/len`, and a
counterexample names it `s.len`). Before 1.6 that was all; since 1.6 its
elements are modelled too (see *Slice elements and quantifiers*).

- A parameter's length is any `usize` input (below `2^32` in the 32-bit
  world). `s.len` reads it; `p.len` / `deref(p).len` through a reference
  is a fresh unknown `usize` each time it is read.
- `let t: slice(T) = e` and `t = e` give `t` the length of `e`: a
  modelled slice's, a slice constant's or a byte literal's (a
  constant), a call's result (an unknown value, constrained by the
  callee's `@ensures` when they are assumed), or for any other slice
  expression an unknown value.
- A slice argument binds the callee parameter's length, so
  `@requires(i < s.len)` is a call-site obligation like any other, and
  `@ensures(result.len == s.len)` is proven or disproved.
- `s.len` is read-only (the type checker rejects `s.len = ..` and
  `addrm(s.len)`), and a modelled body never takes an address, so only an
  assignment of the whole slice changes a length VIR tracks.

### Sub-slices (RFC 0022, since 1.6)

`at(s, lo..hi)` of a slice or an array is checked `lo <= hi <= len` at
run time. VIR states that check as a bounds obligation with the goal
`sub_range(lo, hi, len)`, encoded `(bvule lo hi) ∧ (bvule hi len)`, when
it models both bounds (as `usize` values) and knows the length (an
array's `N`, or a slice named by a parameter, local or constant: the
same `len N` / `slice s` detail lowering checks before removing the
check, as for an index). Otherwise the check is listed as one VIR can't
state, so it is never removed and V3 fails on it. The interval tier proves
it when `lo`'s largest value is at most `hi`'s smallest and `hi`'s largest
at most `len`'s smallest.

The sub-slice's length is `hi - lo` (a `usize`; on every path past the
check `hi >= lo`), so `let w = at(s, lo..hi);` gives `w` that length and a
sub-slice argument binds the callee's length, and its elements are unknown
(a fresh array, like any other slice expression's). The reference
evaluator treats a failing `sub_range` like an index out of range: the
model is inconclusive. The Pancake backend reports a function with a
sub-slice as outside its integer core.

### Slice elements and quantifiers (RFC 0012, since 1.6)

A slice whose elements are integers is also modelled by its
**elements**: an SMT array from a 64-bit index to the element type
(`p.s/elems` beside `p.s/len`; `elems(T)` above). `unsafe` functions
model no elements (their indexing is unchecked).

- `at(s, i)` is `select(s/elems, i, s.len)`, in code and in clauses: it
  traps unless `0 <= i < s.len` (compared as the bounds check does), and
  in code its value is the element. Two reads of an element agree, so a
  model of a body that reads elements is a real run.
- `at(s, i) = v` is `s/elems := store(s/elems, i, s.len, v)`, after the
  bounds check and `v`, as in the C.
- `let t: slice(T) = s` and `t = s` give `t` the elements of `s`; a call's
  result has unknown elements; anything else, unknown elements.
- Slices may overlap, and a pointer or a field may point into one, so
  every write that could reach a slice's memory forgets its elements (a
  havoc, like a call's result): a store into one slice forgets every
  other slice's in scope, a store through a pointer, a field or an
  untracked element forgets all of them, and a call forgets all of them
  unless its callee never writes memory (`Ctx::pure_fns`: no store
  through an index, a pointer or a field, no `unsafe`, and calls only to
  such functions). A loop havocs the elements its body may change.
- At a call, the callee's elements parameter (an `elems` parameter at the
  slice's position) is bound to the argument's elements, so a
  `@requires` over them is a call-site obligation; an assumed callee
  `@ensures` reads the argument's elements after the call.
- An `@ensures` reads the elements at the `return`. When the body is not
  modelled, those are unknown: the clause gets fresh symbols for them,
  and a model is inconclusive.

`forall(x in lo..hi, e)` holds when `e` holds for every `x` with
`lo <= x < hi` (none when `hi <= lo`); `exists` when it holds for one.
The C evaluates `lo`, then `hi`, then `e` for `x = lo, lo + 1, ...`
until the answer is known. So:

```text
T(forall/exists ...) = T(lo) ∧ T(hi)             (assumable: code that ran)
G(forall/exists ...) = ∀x. lo <= x < hi → T(e)   (required of a goal only)
U(forall/exists ...) = U(lo) ∧ U(hi) ∧ ∀x. lo <= x < hi → U(e)
```

A quantifier that ran without trapping says nothing about the
iterations its loop never reached, so the body's trap facts are never
assumed; a goal must be trap-free at every index (conservative).

**Encoding.** `discharge/bv.rs` encodes each quantifier by its polarity
in the VC, which must be valid (`bv::QuantState`):

| Where | Encoded as | Why it is sound |
|---|---|---|
| `forall` in a goal, `exists` assumed | the body at a fresh constant (a witness `w.N`, a skolem `sk.N`) | the VC is valid for every value of every constant: the same formula. Two assumptions never share a skolem constant, and witnesses and skolem constants are distinct |
| `forall` assumed, `exists` in a goal | the conjunction / disjunction of the body at candidate indexes: the range's ends, the witnesses made so far, the indexes the function reads and their variables, the skolem constants (at most 12; an assumption's instances whose element reads appear nowhere in the rest of the VC are left out) | an instance only weakens an assumption and only strengthens a goal |
| both (a short-circuit guard) | an SMT quantifier | exact |

`a == b` and `a != b` on bools with a quantifier are spelled as their two
implications, each side at its own polarity. The result is
quantifier-free (`QF_ABV`). When it is not proven and something was
instantiated, the query is asked again with SMT quantifiers instead of
instances (`Query::exact`), and that is the verdict; a counterexample
therefore never comes from an instantiated query. An `@ensures` with a
quantifier over a body with several exits is asked one exit at a time
(`Query::split`): it holds when every part does. A goal's witness is
named in a counterexample (`k (witness)`), and so are the first eight
elements of each slice parameter on entry (`s[0]`, ...); a model with a
longer slice is inconclusive.

The interval tier proves a quantifier only when its range is empty or
its body has one value for every index in it (and, for a goal, never
traps); elements are any value of their type.

### Calls in specifications (RFC 0023, since 1.6)

A `@requires`, `@ensures`, `@assert`, `@invariant` or `pred` expression
may call a *specification function* (`crate::spec_calls`): a
`@purity(pure)` function that returns a value, takes no writable
parameter, writes nothing but its locals, has no loop, no `unsafe` and no
recursion through its body or its clauses, and calls only such
functions. VIR **inlines** the call (`vir::lower::inline_def`, built
callees first into `Ctx::inline`):

```text
f(a1, ..., an)  ~>  let p1 = a1 in ... let pn = an in
                    guard(req1, ... guard(reqk, body(f)))
T(let x = e1 in e2) = T(e1) ∧ T(e2)[x := e1]       U likewise
T(ite(c, a, b))     = T(c) ∧ (c → T(a)) ∧ (¬c → T(b))
T(guard(c, e))      = T(c) ∧ c ∧ T(e)               (traps unless c)
```

- **Arguments** are evaluated first, in order, as the C does, so an
  argument that overflows traps even when the callee never reads it. An
  argument VIR does not model must be a variable, a field, an address or
  a literal (it can't trap).
- **The callee's `@requires`** are guards, in order, when it runs at V1
  or above (it checks them on entry, and a function a specification
  calls never loses that check, `discharge/entry.rs`). At V0 the C checks
  nothing on entry, so there is no guard and nothing is assumed.
- **The body** is the callee's own VIR, as one expression
  (`vir::lower::body_expr`): `let` for an assignment (a later `let`
  shadows), `ite` for an `if` with the rest of the body copied into both
  branches, the value of the first `return`; entry assumptions and safety
  checks are dropped (the operations carry their traps). A predicate's
  body is its expression. A body with an `@assert`, a loop, a call that
  can't be inlined or more than 4000 nodes, or a callee with a refined
  parameter, is not inlined: the clause is unmodelled and its runtime
  check stays.
- **Every variable of the copy is renamed apart** (`q.in<N>.`), so two
  calls never share one, and the copy's variables count as bound when
  quantifier instances are chosen.
- **The encoding** (`discharge/bv.rs`) is SMT `let` (each side fact of
  the body is stated under the same `let`) and `ite`, with each branch's
  side facts guarded by its condition, as for `&&` / `||`. The interval
  tier evaluates them directly and decides an `ite` only when its
  condition is known.
- **Floats** (RFC 0020) in a body are encoded as anywhere else: IEEE 754
  comparisons (a NaN equals nothing, itself included), `is_nan`,
  `is_finite`, `signbit` and `bit_cast` exactly, and the traps of an
  `f64` / `f32` division or a float-to-integer conversion as the call's.
  The definition of each fresh constant that stands for a computed
  float's bits is stated under the same `let` as the body. A callee that
  returns a float is not inlined, nor is float arithmetic inside a
  quantifier; the interval tier proves nothing that evaluates a float.
- **A call in code** to a specification function is still a lifted call
  (with its call-site obligation), and the caller then assumes its result
  equals the inlined body over the arguments: the call returned, and the
  callee is a deterministic function of them.
- **A `pred` as a function** gets one obligation of kind `assert` at its
  expression: the expression never traps (encoded as `e == e`). Once
  proven at V2 or V3, lowering emits the expression without its safety
  checks (a quantifier's index checks included), so no trap is left.
- **The proof cache** keys a function on the definitions it inlines
  (`Function::inlined`).

This is exact, so nothing is assumed that the C does not guarantee; see
RFC 0023 for why inlining rather than an uninterpreted function with the
callee's `@ensures`.

### Transparent functions (#285, since 2.0)

A direct call in a function body to a *transparent* function
(`spec_calls::transparent_shape`, built into `Ctx::transparent`) is
followed by its result being the callee's body, inlined as above with
the call's argument values (the call is still made, with its call-site
obligations): a short, loop-free, safe, non-generic function with no
`@ensures` and no `@implements`, not a test, stub or `main`, that returns
an integer, a `bool`, or an `opt` / `res` of one, whose parameters are
plain data (no `mref`, raw pointer, `own`, slice or function pointer; an
enum, `opt` or `res` of plain data is fine), with no store through an
index, a field or a pointer, and calling only other transparent
functions, with no recursion. For one that returns an `opt` / `res`, the
variant and the payload are inlined separately (the payload is the value
of `result`'s payload variable at the first `return`,
`vir::lower::body_expr_of`), each bound to the same arguments.

A *transparent procedure* (`spec_calls::procedure_shape`) returns nothing
and, otherwise of the same shape, stores only through its `mref`
parameters to an integer, a `bool` or a struct (`deref(x) = e`, `p.f =
e`), to places it tracks (#271; a store to anything else leaves the body
uninlined, `Lowerer::store`). Its value is, for each place it writes, the
value the place holds when it returns (`Inline::writes`). At a call the
caller computes each into a temporary from the places' values before
the call, then gives them to the places its arguments point to (a
local lent by `addrm`, a tracked struct local's field, its own place),
instead of the unknown value a lent place otherwise gets; a place the
procedure leaves alone, or one it doesn't track, still gets one. Only from
the caller's own source file or the prelude (`vir::same_unit`), and only
in proofs (`Ctx::exact_calls`): the reference evaluator and the Pancake
backend keep every call a call.

### Container lengths (#245, since 1.6)

A parameter `v: ref(Vec[T])` or `v: ref(Deque[T])` is modelled by its
length, like a slice: a `usize` input (SMT symbol `p.v/len`, named
`v.len` in a counterexample). `deref(v).len`, `v.len` and a call to a
function whose body is `return (deref(v)).len;` (`vec::len`) read it,
and passing `v` on to a function binds that function's parameter's
length, so a call site's `@requires(i < (deref(v)).len)` is an obligation
like any other. The standard library's generic functions have no type
information in VIR; for a call to one, its `@requires` is lowered by a
small exact translator (integer and bool parameters, container lengths,
typed literals, comparisons, `&&`, `||`, `!`), and anything else stays
`runtime`.

The value is the length **on entry**. In `@requires` that is always
right. In the body and in `@ensures` it is used only when nothing the
function receives could change the vector while it runs: no parameter
is an `mref`, a raw pointer, a function pointer or a user-defined type
(which might hold one), and the function has no `unsafe` code. fastC has
no mutable globals, so a mutable route to the vector could only arrive
through a parameter (a caller may pass `addr(x)` and `addrm(x)` of the
same vector). Otherwise (and when the function is not an `unsafe fn`)
the body tracks the length as state: a variable set to the entry length,
given a new unknown value after every call that receives a mutable route
(an argument whose type is an `mref`, a pointer or a user type; `addrm`
of a local `Vec` or scalar does not count) and after every store through
a pointer. So `if (i < vec::len(v)) { vec::get(v, i) }` is proven with
an `mref` parameter around, and a `vec::push(w, ..)` between the check
and the read makes it unprovable. `@ensures` never read a changing
length.

Since 1.6 a `ref(Vec[T])` whose
element type `T` is a primitive keeps its entry length next to an
`mref(Vec[U])` or `mref(Deque[U])` of another primitive `U`, or an `mref`
of a primitive, since neither can reach a `Vec[T]`. When a length is not
tracked, a call site that needs it says which parameter could change it
(`the length of `src` is not tracked in this function: parameter `out`
(mref(Vec[u8])) could change it`).

**The no-alias rule** (#286, [RFC 0016](rfcs/0016-no-alias-mref.md),
since 1.6). Every call a fastC program makes outside
`unsafe` code passes parameters that don't overlap where one can write,
so in a function with no `unsafe` code, no other parameter can reach a
`ref(Vec[T])` parameter's vector. The vector keeps its entry length beside
any parameter whose type the rule covers: references, primitives,
`opt` / `res` / arrays of them, enums, slices of primitives, the
prelude's types, and structs made only of those (`Ctx::alias_covered`).
A raw pointer or a function value, or a struct holding one, still makes
the lengths untracked, and so does `unsafe` code in the function. So
`decode(input: ref(Vec[u8]), out: mref(Vec[u8]))` proves `vec::get(input,
i)` while it pushes to `out`. VIR does not model container contents; when
it does, the same assumption lets it track a `ref` parameter's contents
beside writes through an `mref` one. The assumption covers the parameters
of one function: a caller in `unsafe` code, or C calling a fastC function,
must keep it (THREAT_MODEL.md).

Every length is at most `isize::MAX` (2^63 - 1): a vector's buffer is
allocated with its size in bytes, which no allocator grants above
`PTRDIFF_MAX`, and since 1.6 the prelude's growth stops there whatever
the element size (`vec::push`, `vec::reserve` and a `Deque`'s growth
call `mem::capacity_overflow`, an allocation failure, rather than pass
it; RFC 0033). VIR assumes it for a
container parameter's length and for the result of `vec::len` (also of a
vector whose length it does not track), so `cast(i64, vec::len(v))` keeps
its value (#247) and a count returned as an `i64` is proven non-negative.
(The fact is stated as `len <= ~0 >> 1` at `usize`, which is 2^31 - 1 in
the 32-bit tier.)

**`mref` vector parameters** (since 1.6). An `out: mref(Vec[T])`
parameter that no other parameter can reach (every other parameter is a
primitive, a slice, an `opt` of a primitive, or a `ref` to a container of
another primitive element type), in a function without `unsafe` code that
uses `out` only as a direct call argument or through `out.len`, has its
length tracked like a local vector's: its entry length is an input (a
`@requires` may name it), and the calls that receive `out` change it as
below. A standard-library precondition over an `mref` container's length
(`vec::set`, `vec::swap`, `vec::remove_at`) is an obligation like `vec::get`'s.
An `@ensures` over the tracked length is checked at the `return` but not
offered to callers (it reads a body variable). The address of a field
through a reference (`addrm(deref(s).items)`) does not leave the body
unmodelled: it can only reach the referenced value.

**Local vectors** (since 1.6). A local `let v: Vec[T] =
vec::new(..)` (or `vec::with_capacity`) declared once and otherwise used
only as `addr(v)` or `addrm(v)` directly in a call's arguments, or as
`v.len`, has its length tracked: 0 at the `let`; after a call that gets
`addrm(v)`, one more for `vec::push` / `vec::insert_at`, one less if it
was not empty for `vec::pop` / `vec::remove_at`, 0 for `vec::clear` /
`vec::release`, `min(n, len)` for `vec::truncate(addrm(v), n)`, the sum
of the two tracked lengths for a direct prelude `vec::extend`, the same
for `vec::swap`, `vec::set`, `vec::replace`, `vec::sort`, `vec::reverse` and
`vec::reserve`, and an unknown length (at most `isize::MAX`) for any
other callee. No reference to `v` can outlive a call (it is never stored),
so these calls are the only way its length changes. A `main` that pushes
and then reads what it pushed is proven; a loop that pushes needs an
`@invariant` relating `v.len` to its counter.

For tracked integer elements, `vec::replace` writes one slot like
`vec::set`. Its returned old value remains unknown. `vec::swap` exchanges
the two original elements, leaving the vector unchanged for equal indices.
Both operations retain the call-site bounds obligations.

The same restrictions apply to vectors initialized by `vec::from_slice`,
`vec::clone`, `vec::concat` or `vec::copy_range`. For these calls the
initial length follows from the prelude function's `@ensures` when VIR
can specialize its types and bind the arguments. A copy starts with
unknown elements. For example, copying six bytes and pushing one proves
a length of seven; it gives no proof about the first byte's value.

### Vectors and strings (RFC 0017, since 1.6)

A `ref(Vec[T])` or `ref(Str)` parameter is a **view**: a length
(`p.v/len`, a `usize`; for a `ref(Vec[T])` the same variable as the
container length above, whose rule decides it past the `@requires`) and, when the elements are integers (`u8` for a
`Str`), elements (`p.v/elems`, the array above). Counterexamples name
them like a slice's: `v.len=2 v[0]=0 v[1]=1`.

- `v.len`, `deref(v).len`, `s.len` and `s.data.len` read the length;
  `at(v, i)` / `at(s, i)` (contract clauses only) read element `i`, with
  the same bounds as a slice's `at`.
- `vec::len(v)` and `str::byte_count(s)` of a view are its length, with
  no call (they have no `@requires` and can't trap), so they are modelled
  in a loop condition and on the right of `&&` too. `vec::get(v, i)` and
  `str::byte_at(s, i)` are the call (`vec::get`'s `@requires`, `i <
  len`, is a call-site obligation; `str::byte_at` traps inside on the
  same index) and then exactly `select(v/elems, i, v.len)`. The
  prelude is trusted to do what these one-line bodies say.
- **On entry** every view parameter, `mref` ones included, is known: a
  `@requires` over it is lowered, so a call site is an obligation against
  the caller's view.
- **Past the `@requires`** a view is kept only when nothing in the
  function can write the vector (`lower::views_stable`): the function is
  not `unsafe` and has no `unsafe` block, reassigns and shadows no
  parameter (a `match` binder included), has no parameter of a writable
  type (`mref`, `rawm`, a slice, a function pointer, `own`, or a struct
  or vector by value), and no expression holds a `rawm` (reading
  `deref(v).data` gives one), directly or in a field or an enum payload
  of one of the program's own types (the prelude's own their buffers). Every
  `mref` such a function can make points to its own locals, which never
  share memory with a parameter (RFC 0008), and fastC has no mutable
  globals, so a view is never havocked. Since the no-alias rule (#286,
  RFC 0016) an `mref` parameter that can reach only memory of its own
  (an `mref` of a primitive, of a vector of integers or of a `Str`) is
  allowed too: every caller passed it disjoint from the `ref` ones. Its
  own view still ends at the `@requires`. An `mref` of a struct is not
  allowed (a field may be a slice into the vector, `vec::as_bytes`), nor
  is a slice. Otherwise the view is opaque from
  there on: an `@ensures` over it stays a runtime check, and so does a
  call site in an unmodelled caller (`entry_expr` gives no view either).
- A monomorphized generic function has no type table, so its contracts
  used not to be lowered at all. Its `@requires` over a vector
  parameter's length (`vec::get`'s `i < deref(v).len`, `copy_range`,
  `set`, `swap`, `insert_at`, ...) need none, and are lowered on their
  own, for call sites.
- A local vector is not a view (#273 tracks some local lengths).

What this trusts beyond the slice rules: that `unsafe` code does not write
through memory it reached from a `ref` (THREAT_MODEL.md).
### Floats (RFC 0020, since 1.6)

A float value is its bits: a 32- or 64-bit bitvector, which the
operations that compute read as an SMT-LIB floating-point value (`((_
to_fp 11 53) b)`). The queries are `QF_BVFP` (`QF_ABVFP` with slice
elements); they use only standard SMT-LIB, so Z3 and cvc5 both decide
them.

| Expression | Encoding | Traps |
|---|---|---|
| a literal | its bits (a literal is finite; Rust's correctly rounded parse is the value the C compiler computes) | |
| `x + y`, `x - y`, `x * y`, `x / y` | a fresh bitvector `b` with the definition `to_fp(b) = fp.op(RNE, x, y)` | `/` on `f32` / `f64`: `¬fp.isZero(y)` |
| `-x` | `x` with its top bit flipped (as `xorpd` / `fneg` do, for a NaN too) | |
| `==`, `!=`, `<`, ... | `fp.eq`, `¬fp.eq`, `fp.lt`, ...: a NaN is unordered, `-0.0 == 0.0` | |
| float to float | the same bits between `f64` and `f64ieee`; else a fresh `b` with `to_fp(b) = to_fp(RNE, x)` | |
| integer to float | a fresh `b` with `to_fp(b) = to_fp(RNE, n)` (signed or unsigned) | |
| float to `iN` / `uN` | `fp.to_sbv` / `fp.to_ubv` with `RTZ` | `lo < x < hi` (`lo <= x` where `MIN - 1` isn't representable), with the bounds of the C check |
| `is_nan(x)`, `is_finite(x)` | `fp.isNaN`, `¬(fp.isInfinite ∨ fp.isNaN)` | |
| `signbit(x)` | the top bit of `x` | |
| `bit_cast` | the identity | |

SMT-LIB has one NaN; a program has many, and which one an operation
makes depends on the machine (x86 makes `0.0 / 0.0` a negative NaN,
AArch64 a positive one). The definition `to_fp(b) = v` pins `b` to `v`'s
bits when `v` is not a NaN, and leaves it any NaN's bits when it is. Some
`b` always satisfies a definition, so definitions are hypotheses of every
formula their expression is part of, a goal included:
`wp(x := e, Q) = D(e) → (U(e) ∧ (T(e) → Q[x := e]))`, and a goal `G` is
`D(G) → (U(G) ∧ T(G) ∧ G)`. The fresh constants (`fq.<n>.b64`) are
declared by the script and numbered in order of appearance, so the
script does not depend on what was encoded before it. A definition
inside a quantifier would need its constant to depend on the index, so
float arithmetic and conversions inside a quantifier are refused.

The reference evaluator computes floats with Rust's `f32` / `f64`
operations, which are IEEE 754 with rounding to nearest. The interval
tier proves nothing that evaluates a float, and the formal semantics has
no floats: a function with one is outlined there.

### Integer builtins and tail calls (RFC 0024, since 1.6)

Only `bit_cast` adds a construct to the IR:

- `bit_cast(T, x)` between integer types of one width is `BitCast`: the
  identity on the bitvector, always defined (a `cast` to a signed type
  must fit), and the bits reinterpreted in `vir::eval`. Between a float
  and the integer of its bits it is `Bits` / `FromBits` (above).
- `mul_hi(a, b)` for unsigned `a`, `b` of `N <= 32` bits is
  `cast(N, (cast(2N, a) * cast(2N, b)) >> N)`: the product fits `2N`
  bits, so the unsigned `*` never wraps. For 64 bits it is assembled from
  four `32 x 32 -> 64`-bit partial products and their carries
  (`vir::lower::mul_hi`), none of which wraps either. So the SMT
  encoding, the interval tier, the reference evaluator and the formal
  semantics model it with what they already have.
- `become f(args)` is lowered exactly as `return f(args)`: a call (with
  its call-site obligations and assumed `@ensures`) and a `return` of
  its result. The C reuses the frame; that changes no value VIR models.
  Since a `become` runs no `@ensures` check, a function that uses one
  must have its `@ensures` proven (`crate::tailcall::ensures_gate`).

### `opt` and `res` (#137, since 1.3)

An `opt(T)` / `res(T, E)` parameter, local or `result` is modelled by its
**variant**: a `bool` that is true for `some` / `ok` (counterexamples
name `result`'s as `result is some/ok`); and, since 2.0 (#285), when `T`
is an integer, a `bool` or an enum with payloads (its tag), by the
**payload of `some` / `ok`**: a variable of `T`'s type (`payload of
result` in a counterexample). The payload's value matters only where the
variant is true: nothing reads it otherwise. An `err`'s payload is not
modelled.

- `is_some(x)` / `is_ok(x)` read the variant; `is_none` / `is_err` negate
  it. Copying `x` (`let`, assignment, `return`, a call argument) copies
  the variant and the payload; any other use of `x` (`x == y`, a field)
  is not modelled.
- `some(v)` / `ok(v)` are `true` with payload `v` (an unknown value when
  VIR can't state `v`, which is still evaluated for its calls and
  traps), `none(T)` / `err(e)` `false`. A `let` of `none` gives the
  payload a constant, an assignment of `none` / `err(e)` leaves it as it
  was, and a `return` of either sets `result`'s to a constant (it is
  assigned before every `return`, so an `@ensures` reads it there).
- A call returning `opt` / `res` assigns a variant and a payload
  constrained only by the callee's `@ensures`, when those are assumed
  (see *Assumptions*), or, for a transparent callee (#285, see
  *Transparent functions*), the values its body returns.
- `if let some(x) = e` / `ok(x)` / `err(x)` branches on `e`'s variant (the
  `err` pattern on its negation). The `some` / `ok` binding is a copy of
  the payload; an `err(x)` binding and an `else err(e)` binding are fresh
  unconstrained values of their type, modelled if that type is (a model
  that reads one is inconclusive, `runtime`, like one that reads a
  call's result, #93). `match` on an `opt` / `res` picks the arm by the
  variant and binds the same way.
- `unwrap_or(e, d)` evaluates both operands (in a body `d` is bound to a
  temporary first, so its traps are unconditional) and is
  `ite(variant, payload, d)`, in a body and in a contract clause; when
  the payload is not modelled it is a fresh unconstrained value of its
  type, and not modelled in a clause.
- At a call, an `opt` / `res` argument's variant is bound to the callee's
  parameter, and its payload to the callee's payload parameter (VIR
  parameters after the declared ones and their places, in parameter
  order), so `@requires(is_some(o))` and `@requires(unwrap_or(o, 0) <
  10)` are call-site obligations like any other. When the caller's body
  is not modelled, a constructor argument (`some(7)`) or a stable
  parameter still is.
- A local lent by `addrm` gets an unknown variant and payload after the
  call.

A payload VIR does not model only removes facts (no payload trap is
assumed to have happened), so it can cost a proof but never yield a
wrong one.

### Enums with payloads and `match` (RFC 0011, since 1.6)

A parameter, local or `result` whose type is an enum with payloads is
modelled by its **tag only**: a `u32` where variant `k` (in declaration
order) of `n` is `k`, and every value from `n - 1` up is the last
variant. So any value VIR gives a tag denotes a variant, and a model
never shows a tag the C can't have. Payloads are not modelled.

- `E_V(..)` is its tag constant; its payload is evaluated for its calls
  and traps and dropped. A unit variant `E_W` is its tag constant.
- `is(e, E_V)` is `tag == k`, or `tag >= n - 1` for the last variant.
- Copying the value (`let`, assignment, `return`, a call argument) copies
  the tag; a call returning the enum gives an unknown tag, constrained by
  the callee's `@ensures` when those are assumed.
- `match e` branches on `e`'s tag: an arm runs when the tag is its
  variant's, `_` and the last arm of an exhaustive match take the rest,
  and an `if let` without `else` may run no arm. Each binder is a fresh
  unconstrained value of its payload type, modelled if that type is
  (a model that reads one is inconclusive, as for `if let some(x)`).
- When the tag can't be lowered (the scrutinee is read through a
  reference, a struct field, a vec element; or the enum has no
  payloads), the arm is an unknown choice: every arm stays possible,
  which over-approximates, and the body is marked as abstracted, so a
  counterexample through it is reported as inconclusive.
- `match` arms are scopes: two arms may bind the same name, and a binder
  may shadow a `let` (lowering to C restores its local types after each
  arm). A binder may not reuse a parameter's name in a modelled body.

Integer literals take the type the typechecker recorded. In a body that is
`i32`. In a contract a literal takes the type of the operand it meets
(`balance >= 0` for an `i64` `balance`), and must fit that type.

### Trap, wrap, or undefined

Each operation is one of three kinds, matching the C that fastC emits:

| Operation | Behaviour on overflow / bad operand | VC treatment |
|---|---|---|
| signed `+ - *` (all widths) | **traps** (`__builtin_*_overflow` check) | trap-freedom is assumed for code that ran; required for a goal |
| `/` `%` by zero (all widths) | **traps** (zero check) | as above |
| signed `MIN / -1`, `MIN % -1` (all widths) | **traps** since 1.3 (#149; undefined in C from `int` up, and not trapped before 1.3) | as above: part of the division's check |
| unsigned `+ - *` (all widths; since 1.6, RFC 0033) | **traps** when the exact result is above the maximum or below 0 (`__builtin_*_overflow` check) | as signed: `l ≤ l + r` (no carry), `r ≤ l` (no borrow), `l = 0 ∨ r ≤ MAX / l` (the product fits) |
| unsigned `-x` (since 1.6, RFC 0033) | **traps** unless `x` is 0 | as above: `x = 0` |
| unsigned `+ - *` and `-x` in an `@overflow(wrap)` function, `math::*_wrap_*` | **wraps** mod 2^N (before 1.6: every unsigned `+ - *` and `-x`) | `Wrap`: bitvector arithmetic, no side condition |
| float `/` by `0.0` or `-0.0` (`f32`, `f64`; since 1.6) | **traps** (zero check); `f32ieee` / `f64ieee` give an infinity or a NaN | as above |
| float `+ - * /` otherwise (since 1.6) | IEEE 754, rounded to nearest: an infinity or a NaN, never a trap | floating-point arithmetic (see *Floats*) |
| a float converted to an integer it doesn't fit, or a NaN (since 1.6) | **traps** (range check; undefined in C) | as above, an `overflow` check |
| signed `-x` at `MIN` (all widths) | **traps** since v1.0 (#40), outside `unsafe`; a negated literal is not checked | treated as undefined: must be proven not to happen, everywhere (conservative: costs proofs, never soundness) |
| `usize` `+ - *` | **traps** unless the exact result fits the target's width (32 or 64 bits; since 1.6); wrapping ones wrap at that width | checked in each world: in the 32-bit one the exact 64-bit result must also be at most `2^32 - 1` (see *Widths*) |
| `<<` `>>` (all widths) | **trap** on a count outside `[0, width)` (the width of `usize` is the target's), and signed `<<` on a value that doesn't fit (#149); `u8` / `u16` `<<` wraps; `>>` of a negative value is arithmetic | `bvshl` / `bvashr` / `bvlshr` at the type's width since 1.4 (#163); the count, and a signed `<<` fitting (`(x << n) >> n == x`), are trap facts; lowering must infer the value's type as the checker does |
| `& \| ^ ~` (all widths) | exact; `u8` / `u16` `~` wraps | `bvand` / `bvor` / `bvxor` / `bvnot` at the type's width since 1.4 (#163); `~` only where lowering infers the operand's type as the checker does |
| narrowing cast to a signed type | implementation-defined | a literal that fits the target type is that value; in a body (since 1.6, #247) a fresh value that equals the source when it fits the target type and is unknown otherwise (`usize` is compared through 64 bits); in a contract clause (since 1.6) the value, defined only when it fits: a goal must also show it fits (`@invariant(count <= cast(i64, pos))` holds once `pos` is bounded, and every length is at most `isize::MAX`), and an assumption never relies on the wrapped value |
| cast to an unsigned type | mod 2^N | `extract` / extension |
| widening cast | exact | sign or zero extension, by source signedness |

**Narrow integers** (#148, #149). C promotes `u8` / `u16` / `i8` / `i16`
operands to `int`, so before 1.3 their arithmetic was computed in `int`
and wrapped only when the value was stored, returned or passed (and
`u16 * u16` could overflow `int`, which is undefined). Since 1.3 every
operation on them is at the type's own width, like `u32` / `i32`: the C
converts each narrow result back to its type right away
(`((uint8_t)(a + b))`), and computes a `u16` product in `uint32_t`
(`((uint16_t)(((uint32_t)a) * ((uint32_t)b)))`), so it is never
undefined. A checked result (signed, and since 1.6 unsigned) is
converted back after its overflow check (or a proof that it can't
overflow), so it already fits; only a wrapping one (`@overflow(wrap)`)
is reduced by the conversion. VIR models all
of it as bitvector arithmetic at the type's width, which is exactly what
the C computes, in a comparison or a contract clause as much as in a
stored value. The conversion uses the type lowering infers for the left
operand, so, as for the overflow check, VIR refuses arithmetic where
that differs from the checker's type.

Trap facts are conditions under which an expression doesn't trap.
Definedness facts are conditions under which it isn't undefined. An
operation runs only after its operands, so its definedness fact applies
only when its operands didn't trap. `(MAX + 1) % y` is never undefined,
because the addition always traps first.

C evaluates the right side of `&&` and `||` only when the left side
doesn't decide the result. Before v1.0, lowering hoisted the right side's
overflow and division checks in front of the `if` that implements the
short circuit, so they ran either way; since v1.0 (#56) they run only
when the right side does. VIR follows the v1.0 lowering: the right side's
trap facts and definedness facts are guarded by the left side's value,
both where they are assumed and where a goal must meet them. Since 1.6,
in a body, a right side that calls a function or has a
safety check is lowered as `t := l; if l { <right side>; t := r }` (`if
!l` for `||`), so its calls and checks run only when C runs them:
`(i < n) && (vec::get(v, i) == c)` proves the bound, and `(d != 0) &&
((x / d) > k)` the division. (Until 1.3
a goal had to meet them unguarded. That was conservative, but it reported
inputs such as `y = 0` for `(y == 0) || ((x / y) > 0)` as
counterexamples, which they are not; #93.)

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

### Asserts, ghost code and loops (#22, #23)

```text
wp(assert e, Q)        = U(e) ∧ (T(e) ∧ e → Q)        (for any other goal)
wp(target assert e, _) = U(e) ∧ T(e) ∧ e              (its own obligation)
wp(ghost x := e, Q)    = U(e) ∧ T(e) ∧ Q[x := e]
wp(break, _)           = the continuation after the loop
wp(continue, _)        = wp(step, P)
wp(loop, Q)            = ∀ havoc. (facts ∧ I → U(c) ∧ (T(c) →
                           (c → wp(body; step, P)) ∧ (¬c → Q)))
```

- An `assert` is a goal at its point (an `@assert`, keyed by the
  statement's span, or a value flowing into a refined type, keyed by the
  value's span) and a fact for every other goal: its check traps if it
  fails, or it is proven. Statements after the target are irrelevant to
  it, and paths that `return` before it give `true`.
- `ghost` code may be erased from the C, so nothing is assumed about it:
  a goal after `ghost x := e` holds only if `e` can't trap and is
  defined.
- A loop havocs every variable its body or step may assign (a call can't
  change a local: functions that take addresses aren't modelled), then
  assumes the refinements of refined variables and every invariant `I`
  (each like an `assume`), in the order the C checks them at the head.
  `P` is `true`, or `U ∧ T ∧ I_k` for the preservation goal of invariant
  `k` (whose `break` and exit lead to `true`). The entry goal of `I_k` is
  `U ∧ T ∧ I_k` where the loop starts. An invariant VIR can't lower is not
  assumed, and an `@assert` it can't lower is left out (its check is
  never undefined: every operation in it is defined or traps). A loop
  without invariants is modelled the same way, with
  nothing assumed about what it havocs (#94); the interval tier infers
  ranges for those variables instead.
- A model of a VC that went through a havoc is a state the invariants
  allow, not necessarily a reachable one: it is reported as inconclusive
  (`runtime`), never as a counterexample.
- These proofs are about partial correctness. Termination is proven
  separately, by measures (#294, below).

### Termination measures (#294, RFC 0018, since 1.6)

A loop carries a measure (`Loop::decreases`): its `@decreases(m1, ...,
mk)` (`MeasureKind::Explicit`), or, when its condition is `lo < hi` /
`lo <= hi` (or `hi > lo`, `hi >= lo`, or the first conjunct of an `&&`
that is one), the gap `MeasureKind::Gap { lo, hi }`. A function carries
its own `@decreases`, over its parameters (`Function::decreases`). The
goals, each over a fresh copy `old` of the measure captured where an
iteration's body starts (or on entry):

```text
decreases_bound (loop)  ghost old := m at the body's start (m must be defined);
                        at every back edge: old_1 >= 0 ∧ ... ∧ old_k >= 0
decreases_step (loop)   old := m at the body's start;
                        at every back edge: m <lex old
                        (gap: lo >= lo0 ∧ hi <= hi0 ∧ (lo > lo0 ∨ hi < hi0))
decreases_call          ghost old := m on entry; at a call into the
                        function's call-graph cycle: old >= 0 ∧ m'[params := args] <lex old
```

`<lex` is: the first component that differs is smaller, at its type.
`break` and `return` lead to `true`; `continue` goes through the step.
The interval tier does not prove these; Z3 does. A loop's model went
through the loop's havoc, so it is a counterexample only when running the
function (`vir::eval::Evaluator::watch`) breaks the measure; see
`discharge/termination.rs`, which also holds the counted-loop rule that
proves counted loops without VIR.

### Refinements (#22)

A refined alias's predicate is lowered once over `self`
(`refinement_pred`) and instantiated at each use:

- **entry:** the refinement of each refined parameter is assumed (callers
  check or prove it at every direct call; a function that can be entered
  otherwise checks it on entry);
- **flows:** after `x := e` into a refined local, an `assert` of its
  predicate at the flow; before a call, every modelled argument is
  captured left to right and the refined ones asserted; a `return` from a
  function with a refined return type asserts the returned value; a
  struct-literal field of a refined type is captured and asserted before
  its statement (a check placed earlier is only stronger);
- **reads:** after a direct call to a function with a refined return
  type, its result is assumed to satisfy the predicate. Fields are not
  modelled, so nothing is assumed about refined fields;
- **loops:** a havocked refined variable keeps its refinement.

### Constants

An integer or `bool` constant is read by value (`MAX` as
`(_ bv100 32)`), so clauses, invariants and predicates that mention it
are modelled. Since 1.4 (#163) fastC evaluates every constant initializer
with the body's rules (`crate::consteval`): arithmetic, shifts, bitwise
operators, casts and references to other constants, at the declared
type's width. One that would trap (signed overflow, a zero divisor,
`MIN / -1`, a shift count out of range) is a compile-time error, the C
gets the folded value, and VIR reads that value. A `usize` / `isize`
constant is evaluated at 32 and at 64 bits and modelled only when both
agree (and it is below `2^32`); a cast to a signed type the value doesn't
fit (implementation-defined in C) is not evaluated, so that constant is
not modelled. Before 1.4 only constants whose initializer was a literal
were modelled. A slice constant bound to `bytes("...")` has that
length. Locals and parameters shadow constants. The proof cache key
includes every constant's value and every slice constant's length.

### Assumptions

- On entry, every `@requires` VIR can lower holds, and didn't trap. The
  entry check guarantees this at V1 and above. A clause VIR can't lower is
  simply not assumed.
- On entry, every refined parameter satisfies its refinement.
- Code that ran didn't trap (see the table above).
- After a direct call returns, the callee's `@ensures` clauses that
  qualify (see *Modular verification* below), with the callee's
  parameters bound to the arguments and `result` to the call's value.
  Otherwise a call's result is any value of its type, except that a
  refined return type's predicate holds. A call can't change a modelled
  local, because a function that takes an address isn't modelled. It
  can trap or not return, which only removes paths. A model of a VC that read a call's
  result is not necessarily an execution (the clauses need not pin the
  value down), and is reported as inconclusive (`runtime`), never as a
  counterexample (#93).

### Inconclusive

When VIR doesn't model a body, an `@ensures` is still sent to Z3 with
`result` unconstrained. That still proves clauses that hold for any
result, like `result == result`. A model then shows only that *some*
value violates the clause, not that the function returns it, so it is
reported as a runtime check, never "disproved". If such a body also
changes or shadows a parameter, the clause's parameters are unconstrained
too, and no `@requires` is assumed.

A call site in a caller VIR doesn't model falls back to the caller's
`@requires` alone. This needs the call not to sit in an `unsafe` block,
where arithmetic is unchecked, and, for an argument that reads a
parameter, the caller never to assign, shadow or take the address of a
parameter. An argument that reads no parameter (a constant, or a local
initialised to one and never assigned or borrowed) needs neither (since
1.6, #248). Otherwise the obligation isn't encoded, and the reason says
which of these failed.

## What is not modelled

A body is unmodelled, so its `@ensures` stay runtime checks (inconclusive,
never disproved), when it contains:

- (until 1.6) a loop (`while`, `for`) whose condition calls a function.
  Since 1.6 such a loop is lowered as `loop { <condition's
  calls>; if !cond { break } body }`, which is what C runs after the
  invariants hold.
- `switch`, `defer`, `unsafe` blocks, `break` / `continue` outside a
  modelled loop. (`if let` is modelled since 1.3; its scrutinee must be
  an expression whose variant VIR can lower. `match` is modelled since
  1.6.)
- `addr` / `addrm` of a variable VIR models (an integer, a `bool`, a
  slice, an `opt` / `res`), or of anything other than a variable or a
  field of one, since locals could alias. Since 1.6 (#245) the address of
  a variable whose type VIR does not model at all (a `Vec`, a `Str`, a
  struct, an array, a capability) is fine: a pointer to it can only
  change it, and VIR keeps no variable for it; so (#271) is the address
  of memory behind a reference (`addr(deref(s).data)`,
  `addrm(deref(g))`). An enum with payloads (RFC 0011) is modelled by
  its tag, so taking its address is not fine. And (#271) `f(addr(x))` /
  `f(addrm(x))` of a local VIR models is modelled when the address goes
  straight to a call whose result can hold no reference: the callee
  can't keep it (escape analysis), so after an `addrm` the call havocs
  `x`, and nothing else can reach it. Kept in a local (`let p =
  addrm(x);`) it still makes the body unmodelled.
- a name declared twice **at different types** (or by an `if let`), or a
  `let` shadowing a parameter at another type. Lowering to C types
  overflow checks through a flat name map, so reuse at another type could
  change a check's type. Since 1.6 the same name at the same
  type in two scopes (two `for (let i: usize = ..)` loops, a `let ch` in
  each branch) is modelled: VIR gives each declaration its own variable.
- an indirect call, or a call argument of a modelled type that VIR can't
  lower. (A call on the right of `&&` / `||` is modelled since 1.6
  , see above; a call in a specification is inlined, RFC
  0023; and (#271) an argument that is a call or a struct literal of a
  type VIR does not model, `f(str::make())`, is evaluated for its calls
  and checks, its value unknown.)
- generic functions. They are verified per instantiation, after mono,
  where they currently have no type table entry and stay unmodelled.

An expression is unmodelled if it uses globals, constants whose value
fastC doesn't evaluate, float arithmetic or conversions inside a
quantifier, a float converted to `usize`, `isize`, or any of the integer
cases the table above marks *not modelled*. A struct field read in a body
(`deref(w).next`, `p.x`) is, since 1.6, a fresh unknown
value of the field's type each time it is read, unless it is a place
behind a reference parameter (#271, below): then it is that place's
variable. In a contract clause a struct
field (other than a slice's or a container's `.len`) is still not
modelled. A struct literal returned or bound (`return Win { next: s,
bits: 0 };`) is evaluated field by field for its calls and checks.

Stores through a pointer, a field or an index (`deref(p) = ..`,
`p.x = ..`, `at(a, i) = ..`) are modelled since 1.4: they change no
modelled variable (VIR's variables are scalars and slice lengths, and a
modelled body takes no address), and an index store's bounds check is an
obligation like a read's. Before 1.4 a store left the body unmodelled.

## Places behind reference parameters (#271, since 1.6)

A function's state usually lives behind a reference parameter: `g:
mref(Guard)`, `n: mref(u32)`. The **places** there are variables:

- the pointee of a `ref(T)` / `mref(T)` of an integer or `bool`,
  `deref(n)` (SMT symbol `p.n/@`);
- each integer or `bool` field of a user struct behind one,
  `deref(g).tokens` or `g.tokens` (`p.g/@tokens`);
- the length of each `Vec` / `Deque` field, `deref(s).data.len` and
  `vec::len(addr(deref(s).data))` (`p.s/@data_len`).

Counterexamples name them as the source does (`deref(g).tokens=0`).

In an executable expression, a scalar field of a struct returned by
value (`next(p).start`) gets a fresh unknown value. VIR evaluates the
call first, including its argument checks and writes through mutable
references. Two calls need not return the same field. Bind the scalar
to a local to use that one value more than once.

- **On entry** every place is known: a `@requires` reads it, and a call
  site is an obligation against the caller's value.
- **In the body** a read is the variable, a write (`deref(g).tokens =
  e`) assigns it, and a call that gets the memory mutably (`g` itself, an
  `mref`; `addrm(deref(g))`; `addrm(deref(g).f)`) havocs the places it
  can reach (a container field's length changes as `vec::push`, `pop`,
  `clear`, ... change it). A store of the whole struct (`deref(g) =
  Guard { .. }`) havocs its places. A `@ensures` reads them at the
  `return`.
- **At a call**, the callee's places are VIR parameters after its
  declared ones, in a fixed order (parameter, then field), and the caller
  binds each to its own place behind the argument (`g`, `addr(deref(g))`,
  `addrm(deref(g))`) or to a local `x` for `addr(x)` / `addrm(x)`. Their
  values are not captured: a callee `@requires` reads them at the call,
  an assumed `@ensures` after it, so `guard_tick(g, ms)` then
  `guard_tick(g, ms)` proves the second call's `@requires(deref(g).tokens
  <= 10)` from the first call's `@ensures`. A `void` function's `@ensures`
  over places are assumed too.
- **Past the `@requires`** a parameter's places are tracked only when
  nothing else can change them (`lower::places_tracked`): the function
  has no `unsafe` code, never reassigns or shadows the parameter, has no
  other parameter that may reach the same memory (`may_alias`: a
  reference, slice or `own` whose pointee is the struct, holds it by
  value, or is held by it, as a pointer into a field is; any reference
  reachable from such a pointee; a raw or function pointer. Distinct
  objects overlap only if one holds the other, so `g: mref(Guard)` and
  `db: mref(Store)` are both tracked), and uses the
  parameter only as `deref(p)`, `p.f` / `deref(p).f`, or (itself, or its
  memory behind `addr` / `addrm`) directly as an argument of a call
  whose result can hold no reference. Otherwise its places are not seen
  past the `@requires`, and an `@ensures` over them stays a runtime check.

This trusts `unsafe` code (in a callee) not to write through memory it
reached from a `ref`, as for container lengths. A local struct's fields
are not places.

## Modular verification (#87)

Since 1.3, a call assumes the callee's postcondition, and a
precondition proven at every call site loses its entry check.

**Assuming a callee's `@ensures`.** After `d := f(a1, ..., an)`, the
caller assumes each clause `E` of `f` that qualifies, as
`assume E[params := a, result := d]` (the arguments are first captured
in temporaries, so `x = f(x)` reads the argument's old value). A clause
qualifies when it holds whenever execution continues past the call:

- `f` runs at V1 or above, so each clause is checked at every `return`
  of `f` unless it is proven (a V0 function checks nothing, so its
  clauses are never assumed);
- `f` never assigns or shadows a parameter and takes no address (the
  clause reads the parameters at the `return`, so only then does it say
  something about the arguments);
- `f` returns a value (a void function that falls off the end runs no
  `@ensures` check);
- `f` is neither generic nor `unsafe`, the call is direct (not through a
  local function pointer), and the clause can be lowered to VIR without
  an operation that could be undefined (a negation of `MIN` in an
  assumed clause would become a goal at every call).

A disproved clause still qualifies: its check stays at `f`'s `return`,
so a caller that relies on it never runs past a violation. The proof of
a recursive call assumes the function's own clauses (the usual
partial-correctness rule). Every obligation lists the clauses its model
assumes, with `holds_by: "proof"` or `"runtime_check"`, under `assumes`
in `discharge.json`.

This is sound by induction over the steps of one execution: every fact
a proof assumes (an entry `@requires`, a callee's `@ensures`, a trap
that didn't fire) was established earlier in the same execution, by a
check that stayed in or by a proof that itself only assumes earlier
facts.

**Removing an entry check.** A `@requires` clause of `f` loses its entry
check when all of these hold:

- static discharge is on (`--prove`, or `--level V2`/`V3` with Z3
  installed), `f` runs at V2 or V3, and the clause is not already proven
  outright;
- the program has at least one call to `f`, and the call-site obligation
  of the clause is proven at every one of them, by the interval or SMT
  tier (the syntactic tier folds constants with unbounded integers, so
  it counts only when the interval tier proves the same query), in a
  caller that runs at V2 or V3;
- `f` can't be entered any other way: it isn't the root `main`, its
  name appears nowhere except as the callee of a call (no function
  pointer can reach it), and no C header is emitted (`--emit-header`,
  and `fastc build`, which always emits one, keep every entry check).

This mirrors the rule for refined parameters (#22). Since 1.4 every
direct call has one obligation per callee clause, wherever it is and
whatever it contains (#169); one VIR can't encode is `runtime`, so the
entry check stays. (Until 1.4, calls in a `for` or `switch`, nested in
some expressions, or whose clause or arguments were outside a syntactic
subset, such as a `cast`, had no obligation at all; they kept the entry
check too, but V3 did not require them.) `discharge.json` marks the
clause `"runtime_check": false, "proven_at_call_sites": true`.

## Safety checks (#63, #88, #163)

fastC's C guards `+ - *` and negation with an overflow trap (signed,
and since 1.6 unsigned outside `@overflow(wrap)` functions: RFC 0033),
`/` and `%` with a zero-divisor trap (and, signed, a `MIN / -1`
trap, since 1.3, #149; one obligation covers both, and a proof removes
both), indexing a slice or an array with a bounds trap, and a shift with
a count trap and, signed `<<`, an overflow trap (one obligation, `kind:
"shift"`, since 1.4; a literal count below 8 has no count check). Since 1.3
, wherever VIR models
the operation exactly, it places `check@site` before the statement that
evaluates it. Each check is an obligation: does it never fire on a path
that reaches it?

```text
wp(check C, Q)          = Q                                (another goal)
wp(target check C, _)   = U(args) ∧ (T(args) → C)          (its own goal)
```

The operands' traps are assumed (they ran first); the check's own
condition is the goal. A proven check is removed at V2 and V3, and the C
computes the plain operation: `x + 1`, `n / d`, `-x`, `s.data[i]`, and
for a shift the same shift without its traps.
Nothing is removed at V0 or V1, or when static discharge is off. The
check is placed only for a span that names exactly one operation of the
function, and lowering removes it only when its own view of the
operation matches what was proven (the operation's type, the array's
length, the slice's name); any mismatch keeps the check. Checks inside contract clauses,
`@assert`, `@invariant` and refinement predicates always stay.

A loop condition's operations are checked where the C checks them, at the
head of every iteration (since 1.6, #403): their checks are the loop's
`check C*`, each a goal that must hold on entry and at every back edge
(given that it held at the head, and the invariants):

```text
wp(target head check C of loop, _) = (U ∧ (T → C)) at entry
                                     ∧ ∀ havoc. (facts ∧ I → U(c) ∧ (T(c) →
                                         (c → wp(body; step, U ∧ (T → C))) ∧ (¬c → true)))
```

Before 1.6 they were not checked at all, so their traps stayed (and a V3
function with one failed as a residual trap). A condition that calls a
function is lowered into the body (`loop { ...; if !c break; ... }`), with
its checks. (Until 1.6 an operation on the right of `&&` / `||` was also
checked as if it always ran; it is now checked only where it runs.)

**Index reads and stores.** `at(a, i)` as a value is modelled as a read
of any value of the element type, after the bounds check when the
length is known: an array's length (`arr(T, N)`, with `N` a literal or a
constant, also through `deref(p)` for `p: ref(arr(T, N))`), or since 1.4
the length of a slice VIR tracks by name (a parameter, a local or a
constant; #155). `cast(usize, i)` is in bounds when `i` is, on every
target, so the check is stated on `i` (an exact restatement for arrays;
for slices it can only ask more). The bound is compared exactly, as the
C compares it. An index store `at(a, i) = v` has the same check, before
`v` is evaluated (as in the C), and an index inside an expression VIR
doesn't otherwise lower (an element of struct type, say) still gets its
check. Before 1.6 two reads of the same element were not known to agree,
so a model of a body with a read was only inconclusive; since 1.6 the
elements of a slice VIR tracks are modelled (see *Slice elements and
quantifiers*), and only other element reads are unknown values.

Safety checks are reported apart from contract obligations, under
`checks` in `discharge.json`, with `"check_removed"`. They are never
"disproved": below V3 a check that may fire just stays in the C. At V3
(since 1.6, RFC 0014) an unproven one fails the build, unless
`[verification] allow_runtime_checks` accepts it; so does a V3 function
whose generated C keeps a trap no obligation describes (a body VIR does
not model, which has no list of checks, or one that can fall off its
end), see `crate::verify::residual_traps`. They are only generated when static discharge is on and the function
runs at V2 or V3, or is marked `@panics(never)` (since 1.5,
#179). In a `@panics(never)` function every safety check is a trap site
that must be proven, at any level, and an unproven one fails the build
with its ID and, when Z3 finds one, the inputs that make it fire; see
`crates/fastc/src/panics.rs`. A body VIR does not model has no list of
trap sites, so `@panics(never)` on it fails outright.

## Interval tier

Before Z3, an interval analysis over VIR (`vir/interval.rs`, #21) tries
each obligation. It needs no solver, and runs whenever static discharge
is on.

It tracks each integer as a range of values and each bool as "may be
true / may be false", and runs the body forward. It proves `@assert`s,
refinement flows, call sites and safety checks too, and gives up on ghost code that
might trap. A branch condition of the form `x op e`, `!c`, `a && b` or
`a || b` narrows the ranges on each side of an `if`, and the two sides
are joined afterwards.

A loop (#94) runs to a fixpoint at its head: each round assumes its
invariants (the C checks them there, or they were proven) and its
refined variables' facts, runs the condition, body and step, and joins
the state at the back edge into the head. A bound that keeps growing is
*widened* to the next threshold, a constant of the function or one more
or less than it, or else to the bound of the variable's type, so the
iteration ends. One *narrowing* round then takes back what widening
overshot, and is kept only if it is still a post-fixpoint. Goals in and
after the loop are checked from the final head state, which covers every
iteration. So a counted loop needs no invariant for bounds on its
counter: `while (i < n) { ...; i = i + 1; }` with `i` starting at 0 and
`@requires(n <= 100)` has `0 <= i <= 99` in the body. Functions that use
`usize` are analysed in both of its worlds.

The rules mirror the VC rules:

- code that ran didn't trap, so a signed result is clamped to its type;
- a goal must not trap;
- nothing may be undefined;
- the right side of `&&` / `||` is checked in the state before
  narrowing.

An obligation is proven when its goal is definitely true everywhere it
is checked. The analysis is relational only about `x < y` between two
variables that a branch condition, an `@assert` or a `@requires`
established (since 1.4), until either is assigned: that is what proves
`if (i < s.len) { at(s, i) }` and a `for` loop over a slice's indexes.
`result >= a` after `return a` goes to Z3.

Shifts and bitwise operators (since 1.4) follow the same rules: a
shift's count is assumed in range in code that ran, and must be in range
in a goal, and a signed `<<` must fit; `&`, `|`, `^` and `~` give the
bounds their operands allow.

Proofs report `"tier": "interval"`. `discharge.json` and `fastc prove`
show the tier distribution:
`"tiers": {"syntactic": .., "interval": .., "smt": ..}`, and
`fastc obligations --stats` prints the share each tier closed.

Every interval proof must also be a Z3 proof: `tests/vir.rs` checks that
on random functions, and on the examples (#94).

## Testing the verdicts

`tests/soundness_differential.rs` (#93) generates random programs,
proves them, and runs them compiled at V1 (every check kept) and at V2
and V3 (proven contract, safety and entry checks removed) on boundary
and random inputs, under UBSan. A proven check that fails, a difference
between the builds, undefined behaviour in
a function whose `@ensures` was proven, or a counterexample that runs
cleanly is a bug. See [testing.md](testing.md#soundness-testing).

**Reference evaluator** (since 1.5, #187). `src/vir/eval.rs` runs a VIR
function on concrete inputs with the semantics above: integers are exact
values of their type, `+ - *`, negation, `/` and `%` trap where this page
says (unsigned `+ - *` and `-x` too, since 1.6; division truncates),
wrapping operations wrap at their width (`usize` at 64 bits), shifts trap outside `[0, width)`, `@requires` are
checked on entry, `@ensures` at every `return`, and `@assert`s,
refinement flows and invariants where they stand, quantifiers by their
loop (since 1.6), and slice elements when the run is given them. An
`assume` that is
not a `@requires` (a callee's `@ensures`, a refined return value) must
hold whenever it is reached: a false one is a bug in VIR itself. A value
VIR leaves unconstrained (an element read, an `opt` payload, a call to a
function without a modelled body) is unknown, and a run that reads one
is undecided. The harness compares every run with the C at V1. A
`check` is a goal, not an execution (VIR places it before the
statement, even when its operation is on the right of `&&`), so the
evaluator never traps on one; an `unproven` check, an index out of
range, or an argument VIR doesn't model means the C may stop where the
evaluator doesn't, and such a run is compared only when both agree.

**Formal semantics** (#234, [RFC 0013](rfcs/0013-verified-compiler.md),
since 1.6). `formal/` states the semantics above in the Rocq
Prover: the integer model at `usize` width 32 and 64, expressions as a
function, and statements, loops, calls and contracts as a big-step
relation. The relation is nondeterministic exactly where VIR leaves the C
open: a call VIR doesn't model returns any value of its type or traps (a
call to a function VIR models stores exactly what the callee returns,
since #234's proof of calls); an
argument VIR doesn't model may trap; and a bounds check placed early, or
one VIR can't state, may fire. It is proven that the integer model is closed
and that well-typed expressions never get stuck. An executable evaluator,
transcribed from `src/vir/eval.rs` and extracted from Rocq, is proven to
answer only behaviours the relation allows.
`formal_evaluator_agrees_with_vir_eval` runs it next to the reference
evaluator on the generator's programs (VIR is passed as S-expressions,
`src/vir/sexp.rs`) and requires the same answer on every run. The verification
conditions and the tiers are not formalised yet. When `return e` returns
a value the evaluator doesn't know, `result` is bound to that unknown
value, so a clause that reads it is unknown, or a trap if its other side
traps first. Before #234, `result` was left unbound. Since 1.6 (RFC 0033)
both the Rocq and the HOL4 semantics (`formal-hol4/`) trap on unsigned
`+ - *` that doesn't fit and on unsigned `-x` of anything but 0, as the
evaluator does, and both have the wrapping operation (`EWrap`, modulo
2^N, never a trap), so a function with one (`@overflow(wrap)`) is run by
the formal differential tests like any other.

## Suggestions

For a disproved `@ensures` on a modelled body, fastC runs the body
symbolically. That gives each `return` as path conditions plus a returned
expression, over the parameters' entry values. Each path contributes
`!c1 || ... || G[result := e]`. Paths are then dropped one at a time
while Z3 still confirms the rest proves the goal. The suggestion is
offered only if Z3 confirms it, and only if it is satisfiable together
with the existing `@requires`.
