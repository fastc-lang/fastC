# RFC: Inspecting `res(T, E)` and `opt(T)`: `if let ok/err/some`, `is_*` and `unwrap_or`

- Author(s): fastC maintainers
- Discussion: [#137](https://github.com/fastc-lang/fastC/issues/137)
- Status: draft (implemented for 1.3 on the `feat/res-inspection` branch for review)

## Summary

Make `res(T, E)` usable, and give `opt(T)` the same vocabulary, with four additive pieces:

1. **Patterns in `if let`**: `if let some(x) = o { }`, `if let ok(v) = r { }` and `if let err(e) = r { }`. After `if let ok(v)` the else branch may bind the error, `else err(e) { }`, and after `if let err(e)` the value, `else ok(v) { }`. The 1.0 form `if let x = unwrap_checked(e)` keeps working.
2. **Predicates**: `is_some(o)`, `is_none(o)`, `is_ok(r)`, `is_err(r)`. They are `bool` expressions, allowed in bodies and in `@requires`, `@ensures`, `@assert` and `@invariant`.
3. **`unwrap_or(e, d)`**: the payload of `some(v)` / `ok(v)`, else `d`.
4. **Inference for `ok(x)` / `err(e)`** from the type the context expects (a `let` annotation, an assignment's target, the return type, a parameter), so `return err(E_Bad);` in a function returning `res(i32, E)` typechecks.

The verifier models the variant: `@ensures(is_ok(result))`, `@requires(is_some(o))` at call sites, and branches on `if let` are proven or disproved like any other clause. Payloads are not modelled.

## Motivation

In 1.2 a `res` can be built but not used. `return err(E_Bad);` in a function returning `res(i32, E)` is a type error (the checker infers `res(void, E)`), nothing reads the variant, and `if let v = unwrap_checked(r)` on a `res` typechecks but emits C that does not compile. So the prelude's fallible APIs (`fs`, `proc`, the codecs) return `opt(T)` or `bool` and report the reason in a process-wide `last_error()`, errno-style:

```fastc
fn main() -> i32 {
    let caps: Caps = caps::init();
    let path: Str = str::from_cstr(cstr("/etc/hostname"));
    if let text = unwrap_checked(fs::read_to_str(addr(caps.fs_read), addr(path))) {
        str::dispose(addrm(text));
    } else {
        io::eprintln(fs::error_message(fs::last_error()));   // easy to forget, global state
    }
    return 0;
}
```

The error is easy to ignore, global state is not thread-safe, and none of it is visible to contracts: "the result is present" cannot be written (`result is some` does not parse; the contracts cookbook says so). This is the largest remaining ergonomics gap for real programs, and agents generating code against the prelude trip on it repeatedly.

## Design

### Syntax

```
if let some(x) = e BLOCK [else BLOCK]
if let ok(x)   = e BLOCK [else [err(y)] BLOCK]
if let err(y)  = e BLOCK [else [ok(x)] BLOCK]
if let x = unwrap_checked(e) BLOCK [else BLOCK]       // unchanged

is_some(e)   is_none(e)   is_ok(e)   is_err(e)          // bool
unwrap_or(e, d)                                         // T
```

Every word used is already a reserved token in 1.x (`some`, `ok`, `err`, `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap_or`), so no program that compiles today changes meaning. `is_ok` and friends had tokens but no parser rule.

The scrutinee of `if let` is followed directly by a block, so `if let some(p) = Point { ... }` would be ambiguous. As in Rust, a struct literal at the top level of the scrutinee is not parsed; write `(Point { ... })`. Inside parentheses and call arguments, struct literals parse as usual.

The formatter prints each form as written.

### Typing

| Form | Requires | Binds / has type |
|---|---|---|
| `if let some(x) = e` | `e: opt(T)` | `x: T` in the then block |
| `if let ok(x) = e` | `e: res(T, E)` | `x: T`; `else err(y)` binds `y: E` |
| `if let err(y) = e` | `e: res(T, E)` | `y: E`; `else ok(x)` binds `x: T` |
| `is_some(e)`, `is_none(e)` | `e: opt(T)` | `bool` |
| `is_ok(e)`, `is_err(e)` | `e: res(T, E)` | `bool` |
| `unwrap_or(e, d)` | `e: opt(T)` or `res(T, E)`, `d: T` | `T` |

`ok(x)` and `err(e)` take the other side of their `res` from the expected type, and `some(x)` checks its payload against the expected `opt(T)`'s `T`; this propagates through nested constructors (`some(ok(1))` against `opt(res(i32, E))`). Without an expected type they keep the 1.2 behaviour (`res(T, void)`), which is only usable where the other side doesn't matter (`is_ok(ok(1))`, `discard(...)`); binding the untyped side (`if let err(e) = ok(1)`) is an error. There are still no implicit numeric conversions: `unwrap_or(o, 0)` for `o: opt(i64)` needs `cast(i64, 0)`.

Diagnostics name the mismatch and the right tool, e.g.:

```
Type error: `is_ok` needs a `res` value, got `opt(i32)`
help: an `opt` is tested with `is_some(o)` / `is_none(o)`

Type error: `if let some(..)` needs an `opt` value, got `res(i32, E)`
help: a `res` is matched with `if let ok(v) = r` or `if let err(e) = r`

Parse error: the else branch of this if-let can only bind `err(name)`
```

### Semantics and C

The scrutinee is evaluated once, into a temporary:

```c
fc_res_int32_t_E __tmp1 = parse(s);
if (__tmp1.is_ok) { int32_t v = __tmp1.ok; ... } else { E e = __tmp1.err; ... }
```

`is_ok(e)` is `(e).is_ok`, `is_err(e)` is `!(e).is_ok` (`has_value` for `opt`). `unwrap_or(e, d)` evaluates both operands, left to right, like a function call (not lazily), then selects. There is no `match` and no exhaustiveness rule: a two-way `if let ... else` already covers both variants.

### Prelude (additive)

`fs` and `proc` gain `res`-returning variants of their value-returning calls, next to the existing `opt` + `last_error()` API, which is unchanged:

- `fs::read_bytes_res`, `fs::read_to_str_res`, `fs::stat_res`, `fs::list_dir_res` returning `res(T, FsError)`
- `proc::run_res`, `proc::output_res` returning `res(T, ProcError)`

The calls that return `bool` (`write_bytes`, `create_dir`, ...) keep only `last_error()`: a `res(void, E)` is not a valid type, and a meaningless payload would be noise. Deprecating `last_error()` is left to 2.0.

```fastc
fn main() -> i32 {
    let caps: Caps = caps::init();
    let path: Str = str::from_cstr(cstr("/etc/hostname"));
    if let ok(text) = fs::read_to_str_res(addr(caps.fs_read), addr(path)) {
        io::println(cstr("read it"));
        str::dispose(addrm(text));
    } else err(e) {
        io::eprintln(fs::error_message(e));
    }
    return 0;
}
```

## Verification and soundness

VIR (the verification IR) models an `opt` / `res` value by its **variant only**: a boolean that is true for `some` / `ok`.

- Locals, parameters and `result` of `opt` / `res` type carry that boolean. `is_some(x)` / `is_ok(x)` read it, `is_none` / `is_err` negate it.
- `some(v)` / `ok(v)` are `true`, `none(T)` / `err(e)` `false`; the payload is evaluated for its calls and traps and then forgotten.
- A call returning `opt` / `res` gives an unknown variant, constrained only by the callee's `@ensures` where those are assumed after the call (#87), as for every other result type.
- `if let` branches on the variant; the name it binds is an unknown value of the payload type (modelled if that type is).
- `unwrap_or(e, d)` is an unknown value of its type.
- At a call, an `opt` / `res` argument's variant is bound to the callee's parameter, so `@requires(is_some(o))` is checked per call site: `f(some(5))` is proven and `f(none(i32))` disproved.

So `@ensures(is_ok(result))`, `@ensures(is_some(result) == is_some(o))` and `@requires(is_some(o))` are proven or disproved with counterexamples (the result's variant is shown as `result is some/ok`), and `fastc prove`'s suggested preconditions fold `is_ok(ok(..))` to `true`. Everything unproven keeps its runtime check: the C for `@ensures(is_ok(result))` tests `__ensures_result.is_ok` before every return.

**What is assumed / not modelled.** Payloads are not modelled, so `@ensures(unwrap_or(result, 0) > 0)` is not provable and stays a runtime check, as does any clause relating a payload to the inputs. `unwrap_or` in a contract clause is not modelled. An argument whose variant VIR cannot express (a struct field of `opt` type, say) leaves the obligation unproven. When the caller's body is not modelled, call-site obligations over `opt` / `res` arguments stay unproven. None of these lose a check: VIR refuses what it cannot state exactly, and a refused clause or body keeps its runtime check.

Dropping a payload from the model is sound: it removes facts (no trap in the payload is assumed), never adds them, and a payload's calls are still lifted for their own call-site checks when VIR can express them.

## Fit with DIRECTION.md

- **Readable signatures over clever bodies**: `@ensures(is_ok(result))` and `-> res(Str, FsError)` say in the signature what `opt` plus a global `last_error()` hid in the body.
- **Soundness over completeness**: only the variant is modelled; the payload is left out rather than approximated.
- **Not a large language**: no new keywords, no general pattern matching, no `match`. Each form is a fixed two-way branch with at most one binding per branch.
- **Machine-readable first**: the diagnostics carry hints that say which form to use; obligation IDs are unchanged.

## Compatibility

Additive, for the next minor (1.3), under [VERSIONING.md](../../VERSIONING.md):

- New syntax uses only tokens that were already reserved; every 1.2 program parses and typechecks as before.
- `ok(x)` / `err(e)` / `some(x)` now take their type from context. This only accepts programs that were rejected before (`res(T, void)` never matched a declared `res(T, E)`).
- `if let x = unwrap_checked(r)` on a `res` used to emit C that did not compile; it now works (a fix that makes behaviour match the documentation).
- The prelude additions are new functions; no signature changes.
- VIR modelling more programs can only prove more obligations.

## Cost

- Language surface: three `if let` patterns, an optional else binding, four predicates and `unwrap_or`, all spelled with existing tokens.
- Compile time: negligible; one extra field per `if let` and two expression kinds through every pass. The prelude grows by six small wrappers.
- Verification: one boolean per `opt` / `res` variable; no new solver theories.

## Alternatives

- **`match` restricted to `opt` / `res`.** More general, but a second branching construct with arms, exhaustiveness rules and formatting decisions, for what `if let ... else` already expresses.
- **`result is some` / `r is ok` infix syntax** (the cookbook's sketch). Needs a new contextual keyword `is` and a new precedence level in a language that otherwise forbids chained operators. The `is_*` tokens already exist and read the same way; the function form keeps the grammar flat.
- **Field access (`r.is_ok`, `r.ok`).** Exposes the C layout as API and makes reading `r.ok` on an `err` possible.
- **`unwrap(r)` with a `@requires(is_ok(r))`-style obligation.** Attractive for verification, but it adds a trapping primitive; left for a later RFC (`unwrap` and `unwrap_err` stay reserved).
- **Do nothing.** Keeps the `opt` + `last_error()` workaround in every fallible API.

## Unresolved questions

- Should VIR model payloads of integer type (`ok(v)` with `v: i32`), making `@ensures(unwrap_or(result, 0) >= 0)` provable? It needs a pair per variable and is a natural follow-up.
- Should the `bool`-returning `fs` calls get a result form (for example `opt(FsError)`, `none` on success)?
- Should `last_error()` be deprecated in 2.0, and the `_res` variants become the primary names?
