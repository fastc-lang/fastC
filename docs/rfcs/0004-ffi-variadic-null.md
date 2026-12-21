# RFC: Variadic C functions in `extern` blocks, and a typed `null(T)` for raw pointers

- Author(s): fastC maintainers
- Discussion: [#181](https://github.com/fastc-lang/fastC/issues/181) (variadic externs), [#176](https://github.com/fastc-lang/fastC/issues/176) (null raw pointers)
- Status: draft (implemented for 1.4 on the `feat/ffi-variadic-null` branch for review)

## Summary

Two small FFI features:

1. An `extern` prototype may end in `...`, declaring a variadic C function. A call passes any number of further arguments; each must be an integer, a float, `bool` or a raw pointer, and is passed as the C type its default argument promotion gives it, written out as a cast in the generated C. fastC functions stay non-variadic.
2. `null(raw(T))` and `null(rawm(T))` are null raw pointers of the written type. They can be compared with `==` / `!=`, in code and in contracts. No new keyword: `null` keeps working as an ordinary name.

```fastc
opaque FILE;

extern "C" {
    unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
}

fn main() -> i32 {
    let buf: slice(u8) = bytes("................");
    let count: i64 = cast(i64, 42);
    unsafe {
        // count is passed as a C long long, which is what %lld reads.
        let p: rawm(u8) = cast(rawm(u8), addrm(at(buf, cast(usize, 0))));
        discard(snprintf(p, buf.len, cstr("%lld items"), count));
        let f: rawm(FILE) = fopen(cstr("/nonexistent"), cstr("rb"));
        if (f == null(rawm(FILE))) {
            return 0;
        }
    }
    return 1;
}
```

## Motivation

**Variadic functions.** `printf`, `snprintf`, `fprintf`, `open`, `fcntl` and `ioctl` are variadic, and so are many library logging and error APIs. `extern "C" { fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32; }` was a parse error. The documented workaround was to declare a fixed-arity prototype per call shape (which only works because fastC emits no prototype for libc functions, and is undefined behaviour for a function that fastC *does* prototype), or to write a C shim. The FFI safe-wrappers guide (#80) used a hand-written C library with `snprintf`'s contract for this reason.

**Null pointers.** C reports failure with `NULL` (`fopen`, `malloc`, `getenv`, `sqlite3_open`'s handle). A wrapper must check for it, but fastC had no way to write a null raw pointer: `cast(rawm(T), 0)` is rejected (no integer-to-pointer casts), and `rawm(T)` can't be cast to `raw(u8)`. Wrappers declared the runtime's internal helper `fc_rawm_null` themselves and cast its result, an undocumented detail of `fastc_runtime.h`. Agents writing FFI wrappers either copied that or skipped the check.

## Design

### Variadic externs

```text
fn_proto ::= "fn" IDENT [ type_params ] "(" [ param_list [ "," "..." ] ] ")" "->" type ";"
```

- `...` may end the parameter list of a function in an `extern` block, after at least one named parameter (C11 has no `f(...)`). Anywhere else it is a parse error: on a `fn` with a body, a trait method, a spec fn (`variadic parameters (...) are only allowed on C functions declared in an extern block`), or before the first named parameter.
- A call passes the named parameters as usual and any number of further arguments. Like every extern call (since 1.4, #167), it needs an `unsafe` block.
- A further argument must have one of the types C's default argument promotions handle without surprises, and is cast in the generated C to the type it is passed as:

  | fastC argument | passed as | `printf` conversion |
  |---|---|---|
  | `bool`, `i8`, `i16`, `i32`, `u8`, `u16` | `int` | `%d` (`%c` for a byte) |
  | `u32` | `unsigned int` | `%u`, `%x` |
  | `i64` / `u64` | `long long` / `unsigned long long` | `%lld` / `%llu` |
  | `usize` / `isize` | `size_t` / `ptrdiff_t` (no cast) | `%zu` / `%td` |
  | `f32`, `f64` | `double` | `%f`, `%g` |
  | `raw(u8)` / `rawm(u8)` | `const char *` / `char *` | `%s` |
  | any other `raw(T)` / `rawm(T)` | `void *` | `%p` |

  Byte pointers become `char` pointers so that `%s` accepts them; a byte pointer printed with `%p` must first be cast to another raw pointer type (`cast(raw(i32), p)`), since `-Wformat` (pedantic) rejects a `char *` for `%p`.

  `i64` is passed as `long long` rather than `int64_t`, which is `long` on 64-bit Linux and macOS and `long long` on Windows, so one format string (`%lld`) is right on every target. `u8` and `i8` arguments are promoted to `int` by C anyway; the cast states it.
- Any other argument type is a type error: a struct, slice, array, `opt`, `res`, `ref` / `mref`, function or enum value (`argument 2 has type Point, which can't be passed through ...`, with a hint to pass a raw pointer or a field). Passing an aggregate through `...` is legal C but is never what a format string or `va_arg` reader expects, and `ref` / `mref` would let a safe pointer escape into C without the `cast` that marks it.
- A variadic extern can only be called. Using its name as a value (`let f: fn(raw(u8)) -> i32 = printf;`) is a type error: fastC function types can't express `...`, and calling a variadic function through a non-variadic pointer type is undefined behaviour in C.
- The C prototype fastC emits for a variadic extern that no system header declares ends in `, ...`. For libc functions (`printf`, `snprintf`, ...) fastC emits no prototype, as before, so the C compiler checks the call against the header, including `-Wformat` checks of a literal format string against the casted arguments.
- `fastc fmt` keeps the `...`; `fastc caps` lists variadic externs like any other.

### `null(T)`

```text
builtin ::= ... | "null" "(" type ")"
```

- `null(raw(T))` has type `raw(T)`, `null(rawm(T))` has type `rawm(T)`. Any other type is a type error: `null(i32)` (`null needs a raw pointer type, got i32`, with a hint that `ref` / `mref` are never null and that `opt(T)` / `none(T)` are the safe "absent" value).
- It is allowed in safe code and in contracts. Creating or comparing a null pointer is harmless; dereferencing any raw pointer already requires `unsafe`.
- It lowers to a null pointer constant of the written C type, `((const T*)0)` / `((T*)0)`.
- **`null` is not a keyword.** The parser reads `null(` as this builtin only when the next token starts a type (`raw`, `rawm`, a primitive type, `ref`, ...), which no expression does. A function, variable or field named `null` keeps working, so no 1.x program changes meaning. A named type (`null(FILE)`) parses as a call; when no `null` is in scope, the resolver's hint says to write `null(rawm(FILE))`.

The existing prelude helpers `cli::null_arg()` / `cli::is_null(p: raw(u8))` and the runtime's `fc_rawm_null` stay; the docs now use `null(T)`.

## Verification and soundness

**Variadic calls** change nothing the verifier sees. Extern functions have no contracts, VIR treats an extern call as returning any value of its type, and arguments past the named parameters bind no callee parameter, so no call-site obligation mentions them. The promotion casts are value-preserving (every integer type up to 64 bits fits the C type it is cast to; `f32` to `double` is exact), so the C computes what the fastC says. What C does with the arguments (whether the format string matches them, how many it reads) is outside the guarantees, like every FFI call (THREAT_MODEL, *Escape hatches*). The cast table makes it reviewable: the C shows the exact type each argument is passed as, and the C compiler's `-Wformat` checks a literal format against it.

**`null(T)` is unmodelled.** VIR models integers, booleans and slice lengths, not pointers, and that does not change: a clause or condition that mentions a raw pointer (`p != null(raw(u8))`) is outside the provable subset. Such a `@requires` / `@ensures` keeps its runtime check at every level, and fails a V3 build, as any unmodelled clause does today; a call-site obligation whose clause mentions it is not generated or not proven. Nothing is assumed about pointer values, so nothing unproven loses a check. Modelling null-ness (a boolean per pointer variable, set by `null(T)`, comparisons and `addr`) is possible later without changing the syntax.

## Fit with DIRECTION.md

- **Soundness over completeness:** variadic arguments are restricted to types whose C passing is defined and value-preserving; null is never assumed by a proof.
- **Readable signatures:** the `...` is in the extern declaration, and the generated C spells out each argument's passed type. A null check reads as a comparison against a typed null, not a cast of a runtime helper.
- **Not a large language:** one token in extern prototypes and one builtin, with no new keyword. fastC functions stay non-variadic.
- **Portability:** `i64` / `u64` are passed as `long long`, so a format string is right on every supported target (Linux, macOS, Windows with MSVC, clang-cl and mingw-w64).
- **No ambient authority:** unchanged. Variadic C functions are reachable only through `extern` and `unsafe`, like every C function.

## Compatibility

Additive, for the next minor (1.4), under [VERSIONING.md](../../VERSIONING.md). `...` in a parameter list was a parse error. `null(<type>)` was a parse error (a type keyword can't start an expression), and `null` used as a name is unaffected. The documented fixed-arity workaround for `printf` keeps compiling.

## Cost

- Language surface: `...` at the end of an extern prototype; the `null(T)` builtin.
- Compile time: negligible (a flag per prototype, a cast per variadic argument).
- Maintenance: one AST field and one expression kind threaded through the passes that walk expressions; the promotion table in lowering.

## Alternatives

- **Require a C shim for every variadic function** (the other option in #181). Keeps the language smaller, but every project writes and builds the same C wrappers around `printf` and `snprintf`, outside fastC's checks and review tools.
- **Let `...` take any type and rely on C's promotions.** Structs and slices would pass silently, and `int64_t` would need `%ld` on Linux but `%lld` on Windows.
- **Type-checked format strings.** Checking `printf`-style formats against arguments is valuable, but it is specific to one family of functions, and the C compiler already does it for literal formats once the argument types are spelled out.
- **`is_null(p)` instead of a null value.** Covers checks but not passing NULL to C (`time(NULL)`, `strtol`'s `endptr`, an optional out-parameter), which `null(T)` also does. A comparison with `==` needs no new rule.
- **`cast(raw(T), 0)`.** Reads like C, but would open integer-to-pointer casts (or make literal `0` special), and `cast` is otherwise value-preserving.
- **Make `null` a keyword with an inferred type (`p == null`).** Shorter, but breaks programs that use `null` as a name, and needs bidirectional inference fastC doesn't otherwise have.

## Unresolved questions

- Should the verifier model null-ness, so `@requires(p != null(raw(u8)))` can be proven at call sites that pass `cstr("...")` or `addr(x)`?
- Should `fastc review` / `fastc explain` flag calls to variadic externs with a non-literal format argument?
