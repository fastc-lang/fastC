# RFC: Escape analysis for references, and read-only prelude struct fields

- Author(s): fastC maintainers
- Discussion: [#207](https://github.com/fastc-lang/fastC/issues/207) (THREAT_MODEL hole 11), [#208](https://github.com/fastc-lang/fastC/issues/208) (hole 9)
- Status: draft (implemented for 1.5 on the `feat/escape-analysis` branch for review)

## Summary

Two checks close the two known holes through which safe fastC code could reach freed or out-of-bounds memory:

1. **Escape analysis (#207).** A reference (`ref(T)`, `mref(T)`, or a slice) that may point to a local of a function may not outlive that local. It may not be returned, stored in memory the caller owns, stored in a local declared in an enclosing scope, or passed to a call that could store it in such a place. No lifetime annotations are added: a function may return a reference derived from its parameters, and each caller treats the result as derived from all of the arguments it passed.
2. **Read-only prelude struct fields (#208).** Outside the prelude, the fields of `Vec`, `HashMap`, `Deque`, `regex::Regex` (and any other prelude struct that holds a raw pointer) can be read but not assigned, not borrowed with `addrm`, and the struct can't be built with a struct literal. `unsafe` code is exempt.

<!-- doc-test: expect-error "returns a reference to local `x`" -->
```fastc
fn f() -> ref(i32) {
    let x: i32 = 7;
    return addr(x);       // error
}

fn main() -> i32 {
    return deref(f());
}
```

<!-- doc-test: expect-error "cannot assign to field `len` of `Vec`" -->
```fastc
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    v.len = cast(usize, 100);   // error
    vec::release(addrm(v));
    return 0;
}
```

## Motivation

Both programs above compiled in 1.4. The first returns a dangling pointer, and AddressSanitizer reports a stack use-after-return. The second makes every later `vec::` call (including `vec::get`'s bounds contract from #197) read past the allocation. Both are in THREAT_MODEL.md as known holes (11 and 9), and the README rates fastC's memory safety as "partial" because of them.

The adversary in THREAT_MODEL.md is an implementation author, often an agent, whose code a reviewer doesn't read line by line. A dangling reference is the kind of bug that gets past such a review: it looks like ordinary code, usually works in tests, and fails far from the cause. The compiler should reject it, with a diagnostic precise enough for an agent to repair the code.

## Design

### Provenance

The check runs per function, after type checking, on the typed AST. Each value that can hold a reference has a **provenance**: the set of places its references may point to. A place is one of:

- **a local** of the function: a `let`, `if let` or `for` binding, or a *parameter*. A by-value parameter is the callee's own storage, so `addr(x)` of a parameter `x: i32` is a reference to a local;
- **the caller**: anything reachable from the references the function received in its parameters;
- **global**: static data (`bytes("...")`, `cstr("...")`, constants), and memory behind a raw pointer, which only `unsafe` code can dereference.

Provenance flows through `let`, assignment, `addr` / `addrm` (the place's storage), `deref` and field access through a reference (what the pointed-to place holds), `at` on arrays (the array's storage) and slices (what the slice points to), `some` / `ok` / `err` / `unwrap_or`, `if let` bindings, struct literals, `cast`, and calls (below). The analysis is:

- **flow-insensitive**: a local's provenance is the union of everything ever stored in it. It runs to a fixpoint per function, which terminates because the sets only grow.
- **field-insensitive**: a struct local's references are one set.
- **type-directed**: an expression whose type can't hold a reference (an integer, a bool, an enum, a raw pointer, a struct with no reference field) has no provenance. Without this, `return deref(addr(x));` or `return vec::len(addr(v));` would be rejected.

### The rule

A reference whose provenance includes a local `x` may not:

| Escape | Diagnostic |
|---|---|
| be returned, also inside a struct, `opt` or `res` | `returns a reference to local `x`, which does not outlive this function` |
| be stored through a parameter's reference (`p.r = addr(x)` with `p: mref(H)`), or through memory reached by a raw pointer | `stores a reference to local `x` into memory the caller owns (reachable from a parameter)` / `... into memory that outlives this function` |
| be stored in a local `r` declared in an enclosing scope | `stores a reference to local `x` in `r`, which outlives it` |
| be passed to a call that could store it in any of those places | `this call to `f` may store a reference to local `x` ...` |

Returning or storing references derived from parameters is allowed: they point into memory the caller owns, which outlives the call.

### Calls

A function signature says nothing about which parameter a returned reference comes from. Instead of annotations, the rule is applied on both sides:

- **Callee:** a function may return only references with caller or global provenance: derived from its parameters, or static. It can't return a reference to its own locals.
- **Caller:** the result of a call may point to anything its arguments' references reach (all of them, not only one). If the caller passed `addr(x)` of a local `x`, the result is treated as possibly pointing to `x`.

So `fn first(a: ref(P), b: ref(P)) -> ref(i32)` needs no annotation, and

<!-- doc-test: expect-error "returns a reference to local `local`" -->
```fastc
struct P {
    a: i32,
    b: i32,
}

fn first(a: ref(P), b: ref(P)) -> ref(i32) {
    return addr(a.a);
}

fn f(p: ref(P)) -> ref(i32) {
    let local: P = P { a: 1, b: 2 };
    return first(p, addr(local));   // error: the result may point to `local`
}

fn main() -> i32 {
    let p: P = P { a: 3, b: 4 };
    return deref(f(addr(p)));
}
```

is rejected even if `first` in fact returns a reference into `a`. That is the one imprecision of not having annotations; it was not hit by any program we measured (see below).

A call may also **store** its arguments' references: `vec::push(addrm(v), addr(x))` with `v: Vec[ref(i32)]` stores `addr(x)` in `v`'s buffer. The caller treats every argument through which the callee could write a reference (an `mref`, or a slice, to a value whose type can hold references) as a target of everything the other arguments reach. With `v` a local declared in the same scope as `x`, that is fine; with `v` declared in an outer scope, or a parameter, it is an error. An argument through which nothing can be written (`mref(Str)`, `mref(Vec[u8])`, `ref(T)` of anything without an `mref` inside) is not a target, so `str::push_cstr(addrm(out), ...)` with a buffer declared in a loop body is accepted.

### Generic functions

Generic functions are checked once, before monomorphisation, with their type parameters opaque: a value of type `T` may hold references (so its provenance is tracked), but the function can't write through it, since it can't know `T` is an `mref`. For that to be sound, a type argument may not hold a writable reference: `vec::new(addrm(h))` with `h: H` and `H` holding references is an error (`type argument `T = mref(H)` holds a writable reference to memory that holds references`). Type arguments such as `ref(T)`, `Vec[ref(i32)]` and `mref(i32)` are fine.

### Closures

fastC closures capture only literals (desugar inlines them) and are lifted to top-level functions, so they can't capture a reference. A lifted closure is checked like any other function. If closures ever capture by reference, they need this rule extended (a closure value capturing a local reference has that local's provenance).

### Read-only prelude struct fields

A **sealed** struct is a struct declared in the prelude that has a raw-pointer field (today `Vec`, `HashMap`, `Deque`, and the regex engine's private `Parser` and `Vm`), or is in a short explicit list (`regex::Regex`, whose instruction count and jump targets index its `code`). Outside the prelude:

- `s.f = v` (also `p.f = v` through a `ref`/`mref`, and in `for` steps) is an error: `cannot assign to field `len` of `Vec`: its fields are read-only outside the prelude`;
- `addrm(s.f)` is an error: `cannot take a mutable reference to field ...`;
- a struct literal `Vec { ... }` is an error: `cannot build a `Vec` with a struct literal outside the prelude`;
- reading a field (`v.len`) stays allowed, and so do whole-value assignment (`v = w;`) and `addrm(v)`;
- `unsafe` blocks and `unsafe fn`s are exempt: building a `Vec` around a buffer from C is a legitimate FFI need, and `unsafe` is where fastC already puts code whose invariants the compiler doesn't check. Such code is listed by `fastc review` like any other `unsafe` block.

Code is "in the prelude" when its span is in the prelude's source (spans start at `PRELUDE_BASE`), which user code can't produce. `Str`, `HashSet`, `Duration`, `Match`, `Uuid` and other plain data structs are not sealed: their fields can't break memory safety (a `Str`'s only field is a whole `Vec`, and a `HashSet`'s a whole `HashMap`, which can only be replaced by another valid one), and code does build them with literals (`Str { data: bytes }` in fastc-core-base64, `Match { ... }` in fastc-core-regex).

This is deliberately not general field privacy. Privacy for user modules (`pub` fields, module-scoped visibility, what a package exports) is a language design question with its own trade-offs and deserves its own RFC. The prelude is the only code today whose memory safety depends on struct invariants that safe code could break.

### Use after `vec::release`

`vec::release` now leaves the vec empty (null buffer, `len` and `cap` 0), so a use after release traps on `vec::get`'s bounds contract, a `push` allocates a new buffer, and a second release frees nothing, instead of touching freed memory.

## Verification and soundness

The argument, in brief:

1. Every place a reference can point to is a local, the caller's memory or global memory, and every reference-holding value's provenance over-approximates where its references point (by induction over the expression forms above; a type the pass can't see is treated as able to hold references, and an argument of unknown type as writable).
2. A local `r` only ever holds references to locals declared at its own depth or outside it (each store into it is checked). Any two locals visible at one point are on one chain of nested scopes, so a local at a smaller or equal depth lives at least as long.
3. A function returns, and stores into caller or global memory, only references with caller or global provenance. By induction over the call graph, a call's result and anything it stores point only to what its arguments reach, or to global memory, which the caller's check of the call accounts for.
4. Generic bodies can't write through a type parameter, and no type argument makes that untrue.

So in a program with no `unsafe` code and no `extern` functions, no reference outlives the local it points to. The verifier (VIR, discharge) is unaffected: it already refuses to model bodies that take addresses.

What this does **not** cover, and THREAT_MODEL.md states:

- **Heap use-after-free through copies.** A `Vec` (and `HashMap`, `Str`) is a plain struct, copied by assignment. `let w: Vec[i32] = v; vec::release(addrm(v));` leaves `w` pointing at the freed buffer. Fixing that needs move semantics or `Drop`, tracked in [#217](https://github.com/fastc-lang/fastC/issues/217) and addressed by [RFC 0008](0008-heap-ownership.md) (move semantics for owning values).
- **The `mem` module's raw-pointer functions** (`mem::alloc`, `mem::resize`, `mem::free_bytes`) are safe to call, and safe code can make a raw pointer from a reference (`cast(rawm(u8), addrm(x))`) or read a `Vec`'s `data`, so safe code can free memory it doesn't own. Also #217; RFC 0008 makes them, and reference-to-raw casts, `unsafe`.
- **`unsafe` code and C.** A raw pointer made from a reference is not tracked; dereferencing it needs `unsafe`. C code reached through `extern` can keep a pointer it was given.

## Fit with DIRECTION.md

- *Soundness over completeness*: the rule rejects when unsure (unknown types, the union-of-arguments call rule) rather than accept a dangling reference.
- *Readable signatures*: no lifetime parameters. A reviewer reads `fn f(a: ref(T)) -> ref(U)` and knows the result points into what the caller passed.
- *Machine-readable diagnostics*: each rejected pattern has one diagnostic with a hint that names the fix (return the value, take the reference from the caller, declare the local in the outer scope, use the `vec::` API).
- *Not a large language*: no new syntax.
- *Honesty in claims*: the README's memory-safety row stays "partial" while the heap holes above remain.

## Compatibility

Stricter checks: programs that relied on a reference escaping, or on writing `Vec` / `HashMap` fields, no longer compile. Every rejected escape was undefined behaviour in the generated C, and every rejected field write could make the prelude read or write out of bounds, so these are soundness fixes that ship in the next minor under [VERSIONING.md](../../VERSIONING.md). Migration:

- a returned reference to a local: return the value instead, or take the storage from the caller as an `mref` parameter;
- a reference stored in an outer-scope local: declare the referenced local in the outer scope;
- a reference stored through a parameter: store the value, or have the caller pass a reference it owns;
- `v.len = n` and the like: use `vec::clear`, `vec::pop`, `vec::push`; a `Vec` built with a literal: `vec::with_capacity` / `vec::new`; for a buffer from C, build it inside `unsafe`.

Measured on 1.5's corpus: none of the 110 programs in `examples/`, the 35 in `benchmarks/` (agent-harness reference solutions included), the 4 in `assets/`, the 11 fastc-core packages (each `src/lib.fc`, and their 13 example and test programs built as dependents of the package), the 374 documentation examples (`doc_guides`), the skill's examples, or the prelude itself is rejected by the new checks.

Measured on generated programs (`tests/escape_soundness.rs`, 300 seeds, written to move references around and often to let them escape): 154 accepted, and none of them trips AddressSanitizer; 146 rejected. Built with the check switched off (a local experiment, not a compiler option), 97 of the rejected programs do touch a dead stack slot on the inputs `main` gives them; the other 49 are rejections the run doesn't confirm (the escape is on a branch not taken, the dangling reference is never read, or the rule is conservative, e.g. a call's result treated as pointing into every argument).

## Cost

One linear walk per function, repeated to a fixpoint (in practice two or three passes), over sets bounded by the function's number of locals. No measurable change in `fastc check` time on the examples. About 900 lines of compiler code, no new syntax, no new JSON fields: the diagnostics use the existing type-error format.

## Alternatives

- **Rust-style lifetimes.** Sound and precise, but they add syntax and inference that agents and reviewers must handle, which conflicts with "not a large language". The measured corpus needs none of their precision.
- **Lifetime elision with annotations** (if a function has exactly one reference parameter its result is tied to it; otherwise require an annotation). Considered as the baseline. Tying the result to all arguments at the call site gives the same safety without annotations, and its extra rejections did not occur in the corpus.
- **Forbid references in struct fields, `opt`, `res` and returns.** Simple, but it rejects common correct code (`fn pick(p: ref(P)) -> ref(i32)`, iterators, parsers holding a `slice`).
- **Runtime checks.** Not possible for stack memory without a runtime and fat pointers, which fastC rules out.
- **General field privacy** for #208. The right long-term answer for user libraries, but it needs its own design (visibility across modules and packages); sealing the prelude's invariant-carrying structs closes the hole now.

## Unresolved questions

- Should sealed fields be opt-in for user structs (`@sealed`), or should general field privacy come first?
- Should the call rule be refined by types (an argument whose type can't produce the result type isn't a source)? Not needed by the corpus so far.
- Move semantics or `Drop` for `Vec` / `HashMap` / `Str` to close the copy-then-release hole (#217): move semantics in [RFC 0008](0008-heap-ownership.md).
