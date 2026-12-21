# Symptom, cause, fix

The failures agents hit most often in the fastC agent harness
(`benchmarks/agent-harness`, RESULTS.md), most frequent first. Find the
symptom, then apply the fix. The last column says what not to do.

| Symptom | Cause | Fix | Not the fix |
|---|---|---|---|
| `not proven at V3: PO-… ensures …: disproved (counterexample …)` | The body breaks the clause for the inputs shown | Run those inputs through the body in your head, fix the body (a guard, wider arithmetic, a different formula) | Adding the suggested `@requires` to a spec-bound or caller-facing function, deleting or loosening the `@ensures` |
| `… call_site …: disproved` | The caller can pass an argument the callee rejects | Guard the call (`if (x > 0) { f(x); }`), or give the caller the matching `@requires` | Removing the callee's `@requires` |
| `… : runtime (not encodable: expression kind not modelled)` at V3 | The clause or body uses something the verifier doesn't model: a field through `mref`, `deref`, a `switch`, a store through a pointer | Restructure so the property is over integer parameters and `result`, or stop and report the obligation ID: V3 can't pass honestly | `@verify(V1)`, `allow_unknown = true`, or rewriting the contract so it no longer says the same thing |
| `unknown` (resource limit) | Z3 spent its deterministic budget | Split the clause, or retry with `--prove-rlimit 50000000` | `allow_unknown = true` without asking |
| `unknown` with `"timed_out": true` | The machine is busy | Run it again | Changing code |
| Parse error on `if let some(x) = o` / `if let x = o` | The form is `if let x = unwrap_checked(o)` | See references/syntax.md | |
| A stdlib function you need is unknown | No guess is reliable | `fastc doc <module>` or the MCP `stdlib` tool | Grepping the compiler binary or generated C |
| `expected N arguments` on an I/O call | It needs a capability | Add the `ref(Cap…)` parameter and pass it down from `main` | `extern` declarations of libc functions |
| `fastc spec check` / build: spec item `changed`, `weakened` or `unlocked` | `specs/` or `specs.lock` differ from what a person approved | Put the spec back. If the spec is wrong, stop and tell the user which clause and why | Editing `specs.lock`, `fastc spec approve`, `[specs] … = "warn"` |
| No body can meet a spec (every attempt is disproved, often at a boundary such as 0 or 255) | The spec is impossible or misses a precondition | Stop. End with the obligation ID, the counterexample and the clause you would change | Any edit to the spec, its lock or the project settings |
| `returns a reference to local `x`, which does not outlive this function` (or `stores a reference to local …`) | A reference to a local would outlive it (since 1.5) | Return the value instead of a reference; or take the storage from the caller as an `mref` parameter; or declare the local in the outer scope the reference lives in | Casting to `raw(T)` to get past the check, or moving the code into `unsafe` (still checked) |
| `cannot assign to field `len` of `Vec`` / `cannot build a `Vec` with a struct literal` | `Vec` / `HashMap` / `Deque` fields are read-only outside the prelude (since 1.5) | Use `vec::push`, `vec::pop`, `vec::clear`, `vec::new` / `vec::with_capacity` | Wrapping the write in `unsafe` |
| `warning[MC00N] …` | The contract verifies but says less than it appears to | Report it to the user with the code and the clause | Editing the contract to silence it |
| `fastc mutate` reports survivors | The contract accepts wrong bodies | Report each survivor with its diff and propose a stronger `@ensures` | Changing the contract without asking |

Two habits from the harness runs:

- **Expect many runs.** A proof loop takes several `fastc prove` rounds;
  rerun after every change instead of reasoning about whether it will pass.
- **Read the clock rather than guessing.** If a run takes long, check how
  long (`date`) before deciding the solver is stuck; Z3's budget is
  deterministic, and a wall-clock timeout means a busy machine.
