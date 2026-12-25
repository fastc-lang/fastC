# RFC: Specs over runtime data: `Vec` and `Str` in specs and contracts, opaque spec types, and slice views

- Author(s): fastC maintainers
- Discussion: [#270](https://github.com/fastc-lang/fastC/issues/270), found by the parallel-development benchmark ([#232](https://github.com/fastc-lang/fastC/issues/232), `benchmarks/parallel-dev`)
- Status: draft (implemented for 1.6 on the `feat/270-specs-over-data` branch for review; builds on RFC 0012)

## Summary

A spec can now describe the functions a program is made of, not only its arithmetic:

1. **Spec types.** A spec signature may name the prelude's `Vec[T]` and `Str` (behind `ref` / `mref`, by value, inside `opt` / `res`), and a spec file may declare an **opaque type**, `type Store;`, that each implementation binds to a struct of `src/`.
2. **Contract views.** In any contract clause (`@requires`, `@ensures`, `@assert`, `@invariant`, in `.fc` and `.fcs` files), a vector or string has a length and elements: `v.len` (as before) and `s.len` (new: a `Str`'s length in bytes), and `at(v, i)` / `at(s, i)` (new in clauses: element `i`, for integer and `bool` elements). Bounded quantifiers (RFC 0012) range over them: `forall(k in 0..s.len, at(s, k) != 0)`.
3. **The verifier models them.** A `ref(Vec[T])` / `ref(Str)` parameter is a read-only *view* with a length and, for integer elements, an SMT array of elements, stable for the whole body when nothing in the function can write it. `vec::len`, `vec::get`, `str::byte_count` and `str::byte_at` of a view are their exact values, and the `@requires` of the prelude's generic vector functions (`vec::get`'s `i < v.len`) are lowered for call sites.
4. **Slice views in code.** `vec::as_bytes(addrm(v))` and `str::as_bytes(addrm(s))` give a `slice(u8)` over the buffer, so a byte-level spec over `slice(u8)` runs on a line read at run time. A view may only be passed straight to a call that can't change the vector.

<!-- doc-test: spec "proto" -->
```text
/// A table, defined by the implementation.
type Store;

/// Is `line` a GET request: does it start with the bytes `GET `?
@ensures(result == ((line.len >= 4) && ((at(line, 0) == 71) && ((at(line, 1) == 69) && ((at(line, 2) == 84) && (at(line, 3) == 32))))))
spec fn is_get(line: ref(Str)) -> bool;

/// Store `value` under `key` (1 to 64 bytes); false when the store is full.
@requires((key.len > 0) && (key.len <= 64))
spec fn store_set(s: mref(Store), key: ref(Str), value: ref(Str)) -> bool;

/// How many zero bytes `v` holds.
@ensures(result <= v.len)
spec fn zeros(v: ref(Vec[u8])) -> usize;
```

<!-- doc-test: project -->
```fastc
@implements(proto::is_get)
fn is_get(line: ref(Str)) -> bool {
    if (line.len < 4) {
        return false;
    }
    if (str::byte_at(line, 0) != 71) {
        return false;
    }
    if (str::byte_at(line, 1) != 69) {
        return false;
    }
    if (str::byte_at(line, 2) != 84) {
        return false;
    }
    return str::byte_at(line, 3) == 32;
}

struct Table {
    count: u32,
}

@implements(proto::store_set)
fn store_set(s: mref(Table), key: ref(Str), value: ref(Str)) -> bool {
    discard(key);
    discard(value);
    if (deref(s).count >= 64) {
        return false;
    }
    deref(s).count = deref(s).count + 1;
    return true;
}

@implements(proto::zeros)
fn zeros(v: ref(Vec[u8])) -> usize {
    let n: usize = 0;
    let i: usize = 0;
    @invariant(i <= v.len)
    @invariant(n <= i)
    while (i < v.len) {
        if (vec::get(v, i) == 0) {
            n = n + 1;
        }
        i = i + 1;
    }
    return n;
}

fn main() -> i32 {
    let line: Str = str::from_cstr(cstr("GET /"));
    let get = is_get(addr(line));
    str::dispose(addrm(line));
    if (get) {
        return 0;
    }
    return 1;
}
```

`is_get` and `zeros` prove at V3; `Table` is bound to the opaque `Store`.

## Motivation

The parallel-development benchmark (#232) builds a key-value server from four modules, with the interfaces between them meant to be human-owned specs (`specs/*.fcs`, signed approvals) that agents implement. Two limits together meant a spec could not describe any function that works on data read at run time:

1. A spec's types were primitives, pointers, slices, arrays, `opt` / `res` and its own aliases. `Vec`, `Str` and structs could not appear, so the parser (`fn parse_command(line: ref(Str)) -> i32`) and every stateful API (`store_set(s: mref(Store), key: ref(Str), value: ref(Str)) -> bool`) were out of reach.
2. A `slice(u8)` would have done for the parser, but safe code could only get a slice from `bytes("literal")` or C: there was no view of a `Vec[u8]` or `Str` as a slice.

So the benchmark's specs covered only the pure arithmetic of each module (`fnv_step`, `digit_step`, `apply_delta`, ...), and the module interfaces were frozen as `pub fn` signatures in the module files, enforced by the benchmark's own merge gate rather than by `specs.lock`. Its mutant analysis found that fastC's gate caught 8 of 12 planted defects against 5 of 12 for C and Rust, every extra catch in a spec'd function: broader spec coverage is a bigger advantage. 1.6 is the last release before the 2.0 grammar freeze, so the spec language has to grow now.

## Design

### Types in spec signatures

A spec signature may name, in addition to RFC 0002's list:

- `Str` and `Vec[T]` for any `T` a spec may name, anywhere a type may appear (`ref(Str)`, `mref(Vec[u8])`, `opt(Vec[i32])`, `-> Str`). A spec alias named `Str` still wins.
- **Opaque types.** `type Store;` in a spec file declares a type the spec can pass around but not look inside. Each implementation's signature binds it to a named type of `src/` at the same position (`s: mref(Store)` in the spec, `s: mref(Table)` in the implementation), and every implementation of every spec in that file must bind it to the same type, or binding fails (`binds the opaque type proto::Store to Table, but ... binds it to Other`). A clause that reads a field of a parameter (or `result`) of an opaque type is an error: the fields are the implementation's business. An opaque type can't be refined.

The comparison is otherwise unchanged: the implementation writes the same types, with the spec's aliases expanded.

### Contract views

| Expression | Type | Where | Meaning |
|---|---|---|---|
| `v.len`, `deref(v).len` | `usize` | anywhere (unchanged) | the vector's length |
| `s.len` | `usize` | anywhere (new) | the string's length in bytes, `s.data.len` |
| `at(v, i)` | `T` | contract clauses only (new) | element `i` of a `Vec[T]` of integers or `bool`, through any `ref` / `mref` |
| `at(s, i)` | `u8` | contract clauses only (new) | byte `i` of a `Str` |

`at(v, i)` in a clause traps when `i` is out of range, like `at` on a slice (RFC 0012), so a clause that reads past the end fails its check rather than reading memory. In code, elements are read as before with `vec::get(addr(v), i)` / `str::byte_at(addr(s), i)` (which copy), so the rules for owning element types (RFC 0008) are untouched: a clause reads only integers and `bool`s.

### What the verifier models

A `ref(Vec[T])` or `ref(Str)` parameter is a **view**: a length (`p.v/len`, a `usize`) and, for integer `T` (`u8` for a `Str`), elements (`p.v/elems`, the SMT array RFC 0012 uses for slices). Counterexamples name them as for a slice: `v.len=2 v[0]=0 v[1]=1`.

- **On entry** every view parameter, `mref` included, is known, so a `@requires` over `v.len` or `at(v, i)` is lowered, and a call site of the function is proven against it.
- **In the body and at a `return`** the view holds only when nothing in the function can write the vector (`views_stable`): the function is not `unsafe` and has no `unsafe` block, no parameter is reassigned or shadowed (by a `let` or a `match` binder), no parameter has a writable type (`mref`, `rawm`, a slice, a function pointer, `own`, or a struct or vector by value), and no expression holds a `rawm` (reading `deref(v).data` gives one, which a callee could write through), directly or in a field of one of the program's structs or a payload of one of its enums (RFC 0011), which could carry it to that callee. Every `mref` such a function can make is then to its own locals, which never share memory with a parameter (a vector has one owner, RFC 0008), and fastC has no mutable globals. With the no-alias rule (RFC 0016) an `mref` parameter that can reach only its own memory (an `mref` of a primitive, of a vector of integers or of a `Str`) is allowed as well, since every caller passed it disjoint from the `ref` ones; its own view still ends at the `@requires`. An `mref` of a struct is not (a field may hold a slice into the vector from `vec::as_bytes`), nor is a slice. Otherwise the view is gone after the `@requires`: an `@ensures` over it stays a runtime check.
- `vec::len(v)` and `str::byte_count(s)` of a view are its length (no call is modelled: they have no `@requires` and can't trap, so they are modelled in a loop condition too); `vec::get(v, i)` and `str::byte_at(s, i)` are the call and then exactly element `i` (`vec::get`'s `@requires` is a call-site obligation; `str::byte_at` traps inside `vec::get` past the end, so the element is in range on every path that goes on).
- A monomorphized prelude function has no type table, so its contracts were never lowered. Its `@requires` over a vector parameter's length (`vec::get`'s `i < deref(v).len`, `vec::set`, `swap`, `insert_at`, `copy_range`, ...) need none, and are now lowered on their own: a call site proves them from the caller's views.

Locals are not views: a local vector's length is not tracked here (a separate change, #273, tracks the lengths of local vectors used only through `addr` / `addrm` in calls).

### Slice views in code

```fastc
fn count_a(s: slice(u8)) -> usize {
    let n: usize = 0;
    let i: usize = 0;
    @invariant(i <= s.len)
    @invariant(n <= i)
    while (i < s.len) {
        if (at(s, i) == 97) {
            n = n + 1;
        }
        i = i + 1;
    }
    return n;
}

fn main() -> i32 {
    let line: Str = str::from_cstr(cstr("banana"));
    let a = count_a(str::as_bytes(addrm(line)));
    str::dispose(addrm(line));
    if (a == cast(usize, 3)) {
        return 0;
    }
    return 1;
}
```

`vec::as_bytes(v: mref(Vec[u8])) -> slice(u8)` and `str::as_bytes(s: mref(Str)) -> slice(u8)` point a slice at the buffer. They take an `mref` because a slice can be written through: a view can't be made from read-only data. The buffer moves when the vector grows and is freed when it is released, and fastC has no borrow checker, so the rule is syntactic:

- a view may only be written as an argument of a call, directly, never stored in a local, a field or a return value;
- no other argument of that call may change the vector: each is another view or of a type nothing can be written through (no `mref`, `rawm`, slice, function pointer, or struct or vector by value, which the callee would own and could release);
- the call's result holds no reference, pointer, slice or struct (which could hold one), so the view can't come back out of it.

During the call the callee reaches the vector only through the view: it can read and write elements, never move or free the buffer. Escape analysis (RFC 0007) already keeps it from storing the slice anywhere that outlives the call.

<!-- doc-test: expect-error "can only be passed straight to a call" -->
```fastc
fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    let s = vec::as_bytes(addrm(v));
    vec::push(addrm(v), 1);
    let n = s.len;
    vec::release(addrm(v));
    return cast(i32, n);
}
```

Only bytes for now: a `slice(T)` of other element types needs a C type per element type, and byte-level specs are what parsers and codecs need. A generic `vec::as_slice[T]` can follow.

## Verification and soundness

- **Views are read-only facts about memory nothing in the function can write.** The stability rule above is checked per function; a function that fails it keeps only its entry facts (`@requires`), so an `@ensures` over a vector it could have changed is never proven from stale values. What remains trusted is that `unsafe` code (in a callee) does not write through memory it reached from a `ref`, which in Rust would be undefined behaviour; THREAT_MODEL.md lists it with the other `unsafe` assumptions.
- **The prelude's readers** (`vec::len`, `vec::get`, `str::byte_count`, `str::byte_at`) are modelled by what their one-line bodies do; the prelude is trusted (THREAT_MODEL.md). `vec::get`'s `@requires` is still a call-site obligation, and its result is pinned to element `i` only on paths where that obligation held.
- **Contract views keep their checks.** An unproven clause over `at(v, i)` is checked at run time, with a bounds check on `i` that is never removed.
- **Slice views** don't extend what safe code can do to memory: a slice over a vector's buffer is like a slice over an array, and the call rule keeps the buffer from moving while it exists.
- **Opaque types** only change how a signature is compared; the merged contract clauses are ordinary clauses of the implementation, typechecked against its real types.

Nets: six planted faults (a view stable when the function can write it, a slice or any `mref` taken as disjoint from a view, a reassigned `ref(Vec)` keeping its entry length, the prelude readers unknown, the monomorphized `@requires` not lowered, a clause's `at(v, i)` without its bounds check), killed by `tests/specs_over_data.rs` and the adversarial corpus (cases 132 to 137: an `mref` alias of a `ref` parameter, now a compile error, a reassigned parameter, a `rawm` read of the buffer, a view kept past a push, an opaque type's fields read in a spec, one opaque type bound to two structs).

## Fit with DIRECTION.md

- **Specify once, verify independently**: a module's real interface, not only its arithmetic, can be a human-owned spec that several agents implement.
- **Readable signatures**: `ref(Str)` in a spec means what it means in code; `type Store;` says "defined elsewhere" in one line.
- **Soundness over completeness**: views are modelled only where nothing can write them; everything else stays a runtime check.
- **Not a large language**: one field (`Str.len`), one use of `at` in clauses, one spec-file form (`type Name;`), two prelude functions. No new keyword.

## Compatibility

Additive, for 1.6 (VERSIONING.md):

- New: `Str`'s `.len`; `at` on a vector or string in a contract clause (an error before); `Vec` / `Str` / opaque types in spec files (errors before); `vec::as_bytes`, `str::as_bytes`. A user struct field named `len` on a struct named `Str` can't exist (the prelude owns the name).
- Proofs only get stronger; no check is removed that was kept before except where a new proof covers it.
- `type Name;` is valid only in `.fcs` files.

## Cost

- Language surface: as above. The 2.0 grammar keeps `type Name;` for spec files.
- Compile time: one extra SMT array per vector or string parameter with integer elements, only in functions whose clauses or bodies read it; nothing for code that doesn't use them.
- Implementation: the spec type expansion and binder (`specfile.rs`), two typechecker rules, a C lowering for `at` / `.len` in clauses, the view binding in `vir/lower.rs`, the slice-view rule (`typecheck/views.rs`), two prelude functions and a runtime helper.

## Alternatives

- **A read-only view from a `ref`** (`vec::as_slice(v: ref(Vec[T]))`). Slices in fastC are writable, so it would let a callee write a vector its caller passed as read-only; a read-only slice type is a bigger change.
- **A borrow checker** for views stored in locals. Much more machinery than the call-argument rule, which covers the case that matters (calling a slice-taking function on runtime data).
- **Calls in clauses** (`vec::len(v) > 0`). Pure calls in specifications need a purity and termination story; fields and `at` are enough for these properties.
- **Spec-level structs** (declaring `struct Store { ... }` in the spec). The fields are the implementation's choice; an opaque type freezes the interface without them. A spec that needs a property of a `Store` can declare a `spec fn` that returns it.
- **Doing nothing**: the benchmark keeps freezing interfaces outside the approval gate.

## Unresolved questions

- `@ensures` over an `mref(Vec)` parameter describe the vector at the `return` only; relating it to its value on entry needs `old(...)`, which fastC does not have yet.
- Whether `at(v, i)` should be allowed in code for vectors of integers (it would read without a copy), or stay `vec::get`.
