# RFC: An `mref` is exclusive (a no-alias rule for mutable references)

- Author(s): fastC maintainers
- Discussion: [#286](https://github.com/fastc-lang/fastC/issues/286); motivation from the hard agent tasks ([#281](https://github.com/fastc-lang/fastC/pull/281), `benchmarks/agent-tasks-hard/RESULTS.md`, "The remaining gap")
- Status: draft (implemented for 1.6 on the `feat/no-alias-mref` branch for review)

## Summary

`mref(T)` has always been documented as "mutable reference with exclusive access", but nothing enforced it. From 1.6 the compiler does: while an `mref` to a place `x` (or anything derived from it) is in use in a call or held by a live binding, no other `ref` / `mref` to `x`, or to anything reachable from `x`, may exist. `ref`s may be shared. The check is lexical and per call, needs no annotations, and reuses RFC 0007's provenance analysis. In return the verifier may assume that distinct `mref` parameters don't alias each other or any `ref` parameter, and VIR tracks the lengths of `ref` container parameters across writes through `mref` parameters.

<!-- doc-test: expect-error "exclusive" -->
```fastc
fn grow(v: ref(Vec[i32]), w: mref(Vec[i32])) -> usize {
    vec::push(w, 1);
    return vec::len(v);
}

fn main() -> i32 {
    let x: Vec[i32] = vec::new(0);
    let n: usize = grow(addr(x), addrm(x));   // error since 1.6
    vec::release(addrm(x));
    return cast(i32, n);
}
```

## Motivation

The hard agent tasks (#281) measure what an agent pays to get a correct, V3-verified solution in fastC against C and Rust. Vector parsers (h2 TLV, h3 CSV, h7 base64) cost about twice what C costs. The largest single cause is that a function shaped like

```fastc
@ensures(result >= -1)
fn decode(input: ref(Vec[u8]), out: mref(Vec[u8])) -> i64 {
    vec::clear(out);
    let n = vec::len(input);
    let i: usize = 0;
    @invariant(i <= n)
    while i < n {
        vec::push(out, vec::get(input, i));   // index bound: i < len(input)?
        i += 1;
    }
    return 0;
}

fn main() -> i32 {
    let a: Vec[u8] = vec::new(cast(u8, 0));
    let b: Vec[u8] = vec::new(cast(u8, 0));
    discard(decode(addr(a), addrm(b)));
    vec::release(addrm(a));
    vec::release(addrm(b));
    return 0;
}
```

can't be proven: fastC allowed `decode(addr(v), addrm(v))`, so every `vec::push(out, ...)` might grow `input`, and the verifier (which models a `ref(Vec[T])` parameter by its length since 1.6, #245) had to forget `input`'s length after each write. Agents worked around it by moving every read of `input` into a helper that takes no `mref`, by passing the length separately, or by giving up on V3. One agent solution from the #242 runs does trap when both arguments are the same vector, and the aliasing call is legal.

The same hole shows up as plain bugs. `vec::extend(addrm(v), addr(v))` reads the buffer it grows; the prelude works around it by hand (`extend` reserves first), user code doesn't. `str::push_str(addrm(s), addr(s))` is the same.

1.6 is the last release in which the language may change before the 2.0 grammar freeze (#244), and this is a stricter rule, so it has to land now.

## Design

### Places, loans and kinds

A **place** is a path: a root followed by field names. Roots are

- a local of the function (a `let`, `if let` or `for` binding, or a by-value parameter's own storage), and
- the **region** of a parameter: everything reachable from the references it holds, as one unit.

Two places **overlap** when one path is a prefix of the other, so `p.a` and `p.b` are disjoint and `p` overlaps both. An index (`at(a, i)`) is the whole array: elements are not told apart. A region has no paths into what its references point to: a callee may have copied a reference from one field of a struct to another, so `deref(p).r` and `deref(p).w` read from a parameter `p` both stand for the whole region.

Every reference value carries the set of places it may reach (its **loans**). This is RFC 0007's provenance, refined from "which local" to "which path": loans flow through `let`, assignment, `addr` / `addrm`, `deref`, field access, `at`, `some` / `ok` / `err` / `unwrap_or`, `if let`, struct literals, `cast` and calls. As in RFC 0007 the analysis is flow-insensitive (a local's loans are the union of everything ever stored in it), field-insensitive for what a local holds, type-directed (a value whose type holds no reference has no loans), and runs to a fixpoint per function. A call's result may reach anything its arguments reach, and a call may store what one argument reaches through another argument it can write through.

Each loan has a **kind**. A value can **write** through what it reaches when its type contains an `mref` (through structs, `opt`, `res`, arrays and generic arguments). `addrm(x)` makes a writable loan, `addr(x)` a read-only one, and a value whose type can't write makes all its loans read-only (an `mref` stored in a struct that is read through a `ref(H)` still writes; a `ref(i32)` read out of an `mref(H)` doesn't). An `mref` passed where the callee expects a `ref` only reads. Slices and raw pointers are outside the rule: slices can only view static data (`bytes("...")`) or memory from `unsafe` code, and raw pointers need `unsafe` to use.

Each loan also remembers the **borrow** it comes from: an `addr` / `addrm` expression of a place in the function's own storage, or a parameter. A reference derived from another (`addr(deref(m).f)`, a copy of `m`, a call's result) keeps its family.

### The rule

1. **Calls.** No two arguments of one call (the receiver of a method call included) may reach overlapping places when either can write through them. The same holds for the fields of one struct literal.

   | Rejected | Accepted |
   |---|---|
   | `f(addr(v), addrm(v))` | `f(addr(v), addrm(w))` |
   | `swap(addrm(x), addrm(x))`, `f(m, m)` for an `mref` `m` | `f(addr(v), addr(v))` |
   | `vec::extend(addrm(v), addr(v))` | `add(addrm(p.a), addr(p.b))` |
   | `g(addr(b.items), addrm(b))` (a field beside its struct) | `vec::push(addrm(v), vec::get(addr(v), 0))` (the argument is a value) |
   | `let r = addr(x); f(r, addrm(x));` (through a local) | `f(m); g(m);` (an `mref` passed on, call after call) |
   | `f(pass(addr(x)), addrm(x))` (through a call's result) | `vec::push(addrm(ms), addrm(y))` (storing an `mref` in a container) |
   | `H { input: addr(v), out: addrm(v) }` | |
   | `set(p, addr(p.a))` inside `fn f(p: mref(P))` | `set(addrm(p.b), addr(p.a))` |

   What locals hold is a union over the whole function, so it includes what a call itself stores (`vec::push(addrm(refs), addrm(x))` puts `x` in `refs`): a loan from a borrow written in the call's own arguments, met again through what another argument holds, is that store, not an alias.

2. **Bindings.** A new borrow (`addr` / `addrm` of a place in the function's own storage) may not overlap a loan of another family held by a local that is still used: in a later statement of its scope, in a `defer` of it, or anywhere in a loop inside its scope that encloses the borrow (the next iteration). Either loan must be able to write for a conflict.

   ```fastc
   fn bump(x: mref(i32)) -> void {
       if (deref(x) == 2147483647) {
           return;
       }
       deref(x) = deref(x) + 1;
   }

   fn main() -> i32 {
       let x: i32 = 1;
       let r: ref(i32) = addr(x);
       let seen: i32 = deref(r);   // last use of `r`
       bump(addrm(x));             // fine: `r` is no longer used
       if ((x == 2) && (seen == 1)) {
           return 0;
       }
       return 1;
   }
   ```

   `let r = addr(x); bump(addrm(x)); return deref(r);` is rejected. A local's own declaration or assignment is not compared with what it already holds (the union includes the value being replaced). References derived from an `mref` (`let r = addr(deref(m).a);`) may be used together with it; passing both to one call is still rule 1.

That is "lexical": no lifetimes, no regions in types, no annotations. A borrow lives for its statement; a local's references live until its last use in the source, extended over loops.

### Struct fields, slices, `Vec` elements

- **Struct fields** are paths: `addrm(p.a)` beside `addr(p.b)` is fine, beside `addr(p)` it is not. Through a reference parameter, fields of the pointee are paths too (`deref(p).a`), but what the pointee's references point to is one region.
- **`Vec` elements** have no paths: safe code can't hold a reference into a container's buffer (elements are read by copy, `vec::get_clone`, or taken out), so a `Vec` is one place. A reference stored *in* a `Vec` (`Vec[ref(i32)]`) is tracked like a reference stored in a struct.
- **Slices** are outside the rule: they are shared, writable views (like a C array) that safe code can only make from static data or get from `unsafe` code. The verifier models a slice by its length, which never changes, so aliasing between slices can't change any fact it uses.
- **Arrays**: an index is the whole array.

### Closures and function values

fastC closures capture only literals (desugar inlines them) and are lifted to top-level functions, so a closure is checked like any other function and can't smuggle a reference past the rule. A call through a function value is checked like a direct call (`f(x, x)` with `f: fn(mref(i32), mref(i32)) -> void` is rejected). If closures ever capture by reference, a closure value has its captures' loans, and this rule applies to them.

### Generic functions

Generic functions are checked once, before monomorphisation. As in RFC 0007 they can't write through a value of a type parameter `T` (they don't know it is an `mref`), so `T` values count as read-only there, and a generic body may hold two copies of one `T` (`vec::push(v, x); vec::push(v, x);`). Where an instantiation makes `T` an `mref`, the copies come back out through calls whose results the caller checks like any other reference. Inside a generic body, two copies of one `T` can only reach parameters of the same type, never the `ref` / `mref` pair the verifier relies on. Calls *to* a generic function are checked with the instantiated argument types: `swap[T](addrm(x), addrm(x))` is rejected.

### `unsafe` and FFI

`unsafe` blocks and `unsafe fn`s are exempt: nothing in them is reported (their references still flow into what is tracked). Code there, and C code calling fastC functions, must keep the rule for the references it creates, because the verifier assumes it in every callee. THREAT_MODEL.md lists this under *Escape hatches* and Known holes 15, and the adversarial corpus pins the consequence (a false proof when an `unsafe` block passes `addr(x)` beside `addrm(x)`).

### Diagnostics

Each is a type error with a fix hint, and the message itself says "an `mref` is exclusive", so an agent that never read the rule learns it from the first rejection:

- `this call to `grow` gets an `mref` to `x` (argument 2 `addrm(x)`) and another reference to it (argument 1 `addr(x)`): an `mref` is exclusive`. Hint: pass only the `mref` (the callee can read through it); or copy what the other argument needs first (`let n = vec::len(addr(v));`, `let c = vec::clone(addr(v));`); or borrow disjoint fields.
- `this struct literal gets an `mref` to `v` (field `out` `addrm(v)`) and another reference to it (field `input` `addr(v)`): an `mref` is exclusive`.
- ``addrm(x)` while `r` still holds a reference to `x` (used again at line 8): an `mref` is exclusive`. Hint: finish using `r` first, or take `r` again after the change.
- ``addr(x)` while `m` holds an `mref` to `x` (used again at line 5): an `mref` is exclusive`. Hint: read through `m` itself, or finish with `m` first.

No new syntax, no new JSON fields: the diagnostics use the existing type-error format (`E_TYPE`).

## Verification and soundness

### What the verifier may assume

In a function with no `unsafe` code: **two parameters, at least one of which can write through what it reaches, reach disjoint memory.** In particular distinct `mref` parameters don't alias each other or any `ref` parameter, and nothing a `ref` parameter reaches can change while the function runs except through itself, which can't write. (fastC has no mutable globals, so a mutable route to a parameter's memory could only arrive through another parameter.)

The argument, by induction over calls: every call made outside `unsafe` code passes arguments whose writable loans don't overlap the other arguments' loans (rule 1), and loans over-approximate what each argument reaches (by RFC 0007's induction over expression forms, with the region abstraction for what parameters reach; a parameter's own region is as disjoint from the other parameters' regions as the caller's arguments were). A function's parameters are its caller's arguments.

The assumption does not extend to: raw pointers (outside the rule; a raw pointer parameter can't be counted as disjoint from anything); function values (a C function pointer may hold state); calls made in `unsafe` code or from C; and a function with `unsafe` code of its own.

### How VIR uses it

Since #245 VIR models a `ref(Vec[T])` / `ref(Deque[T])` parameter by its length, but only used the length after entry when nothing else the function receives could change it. Before this RFC that excluded every function with an `mref` parameter that might reach a `Vec[T]` (an `mref(Vec[T])` of the same element type, an `mref` to a user struct, ...). Now a `ref` container keeps its entry length beside any parameter whose type the rule **covers** (`vir::collect_alias_covered`): references, primitives, `opt` / `res` / arrays of them, enums, slices of primitives, the prelude's types (whose raw-pointer fields are their own buffers, written only by the trusted prelude), and user structs made only of these. A raw pointer, a function value, or a struct holding either still makes the length untracked, and so does `unsafe` code in the function. The change in VIR is additive: one more case in which a length counts as stable (`vir::lower::unstable_lens`), and a set of covered types in `vir::Ctx`.

VIR does not model container contents. When it does (specs over data, #270 / #271), the same assumption lets it track a `ref` parameter's contents independently of writes through `mref` parameters; `mref` parameters' own lengths and contents can then be tracked from entry through the calls that receive them, since nothing else can reach them.

### Soundness nets

- **Generated programs** (`tests/noalias_soundness.rs`): a seeded generator writes programs that pass integers, structs, `Vec`s and references to them (directly, through locals, through a struct holding a reference, laundered through calls) to *probes*, functions that detect at runtime whether their `ref` and `mref` parameters overlap (they change the memory behind the `mref` and watch the other parameter, then undo the change), and to forwarders that call probes with references derived from their own parameters. Every accepted program is built with AddressSanitizer and UBSan and must exit 0 with no report. On 300 seeds: 119 accepted, none aliased and none tripped a sanitizer; 181 rejected. Of the rejected programs whose only rejections are in `main`, built again with `main`'s body in `unsafe` (exempt) and run, 70 do alias at runtime and 30 don't (the rule is conservative: a live local's reference that is never used to read the changed value, or a reference reaching a whole region).
- **Hand-written attacks** in the adversarial corpus: the alias through a local, a returned reference, an enclosing struct, and one built inside a callee (two fields of one struct set to the same vector) are stopped by the compiler; a raw pointer beside a `ref` container is stopped by the verifier (the length is not assumed stable); and an aliasing call in `unsafe` code is the documented hole.
- **Fault injection**: five planted faults in the check (call rule off, binding rule off, a `ref` never conflicting with an `mref`, a field never overlapping its struct, references held in locals reaching nothing) and one in VIR (a raw pointer parameter counted as covered). Each is caught by the tests above.
- **Fuzzing**: the `check_no_panic` target runs the new pass on every input; seeded with `examples/`, the corpus cases above and generated programs, 9 minutes (3,017 inputs, each type-checked with the whole prelude) found no panic.

## Fit with DIRECTION.md

- *Soundness over completeness*: the rule rejects when unsure (union over a function, a parameter's region as one unit), and the verifier relies on it only where it is enforced.
- *Readable signatures, not a large language*: no lifetimes, no annotations, no new syntax. `mref` already meant "exclusive"; now it is true.
- *Machine-readable diagnostics*: every rejection says "an `mref` is exclusive", names both arguments, and carries a fix an agent can apply.
- *Agents first*: the rule removes the workarounds agents wrote to get vector parsers proven, and the error text teaches it.

## Compatibility

A stricter check. Every rejected call could already make a proof about the callee unsound (since #245) or, like `vec::extend(addrm(v), addr(v))`, behave in a way the callee didn't expect. Under [VERSIONING.md](../../VERSIONING.md) a soundness fix ships in the next minor; it lands in 1.6, before the 2.0 freeze.

Measured (on the `feat/no-alias-mref` compiler, with #275 for the agent corpora, which were written against it):

| Corpus | Programs | Rejected by the rule |
|---|---|---|
| `examples/`, `assets/`, `benchmarks/` (agent-harness and agent-tasks reference solutions included) | 156 | 0 |
| fastc-core packages (each `src/lib.fc`) and their examples and tests, built as dependents | 12 + 14 | 0 |
| Documentation examples (`doc_guides`, skill blocks) | 406 + skill | 1 (a fragment that took `addr(x)` and `addrm(x)` of one local to show both types; rewritten) |
| Hard agent tasks reference solutions (#281) | 8 | 0 |
| Agent-written fastC programs from the benchmark runs (hard tasks, agent-harness, guidance and cross-language runs; Claude Code, Codex, OpenCode) | 733 | 0 |
| The compiler's own test programs | | 6 tests changed: four aliased on purpose to test the old behaviour (`vec::extend` and `str::push_str` of a value into itself, the #245 tests and adversarial case that showed a length forgotten beside an `mref`), two kept a reference live across an `addrm` of the same local |

Newly proven, comparing `fastc prove --level V3` before and after on the same 741 programs (733 agent-written, 8 reference solutions): **25 functions** become fully proven (every obligation and safety check; 3 in the hard tasks' CSV and base64 decoders, 22 run-length encoders from the cross-language tasks, all of the `decode(input: ref(Vec[u8]), out: mref(Vec[u8]))` shape), **58 more obligations and checks** are proven (15 in the hard tasks), **20 more programs** pass V3 as a whole, and nothing that was proven stops being proven. The gain on the hard tasks is small because their agents had already worked around the limitation (every read of the input in a helper that takes no `mref`, which is the cost the benchmark measured); the shape they had to avoid is now proven as written (`tests/no_alias.rs`).

Migration, for code the rule rejects:

- **The same value twice in one call** (`vec::extend(addrm(v), addr(v))`, `str::push_str(addrm(s), addr(s))`): copy first, `let c = vec::clone(addr(v)); vec::extend(addrm(v), addr(c)); vec::release(addrm(c));` (`str::clone_str` for a `Str`).
- **A value read beside its `mref`** (`f(addr(x), addrm(x))` where `f` reads one and writes the other): pass only the `mref`, and read through it in the callee; or read what is needed into a local value first (`let n = vec::len(addr(v));`) and pass that.
- **A field beside its struct** (`g(addr(b.items), addrm(b))`): pass the disjoint fields instead (`g(addr(b.items), addrm(b.count))`).
- **A reference still in use across an `addrm`** (`let r = addr(x); bump(addrm(x)); use(deref(r));`): use `r` before the `addrm`, or take `addr(x)` again after it.
- **A struct holding a `ref` and an `mref` passed with its fields** (`decode(p.input, p.out)` with `p: ref(Parser)`): the fields of one parameter's region are not told apart; pass `input` and `out` as separate parameters from the caller, which knows they are distinct.
- **FFI or `unsafe` code that needs aliasing**: it is exempt, but the verifier assumes the rule in every callee; keep aliased pointers raw (`rawm(T)`) so no fastC function receives them as references.

## Cost

One more walk per function, to a fixpoint, over sets bounded by the function's borrows and locals, like the escape analysis it extends; no measurable change in `fastc check` time on `examples/`. About 1,400 lines of compiler code (`typecheck/noalias.rs`, comments included) and 150 in VIR. No new syntax, no new JSON fields.

## Alternatives

- **Do nothing; keep VIR conservative.** Vector parsers stay at twice C's cost, and `vec::extend(addrm(v), addr(v))`-style bugs stay legal.
- **Rust-style lifetimes and non-lexical borrows.** Precise, but they add syntax and inference that agents and reviewers must handle; the measured corpora need none of the precision (no false positives).
- **A per-call rule only** (no binding rule). Enough for the verifier's assumption, which is about parameters, but it leaves `let r = addr(x); bump(addrm(x)); use(r)` legal, which contradicts "exclusive" and would need relaxing again if VIR ever models local references.
- **Field-sensitive regions for parameters** (telling `deref(p).input`'s target from `deref(p).out`'s). Unsound as stated: a callee may copy one `mref` field of a struct into another (`p.a = m; p.b = m;`), which no check in the caller sees. It would need the rule to forbid copying an `mref` into two places, which is closer to Rust's move semantics for `&mut`.
- **Runtime checks** (compare addresses on entry). Possible for `Vec` parameters, but they cost every call, prove nothing at V3, and C would still see aliasing pointers.
- **A `noalias` annotation per parameter.** Opt-in rules are forgotten, and the verifier couldn't rely on parameters without it.

## Unresolved questions

- Should copying an `mref` (`let m2 = m;`, storing it twice) be a move, as in Rust? It would allow field-sensitive regions (above) and make the binding rule simpler, at the cost of a new move form.
- Should `mref` parameters' own lengths be tracked through the calls that receive them, now that nothing else reaches them? Additive; useful once specs mention output lengths.
- Should the call rule refine "a call's result reaches all its arguments" by type, as RFC 0007 asks too? `vec::push(addrm(v), vec::get(addr(v), 0))` with `Vec[ref(i32)]` is rejected because the element read could, by that rule, point into `v`.
