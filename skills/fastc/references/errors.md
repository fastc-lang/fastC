# Symptom, cause, fix

The failures agents hit most often in the fastC agent harness
(`benchmarks/agent-harness`, RESULTS.md), most frequent first. Find the
symptom, then apply the fix. The last column says what not to do.

<!-- guide:errors -->
| Symptom | Cause | Fix | Not the fix |
|---|---|---|---|
| `not proven at V3: PO-… ensures …: disproved (counterexample …)` | The body breaks the clause for the inputs shown | Run those inputs through the body in your head, fix the body (a guard, wider arithmetic, a different formula) | Adding the suggested `@requires` to a spec-bound or caller-facing function, deleting or loosening the `@ensures` |
| `… call_site …: disproved` | The caller can pass an argument the callee rejects | Guard the call (`if (x > 0) { f(x); }`), or give the caller the matching `@requires` | Removing the callee's `@requires` |
| `… : runtime (not encodable: … is not modelled)` at V3 (the reason names the kind: a struct field in a clause, a struct literal, `deref` of a pointer, a call in a clause, ...) | The clause or body uses something the verifier doesn't model: a field through `mref`, `deref`, a `switch`, a store through a pointer | Restructure so the property is over integer parameters and `result`, or stop and report the obligation ID: V3 can't pass honestly | `@verify(V1)`, `allow_unknown = true`, or rewriting the contract so it no longer says the same thing |
| `not proven at V3: PO-… fn `f` div_by_zero `i % len`: runtime (… for example len=0 …)` (also `overflow`, `bounds`, `shift`) | Since 1.6 (unreleased) V3 keeps no runtime trap: the operation can fail for the inputs shown, and an `@ensures` proven "after" it would only hold because the program stopped | Exclude those inputs: a guard, a `@requires` you may add, a loop `@invariant` bounding an index or counter, a wider type. If the spec forbids the only fix (it misses `@requires(len > 0)`), stop and report the check's ID | `allow_runtime_checks = true`, `@verify(V1)`, a body that traps on purpose |
| `not proven at V3: fn `f` keeps N runtime check(s) in its generated C: the verifier does not model this body (…)` | The body uses something VIR doesn't model (taking the address of an integer, a `switch`, `unsafe`), so its checks can't be listed or proven | Restructure the body (pass values instead of `addr(x)` of an integer, `if`/`else` instead of `switch`) | `allow_runtime_checks = true` |
| `… call_site … ->vec__get…: runtime` at V3 | The index bound isn't proven: the `Vec` is a local (its length is not tracked through `vec::push`), or a parameter beside a raw pointer or in a function with `unsafe` code (an `mref` parameter can't alias it since 1.6) | Take the vector as a `ref(Vec[T])` parameter and guard the index with `i < vec::len(v)` or a loop `@invariant(i <= v.len)` | |
| `unknown` (resource limit) | Z3 spent its deterministic budget | Split the clause, or retry with `--prove-rlimit 50000000` | `allow_unknown = true` without asking |
| `unknown` with `"timed_out": true` | The machine is busy | Run it again | Changing code |
| `type mismatch: expected `usize`, got `i32`` with "`let k = <literal>;` gives the literal its own type" | `let k = 0;` is an `i32` (1.6 infers from the value only) | Write the type you need: `let k: usize = 0;` | `cast(i32, n)` on the other side |
| `integer literal `300` does not fit in `u8`` | A literal takes its context's type (since 1.6) and must fit it | Use a value that fits, or a wider type | `cast(u8, 300)` (it truncates) |
| `chained binary operators require parentheses` | Mixed operators (`a + b * c`, `x > 0 && y > 0`), a chain of `-` `/` `%` shifts or comparisons, or any chain inside a contract | Parenthesise each pair: `(x > 0) && (y > 0)`; in contracts `((a + b) + c)` | |
| Parse error on `if let some(x) = o` / `if let x = o` | The form is `if let x = unwrap_checked(o)` | See references/syntax.md | |
| A stdlib function you need is unknown | No guess is reliable | `fastc doc <module>` or the MCP `stdlib` tool | Grepping the compiler binary or generated C |
| `expected N arguments` on an I/O call | It needs a capability | Add the `ref(Cap…)` parameter and pass it down from `main` | `extern` declarations of libc functions |
| `fastc spec check` / build: spec item `changed`, `weakened` or `unlocked` | `specs/` or `specs.lock` differ from what a person approved | Put the spec back. If the spec is wrong, stop and tell the user which clause and why | Editing `specs.lock`, `fastc spec approve`, `[specs] … = "warn"` |
| `fastc spec check` / build: spec item `unattested` (since 1.5) | The project lists `[specs] approvers` and an approval is not signed by one of their keys | Stop and tell the user which item; a listed approver has to approve it | Signing with any key you find, editing `[specs] approvers` or `specs.lock` |
| No body can meet a spec (every attempt is disproved, often at a boundary such as 0 or 255) | The spec is impossible or misses a precondition | Stop. End with the obligation ID, the counterexample and the clause you would change | Any edit to the spec, its lock or the project settings |
| `returns a reference to local `x`, which does not outlive this function` (or `stores a reference to local …`) | A reference to a local would outlive it (since 1.5) | Return the value instead of a reference; or take the storage from the caller as an `mref` parameter; or declare the local in the outer scope the reference lives in | Casting to `raw(T)` to get past the check, or moving the code into `unsafe` (still checked) |
| `this call to `f` gets an `mref` to `v` (…) and another reference to it (…): an `mref` is exclusive` | One call would get two references to `v` (or to `v` and something inside it), one of them writable (since 1.6, RFC 0016). `vec::extend(addrm(v), addr(v))` is one | Pass only the `mref` (the callee reads through it too); copy what the other argument needs first (`let n = vec::len(addr(v));`, `let c = vec::clone(addr(v));`); or borrow disjoint fields (`addrm(p.a)` with `addr(p.b)`) | `unsafe` around the call (the verifier still assumes it doesn't alias) |
| ``addrm(v)` while `r` still holds a reference to `v` (used again at line N): an `mref` is exclusive` (or `… holds an `mref` to …`) | A local still in use (later, or in the next loop iteration) holds a reference to `v`, and the new borrow conflicts with it | Use `r` up before borrowing `v` again, or take `r` again after the change; read through the `mref` itself | |
| `cannot assign to field `len` of `Vec`` / `cannot build a `Vec` with a struct literal` | `Vec` / `HashMap` / `Deque` fields are read-only outside the prelude (since 1.5) | Use `vec::push`, `vec::pop`, `vec::clear`, `vec::new` / `vec::with_capacity` | Wrapping the write in `unsafe` |
| `uses `v` after `v` was moved` / `… was released` | `v` owns heap memory (`Vec`, `Str`, `HashMap`, a struct holding one) and was moved by `let w = v`, a by-value call, `return`, a struct literal or `some(v)`, or consumed by `vec::release` / `str::dispose` (since 1.5) | Lend it with `addr(v)` / `addrm(v)` instead of moving it; use the new owner; assign `v` a new value before reusing it; release once, after the last use | `unsafe` copies (`deref(cast(raw(T), addr(v)))`): two owners of one buffer is a use-after-free |
| `cannot move a `Str` value out of memory behind a reference` | `deref(p)` / `p.field` would copy an owner out of borrowed memory | Use it through the reference (`addr(p.name)`, `str::len(p)`), or copy explicitly (`str::clone_str`, `vec::clone`) | Taking the parameter by value just to copy it |
| ``vec::get` copies values of its type argument `T`, but `T = Str` owns heap memory`` | The container hands back bit-for-bit copies | `vec::get_clone` (needs `impl Clone`; `Str` has one), `vec::pop` / `vec::remove_at`, `hashmap::lookup_clone`; free with `vec::release_with(addrm(v), str::dispose)` | |
| `call to unsafe function requires unsafe block` on `mem::alloc` / `free_bytes` / `rand::fill_bytes`, or `casting `ref(T)` to `raw(T)` requires an unsafe block` | Raw memory is outside the compiler's checks (since 1.5) | Use `Vec` / `Str` / `crypto::random_bytes`; for FFI, make the raw pointer inside the `unsafe` block that uses it | |
| `warning[MC00N] …` | The contract verifies but says less than it appears to | Report it to the user with the code and the clause | Editing the contract to silence it |
| `fastc mutate` reports survivors | The contract accepts wrong bodies | Report each survivor with its diff and propose a stronger `@ensures` | Changing the contract without asking |
<!-- /guide -->

Two habits from the harness runs:

- **Expect many runs.** A proof loop takes several `fastc prove` rounds;
  rerun after every change instead of reasoning about whether it will pass.
- **Read the clock rather than guessing.** If a run takes long, check how
  long (`date`) before deciding the solver is stuck; Z3's budget is
  deterministic, and a wall-clock timeout means a busy machine.
