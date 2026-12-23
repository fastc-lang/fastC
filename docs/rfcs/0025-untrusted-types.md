# RFC: Untrusted and validated types (`untrusted(T)` and `@validator`)

- Author(s): fastC maintainers
- Discussion: [#314](https://github.com/fastc-lang/fastC/issues/314) (from rbrowse's attack-surface review); related: [#307](https://github.com/fastc-lang/fastC/issues/307), [#308](https://github.com/fastc-lang/fastC/issues/308), [#316](https://github.com/fastc-lang/fastC/issues/316) (generated codecs), [#298](https://github.com/fastc-lang/fastC/issues/298) (the FFI boundary), [#183](https://github.com/fastc-lang/fastC/issues/183) (assumptions ledger), RFC 0002 (spec files), RFC 0007 / 0008 / 0016 (escape, ownership, no-alias), RFC 0017 (specs over runtime data)
- Status: draft (implemented for 1.6 on the `feat/untrusted-types` branch for review)

## Summary

A new type constructor, `untrusted(T)`, marks data a peer controls: bytes from a socket, a file another party can write, another process, a foreign function. Outside a function marked `@validator`, an untrusted value can be copied, passed where `untrusted(...)` is expected, measured (`.len`) and projected (a field, an element or a dereference of it is untrusted too), and nothing else: no condition, operator, index, cast to a trusted type, call that takes the plain type, generic instantiation or store into a trusted place. Each refusal names the validators that accept the value. A validator takes untrusted input, returns trusted output and says what "valid" means with an `@ensures` (or a refined return type), which the verifier proves or checks at each return. The escape hatch, `peer::assume_valid(x)`, is listed in the assumptions ledger and by `fastc caps`. The rule is a type-checker discipline with no run-time representation: an accepted program compiles to the same C as without `untrusted`.

## Motivation

Most browser exploits that escape a sandbox have one shape: a privileged process receives bytes from a compromised renderer and acts on a value nobody validated, using an IPC field as an index, an origin at face value, a length before it was checked. fastC proves what a function does with its inputs, but until now it could not tell an input from a hostile peer from one the program built. A validator could exist and a new code path skip it; review was the only defence.

<!-- doc-test: expect-error "untrusted data used as an index" -->
```fastc
@validator
@ensures(unwrap_or(result, cast(usize, 0)) < 16)
fn parse_tab(msg: untrusted(slice(u8))) -> opt(usize) {
    if msg.len < 1 {
        return none(usize);
    }
    let t: usize = cast(usize, at(msg, 0));
    if t < 16 {
        return some(t);
    }
    return none(usize);
}

fn close_tab(open: slice(u32), msg: untrusted(slice(u8))) -> u32 {
    return at(open, at(msg, 0));   // rejected: the peer's byte picks the slot
}

fn main() -> i32 {
    return 0;
}
```

The error names `parse_tab`, the validator that takes this value. The fix is to call it and use what it returns.

## Design

### The type

`untrusted(T)` is written in any type position: parameters, return types, locals, struct fields, `opt` / `res` payloads, function types, extern signatures. `untrusted` is a hard keyword since 1.6 (owner decision, #326; RFC 0031): it is never a name, and `fastc fix` renames an old identifier to `untrusted_2`, one file at a time. `untrusted(untrusted(T))` is `untrusted(T)`, and a reference to untrusted data is an untrusted reference: `ref(untrusted(T))` is `untrusted(ref(T))`. A mutable reference keeps its shape: `mref(untrusted(T))` points at an untrusted cell, and a write through it stores untrusted data.

### What untrusted data can do

| Allowed | Result |
|---|---|
| copy, move, `let x: untrusted(T) = u;`, return as `untrusted(T)` | untrusted |
| pass to a parameter of type `untrusted(T)` (C functions included) | |
| a field `u.f`, an element `at(u, i)` with a trusted `i`, `deref(u)`, `addr(u)` | untrusted |
| `.len` of an untrusted slice or `Vec`, `peer::str_len` of a `Str` | **trusted** (the size of the buffer the runtime filled) |
| `cast(untrusted(U), u)`, `bit_cast(untrusted(u64), u)` | untrusted |
| a trusted `T` where `untrusted(T)` is expected | untrusted (widening) |

Everything else is an error: a condition (`if`, `while`, `for`), a `switch`, a `match` or `if let` on an untrusted enum, `opt` or `res`, `is(u, E_V)`, `is_*` and `unwrap_or` on an untrusted `opt` / `res` (which variant it is, is a decision), `is_nan`, `is_finite` and `signbit` on an untrusted float (RFC 0020: they classify the peer's value; an untrusted `f64ieee` is otherwise a scalar like any other), every operator (a comparison is a decision; arithmetic makes a new value from peer data), an index, a cast to a trusted type (including a pointer cast in `unsafe` and a `bit_cast`), a call through an untrusted function value, a method call on an untrusted receiver (`x.eq(...)`), a call that takes `T`, and every flow into a trusted place (a `let`, an assignment, a `return`, a struct field, an enum payload, an argument, an `opt`). A payload declared `untrusted(T)` is untrusted like a struct field, and so is a `match` binder bound from it. Contracts follow the same rule: `@requires(m < 3)` on an untrusted `m` is an error, `@requires(m.len < 4096)` is not.

Three rules close the laundering paths a type alone would leave open:

- **Generics.** A type parameter can't be bound to untrusted data: inside `fn id[T](x: T) -> T`, or `vec::push`, a `T` could be compared or used as an index. A parameter declared `untrusted(T)` binds `T` to the payload, so generic code that only passes untrusted data on is fine.
- **Mutable references.** Widening applies only at the top of a type and only to values without a mutable reference: `mref(u32)` is not an `untrusted(mref(u32))` or an `mref(untrusted(u32))`, since the callee could store untrusted data through it into the caller's trusted variable. The same holds for a struct with an `mref` field.
- **Function values.** `fn(u32) -> u32` is not a `fn(untrusted(u32)) -> u32`: the function would read its argument as trusted.

### Validators

```fastc
const MAX_TABS: u32 = 64;

enum DecodeError {
    Short,
    Range,
}

/// The tab a message names: its first byte, below MAX_TABS.
@validator
@ensures(unwrap_or(result, cast(u32, 0)) < MAX_TABS)
fn parse_close_tab(msg: untrusted(ref(Str))) -> res(u32, DecodeError) {
    if str::byte_count(msg) < 1 {
        return err(DecodeError_Short);
    }
    let id: u32 = cast(u32, str::byte_at(msg, 0));
    if id >= MAX_TABS {
        return err(DecodeError_Range);
    }
    return ok(id);
}

fn on_message(msg: untrusted(Str)) -> u32 {
    let m: untrusted(Str) = msg;
    let r: res(u32, DecodeError) = parse_close_tab(addr(m));
    peer::release_str(addrm(m));
    if let ok(tab) = r {
        return tab;
    }
    return MAX_TABS;
}

fn main() -> i32 {
    let s: Str = str::make();
    str::push_byte(addrm(s), 3);
    return cast(i32, on_message(s));
}
```

A function marked `@validator`:

- takes at least one parameter whose type mentions `untrusted`;
- returns a type that does not (`res(T, E)`, `opt(T)`, `bool`, a struct, ...);
- has an `@ensures` (its own or its spec's) or a refined return type (`type TabId = u32 where self < 64;`). That clause is the meaning of "valid". At every level that checks contracts, each `return` is proven to meet it or checked there at run time; at V3 it must be proven. A payload clause (`unwrap_or(result, ...)`) is checked at run time until VIR models `res` / `opt` payloads; `is_ok(result) == (...)` clauses and refined returns are proven today.

Inside a validator, untrusted data reads as its plain type. A validator is the one place a reviewer must read to know what crosses the boundary, and `fastc caps` lists them all.

The prelude is trusted (it is in the TCB already) and reads untrusted data the same way. It adds:

| Function | |
|---|---|
| `net::recv_untrusted(c, max) -> res(untrusted(Str), NetError)` | `net::recv`, typed as peer data |
| `fs::read_bytes_untrusted(c, path) -> res(untrusted(Vec[u8]), FsError)` | `fs::read_bytes_res`, typed as data another party can write |
| `io::read_line_untrusted() -> opt(untrusted(Str))` | `io::read_line`, typed as input |
| `proc::output_untrusted(c, prog, args) -> res(untrusted(ProcOutput), ProcError)` | `proc::output_res`, typed as another process's output |
| `peer::str_len(s: untrusted(ref(Str))) -> usize` | the length, trusted |
| `peer::release_str`, `peer::release_bytes` | free untrusted data without reading it |
| `peer::assume_valid[T](x: untrusted(T)) -> T` | the escape hatch |

The existing readers keep their types, so no program changes meaning. A C function declared `-> untrusted(T)` produces untrusted data; one that takes `untrusted(T)` consumes it (C is outside the rule: the ledger lists every extern call).

### Per-field granularity

A struct field can be `untrusted(T)`, so a decoder can return a message whose header it checked and whose body it did not, and validate the body field by field later; reading the trusted fields needs nothing. An `untrusted(S)` projects: `u.f` is `untrusted(F)`.

### Spec files

A `spec fn` may be `@validator` and may take `untrusted(T)`. Every implementation inherits `@validator` and the spec's `@ensures`, so "what valid means" is the approved spec, behind the spec-change gate (RFC 0002 / 0009), and an agent implementing it cannot weaken it. An implementation of a spec without `@validator` cannot read its untrusted parameters.

### The escape hatch and the reports

- `peer::assume_valid(x)` returns `x` as trusted. Each call is an `assumed_valid` assumption (`call 1`, `call 2`, ... per function) in every verdict: `fastc prove`, `fastc build`'s `assumptions.json`, `fastc review`, the MCP tools, the LSP hover, and `fastc assumptions --baseline` fails CI when a package gains one.
- `fastc caps` lists, per package, every validator (`validators`), every place untrusted data enters (`untrusted_inputs`: an untrusted parameter, a call to a `*_untrusted` reader or to an extern returning untrusted data) and every function using the escape hatch (`assumed_valid`). `fastc caps --baseline` counts a function that starts using `peer::assume_valid` as a new grant.

### Diagnostics

Every refusal says what the value was used as, shows its type, and names the validators that accept it:

```text
untrusted data used as an index: `at(msg, 0)` has type `untrusted(u8)`, and no validator has checked it
help: validate it first: call the validator `parse_tab(untrusted(slice(u8))) -> opt(usize)` and use the value it returns ...
```

When no validator takes the type, the help shows the validator to declare (`@validator @ensures(...) fn check(v: untrusted(u32)) -> res(T, E)`) and mentions `peer::assume_valid` last, as the listed escape hatch.

## Verification and soundness

`untrusted` adds no obligation and changes no proof: the type checker erases it once the program is accepted, so mono, lowering, VIR, the discharge pipeline, the Pancake backend and the C are what they were (no VIR change). What it adds is a guarantee about *which code can make a decision on peer data*: in safe fastC, only a validator, the trusted prelude and `peer::assume_valid` (listed). A validator's own correctness is its `@ensures`, held to the level like any other contract.

Out of scope, and said so in THREAT_MODEL.md: an extern declaration is the author's claim about where its data comes from (a C reader declared `-> i32` gives trusted data); `unsafe` code that copies bytes through raw pointers and C code can move peer data into a trusted place; a validator whose `@ensures` is too weak lets too much through (the misleading-contract lints, `fastc mutate` and review apply as for any contract).

The adversarial corpus has ten cases (200-209): laundering through a generic, a struct, a closure, a pointer cast, a C function, a trait method, a widened `mref`, a validator without a contract, the escape hatch added after a baseline, and the documented extern limit.

## Fit with DIRECTION.md

It turns a review rule into a compiler rule (principle: the compiler refuses the path, not a linter), keeps zero run-time cost (the generated C is unchanged), keeps escape hatches visible in the ledger, and gives agents a diagnostic that names the function to call. It fits the capability model: capabilities say what code may *do*, `untrusted` says what data it may *trust*.

## Compatibility

Breaking for identifiers named `untrusted` (1.6): `untrusted` is a hard keyword. Run `fastc fix FILE` to rename them to `untrusted_2` or the next unused suffix in that file; the rename is per file, so a name used from other files must be renamed there too. Otherwise additive: `untrusted(` in a type position and `@validator` were parse errors before. Existing prelude functions keep their types; the untrusted readers are new names. Making `net::recv` and friends return `untrusted(...)` would be a further breaking step, left to a later major if wanted.

## Cost

One `TypeExpr` variant, about 600 lines in the type checker and a new module (`untrusted.rs`), arms in the passes that walk types before type checking (resolve, refine, desugar, specs, fmt, LSP). No cost after type checking: the AST is erased once. The checks are local to each expression; type checking time is unchanged within noise.

## Alternatives

- **Naming conventions and review**: what browsers do today, and where IPC sandbox escapes come from.
- **Newtype wrappers in a library**: anyone can construct or unwrap them; the point is that the compiler refuses the path.
- **Run-time taint tracking**: costs performance and finds the problem only when the path runs.
- **Taint as an effect on functions rather than a type**: coarser (a whole function is tainted) and gives no per-field granularity.
- **Allowing arithmetic on untrusted data (result untrusted)**: convenient for decoders, but an overflow check on peer data is itself a decision; validators can do arithmetic.

## Unresolved questions

- Whether 2.0 makes the existing prelude readers return `untrusted(...)` (breaking).
- Generated codecs (#316) should emit validators; their spec shape is to be settled there.
- Whether `unsafe` code should be allowed to read untrusted data (today it can't, except through raw pointer copies).
