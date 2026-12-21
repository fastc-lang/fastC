# RFC: One owner for heap memory: move semantics, and raw memory behind `unsafe`

- Author(s): fastC maintainers
- Discussion: [#217](https://github.com/fastc-lang/fastC/issues/217) (THREAT_MODEL hole 11, remainder)
- Status: draft (implemented for 1.5 on the `feat/heap-ownership` branch for review)

## Summary

Safe fastC code can no longer reach freed heap memory:

1. **Move semantics for owning values.** A value that owns heap memory or an OS handle (`Vec`, `HashMap`, `HashSet`, `Deque`, `Str`, `regex::Regex`, `crypto::Sha256`, `JsonBuilder`, `csv::CsvReader`, the sockets `TcpListener` and `TcpConn`, a struct holding a `rawm` pointer such as an FFI handle, a type with `impl Drop`, and anything holding one of those by value) has exactly one owner. Assigning it, passing it by value, returning it, or putting it in a struct, `opt` or `res` moves it; using the old place before it is assigned again is an error. It can't be moved out of memory behind a reference or out of an array element. Copies are explicit (`vec::clone`, `str::clone_str`, `vec::get_clone`).
2. **Releases consume.** `vec::release(addrm(v))`, `str::dispose(addrm(s))` and the other release functions consume the local they are given: a use after release and a double release are compile errors. Through a reference, where the compiler can't follow the owner, the release leaves the value empty (as `vec::release` already did), so a later use is still safe.
3. **Generic code that copies.** A generic function that copies values of a type parameter (`vec::get`, `hashmap::lookup`, `vec::clone`, or user code that does) can't be instantiated with an owning type. This is inferred from the bodies; no annotation.
4. **Raw memory needs `unsafe`.** `mem::alloc`, `mem::resize`, `mem::free_bytes` and `rand::fill_bytes` are `unsafe fn`s, and making a raw pointer from a reference (`cast(raw(T), addr(x))`) needs `unsafe`.

No new syntax. The two programs from #217 are rejected:

<!-- doc-test: expect-error "uses `v` after `v` was moved" -->
```fastc
fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 1);
    let w: Vec[i32] = v;            // moves `v` into `w`
    vec::release(addrm(v));         // error: uses `v` after `v` was moved
    return vec::get(addr(w), cast(usize, 0));
}
```

<!-- doc-test: expect-error "call to unsafe function requires unsafe block" -->
```fastc
fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), cast(u8, 1));
    mem::free_bytes(cast(rawm(u8), v.data));   // error: an unsafe fn
    vec::release(addrm(v));
    return 0;
}
```

## Motivation

[RFC 0007](0007-escape-analysis.md) stopped references to locals from outliving them and made the prelude containers' fields read-only. What it left open, and THREAT_MODEL.md recorded as hole 11, is the heap. `Vec`, `HashMap` and `Str` are plain structs: `let w = v;` gave two structs pointing at one buffer, and releasing one left the other dangling (AddressSanitizer: heap-use-after-free); releasing both was a double free. The prelude's own API made such copies: `vec::get` on a `Vec[Str]` returned a second owner of the element's buffer, and several examples worked around it by leaking (`word_count_demo.fc`: "the demo deliberately leaks the inner Str buffers"). And `mem::free_bytes` was a safe function, so `mem::free_bytes(cast(rawm(u8), v.data))` freed a vec's buffer behind its back.

An agent generating code can't be expected to track which of several struct copies owns a buffer, and a reviewer can't see it in a diff. The compiler can.

## Design

### Owning types

A type is **owning** when a value of it must be released exactly once:

- a struct with a field of type `rawm(T)` (`Vec`, `HashMap`, `Deque`, the regex engine's internals, and user FFI handles like `fastc-core-sqlite`'s `Db { handle: rawm(u8), ... }`);
- a struct that implements `Drop`;
- the prelude's socket handles `TcpListener` and `TcpConn` (an `i64` descriptor each, listed by name: a copy closed twice could close a descriptor the program has since opened again);
- a struct, `opt`, `res` or array with an owning component (`Str` holds a `Vec[u8]`, `HashSet` a `HashMap`, `Token { kind: i32, value: Str }`, `opt(Vec[i32])`).

Everything else is copied as before: integers, `bool`, enums, references (`ref`, `mref`, slices), raw pointers, function pointers, and structs made of those (a `raw(u8)` field is a view, not an owner). Inside a generic function a type parameter `T` *may* be owning (see below).

The rule is structural, so user types need no annotation, and "a struct that holds a `Str` is owning" is something an agent can predict.

### Moves

For an owning value, evaluating a place (a local, or a field of a local, `s.items`) as a value **moves** it: `let w = v;`, `w = v;`, `f(v)`, `return v;`, `S { items: v }`, `some(v)`, `ok(v)`, `unwrap_or(o, d)`, `discard(v)`, a method call whose `self` is by value, and `if let some(x) = o` when the payload `x` is owning. These do not move: `addr(v)` / `addrm(v)` (borrows), `v.len` (a field that owns nothing), `is_some(o)`, a method call with `self: ref(Self)`.

After a move, the place is **uninitialised** until something is assigned to it. Reading it, borrowing it, moving it again or assigning to one of its fields is an error:

| Situation | Diagnostic |
|---|---|
| use after a move | `uses `v` after `v` was moved on line 4` |
| use of a struct after a field moved | `uses `p` after `p.a` was moved on line 5` |
| use after a release | `uses `v` after `v` was released on line 4` |
| write to a field of a moved struct | `assigns to a field of `s.x` after `s` was moved ...` |

Fields of locals are tracked separately: `let items: Vec[i32] = bag.items;` moves only `bag.items`, and `bag.n` stays usable.

The analysis is flow-sensitive and per path: a place moved on one branch of an `if` is moved after the `if` (a "maybe moved" place can't be used), a move inside a loop body is seen by the next iteration (iterated to a fixpoint), `break` / `continue` / `return` carry their state, and a `defer` body is checked at every exit it runs on (so `defer { vec::release(addrm(v)); } return v;` is an error: it returned a freed buffer). Moves are tracked inside `unsafe` too.

**Out of borrowed memory.** An owning value can't be moved out of memory reached through a reference or a raw pointer, or out of an array element, because that memory keeps its copy and nothing marks it moved:

<!-- doc-test: expect-error "cannot move a `Str` value out of memory behind a reference" -->
```fastc
struct Person {
    name: Str,
    age: i32,
}

fn name_of(p: ref(Person)) -> Str {
    return p.name;
}

fn main() -> i32 {
    return 0;
}
```

The fix is to use it through the reference (`addr(p.name)`), or to copy it explicitly (`str::clone_str(addr(p.name))`). `unsafe` code may make such a copy; it then answers for the aliasing.

**`Drop` values stay put.** Mono inserts a `drop` call for every `let` of a `Drop` type at the end of its scope (and before each `return`), whether or not the value was moved, so moving one would drop it twice. A `let` of a `Drop` type can't be moved (`cannot move `a`: `R` implements `Drop` ...`), and a `Drop` type can't be a generic type argument (generic code moves its `T` values freely). Only `examples/drop.fc` and two documentation examples use `Drop`, and none moves.

### Releases consume

`vec::release`, `vec::release_with`, `hashmap::release_map`, `hashmap::release_map_with`, `hashset::release`, `hashset::release_with`, `deque::release`, `deque::release_with`, `str::dispose`, `regex::release`, `json::release_builder`, `crypto::sha256_finish`, `csv::release_record` and `csv::release_reader` keep their signatures (`mref(T)`). When the argument is `addrm` of a local (or of a field of one), that place counts as moved afterwards (`released`): using it again, including a second release, is an error until it is assigned a new value.

Through a reference (`fn reset(v: mref(Vec[i32])) { vec::release(v); ... }`) the compiler doesn't know the owner, so it can't forbid a later use. Every release leaves the value **empty** instead (null buffer, zero length and capacity): `vec::release` did since 1.5; `hashmap::release_map` (and so `hashset::release`) and `deque::release` now do too, and the hashmap functions treat a zero-capacity map as empty (`put` grows it to 8 slots). A released `regex::Regex` matches nothing, and a `Sha256` used after `sha256_finish` traps. So a use after a release through a reference reads an empty value, never freed memory. `net::close` and `net::close_listener` are not consuming: they set the handle to -1, and every `net` function returns an error for a closed handle, which `net`'s own tests rely on.

Taking the value by value (`vec::release(v)`) was the alternative. Measured on the corpus below, 181 release calls in user code (examples, benchmarks, fastc-core packages), 33 in the documentation and 35 in the prelude pass `addrm(...)`; a by-value signature would rewrite all of them, and the ones that release a field through a reference (`json::release_builder(b: mref(JsonBuilder))` releasing `b.out`, 6 in the prelude, 1 in user code) would need a new `take` function to move the field out first. Consuming at the call site gives the same compile-time errors for locals with no migration.

### Generic functions: copies are inferred

Generic functions are checked once, with type parameters opaque. In a generic body a value of type `T` (or of a type that is owning only if `T` is, like `Pair[T]`) is tracked like an owning value, but where the body would *copy* it (move it out of borrowed memory, use it after moving it, or read it through a raw pointer) that is not an error: the function is recorded as **copying `T`**. A call that instantiates a copied `T` with an owning type is an error:

<!-- doc-test: expect-error "copies values of its type argument" -->
```fastc
fn main() -> i32 {
    let s: Str = str::from_cstr(cstr("a b"));
    let parts: Vec[Str] = str::split(addr(s), cast(u8, 32));
    let first: Str = vec::get(addr(parts), cast(usize, 0));
    return 0;
}
```

"Copies `T`" propagates through calls: a generic function that passes its `T` (or `Pair[T]`) to a function that copies it copies `T` too (computed to a fixpoint over the program's generic calls). A call that instantiates `T` with something owning only through the caller's own type parameter propagates the same way; with a concrete owning type, it is an error. So `vec::get`, `hashmap::lookup` and `vec::for_each` keep working for every type that owns nothing, with no `Copy` bounds to write.

The prelude's containers read elements through raw pointers in `unsafe` code, so most of their generic functions are inferred as copying. The ones whose reads are moves (`vec::pop`, `vec::remove_at`, `vec::swap`, `vec::sort`, `vec::insert_at`, `hashmap::put`, `hashmap::drop_key`, `deque::pop_front`, buffer growth, ...) or temporary copies that never leave the function (`vec::contains` comparing through `eq(ref, ref)`) are listed by name, audited, in `MOVES_OUT` (`typecheck/moves.rs`). Inferred as copying, and so unavailable for owning element types: `vec::get`, `copy_range`, `concat`, `clone`, `min_of`, `max_of`, `filter`, `map`, `any`, `all`, `for_each`, `reduce`, `extend`; `hashmap::lookup`, `clone_map`, `for_each_entry`; `hashset::for_each`, `to_vec`; `deque::get`, `front`, `back`.

For containers of owning values the prelude adds:

- `vec::get_clone[T: Clone](v, i) -> T` and `hashmap::lookup_clone[K, V: Clone](m, k) -> opt(V)`: a copy made by the element's `Clone` impl, which the caller owns. `Str` gets `impl Clone` (`str::clone_str`); a user struct holding a `Str` writes its own.
- `vec::release_with(v, f)`, `hashset::release_with(s, f)`, `deque::release_with(d, f)`, `hashmap::release_map_with(m, fk, fv)`: release every element with `f` (`str::dispose`), then the container.

Reading an element in place (a reference into a vec's buffer) is not offered: see *What remains*.

### Raw memory needs `unsafe`

- `mem::alloc`, `mem::resize`, `mem::free_bytes` and `rand::fill_bytes` are `unsafe fn`s. The prelude allocates through private, checked helpers (`mem::alloc_array(n, size)`, `resize_array`, `release_bytes`; the prelude's modules may call each other's private functions, user code can't), which trap when `n * size` overflows or the allocation fails instead of returning a short buffer or null (before, `vec::with_capacity(0u64, 1 << 61)` allocated 0 bytes and then wrote past them).
- `cast(raw(T), r)` / `cast(rawm(T), r)` of a reference `r` needs `unsafe`. Safe prelude functions read the C strings they are given (`io::println(s: raw(u8))`), and a raw pointer made from `addr(x)` of an `i32` has no NUL terminator to stop at. In safe code a raw pointer now only comes from `cstr("...")`, `null(...)`, a prelude function, or another raw pointer, so a non-null `raw(u8)` is a C string; the C-string readers trap on null, and `base64::encode_radix` checks that its alphabet has `2^bits` symbols.

Integer-to-pointer casts were already rejected, and `rawm` doesn't convert to `raw`, so a `Vec`'s readable `data` field can't reach a safe C-string reader.

### Smaller fixes found on the way

An audit of the prelude for what safe code could still reach found, and this RFC fixes:

- `vec::extend(addrm(v), addr(v))` read `v`'s buffer after a push could have freed it; it reserves first now.
- `crypto::Sha256`'s fields were writable, and `fill` indexes its 64-byte block (`h.fill = 1000` wrote out of bounds): `Sha256` is sealed like `Vec`.
- At verification level V0 no `@requires` was checked, including `vec::get`'s bounds (#197): `--level V0` made `vec::get(addr(v), 5)` a heap overflow. The prelude's contracts are now checked at every level.
- `hashmap::release_map` and `deque::release` left dangling pointers behind (a second release was a double free); they leave the value empty now.

## Verification and soundness

The argument, for a program with no `unsafe` code and no `extern` function:

1. Heap memory is allocated and freed only by prelude code, which keeps each buffer reachable from exactly one *owner struct* (a `Vec`, `HashMap`, `Deque`, ...) and frees it only through that struct (a release, a resize that replaces the pointer). This is the trusted part: the prelude's raw-pointer code, its `MOVES_OUT` list and the runtime helpers.
2. Safe code can't duplicate an owner struct. A bit-for-bit copy of a value happens when a place is read as a value; for an owning type that is a move out of a local path (after which the checker forbids any use of that path until it is reassigned) or is rejected (out of a reference, a raw pointer or an array element). Generic code that copies a `T` can't be instantiated with an owning `T`; prelude code is audited. So at every point each buffer has at most one live owner struct reachable from safe code.
3. Safe code can't free memory except through an owner: `mem::*`, `rand::fill_bytes` and raw pointers made from references need `unsafe`, and safe C-string readers only get C strings (or null, which traps).
4. References into a buffer don't exist in safe code (no prelude function returns one; `vec::get_clone` takes a reference to the element only inside the prelude and returns a copy), and references to an owner struct can't outlive it (RFC 0007). A struct reached through a reference is the one owner; releasing it through the reference empties it, and every prelude function handles an empty value.

So a buffer is freed at most once, and nothing reads it afterwards. Leaks are possible (an owner that goes out of scope unreleased, an element dropped by `hashmap::put` on an existing key, `vec::clear`); a leak is not unsafety.

The verifier (VIR, discharge) is unaffected: moves add no obligations, and the bodies they apply to (taking addresses) were already not modelled.

What this does **not** cover:

- **`unsafe` code and C.** A copy made in `unsafe` (`deref(cast(raw(Vec[i32]), addr(v)))`) is a second owner; the move check still runs there but can't see through raw pointers. C code can free or keep anything it is given.
- **The trusted prelude.** The argument relies on the prelude's raw-pointer code and the audited `MOVES_OUT` list.
- **No references into containers.** An element is read by copy (types that own nothing), by `get_clone`, or by taking it out (`pop`). A borrowing accessor (`vec::get_ref(v, i) -> ref(T)`) would need the compiler to invalidate that reference when `v` is mutated (a push may reallocate), which RFC 0007's provenance does not track (it knows a reference points into `v`, not into `v`'s buffer). It is left for a later RFC.

## Fit with DIRECTION.md

- *Soundness over completeness*: maybe-moved is moved; an expression whose type the checker didn't record counts as owning; a generic function whose body reads a `T` through a raw pointer counts as copying it unless audited.
- *Readable signatures*: ownership needs no syntax. A by-value parameter of an owning type takes ownership, a `ref` / `mref` parameter borrows, as the types already say.
- *Machine-readable diagnostics*: each rejected pattern has one message with the line of the move and a hint naming the fix (`addr(v)`, `vec::clone`, `vec::get_clone`, assign a new value).
- *Not a large language*: no new syntax; four prelude functions (`get_clone`, `lookup_clone`, the `release_with` family) and `impl Clone for Str`.
- *Honesty in claims*: the README's memory-safety row stays "partial" (see THREAT_MODEL.md: the prelude and runtime are trusted, `unsafe` and FFI are outside the guarantees, and leaks are possible).

## Compatibility

Stricter checks, shipped in the next minor under [VERSIONING.md](../../VERSIONING.md) as soundness fixes: every rejected copy of an owner was a second pointer to one buffer, and every rejected call into `mem` could free memory the program didn't own.

Measured on 1.5's corpus (the 116 `.fc` files in `examples/`, the 35 in `benchmarks/` with the agent-harness solutions, the 4 in `assets/`, the 11 fastc-core packages and their 13 example and test programs built as dependents, the 395 documentation examples (`doc_guides`), the skill's 19 examples, and the prelude):

| Rule | Rejected | Where |
|---|---|---|
| use after move / copy out of a reference | 6 examples, 2 doc examples, 0 packages | `vec::get` / `vec::get` + `hashmap::put` on a `Vec[Str]` (`word_count_demo`, `str_split_demo`, `json_tokenizer_demo`, `concat_lines_findidx_demo`, `dir_walk_demo`, and a CSV record in the docs), a `Str` reused after `hashset::insert` took it (`hashset_demo`), `return (deref(addr(b))).out` (a doc example) |
| `mem::*` is `unsafe` | 3 examples, 8 doc examples, 0 packages | `mem_demo`, `advanced/unsafe_patterns`, `advanced/ffi_libc`, and the docs that show `mem::alloc` |
| reference-to-raw cast is `unsafe` | 1 example, 8 doc examples, 0 packages | FFI calls that pass a slice's buffer (`ffi_wrappers/snprintf`), and the docs on raw pointers |

None of the 11 fastc-core packages needed a change (their 24 programs compile unchanged, including `fastc-core-sqlite`, whose `Db` and `Stmt` handles are now owning). In the prelude, two functions copied a `HashMap` out of a `HashSet` through a reference to read its fields (now a reference), `proc::pack` and `csv::write_record` copied `Str`s out of a `Vec[Str]` (now borrowed in place), `csv::release_record` freed fields through copies (now `vec::release_with`), and the 45 allocation sites use the checked allocator. None of the new `examples/tcp_echo_server.fc` and `examples/csv_demo.fc` needed a change.

All six rejected examples were correct programs that avoided a double free by hand: three leaked every element on purpose, with comments explaining the aliasing, and the others freed each buffer through exactly one copy. With the new APIs (`get_clone`, `pop`, `release_with`) they free everything and the comments are gone.

Migration:

- `let w = v;` followed by a use of `v`: lend it (`addr(v)` / `addrm(v)`) or copy it (`vec::clone(addr(v))`, `str::clone_str(addr(s))`).
- Use after `vec::release(addrm(v))`: release once, after the last use, or assign `v` a new value first.
- `vec::get(addr(v), i)` on a `Vec[Str]`: `vec::get_clone(addr(v), i)` (dispose the copy), or `vec::pop` / `vec::remove_at`; release with `vec::release_with(addrm(v), str::dispose)`. A struct with a `Str` field needs an `impl Clone` for `get_clone`.
- `deref(p)` / `p.name` of an owning type: use it through the reference, or clone it.
- `mem::alloc` / `mem::free_bytes` / `rand::fill_bytes`, and `cast(raw(T), addr(x))`: inside `unsafe { }` (a function that frees what its caller passes becomes an `unsafe fn`). Safe code uses `Vec` / `Str` and `crypto::random_bytes`.

**Generated programs** (`tests/ownership_soundness.rs`, 300 seeds, written to move, release and reuse `Vec`s through locals, struct fields, `opt`, calls, branches, loops and `defer`): 85 accepted, and none trips AddressSanitizer; 215 rejected. Built with the move check switched off (a local experiment, not a compiler option), 91 of the rejected programs do touch freed memory or free a buffer twice; the other 124 are rejections the run doesn't confirm: mostly a use after a release, which reads an empty value at run time (the compile-time error is stricter than safety requires), or a move on a branch the run doesn't take.

## Cost

One pass per function after type checking, linear in the body except that each loop is walked until the set of moved paths stops growing (one or two extra walks in practice, bounded by the number of paths). No measurable change in `fastc check` time on the examples (110 ms for the largest, before and after). About 1,400 lines of compiler code (`typecheck/moves.rs`), no syntax, no JSON fields: the diagnostics use the existing type-error format. Four prelude functions and one `impl`, and three runtime helpers (`fc_alloc_array`, `fc_resize_array`, `fc_cstr_check`).

## Alternatives

- **`Drop` for prelude containers** (release at scope end, Rust-style). Fixes leaks, but not copies: two copies would both be dropped. It needs moves first, plus drop flags for maybe-moved values; generic `impl Drop for Vec[T]` also needs mono support fastC doesn't have. A later RFC can add it on top of this one.
- **A `Copy` bound** (`fn get[T: Copy]`): explicit, but every generic call over a user struct would need `impl Copy for P {}`, a large migration for no safety gain over inferring it.
- **By-value release** (`vec::release(v)`): measured above; the same errors for locals, a large migration, and a `take` function for fields behind references.
- **Reference counting or a runtime check on each access**: a mandatory runtime, which DIRECTION.md rules out.
- **Making a `Vec`'s `data` field unreadable**: it only mattered while `mem::free_bytes` was safe; with raw memory behind `unsafe`, reading the pointer is harmless and some FFI code needs it.

## Unresolved questions

- A borrowing element accessor, with the compiler invalidating references into a container's buffer when the container is mutated (an extension of RFC 0007's provenance with a "buffer of `v`" origin).
- `Drop` for prelude containers (and drop flags), so owners are released at scope end.
- Should a struct with a `raw` (not `rawm`) field be owning? Today it is a view; no corpus program needed it to own.
