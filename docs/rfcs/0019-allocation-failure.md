# RFC: Allocation failure: fallible `try_` APIs, `@alloc(none)` and `@alloc(bounded)`

- Author(s): fastC maintainers
- Discussion: [#295](https://github.com/fastc-lang/fastC/issues/295)
- Status: draft (implemented for 1.6 on the `feat/295-alloc` branch for review)

## Summary

The prelude traps when memory runs out, and nothing in a verdict said so. This RFC makes allocation failure something a program can handle, a function can rule out, and a report lists:

1. **Fallible APIs** in the prelude that return `res(_, AllocError)` instead of trapping: `vec::try_with_capacity`, `vec::try_reserve`, `vec::try_push`, `str::try_with_cap`, `str::try_push_byte`, `str::try_push_str`, `str::try_push_bytes`, `hashmap::try_insert`. On `err` the container is unchanged.
2. **Pushes that never allocate**: `vec::push_within` and `str::push_byte_within`, whose `@requires(len < cap)` is a call-site obligation (proven, or checked on entry: a trap, never a reallocation).
3. **`@alloc(none)`** on a function: no allocation is reachable from it, through the call graph (the prelude included), and it calls nothing through a function pointer. **`@alloc(bounded)`**: every allocation it reaches creates a pre-sized container at a call outside any loop or recursion, and nothing grows. A claim that does not hold fails the build at every level.
4. **The infallible APIs keep trapping**, and that is now an explicit assumption: every function that calls one is listed in the assumptions ledger (kind `allocation`).

```fastc
@requires(n <= 64)
@alloc(bounded)
fn squares(n: usize) -> Vec[u32] {
    let v: Vec[u32] = vec::with_capacity(cast(u32, 0), 64);
    let i: usize = 0;
    while (i < n) {
        if (vec::len(addr(v)) < 64) {
            vec::push_within(addrm(v), cast(u32, i * i));
        }
        i = i + 1;
    }
    return v;
}

fn load(v: mref(Vec[i32]), x: i32) -> i32 {
    if let err(e) = vec::try_push(v, x) {
        discard(e);
        return -1;
    }
    return 0;
}
```

## Motivation

Power of 10 rule 3 (P10-003) forbids allocation after initialisation, but fastC checks it by name (`malloc`, ...) on user code only; `vec::push` allocates without saying so. Embedded and safety-critical code wants either no allocation at all on a path, or a bound on it, and server code wants to survive an allocation failure instead of aborting. "What proofs never cover" listed allocation failure: a proven function still aborts when `malloc` returns null.

## Design

### The prelude

`enum AllocError { OutOfMemory, CapacityOverflow }` (spelled `AllocError_OutOfMemory`, as other prelude enums). The runtime gains `fc_try_alloc_array` / `fc_try_resize_array`, which return null (leaving the old buffer to its owner) where `fc_alloc_array` / `fc_resize_array` trap.

| API | Returns | On failure |
|---|---|---|
| `vec::try_with_capacity(seed, cap)` | `res(Vec[T], AllocError)` | nothing allocated |
| `vec::try_reserve(v, extra)` | `res(usize, AllocError)`, the capacity | `v` unchanged; `CapacityOverflow` when `len + extra` overflows |
| `vec::try_push(v, x)` | `res(usize, AllocError)`, the new length | `v` unchanged, `x` not stored |
| `vec::push_within(v, x)` | `void`; `@requires(len < cap)`, `@alloc(none)` | (never allocates) |
| `str::try_with_cap(cap)` | `res(Str, AllocError)` | |
| `str::try_push_byte` / `try_push_str` / `try_push_bytes` | `res(usize, AllocError)`, the new length | `s` unchanged |
| `str::push_byte_within(s, b)` | `void`; `@requires(len < cap)`, `@alloc(none)` | |
| `hashmap::try_insert(m, k, v)` | `res(opt(V), AllocError)`, the previous value | `m` unchanged, `k` and `v` not stored |

A value that owns memory and is passed to a failing `try_push` / `try_insert` is not stored and not released: call `try_reserve` first, then `push`.

**Testing hook.** Compiled with `-DFASTC_ALLOC_FAIL_HOOK`, the runtime fails every allocation after the first `N`, where `N` is `FASTC_ALLOC_FAIL_AFTER` (unset: none). Ordinary builds compile none of it.

### `@alloc(none)` and `@alloc(bounded)`

Syntax: `@alloc(none)` or `@alloc(bounded)` among a function's attributes (stored with its annotations; `fastc fmt` prints it after the `@example`s).

The analysis (`crate::alloc_check`) reads the monomorphised program as a call graph. Allocation starts at the C allocators (`fc_alloc_array`, `fc_resize_array`, `fc_try_alloc_array`, `fc_try_resize_array`, `malloc`, `calloc`, `realloc`, `aligned_alloc`, `strdup`, ...) and reaches every function that calls one, directly or not.

- **`@alloc(none)`** holds when no allocation is reachable and no call through a function pointer is (its target is unknown). Other C functions are assumed not to allocate; each one reached is listed (`ffi: name`). The runtime's `fc_*` helpers are part of the trusted runtime.
- **`@alloc(bounded)`** holds when every call the function makes is to an `@alloc(none)`-class function, or to a pre-sized container constructor (`vec::with_capacity`, `vec::try_with_capacity`, `vec::new`, `str::with_cap`, `str::try_with_cap`, `str::make`, `hashmap::with_cap_map`, `hashmap::new_map`) or another bounded function at a call that is **not inside a loop**; and no call goes through a function pointer. It is a least fixpoint, so recursion through allocation never qualifies. A growing operation (`vec::push`, `str::push_str`, `hashmap::put`, ...) is not bounded: push into a pre-sized container with `push_within`. One call therefore allocates a fixed number of times, each of a size fixed by its arguments; the capacity check of every `push_within` is proven or runtime-checked (a trap, not a reallocation).

`@noalloc` (the 1.3 flag, a name-based check that ignores function pointers) is unchanged; `@alloc(none)` is the stricter, call-graph-based claim.

### Reports

- `discharge.json` / `fastc prove --output-format json`: an `alloc` object when a user function makes a claim: counts (`functions`, `library_functions`: `none`, `bounded`, `total`) and each claim's verdict (`status`, `class`, `blocking`, `assumes`, `oom_traps`). The verdict gains `alloc_blocking`.
- `fastc prove` text, `fastc review` and the LSP hover show each claim's verdict.
- The assumptions ledger: kind `allocation`, one entry per user function and per prelude function it calls that traps when memory runs out (`vec::push`, ...), and `ffi: f` for what a claim assumes.

## Verification and soundness

The claims are about the program's code, judged from its call graph; they don't depend on proofs, so they hold at every level. What stays outside: C functions (assumed not to allocate, listed), the size of each bounded allocation (fixed by arguments, not bounded statically), and the stack. A failed `push_within` precondition traps rather than reallocating. Tests: `crates/fastc/tests/alloc.rs` (claims accepted and rejected, the ledger, the prelude's own claims, and the `try_` paths under the failing allocator and AddressSanitizer for every allocation budget up to 40), fault-injection faults `alloc-indirect-ok` and `alloc-loop-ok`.

## Fit with DIRECTION.md

Proof outcomes are explicit: allocation failure moves from "never covered" to "handled (`try_`), ruled out (`@alloc(none)`), bounded (`@alloc(bounded)`) or listed (the ledger)".

## Compatibility

Additive: new prelude functions and an enum, a new attribute token (`@alloc`), report sections that appear only with a claim. The ledger gains entries (unreleased before 1.6). Existing programs compile to the same C, except for the prelude's new functions.

## Cost

A linear pass over the call graph per compile. The prelude grows by about 200 lines.

## Alternatives

- A fallible-allocation mode for the whole program (every `push` returns `res`): breaking, and noisy for code that is fine with aborting.
- Proving capacity statically instead of `push_within`'s runtime-checked precondition: the precondition is a call-site obligation, so a proof removes the check where it can.
- Size bounds (`@alloc(bytes <= N)`): needs symbolic sizes; later.

## Unresolved questions

- Should `@noalloc` become an alias of `@alloc(none)` at 2.0?
- Allocation through higher-order prelude functions (`vec::map`) needs effects on function pointers.
