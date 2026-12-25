# Language Guide

FastC is a systems programming language that compiles to C11. It combines familiar C-like syntax with modern safety features.

## Design Philosophy

- **Familiar** - If you know C, you can read FastC
- **Safe by default** - Runtime checks stop common bugs instead of letting them corrupt memory
- **Opt-in unsafe** - Escape hatches when you need them, visible in the source
- **Checks you can remove by proving them** - A check the verifier proves can't fire is left out of the C (V2 and V3)
- **Explicit where it is read** - Signatures, struct fields and contracts state every type; there are no implicit conversions between values, and mixed binary operators need parentheses. Since 1.6 bodies may be [compact](compact-bodies.md): `let n = vec::len(v);`, `i += 1`, `if i < n { }`

## Language Overview

### Types

| Category | Types |
|----------|-------|
| Integers | `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64` |
| Floats | `f32`, `f64` |
| Boolean | `bool` |
| Size | `usize`, `isize` |
| Pointers | `ref(T)`, `mref(T)`, `raw(T)`, `rawm(T)` |
| Containers | `arr(T, N)`, `slice(T)`, and `Vec[T]`, `HashMap`, `Str` from the prelude |
| Optional | `opt(T)` |
| Result | `res(T, E)` |
| Function | `fn(T, U) -> R` |
| User-defined | `struct`, `enum`, `opaque`, refinement types (`type Port = u16 where self > 0`) |

### Functions

```fastc
fn add(a: i32, b: i32) -> i32 {
    return a + b;
}

fn greet() -> void {
    io::println(cstr("hello"));
}
```

### Control Flow

<!-- doc-test: fragment -->
```fastc
let value: i32 = 2;
let total: i32 = 0;

if (value > 0) {
    total = 1;
} else {
    total = -1;
}

while (total < 10) {
    total = total + 1;
}

for (let i: i32 = 0; i < 10; i = i + 1) {
    total = total + i;
}

switch (value) {
    case 1:
        total = 0;
    case 2:
        total = 1;
    default:
        total = 2;
}
```

### Safety Model

FastC code is **safe by default**:

- Array and slice access with `at()` is bounds-checked
- Integer arithmetic is overflow-checked, signed and (since 1.6) unsigned; wrapping is explicit (`math::add_wrap_u32`, `@overflow(wrap)`)
- Division by zero traps
- There is no `null`: an absent value is `opt(T)` and must be unwrapped explicitly
- File, directory, process and network access through the prelude needs a capability parameter; stdin and printing don't (see [Capabilities](capabilities.md))

A failed check calls `fc_trap()`, which aborts the program. At V2 and V3 a check proven unreachable is removed; the others stay and may still abort, even at V3. What each kind of proof establishes is in [What proofs guarantee](what-proofs-guarantee.md).

Use `unsafe` blocks for operations that bypass safety:

```fastc
fn set(ptr: rawm(i32)) -> void {
    unsafe {
        deref(ptr) = 42;
    }
}
```

## Topics

- [Types](types.md) - Complete type system reference
- [Expressions](expressions.md) - Literals, operators, casts, constants
- [Compact bodies](compact-bodies.md) - The shorter body form: inferred `let`, `+=`, conditions without parentheses
- [Functions](functions.md) - Function declarations and calling
- [Control Flow](control-flow.md) - Conditionals and loops
- [Structs & Enums](structs-enums.md) - Custom data types
- [Generics, Traits & Methods](traits-generics.md) - `impl`, `trait`, generic functions and structs
- [Closures](closures.md) - Function types and closures
- [Optionals](optionals.md) - Safe nullable values
- [Results](results.md) - Error handling
- [Pointers](pointers.md) - References and raw pointers
- [Arrays & Slices](arrays-slices.md) - Collections
- [Text](text.md) - Code points, UTF-8, UTF-16 and one-byte strings
- [Embedded data tables](embedded-data.md) - Binary data files compiled in as `slice(T)` constants, pinned in `fastc.lock`
- [Unsafe Code](unsafe.md) - Bypassing safety checks
- [Annotations](annotations.md) - `@noalloc`, `@purity`, `@panics` and the rest
- [Capabilities](capabilities.md) - Typed I/O permissions
- [Untrusted data](untrusted.md) - `untrusted(T)` for data a peer controls, and the validators that admit it
- [Contracts](contracts.md) - `@requires` / `@ensures` and how they are proven
- [What proofs guarantee](what-proofs-guarantee.md) - The outcome and limits of each kind of proof
- [Contracts cookbook](contracts-cookbook.md) - Recipes: the clause to write for a common intent
- [Refinement types and invariants](refinements.md) - `type ... where`, `@assert`, `@invariant`, ghost code
- [Spec files](spec-files.md) - Contracts a person approves, and the spec gate
- [Capability audit](capability-audit.md) - Reviewing what an agent's change can reach
- [Modules](modules.md) - `mod`, `use` and visibility
- [fastc-core](fastc-core.md) - The curated standard library and its status
