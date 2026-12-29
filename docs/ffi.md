# FFI

FastC is designed to interoperate with C without an ABI barrier.

## Extern Blocks

- Use `extern "C"` to declare foreign functions.
- All extern calls are `unsafe`.
- Extern blocks contain prototypes and type declarations only (no bodies).
- Extern declarations are treated as `unsafe fn` for call‑site checking.
- Since 1.4 a prototype may end in `...` (after at least one named
  parameter) to declare a variadic C function. Arguments past the named
  parameters must be integers, floats, `bool` or raw pointers, and are cast
  to the C type they are passed as: `bool`/`i8`/`i16`/`i32`/`u8`/`u16` to
  `int`, `u32` to `unsigned int`, `i64`/`u64` to `long long`/`unsigned long
  long`, `f32` to `double`, byte pointers to `char` pointers, other raw
  pointers to `void *`. A variadic extern can't be used as a function
  value, and fastC functions can't be variadic (RFC 0004, #181).
- `null(raw(T))` / `null(rawm(T))` is a null raw pointer of the written type
  (since 1.4, #176), lowered to `((const T*)0)` / `((T*)0)`.

## Layout and ABI

- Types passed by value across FFI must use `@repr(C)`.
- Opaque types are declared as `opaque Name;` and used behind pointers.
- References (`ref`, `mref`) lower to C pointers (`const T*` and `T*` respectively).
- Raw pointers (`raw`, `rawm`) lower to C pointers (`const T*` and `T*` respectively).
- `slice(T)` lowers to a struct containing `T* data` and `size_t len`.
- `opt(T)` and `res(T, E)` are not permitted in extern signatures.

## Primitive Mappings

- `bool` lowers to `_Bool`.
- `usize` lowers to `size_t` and `isize` lowers to `ptrdiff_t`.
- Enums have a fixed representation (`i32`) unless explicitly annotated.

## Naming and Calling Convention

- Exported symbols use unmangled C names by default. Items inside a
  `mod` are prefixed with the module path (`mod net { fn open }` is
  `net__open`).
- Only `main` and the `pub fn`s at the root of the compiled file have
  external linkage (since 1.6, #307); every other function, the
  prelude's included, is `static` (`FC_INTERNAL`), so several fastC
  libraries link into one program. `--emit-header` declares exactly the
  exported functions.
- A top-level name that the C side already owns is emitted with an
  `fc_user_` prefix so the generated C stays valid: C keywords, names
  declared by the C library and POSIX headers the runtime includes
  (`pow`, `div`, `read`, `stat`, ...), C macros (`errno`, `EOF`), and the
  runtime's `fc_` namespace. `fn pow(...)` is exported as
  `fc_user_pow`; the generated header always shows the emitted name.
  Locals, parameters and struct fields are only renamed when they would
  collide with a keyword or macro. `main` and names declared in
  `extern "C"` blocks are never renamed.
- All extern declarations default to the C calling convention.
- Extern functions and `opaque` types that the system headers don't
  already declare (a third-party library's API) get a prototype /
  `typedef struct Name Name;` in the generated C. C library functions
  (`strlen`, `fopen`, ...) come from the system headers; `raw(u8)` /
  `rawm(u8)` arguments and results are converted to and from `char`
  pointers at the call.

## Sharing protocol constants with Rust (prototype, #308 A.2)

Keep the numeric values and field order in one fastC file. For example,
save this as `events.fc`:

```fastc
const BASE: u32 = 40;
pub const EVENT: u32 = BASE + 2;

@repr(C)
pub struct Event {
    kind: u32,
    count: i64,
}

pub fn event_kind(event: Event) -> u32 {
    return event.kind;
}
```

From a compiler checkout, run these commands in a shell with UTF-8
redirection:

```bash
cargo run -p fastc -- compile events.fc --emit-header -o events.c
cargo run -p fastc --example host_types -- events.fc EVENT Event > events.rs
```

The C header includes `Event` because `event_kind` uses it. The Rust
example emits the requested root declarations in source order, using
fastC's constant evaluator and Rust `#[repr(C)]`. Include `events.rs`
as a module. Regenerate both outputs from the same revision and build
for the same target.

The list of names explicitly selects the interface, including any private
items you name. This checkout-only example supports integer and boolean
constants with a target-independent value and nonempty, non-generic
`@repr(C)` structs with integer or boolean fields. It rejects unsupported
requests before printing the module. It does not generate function
bindings, validate bytes from the network or enforce contracts for Rust.

## Minimal Interop Test Matrix

The following tests define the minimum bar for “working and testable C output.” Each test should compile and link with a plain C11 toolchain.

- **Struct layout**: verify `@repr(C)` struct field offsets and size against a C struct in a shared header.
- **Enum representation**: verify enum size and values match the declared underlying type (`i32` by default).
- **Bool ABI**: verify `bool` maps to `_Bool` and matches `sizeof(_Bool)`.
- **Pointer‑sized integers**: verify `usize/isize` map to `size_t/ptrdiff_t`.
- **Slices**: verify `slice(T)` lowers to `{ T* data; size_t len; }` and passes across FFI.
- **Calling convention**: verify that extern calls match C signatures and stack discipline.
- **Name stability**: verify that exported names are unmangled and match generated headers.

## Header Generation

The transpiler emits a C header for exported APIs:

- Function prototypes, for every function in the file (`pub` or not)
  and the prelude functions it calls
- Struct and enum definitions, for every type the C file uses (with or
  without `@repr(C)`, including the prelude's)
- Slice types, through `fastc_runtime.h`, which defines them
- Constants, as `static T const NAME = value;`

The header includes `fastc_runtime.h`, which fastC writes next to the
generated C.

## Ownership in FFI

- `own(T)` is not passed by value across FFI.
- Transfer of ownership is expressed via raw pointers and explicit ownership conventions.

## See also

- [Safe wrappers](../documentation/docs/c-interop/safe-wrappers.md):
  wrapping C functions with contracts and capability parameters.
