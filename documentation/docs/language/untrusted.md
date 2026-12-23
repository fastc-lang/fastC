# Untrusted data and validators

*Since 1.6 (unreleased) ([#314](https://github.com/fastc-lang/fastC/issues/314)).
The design is in
[docs/rfcs/0025-untrusted-types.md](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0025-untrusted-types.md).*

`untrusted(T)` is the type of data a peer controls: bytes read from a
socket, a file another party can write, another process, or a C function
declared to return peer data. The compiler refuses every path from such
data to a decision until a **validator** has checked it, and every
refusal names the validator to call. What you can rely on: in safe fastC,
no branch, comparison, index, allocation size or call that takes the
plain type runs on peer data that no `@validator` (or the listed escape
hatch) has passed. What it does not cover: C code, `unsafe` raw-pointer
copies, and a validator whose `@ensures` is too weak.

Since 1.6, `untrusted` is a hard keyword: it can't be a name anywhere.
If you used it as one, run `fastc fix FILE` to rename it to
`untrusted_2` (or the next unused suffix) in that file. The rename is
per file: a module, function or field named `untrusted` that other files
use must be renamed there too.

## A message from a peer

```fastc
use io::print_int;

const MAX_TABS: u32 = 8;

enum DecodeError {
    Empty,
    BadTab,
}

/// The tab a "close tab" message names: its first byte, below MAX_TABS.
@validator
@ensures(unwrap_or(result, cast(u32, 0)) < MAX_TABS)
fn parse_close_tab(msg: untrusted(ref(Str))) -> res(u32, DecodeError) {
    if str::byte_count(msg) < 1 {
        return err(DecodeError_Empty);
    }
    let tab: u32 = cast(u32, str::byte_at(msg, 0));
    if tab >= MAX_TABS {
        return err(DecodeError_BadTab);
    }
    return ok(tab);
}

fn on_message(msg: untrusted(Str)) -> i32 {
    let m: untrusted(Str) = msg;
    let r: res(u32, DecodeError) = parse_close_tab(addr(m));
    peer::release_str(addrm(m));
    if let ok(tab) = r {
        return cast(i32, tab);
    }
    return -1;
}

fn main() -> i32 {
    let s: Str = str::make();
    str::push_byte(addrm(s), 3);
    print_int(on_message(s));
    return 0;
}
```

In a real program the message comes from `net::recv_untrusted`; here
`main` builds one, and a trusted `Str` may always be passed where an
`untrusted(Str)` is expected.

Reading the byte in `on_message` directly is refused:

<!-- doc-test: expect-error "call the validator `parse_close_tab" -->
```fastc
enum DecodeError {
    Empty,
}

@validator
@ensures(unwrap_or(result, cast(u32, 0)) < 8)
fn parse_close_tab(msg: untrusted(ref(Str))) -> res(u32, DecodeError) {
    if str::byte_count(msg) < 1 {
        return err(DecodeError_Empty);
    }
    return ok(cast(u32, str::byte_at(msg, 0)) % 8);
}

fn on_message(msg: untrusted(Str)) -> u8 {
    return str::byte_at(addr(msg), 0);
}

fn main() -> i32 {
    return 0;
}
```

```text
untrusted data can't be used where `ref(Str)` is expected: this value has type `untrusted(ref(Str))`, and no validator has checked it
help: validate it first: call the validator `parse_close_tab(untrusted(ref(Str))) -> res(u32, DecodeError)` and use the value it returns (`if let ok(v) = ...`). ...
```

## What untrusted data can do

| Allowed | Result |
|---|---|
| Copy it, move it, return it as `untrusted(T)`, pass it to an `untrusted(T)` parameter | untrusted |
| A field `u.f`, an element `at(u, i)` (with a trusted `i`), `deref(u)`, `addr(u)` | untrusted |
| A binder of a payload declared `untrusted(T)` (`E_V(x) => ...`), like a field | untrusted |
| `.len` of an untrusted slice or `Vec`; `peer::str_len(addr(s))` of a `Str` | trusted: it is the size of the buffer the runtime filled |
| `cast(untrusted(u64), u)`, `bit_cast(untrusted(u64), f)` | untrusted |
| Pass a trusted `T` where `untrusted(T)` is expected | untrusted |

Everything else is a compile error: `if`, `while` and `for` conditions,
`switch`, `match` and `if let` on an untrusted enum, `opt` or `res`
(which arm runs is a decision), `is(u, E_V)`, `is_ok` and `unwrap_or` on
one, `is_nan`, `is_finite` and `signbit` on an untrusted float, every
operator (`<`, `==`, `+`, `!`, ...), an index,
a cast to a trusted type (a pointer cast in `unsafe` and a `bit_cast`
too), a method call
on an untrusted receiver, a call through an untrusted function value, a
call to a function that takes the plain type, and a `let`, assignment,
`return`, struct field, enum payload (`E_V(u)`) or `opt` of the plain
type. A contract follows the
same rule: `@requires(m < 3)` on an untrusted `m` is an error,
`@requires(m.len < 4096)` is fine, and lets callers prove a size bound.

Three rules stop laundering through the type system:

- **Generics.** Untrusted data can't instantiate a type parameter (`id(m)`,
  `vec::push(addrm(v), m)`): inside, a `T` could be compared or used as an
  index. Declare the parameter `untrusted(T)` to pass it on.
- **Mutable references.** `mref(u32)` can't be passed as
  `untrusted(mref(u32))` or `mref(untrusted(u32))`: the callee could write
  untrusted data into your trusted variable.
- **Function values.** A `fn(u32) -> u32` is not a `fn(untrusted(u32)) -> u32`.

## Validators

A function marked `@validator`:

- takes at least one parameter of an untrusted type,
- returns a trusted type (`res(T, E)`, `opt(T)`, `bool`, a struct, ...),
- says what "valid" means with an `@ensures` (its own, or its spec's) or
  a [refined](refinements.md) return type.

Inside it, untrusted data reads as the plain type. The `@ensures` is held
to the build's level like any contract: each `return` is proven to meet
it or checked there at run time, and at V3 it must be proven. A clause
about the payload (`unwrap_or(result, ...)`) is a run-time check today,
because the verifier does not model `res` / `opt` payloads; a clause like
`is_ok(result) == (msg.len >= 4)`, or a refined return type, can be
proven.

<!-- doc-test: expect-error "does not say what valid means" -->
```fastc
@validator
fn parse_port(p: untrusted(u32)) -> opt(u16) {
    if p < 65536 {
        return some(cast(u16, p));
    }
    return none(u16);
}

fn main() -> i32 {
    return 0;
}
```

### In a spec file

A spec can declare the validator, so what "valid" means is approved like
any spec, and every implementation inherits `@validator` and the
`@ensures`:

```text
// specs/ipc.fcs
/// A port from a peer, 1 to 1023.
@validator
@ensures(unwrap_or(result, cast(u32, 1)) > 0)
spec fn port(raw_port: untrusted(u32)) -> opt(u32);
```

## Where untrusted data comes from

The prelude's readers keep their types; these new ones return untrusted data:

| Function | Returns |
|---|---|
| `net::recv_untrusted(c, max)` | `res(untrusted(Str), NetError)` |
| `fs::read_bytes_untrusted(cap, path)` | `res(untrusted(Vec[u8]), FsError)` |
| `io::read_line_untrusted()` | `opt(untrusted(Str))` |
| `proc::output_untrusted(cap, program, args)` | `res(untrusted(ProcOutput), ProcError)` |

A C function declared `-> untrusted(T)` returns untrusted data, and one
that takes `untrusted(T)` may be given it. The declaration is your claim:
a C reader declared `-> i32` gives trusted data, so declare peer readers
with `untrusted`. A struct field may be `untrusted(T)`, so a decoder can
return a message with a checked header and an unchecked body.

`peer::release_str(addrm(s))` and `peer::release_bytes(addrm(v))` free
untrusted data without reading it.

## The escape hatch

`peer::assume_valid(x)` returns `x` as trusted without validating it.
Every call is listed:

- in every verdict's assumptions, as `assumed_valid` (`fastc prove`,
  `build/assumptions.json`, `fastc review`, the LSP hover), and `fastc
  assumptions --baseline` fails when a package gains one
  ([Assumptions](../cli/assumptions.md));
- by `fastc caps`, which also lists every validator and every place
  untrusted data enters a package, and whose `--baseline` check fails
  when a function starts using it ([SBOM & caps](../cli/sbom-caps.md)).

Prefer a validator: it is the one place a reviewer reads to know what
crosses the boundary.
