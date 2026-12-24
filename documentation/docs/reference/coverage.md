# Language coverage

Every construct the fastC compiler accepts, where the
[grammar](grammar.md) defines it, which guide page explains it, an example
program under [`examples/`](https://github.com/fastc-lang/fastC/tree/main/examples),
and the release it first shipped in. "1.4" means it is on
`main` but not in a release yet.

The table was built from the parser (`crates/fastc/src/parser/`), the
lexer's keyword list, the prelude (`fastc doc`) and `fastc --help`, and the
"since" column from the release tags. Two checks keep the pages it points
to honest:

- `crates/fastc/tests/doc_guides.rs` compiles every ` ```fastc ` block on
  every page of this site (and of `docs/`), builds the C with
  `-std=c11 -Wall -Werror`, and checks any expected output, proof verdicts
  or diagnostics given next to it. It runs in CI with the other tests; a
  broken example fails the build. The markers are listed in
  [How this page is tested](../language/contracts-cookbook.md#how-this-page-is-tested).
- The same test rejects fastC code fenced as ` ```c ` or left unlabelled, so
  an example cannot escape the check by its fence.

When you add a construct to the compiler, add a row here and a compiling
example to its guide page.

## Declarations

| Construct | Grammar | Guide | Example | Since |
|---|---|---|---|---|
| `fn name(p: T) -> R { }` | [Functions](grammar.md#functions) | [Functions](../language/functions.md#function-declaration) | `examples/hello.fc` | 1.0 |
| `-> void` functions | [Functions](grammar.md#functions) | [Functions](../language/functions.md#void-functions) | `examples/tutorials/03_functions.fc` | 1.0 |
| `-> void` left out (`fn f() { }`) | [Functions](grammar.md#functions) | [Compact bodies](../language/compact-bodies.md#-void-left-out) | `examples/compact_bodies.fc` | 1.6 (unreleased) |
| `pub` items | [Items](grammar.md#items) | [Functions](../language/functions.md#public-functions), [Modules](../language/modules.md) | `examples/capability-audit/after/main.fc` | 1.0 |
| `unsafe fn` | [Items](grammar.md#items) | [Unsafe Code](../language/unsafe.md#unsafe-functions) | `examples/advanced/unsafe_patterns.fc` | 1.0 |
| Generic functions `fn f[T](...)` | [Functions](grammar.md#functions) | [Generics](../language/traits-generics.md#generic-functions) | `examples/generic_id.fc` | 1.0 |
| Trait bounds `[T: A + B]` | [Functions](grammar.md#functions) | [Generics](../language/traits-generics.md#trait-bounds) | `examples/traits.fc` | 1.0 |
| `struct` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Structs and Enums](../language/structs-enums.md#structs) | `examples/tutorials/09_structs.fc` | 1.0 |
| Generic `struct S[T]` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Generics](../language/traits-generics.md#generic-structs) | `examples/generic_struct.fc` | 1.0 |
| `enum` (unit variants, `E_V`) | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Structs and Enums](../language/structs-enums.md#enums) | `examples/enum_example.fc` | 1.0 |
| Enum variants with payloads `V(T, U)`, built with `E_V(a, b)` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Structs and Enums](../language/structs-enums.md#enums-with-data) ([RFC 0011](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0011-sum-types-match.md); rejected in 1.4 and 1.5, [#172](https://github.com/fastc-lang/fastC/issues/172)) | `examples/sum_types.fc` | 1.6 (unreleased) |
| `@repr(C)` / `@repr(u8)` ... | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Annotations](../language/annotations.md#reprc), [Structs and Enums](../language/structs-enums.md#c-compatible-layout) | `examples/interop_types.fc` | 1.0 |
| `type Name = T;` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Refinements](../language/refinements.md#type-aliases) | `examples/refinements_demo.fc` | 1.2 |
| `type Name = T where pred;` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Refinements](../language/refinements.md#refinement-types) | `examples/refinements_demo.fc` | 1.2 |
| `const NAME: T = e;` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Expressions](../language/expressions.md#constants) | `examples/advanced/constants.fc` | 1.0 |
| `opaque Name;` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Calling C](../c-interop/calling-c.md#opaque-types) | `examples/advanced/nng_echo.fc` | 1.0 |
| `extern "C" { ... }` | [C interop](grammar.md#c-interop) | [Calling C](../c-interop/calling-c.md#external-declarations) | `examples/advanced/ffi_libc.fc` | 1.0 |
| Variadic extern `fn f(a: T, ...) -> R;` | [C interop](grammar.md#c-interop) | [Calling C](../c-interop/calling-c.md#variadic-functions), [Safe wrappers](../c-interop/safe-wrappers.md#example-4-a-variadic-c-function-snprintf) ([#181](https://github.com/fastc-lang/fastC/issues/181)) | `examples/ffi_wrappers/snprintf.fc` | 1.4 |
| `trait Name { fn ...; }` | [Traits and impls](grammar.md#traits-and-impls) | [Generics](../language/traits-generics.md#traits) | `examples/traits.fc` | 1.0 |
| `impl Type { }` (methods) | [Traits and impls](grammar.md#traits-and-impls) | [Generics](../language/traits-generics.md#methods-impl-blocks) | `examples/methods.fc` | 1.0 |
| `impl Trait for Type { }` | [Traits and impls](grammar.md#traits-and-impls) | [Generics](../language/traits-generics.md#traits) | `examples/traits.fc` | 1.0 |
| Built-in traits `Eq`, `Ord`, `Copy`, `Drop`, `Hash`, `Clone` | [Traits and impls](grammar.md#traits-and-impls) | [Generics](../language/traits-generics.md#built-in-traits) | `examples/builtin_traits.fc`, `examples/drop.fc` | 1.0 |
| `use a::b;`, `use a::*;`, `use a::{b, c};` | [Modules](grammar.md#modules) | [Modules](../language/modules.md#basic-module-shapes) | `examples/qualified_calls_demo.fc` | 1.0 |
| `mod name { }` / `mod name;` | [Modules](grammar.md#modules) | [Modules](../language/modules.md#basic-module-shapes), [Project](../cli/project.md#modules) | `examples/launch_set_demo.fc` | 1.0 |
| Module headers `//! @module = ...` | [Modules](grammar.md#modules) | [Modules](../language/modules.md#module-headers) | none | 1.0 |
| Doc comments `///` | [Lexical elements](grammar.md#lexical-elements) | [Expressions](../language/expressions.md#comments) | `examples/refinements_demo.fc` | 1.0 |
| `///` on struct fields, enum variants, methods and `extern` items | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Structs and Enums](../language/structs-enums.md#documenting-fields) | `examples/tokenizer_1_6.fc` | 1.6 (unreleased) |
| Constant tables `const T: arr(u8, 3) = [...];` | [Structs, enums, ...](grammar.md#structs-enums-aliases-constants) | [Arrays and Slices](../language/arrays-slices.md#constant-tables) | `examples/tokenizer_1_6.fc` | 1.6 (unreleased) |
| Trailing `,` in parameter, type parameter and type argument lists | [Functions](grammar.md#functions) | [Compile](../cli/compile.md#format-command) | none | 1.6 (unreleased) |
| `test { fn ... }` blocks, `@test` | [Files](grammar.md#files) | [Testing](../getting-started/testing.md#testing-fastc-programs), [Annotations](../language/annotations.md#test) | none | 1.0 |
| `test "name" { ... }` blocks | [Files](grammar.md#files) | [fastc test](../cli/test.md) | none | 1.5 |

## Statements

| Construct | Grammar | Guide | Example | Since |
|---|---|---|---|---|
| `let x: T = e;`, assignment | [Statements](grammar.md#statements) | [Types](../language/types.md#type-annotations) | `examples/tutorials/02_variables.fc` | 1.0 |
| `let x = e;` (type inferred) | [Statements](grammar.md#statements) | [Compact bodies](../language/compact-bodies.md#let-without-a-type) | `examples/compact_bodies.fc` | 1.6 (unreleased) |
| `x += e;` and the other `op=` | [Statements](grammar.md#statements) | [Compact bodies](../language/compact-bodies.md#compound-assignment) | `examples/compact_bodies.fc` | 1.6 (unreleased) |
| `if c { }`, `while c { }`, `switch e { }` (bare condition) | [Statements](grammar.md#statements) | [Compact bodies](../language/compact-bodies.md#conditions-without-parentheses) | `examples/compact_bodies.fc` | 1.6 (unreleased) |
| `if (c) { } else if (c) { } else { }` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#if-statements) | `examples/tutorials/04_control_flow.fc` | 1.0 |
| `if let x = unwrap_checked(o) { }` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#if-let-unwrapping-opt-and-res) | `examples/if_let_example.fc` | 1.0 |
| `if let some(x) = o { }` | [Statements](grammar.md#statements) | [Optionals](../language/optionals.md#using-if-let) | `examples/ffi_wrappers/parse_int.fc` | 1.3 |
| `if let ok(v) = r { } else err(e) { }` (and `err`/`ok`) | [Statements](grammar.md#statements) | [Results](../language/results.md#if-let-okv-if-let-erre) | `examples/res_example.fc` | 1.3 |
| `match e { E_V(x, _) => { } _ => { } }` (exhaustive) | [Statements](grammar.md#statements) | [Structs and Enums](../language/structs-enums.md#match) | `examples/sum_types.fc`, `examples/expr_interpreter.fc` | 1.6 (unreleased) |
| `if let E_V(x) = e { } else { }` | [Statements](grammar.md#statements) | [Structs and Enums](../language/structs-enums.md#if-let-with-a-variant) | `examples/sum_types.fc` | 1.6 (unreleased) |
| `while (c) { }` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#while-loops) | `examples/tutorials/04_control_flow.fc` | 1.0 |
| `for (init; cond; step) { }` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#for-loops) | `examples/tutorials/04_control_flow.fc` | 1.0 |
| `break;` / `continue;` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#break-and-continue) | none | 1.0 |
| `switch` / `case` / `default` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#switch-statements) | `examples/switch_example.fc` | 1.0 |
| `return e;` / `return;` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#return-statements) | `examples/hello.fc` | 1.0 |
| `defer { }` | [Statements](grammar.md#statements) | [Control Flow](../language/control-flow.md#defer) | `examples/ffi_wrappers/file_io.fc` | 1.0 |
| `unsafe { }` | [Statements](grammar.md#statements) | [Unsafe Code](../language/unsafe.md#unsafe-blocks) | `examples/advanced/unsafe_patterns.fc` | 1.0 |
| `discard(e);` | [Statements](grammar.md#statements) | [Expressions](../language/expressions.md#structs-fields-and-calls) | `examples/hashmap_demo.fc` | 1.0 |
| `@assert(e);` | [Statements](grammar.md#statements) | [Refinements](../language/refinements.md#assert) | `examples/refinements_demo.fc` | 1.2 |
| `@invariant(e)` before a loop | [Statements](grammar.md#statements) | [Refinements](../language/refinements.md#loop-invariants) | `examples/refinements_demo.fc` | 1.2 |
| `ghost let x: T = e;` | [Statements](grammar.md#statements) | [Refinements](../language/refinements.md#ghost-code) | none | 1.2 |

## Expressions

| Construct | Grammar | Guide | Example | Since |
|---|---|---|---|---|
| Integer literals (decimal, `0x`, `0b`, `0o`, `_`), floats, `true`/`false` | [Lexical elements](grammar.md#lexical-elements) | [Expressions](../language/expressions.md#literals), [Types](../language/types.md#literals) | `examples/advanced/constants.fc` | 1.0 |
| `cstr("...")`, `bytes("...")` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#literals) | `examples/grep_lite.fc` | 1.0 |
| Character literals `'a'`, `'\n'`, `'\u{E9}'` | [Lexical elements](grammar.md#lexical-elements) | [Expressions](../language/expressions.md#character-literals) | `examples/tokenizer_1_6.fc` | 1.6 (unreleased) |
| Array literals `[a, b]`, `[v; N]` | [Expressions](grammar.md#expressions) | [Arrays and Slices](../language/arrays-slices.md#array-literals) | `examples/tokenizer_1_6.fc` | 1.6 (unreleased) |
| Arithmetic `+ - * / %` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#operators) | `examples/overflow_example.fc` | 1.0 |
| Comparison `== != < <= > >=` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#operators) | `examples/tutorials/04_control_flow.fc` | 1.0 |
| Logical `&& \|\| !` (short-circuit) | [Expressions](grammar.md#expressions) | [Control Flow](../language/control-flow.md#short-circuit-evaluation), [Expressions](../language/expressions.md#operators) | `examples/shortcircuit.fc` | 1.0 |
| Bitwise `& \| ^ ~`, shifts `<< >>` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#operators) | `examples/advanced/bitflags.fc` | 1.0 (shift traps 1.3, verified 1.4) |
| Explicit grouping (one binary operator per expression) | [Design rules](grammar.md#design-rules) | [Expressions](../language/expressions.md#operators) | every example | 1.0 |
| Same-operator chains `a + b + c` (`+ * && \|\| & \| ^`) | [Design rules](grammar.md#design-rules) | [Compact bodies](../language/compact-bodies.md#operator-chains) | `examples/compact_bodies.fc` | 1.6 (unreleased) |
| Literals typed by their context (`let n: u64 = 0;`, `i + 1`) | [Lexical elements](grammar.md#lexical-elements) | [Compact bodies](../language/compact-bodies.md#literals-typed-by-their-context) | `examples/compact_bodies.fc` | 1.6 (unreleased) |
| `cast(T, e)` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#casts-and-sizeof), [Types](../language/types.md#type-casting) | `examples/vec_demo.fc` | 1.0 |
| `sizeof(T)` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#casts-and-sizeof) | none | 1.0 |
| `addr(x)`, `addrm(x)` | [Expressions](grammar.md#expressions) | [Pointers](../language/pointers.md#addr-and-addrm-taking-addresses) | `examples/pointers.fc` | 1.0 |
| `deref(p)` | [Expressions](grammar.md#expressions) | [Pointers](../language/pointers.md#deref-dereferencing) | `examples/pointers.fc` | 1.0 |
| `at(a, i)` | [Expressions](grammar.md#expressions) | [Arrays and Slices](../language/arrays-slices.md#element-access-at) | `examples/slice_example.fc` | 1.0 (array bounds checks 1.3) |
| Slice length `s.len` | [Expressions](grammar.md#expressions) | [Arrays and Slices](../language/arrays-slices.md#length) | `examples/advanced/algorithms.fc` | 1.4 |
| Sub-slices `at(s, lo..hi)` | [Expressions](grammar.md#expressions) | [Arrays and Slices](../language/arrays-slices.md#sub-slices) | `examples/tokenizer_1_6.fc` | 1.6 (unreleased) |
| Struct literal `S { f: e }`, field access `s.f` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#structs-fields-and-calls), [Structs and Enums](../language/structs-enums.md#creating-instances) | `examples/tutorials/09_structs.fc` | 1.0 |
| Calls, module paths `m::f(x)` | [Expressions](grammar.md#expressions) | [Expressions](../language/expressions.md#structs-fields-and-calls) | `examples/qualified_calls_demo.fc` | 1.0 |
| Method calls `x.m(args)` | [Expressions](grammar.md#expressions) | [Generics](../language/traits-generics.md#methods-impl-blocks) | `examples/methods.fc` | 1.0 |
| Closures `\|x: T\| -> R { }` | [Expressions](grammar.md#expressions) | [Closures](../language/closures.md#closures) | `examples/closure_demo.fc` | 1.0 |
| Functions as values | [Expressions](grammar.md#expressions) | [Closures](../language/closures.md#function-types) | `examples/fn_ptr.fc` | 1.0 |
| `null(raw(T))`, `null(rawm(T))` | [Expressions](grammar.md#expressions) | [Calling C](../c-interop/calling-c.md#null), [Pointers](../language/pointers.md#null-raw-pointers) ([#176](https://github.com/fastc-lang/fastC/issues/176)) | `examples/ffi_wrappers/file_io.fc` | 1.4 |
| `some(e)`, `none(T)` | [Expressions](grammar.md#expressions) | [Optionals](../language/optionals.md#creating-optionals) | `examples/opt_example.fc` | 1.0 |
| `ok(e)`, `err(e)` | [Expressions](grammar.md#expressions) | [Results](../language/results.md#creating-results) | `examples/res_example.fc` | 1.0 |
| `is_some`, `is_none`, `unwrap_or` | [Expressions](grammar.md#expressions) | [Optionals](../language/optionals.md#testing-and-defaulting-is_some-is_none-and-unwrap_or-since-13) | `examples/res_example.fc` | 1.3 |
| `is_ok`, `is_err` | [Expressions](grammar.md#expressions) | [Results](../language/results.md#is_ok-is_err-and-unwrap_or) | `examples/res_example.fc` | 1.3 |
| `is(e, E_V)` | [Expressions](grammar.md#expressions) | [Structs and Enums](../language/structs-enums.md#is) | `examples/sum_types.fc` | 1.6 (unreleased) |
| `result` in `@ensures` | [Function annotations](grammar.md#function-annotations) | [Contracts](../language/contracts.md) | `examples/ensures_demo.fc` | 1.0 |
| Bounded quantifiers `forall(i in lo..hi, p)`, `exists(i in lo..hi, p)` in specifications | [Expressions](grammar.md#expressions) | [Contracts](../language/contracts.md#bounded-quantifiers), [Cookbook](../language/contracts-cookbook.md#20-every-element-forall-and-exists) | `examples/quantifiers.fc` | 1.6 (unreleased) |
| Named predicates `pred name(p: T) = e;`, and calls to them and to pure functions in specifications | [Items](grammar.md#items) | [Contracts](../language/contracts.md#calls-in-contracts) | `examples/spec_calls_demo.fc` | 1.6 (unreleased) |
| `const` and `pred` in spec files | [Spec files](grammar.md#spec-files-fcs) | [Spec files](../language/spec-files.md#constants-and-predicates) | | 1.6 (unreleased) |
| Reserved: `unwrap`, `unwrap_err`, `to_raw`, `to_rawm`, `from_raw*` | [Keywords](grammar.md#keywords) | Reserved, no syntax; a parse error with a hint since 1.4 ([#174](https://github.com/fastc-lang/fastC/issues/174)) | none | n/a |

## Types

| Construct | Grammar | Guide | Example | Since |
|---|---|---|---|---|
| `i8`..`i64`, `u8`..`u64`, `isize`, `usize`, `f32`, `f64`, `bool`, `void` | [Types](grammar.md#types) | [Types](../language/types.md#primitive-types) | `examples/tutorials/02_variables.fc` | 1.0 |
| `ref(T)`, `mref(T)` | [Types](grammar.md#types) | [Pointers](../language/pointers.md#safe-pointers) | `examples/pointers.fc` | 1.0 |
| `raw(T)`, `rawm(T)` | [Types](grammar.md#types) | [Pointers](../language/pointers.md#raw-pointers) | `examples/advanced/unsafe_patterns.fc` | 1.0 |
| `own(T)` | [Keywords](grammar.md#keywords) | Reserved, no constructor; a parse error since 1.4 ([#174](https://github.com/fastc-lang/fastC/issues/174)) | none | n/a |
| `arr(T, N)` | [Types](grammar.md#types) | [Arrays and Slices](../language/arrays-slices.md#arrays-arrt-n) | `examples/tutorials/05_arrays_slices.fc` | 1.0 |
| `slice(T)` | [Types](grammar.md#types) | [Arrays and Slices](../language/arrays-slices.md#slices-slicet) | `examples/slice_example.fc` | 1.0 |
| `untrusted(T)` | [Types](grammar.md#types) | [Untrusted data and validators](../language/untrusted.md) | `examples/untrusted_ipc.fc` | 1.6 (unreleased) |
| `opt(T)` | [Types](grammar.md#types) | [Optionals](../language/optionals.md#the-optt-type) | `examples/opt_example.fc` | 1.0 |
| `res(T, E)` | [Types](grammar.md#types) | [Results](../language/results.md) | `examples/res_example.fc` | 1.0 |
| `fn(T) -> R`, `unsafe fn(T) -> R` | [Types](grammar.md#types) | [Closures](../language/closures.md#function-types) | `examples/fn_ptr.fc` | 1.0 |
| Generic instances `Name[T, U]` | [Types](grammar.md#types) | [Generics](../language/traits-generics.md#generic-structs) | `examples/generic_struct.fc` | 1.0 |
| Capability types `CapFsRead`, ... and `Caps` | [Types](grammar.md#types) | [Capabilities](../language/capabilities.md) | `examples/capabilities_demo.fc` | 1.0 |

## Annotations

| Construct | Grammar | Guide | Example | Since |
|---|---|---|---|---|
| `@requires(e)`, `@ensures(e)` | [Function annotations](grammar.md#function-annotations) | [Contracts](../language/contracts.md), [Annotations](../language/annotations.md#requires-and-ensures) | `examples/contracts_demo.fc` | 1.0 |
| `@verify(V0..V3)` | [Function annotations](grammar.md#function-annotations) | [Prove](../cli/prove.md#verification-levels) | `examples/tutorials/verify_parser/step6_v3.fc` | 1.1 |
| `@implements(m::f)` | [Function annotations](grammar.md#function-annotations) | [Spec files](../language/spec-files.md) | `examples/specs/frame` | 1.4 |
| `@noalloc` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#noalloc) | `examples/noalloc_demo.fc` | 1.0 |
| `@pure`, `@nodiverg` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#pure-and-nodiverg) | `examples/annotations_demo.fc` | 1.0 |
| `@purity(...)` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#puritypure-effect-io) | none | 1.0 |
| `@panics(...)` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#panicsnever-always-on-expr) | none | 1.0 |
| `@mem(arena = a)` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#memarena-ident) | none | 1.0 |
| `@complexity(O(...))` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#complexityoshape) | none | 1.0 |
| `@test` | [Function annotations](grammar.md#function-annotations) | [Annotations](../language/annotations.md#test) | none | 1.0 |

## Spec files

| Construct | Grammar | Guide | Example | Since |
|---|---|---|---|---|
| `spec fn name(...) -> R;` with `@requires` / `@ensures` / `@verify` | [Spec files](grammar.md#spec-files-fcs) | [Spec files](../language/spec-files.md) | `examples/specs/frame/specs/` | 1.4 |
| `type` aliases and refinements in a spec file | [Spec files](grammar.md#spec-files-fcs) | [Spec files](../language/spec-files.md) | `examples/specs/frame/specs/` | 1.4 |
| `specs.lock` and the approval gate | n/a | [Spec files](../language/spec-files.md), [`fastc spec`](../cli/spec.md) | `examples/specs/frame/specs.lock` | 1.4 |

## Standard library (prelude)

Every module is compiled into every program; `fastc doc <module>` prints
its functions with their signatures and contracts ([Doc](../cli/doc.md)).

| Module | Capability | Guide | Example | Since |
|---|---|---|---|---|
| `caps` | creates them | [Capabilities](../language/capabilities.md) | `examples/capabilities_demo.fc` | 1.0 |
| `io` | none (standard streams) | [fastc-core](../language/fastc-core.md#io) | `examples/io_demo.fc` | 1.0 |
| `fs` | `CapFsRead`, `CapFsWrite` | [fastc-core](../language/fastc-core.md#fs) | `examples/fs_cap_demo.fc` | 1.0 |
| `proc` | `CapProcSpawn` | [fastc-core](../language/fastc-core.md#proc) | `examples/proc_demo.fc` | 1.2 |
| `time` | `CapTimeRead` | [fastc-core](../language/fastc-core.md#time) | `examples/time_cap_demo.fc` | 1.0 |
| `env` | `CapEnvRead` | [fastc-core](../language/fastc-core.md#math-mem-env-hex-and-base32) | `examples/env_rand_demo.fc` | 1.0 |
| `rand` | `CapRand` | [fastc-core](../language/fastc-core.md#randomness-behind-caprand) | `examples/env_rand_demo.fc` | 1.0 |
| `http` | `CapNetConnect` | [fastc-core](../language/fastc-core.md#http) | `examples/http_demo.fc` | 1.0 |
| `cli` | none | [fastc-core](../language/fastc-core.md#cli) | `examples/cli_demo.fc` | 1.0 |
| `log` | none | [fastc-core](../language/fastc-core.md#log) | `examples/log_demo.fc` | 1.0 |
| `json` | none | [fastc-core](../language/fastc-core.md#json) | `examples/json_encoder_demo.fc` | 1.0 |
| `toml` | none | [fastc-core](../language/fastc-core.md#toml) | `examples/launch_set_demo.fc` | 1.0 |
| `vec` | none | [fastc-core](../language/fastc-core.md#vec-hashmap-and-str) | `examples/vec_demo.fc` | 1.0 |
| `hashmap` | none | [fastc-core](../language/fastc-core.md#vec-hashmap-and-str) | `examples/hashmap_demo.fc` | 1.0 |
| `str` | none | [fastc-core](../language/fastc-core.md#vec-hashmap-and-str) | `examples/str_demo.fc` | 1.0 |
| `hashset` | none | [fastc-core](../language/fastc-core.md#hashset-and-deque) | `examples/hashset_demo.fc` | 1.5 |
| `deque` | none | [fastc-core](../language/fastc-core.md#hashset-and-deque) | `examples/deque_demo.fc` | 1.5 |
| `math` | none | [fastc-core](../language/fastc-core.md#math-mem-env-hex-and-base32) | `examples/math_demo.fc` | 1.0 |
| `mem` | none | [fastc-core](../language/fastc-core.md#math-mem-env-hex-and-base32) | `examples/mem_demo.fc` | 1.0 |
| `base64` | none | [fastc-core](../language/fastc-core.md#base64) | none | 1.1 |
| `base32`, `hex` | none | [fastc-core](../language/fastc-core.md#math-mem-env-hex-and-base32) | none | 1.1 |
| `uuid` | `CapRand` (for `v4`) | [fastc-core](../language/fastc-core.md#uuid) | none | 1.1 |
| `crypto` | `CapRand` (for `random_bytes`) | [fastc-core](../language/fastc-core.md#crypto-primitives) | none | 1.2 |
| `regex` | none | [fastc-core](../language/fastc-core.md#regex) | none | 1.2 |
| `unicode` (`CodePoint`, `Str16`, `Latin1`) | none | [Text](../language/text.md#code-points) | `examples/text_demo.fc` | 1.6 (unreleased) |
| `utf8`, `utf16` | none | [Text](../language/text.md#decoding-and-encoding) | `examples/text_demo.fc` | 1.6 (unreleased) |
| `str16`, `latin1` | none | [Text](../language/text.md#16-bit-and-one-byte-strings) | `examples/text_demo.fc` | 1.6 (unreleased) |

## Command line

| Command | Guide | Since |
|---|---|---|
| `compile`, `check`, `fmt` | [Compile](../cli/compile.md) | 1.0 |
| `p10-rules` | [Power of 10](power-of-10.md) | 1.0 |
| `cert-report` | [Cert report](../cli/cert-report.md) | 1.0 |
| `new`, `init` | [Project Management](../cli/project.md) | 1.0 |
| `build`, `run`, `fetch` | [Build & Run](../cli/build-run.md) | 1.0 |
| `target` | [Target](../cli/target.md) | 1.0 |
| `lock` | [Lock](../cli/lock.md) | 1.0 |
| `add` | [Add](../cli/add.md) | 1.0 |
| `bench` | [Bench](../cli/bench.md) | 1.0 |
| `explain` | [Explain](../cli/explain.md) | 1.0 |
| `fix` | [Fix](../cli/fix.md) | 1.0 |
| `context` | [Context](../cli/context.md) | 1.0 |
| `diff` | [Diff](../cli/diff.md) | 1.0 (`--deny-weakening` 1.1) |
| `mcp` | [MCP server](../cli/mcp.md) | 1.0 |
| `prove`, `obligations` | [Prove & obligations](../cli/prove.md) | 1.1 |
| `mutate` | [Mutate](../cli/mutate.md) | 1.2 |
| `review` | [Review](../cli/review.md) | 1.2 |
| `doc` | [Doc](../cli/doc.md) | 1.3 |
| `spec` | [Spec](../cli/spec.md) | 1.4 |
| `cache` | [Cache](../cli/cache.md) | 1.4 |
| `sbom`, `caps` | [SBOM & capabilities](../cli/sbom-caps.md) | 1.4 |
| `fastc-lsp` (language server) | [Language Server](../getting-started/language-server.md) | 1.0 (contract hover, code actions and obligation diagnostics 1.4) |
