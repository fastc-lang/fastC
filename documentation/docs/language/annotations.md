# Annotations

fastC has a small, fixed set of structured `@`-prefix annotations that
attach to functions. Some are enforced by the compiler: violating them
is a compile error. The rest are documentation-only: they parse, they
round-trip through the AST, and they surface in `fastc explain` JSON
for agent tooling, but they do not gate compilation.

The catalog is fixed by the compiler; a new annotation is a language
change and arrives in a minor release.

## Annotation catalog

| Annotation                       | Grammar                                | Enforced? | Notes                                          |
|----------------------------------|----------------------------------------|-----------|------------------------------------------------|
| `@noalloc`                       | `@noalloc`                             | Yes       | Transitive BFS over the allocator banned-list. |
| `@alloc(none)`                   | `@alloc(none)`                         | Yes       | No allocation reachable, no call through a function pointer (1.6). |
| `@alloc(bounded)`                | `@alloc(bounded)`                      | Yes       | Only pre-sized containers, created outside loops; nothing grows (1.6). |
| `@purity(pure)`                  | `@purity(pure)`                        | Yes       | No alloc, no I/O, no logging in the call set.  |
| `@purity(effect)`                | `@purity(effect)`                      | No        | Documentation-only.                            |
| `@purity(io)`                    | `@purity(io)`                          | No        | Documentation-only.                            |
| `@panics(never)`                 | `@panics(never)`                       | Yes       | No reachable trap, proven (since 1.5).         |
| `@panics(no_explicit)`           | `@panics(no_explicit)`                 | Yes       | No `fc_trap` / `panic` / `abort` / `exit` call (the 1.4 meaning of `never`). |
| `@panics(always)`                | `@panics(always)`                      | No        | Documentation-only.                            |
| `@panics(on = <expr>)`           | `@panics(on = <expr>)`                 | No        | Documentation-only.                            |
| `@requires(<expr>)`              | `@requires(<expr>)`                    | Yes       | Proven, or checked at entry at runtime.        |
| `@ensures(<expr>)`               | `@ensures(<expr>)`                     | Yes       | Same, at every return; `result` is bound.      |
| `@verify(V0..V3)`                | `@verify(V3)`                          | Yes       | Per-function verification level (1.1).         |
| `@implements(<path>)`            | `@implements(mod::name)`               | Yes       | Binds a spec from `specs/*.fcs` (1.4). |
| `@example(<call> == <value>)`    | `@example(f(1, 2) == 3)`               | Yes       | The contract must entail it (since 1.5).       |
| `@stub`                          | `@stub`                                | Yes       | Unfinished: `@panics(never)` deferred, V3 and release builds fail (since 1.6). |
| `@assert(<expr>)`                | statement, `@assert(<expr>);`          | Yes       | Proven or checked at runtime (1.2).            |
| `@invariant(<expr>)`             | above a loop                           | Yes       | Loop invariant, proven or checked (1.2).       |
| `@decreases(<expr>, ...)`        | above a loop, or on a recursive `fn`   | Yes       | Termination measure, proven, never a runtime check (1.6). |
| `@terminates`                    | `@terminates`                          | Yes       | Proven to terminate, at every level (1.6).     |
| `@mem(arena = <ident>)`          | `@mem(arena = <ident>)`                | No        | Documentation-only in v1.x.                    |
| `@complexity(O(<shape>))`        | see [shapes](#complexityoshape)        | No        | Documentation-only.                            |
| `@pure`                          | `@pure`                                | No        | Pre-v1.3 boolean flag; documentation.          |
| `@nodiverg`                      | `@nodiverg`                            | No        | Pre-v1.3 boolean flag; documentation. Use `@terminates`, which is checked. |
| `@test`                          | `@test`                                | No        | Type-checked, left out of the build, run by `fastc test` (1.5). |
| `@validator`                     | `@validator`                           | Yes       | Reads `untrusted(T)` input; needs an `@ensures` or refined return ([untrusted data](untrusted.md), 1.6). |
| `@repr(C)`                       | `@repr(C)`                             | Yes       | Struct attribute; layout = C.                  |
| `@export_checked`                | `@export_checked`                      | Yes       | Every `@requires` checked on entry, at every level (since 1.6, RFC 0024). |
| `@overflow(wrap)`                | `@overflow(wrap)`                      | Yes       | Unsigned `+ - *` and `-x` in the function wrap modulo 2^N instead of trapping (since 1.6, RFC 0033). |

`@requires`, `@ensures` and `@example` are covered in [Contracts](contracts.md),
`@assert` and `@invariant` in
[Refinement types and invariants](refinements.md), `@verify` in
[Prove & obligations](../cli/prove.md#per-function-verify), and
`@implements` in [Spec files](spec-files.md). This page covers the rest.

Duplicate annotations on the same function are a parse error
(`duplicate '@purity' on function`, etc.), which keeps the canonical
AST one-to-one with the source.

## `@noalloc`

### Grammar

```text
@noalloc
fn name(...) -> T { ... }
```

No arguments. Bare flag.

### Semantics

The annotated function — and every function reachable from it via the
transitive call graph — must not call into the allocator. The banned
set is fixed:

- `alloc`, `resize`, `free_bytes`
- `mem::alloc`, `mem::resize`, `mem::free_bytes`
- `malloc`, `realloc`, `free` (the libc externs)
- `mem::malloc`, `mem::realloc`, `mem::free`

### Enforcement

`crates/fastc/src/noalloc_check.rs` runs after resolve. It builds an
outgoing-calls map for every function in the file, then for each
`@noalloc` entry point it BFS-walks the call set. Any banned-list hit
emits one diagnostic per reached callee.

Indirect calls via function pointers are not resolved in v1 — the
analysis treats fn-pointer arguments as opaque. That is a documented
gap; a future points-to analysis will close it.

### Example

```fastc
@noalloc
fn pure_math(x: i32, y: i32) -> i32 {
    return (x * y) + x;
}
```

Compiles fine. Now violate it:

<!-- doc-test: expect-error "@noalloc function 'evil' reaches 'mem::alloc'" -->
```fastc
use mem::alloc;

@noalloc
fn evil() -> rawm(u8) {
    unsafe {
        return alloc(cast(usize, 16));
    }
}
```

Diagnostic:

```text
Resolution error: @noalloc function 'evil' reaches 'mem::alloc'
(transitive call). Either drop the @noalloc annotation or refactor to
avoid the heap allocator.
```

The diagnostic points at the function declaration (not the inner
call), because the annotation contract is what's broken.

## `@alloc(none)` and `@alloc(bounded)`

Since 1.6 (#295, [RFC 0019](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0019-allocation-failure.md)).
Both are checked over the call graph, prelude included, at every level.

- **`@alloc(none)`**: nothing the function can reach allocates, and it calls
  nothing through a function pointer. Other C functions are assumed not to
  allocate and are listed (`ffi: name`).
- **`@alloc(bounded)`**: it allocates only by creating pre-sized containers
  (`vec::with_capacity`, `vec::try_with_capacity`, `vec::new`,
  `str::with_cap`, `str::try_with_cap`, `str::make`, `hashmap::with_cap_map`,
  `hashmap::new_map`, or a bounded function) at calls outside any loop or
  recursion, and nothing grows: push with `vec::push_within` /
  `str::push_byte_within`, whose `@requires(len < cap)` is proven or checked
  on entry (a trap, never a reallocation).

The prelude's growing operations trap when memory runs out; each user
function that calls one is listed in the assumptions ledger (`allocation`).
The `try_` variants return `res(_, AllocError)` instead:

```fastc
fn add(v: mref(Vec[i32]), x: i32) -> i32 {
    if let err(e) = vec::try_push(v, x) {
        discard(e);
        return -1;
    }
    return 0;
}

@alloc(none)
fn total(v: ref(Vec[i32])) -> i32 {
    let s: i32 = 0;
    let i: usize = 0;
    while (i < vec::len(v)) {
        s = math::add_sat_i32(s, vec::get(v, i));
        i = i + 1;
    }
    return s;
}

fn main() -> i32 {
    let v: Vec[i32] = vec::new(0);
    let r: i32 = add(addrm(v), 2);
    let t: i32 = total(addr(v));
    vec::release(addrm(v));
    if (r != 0) || (t != 2) { return 1; }
    return 0;
}
```

## `@requires` and `@ensures`

### Grammar

```text
@requires(<expr>)
@ensures(<expr>)
fn name(...) -> T { ... }
```

The expression is a normal boolean fastC expression evaluated in the
function's parameter scope. `@ensures` additionally binds `result` to
the about-to-return value.

### Semantics

These are preconditions and postconditions. A clause that is not
proven lowers to a runtime check:

```c
if (!cond) fc_trap();
```

at the appropriate edge: `@requires` at function entry, `@ensures` at
every `return` site, with `result` bound to the returned expression.
The discharge tiers (syntactic, interval, and Z3 with `--prove` or at
V2/V3) remove the check of a clause they prove.

See [Contracts](contracts.md) for the full design, including the tier
boundary between syntactic and SMT discharge.

### Example

```fastc
@requires(n > 0)
@ensures(result >= 0)
fn isqrt(n: i32) -> i32 {
    let r: i32 = 0;
    while (((r + 1) * (r + 1)) <= n) {
        r = r + 1;
    }
    return r;
}
```

Calling `isqrt(-1)` traps at entry. Returning a negative value would
trap at the `return`. It cannot, given the loop, but the check stays
unless the verifier proves it (here it needs a loop `@invariant`, see
[Refinement types and invariants](refinements.md)).

## `@purity(pure | effect | io)`

### Grammar

```text
@purity(pure)
@purity(effect)
@purity(io)
```

Exactly one argument. The three levels form a totally-ordered scale.

### Semantics

- `pure` — the function must be free of allocation, observable I/O,
  and structured logging via the transitive call graph.
- `effect` — the function may mutate state but does not perform I/O.
  Documentation only.
- `io` — the function performs observable I/O. Documentation only.

### Enforcement

`crates/fastc/src/annotation_check.rs` runs the same BFS walker as
`@noalloc`, with an expanded banned-list that includes the
allocator surface plus `io::*`, `log::*`, `http::*`, `fs::*`,
`net::*`, `env::*`, `time::*`, `rand::*` — every cap-using prelude
function.

Only `pure` is checked. `effect` and `io` flow through the AST and
surface in `fastc explain` JSON but never reject compilation.

### Example

```fastc
@purity(pure)
fn square(x: i32) -> i32 {
    return (x * x);
}
```

Compiles. Now make it impure:

<!-- doc-test: expect-error "@purity(pure) function 'impure' reaches 'io::println'" -->
```fastc
use io::println;

@purity(pure)
fn impure() -> i32 {
    println(cstr("hi"));
    return 0;
}
```

Diagnostic:

```text
Resolution error: @purity(pure) function 'impure' reaches 'io::println'
(transitive call). Pure functions cannot allocate, log, or perform I/O.
Drop the annotation or refactor to remove the side effect.
```

## `@panics(never | no_explicit | always | on = <expr>)`

### Grammar

```text
@panics(never)
@panics(no_explicit)
@panics(always)
@panics(on = <expr>)
```

### Semantics

- `never` (since 1.5, #179): no execution that starts in a
  state satisfying the function's `@requires` can trap. Every trap site
  the function can reach must be proven unreachable, at every
  verification level.
- `no_explicit`: the meaning `never` had up to 1.4. The function must not
  reach `fc_trap`, `panic`, `abort` or `exit` through the transitive call
  graph. Implicit traps (overflow, bounds, division) are not tracked.
- `always`: the function always traps. Documentation only.
- `on = <expr>`: the function traps when `<expr>` is true.
  Documentation only.

### What `@panics(never)` checks

| Trap site | Required |
|---|---|
| Safety checks in the body: signed overflow, `/` and `%` by zero and `MIN / -1`, shift range, bounds | the check obligation is `proven` |
| `@ensures` at each `return`, `@assert`, `@invariant`, values flowing into refined types | the obligation is `proven` |
| The `@requires` of every function it calls (call-site obligations) | the call-site obligation is `proven` |
| A user function it calls | that function is itself `@panics(never)` (and proven the same way) |
| A prelude or compiler-generated function it calls | its generated C has no reachable trap: no trap call in its body, and everything it calls is trap-free and checks nothing on entry |
| Its own `@requires` | nothing: they are the claim's assumption |

Two more ways to fail: a body the verifier does not model (a `switch`,
an `unsafe` block; reported as `unmodelled_body`) has no list of trap
sites, and a non-void body that can reach its end without a `return`
traps there (`missing_return`). At V2 and V3 the generated C of the
function is also checked: no trap call may be left in it once proven
checks are removed.

Outside the claim, and listed in the report as assumptions: `extern` C
functions (`ffi: name`) and runtime helpers (`runtime: fc_name`), which
are trusted not to trap; `unsafe` code in library functions, where
checks are left out (`unsafe: name`); allocation (`allocation`: the
allocator returns null rather than trapping); stack overflow; and
termination.

**`@panics(never)` and V3.** Since 1.6 ([RFC 0014](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0014-v3-no-runtime-traps.md))
V3 already requires the first three rows, the two extra failures and the
check of the generated C for every V3 function, so a V3 function's own
code keeps no trap. What `@panics(never)` adds is the callees (rows four
and five) and the claim at every level, V0 to V2 included.

A file with a `@panics(never)` function runs the SMT tier, as
`@verify(V3)` does. `fastc check` only runs the explicit-trap half; the
proofs run in `fastc build`, `fastc compile` and `fastc prove`.

### Example

```fastc
@requires((a >= -1000) && (a <= 1000))
@requires((b >= -1000) && (b <= 1000))
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(1, 2) - 3;
}
```

The bounds prove the addition cannot overflow, so the generated C of
`add` has no trap. Without them the build fails, naming the overflow
obligation and a counterexample:

<!-- doc-test: expect-error "is @panics(never), but a trap may be reachable" -->
```fastc
@panics(never)
fn add(a: i32, b: i32) -> i32 {
    return (a + b);
}

fn main() -> i32 {
    return add(1, 2) - 3;
}
```

```text
Verification error: `add` is @panics(never), but a trap may be reachable:
PO-1c27266380 overflow `a + b`: Z3 found inputs within @requires that make
it fire (counterexample a=1 b=2147483647)
help: add a @requires that excludes the counterexample, or guard the
operation; or drop @panics(never)
```

Both `never` and `no_explicit` reject an explicit trap call:

<!-- doc-test: expect-error "@panics(never) function 'boom' reaches 'abort'" -->
```fastc
extern "C" {
    unsafe fn abort() -> void;
}

@panics(never)
fn boom() -> i32 {
    unsafe {
        abort();
    }
    return 0;
}
```

Diagnostic:

```text
Resolution error: @panics(never) function 'boom' reaches 'abort'
(transitive call). Either drop the annotation or refactor to avoid the
trap path.
```

`fastc prove --output-format json` lists each `@panics(never)` function
under `panics`, with `status` (`proven` or `not_proven`), the `blocking`
trap sites (obligation ID, goal, status, counterexample) and the
`assumes` list; `fastc review` shows `Panics: never (proven ...)` or the
blocking sites. See [Prove & obligations](../cli/prove.md).

## `@stub`

*Since 1.6 ([#268](https://github.com/fastc-lang/fastC/issues/268)).*
`@stub` marks a function as an unfinished implementation: in parallel
development, the module another agent has not delivered yet.

- **Its `@panics(never)` is deferred**, whether its own or inherited from
  a spec: the claim is not checked and fails no build below V3.
  `fastc prove` lists it as `deferred` (JSON: `"status": "deferred"`, in
  the verdict's `panics_deferred`). A `@panics(never)` function that calls
  a stub is deferred too, unless something else blocks it: a stub never
  hides a real failure.
- **Nothing else changes.** The stub's contract obligations are reported
  as usual, and every unproven one keeps its runtime check, so a stub that
  breaks its `@ensures` traps instead of returning a wrong value. Callers
  rely on its `@ensures` exactly as on any function's.
- **A build at V3 fails on every `@stub`** (`is a @stub, and this build is
  at V3`), and so does every **release build** (`fastc build --release`,
  `fastc run --release`), whatever its level. `fastc spec check` lists a
  stub implementation as `stub` (accepted below V3, failing at V3) and
  `fastc review` flags it. A deferred claim can't ship.

Without the mark, a spec with `@panics(never)` fails every build of the
program while any implementation of it is unfinished, so no agent can
build or test its own module until the others are merged.

<!-- doc-test: traps -->
```fastc
@ensures(result > x)
@panics(never)
@stub
fn next_id(x: u32) -> u32 {
    // TODO: the real implementation (another task)
    return x;
}

fn main() -> i32 {
    return 0;
}
```

The stub breaks its `@ensures` (`result > x`), so its runtime check
stays and traps if it is called; the program builds below V3, and
`fastc build --level V3` fails until `next_id` is implemented and the
mark removed:

<!-- doc-test: expect-error "is a @stub, and this build is at V3" -->
```fastc
@verify(V3)
@stub
fn next_id(x: u32) -> u32 {
    return x;
}

fn main() -> i32 {
    return 0;
}
```

`@stub` can't annotate a `spec fn`: a spec states what every
implementation must do; whether one is finished is a fact about that
implementation.

## `@decreases` and `@terminates`

Since 1.6 (#294, [RFC 0018](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0018-termination.md)),
`fastc prove` says which functions are proven to terminate. Without that,
a proof says what holds *if* the function returns.

### Grammar

```text
@decreases(<expr>, ...)    before a `while` / `for` (with its @invariant
                           clauses), or before a recursive `fn`
@terminates                before a `fn`
```

Each component is an integer specification expression (no calls). Several
components are compared lexicographically.

### Semantics

- **A loop with `@decreases(m)`**: `m` is defined where each iteration's body
  starts, non-negative in every iteration that goes around again
  (`decreases_bound`), and smaller at every back edge (`decreases_step`).
- **A loop without one** whose condition is a comparison (`i < n`, `k >= 0`,
  or the first conjunct of an `&&` that is one) gets the measure the
  comparison gives; a counted loop (`while (i < n) { ...; i = i + 1; }`) is
  proven without a solver.
- **A recursive function** (one that can call itself, directly or through
  others) needs `@decreases` over its parameters on every function of the
  cycle; each call into the cycle must make it smaller while it is
  non-negative (`decreases_call`).
- **`@terminates`** claims the function always returns or traps: its loops
  and recursion are proven, it calls nothing through a function pointer,
  and everything it calls terminates. C functions are assumed to return
  (listed as `ffi: name`). The build fails at every level until it holds.
- A written `@decreases` has no runtime check, so V3 requires its proof.
  `[verification] require_termination = true` makes V3 require every
  function to be proven to terminate.

A loop's counterexample is reported only when running the function on the
inputs shown breaks the measure.

### Example

```fastc
// Each subtraction decreases the sum. Widen it before adding.
fn gcd(a: u32, b: u32) -> u32 {
    @decreases(cast(u64, a) + cast(u64, b))
    while ((a != 0) && (b != 0)) {
        if (a >= b) {
            a = a - b;
        } else {
            b = b - a;
        }
    }
    if (a == 0) { return b; }
    return a;
}

@terminates
@decreases(n)
fn fact(n: i32) -> i32 {
    if (n > 12) { return 0; }  // overflow
    if (n <= 1) {
        return 1;
    }
    let prev = fact(n - 1);
    if (prev < 1) || (prev > 39916800) { return 0; }  // 11!
    return n * prev;
}

fn main() -> i32 {
    if (gcd(12, 18) != 6) || (fact(5) != 120) { return 1; }
    return 0;
}
```

## `@mem(arena = <ident>)`

### Grammar

```text
@mem(arena = scratch)
@mem(arena = request)
```

The argument is an identifier naming an arena.

### Semantics

Documentation-only. The annotation declares which arena the
function's allocations come from; nothing checks or uses it yet.

For now, it parses and surfaces in `fastc explain` JSON.

### Example

```fastc
@mem(arena = scratch)
fn from_scratch(x: i32) -> i32 {
    return (x * 2);
}
```

## `@complexity(O(<shape>))`

### Grammar

```text
@complexity(O(1))
@complexity(O(n))
@complexity(O(log n))
@complexity(O(n log n))
@complexity(O(n^2))
@complexity(O(2^n))
```

Recognized shapes:

- `O(1)` — constant
- `O(n)` — linear
- `O(log n)` — logarithmic
- `O(n log n)` — linearithmic
- `O(n^k)` for k ≥ 2 — polynomial
- `O(2^n)` — exponential

Anything the parser does not recognize as one of the above falls
into the opaque `Other(s)` slot, carrying the raw string through to
agent tooling.

### Semantics

Documentation-only. Surfaces in `fastc explain` JSON so that agents
and reviewers can sort/filter functions by claimed cost class. The
compiler does not verify the claim.

### Example

```fastc
@complexity(O(n))
fn sum(xs: slice(i32), n: usize) -> i32 {
    let total: i32 = 0;
    for (let i: usize = cast(usize, 0); i < n; i = i + cast(usize, 1)) {
        total = total + at(xs, i);
    }
    return total;
}
```

## `@export_checked`

Since 1.6 (RFC 0024, #325). For a library entry point that
a host calls from C, Rust or anything else outside the program: the
caller isn't fastC, so nothing can prove the function's `@requires` at
the call.

### Grammar

```text
@export_checked
```

### Semantics

- Every `@requires` of the function is checked on entry at every
  verification level, V0 included, even where every call in the program
  proves it: the check is never removed for being proven at call sites
  (#87). Refined parameters are checked on entry too.
- A violation stops the call before the body runs: the check prints the
  obligation ID, the clause and the function to stderr and aborts the
  process, like any failed contract check.
- The generated C header (`fastc build`, `fastc compile --emit-header`)
  has a comment above the function's prototype that lists the
  preconditions and says what happens when one is violated.
- At V3 the kept checks are entry checks, not goals, so they never fail
  the build (RFC 0014). Inside the function, proofs assume the
  `@requires` as usual: the check guarantees them.

A build that writes a header already keeps every entry check today; the
annotation makes the guarantee part of the function's signature, so it
holds at V0, in a build without a header, and whatever later changes
decide about functions a header doesn't declare.

### Enforcement

An error on a function with no `@requires` (there is nothing to check;
add the precondition the host must meet), on a generic function (it has
no C symbol; export a non-generic wrapper), on a function that is not
`pub` (it is `static`, so no host could call it), and on a test.

### Example

```fastc
@export_checked
@requires(len <= 1048576)
pub fn checksum(len: usize) -> usize {
    return len % 255;
}

fn main() -> i32 {
    return cast(i32, checksum(10));
}
```

The header declares:

```text
/* Checked entry point (fastC @export_checked). The caller must meet
 * every precondition below. Each is checked on entry in every build,
 * at every verification level; a call that violates one does not run
 * the function: it prints the clause to stderr and aborts the process.
 *   @requires(len <= 1048576)
 */
size_t checksum(size_t len);
```

## `@overflow(wrap)`

Since 1.6 (RFC 0033, #403). Unsigned `+`, `-` and `*` (and
unary `-`) trap when the exact result doesn't fit the type, like signed
arithmetic: below 0 or above the maximum. A function that computes
modulo 2^N on purpose (a hash, a checksum, a random-number generator,
sequence-number arithmetic) says so.

### Grammar

```text
@overflow(wrap)
```

`wrap` is the only mode: checked arithmetic is the default and has no
annotation.

### Semantics

- In the function's body and in its contract clauses, unsigned `+ - *`
  and `-x` (`u8` .. `u64`, `usize`) wrap modulo 2^N (a `usize` at the
  target's width), never trap, and are not obligations. The verifier
  models the wrapped value exactly, so a clause about it is proven or
  disproved for what the C computes, and a caller that assumes the
  function's `@ensures` assumes the wrapped value.
- Signed arithmetic, division, shifts and every other check are
  unchanged.
- It applies to the function it is on, not to the functions it calls
  nor to closures written in it.
- Index and length arithmetic in the function wraps too: keep wrapping
  functions small, with the hash or checksum step and little else.

For one operation, `math::add_wrap_u32(a, b)` (and `sub_wrap` /
`mul_wrap`, for `u8` .. `u64`, `usize` and `i8` .. `i64`) gives the same
wrapped result in a function that is otherwise checked.

### Example

```fastc
/// FNV-1a: multiplication modulo 2^64 is the point.
@overflow(wrap)
fn fnv1a(s: slice(u8)) -> u64 {
    let h: u64 = cast(u64, 14695981039346656037);
    let i: usize = cast(usize, 0);
    while (i < s.len) {
        h = ((h ^ cast(u64, at(s, i))) * cast(u64, 1099511628211));
        i = (i + cast(usize, 1));
    }
    return h;
}

fn main() -> i32 {
    return cast(i32, (fnv1a(bytes("fastc")) & cast(u64, 1)));
}
```

## `@pure` and `@nodiverg`

These are the pre-v1.3 boolean-flag annotations. They predate the
structured `@purity` / `@panics` forms.

- `@pure` — declares the function is side-effect-free.
- `@nodiverg` — declares the function does not diverge (no infinite
  loops, no unconditional traps).

Both are documentation-only and remain accepted for source
compatibility. New code should prefer `@purity(pure)` and
`@panics(never)` (or `@panics(no_explicit)`), which the compiler enforces.

## `@test`

### Grammar

```text
@test
fn name() -> void { ... }

test {
    fn name() -> void { ... }
}

test "name" { ... }          (since 1.5)
```

No arguments. A `test { ... }` block marks every function inside it,
like `@test` on each. A `test "name" { ... }` block is a test whose body
is the block.

### Semantics

A test returns `void` and takes no parameters. It passes by returning
and fails by trapping: a failed `@assert`, a violated contract, a runtime
check or a crash. [`fastc test`](../cli/test.md) (since 1.5) builds the
tests and runs each one in its own process; it rejects a test that
returns a value, takes parameters or has a `@requires`.

`fastc check` and `fastc build` resolve and type-check tests like any
other function (since 1.4; before, they were removed before type
checking, [#190](https://github.com/fastc-lang/fastC/issues/190)) and
then remove them, so they never reach the C output. `fastc explain`
reports them with `"is_test": true`, and a `test "..."` block's name as
`"test_name"`.

### Example

<!-- doc-test: tests -->
```fastc
fn isqrt(n: i32) -> i32 {
    let r: i32 = 0;
    while (((r + 1) * (r + 1)) <= n) {
        r = r + 1;
    }
    return r;
}

@test
fn isqrt_zero_is_zero() -> void {
    let r: i32 = isqrt(0);
    @assert(r == 0);
}

test {
    fn isqrt_of_nine() -> void {
        let r: i32 = isqrt(9);
        @assert(r == 3);
    }
}

test "isqrt rounds down" {
    let r: i32 = isqrt(10);
    @assert(r == 3);
}
```

## `@repr(C)`

A struct attribute (not a function annotation) used at the FFI
boundary. It marks the struct as one whose C layout (field order and
padding) is relied on by C code. fastC emits every struct as a plain C
struct with fields in declaration order; `@repr(C)` records the intent.

```fastc
@repr(C)
struct Header {
    magic: u32,
    version: u16,
    flags: u16,
}
```

See [C Interop](../c-interop/index.md) for the full FFI surface.

## How annotations flow through agent tooling

Every function's annotations are recorded on the AST and surface in
`fastc explain <file>` JSON, one entry per function. The keys are:

- `purity`: `"pure"` | `"effect"` | `"io"` | `null`
- `panics`: `"never"` | `"no_explicit"` | `"always"` | `"on(<expr>)"` | `null`
- `complexity`: the shape as written, e.g. `"O(n log n)"` | `null`
- `mem`: `"arena=<ident>"` | `null`
- `annotations`: the bare flags present, from `"noalloc"`, `"pure"`,
  `"nodiverg"`
- `requires` / `ensures`: each clause, printed fully parenthesised
- `is_test`, `is_unsafe`: booleans; `test_name`: the name of a `test "..."` block, or `null`
- `implements`: the bound spec item, or `null`

A sample fragment (some keys left out), for the `sum_first_n` function
in the next section:

```json
{
  "functions": [
    {
      "name": "sum_first_n",
      "annotations": ["noalloc"],
      "requires": ["(n >= 0)"],
      "ensures": ["(result >= 0)"],
      "mem": null,
      "panics": null,
      "purity": "pure",
      "complexity": "O(n)",
      "is_test": false,
      "test_name": null,
      "is_unsafe": false,
      "implements": null
    }
  ]
}
```

This is the agent-facing surface. Tools like reviewers, capability
auditors, and `cert-report` consume it directly — they never re-parse
the source.

## Multiple annotations on one function

Annotations stack. The canonical ordering, from outermost (capability
class) to innermost (proof obligation), is:

```fastc
@purity(pure)
@complexity(O(n))
@noalloc
@requires(n >= 0)
@ensures(result >= 0)
fn sum_first_n(n: i32) -> i32 {
    let total: i32 = 0;
    let i: i32 = 0;
    while (i < n) {
        total = total + i;
        i = i + 1;
    }
    return total;
}
```

What each one buys:

- `@purity(pure)`: the compiler checks that no I/O, logging or
  allocator call is reachable.
- `@complexity(O(n))`: documents the cost class for agent tooling.
- `@noalloc`: the compiler checks that no allocator call is reachable.
- `@requires(n >= 0)`: checked on entry unless proven at every call.
- `@ensures(result >= 0)`: checked on return unless proven.

`@purity(pure)` already implies `@noalloc`'s banned-list at the
allocator end, so stating both is belt-and-braces; the enforcer
handles it cleanly because each annotation runs its own BFS.

Order in the source file is free — the compiler reads them as a set,
not a sequence. The order above is the convention because it reads
top-down from "what kind of function is this" to "what must hold when
you call it".

## Cross-links

- [Contracts deep-dive](contracts.md) — full semantics of
  `@requires` / `@ensures`, the tier-1/tier-2 discharge split, and
  the runtime trap protocol.
- [CLI: `fastc explain`](../cli/explain.md) — the JSON surface that
  agent tooling consumes.
- [CLI: `fastc compile --output-format=json`](../cli/compile.md) —
  machine-readable compilation output.
- [Power-of-10 reference](../reference/power-of-10.md) — the rule set
  that motivates `@noalloc`, `@panics(never)`, and the bounded-loop
  posture.
