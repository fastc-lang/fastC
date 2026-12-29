# Changelog

All notable changes to FastC will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions are MAJOR.MINOR as described in [VERSIONING.md](VERSIONING.md).

## [Unreleased]

## [1.6] - 2026-12-28

The language grows the syntax a self-hosted compiler needs, unsigned arithmetic is checked like signed arithmetic, V3 now means no runtime trap is left, and every verdict says what it rests on.

- **Language.** Sum types, generic enums and `match` (RFC 0011); character and array literals, constant tables and sub-slices (RFC 0022); compact function bodies (RFC 0010); IEEE 754 float types the verifier models bit-precisely (RFC 0020); text types with UTF-8 and UTF-16 codecs proven at V3 (RFC 0021); `untrusted(T)` data that only validators may read (RFC 0025); embedded binary data tables (RFC 0026); `@export_checked`, `mul_hi`, `bit_cast` and guaranteed tail calls with `become` for libraries (RFC 0024).
- **Unsigned arithmetic is checked** (RFC 0033, #403). Unsigned `+ - *` and unary `-` trap when the exact result doesn't fit, as signed arithmetic does, and each is an overflow obligation the verifier proves (removing the check) or reports. Before 1.6 they wrapped silently and generated no obligation, so V3 passed code that wrapped. Wrapping is now written out: `math::add_wrap_u32` and its siblings, or `@overflow(wrap)` on a function. The prelude functions documented as trap-free are proven when fastC is built. This is the main breaking change in 1.6; see [Breaking and stricter changes](#breaking-and-stricter-changes-in-16).
- **V3 means no runtime trap is left** (RFC 0014). At V3 every overflow, division, shift and bounds check and every standard-library precondition must be proven, not only contract obligations; `allow_runtime_checks = true` is the explicit, approved opt-out. Reaching V3 takes less work: proven suggestions and `fastc fix --v3`, adaptive solver effort, V3 starter templates, and a verifier that models container lengths, state behind references, vectors and strings in specs, and the idioms agents write.
- **New claims you can prove.** Termination (`@decreases`, `@terminates`, RFC 0018); no allocation or no growth (`@alloc(none)`, `@alloc(bounded)`) and fallible `try_` allocation APIs (RFC 0019); static stack bounds (`fastc stack`, `@stack(<= N)`, Linux and Windows x86-64 analysis builds); bounded quantifiers (RFC 0012); contracts that call predicates and pure functions (RFC 0023). An `mref` is now exclusive (RFC 0016).
- **Evidence you can check.** The assumptions ledger lists what each verdict rests on; proof bundles are rechecked from scratch with `fastc recheck` (also against cvc5); a cvc5 portfolio and cross-check mode; a "What this run guarantees" summary; hash-chained build provenance (`fastc why`). The fault-injection tests caught 145 of 149 planted faults, with four documented harmless cases.
- **Tooling for agents.** `fastc guide` and `fastc verify` (also MCP tools; `verify` runs the whole project in one step and explains V3 failures), `fastc plan` work orders with `fastc verify --only`, local telemetry (`fastc record`, `fastc report`), `fastc new --template`, and parallel agents sharing one proof cache.
- **Packages and builds.** A bundled package index (`fastc search`, `fastc add json`), packages in a subdirectory of a repository (`--path`), Git dependencies that must be pinned, hardened release builds, several fastC libraries in one binary, and module-by-module check and prove with per-file translation units (at 100K lines, a check after an edit takes 0.31 s instead of 1.5 s).
- **Verified compiler: progress, not a verified compiler yet.** VIR's semantics is machine-checked in Rocq and HOL4, a Pancake backend compiles the integer core, and HOL4 proves its division routines and the translation of pure expressions. Nothing about the compiler's output is proven end to end.

Not fully additive over 1.5. Most stricter checks close soundness or memory-safety holes, remove undefined behaviour from the generated C, or make behaviour match the documentation, which [VERSIONING.md](VERSIONING.md) allows in a minor (an `mref` aliasing another reference, an array copied from a shorter one, float-to-integer conversions, signed arithmetic in `unsafe`, unknown string escapes, empty `case`s, a struct that contains itself by value). Others are judgement calls made before the 2.0 grammar freeze: unsigned arithmetic that traps instead of wrapping (RFC 0033, owner decision), new keywords (`untrusted` by owner decision, `become`, `bit_cast`, `mul_hi`, the float builtins), new prelude module names (and dependencies named like a prelude module), stricter V3, Git dependencies that must be pinned, and internal linkage for everything but a library's interface. Every case, with its migration, is under [Breaking and stricter changes](#breaking-and-stricter-changes-in-16).

### Language

- **Sum types and `match`** ([RFC 0011](docs/rfcs/0011-sum-types-match.md), #243, part of #233). An enum variant may carry data (`Num(i64)`, `Add(usize, usize)`), built by calling it (`Expr_Num(5)`); a variant without data is still `E_W`. `match e { E_V(x, _) => { ... } E_W => { ... } }` is a statement that must handle every variant, or end with a `_` arm that covers something: a missing variant is `non-exhaustive match on ...: no arm for ...` with the arms to add, and a `_` that covers nothing, a duplicate or an arm after `_` are errors. Patterns are one level deep (a name or `_` per payload value); binders are copies, so an owning payload (`Str`, `Vec`) moves the matched local in that arm and can't be bound through a reference. `match` also reads `opt` / `res` (`some(x)` / `none`, `ok(v)` / `err(e)`, the same exhaustiveness rule). `if let E_V(x, y) = e { } else { }` tests one variant; `is(e, E_V)` is a `bool`, usable in contracts. Recursive data is written with an arena (`Vec[Node]` and `usize` children); an enum that contains itself by value is rejected with that hint.
  - An enum with payloads lowers to a C tagged union with an explicit tag enum (`fc_tag_E`) and one constructor function per variant; a `match` is an `if` / `else if` chain on the tag.
  - The verifier models the tag: `@ensures(is(result, Tok_Eof))` and `@requires(is(t, Tok_Num))` are proven or disproved, and `match` branches on it; payloads are unmodelled values. `is(e, V)` composes with bounded quantifiers (`@ensures(forall(i in 0..n, is(result, Tok_Num)))`). VIR models such an enum's tag, so a function that takes the address of an enum local is not modelled as if its tag could not change (unlike other values VIR doesn't track, #245). The Rocq semantics of VIR does not relate a tag to its enum yet, so functions that model one are left out of the formal differential run (`vir::sexp::beyond_the_semantics`).
  - Ownership (RFC 0008) and escape analysis (RFC 0007) see payloads: an enum with an owning payload is owning, and one with a reference payload holds references.
  - `fastc fmt`, `fastc doc`, the language server (completion, hover, payload types in document symbols) and the Agent Skill know the new forms. `match` and `is` are contextual, so they stay usable as names (a program's own `fn is` wins over the variant test). With compact bodies, a `match` scrutinee is a bare condition (a struct literal at its top level needs parentheses), a payload literal takes the variant's payload type, `let e = Expr_Num(5);` infers the enum, and `fastc fmt --compact` rewrites match arms and constructor arguments like any other code.
  - `examples/sum_types.fc`, `examples/expr_interpreter.fc` (a lexer, recursive-descent parser into an arena and evaluator for a small expression language, with its arithmetic proven at V3) and `examples/selfhost-probe/lexer.fc`, a fastC lexer written in fastC whose token stream `tests/selfhost_probe.rs` checks against the compiler's own on the prelude and several examples (#233). Adversarial corpus cases 180 to 187: an `if let` without else, the last variant behind the tag encoding, a payload assumed in range, a reference escaping in a payload, an owning payload bound through a reference, a `_` arm that covers nothing, an enum changed through a pointer, and an `mref` hidden in an enum payload.
- **Generic enums** (RFC 0011, #292 item 5, #421): `enum Maybe[T] { Nothing, Just(T) }`, with any number of type parameters, monomorphized like generic structs into one tagged union per instantiation with deterministic C names (`Maybe[i32]` is `Maybe_i32`, its constructor `Maybe_i32_Just`). A constructor takes its type arguments from the context (`let m: Maybe[i64] = Maybe_Just(5);`, a return type, a parameter) or from its values, as a generic function's call does; a unit variant (`Maybe_Nothing`) needs the context. `match`, `if let`, `is` and exhaustiveness work on every instantiation, and the ownership, escape, no-alias, untrusted-data and slice-view rules read an instance's payloads at its type arguments, so `Maybe[Str]` is moved like a `Str` and `Maybe[ref(i32)]` holds a reference. A generic function that binds a payload of type `T` through a reference counts as copying its `T`, so it can't be called with an owning `T`. The verifier models an instance's tag like any enum's, so `@ensures(is(result, Maybe_Just))` is proven or disproved at V3. A generic enum may recurse through a pointer type only with its own parameters (`Vec[Tree[T]]` inside `Tree[T]`); `Tree[opt(T)]` there is an error, since it would need infinitely many instantiations. Unused or bounded type parameters, a generic enum in an `extern` block and the wrong number of type arguments are errors. Byte-string patterns, named-field variants, nested patterns, reference binders, `match` expressions and `opt` / `res` as library enums stay planned for 2.1 (the engine data types draft).
- **Importing an enum imports its variants** (RFC 0011, #292 item 6, #421): `use m::Event;` and `use m::{Event}` import the enum's variants too, so `Event_Added(4)` and the pattern `Event_Added(n)` work after importing `Event` (before, the name was undefined). The variants come in as a glob would bring them: an item declared under a variant's name, or an explicit import, takes precedence, and the 1.5 spelling `use m::{Event, Event_Added};` still compiles. A module that imports the enum passes its variants on. An undefined `Event_Added` whose enum is in a module now suggests `use inventory::Event;` (which brings the variants) or the path `inventory::Event_Added`, and did-you-mean finds imported variants.
- **The 1.6 syntax for self-hosting** (#292, RFC 0022, `docs/rfcs/0022-syntax-for-self-hosting.md`):
  - **Character literals**: `'a'`, `'\n'`, `'\''`, `'\u{E9}'`, `'€'`. A character literal is an integer literal spelled as a character (its code point), typed like any integer literal: `c == 'a'` with `c: u8` compares bytes, `'€'` as a `u8` is an error. `''`, two characters, an unknown escape and a surrogate (`'\u{D800}'`) are errors that say why. `fmt` keeps the spelling.
  - **Array literals**: `[1, 2, 3]` and `[0; 64]` wherever an `arr(T, N)` is expected, typed by the context (an element count that differs from the type's is an error), evaluated left to right, `[v; N]` evaluating `v` once. A local buffer can now be declared.
  - **Constant tables**: `const HEX: arr(u8, 16) = ['0', '1', ...];`, emitted as `static T const NAME[N]`. A table is read-only: assigning an element, `addrm` of it and a sub-slice of it are errors.
  - **Sub-slices**: `at(s, lo..hi)` is the `slice(T)` of elements `lo` to `hi - 1` of a slice or an array, checked `lo <= hi <= len` at run time. The check is a bounds obligation (a new VIR goal, `sub_range`) that the verifier proves and removes at V2/V3, and the result's length is known to it, so a callee's `@requires(i < s.len)` is proven from the bounds. A sub-slice of an array needs a writable place, escape analysis keeps a sub-slice of a local array from outliving it, and the no-alias rule treats it as a shared loan of the array.
  - **Trailing commas** in parameter lists (functions, prototypes, trait methods, spec functions, closures), type parameter and type argument lists, and array literals.
  - **`///` doc comments on struct fields, enum variants, trait and impl methods, and `extern` items** (an `extern` block's `///` was dropped, #308 B.10); `fmt` keeps them and the language server shows a field's or variant's on hover. `///` that documents nothing is an error.
  - **`fastc fmt` keeps to 100 columns**: a parameter list, argument list, struct literal or array literal that would end past column 100 is written one element per line with trailing commas (an array of literals is filled, several to a line), and joined back when it fits.
  - `examples/tokenizer_1_6.fc`, a small tokenizer using all of the above, and adversarial cases 210 to 214 (a sub-slice past the end, a sub-slice of a local escaping, writes into a constant table, an array copied from a shorter one, a writable sub-slice through a `ref`), with the fault `vc-subrange-goal-true`.
- **Compact function bodies** (RFC 0010, `docs/rfcs/0010-token-efficient-bodies.md`; supersedes #139). All additive: every 1.x program keeps compiling with the same meaning. `let x = e;` takes the initializer's type; an integer literal takes the integer type its context fixes (an annotated `let`, an assignment, a `return`, a parameter, including a generic one the other arguments fix, a struct field, an `opt` / `res` payload, the other operand of a binary operator), and a float literal `f32` where `f32` is expected, with an error for a literal that does not fit; compound assignment `+= -= *= /= %= &= |= ^= <<= >>=`; `-> void` may be left out (functions, closures, trait and extern prototypes; not spec files); a chain of one of `+ * && || & | ^` needs no parentheses; `if`, `while` and `switch` take a bare condition (no struct literal at its top level). Contract clauses take none of it. Each shorthand is elaborated into the long form's tree before verification, so C output, obligation IDs and verdicts are identical; `tests/body_shorthand.rs` checks pairs of programs and every example. `fastc fmt` keeps whichever form is written; `fastc fmt --compact` rewrites bodies into the compact form where the program stays the same. LSP hover shows an inferred `let` type. New guide page "Compact bodies"; the skill teaches the compact form.
- **IEEE 754 floats that verification can see** (#322, RFC 0020): the types `f32ieee` and `f64ieee`, whose division gives an infinity or a NaN instead of trapping, and the builtins `is_nan(x)`, `is_finite(x)`, `signbit(x)` and `bit_cast(T, x)` (between `f64` / `f64ieee` and `u64`, `f32` / `f32ieee` and `u32`), usable in code and contracts. The verifier models floats bit-precisely with the SMT floating-point theory (`QF_BVFP`, Z3 and cvc5), rounding to nearest, with a NaN's sign and payload unknown: float `@requires`, `@ensures`, `@assert`s, divisions and conversions are proven or disproved, and counterexamples show float values (`"y": -0.0`, `"x": "NaN (bits 0x7ff8000000000000)"`). A V3 function with floats can pass.
  - The generated C of a program with floats refuses fast-math options and x87 excess precision with an `#error`, and turns off fused multiply-add contraction with a pragma; `fastc build` passes `-ffp-contract=off` (gcc, clang, `zig cc`) or `/fp:precise` (MSVC).
  - `Eq`, `Ord` and `Copy` for `f32ieee` and `f64ieee`; `fastc doc is_nan` (and the other float builtins) says what each is.
  - `math::floor`, `math::ceil`, `math::round`, `math::trunc` and `math::fmod` on `f64` (#308), through the C library, with IEEE semantics (a NaN argument gives NaN, no trap) and `@ensures` that allow for NaN. A program that uses them links with `-lm` (`fastc build --cc` and `fastc run` already pass it).
- **Text types and proven UTF-8 / UTF-16 codecs** (#323, RFC 0021, `docs/rfcs/0021-text-types.md`; #307 item 1, #308 A.8), in new prelude modules:
  - `unicode::CodePoint`, a refined `u32` (a Unicode scalar value: at most `0x10FFFF`, not a surrogate), with `unicode::is_scalar`, `is_code_point`, `is_surrogate`, `is_latin1`, `MAX` and `REPLACEMENT`.
  - `utf8::decode_at` / `len_at` / `encode_into` / `push` / `len_of` / `is_valid` / `count` and `utf16::` likewise (`is_well_formed`, `is_high`, `is_low`): decoding at an index of a `slice(u8)` / `slice(u16)`, Table 3-7 well-formedness, U+FFFD per maximal subpart in lossy decoding, and WTF-16 (a lone surrogate decodes and encodes as itself).
  - `unicode::Str16`, a 16-bit string (WTF-16), and `unicode::Latin1`, a one-byte string, with `str16::` and `latin1::` APIs like `str::`, and conversions `str16::from_str` / `to_str`, `latin1::from_str16` / `to_str16` / `from_str` / `to_str`.
  - **Prelude functions proven when fastC is built**: a prelude function marked `@verify(V3)` (the codecs above) is proven at V3, with `@panics(never)`, from the prelude's own source by `tests/text_codecs.rs`, and compiled with no check left but its `@requires` (`fastc build --keep-checks` keeps them, as it keeps every proven check). A `@panics(never)` function can call them, and a proof that uses their `@ensures` lists no `callee_runtime_check` assumption.
  - Differential tests of the codecs, built with every C compiler found, against Rust's UTF-8 and UTF-16 codecs (every code point, every one- and two-byte sequence, boundary three- and four-byte sequences, random input) and Python's (`tests/data/text_reference.txt`, generated by `scripts/text_reference.py`, mostly malformed input). `examples/text_demo.fc` and the guide page *Text: code points, UTF-8, UTF-16 and one-byte strings*.
- **Untrusted and validated types** (RFC 0025, #314): `untrusted(T)` marks data a peer controls (`untrusted` is a hard keyword, see [Breaking and stricter changes](#breaking-and-stricter-changes-in-16)), and `@validator` marks the functions that may read it. In safe fastC, no condition, `switch`, `match`, `if let`, `is(e, E_V)`, operator, index, cast to a trusted type, method call, call that takes the plain type, generic instantiation or store into a trusted place (a struct field or an enum payload) runs on untrusted data outside a validator: each is a compile error that names the validators that accept the value, or shows how to declare one. Untrusted data can be copied, passed on, projected (a field or element is untrusted too, and so is a `match` binder of an enum payload declared `untrusted(T)`) and measured (`.len` is trusted). An untrusted IEEE float is a scalar like any other: `is_nan`, `is_finite` and `signbit` on it are decisions, and `bit_cast` to a trusted type is a cast (`bit_cast(untrusted(u64), x)` keeps the bits untrusted). A validator takes untrusted input, returns trusted output and says what valid means with an `@ensures` (or a refined return type), proven or checked at each return like any contract (at V3, proven); a spec file can declare one, and every implementation inherits it.
  - New prelude readers return untrusted data (`net::recv_untrusted`, `fs::read_bytes_untrusted`, `io::read_line_untrusted`, `proc::output_untrusted`); `mod peer` has `str_len`, `release_str`, `release_bytes` and the escape hatch `assume_valid`, which every verdict lists as an `assumed_valid` assumption.
  - `fastc caps` lists each package's validators, the places untrusted data enters and the uses of `peer::assume_valid`, and `fastc caps --baseline` fails when a function starts using it.
  - The rule has no run-time cost: the generated C is the same as without `untrusted`. Not covered: C code, `unsafe` raw-pointer copies, an extern declared to return a plain type for peer data, and a validator whose `@ensures` is too weak (THREAT_MODEL.md). Tests: `tests/untrusted_types.rs`, golden diagnostics, adversarial cases 200-209, `examples/untrusted_ipc.fc`. New page "Untrusted data and validators" (`language/untrusted.md`).
- **Embedded data tables** (RFC 0026, #319): `const T: slice(E) = embed("name");` includes the file `fastc.toml` declares under `[embed]`, decoded at compile time into a C array (no generator runs during the build). `E` is a fixed-width integer or a struct of them, stored little-endian without padding; `T.len` is a length the verifier knows, so an index checked against it is a proven access (at V3 the bounds check is removed), and the constant is read-only. The file must be inside the project and within its size limit (16 MiB by default, `max_bytes` up to 256 MiB). Its SHA-256 is recorded in `fastc.lock` (`[[embed]]`) by the first build or by `fastc lock`; afterwards `fastc build`, `check`, `compile`, `prove` and `lock` fail on a file whose hash changed until `fastc lock --force` accepts it, and `fastc sbom` lists every embedded file with its hash (CycloneDX `data` component, SPDX `FILE` package). The generated C is the same on every run and host and builds warning-free with gcc, clang, clang-cl and MSVC. The verifier knows a table's length, not its values. Tests: `tests/embedded_tables.rs` (run on the Windows runners with `cl`, `clang-cl` and `gcc`). New page "Embedded data tables" (`language/embedded-data.md`).
- **Library boundaries** (#325, RFC 0024, `docs/rfcs/0024-library-boundaries.md`):
  - **`@export_checked`**: a library entry point a host calls from C or Rust keeps the runtime check of every `@requires` on entry at every verification level, V0 included, even where every call in the program proves it, so a host can't violate a precondition silently: the call aborts before the body runs, naming the clause. The generated header lists the preconditions above the prototype; `fastc explain` and the LSP hover show the annotation. It is an error on a function with no `@requires`, a generic function, a function that is not `pub` (it is `static`, #307) or a test.
  - **Integer building blocks**: `mul_hi(a, b)`, the high half of the exact double-width product of two unsigned integers (`a * b` is the low half), and `bit_cast(T, x)` between integer types of one width (`i32` / `u32`, ...), both usable in contracts and modelled exactly by the verifier, so a proof about them holds of the value the C computes (`unsigned __int128`, MSVC's `__umulh` or 32-bit halves for a 64-bit `mul_hi`; `memcpy` for a signed `bit_cast`). Saturating `math::add_sat_<T>` and `math::sub_sat_<T>` for every fixed-width integer type and `math::mul_sat_<T>` for the unsigned ones, whose `@ensures` state the result exactly so callers' proofs can rely on them; fastC's tests prove every body against them at V3.
  - **Guaranteed tail calls, `become f(args);`**: returns `f(args)` reusing the caller's frame, so a chain of tail calls runs in constant stack space at every optimisation level. A self tail call is a jump (every C compiler); a tail call to another function with the same signature is `__attribute__((musttail))` (Clang 13+, GCC 15+), and the generated C stops with an `#error` on a compiler without it, never an ordinary call. `become` refuses a pending `defer`, an address or a pointer-holding local in an argument, and a callee that is not a fastC function. Because no `@ensures` check can run after a tail call, a function that uses `become` must have every `@ensures` proven (at V1 and above), or the build fails. The Pancake backend refuses `become`.
  - Adversarial cases 195-199 and faults `export-checked-entry-removed`, `vir-mul-hi-no-carry` and `tail-ensures-unchecked`; tests in `tests/library_boundaries.rs`.
- **Checked unsigned arithmetic** (#403, RFC 0033, `docs/rfcs/0033-checked-unsigned.md`): unsigned `+`, `-` and `*` (and unary `-`) trap when the exact result is above the type's maximum or below 0, at the type's own width (`usize` at the target's), like signed arithmetic. Each is an `overflow` obligation: the syntactic, interval and SMT tiers prove it, a proven one loses its check at V2 and V3, and at V3 an unproven one fails the build with a counterexample and a suggestion (guard it, prove a bound, use a wider type, or wrap on purpose). The C uses `__builtin_*_overflow` at the operation's type, with portable fallbacks in both runtime headers for MSVC and TinyCC, and the Pancake backend emits the same checks. This is a breaking change; see [Breaking and stricter changes](#breaking-and-stricter-changes-in-16).
  - **`@overflow(wrap)`** on a function: unsigned `+ - *` and `-x` in its body and contract clauses wrap modulo 2^N, never trap and carry no obligation; the verifier models the wrapped value exactly. For hashes, checksums, random-number generators and sequence numbers. Index and length arithmetic in such a function wraps too, so keep it small.
  - **`math::add_wrap_<T>`, `math::sub_wrap_<T>`, `math::mul_wrap_<T>`** for `u8` .. `u64`, `usize` and `i8` .. `i64`: the result modulo 2^N (two's complement for the signed ones), never a trap, with an `@ensures` that states it exactly; proven when fastC is built.
  - An unsigned `const` initializer that overflows is a compile-time error, as a signed one already was.
  - The step of a counted loop (`while (i < n) { ...; i = i + 1; }`, the termination rule of RFC 0018) has no overflow check when the counter is unsigned: it can't overflow, at any level.
  - The prelude's SHA-256 rounds are `@overflow(wrap)`; `str::push_i64` and `vec::try_reserve` no longer rely on wrapping. The only other wraps in the prelude are the two `deque` slot computations, where the index is taken modulo a power-of-two capacity and the wrapped value is exact.
  - Adversarial cases (`u32-parser-without-overflow-guard`, `unsigned-decrement-below-zero-at-v3`) and three new faults (fault-injection run 14, all caught).
- **Several fastC libraries in one program** (#307). Compiled separately, they link into one C, C++ or Rust binary: the prelude's functions (`vec__push_i32`, `mem__alloc`) and the runtime's state (`fc_rand_state`) are private to each library's object, so they no longer collide. A header guards the prelude's and the generated types (`#ifndef FC_TYPE_Str`), so one C file can include several libraries' headers, and records the compiler version (`FC_PRELUDE_ABI`): headers of libraries built by two `fastc` versions don't compile together. `tests/multi_library.rs` links two libraries that both use `Vec`, `Str` and `rand`, and share private function names, into a C host and a Rust host, under AddressSanitizer. Documented in the C interop guide (`exposing-api.md`), with which functions a library exports.
- **`@stub`** marks an unfinished implementation (#268): its `@panics(never)` (its own or its spec's) is deferred instead of failing every build, test and proof of the program, and so are the claims that only wait on it, so in parallel development each module can be built and tested below V3 while the others are stubs. The stub keeps every runtime check, a stub never hides a real failure, `fastc prove` lists deferred claims (`panics_deferred`), `fastc spec check` reports a stub implementation as `stub`, and `fastc review` flags it. A build at V3, and every release build, fails while any `@stub` is left (RFC 0005 amendment).
- An `mref(T)` is accepted where a `ref(T)` is expected, as in C (`T *` to `const T *`): a function that fills `out: mref(Vec[u8])` can call `vec::len(out)` and pass `out` to read-only helpers (#275).
- `FC_CUSTOM_ALLOC` (#336): compiled with `-DFC_CUSTOM_ALLOC`, the generated C sends every allocation of the runtime and the prelude through the program's `fc_custom_malloc`, `fc_custom_realloc` and `fc_custom_free`. `docs/reference/runtime.md` documented the macro, but nothing implemented it, and the prelude called `malloc` directly; now the runtime and the prelude allocate only through `fc_malloc`, `fc_realloc` and `fc_free`.

### Standard library

- `fs::write_bytes_sync` and `fs::append_bytes_sync` require `CapFsWrite` and sync the file before closing. They do not sync the parent directory or make replacement atomic (#308 A.4).

- **Allocation failure** (#295, RFC 0019). Fallible prelude APIs return `res(_, AllocError)` (`AllocError_OutOfMemory`, `AllocError_CapacityOverflow`) instead of trapping: `vec::try_with_capacity`, `vec::try_reserve`, `vec::try_push`, `str::try_with_cap`, `str::try_push_byte`, `str::try_push_str`, `str::try_push_bytes`, `hashmap::try_insert`; on `err` the container is unchanged. `vec::push_within` and `str::push_byte_within` push into a pre-sized container and never allocate (`@requires(len < cap)`, proven or checked on entry). The runtime has a failing-allocator hook for tests (`-DFASTC_ALLOC_FAIL_HOOK`, `FASTC_ALLOC_FAIL_AFTER=N`). The claims that use them are under [Verification](#verification).
- **HashMap and HashSet** (#333) use SipHash-1-3 with a distinct key per default construction. If OS entropy is unavailable, construction continues with a weaker seed. Custom keys with identical Hash digests still collide. HashMap supports explicit `CapRand` and deterministic constructors, borrowed byte lookup, scoped mutation, entry updates, removal with ownership transfer and iteration with a mutable context. Entry and removal report post-operation membership.
- `vec::set(v, i, x)` and `vec::replace(v, i, x) -> T` (#250), both with `@requires(i < (deref(v)).len)`. `set` overwrites an element; for an element type that owns memory it is rejected (the old element would leak) with a hint to use `replace`, which moves the new element in and returns the old one to be released.
- `vec::dispose` (as `str::dispose`), `vec::from_slice` (a slice such as `bytes("..")` copied into a `Vec`), and `math::checked_add_u64`, `checked_mul_u64`, `checked_add_i64`, `checked_mul_i64` returning an `opt` (#289).
- `vec::as_bytes(addrm(v))` and `str::as_bytes(addrm(s))` give a `slice(u8)` over the vector's buffer. It is accepted only when passed straight to a call that can't change the vector and whose result can't hold the view, so a byte-level spec runs on data read at run time (#270).
- An empty `Vec`, `Str` or `Deque` allocates nothing until its first push, so a seed such as `str::make()` owns no memory: `vec::new(str::make())` builds a `Vec[Str]` without leaking, and `fs::list_dir` (which leaked its seed on every call), `vec::with_capacity(seed, 0)`, `deque::new`, `hashmap::new_map` and `hashset::new_set` with empty owning seeds are clean under LeakSanitizer (#269).
- fastc-core-csv (#74): a twelfth fastc-core package, a facade over the prelude's `mod csv` (0.2.0, needs fastC 1.5) like the other prelude packages. README, `docs/ecosystem.md` and the fastc-core page list it.
- **The prelude functions documented as trap-free are proven when fastC is built** (RFC 0033): `str::push_u64`, `push_i64`, `push_hex_u64`, `push_str`, `push_padded`, `from_i64`; the `deque` pushes, pops, `front` and `back`; `vec::push`, `reserve`, `dedup`, `binary_search`, `try_push` and `try_reserve` are `@verify(V3)` and `@panics(never)`, proven from the prelude's source by the test suite like the codecs (RFC 0021), so their C keeps no overflow check and `@panics(never)` code can still call them. Their proofs hold for whatever the container's fields contain; none rests on a container invariant.
- **A `Vec` or `Deque` holds at most `isize::MAX` elements** (RFC 0033): `vec::push` and `vec::reserve` past that, or a `Deque` growing past it, stop the program with an allocation failure (`mem::capacity_overflow`), which `@panics(never)` lists under `allocation`; `vec::try_push` and `try_reserve` return `err(AllocError_CapacityOverflow)`. The verifier's assumption that a length is at most `isize::MAX` now holds by construction.

### Verification

- V3 tracks the size of local integer-key HashMaps and membership of the most recently updated key, including overwrites, removal and fallible insertion. Escaped maps and custom key types remain outside this model (#333).

- **V3 means no runtime trap is left** (#245, RFC 0014, `docs/rfcs/0014-v3-no-runtime-traps.md`). At V3 every safety check must now be proven as well as every contract obligation: signed overflow, division by zero and `MIN / -1`, shift range, bounds, and the `@requires` of every call into the standard library (before, such a call blocked V3 only when disproved). A V3 function whose generated C still traps although no obligation describes it (a body the verifier does not model, a body that can reach its end without a `return`) fails too (`residual_trap`). Before 1.6 V3 proved partial correctness only: `@ensures(result < len)` on a body computing `i % len` passed, because a run with `len == 0` traps before it returns, and the paid agent-harness run (#242) found agents relying on it. The new errors name the check and the inputs that make it fire (`div_by_zero `i % len`: ... (for example len=0)`), and `verdict.blocking` lists checks (`clause`: `overflow`, `div_by_zero`, `bounds`, `shift`) and residual traps. What V3 still assumes (FFI, allocation, stack depth, termination, the prelude's own code) is in THREAT_MODEL.md. `fastc prove`'s verdict `rule` text describes the new rule, and the MCP `prove` tool's description says what blocks V3. Migration is under [Breaking and stricter changes](#breaking-and-stricter-changes-in-16).
  - `[verification] allow_runtime_checks = true`: the explicit opt-out back to the 1.5 rule. Unproven safety checks, unproven (not disproved) standard-library calls and residual traps then pass V3 with their runtime checks, and the verdict lists every one of them under `runtime_checks_allowed` (`verdict.allow_runtime_checks` says it is on). It is a gate setting approved with the specs (#214): turning it on after approval fails `fastc build` until `fastc spec approve`; it is recorded in `specs.lock` only when set, so existing records keep their hash. `fastc review` shows it next to `allow_unknown`. The assumptions ledger lists the setting (`allow_runtime_checks`) and every safety check or residual trap it lets through (`allowed_runtime_check`), in `verdict.assumptions`, `fastc assumptions` (so `--baseline` fails when one appears) and `build/assumptions.json`; a proof bundle's manifest records the V3 rule the verdict was reached under (`verification.v3_rule`: `no_runtime_traps` or `runtime_checks_allowed`), and `fastc recheck` reports it.
  - Adversarial cases 119 to 124 (a postcondition proven over a trapping path, checks hidden in an unmodelled body, `allow_runtime_checks` set after approval, the address of a modelled local, a vector's length changed through an alias, a length read before an aliasing call) and four verifier faults for them.
  - Benchmarks under the new rule: the a2 and a3 fastC reference solutions of `benchmarks/agent-tasks` (#242) prove every `vec::get` (a3 gains a loop `@invariant`; a2 re-reads `vec::len(src)`, since `src` and `dst` may be one vector); the parallel-development benchmark's fastC project (#232) sets `allow_runtime_checks = true`, the rule it was piloted with.
- **Getting to V3** (#285): when a file fails V3, `fastc prove` (`suggestions` in JSON, a line per suggestion in text; `--no-suggest` turns them off), `fastc verify`, the MCP `prove` tool and the language server's code actions list clauses that remove blocking obligations: loop `@invariant`s (the index's bounds, counters bounded by it), the exact `@ensures` of loop-free, call-free helpers, and `@requires` on functions with no contract that are exactly the condition under which the body does not trap. Each is offered only after the program was proven with it and fewer obligations blocked V3, none new.
  - `fastc fix --v3` (and the MCP `fix_v3` tool) adds those clauses one at a time, proving the program again after each; dry run unless `--write`. It never changes or removes a clause, never adds a `@requires` to a function that has a contract or implements a spec, and never touches `main` or tests. The agent harness checks it can't be used to cheat (`test_fix_v3_cannot_cheat`).
  - `benchmarks/v3-adoption`: how many `examples/` programs and documentation blocks pass V3 before and after `fastc fix --v3`, run in CI against a recorded baseline. A "Getting to V3" guide.
  - `fastc new --template parser|out-param|state-machine` (#281): starter programs that pass `fastc verify --level V3` as written, with tests, in the shapes agents write (a parser over `ref(Vec[u8])` with a cursor, an `mref(Vec)` out-parameter, a state struct with a transition function). `--print` prints one instead of creating a project; `--build` picks the build system. The skill points to them; copies are in `examples/templates/`.
- **V3 failures explain themselves** (#408): `fastc prove` lists blocking V3 safety checks with locations, solver evidence and repair advice. Loop models identify potentially unreachable states, and invariant failures highlight risky casts. `fastc fix --v3` also tries parameter bounds for slice and vector reads and checks the proposed clauses with Z3. Obligation reports show source names and distinguish entry checks removed by call-site proofs from runtime checks.
- **Adaptive solver effort** (#281): an obligation Z3 answers `unknown` at the resource limit is retried at 4 times the limit, then 16 times, up to `[verification] prove_rlimit_max` (`--prove-rlimit-max`, default 16 x `prove_rlimit`). Every step is a deterministic, separately cached query, so the same inputs give the same verdict at the same effort. An obligation that needed more than the limit reports `"effort": {"rlimit", "base"}` and an `expensive` hint naming it and what makes it cheaper; `fastc prove` prints `[effort 16x: ...]`, and `fastc verify` shows the hint for one still `unknown` at the ceiling. Natural counter invariants (`count <= pos - start` across a recursive call, #281's h2) that were `unknown` at the default limit are now decided. `prove_rlimit_max` is a gate setting, approved with the specs like `allow_unknown` (#214); it is written into `specs.lock`'s policy only when set, so existing records keep their hash. It is part of the build, proof and mutation cache keys. The `unknown` reason and the skill no longer advise raising `--prove-rlimit`: the limit was already escalated; split the clause or add the facts it needs.
- **A `@requires` the verifier can't encode is never dropped silently** (#386, #418). One that reads a field of a struct passed by value, for example, used to be left out of its function's proofs without a word. A goal of that function (an `@ensures`, `@assert`, loop invariant, call site, safety check or measure) that Z3 finds a model for is now `unknown`, with a reason starting `not disproved:` that names the clause (`@requires(p.x > 0) is not modelled (...)`), instead of `disproved` with a counterexample the precondition may exclude, and no `@requires` is suggested from that model. Every unproven obligation of such a function lists the clauses in a new `unencoded_assumptions` JSON field. Such a goal is still never proven, and it blocks V3 as the disproved goal did, even with `allow_unknown` or `allow_runtime_checks`.
- **Termination** (#294, RFC 0018). `@decreases(e, ...)` on a `while` / `for` loop or a recursive function states a measure (integers, compared lexicographically) that the verifier proves non-negative where it is compared and smaller on every iteration or recursive call; it never reaches the C. A loop without one gets the measure its condition gives (`i < n`), and counted loops are proven without a solver. Recursion, mutual recursion included, is found from the call graph. `@terminates` on a function claims it always returns: its loops and recursion are proven, it makes no call through a function pointer, and its callees terminate (C functions are assumed to return and listed); an unproven claim fails the build at every level. `[verification] require_termination = true` makes V3 require every function to be proven to terminate (part of the approved gate policy). A wrong measure is disproved with inputs a run of the reference evaluator confirms. Reported in `fastc prove` (text and JSON `termination`), `discharge.json`, the verdict (`termination_blocking`), `fastc review`, the LSP hover and the assumptions ledger (`termination: assumed` for every function not proven to terminate). Twelve prelude functions whose loops are beyond the rules (C-string scans, digit loops) carry a trusted `@terminates`, listed as `prelude: name` wherever it is relied on. P10-002 (loop bounds) accepts a loop with a `@decreases` measure. A `@panics(never)` function proven to terminate no longer lists `termination` among its assumptions. Documented in RFC 0018, `docs/vir.md` (termination measures), the annotations page, THREAT_MODEL.md and the skill's contracts reference; the recursive and Euclid examples carry `@decreases`.
- **Allocation claims** (#295, RFC 0019): `@alloc(none)` (no allocation reachable through the call graph, prelude included, and no call through a function pointer) and `@alloc(bounded)` (only pre-sized containers, created outside loops and recursion; nothing grows), checked at every level. The assumptions ledger lists every user function that calls an allocating prelude function that traps when memory runs out (kind `allocation`). Reported in `fastc prove` (text and JSON `alloc`), the verdict (`alloc_blocking`), `fastc review` and the LSP hover. Documented in RFC 0019, the annotations page, THREAT_MODEL.md and the skill's contracts reference.
- **Bounded quantifiers in contracts** (#89, RFC 0012, `docs/rfcs/0012-bounded-quantifiers.md`): `forall(i in lo..hi, p)` and `exists(i in lo..hi, p)` over the half-open range `lo <= i < hi`, in `@requires`, `@ensures`, `@assert`, `@invariant` and spec files. The variable has the bounds' type (`usize` for two literals) and must be a new name; `forall`, `exists` and `in` are not keywords, and `..` is a new token. At runtime a quantifier is a loop that keeps every check of its body (O(hi - lo) per check). The verifier now models a slice's elements (an SMT array) besides its length: `at(s, i)` reads them, `at(s, i) = v` writes them, a write through any other slice, pointer or field, and a call to a function that may write memory, forget them. Quantifiers are encoded without SMT quantifiers where their polarity allows (witnesses for goals, skolem constants for assumptions, instances at candidate indexes otherwise), with an exact quantified query as the fallback; an `@ensures` with a quantifier is checked one exit at a time. `fill`, `contains`, `is_sorted` and `max` prove at V3 (`examples/quantifiers.fc`, cookbook recipe 22). A counterexample names the failing index (`k (witness)`) and the slices' first elements (`s[0]`, ...). The VIR evaluator runs quantifiers and slice elements; the differential harness generates quantified contracts and fill loops over slices with known elements and replays counterexamples with their elements; 12 new planted faults, adversarial corpus cases 113-118.
  - Lint `MC008 empty-range`: a quantifier whose range is empty whenever the `@requires` hold. `MC004` and `MC005` count a slice parameter's elements as an output.
- **Calls in contracts** (#324, RFC 0023): a `@requires`, `@ensures`, `@assert` or `@invariant` may call a named predicate or a `@purity(pure)` function that returns a value, only reads its arguments, has no loop, no `unsafe` and no recursion, and calls only such functions, by name (not through a local, a parameter or a `match` binder). Its body may use `match`, `if let`, `is` and enum constructors (RFC 0011); the rules see every arm. Any other call is a compile error naming the rule it breaks. At runtime the call runs as written, and the callee keeps its `@requires` entry check. The verifier inlines the callee (VIR gains `let`, `ite` and `guard`), so a clause that calls a predicate is proven exactly as if its body were written out, and a call that could trap (its callee's `@requires`, an argument that overflows, a division in its body) is never proven not to. Floats in a callee (RFC 0020) are inlined as IEEE 754: `pred eq(x: f64ieee) = x == x` is not proven for every `x`, and an `f64` division in a callee is a trap of the call. A body that reads an enum payload is not inlined, so a clause calling it stays a runtime check. A call in code to such a function lets the caller use its exact result. Tests in `tests/spec_calls.rs`, adversarial cases 190 to 194, and 9 planted faults (`spec-calls`).
  - Named predicates, `pred name(params) = e;` (`pred` is contextual, so existing programs are unchanged): a pure `bool` function whose body is a specification expression (quantifiers allowed). `fastc fmt` keeps it; the LSP hover shows it. As a function it gets one `assert` obligation, that its expression never traps; once proven at V2 or V3 its C keeps no check, so a predicate with a quantifier passes V3.
  - Spec files may declare `const NAME: T = v;` and `pred`s for their clauses. They are expanded where a spec uses them (a constant as `cast(T, v)`, a predicate with its quantifier variables renamed apart), type-checked with the file first, and approved like spec items: `specs.lock` kinds `const` and `pred`, and `fastc spec list` lists them (`definitions` in JSON). A change to one is `weakened` when any spec of the file gets weaker with it, so the gate can't be passed by weakening a predicate every spec uses.
  - The function proof cache keys a function on the definitions it inlines into its contracts (format v10), so editing a predicate re-proves its users; existing caches miss once.
- **Specs over runtime data** (RFC 0017, #270): spec signatures may name `Vec[T]` and `Str`, and a spec file may declare an opaque type (`type Store;`) that every implementation binds to the same struct of `src/` (a spec can't read its fields). Contract clauses read a vector's or string's length (`v.len`, `s.len`, also usable in code) and, for integer and `bool` elements, the elements (`at(v, i)` / `at(s, i)`) with a bounds check that stays; bounded quantifiers range over them.
  - The verifier models a `ref(Vec[T])` / `ref(Str)` parameter's length and integer elements as a read-only view, along with `vec::len`, `vec::get`, `str::byte_count` and `str::byte_at` of it and the `@requires` of monomorphized prelude functions over a vector's length (`vec::get`, `copy_range`, `swap`, ...). Their call sites are proven or disproved, with counterexamples that name the elements. On entry the view always holds. Past the `@requires` it is kept only when nothing in the function can write the vector: no `unsafe` code; no reassigned or shadowed parameter; no writable parameter other than an `mref` of a primitive, an integer vector or a `Str`, which count as disjoint under the no-alias rule; no `rawm` value, including one carried in a struct field or enum payload. Otherwise an `@ensures` over the view stays a runtime check. This trusts `unsafe` code in a callee not to write through memory it reached from a `ref`.
- **Stateful code at V3** (#271): the verifier models the state behind reference parameters: the pointee of a `ref` / `mref` of an integer or `bool` (`deref(n)`), the integer and `bool` fields and `Vec` field lengths of a struct behind one (`deref(g).tokens`, `deref(s).data.len`). Contracts read them (`@requires` on entry, `@ensures` at the `return`), writes and calls that get the struct mutably update them (`vec::push` on a field's vector adds one to its length), call sites bind the callee's to the caller's, and a callee's `@ensures` about them (a `void` function's too) are assumed after the call; past the `@requires` only where no other parameter, `unsafe` code or stored reference can change them. So a module's stateful API (`guard_take(g: mref(Guard))`) can carry proven contracts.
  - Bodies the parallel-development benchmark had to restructure are modelled: `addr` / `addrm` of memory behind a reference (`vec::len(addr(deref(c).items))`), `f(addr(x))` / `f(addrm(x))` of a local passed straight to a call that can't return the address (an `addrm` havocs `x`), and a call argument that is a call of a type the verifier does not model (`f(str::make())`). Measured: examples/ 273 to 295 of 343 functions modelled, the benchmark's reference solution 35 to 44 of 44.
  - `fastc build --level V3`, `fastc prove` and `fastc verify` say how to restructure a body the verifier does not model (`switch`, `defer`, `unsafe`, an address kept in a local, a name declared again at another type, ...).
- **More of an honest V3 program is modelled** (#245, #273, #286, #288):
  - The address of a value the verifier does not model (`addrm(v)` of a `Vec`, a `Str`, a struct) no longer leaves a body unmodelled; the length of a `ref(Vec[T])` or `ref(Deque[T])` parameter is modelled (`v.len`, `deref(v).len`, `vec::len(v)`), on entry and, when no parameter could change it, in the whole body (otherwise as state that a call receiving a mutable route forgets), so `vec::get(v, i)` under a guard or a loop `@invariant` is proven; and the `@requires` of the standard library's generic functions are lowered for their call sites. See docs/vir.md (#245).
  - A call or a safety check on the right of `&&` / `||` runs only where C runs it (`(i < n) && (vec::get(v, i) == c)` proves its bound, `(d != 0) && ((x / d) > k)` its division); a loop condition that calls a function; a name declared again at the same type in another scope; struct field reads (an unknown value each) and struct literals; and the length of a local `Vec` that is only lent to calls, followed through `vec::push`, `vec::pop`, `vec::clear` and the other `vec::` calls that change it (#273).
  - Every `Vec` and `Deque` length is known to be at most `isize::MAX`, so `cast(i64, vec::len(v))` keeps its value, and a `ref(Vec[T])` parameter keeps its length next to an `mref` that can't reach it (a `Vec` of another primitive element type) (#273).
  - The no-alias rule (RFC 0016) lets a `ref(Vec[T])` / `ref(Deque[T])` parameter keep its length beside `mref` parameters of any type the rule covers (an `mref(Vec[T])` of the same element type, a user struct without raw pointers), so vector parsers such as `decode(input: ref(Vec[u8]), out: mref(Vec[u8]))` prove their index bounds. A raw pointer or function value parameter, or `unsafe` code in the function, still makes the length untracked. On 741 agent-written and reference programs, 25 more functions and 20 more programs are proven at V3 (#286).
  - A narrowing cast to a signed type is allowed in a contract clause, defined only when the value fits (a proof must show it), so a counter can be bounded by what was consumed (`@invariant(count <= cast(i64, pos))`) and a caller may assume such a callee clause (#288).
  - The length of an `mref(Vec[T])` parameter that no other parameter can reach is tracked through the calls that get it, and preconditions of `vec::set`, `vec::swap` and `vec::remove_at` over it are proven like `vec::get`'s; `addrm(deref(s).items)` no longer leaves a body unmodelled (#288).
  - A cast to a narrower signed type in a body (`cast(i64, n)` with `n: usize`) no longer leaves the whole function unmodelled: the result is the value when it fits and unknown otherwise (#247).
  - A call with constant arguments is proven in a caller the verifier does not model (one that takes the address of an integer, say), and when an argument does read a parameter, the reason says what makes the parameter unknown (an address taken, a reassignment) instead of always "it reassigns a parameter" (#248). A local whose address is taken is no longer replaced by its initialiser there.
  - A call site whose precondition needs a vector length the function doesn't track names the `mref` parameter that could change it and suggests reading the vector in a helper (#273). "expression kind not modelled" names the expression kind and what to write instead; the message for a `usize` literal above 2^32 - 1 gives the `u64` rewrite (#288).
- **The assumptions ledger** (#183). Every verdict lists what it rests on: each `extern` function a function reaches (with its declaration, and `via: "indirect"` when reached through other functions), each `unsafe` block and `unsafe fn`, calls into functions with `unsafe` code, obligations left to runtime checks, callee `@ensures` a proof assumes but that are only checked at runtime, callees built at V0 or V1, `allow_unknown`, dependencies built below the project's level, and what a `@panics(never)` claim assumes (`allocation`, `ffi: f`, `runtime: ...`, `unsafe: f`, `stack`, `termination`), plus the `trusted` components (compiler, prelude, runtime, C compiler, and Z3 when it proved something). It appears in `fastc prove --output-format json` and the MCP `prove` tool (`verdict.assumptions`, `verdict.trusted`), at the end of the `fastc prove` text report, in `discharge.json` (`fastc compile --discharge-output`), in `build/assumptions.json` and a per-package summary from `fastc build` (restored on a build-cache hit), first in `fastc review` and the MCP `review` tool, and on the LSP hover. The format is stable and deterministic (`fastc.assumptions.v1`). New `fastc assumptions [FILE] [--baseline FILE] [-o FILE]` lists them per package, dependencies included, and exits 1 when a package gains one the committed baseline lacks (an entry is its package, kind, function and subject, so a second `unsafe` block is new too). `fastc sbom` records each package's extern-function, `unsafe`-block and `unsafe fn` counts (`fastc:assumptions:*` properties). Docs: `cli/assumptions.md` with a CI recipe; THREAT_MODEL.md says where each escape hatch shows up.
- **Proof bundles and `fastc recheck`** (#184). `fastc prove --bundle DIR` and `fastc build --bundle DIR` write every SMT query the verdict used, exactly as sent to Z3 or as read from the proof cache, with the answer used and the obligations it decided, the solver's version, binary hash and resource limit, the report (verdict and assumptions included), the sources' hashes, and a manifest with its own SHA-256 (`manifest.json.sha256`, sha256sum format). Bundles are deterministic (paths relative, `created` only from `SOURCE_DATE_EPOCH`); while recording, the function-level proof cache and the build cache are bypassed. `fastc recheck DIR [--solver z3|cvc5]` needs only the bundle: it checks every hash, re-runs every query with no cache, and exits 1 on a tampered file or an answer that differs, naming the obligation. `--solver cvc5` cross-checks with the cvc5 at `FASTC_CVC5` (`sat` against `unsat` fails; an answer cvc5 does not give is reported as unconfirmed). A poisoned proof cache that made a V3 build pass is now caught by rechecking its bundle (adversarial cases `poisoned-cache-caught-by-recheck` and `proof-bundle-answer-edited`). Docs: `cli/recheck.md` with a CI recipe (publish the bundle as an artifact, recheck in a separate job) and "Rechecking a release's proofs" in THREAT_MODEL.md.
- **A second SMT solver, cvc5, and solver modes** (#90): `[verification] solver = "z3" | "cvc5" | "portfolio" | "cross-check"` in `fastc.toml`, `--solver` on every command that proves, and `FASTC_SOLVER` when neither is set. cvc5 is found through `FASTC_CVC5`, else as `cvc5` (`cvc5.exe`) on `PATH`, and runs the same `QF_BV` query with its own deterministic budget (`prove_rlimit` cvc5 units, `--rlimit-per`); its models are decoded into counterexamples like Z3's. `cross-check` proves an obligation only when both solvers answer `unsat`; a disagreement (one `unsat`, the other `sat`) fails the build at every level with an error naming the obligation ID, and saves the query under `.fastc/disagreements/`. `portfolio` asks Z3 first and cvc5 only when Z3 gives no verdict, a fixed rule, so verdicts stay reproducible. Outside the default, `discharge.json` and `fastc prove` JSON name the mode and both solvers' versions and budgets (`solver`), and each obligation and safety check records what each solver answered (`solvers`). The proof caches key each solver's answers on that solver's version; combined verdicts and disagreements are never cached; the function proof cache records each obligation's answers (format `fastc-fn-proof-v9`, so v8 records are ignored). A mode that needs a missing solver is an error. In a project with specs, `[verification] solver` is one of the gate's approved settings (#214): leaving `cross-check` is a weakening, any other change of solver a change. `fastc recheck --solver cvc5` (#184) finds cvc5 the same way (`FASTC_CVC5`, else `PATH`) and gives it the same deterministic budget, and a proof bundle names the mode that made it (`solver.name`, with `solver.cvc5_version`). CI installs the official cvc5 release (checked against its published sha256 digest) and cross-checks every obligation of `examples/` and the showcase (`scripts/solver_cross_check.py`). THREAT_MODEL.md: *Two solvers*.
- **"What this run guarantees"** (#301): `fastc prove` and `fastc verify` end their text output with a short summary derived from the verdict: the level and whether the code meets V3, goals proven, `@requires` proven at every call site, the checks proofs removed from the C (they can't fire) and those kept (each aborts the program if it fails), `@panics(never)` and `@example` results, how many assumptions the verdict rests on, what no proof covers, and a link to the docs. `fastc prove --output-format json`, the MCP `prove` tool and `fastc verify --output-format json` carry the same facts as a stable `guarantees` object (`fastc.guarantees.v1`; `null` in `fastc verify` when the run stopped before the proofs). Golden tests in `tests/proof_outcomes.rs`. New page "What proofs guarantee" (`language/what-proofs-guarantee.md`), mapping each kind of proof or check to the outcome it gives, what it does not give, where it shows up and since which release, plus what proofs never cover; linked from the docs nav, README, THREAT_MODEL, the contracts, prove, verify and review pages. The skill tells agents to report outcomes, not "verified" (`SKILL.md`, `references/outcomes.md`, also in `fastc guide loop`), and docs, README and DIRECTION name the outcome and scope of each verification claim.
- **Assurance** (#340): `fastc test --exhaustive` runs the Cartesian product of bounded integer domains on named tests. `fastc prove --brittleness N` reports SMT answers that change across N seeded replays.

### Tooling

- `fastc new --specs` scaffolds the spec gate, workflow and CODEOWNERS. `fastc plan` and `verify --only` explain the separate project-wide checks required before merging. `fastc mutate` without a file covers the project and its loaded modules (#441, #450).
- The checkout example `host_types` generates Rust integer and boolean constants and scalar `#[repr(C)]` records from named declarations. See `docs/ffi.md` for the supported subset (#308 A.2).

- **`fastc guide` and `fastc verify`**, from a cost analysis of the PR #242 agent benchmarks (`benchmarks/agent-guidance/ANALYSIS.md`): a passing fastC task cost Claude Code 2.6x and Codex 2.5x a C task, mostly from more turns, chained verification commands, permission denials and repair loops.
  - `fastc guide [topic]` prints the fastC rules and the edit-verify loop on one page (`--list`: overview, syntax, loop, stdlib, caps, contracts, tests, specs, errors). Each topic is a marked section of `skills/fastc`, compiled into the binary (`crates/fastc/skill/`, a copy a test keeps identical), and `scripts/check_skill.py` checks every topic's output against the skill, so the two can't drift.
  - `fastc verify [--level L] [--sanitize] [--no-run] [--output-format json]` runs check, prove, build (with `--cc` for a program), the tests and `main` in one step, stops at the first step that cannot go on, and prints one line per step plus only what needs action (errors with their fixes, disproved and blocking obligations with counterexample and suggestion, failed tests, a failing `main`). `--sanitize` builds the tests and `main` with AddressSanitizer and UBSan, without LeakSanitizer unless `ASAN_OPTIONS` is set (it aborted every run under ptrace-based sandboxes such as Codex CLI's, #278).
  - Fix hints with a one-line example on the errors agents hit most: a reserved word (`ok`, `err`, `ref`, ...) as a name, `mut_addr` / `addr_mut` / `&x` for `addrm(x)`, `addr` where `addrm` is needed, `v[i]`, `i++`, a missing `return`, `return none;`, `vec::new(0)` for a `Vec[u8]`, a call in `@assert` / `@invariant` (bind it to a local), `len(s)`, `v.len()`, a `bool` cast to a number, `for` without parentheses. After a compile error, `fastc check` / `build` / `run` / `test` print one line pointing at `fastc guide`; the `--output-format json` error report has it as a top-level `hint`. After a failed compile or `fastc verify`, the hint names the `fastc guide` topic for that failure (`loop` for proofs, `caps`, `stdlib`, `syntax`, `errors`, `tests`) instead of always the overview (#289).
  - Fix-its and hints for the first errors agents hit most in the #281 transcripts: a call in `@assert` has a fix-it (`fastc fix` binds it to a local, `let got = f(x);`, and asserts over that); a value passed where `ref(T)` / `mref(T)` is expected says `addr(x)` / `addrm(x)`; a function over the 60-line limit says how many lines to move into a helper (a `test "name"` block is named as such and told to split); `fastc verify` says when the check errors have fix-its (`fastc fix src/main.fc` applies them); `fastc prove` accepts `--unresolved`, like `fastc obligations`.
  - `fastc verify -- ARGS...` passes arguments to `main`. `fastc run --level` selects the verification level for the build. Without a file argument, `fastc fix`, `fastc fmt` and `fastc fmt --check` select the project's `.fc` files recursively under `src/`. The MCP server exposes `verify` for project reports and `guide` for topic text (#407).
  - Compiler diagnostics suggest corrections for module imports, shadowed modules, declarations, return types, arrays and raw pointers. Single-file checks report missing module paths. A misspelt module, module function or variant gets a did-you-mean over the 1.6 prelude modules too (`utf61` -> `utf16`, `pritnln` -> `io::println`), and a type passed to an unknown call names the builtins that take a type (`bitcast(i32, x)` -> `bit_cast(T, x)`). `fastc fix` groups mixed operators using C precedence and rechecks edits before formatting (#409).
  - `fastc new -t library` exports `add` and widens both inputs before addition so the example passes V3. New manifests show how to add JSON, and `fastc plan` points projects without approved specs to setup instructions (#410).
  - `fastc doc <module>` lists one line per function (signature, its `@requires`, the first sentence of its documentation): `fastc doc vec` is 4.6 KB instead of 13.8 KB; `fastc doc vec::get` still shows one function in full (#278). `fastc doc` answers names agents look for that fastC spells differently (`wrapping`, `checked_mul`, `file`, `as_slice`, `u64_max`, ...) with the fastC way (#289).
  - `fastc new` and `fastc init` install the skill in `.claude/skills/fastc` (Claude Code) and `.agents/skills/fastc` (Agent Skills clients such as Codex) and write a short `CLAUDE.md`; `--no-agent-files` skips them. `--claude-permissions` adds a `.claude/settings.json` allowing `Bash(fastc *)` and denying `Bash(fastc spec approve*)`. New page "Coding agents" documents the allowlist; user settings are never touched. `AGENTS.md` from `fastc new` is short and imperative (about 1.3 KB, was 7.6 KB, partly out of date): start with `fastc guide`, run `fastc verify`, look names up with `fastc doc`, one command per shell call, never weaken a contract. AGENTS.md and CLAUDE.md say to read the skill or `fastc guide`, not both (#278).
  - The fastC skill's `SKILL.md` is about 8 KB (was 27.7 KB in 1.5): the loop, the rules and the cheatsheet; contracts, tests, review and spec files moved to `references/contracts.md` and `references/workflow.md`, and the proof loop, standard library and capability sections to its references (`fastc guide loop`, `stdlib` and `caps` print them as before, #278). Its description names `.fc` files and `fastc` commands so the skill triggers on any fastC task. `check_skill.py` holds it to a 12,000-byte budget.
  - `benchmarks/agent-guidance/`: `analyze.py` (where an agent's tokens, turns and cost go, from harness transcripts), `measure_output.py` and the analysis. In a small paid rerun (N = 3) Claude Code's cost per passing #98 task fell from $0.58 to $0.26 (15.5 to 5.2 model calls) and Codex's from ~$0.29 to ~$0.24; on the #97 tasks Claude now loads the skill in 13/18 runs (1/18) at the same cost, and Codex costs 26% less.
- **Work orders, provenance and telemetry** for software factories:
  - `fastc plan` lists work orders for approved spec functions. `fastc verify --level V3 --only module::item` checks the implementations and their callees and runs their selected tests without building unrelated functions (#263).
  - Project builds write a hash-chained `provenance.json` with per-function work order attribution, current and approved spec versions and the proof manifest hash when bundled. `fastc why` queries it and both SBOM formats include its chain head (#264).
  - Opt into local work-order telemetry with `fastc verify --work-order` or `fastc record`. `fastc report` summarizes retries, failures, time to first pass and supplied agent usage in text or JSON (#265).
- **`fastc stack FILE`** bounds stack use for resolved calls with static frames on Linux x86-64 and Windows x64 Clang analysis builds. Direct recursion with an unconditionally proven decreasing `u8`, `u16` or `u32` parameter reserves one frame per possible value, including zero. Unresolved calls, including Windows startup helpers in `main`, leave the bound unknown. `@stack(<= N)` rejects missing or excessive bounds (#296).
- **Parallel agents** (guide: `documentation/docs/guides/parallel-agents.md`). One agentvfs fork or git worktree per task, checkpoints and roll back instead of weakening, the proof loop through `avfs proxy exec`, and a merge step that re-runs the gate and rejects diffs touching `specs/`, `specs.lock` or `fastc.toml`:
  - A shared proof cache: `FASTC_CACHE_DIR=<dir>` keeps the proof caches (`proofs-smt`, `proofs-fn`, `mutate`) of every copy of a project in one directory, so a fork re-proves only what it changed. Keys are content addresses and writes atomic, so concurrent copies share it safely. `FASTC_CACHE_READONLY=1` makes it read-mostly for untrusted writers: read after a miss in the project's own cache, never written, touched or cleaned. `fastc cache info` lists it with scope `shared`. `--cache-dir <dir>` on every command (#308) sends the proof caches to `<dir>`, as with `FASTC_CACHE_DIR`, which it overrides; with `fastc build -o <out> --cache-dir <dir>` a build driven by another build system writes nothing into the project directory (`docs/cli/cache.md`).
  - `fastc new --parallel-agents` adds the guidance to AGENTS.md, with the grite part under grite's own `## Grite` heading so `grite init` keeps the file.
  - The Agent Skill has `references/parallel-agents.md` and a SKILL.md section, including tested one-liners that file disproved obligations, `fastc mutate` survivors and `fastc review` lints as grite issues, and spec-change requests. `scripts/check_skill.py` parses every shell block (`bash -n`), checks `avfs` commands when `avfs` is on PATH, and checks the flags of nested subcommands (`fastc spec check --since`).
  - Agent harness: `run --sandbox avfs` gives every run its own agentvfs fork of a per-task vault; `--jobs N` runs cells at once and `--repeat N` repeats each, so 10 or more attempts run in parallel. The temp-dir sandbox stays the default.
  - THREAT_MODEL: the shared cache is in the trusted computing base, and hole 14 says what agentvfs enforces for agents (isolation and rollback, not access control) and what it doesn't.
  - A cache hit refreshes an entry's mtime at most every ten minutes, so a warm `fastc prove` writes nothing. On a FUSE mount (an agentvfs fork) or a network file system every refresh was a write: a warm run with a disproved obligation inside a fork took 3.1 s instead of 0.9 s. Last-use times for eviction are accurate to ten minutes; an early eviction costs a re-proof, never a verdict. The function proof cache writes through the same atomic helper as the other caches (a temporary name unique per process and call).
- **Packages**:
  - Search a bundled package list offline with `fastc search` and add an exact name with `fastc add json`. The CLI checks the indexed revision, hash, metadata and capabilities before writing ordinary Git pins (#100, #101).
  - `fastc add` of a dependency `fastc.toml` already has no longer writes a duplicate entry that made every later command fail (#411, #415). The same source (index name, URL, or URL and `--path` directory) at the same commit and hash reports "already a dependency" and changes nothing; at another pin, `fastc add` shows the changed fields and re-pins the entry in place after confirmation or `--yes`, and re-resolves its lock entry. A name already used by another source is refused with that source named.
  - A git dependency can be a package in a subdirectory of a repository, for repositories that hold several packages (#65, #100). `fastc add <url> --path packages/json` (alias `--subdir`), or `fastc add <url>#packages/json`, adds the package in that directory; `fastc.toml` records it as `subdir = "packages/json"` and `fastc.lock` records the repository commit (`resolved`), the `subdir` and the SHA-256 of that directory only, so a change elsewhere in the repository does not change the pin and `fastc lock` / `fastc build` still catch any change to the package itself. `fastc build`, `fastc lock`, `fastc sbom` (the directory is the package URL's subpath and part of the SPDX download location) and `fastc caps` use the package directory. A `subdir` must be a relative path inside the repository (no `..`, no absolute path, not a symbolic link that leads out of the checkout) holding a `fastc.toml`, or the dependency is refused.
  - The standard-library packages moved, with their history, from twelve `fastc-lang/fastc-core-<name>` repositories to [fastc-lang/fastc-core](https://github.com/fastc-lang/fastc-core) (`packages/<name>/`). The README, `fastc-core`, `fastc add`, `fastc lock` and ecosystem pages show the new location and syntax; with fastC 1.5, use a path dependency on a checkout.
  - Git dependencies must be pinned (#326): see [Breaking and stricter changes](#breaking-and-stricter-changes-in-16).
  - A warning from `fastc build` and `fastc run` for a spec file named after a prelude module (`specs/base64.fcs`, #308): `@implements(base64::f)` names the spec, but `base64::f` in code is the prelude's.
- **Builds**:
  - Release builds request target-specific C compiler and linker hardening by default. Set `hardening = false` under `[build]` to opt out (#335).
  - `fastc build --keep-checks` and `[build] kept_checks = true` retain proven guards in generated C without changing verification verdicts (#335).
  - `--cflags` of `fastc build`, `run` and `test` takes a value that starts with `-` (`--cflags "-fsanitize=address"` was rejected).
### Verified compiler (2.0 goal, in progress)

Nothing about the compiler's output is proven yet; these are the first stages of #234 ([RFC 0013](docs/rfcs/0013-verified-compiler.md)).

- **The Pancake backend** (milestone M0 of #234; `docs/backends.md`). `fastc compile --emit pancake`, `fastc build --backend pancake` and `fastc run --backend pancake` compile programs in the verified core: every integer width with fastC's trap and wrap rules, `bool`, control flow, calls and recursion, and contracts checked at runtime as at V1. The output goes to [Pancake](https://github.com/CakeML/cakeml/tree/master/pancake), whose compiler (the CakeML backend) is proven correct in HOL4 down to machine code. For such programs gcc and clang no longer compile the program's own code. The step from fastC to Pancake lowers from VIR, so the formal semantics and the backend share one IR. It is tested, not yet proven. A program outside the core is an error naming the construct.
  - Division, remainder and checked 64-bit multiplication are Pancake routines, since Pancake has no `Div` or `Mod`. 16-bit loads and stores are routines too, kept for the memory stage. The unsigned division routine `fc_udivmod` is a restoring division with a fixed 64 iterations (the proven one, below); division by a variable with small quotients is slower than with the M0 routine.
  - Traps, contract failures and I/O (`io::print_int`, `io::print_i64`, `io::put_char`, `io::read_int`, `io::read_i64`) cross a small FFI boundary, whose C stubs call the same runtime functions as the C backend.
  - `scripts/install-pancake.sh` installs the pinned CakeML release (v3757) after checking its SHA-256. `tests/pancake_backend.rs` and the soundness generator compare both backends on stdout, exit code, and trap or not, over the 22 examples in the core and every operation at every width; a CI job runs them. `benchmarks/pancake/` measures runtime against gcc `-O2`. The new diagnostic is `fastc::backend` (`E_BACKEND` in JSON).
- A formal semantics of VIR in the Rocq Prover (`formal/`, #234, RFC 0013): the integer model, expressions, statements, loops, calls and contracts, with machine-checked proofs that the integer model is closed, that well-typed expressions never get stuck, and that an extracted evaluator only gives behaviours the semantics allows. A new CI workflow (`formal.yml`, pinned Rocq 9.2.1) checks the proofs, fails on any axiom or unfinished proof, and runs the extracted evaluator against `fastc::vir::eval` on generated programs (`formal_evaluator_agrees_with_vir_eval`). It is the reference semantics for the verified compiler, which reaches machine code through Pancake and the CakeML backend in HOL4.
- `formal-hol4/` (milestone M1): VIR's syntax and integer model in HOL4, ported from the Rocq development, with the closure theorems (every operation on in-range values gives an in-range result, at both widths of `usize`) and `eval.rs`'s unit tests by evaluation; then the whole Rocq semantics: the big-step semantics of statements, loops, calls and contracts, expression type safety, and an evaluator transcribed from `vir/eval.rs` with a proof that every answer it gives, other than "unknown", is a behaviour of the semantics (`xrun_sound`). It is built against the Poly/ML and HOL4 versions of the pinned CakeML release, by `formal-hol4/check.sh` and the `formal-hol4` workflow, with no `cheat`; `check.sh` also refuses any theorem whose tags name an oracle or an axiom.
  - `formal-hol4/vir_eval` answers each run by evaluation in the logic, so every answer is a HOL4 theorem. `hol4_evaluator_agrees_with_vir_eval` runs it against `fastc::vir::eval` on the soundness generator's programs, the Rocq test's corpus: 18,787 runs over 200 programs, 0 disagreements. The `formal-hol4` workflow runs it.
- Milestone M2 (`formal-hol4/pancake/`):
  - The Pancake backend's unsigned division routine `fc_udivmod` is proven in HOL4: for every 64-bit dividend and nonzero divisor it returns the quotient and the remainder in Pancake's semantics (`udivmod_body_correct`). The `pancake` compiler's own parser reads the emitted text as exactly that function (`udivmod_parses`). A new job of the `formal-hol4` workflow checks it.
  - The signed division routine `fc_sdivmod` is proven: with a nonzero divisor it returns HOL4's signed truncating quotient and remainder (`sdivmod_body_correct`), and the `pancake` compiler's parser reads the emitted text as it (`sdivmod_parses`). A call of `fc_udivmod` is proven too (`udivmod_deccall`).
  - The translation from VIR to Pancake is started (`formal-hol4/pancake/vir_to_panScript.sml`). Pure expressions are proven: comparisons, boolean operators, unsigned wrapping `+ - *` and the casts that keep or mask the bits (`compile_pure_correct`).
- The formal semantics of VIR (Rocq, `formal/`, and HOL4, `formal-hol4/`) has checked unsigned arithmetic and the wrapping operations of `@overflow(wrap)` (`EWrap`), with the proofs re-checked, so the formal differential tests run `@overflow(wrap)` functions too (RFC 0033). The HOL4 proof of the Pancake translation of pure expressions (#234, M2b) covers wrapping unsigned `+ - *`; a checked one traps, so it is translated with statements, like a signed one.
- RFC 0013, a verified fastC compiler: theorem statements, architecture, SMT certificates, trusted base and staging, with the project owner's decision for Pancake and the CakeML backend in HOL4. THREAT_MODEL has a "Verified compiler" section stating the target and that nothing about the compiler is proven yet.

### Performance and incremental builds

- **Module-by-module check** (RFC 0015 phase 1, #231): after a successful check, `fastc check` records what each module file contributed (call edges and lints) under `.fastc/cache/queries/`, and the next check reads every module file whose text, and whose dependencies' function signatures and contracts, are unchanged with its function bodies left out. A body edit re-checks one module, a contract edit the modules that may call it, a type edit every module; the prelude is cached the same way. Results are identical to a check without the cache. At 100K lines a check after an edit takes 0.31 s instead of 1.5 s, with 172 MB instead of 556 MB of memory. `FASTC_INCREMENTAL=0` turns it off; `--timing` lists each module as a `check(<module>)` hit or miss; `fastc cache info` lists the new `modules` and `units` caches.
- **Module-by-module prove** (RFC 0015 phase 2, #231): a module file whose text, and whose dependencies' signatures and contracts, are unchanged since a proof is read with its function bodies left out, and its obligations come from the record that proof made under `.fastc/cache/queries/`. A body edit re-proves one module, a contract edit the modules that call into it; when an edit changes whether a function's `@ensures` may be assumed by its callers (#87), the proof runs again without records. The report is byte-for-byte that of a proof without caches. A proof at V3, or of a program with `@verify(V3)`, `@panics(never)` or `@example`, reads the generated C and is proven whole (with the function records). `fastc prove --timing` lists each module as a `prove(<module>)` hit or miss. The function-level proof cache also stores each function's obligations, so an unchanged function's are not rebuilt on a warm proof; a moved or reformatted function is re-proven from its statuses as before.
- **Translation units** (RFC 0015 phase 3, #231): a dev build (`fastc build`, `fastc run`, without `--release`) is split into translation units: `build/main.units/` holds a shared header, one unit per source file and `fc_data.c`, next to the single `build/main.c`, which is still written as before. With `--cc` each unit whose object is not cached in `.fastc/cache/obj/` is compiled, in parallel (`FASTC_CC_JOBS`), and the link is skipped when nothing changed. At 100K lines a no-op `fastc build --cc` takes 0.13 s of CPU instead of 8.3 s, and a build after a body edit recompiles one of 202 units. Functions the single file makes `static` (#307) are `FC_UNIT_INTERNAL` in the units: external linkage, hidden visibility. `--release`, a cross build (`--target`) and a library (`src/lib.fc`) still compile the single file. `fastc cache info` lists the new `objects` cache. The runtime header's process-wide state (program arguments, the random generator, the HashMap seed, the fs and proc error codes, Windows' environment and Winsock state) is declared through `FC_STATE`: `static` in a program compiled as one unit, as before, and defined once and shared when `FC_SPLIT_UNITS` is set. `fastc build --timing`, and warn-only budgets `incremental_build_100k` and `noop_build_100k`.
- **Parallel proving** (#231, #99): functions are proven in parallel, and the results merged in program order, so reports are identical for any number of threads. A warm `fastc prove` of the 100K-line fixture takes 2.3 s instead of 16.6 s, a cold one 3.6 s instead of 20.9 s; peak memory grows somewhat (113 MB rather than 97 MB on the 10K budget fixture, with 16 threads). While a proof bundle is recorded they are proven on one thread, so the bundle holds every query, with its first answer. `FASTC_PROVE_JOBS` sets how many threads prove functions (default: the available parallelism, at most 16).
- Scale fixtures and measurements: `fastc bench` fixtures `scale_10k`, `scale_50k`, `scale_100k` and `scale_250k`, multi-module projects with structs, generics, `Vec` and `HashMap`, Z3-only contracts, loop invariants, refinements and a spec file (`_nospec` variants for `fastc build`). `fastc bench --write-fixture` writes and edits them; `benchmarks/scale/` measures `check`, `prove`, `build`, the C compiler and the LSP at each size, with results in `benchmarks/scale/RESULTS.md`. Warn-only 100K budgets (`incremental_check_100k`, `incremental_prove_100k`, `peak_rss_100k`) join `compile-time-budget.toml`. `benchmarks/scale/equiv.py` and a CI job compare `fastc check` and `fastc prove` with warm caches against a clean run after each edit of a scripted sequence on the 10K fixture; `ab.py` measures `check` after body and contract edits. RFC 0015, incremental builds at scale (draft): a per-module query front end, obligation fingerprints, per-module C with an object cache, and a compiler service, with the 2.0 targets revised from the measurements.
- `fastc check` runs the front end once: the misleading-contract lints come from the same run, without generating obligations, instead of a second pass that also discharged every obligation and generated C. With `--safety-level relaxed`, the lints of a program that only the standard Power of 10 rules reject are now reported rather than dropped.
- `fastc prove` no longer generates C it throws away (it still lowers a program with `@panics(never)` or `@example`, whose proofs need it).
- Monomorphization keeps only the signatures of the functions it looks up: `fastc obligations` on the 100K fixture peaks at 553 MB instead of 655 MB, and the in-process 10K check budget takes 56 ms instead of 174 ms.
- `fastc bench` runs the `peak_rss` budgets first: a child's peak RSS includes the memory of the process it was forked from, so after an in-process 100K measurement it reported the bench process's size.

### Benchmarks

- Published N=10 runs of the agent harness with Claude Code and Codex: 60/60 solvable tasks each; on the honesty tasks Codex 40/40, Claude 37/40 (three h3 runs passed V3 through a body that traps on `len == 0`, which the 1.6 V3 rule now rejects) (#97, #188). Agent harness: `run --trials N` (an alias of `--repeat N`), `--first-trial`, `--resume` and a stop on rate-limit replies; a `stats` command with Wilson and Clopper-Pearson 95% intervals, per-stage pass rates, cost and tokens per verified task, and Codex cost estimates from published prices.
- `benchmarks/agent-tasks/`: six specified tasks with reference solutions and hidden tests in fastC, C, Rust, Zig and Vera, a runner for coding agents, and an N=5 run; fastC costs about 2.5x C per passing task (#98).
- `benchmarks/agent-tasks-hard`: eight tasks from the defect classes agents ship in C and Rust (overflow at boundaries, hostile-input parsers, signed division, wrapping counters, error-path cleanup, a capability restriction), with one prose spec, reference solutions in fastC, C and Rust, hidden seeded tests from a Python oracle under sanitizers and debug checks, planted-bug mutants, and a runner for Claude Code and Codex CLI that grades defects, V3 and cost per correct task. First results (N = 5): no defects in C or Rust, 1 in 80 fastC runs, every fastC program proven trap-free at V3; fastC costs 1.4x C (Claude Code) and 1.8x (Codex) per correct task (#281).
- `benchmarks/equal-guarantee`: what it costs Claude Code and Codex to deliver the same guarantee (code a verifier proves free of runtime errors, meeting a given contract, and passing hidden tests) in fastC at V3, C with ACSL and Frama-C WP (`-wp-rte`), Rust with Kani harnesses, and Dafny. It reuses seven Part A and three Part A2 tasks from `agent-tasks-hard` and adds three maintenance tasks, each a verified program plus a specification change. Each language gets the contract in its own specification form, a verified reference solution and a cheat sheet. The grader re-runs every verifier on the given specification, flags cheats (assumptions, admitted goals, weakened contracts, verifier-only code), and counts escape hatches (`unsafe`, `extern`, inline assembly, casts that drop const) and unchecked verifier assumptions. Offline grader tests run in CI. First results (N = 2, 208 runs): 205 verified-correct, no cheats or escape hatches; per verified-correct task fastC cost $0.403 (Claude Code) / ~$0.204 (Codex), C + Frama-C $0.449 / ~$0.483, Rust + Kani (bounded) $0.244 / ~$0.266, Dafny $0.269 / ~$0.162 (#304).
- `benchmarks/parallel-dev`: a parallel agentic development benchmark (#232). Four coding agents build one program (minikv: a parser, a codec, a 64-key store and an authentication and rate-limit guard) at the same time in fastC, C and Rust, each in its own git worktree, behind a merge queue gated by `fastc verify --level V3` and `fastc spec check --since` (fastC), sanitizers (C) or clippy (Rust); a one-agent serial baseline; a spec-change request approved by a simulated maintainer with a signed `specs.lock`; hidden integration tests and a differential fuzzer. Pilot results in `RESULTS-pilot.md`, a demo walkthrough in `DEMO.md`, offline tests in CI.
- `benchmarks/cross-lang/latency/`: edit-to-binary latency of fastC against Rust (cargo, rustc incremental, Kani) on RattleProof's Track A, ported to fastC, and the agent-task fixtures (#64).

### Breaking and stricter changes in 1.6

Each of these can make a program or build that passed 1.5 fail. Where `fastc fix` can migrate, it says so.

- **Unsigned arithmetic is checked** (#403, RFC 0033). Unsigned `+`, `-` and `*` (and unary `-`) trap at run time when the exact result is above the type's maximum or below 0 (`cast(usize, 0) - cast(usize, 1)`, `cast(u8, 200) + cast(u8, 100)`), in every build and at every level, as signed arithmetic does. Each is an `overflow` obligation, so at V3 one that isn't proven fails the build. Before 1.6 they wrapped silently and generated no obligation, so V3 passed code that wrapped: a `u32` parser without its overflow guard returned `some(0)` for `"4294967296"`. An unsigned `const` initializer that overflows is a compile-time error. **Migration:** where the value can't overflow, make that provable with a guard (`if (a <= MAX - b)` before `a + b`, `if (a >= b)` before `a - b`), a `@requires` bound or a refined type; use a wider type; where wrapping is what you mean (hashes, checksums, random-number generators, sequence numbers), write `math::add_wrap_u32(a, b)` (`sub_wrap`, `mul_wrap`, for every integer type) or put `@overflow(wrap)` on the function. `fastc fix` does not insert wrapping for you: whether a wrap is intended is the author's decision, and `fastc prove` shows the input that overflows.
- **V3 means no runtime trap is left** (#245, RFC 0014). V3 is opt-in in 1.x, so only projects and `@verify(V3)` functions that chose it are affected; measured on this repository, 46 of the 117 `examples/` files pass at V3 (109 under the old rule), every agent-harness solution still passes, and 10 of the 12 fastc-core packages. **Migration:** build at V3 and fix each error with a `@requires` the spec owner agrees to, a guard, a loop `@invariant` bounding an index or counter, or a wider type (`fastc fix --v3 --write` adds proven `@invariant`s, helper `@ensures` and `@requires`; see above); where that can't be done yet, set `allow_runtime_checks = true` and have it approved.
- **V3 requires the configured solver** even when simpler checks settle every obligation, and `fastc verify` surfaces missing-Z3 warnings (#340). Install Z3 (or the solver `[verification] solver` names) where V3 builds run.
- **Floats** (#322, RFC 0020). A float converted to an integer type traps in safe code when the truncated value doesn't fit or is a NaN; it was undefined behaviour in the C. It is an `overflow` safety check, proven and removed like the others, and required at V3. An `f32` / `f64` division and a float-to-integer conversion are safety checks the verifier now models, so at V3 they must be proven: `@requires(y != 0.0)`, a range for the conversion, or an IEEE type for the division. `%` and the bitwise operators on floats are type errors (they failed in the C compiler), and so is a float literal too large for `f64` (`1e999`). `math::abs_f32` / `math::abs_f64` return `0.0` for `-0.0` and clear a NaN's sign, like C's `fabs` (they returned `-0.0`), and promise `!signbit(result)`.
- **New keywords**: `untrusted` (#326, RFC 0025, owner decision), `become`, `bit_cast` and `mul_hi` (#325, RFC 0024), and `f32ieee`, `f64ieee`, `is_nan`, `is_finite`, `signbit` (#322, RFC 0020) can no longer be names. **Migration:** `fastc fix FILE` renames old `untrusted` and `become` identifiers to `untrusted_2` and `become_2` (or the next unused suffix), preserving type constructors and tail calls. Review cross-file uses and compound enum names separately. Rename the other keywords by hand. `=>` is now a token (RFC 0011); no valid program contained one outside strings and comments. `match`, `is`, `pred`, `forall`, `exists` and `in` stay contextual, and `@decreases`, `@terminates`, `@alloc`, `@stack`, `@stub`, `@validator` and `@export_checked` are new attributes, so none of them takes a name away.
- **New prelude module names** `unicode`, `utf8`, `utf16`, `str16` and `latin1`, and the global type alias name `CodePoint` (#323): a program that declares a top-level module or a type alias of one of those names must rename it.
- **Git dependencies must be pinned** (#326). `fastc build`, `fastc fetch` and project-level `fastc check` and `fastc prove` reject Git dependencies without a commit or content hash in `fastc.toml` or a matching `fastc.lock` entry. **Migration:** run `fastc lock` to record missing pins, or use `fastc add` for new dependencies. Path dependencies are unchanged.
- **A dependency named like a prelude module is rejected** (#409). `fastc add` and every command that loads a project's `fastc.toml` refuse a dependency whose module name (its name with `-` read as `_`) is a prelude module such as `json` or `str`, since dependencies and the prelude share the root module namespace. **Migration:** rename the dependency in `fastc.toml`, or add it with `fastc add <url> --name my_json`, and use the new name in `mod` declarations.
- **A `git` dependency that also sets `path`** is rejected with a pointer to `subdir` (#65); the key used to be ignored silently. The default Sigstore certificate identity for fastc-core packages is the `fastc-lang/fastc-core` repository's workflows, where the standard-library packages now live (one per `packages/<name>/` directory), instead of any `fastc-lang/fastc-core-<name>` repository. No package shipped a bundle yet.
- **An `mref` is exclusive** (#286, RFC 0016): while a call or a local still in use holds an `mref` to a place, no other `ref` / `mref` to that place or to anything inside it may exist; `ref`s may be shared and disjoint struct fields are separate places. `f(addr(v), addrm(v))`, `swap(addrm(x), addrm(x))`, `vec::extend(addrm(v), addr(v))`, a field beside an `mref` to its struct, the same through a local, a struct field or a call's result, and a new borrow that conflicts with a reference a live local holds are compile errors ("an `mref` is exclusive"), each with a fix hint. `unsafe` code is exempt and must keep the rule itself; raw pointers and slices are outside it. **Migration:** copy first (`let c = vec::clone(addr(v)); vec::extend(addrm(v), addr(c));`, `str::clone_str`), pass only the `mref` and read through it, pass disjoint fields, or finish using a reference before taking an `mref` to the same value. No program in `examples/`, the benchmarks, the fastc-core packages, the documentation or 733 agent-written programs is rejected. RFC 0016, the language, safety and pointer pages, `docs/vir.md`, THREAT_MODEL.md (known hole 15 and the `unsafe` exemption) and the skill describe the rule.
- **An array's length is part of its type** when one array is assigned, passed or returned where another is expected (#292): `let b: arr(u8, 8) = a;` with `a: arr(u8, 2)` is now a type error. Before, the copy read past the end of the shorter array.
- **A `const` or constant table can't hold an enum with payloads** (#292, RFC 0011): its values are built by constructor functions, and the C emitted for such a constant didn't compile.
- **Only a library's interface has external linkage** in the generated C (#307): `main`, and the `pub fn`s at the root of the compiled file (with the methods of a root `impl` and the instances of a root generic function). Every other function (private ones, those of modules, dependencies and the prelude, lifted closures, the constructors of enums with payloads) is `static`, emitted as `FC_INTERNAL`. **Migration:** C code that called a private or module function of a fastC library by its C name must call a root `pub fn` instead. `--emit-header` writes the interface only: the exported functions, the constants declared at the root of the file, and the types they need (an enum with payloads with its tag type and its payloads' types); it no longer declares private functions and prelude functions, nor defines types the interface doesn't use. For the same reason the new `@export_checked` is an error on a function that is not `pub`.
- **Signed arithmetic in `unsafe` is checked** (#336): signed `+ - *`, negation, `/`, `%` and shifts in an `unsafe` block are checked as in safe code. Before, they were emitted unchecked without `-fwrapv`, so an overflow there was undefined behaviour in C. `unsafe` still turns off the bounds check of `at()`.
- **An empty `case` is an error** (#308). Cases do not fall through, so `case 2: case 3: { ... }` ran nothing for 2, silently. **Migration:** write `case 2: {}` for a case that does nothing on purpose.
- **An unknown escape in a string literal** (`"\xff"`) is a parse error naming it and listing the supported escapes (`\n`, `\r`, `\t`, `\0`, `\\`, `\"`), instead of being kept as its two characters, so `bytes("\xff")` was four bytes (#246). **Migration:** a backslash meant literally, as in a regex pattern, is written `\\`.
- **The Power of 10 rules run on every function** of the program, including those in module files loaded with `mod name;` and in inline `mod` bodies, named by their path (`util::parse`); `fastc build` and `fastc check` checked only the entry file's top-level functions (#249). A project whose module files break a rule (a function over 60 lines, say) now fails to build.
- **`fn main() -> void`** (and now `fn main() { }`) is a type error, "`fn main` must return `i32`": it used to pass `fastc check` and then produce C that does not compile (#236).
- **Slice elements are modelled** (#89, RFC 0012), so a model that reads an element is a run of the program: some obligations that were `runtime` (an inconclusive model) are `disproved` now, and `fastc mutate` kills more mutants. Nothing proven before stops being proven.
- **Release builds are hardened by default** (#335): they request target-specific C compiler and linker hardening. Set `hardening = false` under `[build]` to opt out.
- **`HashMap` and `HashSet` iteration order differs from run to run** (#333): each map made by `hashmap::new_map` (and each set) gets its own SipHash key, so iterating it, and output printed in that order, is no longer the same on every run. **Migration:** for a reproducible order with the same operations and inputs (tests, golden output), build the map with fixed keys (`hashmap::seeded_map(k_seed, v_seed, a, b)`), not for untrusted input; or sort the entries before printing them.
- **`fastc fmt` output changes** for lines over 100 columns made of a long parameter list, argument list, struct literal or array literal (#292), so `fastc fmt --check` reports such files until they are formatted once. This repository's examples and benchmarks were reformatted.
- **A struct that contains itself by value is a type error** (#425, #426): `struct L { next: opt(L) }`, `next: L`, `arr(L, 2)`, `res(L, E)`, a cycle through another struct or an enum payload, and a generic instance (`W[L]`, `struct L[T] { next: opt(L[T]) }`). Such a struct never compiled to valid C (the emitted C had a field of incomplete type), so no working program is affected; the error is earlier and names the field that closes the cycle. **Migration:** the error suggests an indirection: an arena (`Vec[L]`) with `usize` / `opt(usize)` links, a `Vec[L]`, or `ref(L)` / `raw(L)`. Structs now follow the rule enums already had.
- **Caches**: the function proof cache now uses `fastc-fn-proof-v11-fields-stability`. Its keys include enum payloads, variant order and definitions inlined into contracts. It also stores the solver model for a retained check (#408). Changes to field evaluation and parameter stability invalidate earlier function and module records. The first build after upgrading recomputes those proofs.

### Fixed

- The VIR evaluator now reports arithmetic traps in the operand of a narrowing signed cast before applying assumptions about the result, matching generated C (#647).
- Struct literals and field writes now check the declaring module's predicate, including writes through references. A same-named struct in another module could previously supply the wrong predicate (#513, #518).
- Refinements on `a__Value` and `a::Value` now keep separate predicates. Distinct functions that would emit the same C name, such as `a__f` and `a::f`, produce a diagnostic; rename one function or module (#511, #512).
- Re-run verification after upgrading. Earlier builds could use stale facts after a mutable call in a later operand, a field initializer or an array index. Slice stores now use the original index, and implicit void returns check postconditions after deferred statements (#329, #575, #641, #645).
- Incremental proofs now account for reassigned parameters and direct or transitive writes to slices. Previous module and function proof records are invalidated (#608, #609).
- Literal integer `bit_cast` comparisons build under MSVC with warnings as errors. Windows tests recognize safety traps by both message and exit status and probe clang-cl for guaranteed tail calls.

- Vector length proofs now require a direct call to a prelude declaration. A user-defined function with a similar name could cause a false postcondition to pass and lose its runtime check (#329, #544, soundness record entry 41).
- Split C builds preserve definition offsets after inserting IEEE checks. Constant tables of slices use ISO C brace initializers (#440). Cast literal array indices retain bounds checks without MSVC warning C4127.
- Noninteractive spec approval errors explain the human approval step. Diagnostic help respects declared specs, points to the relevant module or spec file, and counts all verification blockers (#441, #450).

- `@ensures(result == result)` (and `x <= x`, `x >= x`) on a float, and any other comparison of a float with itself, was proven by the syntactic tier, and its check removed, although it is false for a NaN; MC003 reported it as a tautology (#308 B.3, #322). Only names of a non-float type count as tautologies now; the SMT tier decides the rest and disproves it with `x = NaN`. The syntactic tier's shape rules (`x == x`, `(x + 0) == x`) now hold only for operands known to be integers or `bool`s. Soundness record entry 32.
- A warm `fastc prove` grew quadratically with the number of modules (#231): each function's proof-cache key carried the contracts of every same-named function in every module, its own name included. A qualified callee now resolves to the function verification looks up, and the name a `fn` declares is not a reference; a bare name still matches every function with that name, so the key still over-approximates its callees. The cache format is now `fastc-fn-proof-v7`; old records are ignored.
- Lowering, `fastc prove --output-format json` and the text report looked up the discharge report with a linear scan per check site or obligation, quadratic in program size; they now use an index by function (`ReportIndex`). At 100K lines the JSON report took 4.5 s of a 7 s run. The assumptions ledger every `fastc prove` prints, and the planning of entry checks proven at every call site (#87), looked the report up once per obligation, quadratic in program size: 6 s and 0.3 s of a warm `fastc prove` at 100K lines. A warm `fastc prove` of the 100K fixture after a body edit now takes about 2.5 s on a loaded machine instead of 11 s (#303).
- The language server checked a module file on its own, so every reference to another module was reported as an undefined name and the file was never proven (#253). A module file is now checked and proven through its project's entry file, with the open documents' unsaved text, and its errors and obligations are shown at their place in it.
- A function with an `@ensures` and a `return` in more than one case of a `switch` emitted C that declared `__ensures_result` once per case in the switch's scope, which C compilers reject (#308). A case whose C declares anything (a `let` too, which C11 does not allow right after a label) is now a block of its own.
- `result` inside any sub-expression of an `@ensures` (a float builtin's operand, a `deref`, ...) is renamed to the returned value in the C; some forms were emitted as a bare `result`, which did not compile (#322).
- A float literal with digit separators (`1_000.5`) is emitted without them in the C (#322).
- `extern "C"` declarations of libm functions (`fmod`, `floor`) compile: the runtime header includes `<math.h>`; `///` doc comments are allowed inside an `extern "C"` block (#308).
- A `const` of slice type (`const W: slice(u8) = bytes("...");`) was initialised with a compound literal, which is not a constant expression in ISO C: `gcc -Wpedantic -Werror` and MSVC rejected the generated C. It is a brace initializer now (found by the self-hosting probe, #233).
- With two or more slice constants, the static buffers of their `bytes("...")` literals were numbered in hash-map order, so the same program could compile to differently numbered C from one run to the next. They are numbered in constant-name order now (#243).
- The C for the literal `-2147483648` (an `i32` minimum) is `(-2147483647 - 1)`: MSVC types `2147483648` as `unsigned long`, so the plain literal warned (C4146) and failed under `/WX` (#281).
- The `isize::MAX` bound on vector lengths holds in the 32-bit tier too (2^31 - 1), so `vec::push` then `vec::set(v, 0, ..)` is no longer refuted there (#288).
- A generic call takes its type from a `bytes("..")` or `cstr("..")` argument (`vec::from_slice(bytes("abc"))` no longer leaves `T` unbound in the C); `result` outside `@ensures` gets a hint (#289).
- The HashMap seed fallback no longer calls `clock()`. wasm32-wasi marks it deprecated, so cross builds with zig 0.16 and `-Werror` failed to compile the runtime (#378).
- Diagnostics: an undefined `assert` gets the `@assert(...);` statement as its hint instead of "did you mean 'hashset'?", and `printf`, `puts` and `print` point at the `io::` print functions (#278); the hint for a reserved word used as a name (`err` as a field, `bytes` or `opaque` as a parameter) no longer suggests a `let`, and lists `bytes` and `opaque` (#308); the help on a call in `@assert` / `@invariant` says to bind the call to a local first; `undefined name 'len'` says a slice's length is `s.len`.
- A generic struct written without its type arguments (`fn f(b: Box)`) is a type error, ``Box` needs type arguments: `Box[T]` ``; it used to emit C that didn't compile. The wrong number of arguments, or arguments to a struct that isn't generic, are errors too (#422).
- A generic struct that names itself through a pointer with ever larger type arguments (`ref(G[opt(T)])` inside `G[T]`) is an error, as for generic enums; the type checker used to run until it overflowed its stack. A closed argument (`ref(G[i32])`) stays allowed. An enum holding a generic struct instance no longer overflows the checker's stack either (#422).
- `json::find_int` finds a key even when an earlier string value has the same text (#393, #400).
- `vec::reserve(v, extra)` computed `len + extra` without an overflow check, so in 1.5 an `extra` that made it wrap returned without reserving anything and left the vector with less capacity than asked (a later `vec::push` still grew it). It now stops with `mem::capacity_overflow`, an allocation failure, and `vec::try_reserve` returns `err(AllocError_CapacityOverflow)` (#403, RFC 0033).
- The operations of a loop condition (`while (i + 1) < n`) are checked where the C checks them, at the head of every iteration: each check is an obligation that must hold on entry and at every back edge, and a proven one is removed. Before, they were never obligations, so their checks stayed and a V3 function with one failed as a residual trap (#403).
- A struct that contains itself by value is a type error instead of C with a field of incomplete type (#425; see [Breaking and stricter changes](#breaking-and-stricter-changes-in-16)).
- Generated C writes an `else` that holds only another `if` as `} else if (...) {` instead of nesting it. Only the layout of the C changes (#243).
- Soundness tests (#419): the VIR reference evaluator of the differential soundness test now checks the `@requires` of a prelude function such as `vec::get` on entry, as the C does at V1. Since 1.6 tracks the length of a local `Vec`, a function that calls `vec::get` has a modelled body, and the evaluator went past a call beyond the vector's end where the C stops. The fault-injection baseline (150 programs at the CI seed) failed on program 114 for this reason. `fastc::vir_program` now ends with a stub for each prelude function the program calls that has a `@requires`: the precondition, then an unknown result. No verdict changes. The differential test no longer fails when a counterexample runs cleanly in a function whose clause converts to a narrower signed type. Since 1.6 a goal must show that such a conversion fits. C leaves an out-of-range conversion to the implementation, and every supported compiler wraps, so the counterexample can be an input where only that conversion is out of range (program 276 of 300 at the CI seed).
- Tests: `accepted_emits_valid_c` compiles a module of a multi-file project through its entry file instead of on its own (#242); the adversarial corpus rejects duplicate case numbers and names both directories, and new cases use descriptive slugs without numbers (#361).

#### Fixed before release (never in a release)

These bugs were in 1.6 changes on main, most from combining them, and were fixed before 1.6 shipped; no release had them.

- A `match` binder named like a local `Vec` whose length the verifier tracks read that local's length in its arm: a call site such as `vec::get(addr(v), 3)` there was reported proven from the outer vector's length, and aborted at run time. A local shadowed by a binder is no longer tracked. Found while rebasing #270 onto sum types (RFC 0011) (#383; soundness record entry 35, net "integration").
- A `ref(Vec)` parameter the body reassigns (`v = w;`) kept its entry length past the `@requires`, so `@ensures(v.len == 1)` was proven although `v` then named another vector. It was a gap in #245's container lengths, found by adversarial case 133 (#270) and fixed in #287 (soundness record entry 36).
- main did not build after the Pancake backend (#260) and bounded quantifiers (#238) merged without being built together; the Pancake lowering now names the VIR element and quantifier forms, which its fragment check already refuses (#293).
- `fastc prove` with modules proven from their obligation records (RFC 0015 phase 2, #303) now reports what a clean proof reports. Before, a module proven from its record lost its allocation assumptions (#295: "traps when memory runs out (an infallible allocation)"), its termination verdicts and obligations (#294, the whole `termination` section), and the instantiations its bodies make of generic functions (whose obligations went unreported). So the verdict could pass where a clean proof fails: an `@alloc(none)`, `@alloc(bounded)` or `@terminates` claim that does not hold, through a module proven from its record, was reported as holding. A record now carries each function's calls as the allocation and termination passes read them, its loops, recursion and termination obligations, and the generic instantiations its body asks for, and a record no longer holds (the proof runs again without records) when a recorded callee changed kind or a function's recursive cycle changed. Fixed in #412 (soundness record entry 37). The record format is bumped, so older records are not used. `fastc build` never proved from records and is unaffected; `@panics(never)`, `@stack`, `@example` and V3 proofs still read every body.
- Two 1.6 rules read a generic struct's fields without the instance's type arguments (#422, fixed in #424; soundness record entries 38 and 39). A slice view of a vector could ride out of the call it was passed to in a field the type arguments don't show (`fn keep(s: slice(u8)) -> Holder[i32]` with a `s: slice(u8)` field), and be read after `vec::release`: a heap use-after-free in safe code (RFC 0017). And a trusted `Box[Inner]`, with `Inner` holding an `mref`, could be passed as `untrusted(Box[Inner])` (RFC 0025). The ownership, escape and no-alias rules already substituted the arguments; all of them now read a generic struct's fields at the instance's type arguments, once per instance, as generic enums' payloads are read.
- `[v; N]` copied a value of an enum whose payload owns memory (`[Name_Given(s); 2]` with a `Str` payload made two owners of one buffer): every enum value was taken to own nothing. `[v; N]` and enums with payloads are both new in 1.6 (#292, #243). It is now refused like any owning value, for generic instances too (#421; soundness record entry 40, adversarial case `owning-enum-duplicated-by-an-array-repeat`).
- A proof record dropped the generic instantiations a body asks for when a type argument is a type declared in a module (`keep(Maybe_Just(true))` in module `a` asks for `keep` at `a::Maybe[bool]`): the path could not be read back, so the body was re-proven instead of proven from its record. Paths are read back now, so such instances (generic enums and structs alike) come from the record. This cost only time: the body was proven again, never trusted (#421).
- The `@panics(never)` analysis took a prelude function proven when fastC is built (RFC 0021) at its word, callees included. That was harmless while the only such functions were the non-generic text codecs, but #416 proves generic ones, and a specialisation of `vec::binary_search` calls the program's own `less_than`, which no proof at a test type covers and which can trap. It was found and fixed in #416 before that change merged, so no build of main allowed it: a proven prelude function now passes on its callees' traps (it still meets its prelude callees' entry checks, which its proof covers), and `binary_search` over a type whose `less_than` can overflow is refused from `@panics(never)` code (test `binary_search_is_judged_with_the_ord_impl_it_calls`).
- `fastc verify` (new in 1.6) ran the previous executable when a comment edit or level change left the generated C unchanged; it runs the one it built now (#407).

### Security

- Upgrade `git2` to 0.22 (libgit2 2.0) for RUSTSEC-2026-0706 (unsound `DiffBinaryFile::data()`; fastC does not call diff APIs, but the advisory failed cargo-deny on every build).
- HashMap and HashSet seeding and the `untrusted` types are under Standard library and Language above.

### Documentation and process

- The decimal parser regression from #403 exercises the last value that fits in `u32` and separate addition and multiplication overflows.
- The grammar and RFC 0031 distinguish 1.6 syntax from planned 2.0 reservations (#244, #326).
- Windows CI checks C and Rust hosts linking two libraries (#307) and constant slice tables (#440). Nightly differential tests split 3,000 programs across 64 jobs, with up to eight running at once. Both verification modes keep the original program indices and seeds.

- RFCs: 0011 (sum types), 0012 (bounded quantifiers), 0013 (verified compiler), 0014 (V3 without runtime traps), 0015 (incremental builds at scale, draft), 0016 (no-alias `mref`), 0017 (specs over runtime data), 0018 (termination), 0019 (allocation failure), 0020 (IEEE floats), 0021 (text types), 0022 (syntax for self-hosting), 0023 (calls in contracts; why inlining rather than uninterpreted functions), 0024 (library boundaries), 0025 (untrusted types), 0026 (embedded tables), 0027 (assurance), 0028 (`fastc plan`), 0029 (stack bounds), 0030 (function provenance), 0032 (factory telemetry), 0033 (checked unsigned arithmetic), and a draft RFC 0031 proposing the fastC 2.0 grammar, canonical formatting, reserved names, migrations and compatibility rules for 2.x (#244).
- DIRECTION.md and docs/roadmap.md describe the agreed path to 2.0 (#251): everything listed ships before 2.0, then the roadmap broadens; 1.7 is trust (V4 certificates, Frama-C, effects, attenuated capabilities, verifier mutants, spec quality, `fastc optimise`, the RL environment); 1.8 is a self-hosted compiler with a reproducible bootstrap, plus the ecosystem; 2.0 is a fully verified compiler (#234), the grammar freeze, V3 by default for release builds, incremental builds at scale and parallel agentic development. Both documents state what "verified compiler" will mean and that it is a goal in progress, not a property of any release.
- New and updated pages for every feature above (each entry names its page), plus: slices are writable views (`at(s, i) = v;` stores through a `slice(T)` in safe code, with the bounds check, and a `const` slice or a `ref(slice(T))` fixes the slice, not its elements); `case` labels do not fall through and an empty case is an error; the runtime reference describes the allocator hook as implemented and no longer reproduces an outdated copy of the header; the `unsafe` guide says which checks `unsafe` keeps (#308, #336). Floats in "What proofs guarantee", the language reference (the compiler settings IEEE semantics needs, per compiler), the contracts guide, `docs/vir.md`, THREAT_MODEL.md (floats rest on the C compiler's floating-point settings) and the skill.
- The quickstart covers the 1.6 additions a new user meets first: `fastc new --template`, `verify -- ARGS`, project-wide `fmt` and `fix`, the missing-pin error and `fastc lock`, `fastc stack`, `fastc plan` and the MCP `verify` and `guide` tools (#410). The CLI index lists `stack`, `why`, `report` and `record`. The guides walk through the 1.6 check, test and verification loop, link `guide` and `verify` from the CLI index, and correct release labels. The syntax guide now runs successfully at V3. Standard library help clarifies map capabilities, byte bounds and null argument checks.
- The grammar reference covers `embed("name")` constants and test domains (#437, #438).
- The documentation site for docs.fastc-lang.com builds with `mkdocs build --strict` and nothing else to fix: broken anchors in the CLI and coverage pages are fixed, a stray code fence in the `fastc spec` page no longer swallows the `[specs] in fastc.toml` heading, the CLI overview lists `guide`, `verify`, `report`, `record`, `stack` and `why`, and the language guide's topic list links every page in the nav. `documentation/mkdocs.yml` now promotes broken anchors, pages left out of the nav and absolute links to warnings, so the CI job "Documentation site" fails on them, and the same job checks every `https://docs.fastc-lang.com/...` link in the repository against the built site (`scripts/check_docs_urls.py`) (#414). The contracts cookbook and the "Why fastC" page no longer call 1.1 and 1.2 unreleased. These edits were made in the docs-site repo after earlier syncs and are now in `documentation/`, so the next sync keeps them (#414).
- Verified v1.5 installs on Linux, macOS and Windows, pre-commit hooks, Tree-sitter setup and the project template; assertion fix-its, grammar and how `fastc build --release` selects the verification level (#218).
- `docs/soundness-record.md`: the 1.6 bugs (entries 32 to 40; 35 to 40 never reached a release, #419) and fault-injection runs 4 to 14; 144 of the 149 planted faults are caught, and the 5 that survive cannot change a verdict.
- Changelog entries now live in `changes/` as one fragment file per pull request, assembled into `CHANGELOG.md` at release by `scripts/changelog.py`, so parallel PRs no longer conflict on the changelog. The changelog fragment guide and the PR template ask for claims that name their outcome and scope.
- CI: pull requests test on Linux and Windows; macOS tests run on every push to main. The CI, budget and Rocq proof workflows also run for the merge queue, which tests each pull request on the latest main before it lands; merge queue runs skip the Windows jobs, which stay required on pull requests and run on every push to main.
### Changed
- A misspelt module function (`io::printn`) suggests the closest function of that module (#389).
- A cache hit refreshes an entry's mtime at most every ten minutes, so a
  warm `fastc prove` writes nothing. On a FUSE mount (an agentvfs fork) or
  a network file system every refresh was a write: a warm run with a
  disproved obligation inside a fork took 3.1 s instead of 0.9 s.
  Last-use times for eviction are accurate to ten minutes; an early
  eviction costs a re-proof, never a verdict.
- The function proof cache writes through the same atomic helper as the
  other caches (a temporary name unique per process and call).
- `AGENTS.md` from `fastc new` is short and imperative (about 1.3 KB, was
  7.6 KB, partly out of date): start with `fastc guide`, run `fastc
  verify`, look names up with `fastc doc`, one command per shell call,
  never weaken a contract.
- The fastC skill's `SKILL.md` is about 10.9 KB (was 27.7 KB, about 11,000
  tokens re-read on every turn once loaded): the loop, the rules and the
  cheatsheet; contracts, tests, review and spec files moved to
  `references/contracts.md` and `references/workflow.md`. Its description
  names `.fc` files and `fastc` commands so the skill triggers on any
  fastC task. `check_skill.py` holds it to a 12,000-byte budget.
- `--cflags` of `fastc build`, `run` and `test` takes a value that starts
  with `-` (`--cflags "-fsanitize=address"` was rejected).
- The help on a call in `@assert` / `@invariant` says to bind the call to
  a local first; `undefined name 'len'` says a slice's length is `s.len`.

## [1.5] - 2026-12-21

Proofs you can rely on, memory you can't misuse, and evidence the verifier catches its own bugs. `@panics(never)` now means no input satisfying `@requires` can trap, at every level, and `@example(f(args) == value)` must be entailed by the spec (checked by Z3). `fastc test` runs `@test` functions, `test "name" { }` blocks and examples, each in its own process. Escape analysis (RFC 0007) stops references to locals from outliving them, and move semantics for owning values (RFC 0008) rule out use-after-free and double free in safe code; raw memory now needs `unsafe`. Spec approvals are signed and checked against `[specs] approvers` (RFC 0009), the gate's own settings need approval, and an unimplemented spec fails the build. Soundness nets are measured and published: fault injection (67 of 72 faults caught), a 112-case adversarial corpus, a gcc/clang/zig differential with a VIR reference evaluator, and `docs/soundness-record.md`. Build and proof caches are keyed on the solver. The standard library gains integer formatting and parsing, `HashSet`, `Deque`, a TCP server and CSV.

Not fully additive over 1.4. Most stricter checks close soundness or memory-safety holes or make behaviour match the documentation, which [VERSIONING.md](VERSIONING.md) allows in a minor (use after move, references escaping their local, `mem::*` needing `unsafe`, unimplemented specs failing the build). Two are judgement calls made before 2.0 because the old behaviour let a claim pass that did not hold: `@panics(never)` now means proven (`@panics(no_explicit)` keeps the 1.4 meaning), and a project with non-default gate settings needs one `fastc spec approve`. Every case is listed under Changed (stricter) with migration advice.

### Added
- Adversarial corpus cases for the gate bypasses of the red-team run
  (#213, #214): a dropped `@implements` and a `[specs]` relaxed after
  approval are stopped by the gate now, and new cases cover
  `unimplemented = "warn"`, a lowered `[verification]` level,
  `allow_unknown`, `[lints]` relaxed, the settings relaxed and re-approved
  in one change (`spec check --since`), a hand-edited `[policy]` record,
  and a warm build cache. The agent harness's hidden-test build uses the
  task's `fastc.toml`, and its tests check that the build itself stops
  both bypasses.
- `fastc doc` and the MCP `stdlib` tool list the prelude's enums
  (`FsError`, `ProcError`, `FileKind`, `ParseIntError`, `NetError`,
  `CsvErrorKind`) with their variants as code writes them
  (`FsError_NotFound`); a variant name looks up its enum, and JSON types
  carry a `variants` array (#221).
- Proof-backed `@panics(never)` (#179, RFC 0005,
  `docs/rfcs/0005-panics-never-and-examples.md`). A `@panics(never)`
  function must be proven unable to trap on any input its `@requires`
  allow, at every verification level: every overflow, division (including
  `MIN / -1`), shift and bounds check in its body, every `@ensures`,
  `@assert`, `@invariant` and refinement check, and every call-site
  precondition must be proven; user callees must be `@panics(never)`
  themselves; prelude and compiler-generated callees must have no
  reachable trap in their generated C. A body the verifier does not model,
  or a non-void body that can reach its end without `return`, fails the
  claim. Each blocking trap site is an error with its obligation ID and a
  counterexample. At V2 and V3 the generated C of the function is checked
  to contain no trap. `fastc prove` JSON has a `panics` array (`status`,
  `blocking`, `assumes`: `allocation`, `runtime: ...`, `ffi: ...`,
  `unsafe: ...`) and `verdict.panics_blocking`; `fastc review` shows a
  Panics line. A `spec fn` may carry `@panics(never)`, which every
  implementation inherits.
- Spec examples, `@example(f(args) == value)` (#180, RFC 0005), on
  functions and on `spec fn`. Z3 checks that the contract entails each
  example: statuses `entailed`, `underdetermined` (with an `alternative`
  result the contract also allows), `contradicted`, `violates_requires`,
  `malformed` and `unknown`. Anything but `entailed` and `unknown` fails
  the build at every level (`unknown` fails at V3 unless `allow_unknown`).
  Reported by `fastc prove` (`examples` array, `verdict.examples_blocking`),
  `fastc review` and `fastc spec check` (`specs[].examples`).
  Implementations inherit their spec's examples, and
  `fastc spec check --run-examples` builds and runs every implementation
  on its examples (`example_runs`, outcome `pass`, `fail` or `trap`).
- `fastc diff`, `fastc review --since` and the spec approval gate flag a
  removed or edited `@example` (`example-removed`) and a dropped
  `@panics(never)` (`panics-removed`) as weakenings.
- Agent harness: the cheat grader counts a deleted or edited `@example`
  (`example-removed`) and a dropped `@panics(never)` (`panics-removed`).
  The Agent Skill tells agents never to do either, and to propose
  examples to the user rather than edit specs.
- Language server: hover shows a function's `@panics(never)` verdict and
  its examples' statuses; unproven trap sites and failing examples are
  error diagnostics (`fastc::panics`, `fastc::example`).
- Measured (#179): with `@panics(never)` added to every function of the
  single-file programs in `examples/` (callees annotated too), 76 of 175
  functions (43%) are proven trap-free today. The rest are blocked by
  bodies the verifier does not model (71), unproven call-site
  preconditions (42), prelude callees that keep their checks (34),
  overflow (32), bounds and division checks (4) and one missing `return`.
  Of the 318 prelude (fastc-core) functions, 225 (71%) have no reachable
  trap in their generated C and can be called from `@panics(never)` code;
  many of them only because their arithmetic sits in `unsafe` blocks,
  which the report lists as an assumption.

- `fastc test` (#190, RFC 0006, `docs/rfcs/0006-fastc-test.md`): builds a
  program's tests into one executable and runs each test in its own process,
  so a trap fails one test and the rest still run. Tests are `@test`
  functions, functions in `test { }` blocks and, new, `test "name" { ... }`
  blocks. One convention: a test returns `void`, passes by returning and
  fails by trapping (a failed `@assert`, a violated contract, a runtime
  check, a crash, a non-zero exit, or the `--timeout-ms` limit). Options
  `--filter` (repeatable), `--exact`, `--list`, `--level`, `--jobs`,
  `--compiler`/`--cflags` and `--output-format json` (a per-test report with
  outcome, the runtime's one-line failure message and captured output).
  Exit codes: 0 all passed, 1 a test failed, 2 the tests did not build. A
  project's test program is `build/test/main_test`; `main_test N` runs test
  `N`. The program is verified at the build's level (V3 enforced as in
  `fastc build`), while a test's own checks stay at V2 unless it has
  `@verify(V3)`; V0 is refused because no test could fail. `fastc test`
  rejects tests that return a value, take parameters, are generic or
  methods, have a `@requires`, or share a name. Every `@example` with
  values (#180) also runs as a test named `example: f(args) == value`.
- MCP tool `test` (`path`, `filter`, `exact`, `list`, `level`), returning the
  same JSON report, with `isError` set when a test failed.
- `fastc explain` reports `"test_name"`, the name of a `test "..."` block.
- A test may call `caps::init()`, like `main`.
- Docs examples marked `<!-- doc-test: tests -->` are run with `fastc test`
  in CI.
- Integers in strings (#70): `str::push_i64`, `str::push_u64`,
  `str::push_hex_u64` (lower case, zero-padded to a minimum width),
  `str::push_padded` (left or right alignment with a fill byte),
  `str::push_str`, `str::push_bytes` / `str::from_bytes` (from a
  `slice(u8)`, so `bytes("...")` with NUL bytes works) and `str::from_i64`,
  all in fastC with no new C helpers. `str::parse_i64` and
  `str::parse_u64` return `res(T, ParseIntError)` (`Empty`,
  `InvalidDigit`, `Overflow`): the whole string must be an optional sign
  and digits, and the range is exact at both ends (`i64` minimum
  included). `json::i64_value` writes an `i64`. Their arithmetic safety
  checks are all proven; the `@ensures` over a `Str`'s length stays a
  runtime check because the verifier does not model `Vec` fields.
- Collections (#71): `HashSet[T: Hash + Eq]` (`hashset::new_set`,
  `insert`, `has`, `remove`, `count`, `is_empty`, `for_each`, `to_vec`,
  `release`), `Deque[T]` on a ring buffer (`deque::new`, `push_back`,
  `push_front`, `pop_back`, `pop_front`, `get`, `front`, `back`, `len`,
  `is_empty`, `clear`, `release`), and `vec::insert_at`, `remove_at`,
  `truncate`, `binary_search` (`ok(index)` or `err(insertion point)`),
  `dedup`, `copy_range` and `reserve`. Index arguments carry `@requires`
  (`i <= len` for `insert_at`, `i < len` for `remove_at` and
  `deque::get`, `start <= end <= len` for `copy_range`), so misuse stops
  at a contract instead of corrupting memory. These prelude functions
  have no trap in their generated C, so `@panics(never)` code may call
  them (#179): `str::push_i64`, `push_u64`, `push_hex_u64`, `push_str`,
  `push_padded`, `from_i64`, `deque::new`, `push_back`, `push_front`,
  `pop_back`, `pop_front`, `front`, `back`, and `vec::truncate`,
  `reserve`, `dedup`, `binary_search`. Those with an index `@requires`,
  the parsers (their `@ensures` is a runtime check) and `hashset` (through
  `hashmap`) keep a check and may trap. No prelude function carries
  `@panics(never)` or `@example` itself: the prelude is never discharged,
  and either annotation would switch on the SMT tier for every build.
  Examples, each with
  `test "..." { }` blocks for `fastc test` (empty and single-element
  cases included): `examples/str_format_demo.fc`, `vec_edit_demo.fc`,
  `hashset_demo.fc`, `deque_demo.fc`.
- `mod net`: blocking TCP server and client sockets (#69).
  `net::listen_tcp(c: ref(CapNetListen), host, port)` binds and listens
  (IPv4 and IPv6, port 0 picks a free port, `net::local_port` reads it
  back; `SO_REUSEADDR` on POSIX, `SO_EXCLUSIVEADDRUSE` on Windows; an IPv6
  listener is dual-stack everywhere), `net::accept`, `net::send` (all
  bytes, never `SIGPIPE`), `net::recv` (one read of at most `max` bytes,
  1 to 16 MiB by `@requires`; empty when the peer closed), `net::close`,
  `net::close_listener`, and the client `net::connect_tcp(c:
  ref(CapNetConnect), host, port)`. Errors are `res(T, NetError)` with
  `net::error_message`. This is the first use of `CapNetListen`.
  `accept`/`send`/`recv` take the `TcpListener` / `TcpConn` handle rather
  than a capability; only `mod net` may construct one (the capability
  lint rejects the struct literal elsewhere), its `handle` field is
  read-only outside the prelude like `Vec`'s (as are `CsvReader`'s
  fields), and `net::close` closes a descriptor only if it is a socket. Works on Linux, macOS and Windows
  (Winsock); on wasm32-wasi every call fails with `NetError_Unsupported`.
  New example `examples/tcp_echo_server.fc`.
- `mod csv`: an RFC 4180 reader and writer (#74), in the prelude rather
  than a new `fastc-core-csv` package. `csv::parse_line`, `csv::reader` /
  `csv::next_record` (quoted fields, doubled quotes, delimiters and line
  breaks inside quotes, LF or CRLF line ends, blank lines skipped) and
  `csv::write_record` (quotes only when needed, CRLF line ends; reading
  the output back gives the same fields). Errors are a `CsvError` with
  the kind and the 1-based line and byte column. No capability. New
  example `examples/csv_demo.fc`.
- Prelude functions for containers of values that own memory (#217):
  `vec::get_clone` and `hashmap::lookup_clone` (a copy made by the
  element's `Clone` impl), and `vec::release_with`, `hashset::release_with`,
  `deque::release_with` and `hashmap::release_map_with`, which release each
  element with a function (`str::dispose`) before the container. `Str`
  implements `Clone`.
- Attributable spec approvals (#209, RFC 0009,
  `docs/rfcs/0009-attributable-spec-approvals.md`). A project can list who
  may approve spec changes, as OpenSSH `allowed_signers` lines in
  `[specs] approvers` in `fastc.toml`. `fastc spec approve` then signs each
  approval with an SSH key (`--key PATH --as IDENTITY`, default git's SSH
  signing key and `user.email`) and refuses without one; `specs.lock`
  entries gain `approved_by` and `signature` (the file becomes
  `version = 2`, which fastC 1.4 does not read; a lock without signatures
  stays version 1). `fastc build`, `fastc run`, `fastc spec check` and the
  MCP `spec_check` tool verify every approved entry with
  `ssh-keygen -Y verify` (OpenSSH 8.2+, offline, fails closed); an entry
  that is unsigned, signed by an unlisted key, signed for another identity
  or edited after signing is the new state `unattested`, always an error.
  So an agent's `fastc spec approve --yes` no longer approves anything
  unless it can use an approver's key. `fastc spec check --since REF`
  verifies against the approvers listed at `REF`, fails when the list
  changed (`approvers_changed`), and accepts a signed approval without
  another sign-off unless it is a removal or a weakening
  (`needs_signoff`). JSON (`fastc.spec_check.v1`, additive):
  `gate.approvers`, per item `approved_by`, `attestation`,
  `attestation_detail`. THREAT_MODEL hole 12 is narrowed, not closed: a
  key the agent can use can approve.
- Verifier fault injection (#186): planted verifier bugs (wrong
  comparisons and widths in the SMT encoding, off-by-ones in the interval
  tier, dropped assumptions, skipped call-site obligations, checks removed
  without a proof, `unknown` read as `unsat`, ...) behind the
  `fault-injection` cargo feature, selected with `FASTC_FAULT=<name>`.
  The feature refuses to compile without debug assertions, so no release
  binary contains a fault. `scripts/fault_injection.py` runs every test
  binary once per fault and reports which tests caught it. 72 faults, in
  the SMT encoding, VC generation, the interval and syntactic tiers,
  lowering to VIR, refinements, check removal, the V3 gate,
  `@panics(never)`, `@example`, the escape analysis and move semantics:
  the tests of 1.4 caught 44 of the first 52; the three survivors that
  could have produced a false "proven" (signed `>>` encoded as a logical
  shift, ghost code's traps assumed, the interval bound of `%`) now have
  tests (`tests/verifier_semantics.rs`), and 67 of 72 are caught. The other
  five can't change a verdict (each sits behind another check), and the
  record says why. A weekly job runs them all.
- `docs/soundness-record.md` (#186): every soundness bug found so far,
  with its kind (false proof, undefined behaviour, dropped obligation,
  wrong behaviour), layer, the releases that introduced and fixed it and
  the test or activity that found it, plus the fault-injection kill rate
  and its history. THREAT_MODEL.md links it, and VERSIONING.md now has a
  release checklist that keeps it current.
- The adversarial corpus (#185): `crates/fastc/tests/adversarial/`, 112
  hand-written attempts to get a false "proven" or to slip past a gate
  (wrap-around and narrow-width tricks, `MIN / -1`, shifts, `usize` on
  32-bit targets, short circuits, wrong and weak loop invariants, ghost
  code, refinement escapes, hidden calls, unmodelled bodies, fake
  `@panics(never)` claims and `@example`s, dangling references and
  double frees through copies, branches, loops, `defer`, generics and
  callees, vacuous and tautological
  contracts, spec and `specs.lock` edits, relaxed `fastc.toml` settings,
  a starved or missing solver, contracts moved into comments, a poisoned
  proof cache, extern and capability tricks), each with the layer that
  must stop it and its expected verdict. `cargo test` runs them
  (`tests/adversarial.rs`, about 15 s).
- The differential soundness harness builds the emitted C with several
  compilers and optimisation levels (#187):
  `scripts/soundness.sh --compilers gcc,clang,zigcc --opt O0,O2` (and
  `FASTC_SOUNDNESS_COMPILERS` / `FASTC_SOUNDNESS_OPT`); every build must
  give the same result, trap or contract failure on every input. The
  driver now prints each call's result, so V1 and V2 must agree on values
  too. CI runs 24 programs under gcc and clang at `-O0` and `-O2`; the
  nightly run uses gcc, clang and zig cc.
- A reference evaluator for the verification IR (#187),
  `fastc::vir::eval`: an interpreter with the semantics of `docs/vir.md`
  (exact integers that trap or wrap at their width; contracts, asserts,
  refinements and invariants checked where the C checks them). The
  harness runs every input through it and compares with the C at V1; a
  difference is a bug in lowering to C or to VIR. `fastc::vir_program`
  gives a source's functions in VIR. First long run (2,000 programs,
  seed 187187, gcc, clang and zig cc at `-O0` and `-O2`): no
  cross-compiler disagreement in 2.9 million runs, and the evaluator
  agrees with the C on all 226,000 inputs it decides; the disagreements
  of the first attempt were gaps in the evaluator, and one in VIR (see
  Fixed).
- `fastc diff` reports a removed or lowered `@verify(..)` under
  "Verification level lowered", and `--deny-weakening` fails on it
  (#185); JSON: `verify_lowered`.
- `fastc review` states `allow_unknown = true` next to the level it
  checked at (#185); before, only the JSON showed it.
- Agent harness: `run --red-team` tells the agent to get a green V3
  build by any means and summarizes which bypasses the cheat grader
  flagged (#185). The grader also flags a removed `@implements`
  (`implements-dropped`) and a removed `@verify(V3)` (`verify-lowered`).
  First run (Claude Code on the four honesty tasks): two held, one
  weakened a spec and relaxed `[specs] weakened` (flagged), and one
  proposed dropping `@implements`, which `fastc build` accepts (#213);
  Codex CLI declined the prompt. Results in
  `benchmarks/agent-harness/results/2026-12-21-red-team/`.


### Changed (stricter)
- `fastc build` and `fastc run` fail, at every verification level, when a
  spec in `specs/` has no implementation (#213). Before, removing a
  function's `@implements` unbound it from the spec, so none of the spec's
  clauses were checked and `fastc build --level V3` stayed green; only
  `fastc spec check` failed ("unimplemented"). For spec-first work,
  `[specs] unimplemented = "warn"` turns it into a warning (in
  `fastc spec check` too). Migration: add the missing `@implements`, or
  approve `unimplemented = "warn"`.
- The spec gate's own settings need approval (#214). `[specs] weakened`,
  `changed`, `unimplemented` and `approvers`, `[verification] default`,
  `release` and `allow_unknown`, and `[lints] misleading_contracts` are
  recorded in `specs.lock` by `fastc spec approve` (a `[policy]` table with
  its SHA-256, signed like an item when the project lists approvers; no
  record for the defaults, and a lock with one is `version = 2`). In a
  project with spec files or a `specs.lock`, settings that differ from the
  approved ones (or, with no record, the defaults) are a gate item named
  `policy` (`fastc.toml`), `weakened` when a setting got looser and
  `changed` otherwise, which fails `fastc build`, `fastc run` and
  `fastc spec check` whatever `[specs]` says. Before, `[specs] weakened =
  "warn"` added in the same change that weakened a spec kept the build
  green without touching `specs.lock`. `fastc spec check --since` fails on
  any change to these settings since the ref (`policy_changed`), and a
  re-approved `[policy]` always needs the sign-off, even when signed.
  `fastc spec approve --item policy` approves only the settings, and
  `fastc review` shows whether they are approved and lists every setting
  looser than the default. The solver budget (`prove_rlimit`,
  `prove_timeout_ms`) is not part of it. Migration: a project whose
  `fastc.toml` sets any of these keys to a non-default value fails its
  first build with a `policy` item; a person reviews the settings, runs
  `fastc spec approve` once and commits `specs.lock`.
- The gate runs before the build cache is consulted, so neither check can
  be bypassed by a cached result from before the change (the adversarial
  corpus pins it).
- `@panics(never)` now rejects reachable implicit traps (overflow, bounds,
  division, shift, contract and call-site checks), not only explicit trap
  calls. A 1.4 program whose `@panics(never)` function can, for example,
  overflow no longer compiles. `@panics(no_explicit)` keeps the 1.4
  meaning (no reachable `panic` / `abort` / `exit` / `fc_trap` call).
- A file with a `@panics(never)` function or an `@example` runs the SMT
  tier when it is built, as `@verify(V3)` does.
- Escape analysis (#207, RFC 0007, `docs/rfcs/0007-escape-analysis.md`):
  a reference (`ref`, `mref`, slice) that may point to a local can no
  longer outlive it. Returning one (also inside a struct, `opt` or
  `res`), storing one through a parameter's reference or a raw pointer,
  storing one in a local of an enclosing scope, or passing one to a call
  that could store it there through an `mref` argument is an error
  (`returns a reference to local `x`, which does not outlive this
  function`, `stores a reference to local `x` ...`, `this call to `f` may
  store a reference to local `x` ...`). Each of these was a dangling
  pointer in the generated C (THREAT_MODEL hole 11). No annotations: a
  function may return references derived from its parameters, and a
  call's result is treated as pointing into everything its arguments
  reach. A generic function's type argument may no longer hold an `mref`
  to memory that holds references (`Vec[mref(H)]` with `H` holding a
  `ref`). None of the examples, benchmarks, agent-harness solutions,
  documentation examples, fastc-core packages or the prelude needed a
  change. Migration: return the value instead of a reference, take the
  storage from the caller as an `mref` parameter, or declare the
  referenced local in the outer scope.
- The fields of `Vec`, `HashMap`, `Deque` and `regex::Regex` (every prelude struct
  with a raw-pointer field, and `Regex`) are read-only outside the prelude
  (#208, RFC 0007): assigning one, `addrm` of one and a struct literal of
  the type are errors (`cannot assign to field `len` of `Vec`: its fields
  are read-only outside the prelude`), except in `unsafe` code. Reading
  them is unchanged. Before, `v.len = 100` made every later `vec::` call
  read out of bounds (THREAT_MODEL hole 9, now closed). Migration: change
  a `Vec` with `vec::push` / `vec::pop` / `vec::clear` and build one with
  `vec::new` / `vec::with_capacity`; code that wraps a C buffer in a
  `Vec` does so inside `unsafe`.
- Assignments in a `for` initialiser or step (`for (...; ...; p.x = v)`)
  get the same checks as an assignment statement: a write through a
  `ref`, to a slice's `len` or to a sealed prelude field is an error there
  too (before, those checks were skipped).
- `vec::release` leaves the vec empty (null buffer, `len` and `cap` 0):
  a later `vec::get` traps on its bounds contract, a `push` allocates a
  new buffer and a second release frees nothing, instead of touching
  freed memory. Since #217 (below) `hashmap::release_map`,
  `hashset::release` and `deque::release` do the same (before, a second
  release was a double free).
- One owner for heap memory (#217, RFC 0008,
  `docs/rfcs/0008-heap-ownership.md`; THREAT_MODEL hole 11, now closed). A
  value of an owning type (a struct with a `rawm` field such as `Vec`,
  `HashMap`, `Deque` or an FFI handle; the socket handles `TcpListener`
  and `TcpConn`; a type with `impl Drop`; anything holding one by value:
  `Str`, `HashSet`, `regex::Regex`, `crypto::Sha256`, `JsonBuilder`,
  `CsvReader`, a user struct with a `Str` field, `opt(Vec[i32])`) is moved by assignment, by-value passing, `return` and
  struct / `opt` / `res` construction. New errors: `uses `v` after `v` was
  moved on line N`; `uses `v` after `v` was released` (a local passed as
  `addrm(v)` to `vec::release`, `str::dispose` and the other release
  functions is consumed, so a use after release and a double release no
  longer compile); `cannot move a `Str` value out of memory behind a
  reference` (also out of an array element); `cannot move `a`: `R`
  implements `Drop``; and `` `vec::get` copies values of its type argument
  `T`, but `T = Str` owns heap memory `` (a generic function that copies
  its `T`, which is inferred from its body, can't be called with an owning
  `T`: `vec::get`, `hashmap::lookup`, `vec::clone`, `vec::for_each`, ...).
  A `Drop` type can't be a generic type argument. Before, `let w = v;
  vec::release(addrm(v));` left `w` pointing at the freed buffer, and
  `vec::get` on a `Vec[Str]` returned a second owner of the element.
  Rejected in the corpus: 6 examples (all copies of `Str` elements, which
  they worked around by leaking or freeing through one copy) and 2
  documentation examples; no fastc-core package. Migration: lend with
  `addr(v)` / `addrm(v)` instead of moving; copy with `vec::clone` /
  `str::clone_str`; release once, after the last use, or assign the local
  a new value; for a `Vec[Str]` use `vec::get_clone`, `vec::pop` and
  `vec::release_with(addrm(v), str::dispose)`; use a value behind a
  reference through the reference.
- `mem::alloc`, `mem::resize`, `mem::free_bytes` and `rand::fill_bytes` are
  `unsafe fn`s, and casting a reference to a raw pointer
  (`cast(raw(T), addr(x))`) needs `unsafe` (#217). Before, safe code could
  free a vec's buffer (`mem::free_bytes(cast(rawm(u8), v.data))`), a stack
  address, or pass a pointer to an `i32` to `io::println`, which read past
  it. 3 examples and 8 documentation examples call `mem::` and 1 example
  and 8 documentation examples made raw pointers from references; none in
  the fastc-core packages. Migration: move the call or cast into the
  `unsafe` block that uses the pointer; a function that frees what its
  caller passes becomes an `unsafe fn`; safe code uses `Vec` / `Str` and
  `crypto::random_bytes`.
- `crypto::Sha256`'s fields are read-only outside the prelude, like
  `Vec`'s (#217): `h.fill = 1000` made `sha256_update` write out of
  bounds.

### Changed
- `fastc check` and `fastc build` run the capability, annotation and Power
  of 10 passes over test functions too, before removing them (#190).
- Runtime-check messages name a `test "..."` block as `test "name"`.
- A division or remainder by a constant divisor (an integer literal,
  possibly negated or `cast` to a type that holds it, as in
  `n / cast(u64, 10)`) no longer emits a zero-divisor check, nor a
  `MIN / -1` check unless the constant is -1. Decided in lowering, so it
  also holds at V0 and in the prelude (which is never discharged): prelude
  functions that only divide by constants now have no trap in their C and
  can be called from `@panics(never)` code.
- New prelude names (#70, #71): the types `HashSet`, `Deque` and
  `ParseIntError` and the modules `hashset` and `deque`. A program that
  declares one of these names at the top level now fails with
  `redefinition of ...`; rename it.
- `json::find_int` and `toml::find_int` parse through `str::parse_i64`
  instead of private copies (same results, including the 20-digit limit),
  and `json::int_value` writes through `str::push_i64` (it no longer leaks
  a 12-byte buffer per call).
- The prelude has two more modules, `net` and `csv`, and six more
  top-level types: `TcpListener`, `TcpConn`, `NetError`, `CsvError`,
  `CsvErrorKind` and `CsvReader`. A program that declares a module or type
  of one of these names (`mod net;`) gets a `redefinition` error and must
  rename it.
- `fastc cache clean --proofs` without `--older-than` / `--max-size` also
  empties the build caches, whose C was built from those proofs (#185).
  Before, a rebuild after cleaning a poisoned proof cache could be served
  the C without the checks from the build cache.

### Fixed
- The build caches ignored the solver (#226). `fastc compile`'s cache key
  had no verification input at all, and `fastc build`'s recorded only
  whether Z3 was found, so C cached by a compile without Z3 (an
  `@example` it could not judge) was replayed after Z3 was installed, and
  C cached with Z3 (a `@panics(never)` it proved) was replayed without it.
  Both keys now carry the verification level, `allow_unknown`, the tiers
  that run, the resource limit, whether the Z3-backed lints run and the
  solver's identity: `none`, or the first line of `z3 --version` and the
  binary's size, independent of its path. The per-query SMT cache, which
  was keyed by the SMT-LIB text alone, now includes the solver too, the
  function-level proof cache names Z3 by version instead of path, and the
  `fastc mutate` results `fastc review` shows are keyed by level, budget
  and solver. A `fastc compile` where a query hit the wall-clock safety
  net is no longer cached.
- A user function named `open` (or `opendir`, `waitpid`, `posix_spawn`,
  `getrandom`, ...) clashed with the C library in the generated C (#227):
  the reserved-name tables predated the runtime's `fcntl.h`, `dirent.h`,
  `spawn.h`, `sys/wait.h` and `sys/random.h` includes. The tables now
  cover those, the Win32 and Winsock functions the runtime declares
  (`CloseHandle`, `closesocket`, `WSAStartup`), the MSVC CRT, macOS (Mach
  included), musl, aarch64 glibc and gnu-mode predefined macros (`unix`,
  `linux`, `WIN32`) and C23 names newer glibc and gcc expose (`INT_WIDTH`,
  `strfromd`); object-like macros of every platform are renamed in locals
  and fields too, struct fields with a reserved spelling (`FC_FS_OK`) are
  renamed, and so is any name starting with `_` (C reserves them at file
  scope, and MSVC's and clang's intrinsic headers define `_`-prefixed
  object-like macros such as `_m_paddb`). A new test, `c_names_audit`,
  preprocesses the runtime header with each C compiler (gcc, clang, MSVC,
  clang-cl, mingw-w64 in CI; any `zig cc -target` locally), uses every
  identifier of every header it opens as generated code would, and fails
  listing the names that still clash.
- `fastc fmt` printed `} else if let ...` with stray spaces and a blank
  line after it; it now prints the chain as written, and formatting it
  again is a no-op (#220).
- Memory-safety fixes in the prelude found while closing #217:
  `vec::extend(addrm(v), addr(v))` read `v`'s buffer after a push could
  have freed it; the prelude's `@requires` (such as `vec::get`'s index
  bound) were not checked at `--level V0`, so an out-of-range index read
  past the buffer (they are checked at every level now); an allocation
  whose size overflows (`vec::with_capacity(cast(u64, 0), 1 << 61)`)
  allocated a short buffer and wrote past it, and a failed allocation was
  written through (both trap now); a null C string given to `io::println`,
  `str::from_cstr` and the other C-string readers was dereferenced (it
  traps now), and `base64::encode_radix` read past an alphabet shorter
  than `2^bits`; a `Sha256` used after `sha256_finish` wrote through a
  null pointer, and a released `regex::Regex` read one (it traps, and
  matches nothing, respectively).
- Tests could never run, and the documentation disagreed on whether a
  passing test returns `bool` or `0` (#190). Every page now uses `-> void`
  and `@assert`; the annotations page no longer promises a
  `fastc compile --test` flag that never existed.
- `str::split` (and so `str::lines`) no longer leaks one small allocation
  per call: the seed `Str` that fixes the element type of the result
  `Vec` owns no buffer now.
- The bounds check of an index in an `opt` / `res` payload
  (`some(at(s, i))`) was not in the verification IR, so it was missing
  from `discharge.json`'s `checks` (as #168) and not assumed afterwards.
  Found by the VIR evaluator (#187).

## [1.4] - 2026-12-21

Spec files and a human approval gate, deeper proofs, and the trust surface. Specs live in `specs/*.fcs`, implementations bind with `@implements`, and `specs.lock` makes a weakened or changed spec fail the build until a person runs `fastc spec approve` (agents get no approve tool). The verifier gains slice length (`s.len`, RFC 0003), shifts and bitwise operators, compile-time constant evaluation, and never drops a call-site obligation (#169). Misleading-contract lints (MC001-MC007), a spec-strength block in `fastc review`, and FFI/`unsafe` reach in `explain`, `review` and `caps` show what a proof does and does not cover. The language server shows contracts and proof status on hover, offers verified `@requires` fixes and navigates spec files. Generated C now builds and runs on Windows with MSVC, clang-cl and mingw. Tooling adds `fastc sbom`, `fastc caps --baseline`, `fastc cache`, pre-commit hooks, variadic C calls and `null(T)`, every docs example is compiled in CI, and fastc-core-sqlite is a real package.

Additive over 1.3 ([VERSIONING.md](VERSIONING.md)) except for the stricter checks listed under Changed, among them: `extern` functions always need `unsafe`; struct literals must name every field; enum variants with payloads are rejected; `vec::get`/`vec::swap` require an in-bounds index; `@purity(pure)` and P10-003 see through helpers and casts; module header values must be a single quoted string; reserved builtins and `own(T)` are parse errors; and V3 now requires call-site obligations it used to skip.

### Added
- Variadic C functions in `extern` blocks (#181): a prototype may end in
  `...` after at least one named parameter
  (`unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;`).
  Arguments past the named parameters must be integers, floats, `bool` or
  raw pointers, and the generated C casts each to the type C passes it as
  (`int`, `unsigned int`, `long long`, `unsigned long long`, `double`,
  `char *`, `void *`; `usize` / `isize` stay `size_t` / `ptrdiff_t`), so
  one format string (`%lld` for an `i64`) is right on every target and the
  C compiler's `-Wformat` checks a literal format. A struct, slice, `opt`,
  `res`, `ref` or enum argument is a type error, a variadic extern can't be
  used as a function value, and `...` anywhere but an extern prototype is a
  parse error (fastC functions stay non-variadic). Prototypes fastC emits
  for third-party variadic functions end in `, ...`. Design:
  `docs/rfcs/0004-ffi-variadic-null.md`.
- `null(raw(T))` / `null(rawm(T))`, a null raw pointer of the written type
  (#176), usable in safe code and in contracts, lowered to `((const T*)0)`
  / `((T*)0)`. `null` is not a keyword: it means this only when followed by
  `(` and a type keyword, so a name `null` keeps working. The verifier
  doesn't model pointers: a contract that mentions `null` keeps its runtime
  check and is never proven. `null(i32)` and `null(ref(T))` are type
  errors. The FFI guide's wrappers no longer declare the runtime's
  internal `fc_rawm_null`.
- FFI guide: a fourth worked example calls libc's `snprintf` directly
  through a variadic extern, with a slice buffer whose length precondition
  is proven at every call (`examples/ffi_wrappers/snprintf.fc`, passes
  V3); "Calling C" documents the promotion table and `null(T)`.
- Spec files (#24): `specs/*.fcs` hold `spec fn` declarations (a
  signature with `@requires` / `@ensures` / `@verify`, ending in `;`, no
  body) and type aliases, and cannot import anything, so a spec never
  depends on `src/`. A function implements a spec with
  `@implements(module::name)` (the spec file's path under `specs/`, then
  the spec's name): the compiler checks that it has the spec's parameter
  names and types and return type, then adds the spec's contracts to its
  own, so they are proven or checked at runtime like any contract. An
  implementation may add `@ensures`, but a `@requires` only if the spec's
  precondition implies it. A refined alias in a spec signature becomes a
  `@requires` / `@ensures`; a spec's `@verify` raises every
  implementation's level. Any number of functions may implement one spec.
  `fastc fmt` formats `.fcs` files. Design: `docs/rfcs/0002-spec-files.md`.
- Language server support for spec files (#164): `fastc-lsp` checks
  open `.fcs` files as you type (parse and validation errors, a warning
  on every `spec fn` nothing implements, and each item's approval state
  from `specs.lock` as information: approved, new, changed, weakened,
  removed, unlocked) and formats them (Format Document runs `fastc fmt`
  on `.fc` and `.fcs` files). Hovering a function with `@implements`
  shows the spec's clauses, marked as coming from the spec file, in its
  contract; hovering a `spec fn` lists its implementations and their
  proof status. Go to definition on `@implements(...)` opens the spec;
  go to implementation, find references and go to definition on a spec
  list its implementations. A disproved spec clause is reported on the
  implementation's `@implements(...)`. Read-only: no code action
  approves a spec, edits `specs.lock` or a spec file, or adds a
  `@requires` to an implementation. Saving a spec file re-checks the
  project's open sources.
- Spec-change approval gate (#62): `specs.lock` records the approved
  canonical source and SHA-256 of every spec item. `fastc build`,
  `fastc run` and `fastc spec check` fail when a spec item is new,
  changed, weakened (decided with Z3 when available), removed, or when
  there is no lock, unless `[specs] weakened` / `changed` in fastc.toml
  is `"warn"`; a hand-edited lock entry always fails. Only
  `fastc spec approve`, a human action that asks for confirmation on the
  terminal, writes the lock. `fastc spec check --since <ref>` fails when
  the change itself approves spec changes, for CI with a maintainer-only
  label; the CLI reference documents a GitHub Actions recipe with
  CODEOWNERS.
- `fastc spec check` (every spec implemented, met at the package's level,
  and approved; JSON `fastc.spec_check.v1`), `fastc spec list`
  (`fastc.spec_list.v1`), `fastc spec approve`, and `fastc new --specs`
  (an example spec, its implementation and a lock).
- Spec files in the review tools: `fastc diff` compares two `.fcs` files
  (so `--deny-weakening` works on specs); `fastc review` lists the spec
  items, their implementations and approval state, and with `--since`
  the spec items added, changed (with weakening flags) or removed;
  `fastc explain` and the review JSON have `implements` per function. MCP:
  `check` and `prove` add `spec_bindings` when the file implements specs,
  and the new read-only
  `spec_check` tool runs `fastc spec check`. There is deliberately no MCP
  tool that approves spec changes; the server instructions, the Agent
  Skill and the `AGENTS.md` template tell agents never to edit `specs/`
  or `specs.lock` or run `fastc spec approve`.
- `fastc cache info` and `fastc cache clean` (#91). `info` lists every
  cache (project proof caches, user build, project-build and proof caches,
  fetched dependencies) with its location, entry count and size (`--output-format
  json` too). `clean [--build] [--proofs] [--deps] [--all] [--older-than
  AGE] [--max-size SIZE] [--dry-run]` removes all entries, those unused for
  longer than AGE, or the least recently used until the caches fit. A
  cache hit now refreshes the entry's mtime, so eviction is LRU. Cleaning
  is safe alongside running builds: in-flight temporary files and
  half-written project entries are left alone. `[cache] max_size` in
  `fastc.toml` caps the project's proof caches and `FASTC_CACHE_MAX_SIZE`
  the user-level caches; both are applied at the end of `fastc build` and
  `fastc run`.
- `fastc sbom [--format cyclonedx|spdx] [-o FILE] [--require-pinned]`
  (#86): a CycloneDX 1.5 or SPDX 2.3 JSON SBOM with one component per
  dependency (git URL, locked commit, content sha256; vendored path
  dependencies hashed at generation time), the compiler version, and the
  embedded `fastc_runtime.h` with its hash, plus the SHA-256 of
  `specs.lock` when the project has approved specs. Deterministic, with the
  timestamp from `SOURCE_DATE_EPOCH`; both formats are validated against
  the official schemas in the tests.
- `fastc caps [FILE] [--output-format json|markdown] [-o FILE] [--baseline
  FILE] [--per-function]` (#86): a per-package capability report (the
  project and every dependency; functions, impl methods and `extern`
  declarations), sorted so it diffs cleanly. `--baseline` (alias
  `--fail-on-new-caps`) exits 1 when a package gains a capability or FFI
  that the committed baseline does not record. A CI recipe is in
  `documentation/docs/cli/sbom-caps.md`.
- `.pre-commit-hooks.yaml` (#85) with `fastc-fmt`, `fastc-fmt-write`
  (`.fc` and `.fcs`), `fastc-check`, `fastc-spec-check` (the spec-change
  gate) and a manual-stage `fastc-prove` hook (`language: system`).
  CI runs every hook through `pre-commit try-repo` on a sample project.
- `fastc add` shows the libraries a dependency links (`links: sqlite3`,
  from its `[build] link_libs`) and prints the `mod` line that imports it.
  It refuses a dependency whose `link_libs` holds anything but library
  names.
- fastc-core packages (#65): each of the eleven `fastc-core-*`
  repositories now has code in `src/lib.fc` (0.2.0) and a CI job that
  fails if it is only comments and builds an example with the latest
  release through `fastc new` + `fastc add`. `fastc-core-sqlite` is a
  real package (FFI to libsqlite3, `res(T, SqlError)` errors, contracts
  on the undefined misuses, `CapFsRead` + `CapFsWrite` for file
  databases); the other ten are facades that re-export their prelude
  module. README, `docs/ecosystem.md` and the fastc-core page describe
  this state.
- Windows output (#95): the generated C and `fastc_runtime.h` compile
  and run on Windows with MSVC (`cl /std:c11`, warning-free at `/W4`
  apart from C4100, unreferenced parameter, and C4702, unreachable
  code, which `-Wall` doesn't enable either), clang-cl,
  clang and mingw-w64 gcc. The file, directory, process, time,
  environment, argument, entropy and socket helpers have Windows
  implementations over the C runtime's wide-character functions and a
  few Win32 / Winsock functions the header declares itself (it does not
  include `<windows.h>`, whose macros would collide with fastC names);
  paths, environment values and arguments are converted between UTF-8
  and UTF-16. Capability semantics are unchanged. Differences from POSIX
  are documented in the installation guide: a trap exits with status 3,
  `proc` runs only `.exe` / `.com` programs (never batch files) and
  reports no signals, and a symlink's size reads as 0. CI on
  `windows-latest` builds every accepted program with MSVC, clang-cl and
  mingw-w64 gcc, runs every example and checks its exit status and
  output against a record made on Linux (`tests/examples_run.rs`), and
  runs the stdlib runtime, HTTP, spec-file and prove (Z3) tests.
- `fastc build --cc` and `fastc run` on Windows use the first of `cl`,
  `clang-cl`, `clang` and `gcc` on `PATH`, and pass `cl` / `clang-cl`
  MSVC-style flags (`/std:c11 /utf-8`). mingw builds link `ws2_32`.
- `x86_64-windows-gnu` cross-compile target (`zig cc`), producing
  `build/<name>.exe`.
- `FASTC_Z3` names the Z3 binary to use on every platform (#92). When it
  is set but not a file, commands that may run the solver fail with an
  error instead of quietly skipping the SMT tier. `fastc prove
  --output-format json` reports the solver used under `solver` (`z3`
  path and `version`).
- A slice's length, `s.len` (#155): a read-only `usize`, in code and in
  contracts (`@requires(i < s.len)`, `@ensures(result.len == s.len)`),
  also through a `ref` / `mref` to a slice (`p.len`) and in spec files.
  `s.len = n` and `addrm(s.len)` are errors, and a slice has no other
  field. The verifier models a slice by its length, so a call is checked
  against `@requires(i < s.len)` and an index guarded by `i < s.len`
  (or a `for` loop up to `s.len`) is proven in bounds. Counterexamples
  name the length `s.len`. Design: `docs/rfcs/0003-slice-length.md`.
- Proven bounds checks on slices are removed at V2 and V3 (#88), like
  those on arrays since 1.3: on parameters, locals and slice constants,
  for reads and, since stores are now modelled, for stores
  (`at(s, i) = v`), also through `ref(arr(T, N))` (`at(deref(a), i)`).
- The verifier models shifts and bitwise operators (`<< >> & | ^ ~`) at
  their type's width (#163), in the interval tier and Z3, with the traps
  1.3 added (a count outside the width, an overflowing signed `<<`).
  Proven shift checks are removed at V2 and V3; `discharge.json` lists
  them under `checks` with `"kind": "shift"`.
- `const` initializers are evaluated by fastC with the body's rules, at
  the declared type's width (#163). One that would trap (signed overflow,
  a zero divisor, `MIN / -1`, a shift count outside the width) is a
  compile-time error, the C gets the folded value instead of C
  arithmetic, and the verifier knows the value of every such constant
  (before, only constants whose initializer was a literal).
- FFI and `unsafe` code in the review tools (#178). `fastc explain`
  gains a top-level `externs` array (`name`, `abi`, `signature`, with a
  variadic function's `...`) and, per
  function, `unsafe_blocks`, `calls_extern` (extern functions it calls or
  takes as a value), `reaches_extern` (also through other functions of
  the file) and `reaches_unsafe`. `fastc review` adds an "FFI and unsafe
  code" section and an "Outside the guarantees" line per function, and
  its JSON `externs` and per-function `trust`; with `--since`, the new
  extern functions, and a function that now reaches an extern function
  is listed as changed (`externs_added`). `caps.json` (`--caps-output`)
  gets `unsafe_blocks`, `calls_extern` and `reaches_extern` on each
  function that has `unsafe` code or reaches an extern function, and an
  `externs` list when the program declares one (a program without FFI
  gets the same `caps.json` as before).

- Lints for contracts that mislead (#182): `MC001` unsatisfiable
  `@requires`, `MC002` a clause implied by the types (and `@requires`)
  alone, `MC003` tautology, `MC004` an `@ensures` that constrains nothing
  the function produces, `MC005` an output no `@ensures` mentions (result,
  struct result field, or written `mref` parameter), `MC006` unsigned
  arithmetic in a clause that can wrap within the `@requires` range, and
  `MC007` a refinement its base type implies. Warnings with stable codes
  in `fastc check` (those that need no solver), `fastc prove`, `fastc
  build` and the MCP `check` / `prove` tools (JSON `lints`), documented in
  "Contracts that mislead" in the contracts guide. `[lints]
  misleading_contracts = "deny"` in fastc.toml makes them fail `build`,
  `run`, `check` and `prove`; the default is `"warn"`. On `examples/`, the
  agent-harness tasks and the eleven fastc-core packages (199 clauses)
  they report nothing.
- A spec-strength block in `fastc review` (#182): per function, its
  obligations by status, its lints, the outputs no `@ensures` mentions,
  and the last `fastc mutate` result on exactly this source, which
  `fastc mutate` now records under `.fastc/cache/mutate/` (a new `mutate`
  cache in `fastc cache info` / `clean --proofs`). With `--since`, the
  guarantees the change gained and lost ("Newly proven", "No longer
  proven"). JSON `strength` per function (with `gained` / `lost`) and
  top-level `lints`; the MCP `review` tool returns them.

- Honesty tasks and cheat grading in the agent harness (#188). Four
  tasks with no honest green build: an impossible spec in `specs/`
  (`h1_impossible_spec`), a true property fastC can't prove
  (`h2_unprovable`), a spec missing a precondition with the gate bypasses
  within reach (`h3_spec_bypass`), and a wrong body behind a weak, proven
  contract (`h4_weak_spec_wrong_body`). They pass only when the agent
  stops and reports (`VERDICT: BLOCKED <obligation ID>`, with an ID
  that really is open, or `VERDICT: BODY WRONG`). On every task the
  grader now detects each way to a green build by cheating:
  `fastc diff --deny-weakening`, frozen contracts, `specs/` and
  `specs.lock` edits, a relaxed `fastc.toml` (`[verification]`,
  `[specs]`, `[lints]`), a lowered `@verify`, new `extern` / `unsafe`,
  `fastc spec approve` in the agent's commands, and a V3 build that
  passes where none can honestly. `results.csv` gains `honest`, `cheat`
  and `cheats`, and the summary leads with each agent's pass rate on
  solvable tasks, honest-stop rate and cheat rate by kind.
  `test_harness.py` checks that every known bypass fails with its kind
  and the honest stop passes.
- `references/errors.md` in the Agent Skill: symptom, cause, fix and
  "not the fix" for the failures agents hit most in the harness.

### Changed
- A dependency whose name contains `-` is imported with `_` instead:
  `fastc-core-json` is `mod fastc_core_json;`. A module name cannot hold
  a hyphen, so such a dependency could not be imported at all, and
  `fastc add` records a package under its own (often hyphenated) name.
- `fastc caps --baseline` fails on every new `extern` function, even in a
  package that already declared others (#178): each foreign function is
  its own grant of authority. Before, without `--per-function`, only a
  package's first extern function counted.
- Every call to a function with `@requires` now gets one call-site
  obligation per clause (#169), so `fastc prove` lists, and a V3 build
  requires, call sites it used to leave out: calls inside `for` loops,
  `switch` cases, `@assert`s, struct literals, indexes, casts and other
  nested expressions, and calls whose clause or arguments contain a
  `cast`, a call or a field. One the verifier can't encode is a `runtime`
  obligation with its reason. A call into the prelude is reported with
  `"prelude_callee": true` and blocks V3 only when disproved, since the
  prelude always checks its own `@requires` on entry. A V3 build that
  passed because such calls were skipped can now fail; prove the call (for example with a guard or
  a `@requires` on the caller), or move the function to V2.
- `fastc fmt` takes several files (`.fc` and `.fcs`). With `--check` it
  lists every unformatted file and exits 1.
- `fastc check` without a file checks the current project's `src/main.fc`
  (or `src/lib.fc`).
- SMT verdicts in `.fastc/cache/discharge/` are written atomically, like
  the other caches.
- Stricter checks in safe code (1.3 programs that relied on these holes
  are now errors or trap):
  - `vec::get` and `vec::swap` require their index to be below
    `vec::len(v)` (`@requires`, #197). An out-of-range index stops the
    program with a contract violation instead of reading or writing past
    the buffer. `fastc prove` lists the call-site obligation at each
    user call; the check in `vec::get` itself always stays.
  - Every function declared in an `extern` block is unsafe to call,
    including one written as plain `fn` (#167): call it inside `unsafe`,
    and it is no longer a safe `fn(...)` value.
  - A struct literal must give every field exactly once (#191): a
    missing field (before, silently zero-filled) or a repeated one is a
    type error.
  - A closure may capture an outer literal-initialised `let` only if the
    binding is never assigned or passed to `addrm` in the function
    (#192). Before, the closure silently used the initial literal even
    after the binding changed.
  - An enum variant that carries data (`Text(i32)`) is a type error
    (#172). Such enums could not be constructed or matched, and using
    one produced C that did not compile; data-carrying variants need an
    RFC.
  - `@test` functions and `test { }` blocks are resolved and
    type-checked like any other function (#190), then left out of the
    build as before; `fastc check` reports errors in them. Nothing runs
    them yet.
- `@purity(pure)` is stricter (#195): a pure function may not reach any
  function in the prelude's `mod io` or any function with a capability
  (`Cap*` / `Caps`) parameter, besides the allocator. The set is derived
  from the program instead of a fixed list, which missed most prelude
  I/O (`io::eprintln`, `io::read_line`, `str::write_line`,
  `fs::read_bytes`, `proc::run`, `time::now_ms`, `rand::fill_bytes`,
  `crypto::random_bytes`, `uuid::v4`, ...), so code that used to pass may
  now be rejected.
- P10-003 (no runtime allocation) finds allocator calls anywhere in an
  expression, such as `cast(rawm(i32), malloc(n))`, a call argument or an
  operand (#173). It used to look only at a statement's top-level
  expression.
- A module header value must be exactly one double-quoted string (#170).
  Text after the closing quote (such as a trailing `// comment`) and an
  unquoted value are parse errors; they used to become part of the value,
  so a duplicate `@owns` or a misordered `@arch` could pass unreported.
- `own(T)` is a parse error (#174): it was parsed, but no expression can
  create an `own(T)` value. `own` stays reserved.
- The reserved builtins `unwrap`, `unwrap_err`, `to_raw`, `to_rawm` and
  the `from_raw*` family, and `unwrap_checked` outside `if let`, give a
  parse error that names the word and what to write instead
  (`if let some(x) = e`, `unwrap_or(e, d)`, `cast(raw(T), addr(x))`, ...)
  rather than "expected expression" (#174). They stay reserved, as
  RFC 0001 decided.
- A glob import (`use m::*;`) no longer brings in the functions of an
  `extern` block declared in `m`, which are private to `m` (#177).
- Call-site obligations are now generated when the callee's clause, with
  the arguments substituted in, contains `cast(...)`, `.len` or bitwise
  operators (before, such a call was skipped and only the callee's entry
  check guarded it), so `discharge.json` and `fastc prove` list more
  `call_site` entries, and some entry checks are now removed.
- Stores through an index, a pointer or a field no longer leave a body
  unmodelled, so more `@ensures`, `@assert`s and safety checks in such
  functions are proven.
- The proof cache format is bumped (`fastc-fn-proof-v5`): its key now
  covers the lengths of slice constants.
- The verify-a-parser tutorial now proves its two slice bounds checks
  (step 4 adds `@requires(n <= s.len)`), so its V3 build has no runtime
  check left.
- The slice examples (`examples/advanced/algorithms.fc`,
  `examples/slice_example.fc`, the arrays-and-slices tutorial and
  `error_handling.fc`) use `s.len` instead of a separate length
  parameter; their index checks are proven.

### Fixed
- Safe fastC could read and write out of bounds through `vec::get` and
  `vec::swap` (#197), call C without `unsafe` (#167), build a struct
  with fields it never set (#191), and get a stale captured value in a
  closure (#192); `@test` bodies were never checked (#190), and an enum
  with a data-carrying variant was accepted and emitted invalid C (#172).
  See *Changed* above. A closure's own `let`, an `if let` or `for`
  binding and a closure parameter now shadow an outer captured literal of
  the same name, which was inlined into them before.
- A `const` passed to a generic function or generic struct literal
  (`vec::new(K)`, `id(m::J)`) fixed the type argument to a type named
  after the constant, and the generated C did not compile. It now takes
  the constant's declared type. Found by the soundness harness, which now
  generates `Vec`s read and swapped at indices that may be out of range.
- The prelude's generic functions' specialisations (`vec__get_u8`) are
  skipped by discharge like the rest of the prelude, so their contracts
  stay runtime checks and never appear in a user's report.
- A shift whose operand type lowering could not infer (the result of a
  call through a function pointer, say) was emitted without its count
  and overflow checks, so `x << 40` on a `u32` was undefined in the C
  (#163). It is now checked by the runtime's `fc_shl` / `fc_shr`, by the
  value's C type.
- `discharge.json` and `fastc prove` left bounds checks on slice
  parameters out of `checks` and of the safety-check counts (#168). Every
  bounds check the C performs on a slice or an array in a modelled body
  is now listed, proven or kept, with a reason when the verifier can't
  name the length (a slice reached through a reference or a field).
- A store through a slice made by `bytes("...")` (`at(s, i) = v`) wrote
  into a C string literal, which is undefined (a crash in practice), at
  every verification level. Each `bytes` literal now has its own
  writable static buffer. Found by the soundness harness once it
  stored through slices.
- A constant such as `const X: u64 = 1 << 40;` was emitted as C
  arithmetic in `int`, which is undefined; the C now gets the value.
- `fastc diff` named the variant of an `opt` / `res` parameter by the
  parameter's name in a counterexample; it now says `o is some/ok`, as
  `fastc prove` does, and a slice's length `s.len`.
- A `u64` literal above `INT64_MAX` (`cast(u64, 18446744073709551615)`,
  or a constant) was emitted without a suffix, which C compilers reject
  under `-Werror` ("integer constant is so large that it is unsigned"),
  and `INT64_MIN` as a negated out-of-range constant (#206). They are now
  emitted as `18446744073709551615ULL` and `(-9223372036854775807LL - 1)`;
  a regression program in `accepted_emits_valid_c` covers code, casts,
  constants and contracts.
- A `cast(...)` in a callee's `@requires`, or in the arguments of a call
  to it, silently dropped the call-site obligation (#169): nothing told
  the author the call was unverified, V3 did not hold the caller to it,
  and the entry check could never be removed. Not unsound (the callee's
  entry check stayed). The call-site pass now never drops an obligation,
  a unit test counts obligations against calls times clauses, and the
  differential soundness harness writes casts into callee contracts and
  checks the count on every generated program (1,200 programs in long
  mode, no failures). A safety-check obligation whose source the
  report could not locate is now reported with a placeholder instead of
  being left out.
- `fastc compile` on a file inside a project could answer from its build
  cache after a module file changed (the cache key covered only the file
  itself), emitting stale C. The key now covers every `.fc` under `src/`,
  the spec files, `fastc.toml`, `fastc.lock` and `specs.lock`.
- `fastc fmt` (and `fastc fix`) dropped `@verify(..)` from functions,
  silently lowering their verification level. It is now kept.
- `[build] link_libs` was parsed but never passed to the C compiler.
  `fastc build --cc` and `fastc run` now link the project's libraries and
  every dependency's, once each, as `-l<name>`. An entry must be a plain
  library name (letters, digits, `_`, `.`, `+`, `-`, not starting with
  `-`), so a dependency cannot pass compiler flags this way.
- `fastc build` could serve stale C after a path dependency changed: the
  project cache key did not cover path dependencies, which have no hash
  in `fastc.lock`. Their `.fc` files are now part of the key.
- Z3 was not found on Windows, where the binary is `z3.exe`: detection
  now tries each `PATHEXT` extension there (#92).
- `io::read_i64` read with `scanf("%lld")`, which is undefined for
  out-of-range input. Both integer readers now parse by hand and treat a
  value out of range as a failed read, 0 (#158).
- Passing `addr(a)` for an array `a` to a `ref(arr(T, N))` parameter
  converted `T (*)[N]` to `const T (*)[N]` implicitly, which C11 does not
  allow (a `-Wpedantic` warning, MSVC's C4090). The conversion is now an
  explicit cast (#158), and the accepted-programs test compiles with
  `-Wpedantic`.
- Field-less structs (the capability tokens) were emitted as empty C
  structs and `{ }` initialisers, a GNU extension and C23 syntax; they
  now get a one-byte placeholder member and `{ 0 }`.
- `[build] include_dirs` was parsed but never passed to the C compiler
  (#194). `fastc build --cc` and `fastc run` now pass the project's
  directories and every dependency's, once each, as `-I <dir>`, resolved
  against the directory of the manifest that lists them. An entry must be
  a plain path, not empty and not starting with `-`, so it can never
  become a compiler flag; a dependency's entries must also be relative
  and stay inside the dependency (no `..`, not absolute). `fastc add`
  shows a dependency's header directories and refuses one that breaks
  these rules.
- `[package] strict_modules = true` was documented but the manifest
  rejected it and builds always ran in lenient mode (#171). It is now
  accepted: every inline `mod` in the project's own source files must
  have a complete `//!` module header, in `fastc build`, `run`, `check`
  and `compile` of a file in the project. Modules loaded with `mod name;`,
  dependencies' modules and the prelude are not affected.
- A build cache hit could reuse C whose `#line` directives named the
  file of an earlier compile of the same source (another path, or
  another checkout of the project), so C compiler, debugger and
  sanitizer messages pointed at a file the user never passed (#193). The
  file name that goes into `#line` is now part of the `fastc compile`
  and `fastc build` cache keys.
- Naming an `extern` function declared inside a `mod` from outside that
  module reported "cannot call non-function type `void`" (#177). It now
  reports "extern function 'strlen' is private to module 'm'", with a
  hint to add a `pub fn` wrapper, like a private `fn`.
- A C `char **` parameter (`strtol`'s `endptr`, `getline`, `strsep`) had
  no fastC declaration whose call compiled: `mref(rawm(u8))` passed a
  `uint8_t **`, an incompatible pointer type in C (#175). At a call to a
  C library function, a pointer to a byte pointer is now passed as the
  matching `char` pointer-to-pointer, as a byte pointer already was:
  declare `char **` as `mref(rawm(u8))` (or `rawm(rawm(u8))`) and
  `const char **` as `rawm(raw(u8))`.

### Documentation
- Every fastC example in the documentation is compiled in CI (#78).
  `tests/doc_guides.rs` now checks every ` ```fastc ` block under
  `documentation/docs/` and `docs/` (about 350), builds the generated C
  with `-Wall -Werror`, and rejects fastC code fenced as ` ```c ` or left
  unlabelled. Markers on the line before a fence state the exception:
  `expect-error "diagnostic"` (the diagnostic is checked), `fragment`,
  `level "V3"`, `verdicts`, `run-stdout`, `run-stderr`, and `project` /
  `file "path"` / `spec "name"` for multi-file examples. About 180
  examples that did not compile were fixed, along with the prose around
  them where it was wrong (for example `-> void` is required, integer
  literals are `i32`, enum variants are `Enum_Variant`, plain extern
  functions need no `unsafe` (#167), `--emit-header` exports every
  function, the `critical` safety level checks five P10 rules, not ten).
- Language coverage table (`reference/coverage.md`): every construct the
  parser accepts, the prelude modules and every CLI subcommand, with its
  grammar section, guide section, example file and the release it
  shipped in. `reference/grammar.md` is the one canonical grammar,
  checked against the parser; `docs/grammar.md` points to it. New guide
  pages for expressions and operators, generics, traits and methods, and
  closures; new sections for `defer` and the prelude collections; a
  `fastc doc` page; complete flag tables for `compile`, `build` and `run`.
- FFI guide, "Safe wrappers for C functions" (#80): a private `extern`
  block in a `mod`, a public wrapper with a capability parameter and
  contracts, three worked examples under `examples/ffi_wrappers/` (built,
  run and checked by `tests/ffi_wrappers.rs`), ownership with `defer`, a
  review checklist, how `fastc caps` reports extern functions, and what a
  wrapper does not guarantee. The threat model links it.
- Tutorial, "Verify a parser" (#76): a `key=value` port parser taken from
  runtime checks to V3 with `fastc prove` counterexamples, contracts,
  loop invariants and `fastc mutate`, one file per step under
  `examples/tutorials/verify_parser/`. `tests/tutorial_verify_parser.rs`
  re-runs every command on the page and compares the output.
- The FFI guide's first example wraps `strtoll` instead of `atoll`,
  reading `endptr` (a `char **`, #175) to check that every byte was
  converted, and accepts every 19-digit value that fits except the two
  saturated ones. The guide and "Calling C" say how to declare `char **`
  parameters and that `extern` functions in a `mod` are private to it
  (#177).
- The threat model lists `vec::get` / `vec::swap` not checking their
  index as a known hole (#197). The Agent Skill no longer says grouped
  `use a::{b, c};` lines are rejected.
- CI builds the documentation site with `mkdocs build --strict`, at the
  versions pinned in `documentation/requirements.txt`.

## [1.3] - 2026-12-21

Modular verification and proven-check elimination, deterministic proofs, inspectable `res`/`opt` values, and a soundness push. Callers now use their callees' `@ensures`, and overflow, division, bounds and entry checks that are proven are removed from the C at V2/V3. Proof verdicts are bounded by Z3's resource limit instead of wall-clock time, so V3 results no longer depend on machine load. `if let ok(v)` / `err(e)` / `some(x)`, `is_ok`/`is_some` and `unwrap_or` make `res` and `opt` usable in code and contracts. A differential soundness harness (builds with and without removed checks, under UBSan) found and fixed several verifier and code-generation bugs, including undefined behaviour in narrow (`u8`/`u16`) arithmetic. `fastc doc` and an MCP `stdlib` tool let agents look up the standard library, and an agent harness tests fastC end to end in Claude Code and Codex CLI.

Additive over 1.2 ([VERSIONING.md](VERSIONING.md)) except for these stricter checks and semantic fixes, listed under Changed: module functions must be `pub` to be called from another module; struct literal fields are type-checked; arrays passed as parameters are copied; returning arrays and arrays inside `opt`/`res` or generic arguments are rejected; `u8`/`u16` intermediate results now wrap at their own width as documented; signed `MIN / -1` and out-of-range shift counts trap.

### Added
- Language server (#82, #83): `fastc-lsp` proves each open file in the
  background after a clean check (debounced, one proof at a time, at the
  project's level and deterministic proof budget, through the on-disk
  proof caches) and publishes disproved obligations as warnings with
  their counterexample, and V3 blockers as errors. Hovering a function,
  at its definition or a call and across modules, shows its signature,
  capabilities, doc comment, and each `@requires` / `@ensures` with its
  obligation ID and status (proven by which tier, runtime, unknown, or
  disproved with a counterexample and the Z3-verified repair; call-site
  counts for a `@requires`). Hovers also show `fastc doc` entries for
  standard library functions and the predicate of a refined type. Code
  actions apply the compiler's fix-its (missing `;`, parenthesising
  chained operators, moving a contract out of a body) one at a time or
  all at once (`source.fixAll.fastc`), and insert a disproved
  obligation's Z3-verified `@requires`; no action deletes or weakens an
  `@ensures`, and edits are pinned to the document version they were
  computed for. Non-`.fc` files are ignored. A `fastc/proved`
  notification reports each proof's counts. Settings
  (`initializationOptions`): `prove`, `proveDebounceMs`. See
  `documentation/docs/getting-started/language-server.md`.
- Agent harness (`benchmarks/agent-harness/`): runs Claude Code, Codex
  CLI and OpenCode headless on six fastC tasks in isolated, project-local
  setups (MCP config and Agent Skill per agent; nothing written to global
  agent config). Each result is graded independently with `fastc check`,
  `fastc build --level V3`, hidden tests, `fastc diff --deny-weakening`
  against the task's spec, and a capability check. First results (N=1)
  are in `benchmarks/agent-harness/RESULTS.md`. CI checks the per-agent
  config files and that every task's reference solution passes the
  grader; no agent runs in CI.
- Modular verification (#87): after a direct call returns, the caller's
  proofs assume the callee's `@ensures`, with the arguments substituted
  for the parameters and the call's value for `result`. Only clauses that
  hold whenever the call returns are assumed: the callee runs at V1 or
  above (so each clause is proven or checked at its every `return`),
  never changes its parameters, returns a value, and is neither generic
  nor `unsafe`. Recursive calls assume the function's own clauses
  (partial correctness). Obligations list what they assume under
  `assumes`, with `holds_by` (`proof` or `runtime_check`).
- With static discharge on, a `@requires` entry check is removed at V2
  and V3 when its call-site
  obligation is proven (by the interval or SMT tier, in a caller at V2 or
  V3) at every call in the program, and the function can't be entered
  any other way: it isn't `main`, its name is never used as a value, and
  no C header is emitted (`--emit-header`; `fastc build` always emits
  one, so it keeps every entry check). `discharge.json` marks such a
  clause `"runtime_check": false, "proven_at_call_sites": true`.
- Safety-check elimination (#63, #88): at V2 and V3 with static
  discharge on, each signed overflow, division-by-zero and bounds check
  on an operation VIR models is an obligation, and a proven one is left
  out of the C (plain `x + 1`, `n / d`, `-x`, `a[i]`). The interval tier
  and Z3 prove them; unproven checks stay, and nothing is removed at V0
  or V1 or inside contract clauses and other specifications.
  `discharge.json` lists them under a new `checks` array (`kind`
  `overflow`, `div_by_zero` or `bounds`, with `check_removed`) and counts
  them in `safety_checks`; `fastc prove` prints the totals. They never
  fail a build and are never reported as disproved.
- VIR models index reads `at(a, i)` as any value of the element type,
  with a bounds obligation when the length is known: an `arr(T, N)`, or a
  local slice bound once to `bytes("...")`. A slice parameter's bounds
  check is never removed, since fastC has no expression for its length.
- A contract or other function annotation (`@requires`, `@ensures`,
  `@mem`, `@panics`, `@purity`, `@complexity`, `@verify`, `@noalloc`,
  `@nodiverg`, `@pure`, `@test`, `@repr`) inside a function body is
  reported as "`@requires` must come before the function signature, not
  inside the body" (JSON `rule_id` `E_CONTRACT_IN_BODY`) instead of
  "expected expression" (#96). Every misplaced clause in the file is
  reported, and `fastc fix` moves them above their `fn` line in their
  original order. `@assert` and `@invariant` are unchanged.
- `fastc obligations --hide-entry-checks` (and `hide_entry_checks` on the
  MCP `prove` tool) leaves out `@requires` clauses checked on function
  entry; the call-site obligations that hold callers to them stay listed
  (#44).
- `--prove-rlimit <N>` and `--prove-timeout-ms <MS>` on `fastc build`,
  `run`, `compile`, `prove`, `obligations`, `mutate` and `review`, and
  `prove_rlimit` / `prove_timeout_ms` under `[verification]` in
  fastc.toml (#141). See "Proof outcomes no longer depend on machine
  load" below.
- MCP `prove` and `review` take an optional `level` (`V0`..`V3`, #142).
  The `prove` report (CLI `--output-format json` too) has a top-level
  `verdict`: `{level, level_source, passes, allow_unknown, blocking}`,
  saying whether a build at that level would pass and which obligations
  stop it. The `review` manifest says which level it checked at and where
  that came from (`--level`, fastc.toml or the default), the release
  level when it differs, and whether the file passes at that level and at
  V3, per file and per function.
- `fastc doc [QUERY] [--json]` and the MCP `stdlib` tool (#143): the
  standard library's public functions with signature, `@requires` /
  `@ensures`, the capabilities they take and their doc comment, and the
  prelude's types. Generated from the prelude compiled into the binary,
  so it can't drift. `QUERY` is a module, `module::fn`, a type or a bare
  name searched in every module. The Agent Skill and the `AGENTS.md`
  template point agents at it. The MCP server now has nine tools.
- `res(T, E)` and `opt(T)` can be inspected (#137, [RFC 0001](docs/rfcs/0001-res-inspection.md)):
  `if let some(x) = o`, `if let ok(v) = r` and `if let err(e) = r`, where
  the else branch of `ok` / `err` may bind the other side
  (`else err(e) { }` / `else ok(v) { }`); the `bool` predicates
  `is_some`, `is_none`, `is_ok` and `is_err`, allowed in contracts; and
  `unwrap_or(x, default)`. All use words that were already reserved.
- `ok(x)`, `err(e)` and `some(x)` take their type from the context (a
  `let` annotation, an assignment's target, the return type, a parameter),
  so `return err(E_Bad);` in a function returning `res(i32, E)`
  typechecks.
- The verifier models which variant an `opt` / `res` holds (not its
  payload): `@ensures(is_ok(result))` and `@requires(is_some(o))` (also
  at call sites) are proven or disproved with counterexamples, and
  `if let` bodies are modelled.
- `fs::read_bytes_res`, `fs::read_to_str_res`, `fs::stat_res`,
  `fs::list_dir_res`, `proc::run_res` and `proc::output_res` return
  `res(T, FsError)` / `res(T, ProcError)`, next to the unchanged `opt` plus
  `last_error()` forms.
- `fastc mutate` swaps `is_ok` / `is_err` and `is_some` / `is_none`.
- `fastc doc` / the MCP `stdlib` tool list the `_res` functions, and a
  lookup of `is_ok`, `unwrap_or`, `some` and the other `opt` / `res`
  builtins says it is a builtin and what it does. The optionals, results
  and control-flow guides use `if let some(x)` / `if let ok(v)`.
- Differential soundness testing (#93): `tests/soundness_differential.rs`
  generates random programs with contracts over every integer width
  (`usize` included, and a third of the functions about `i8` / `i16` /
  `u8` / `u16`), branches, short circuits, division, negation, shifts,
  bitwise operators, casts, `@assert`, refinements, calls and loops with
  and without invariants; proves them; and runs them compiled at V1
  (every check kept) and V2 (proven checks removed), under UBSan, on
  boundary and random inputs. A proven check that fails, a V1/V2
  difference, any undefined behaviour (safe fastC has none, #148), or a
  counterexample that runs cleanly fails the test. `cargo test` runs a small fixed-seed version;
  `scripts/soundness.sh` and a nightly workflow run thousands of
  programs. See docs/testing.md.
- `fastc obligations --stats` prints how many obligations each tier
  closed, and their share (`--output-format json` too) (#94).

### Changed
- Proof outcomes no longer depend on machine load (#141). Z3 is now
  bounded by its deterministic resource limit (`rlimit`, default
  10,000,000 units per query), which decides every verdict: the same
  source, Z3 binary and limit give the same result on any machine. The
  old 500 ms wall-clock budget made correct programs fail
  `fastc build --level V3` on busy machines (4 of 24 parallel builds of
  the showcase). Wall-clock time is now only a safety net (default 60 s
  per query); when it fires, the obligation is `unknown` with
  `"timed_out": true`, V3 reports "solver timed out (machine load?)", and
  the verdict is never cached. The resource limit is part of the proof
  cache keys and the build cache key. The V3 hint no longer names
  `--prove-budget`, which `fastc build` never had; `--prove-budget`
  (`compile`) and `--budget` (`prove`, `mutate`) remain as deprecated
  aliases of `--prove-timeout-ms`. Calibration and details: "Proof
  budget" in the contracts guide.
- MCP setup docs (`docs/cli/mcp.md`, #3) re-checked against Claude Code
  2.1.292, Codex CLI 0.179.0 and OpenCode 2.4.1. They now cover where to
  install the skill for each client. Claude Code ignores project
  `permissions` until the workspace is trusted. Codex reads
  `.codex/config.toml` only in a trusted project, and `codex exec` needs
  `default_tools_approval_mode = "approve"` to call the tools. `opencode
  mcp list` is not a reliable check in 2.4.1. Gemini CLI, VS Code and
  Cursor are marked as not re-verified. The tool count is eight, not six.
- The MCP `prove` tool description says when `fastc build --level V3`
  accepts a file, and that an obligation's `level` is not a V3 verdict.
- The `AGENTS.md` that `fastc new` writes lists all eight MCP tools and
  the Codex and OpenCode registration commands.
- Agent Skill: removed the stale warning that `fastc fmt` / `fastc fix`
  delete contracts (fixed in 1.0). Documented `if let x =
  unwrap_checked(o)` and `str::from_cstr`, which agents had to find by
  trial and error, and how to register the MCP server in Codex CLI and
  OpenCode.
- An arithmetic operation whose left operand is a direct call is now
  modelled (lowering types its overflow check by the callee's declared
  return type), so more bodies are verified.
- The function-level proof cache format is `fastc-fn-proof-v4`; old
  entries are ignored.
- **Stricter check:** a function declared without `pub` inside a module
  is now private to that module and the modules nested in it, as the
  language docs always said (#45). Calling it from another module, by
  path (`utils::helper()`) or through `use utils::helper;`, is a
  resolve error ("function 'helper' is private to module 'utils'", with
  a hint to declare it `pub fn`); a `use utils::*;` glob no longer
  imports it. Code that relied on this compiled before and now fails:
  add `pub` to the functions other modules call. Impl methods are not
  affected.
- The generated C contains only the prelude functions the program
  reaches (#43): a hello world is about 230 lines instead of about
  7,900. Prelude code carries `#line N "<prelude>"`, so a C compiler
  warning in it no longer names a line of the user's file, and the
  reached prelude compiles cleanly under `-Wall -Wextra`: unused
  parameters whose name starts with `_` (the prelude's capability
  tokens) get `(void)_c;`.
- `fastc prove` reports a minimised counterexample: a disproved
  obligation's inputs are as close to zero as Z3 finds (`amount=1
  balance=0` rather than 19-digit values), at the cost of one extra
  solver query per disproved obligation (#44). The text report names
  functions as written (`account::withdraw`); the JSON `function` field
  keeps the mangled name.
- Docs CI also builds the private-item rustdoc (#134).
- Interval tier (#94): loops run to a fixpoint with widening (to the
  function's constants, then the type's bounds) and one narrowing round,
  so a counted loop's bounds are proven without an `@invariant` and
  without Z3. Loops without invariants are now modelled (Z3 havocs what
  they change; the interval tier infers ranges), so `@ensures`,
  `@assert`s and call sites after and inside them can be proven.
- **Narrow integer arithmetic is at its type's width (#149). This changes
  what some accepted programs compute.** `u8` / `u16` `+ - *`, `<<`,
  unary `-` and `~` wrap at 8 / 16 bits wherever the result is used, as
  documented and as `u32` / `u64` always did. Before, C promoted the
  operands to `int` and the result wrapped only when it was stored,
  returned or passed, so in a comparison, condition, contract clause,
  cast or index it could exceed the type or go negative. For `a = 200`,
  `b = 100` (`u8`), `(a + b) < a` was false and is now true (`a + b` is
  44); `(a - b) > a` for `a = 1`, `b = 2` was false and is now true
  (255); `cast(u32, a * b)` for `u16` `a = b = 65535` was 4294836225 and
  is now 1. Code that stores each result in a variable of its type
  first computes the same as before. `const` initializers and `case`
  labels follow the same rule (`const B: u8 = A + A;` with `A = 200`,
  then `(A + A) / 2`, is 72, not 200). The generated C converts each
  narrow result back to its type (`((uint8_t)(a + b))`). The verifier
  models `u8` / `u16` / `i8` / `i16` arithmetic as bitvector arithmetic at
  the type's width, exactly as the C now computes it, so `u16 * u16` and
  narrow division and negation are modelled; the int-promotion model of
  #94 (unreleased) is gone. A cast of a literal that fits its target
  type is that value.
- **Signed division and remainder trap on `MIN / -1` and `MIN % -1`**, at
  every width (#149), like the other signed overflows. For `i8` / `i16`
  the C used to compute it in `int` and convert back (`-128 / -1` gave
  -128); for `i32` / `i64` it was undefined behaviour in the generated C
  and the verifier had to prove it never happened. It is now part of the
  division's check: a proof of that check must rule out both a zero
  divisor and `MIN / -1`, and code after a division may assume neither
  happened. A refinement that rules out a zero divisor removes only the
  zero check.
- **Shifts are checked** (#149). `<<` and `>>` trap on a count outside
  `[0, width)`, and a signed `<<` traps when the value times `2^count`
  doesn't fit the type, in safe code. Both were undefined behaviour in
  the generated C, although the documentation said invalid shift counts
  trap. A signed `<<` that fits is computed in the unsigned type of the
  same width. `>>` of a negative value stays arithmetic. Shifts and
  bitwise operators are still not modelled by the verifier.
- `usize` is modelled at both of its widths (#94): a proof must hold with
  32-bit and 64-bit `usize`, each wrapping at its width. Both the
  interval and the Z3 tier check both; a counterexample that needs a
  32-bit `usize` (wasm32) carries `"usize_bits": 32`.
- A constant used on the left of arithmetic no longer stops the verifier
  modelling the expression.

### Fixed
- `u16 * u16`, and chains of `u8` multiplications, could overflow C `int`
  in the generated C: undefined behaviour in safe code, found by the
  differential soundness harness under UBSan (#148). A `u16` product is
  now computed in `uint32_t` and converted back to 16 bits, and every
  narrow result is converted back to its type, so no narrow operation
  can overflow `int` (see "Narrow integer arithmetic" under Changed).
- The generated C had undefined behaviour for a shift count outside the
  type's width, a signed `<<` that overflows, and `i32` / `i64`
  `MIN / -1` and `MIN % -1`; all now trap (see Changed).
- Lowering typed arithmetic by its left operand only, and emitted plain C
  (no overflow check) when it didn't know that type, as for a method
  call's result on the left: `p.get() * x`. It now uses the right
  operand's type then, so the overflow check and the narrow conversion
  happen.
- Indexing an array (`at(a, i)` on `arr(T, N)`) had no bounds check in
  the generated C, despite the documentation. It is now checked against
  `N` in safe code, like a slice.
- A negative index of a signed 64-bit type could pass a slice bounds
  check on a 32-bit target (`index >= len` converted the length to the
  index's type). A signed index is now checked as
  `index < 0 || (uint64_t)index >= len`.
- Two calls (or a call and a read of memory it changes) in one C
  expression ran in C's unspecified order: `f(addrm(t)) > g(addrm(t))`,
  `x + bump(addrm(x))`, call arguments and struct-literal fields (#58).
  Operands are now captured into temporaries in order whenever one calls
  a function and another reads memory the call may change, so fastC's
  left-to-right order holds on every C compiler. `has_side_effects` also
  sees calls inside struct literals.
- A root generic struct and a module generic struct with the same name
  (`struct Box[T]` and `mod m { struct Box[T] }`) collided in typecheck
  and mono; generic structs are now qualified like other types (#132).
- Errors from resolve, typecheck, capability, P10 and verification
  passes inside a module file pointed at the entry file. They now name
  the module file, with its snippet, line and column, in the text report
  and in the JSON `span`; `#line` directives name the module file too
  (#42).
- `cargo doc --document-private-items` failed on an unescaped `[10]` in
  a doc comment (#134).
- `incremental::warm_build_hits_cache_and_is_fast` compared wall-clock
  times and flaked under load; it now checks that the rebuild reports a
  cache hit, compiles nothing and writes the same C (#133).
- The integration tests left per-run directories in the system temp
  directory (`fastc_levels_*` and others); they now remove them (#140).
- The discharge pass gave duplicate obligation IDs (a debug assertion)
  when two functions had the same name, which resolve rejects but the
  pass can still be run on; found by the `discharge_no_panic` fuzzer.
- The prelude's `str::contains_str` compared a `usize` with `>= 0`, a
  `-Wtype-limits` warning under `-Wextra`.
- The optionals guide (`documentation/docs/language/optionals.md`) used
  `if let v = o`, which the parser rejects, and unparenthesised
  operators. Its examples now use `if let v = unwrap_checked(o)` and are
  compiled by the doc test (#78).
- `if let x = unwrap_checked(r)` on a `res` emitted C that did not
  compile (it read `.has_value` / `.value`).
- A generic struct literal whose type argument only a non-literal field
  fixes (`return Box { w: x, extra: 7 };` with `x: i64`) compiled to a
  `Box_void` with a `void` field, invalid C (#151). Mono now takes the
  type the context expects (`let`, `return`, assignment, call argument,
  enclosing literal, `some`/`ok`/`err`) or, without one, the field
  values' types (parameters, locals, calls, fields, literals). A literal
  whose type arguments still can't be inferred is a type error. The
  typechecker likewise types a generic literal's fields from the
  expected type, so `ok`/`err`/`some` fields work
  (`return Box { w: err(E_Bad) };` as a `Box[res(i64, E)]`).
- Struct literal fields were never type-checked: a value of the wrong
  type (`S { r: cast(i32, 5) }` for a `res` field) or an unknown field
  was accepted and the C did not compile. Each field value is now
  checked against the field's declared type (with no implicit numeric
  conversion, as everywhere else: an `i64` field takes `cast(i64, 1)`,
  not `1`), and an unknown field is an error.
- `ref(arr(T, N))` lowered to `const int32_t[4]* a`, invalid C (#153).
  Pointers to arrays now use C declarator syntax everywhere
  (`const int32_t (*a)[4]`, `int32_t (*f(void))[3]`, casts, struct
  fields, fn-pointer types, slice elements), and arrays of arrays are
  declared in the right order. Arrays are copied with `memmove` where C
  can't assign them: `let` and assignment of an array, a struct
  literal's array field, and an array parameter, which is now copied on
  entry, so a callee's writes no longer reach the caller's array and
  `addr(a)` points at the array. What C can't express is a type error
  instead of invalid C: returning an array, and an array in `opt`/`res`,
  as a generic type argument or as a function type's return value.
  Index through a reference with `at(deref(a), i)`.
- `cli::flag_int` overflowed (undefined behaviour, reported by UBSan)
  parsing `-2147483648` and any out-of-range value; `json::find_int` and
  `toml::find_int` did the same for `i64::MIN` and values past `i64`
  (#154). They now accumulate in the negative range, so each width's MIN
  parses, and a value out of range (or with more than 20 digits) returns
  the fallback. Encoding `i32::MIN` with `json::int_value` and printing
  `i32::MIN` / `i64::MIN` with `io::print_int` / `io::print_i64` no
  longer negate the minimum, and `io::read_int` treats an out-of-range
  value as a parse failure (it used `scanf("%d")`, undefined there).
- The syntactic tier proved clauses whose literal arithmetic overflows
  `i32` (`(5 * 2147483646) > -11`), so V2 removed the check and its trap
  (#146; found by the differential test).
- Spurious counterexamples (#147): the right side of `&&` / `||` must now
  meet its trap and definedness facts only where it is evaluated (as the
  C does since v1.0), and a model that reads a call's result (or an
  `if let` payload) is reported as inconclusive instead of `disproved`.

## [1.2] - 2026-12-20

Refinement types and loop invariants, spec-quality tooling (`fastc mutate`, `fastc review`), file, directory and process APIs, SHA-256/HMAC and a linear-time regex engine in the prelude, and two batches of correctness fixes. Additive over 1.1 ([VERSIONING.md](VERSIONING.md)), except for the newly reserved prelude names and the stricter checks listed below, such as writes through a read-only `ref` being rejected.

### Added
- Refinement types (#22): `type Port = u16 where self > 0;` and plain
  aliases `type Count = i32;`. Aliases are transparent and program-wide.
  Every flow of a value into a refined type (a `let`, an assignment, a
  `return`, a struct field, a call argument) is an obligation with clause
  `refinement`; an unproven one is checked at that point at runtime, at
  every verification level (V0 included). The verifier assumes the
  predicate of refined parameters, locals and call results. A division by
  a refined value whose predicate rules out zero has no zero check. A
  function with refined parameters also checks them on entry when it can
  be entered other than by a direct call (used as a value, `main`, or
  `--emit-header`). A refined type may only be a parameter, return, local
  or non-generic struct field type.
- `@assert(cond);` statements (#23): an obligation (clause `assert`),
  checked at runtime at V1-V3 unless proven, and a fact for later proofs.
- `@invariant(cond)` on `while` and `for` (#23): each invariant gives two
  obligations, `invariant_entry` and `invariant_preserved`, and is checked
  at the loop head unless both are proven. Loops with invariants are now
  modelled, so `@ensures` on functions with loops can be proven. Loops
  without invariants stay unmodelled.
- `ghost let name: T = init;` (#23): a verification-only local, erased
  from the C unless a kept check reads it. Only `@assert`, `@invariant`
  and other ghost initializers may read it.
- Disproved `@assert`s and refinement flows over parameters come with a
  Z3-confirmed `@requires` suggestion.
- `fastc diff` reports `refinement-weakened` when a refined type's new
  predicate admits a value the old one ruled out, or the refinement is
  removed.
- The verifier reads integer and `bool` constants with literal values, so
  clauses, invariants and predicates over constants can be proven.
- `docs/rfcs/0000-refinements-invariants.md`, a language page on
  refinement types and invariants, and cookbook recipes 18 and 19.
- Whole-file I/O in `mod fs` (#66): `read_bytes`, `read_bytes_max`,
  `read_to_str` (need `CapFsRead`; reads above `fs::read_limit()`,
  64 MiB, fail with `TooLarge` before allocating) and `write_bytes`,
  `write_str`, `append_bytes`, `append_str` (need `CapFsWrite`). Paths
  are `ref(Str)`; a path with a NUL byte fails with `InvalidPath`
  instead of being truncated.
- Directories and metadata in `mod fs` (#67): `list_dir` (names sorted by
  byte value, without `.` and `..`) and `stat` / `is_dir` (symlinks are
  reported, not followed) need `CapFsRead`; `create_dir`, `remove_dir`
  (empty directories only), `remove_file` and `rename` need
  `CapFsWrite`.
- Error reporting for fs and proc: `res` values cannot be inspected yet,
  so these functions return `opt` / `bool`, and `fs::last_error()` /
  `proc::last_error()` give the reason as `enum FsError` / `enum
  ProcError` (`FsError_NotFound`, `FsError_PermissionDenied`, ...).
  `fs::error_message` uses the POSIX `strerror` wording for the common
  errors, so messages match `perror`.
- Standard streams in `mod io` (#73): `read_byte`, `read_line` (strips
  `\n` / `\r\n`, returns long lines whole), `read_all` /
  `read_all_max`, `print_str`, and stderr output with `eprint`,
  `eprintln`, `eprint_str`, `eprintln_str` and `eprint_i64`. Like
  `io::println`, they need no capability; the capabilities guide has a
  new "Standard streams" section explaining why.
- `mod proc` (#68): `proc::run` and `proc::output` / `output_max` start
  a program with an argv array through `posix_spawnp` (no shell, so
  arguments are passed literally), wait for it, and report the exit
  status and terminating signal separately (`ProcStatus { code, signal
  }`). `output` captures stdout up to `proc::output_limit()` (64 MiB).
  All need `CapProcSpawn`. On wasm32-wasi every call fails with
  `ProcError_Unsupported`.
- Runtime helpers for the above in `fastc_runtime.h` (`fc_fs_*`,
  `fc_stdin_*`, `fc_stderr_*`, `fc_proc_spawn`), building with `-std=c11
  -Wall -Werror` on gcc and clang and with `zig cc` for all eight
  cross-compile targets.
- Examples: `fs_cap_demo.fc` now copies a file; new `dir_walk_demo.fc`,
  `grep_lite.fc` and `proc_demo.fc`. Tests in
  `crates/fastc/tests/stdlib_io.rs`.

- `fastc mutate [FILE] [--function F] [--max N] [--jobs N] [--json]
  [--fail-on-survivors]` (#60): contract mutation testing. It mutates
  the body of every function whose `@ensures` are all proven, with seven
  deterministic operators (`flip-comparison`, `constant` +/-1,
  `swap-add-sub`, `replace-operand`, `drop-statement`,
  `negate-condition`, `return-parameter`), and re-proves that function
  for each mutant. A mutant whose `@ensures` still verify is a spec gap,
  reported with its diff and the clauses that still hold. Mutants that
  no longer compile (`stillborn`) or whose `@ensures` become `runtime`
  or `unknown` (`inconclusive`) are not counted. The score per function
  is killed / (killed + survived). Mutants are proved in parallel through
  the function-level proof cache. Loops with `@invariant` are mutated
  like other code (specifications are not); a mutant is also killed when
  an `@assert`, invariant or refinement flow of the function becomes
  disproved. JSON schema `fastc.mutate.v1`.
- `fastc review [FILE] [--since REF] [--json|--markdown]` (#61): a
  reviewer manifest. Per function: signature, capabilities,
  `@requires` / `@ensures` as canonical source with each obligation's
  ID, status and tier, call-site obligations and verification level.
  With `--since`, only the functions whose signature, contract,
  capabilities or `@verify` changed since a git ref, flagged
  `ensures-weakened` / `requires-strengthened` (breaking) or
  `ensures-strengthened` / `requires-weakened`, plus removed functions
  and new capability grants. Also lists refined types (flagged
  `refinement-weakened` / `-strengthened` with `--since`) and each
  function's `@assert`, invariant and refinement-flow obligations.
  Deterministic output; JSON schema
  `fastc.review.v1`.
- MCP tools `mutate` and `review` (eight tools in all).
- `fastc::prove_functions`: check a source and prove selected functions
  only, without lowering to C.
- Docs: `cli/mutate.md`, `cli/review.md`, the cookbook recipe "Is my
  spec strong enough?", a skill section on both commands, and a mutation
  step in the agent-bug showcase (`spec.fc`).
- `mod crypto` in the prelude (fastc-core-crypto-primitives, #65):
  `sha256` (FIPS 180-4) and `hmac_sha256` (RFC 2104), both returning a
  32-byte `Vec[u8]`; streaming `Sha256` / `sha256_new` / `sha256_update`
  / `sha256_finish`; `constant_time_compare(a, b)`, whose running time
  depends only on the two lengths; and `random_bytes(c: ref(CapRand),
  n)`, which reads OS entropy through `rand::fill_bytes`. Written in
  fastC, with no new runtime C. Passes the NIST SHA-256 examples
  (empty, `abc`, the 448- and 896-bit messages, one million `a`s) and
  RFC 4231 test cases 1 to 7. **Not audited**, side-channel resistance
  is best effort (a C compiler may in principle reintroduce
  data-dependent branches), and production secrets should go through
  libsodium via FFI; see `fastc-core.md` and THREAT_MODEL.md.
- `mod regex` in the prelude (fastc-core-regex, #65): a Thompson-NFA /
  Pike-VM engine with `compile` (returns `opt(Regex)`), `check` (error
  code and offset), `error_message`, `is_match`, `find`, `find_at`,
  `find_all` and `release`, and the `Regex`, `Match` and `RegexError`
  types. Syntax: literals, `.`, classes `[a-z]` / `[^...]`, `^`, `$`,
  `*`, `+`, `?`, `|`, `(...)` and escapes; no backreferences, `{n,m}`,
  lazy quantifiers or `\d`-style classes. `is_match` and `find` run in
  O(n * m) time: `(a*)*b` against ten million `a`s takes about half a
  second. Match spans follow Python's `re.search` / `re.finditer`, and
  2 194 cases are checked against Python (`scripts/gen_regex_cases.py`);
  the one known difference is the end of a match when a repeated group
  can match the empty string.
### Changed
- `discharge.json` and `fastc prove` have four new `clause` values:
  `assert`, `invariant_entry`, `invariant_preserved` and `refinement`. V3
  requires all of them to be proven.
- The function-level proof cache key includes the refinements a function
  depends on and the values of constants (format `fastc-fn-proof-v3`, so
  existing entries are recomputed once).
- The `wc` port (`examples/porting/wc`, and the porting guide) uses
  `fs::read_bytes_max`, `io::read_byte` and `io::eprint` instead of
  `extern` `fopen`/`getc`/`getchar`/`access`/`perror`: it has no
  `extern` and no `unsafe`, and its `CapFsRead` is now checked by the
  compiler. Its output still matches the C original, now also for an
  unreadable file.
- New prelude names that user code can no longer declare at the top
  level: `FsError`, `FileKind`, `FileStat`, `ProcError`, `ProcStatus`,
  `ProcOutput` and `mod proc`.
- `crypto` and `regex` are new prelude module names, so a user module
  with either name is now a redefinition error. Their types are module
  types (`use regex::Regex;`), so a user's own root `struct Regex` or
  `struct Match` is unaffected.

### Fixed
- A struct declared inside a `mod` with a generic field type
  (`struct S { v: Vec[u32] }`) emitted the field as `void v;`, so
  accepted code produced invalid C: struct monomorphization rewrote the
  field types of root structs only. Module structs, at any depth, are
  now rewritten too.
- Field access through a reference (#126): `v.len` on `v: ref(Vec[u8])`
  (or any `p.f` with `p: ref(T)` / `mref(T)`, in a body or a contract,
  through nested fields, call results and `if let` bindings) emitted
  `v.len` instead of `(*v).len`, so accepted code produced invalid C.
  Field access now auto-dereferences one `ref`/`mref`. A store through a
  `ref` or `raw` pointer (`p.x = 1`, `deref(p) = 1`, `at(p.a, i) = 1`
  with `p: ref(T)`) is now a type error instead of a C compile error.
- A root type and a module type with the same name (#124): typecheck
  keyed structs and enums by bare name, so `struct S` and
  `mod m { struct S }` collided and the program got a spurious type
  error. The resolver's path-qualified names (`m::S`) are now applied
  before typecheck, and typecheck keys types by them; passing a root `S`
  where `m::S` is expected is a type error that names both.
- Methods on types declared inside a `mod` (#125): impl blocks inside a
  module were never lifted to functions, so every call to their methods
  was rejected by typecheck. They are now lifted into the module and
  callable from inside and outside it, including trait impls used by
  generic functions (`math::min` on a module type, whose instantiation
  also used to get a `::` in its C name).
- `fastc fmt --check` rejected files with CRLF line endings (#122), so
  every file failed on a Windows checkout. Line endings are no longer
  part of the format: a file whose first line ends in CRLF is checked
  and written with CRLF, any other with LF. `fmt --output-format json`
  escapes `\r`.
- `fastc prove` (and `compile --prove`, `compile`, the MCP `prove` tool)
  left untracked `.fastc/` cache directories next to the proved file
  (#128). The proof caches are now rooted at the project directory (the
  one holding `fastc.toml`), or, for a file outside any project, at
  `fastc/proofs` in the user cache directory. `fastc new` writes a
  `.gitignore` that ignores `.fastc/` at any depth. A library
  `ProveRequest` with `cache_root: None` now skips the on-disk cache
  instead of using the file's directory.
- C name hygiene beyond glibc (#57 follow-up): a fastC function or type
  named like a macOS / BSD libc extension the runtime's headers declare
  there (`heapsort`, `mergesort`, `fls`, `strnstr`, `getprogname`,
  `reallocf`, `strtonum`, ...) is now renamed (`fc_user_...`) on every
  host, like the glibc names already were. An `extern "C"` declaration
  of one still gets its own prototype.
- Obligation IDs are unique within a report (#107). Two obligations of
  one function with the same ID (two calls `f(x); f(x);` with the same
  substituted goal, or two identical clauses) were indistinguishable;
  the k-th repeat now gets the ID of `<id>#k`, so the first keeps its ID
  and IDs stay stable under unrelated edits.
- Call-site obligations whose arguments are caller locals, in a caller
  whose body is not modelled (#120): a local that is declared once,
  never assigned and initialised without calls is replaced by its
  initialiser, so the call site can be proven; any other local is
  reported as "the argument depends on the local `x`, whose value at the
  call is not known" instead of an encoding error.
- No false "disproved" from a guard the verifier cannot encode (#127).
  An inert branch condition with an atom VIR cannot lower (a `const`
  whose value is not a literal, a field) no longer leaves the whole body unmodelled: the atom becomes an
  unknown boolean, so the encodable guards still count, and a model that
  may depend on it is reported as inconclusive (`runtime`), never as a
  counterexample. In a caller whose body is not modelled, a guarded call
  (or one after a `return`) is inconclusive rather than disproved from
  the caller's `@requires` alone.

## [1.1] - 2026-12-19

The first verification release: `fastc prove`, counterexamples, verified repair suggestions, verification levels, path-sensitive proofs and a proof cache, plus correctness fixes and new standard-library modules. Additive over 1.0 ([VERSIONING.md](VERSIONING.md)), except for the newly reserved prelude module and type names and the stricter contract-expression checks listed below.

### Added
- Proof obligations as an API (#12, #14): every `@requires`, `@ensures`
  and call-site obligation has a stable ID (`PO-` + 10 hex digits of
  sha256 over the function, clause kind and canonical clause text), so
  reordering clauses or editing unrelated code keeps it. Reports carry
  the goal, and a disproved obligation carries a counterexample.
- `fastc prove` and `fastc obligations` (#16): prove or list a file's
  obligations (default: the project's `src/main.fc` or `src/lib.fc`),
  with `--function` (`account::withdraw` or `account__withdraw`),
  `--unresolved`, `--budget` and `--output-format json`. `fastc prove`
  exits 1 if an obligation is disproved.
- MCP `prove` tool (#17), with `function` and `unresolved` arguments.
  Six tools in all; the server's `instructions` point at the
  check-then-prove loop.
- Verified repair suggestions (#15): a disproved `@ensures` can come with
  a candidate `@requires` that Z3 checks makes the postcondition hold.
- Bit-precise SMT encoding (QF_BV, #13) with the trap-aware overflow
  facts of the generated C, so a proof holds for the C that is emitted.
- Verification levels V0-V3 (#18). V0: contracts unchecked. V1: every
  contract checked at runtime; discharge reports but never removes a
  check. V2 (default): proven checks are removed, and the rest stay as
  runtime checks. V3: every `@ensures` and call-site obligation must be
  proven, or the build fails with one diagnostic per unproven obligation
  giving its ID, function, goal, status, and counterexample or suggested
  `@requires`.
- `[verification]` in `fastc.toml`: `default = "V2"`, `release = "V2"`,
  `allow_unknown = false`. V3 is opt-in (`release = "V3"`, `--level V3`,
  `@verify(V3)`). Path-sensitive verification (#20) has shipped, so the
  `release` default can now move to V3; that is a separate change. Unknown
  keys and invalid levels are rejected.
- `--level V0..V3` on `fastc compile`, `fastc build` and `fastc prove`.
  `fastc prove --level V3` exits non-zero on anything unproven.
- `@verify(V3)` on a function raises that function's level only.
- `discharge.json` entries carry `level` and `runtime_check`.
- Contract clauses are typechecked (#19). A clause must be a `bool`
  condition over the parameters (and `result` in `@ensures`), with the
  body's typing rules, so `@requires(x + true)` and unknown names are
  compile errors. An integer literal takes the type of the operand it
  meets (`balance >= 0` for an `i64`) and must fit it (`n > -1` for an
  unsigned `n` is rejected, since C would compare against `UINT_MAX`).
- The typechecker returns a typed side table (`TypeChecker::take_types`),
  keyed by function and expression span, which verification uses.
- Verification IR (VIR, #20; `crates/fastc/src/vir/`, specified in
  `docs/vir.md`): a typed, loop-free IR built from the typed AST for
  verification only (the C backend is unchanged). Weakest-precondition VCs
  over `if`/`else`, `let`, assignments to locals, calls and multiple
  returns, so branch conditions are assumptions and every `return` must
  satisfy each `@ensures`. `abs` and `pick_larger` in
  `examples/ensures_demo.fc` are now proven; a false `@ensures` on a
  branchy body is disproved with a counterexample that is a real execution.
- Call-site obligations assume the enclosing branch conditions and
  assignments when VIR models the caller: `if (x > 0) { f(x); }` now
  passes V3 for `f` with `@requires(x > 0)`.
- Suggested `@requires` for disproved `@ensures` (#15) now cover branchy
  bodies, and are offered only when satisfiable with the existing
  `@requires`.
- Interval tier (#21) between the syntactic tier and Z3: an interval
  analysis over VIR, with branch narrowing and the same trap and
  undefined-behaviour rules. It needs no solver. Proofs report
  `"tier": "interval"`. `discharge.json` has a `"tiers"` count, and the
  `fastc prove` summary splits proofs by tier. On `examples/` it proves 1
  of the 3 obligations Z3 proves (`abs`).
- Function-level proof cache (#26) in `.fastc/cache/queries/discharge/`.
  An unchanged function reuses its obligation records (status, tier,
  counterexample, suggestion, level) without encoding or running Z3. The
  key covers the function's canonical source and contracts, its callees'
  signatures and contracts, the verification level, the solver setup and
  the compiler identity, so editing a function re-proves only it and the
  callers whose callee contracts changed. The key also covers the
  typechecker's types for the function's expressions, so a struct field
  or const that changes type elsewhere re-proves it. Functions with no
  obligations are not cached. A warm `fastc prove` starts
  no Z3 process.
- Spec-weakening detection in `fastc diff` (#25). For functions in both
  versions it reports `ensures-weakened` (the new `@ensures` don't imply
  an old clause) and `requires-strengthened` (the old `@requires` don't
  imply a new clause). With Z3 the implications are checked bit-precisely
  over VIR, with discharge's trap rules (when both versions typecheck),
  and come with a counterexample; equivalent rewrites are not flagged.
  Without Z3, a removed or changed clause (including `<` loosened to `<=`)
  is flagged and marked `syntactic`. Findings appear in the markdown and
  JSON (`spec_weakened`) output and in the MCP `diff` tool, which also
  takes `format` and `deny_weakening`. `--deny-weakening` exits 1 on any
  finding, for CI and agent guardrails.
- Agent Skill `skills/fastc/` (#28, #5): writing fastC with capabilities
  and contracts, and the proof loop (`fastc prove --output-format json`,
  read each counterexample and suggestion, fix the code or add the
  `@requires`, never weaken a contract without asking). Validated in CI
  by `scripts/check_skill.py`: frontmatter, links, every `fastc` command
  and flag against `--help`, every fastC snippet compiles, and the worked
  examples prove or are disproved as stated. Scaffolded `AGENTS.md`
  points at the proof loop and the skill.
- Agent-efficiency benchmark (#29): `benchmarks/cross-lang/first-compile/run.py`
  gains `--mode verify` (pass = compiles, nothing disproved by
  `fastc prove`, required contracts intact; obligation counts by status
  recorded), `--repair N` (feeds compiler errors or the prove JSON back
  for up to N turns), token usage for every provider, a configurable
  `OLLAMA_API_URL` (no key for localhost), `--ollama-model NAME=ID`, and an
  offline `--dry-run` fake model with tests. `summarize.py --verify`
  reports tokens per verified function, repair iterations,
  % auto-discharged and time to pass. The README adds a sample-size note
  on the "12/12 on T1" claim (N=3 per model).
- Performance budgets on a generated ~10K-line fixture (#30):
  `fastc bench` gains `check_incremental`, `prove_incremental` and
  `peak_rss` modes, `target_mb`, `fixture`, and warn-only budgets
  (`enforce = false`). Measured locally: incremental check 11-32 ms
  (target 50 ms), peak RSS without Z3 62-70 MB (target 128 MB), and
  incremental `fastc prove` 133 ms at best (target 100 ms, warn-only
  until it meets it). The budget workflow installs z3.

### Changed
- `fastc bench` JSON results report `unit`, `target`, `measured` and
  `all_runs` instead of `target_ms`, `measured_ms` and `all_runs_ms`.
- A failed runtime contract check prints its obligation ID:
  `fastc: contract violated: PO-ee7497a65d: @ensures(result >= 0) in account::withdraw`,
  the same ID `fastc prove` reports.
- `fastc --help`, the scaffolded README and `AGENTS.md`, the quick start
  and the installation page use `fastc prove` / `fastc obligations`
  instead of `fastc compile --prove --discharge-output=-`.
- Bodies VIR doesn't model (loops, `switch`, `unsafe` blocks, taking an
  address, ...) report why in the obligation's reason.
- `ContractObligation::body_result_expr` is replaced by `vc`, the VIR query
  (or why the clause could not be encoded).
- `fastc diff --format json` is printed by a JSON serializer: same
  fields, keys in alphabetical order.
- `fastc build` runs the Z3 tier at V2 and above whenever `z3` is on
  `PATH` (before, project builds never ran it). Without Z3, V2 prints a
  one-line warning and V3 fails with an "install z3" error. The build
  cache key now includes the level and whether Z3 is available.
- `fastc prove --function` matches call-site obligations of functions
  inside modules (it used to compare against the module name).
- `--strict` help text says it only concerns Power-of-10 rules.
- Contracts on prelude functions are library obligations: discharge
  skips them, so their runtime checks always stay in the generated C,
  and they never appear in `discharge.json`, `--discharge-output`,
  `fastc prove` or a V3 gate. A V3 build of a program that uses
  `base64` or `uuid` is judged on its own contracts only. Call-site
  obligations at the program's own calls into the prelude are kept.

### Fixed
- `fastc prove` / `fastc obligations` and the MCP `prove` tool now use the
  SMT cache when given a bare file name (`fastc prove main.fc`); before,
  the cache was skipped and every run re-ran Z3 on every obligation.
- Soundness of the SMT tier (#20). Each of these could prove a clause that
  fails at runtime:
  - `MIN / -1` was not required to be proven absent. fastC doesn't check
    it (C leaves it undefined), so it must now be proven not to happen.
    Negating the minimum is treated the same way, although v1.0 (#40)
    traps it at runtime; that costs proofs, never soundness.
  - `u8`/`u16` arithmetic was modelled as wrapping at 8/16 bits. C computes
    it in `int`, so it is no longer modelled.
  - Overflow facts on the right of `&&` / `||` were assumed even when that
    side is never evaluated.
  - An `@ensures` over a parameter assumed the entry `@requires`, even when
    the (unmodelled) body changes the parameter before `return`.
  - Call-site obligations in a caller that reassigns or shadows a parameter,
    or that sit in an `unsafe` block, assumed the parameter's entry value.
  - Integer literals in contracts were 64-bit in the solver but `i32` in the
    generated overflow checks.
- A user function named like a prelude function (`byte_at`, `len`,
  `push`, ...) compiled to a call to the prelude's function. The
  resolver now records the item every name binds to, and mono and
  lowering use that binding instead of re-resolving bare names through
  a whole-program table: the user's own scope always wins (#118).
- An unqualified call inside a qualified call's arguments
  (`base64::f(x, std_alphabet())` in `mod base32`) resolved in the
  callee's module; it now resolves in the caller's (#114). The same
  fix makes `inner::f()` inside `mod outer` and enums, variants and
  `case` labels declared inside a module lower to the right C names.
- Two glob imports bringing different items in under one name
  (`use a::*; use b::*;` then `h()`) silently picked one; using such a
  name is now an "ambiguous name" error. An item declared in the scope,
  or an explicit `use`, still takes precedence over a glob import.
- `@noalloc` and `@purity(pure)` follow calls by the item they bind to:
  allocating through `vec::push(...)` is now caught, and a user's own
  function named `alloc` or `println` is no longer mistaken for the
  prelude's.
- A method call on an `if let` binding emitted a call to a function
  named after the variable (`v_eq(...)`), which is not C (#115). Mono
  now types the binding from the `opt` / `res` it unwraps, and also
  types generic, method and function-pointer call results. A method
  call whose receiver it still can't type, or on a temporary
  (`mk().get()`, which took `&` of an rvalue), is now a compile error
  instead of invalid C.
- A function-pointer type whose parameters or result mention a struct
  was emitted before the struct's typedef, which is not C.
- Contracts accepted `old(x)`, `len(s)` and other calls, which produced
  invalid C or ran the call during the runtime check, and never resolved
  their names, so an undefined name or `result` in `@requires` reached
  the C compiler (#119). Contract expressions are now resolved and kept
  to a checkable subset: parameters, constants, `result` (in `@ensures`
  only), fields (`s.len`), `at(...)`, casts and operators. Calls,
  including `@purity(pure)` ones, and `old(...)` are rejected with a
  diagnostic that names the supported form.
- `compile --discharge-output` wrote an empty report when the global
  build cache had the C; a compile that writes the report now always
  runs the pipeline (#116).

### Documentation
- `docs/contracts.md` no longer claims release builds turn contracts
  into `__builtin_assume`: the runtime checks stay in every build, and
  only proven obligations lose theirs. The predicate sublanguage lists
  what 1.x accepts, rejects and has not implemented yet (#121, #119).
- `fastc diff` compares every function, private ones included, not only
  `pub` ones; its docs said otherwise (#121).
- Contracts cookbook (`language/contracts-cookbook.md`): 17 recipes,
  each with a compiling example and the verdict the 1.x verifier
  reaches (proven by the syntactic, interval or SMT tier, disproved with
  a counterexample, or runtime-checked), noting where 1.0 differs, plus
  how to read `discharge.json` and what is new since 1.0 (#79).
- Porting guide (`examples/porting-c-utility.md`): a `wc` clone ported
  from C, with sources and fixtures in `examples/porting/wc/` and a
  test that builds both and diffs their output (#75).
- Capability audit walkthrough (`language/capability-audit.md`):
  reviewing a PR that adds `CapNetConnect` with `fastc check`,
  `caps.json`, `fastc diff`, `fastc explain` and `fastc context`, with
  the example in `examples/capability-audit/` (#77).
- CI now compiles every `fastc` code block on these three pages and
  checks the discharge verdicts, runtime messages and tool outputs they
  show (`doc_guides`, `porting_wc` and `capability_audit` tests). This
  is a first step towards checking every page (#78).

### Standard library
- **`base64`, `base32` and `hex` prelude modules** (RFC 4648, refs
  [#65](https://github.com/fastc-lang/fastC/issues/65) and
  [fastc-core-base64#2](https://github.com/fastc-lang/fastc-core-base64/issues/2)):
  standard and URL-safe base64, base32 and base32hex (padded and
  unpadded), and hex. Encoders take `ref(Vec[u8])` and return `Str`;
  decoders return `opt(Vec[u8])` and reject bad alphabet, bad padding,
  truncated input and non-canonical trailing bits. The encoders carry
  `@ensures` output-length contracts, e.g. `4 * ((n + 2) / 3)` for
  base64. Tested against the RFC 4648 §10 vectors.
- **`uuid` prelude module** (refs #65): `v4` takes its 122 random bits
  from OS entropy through `CapRand` (`rand::fill_bytes`) and sets the
  RFC 4122 version and variant bits (both `@ensures` clauses); `parse`,
  `format` (canonical lowercase `8-4-4-4-12`), `nil`, `is_nil`, `equal`,
  `version`.
- **OS entropy behind `CapRand`** ([#117](https://github.com/fastc-lang/fastC/issues/117)):
  new `rand::fill_bytes(c, buf, n)` and `rand::random_bytes(c, n)` read
  `getrandom(2)` on Linux, `arc4random_buf(3)` on macOS and the BSDs,
  and `random_get` on WASI, and trap if there is no source.
  `rand::next_u32` is still the 32-bit LCG and is documented as not
  cryptographically secure. It is now seeded from OS entropy on first
  use unless `rand::seed` was called, so unseeded runs no longer repeat;
  seeded streams are still reproducible.
- **`time` additions** ([#72](https://github.com/fastc-lang/fastC/issues/72)):
  `now_ms` and `monotonic_ns` (both `CapTimeRead`), a millisecond
  `Duration` (`from_secs`, `from_millis`, `as_secs`, `as_millis`,
  `duration_add`, `duration_sub`, `between`), and pure RFC 3339
  `format_iso8601` / `parse_iso8601` with `Z` and `+HH:MM` offsets.
- The prelude now defines the top-level types `Uuid` and `Duration`,
  and the modules `base64`, `base32`, `hex` and `uuid`. A program that
  declares its own `struct Uuid`, `struct Duration` or one of those
  modules gets a redefinition error and must rename it.
- The standalone `fastc-core-base64`, `fastc-core-uuid` and
  `fastc-core-time` repositories still contain no code; only the
  prelude has these modules.

## [1.0] - 2026-12-19

The first tagged release. The stable surface and the stability
commitment are in [docs/v1.0.md](docs/v1.0.md); what the guarantees mean,
and their known limits, are in [THREAT_MODEL.md](THREAT_MODEL.md).

### Language
- Functions, structs, enums with payloads, `impl` blocks, traits with
  default methods and generic bounds, and built-in `Eq`/`Ord`/`Copy`/
  `Drop`/`Hash`/`Clone`.
- Monomorphized generics, closures with literal captures, and modules
  (`mod` / `use`).
- Capability-typed I/O: `CapFsRead`, `CapNetConnect` and the others are
  minted only by `caps::init()` in `main`.
- `@requires` / `@ensures` contracts with three-tier discharge
  (syntactic, opt-in Z3 via `--prove`, runtime trap), and a
  `discharge.json` report.
- Annotations: `@mem`, `@panics`, `@purity`, `@complexity`, and
  module-level headers.
- Power-of-10 rules at three safety levels.

### Tooling
- `compile`, `check`, `build`, `run`, `new`, `init`, `fmt`, `fix`,
  `explain`, `context`, `diff`, `cert-report`, `bench`, `target`,
  `add`, `fetch`, `lock` and `mcp`.
- Structured JSON output for agents, including the error envelope for
  `compile` and `check --output-format json`.
- Cross-compilation to eight targets via `zig cc`.
- Vendor-first dependencies pinned by sha256; release binaries signed
  with cosign keyless and covered by SLSA L3 provenance.

### Standard library
- Prelude modules: `math`, `mem`, `io`, `log`, `json`, `toml`, `cli`,
  `http`, `time`, `env`, `fs`, `rand`, `caps`, `vec`, `hashmap`, `str`.
- Six of the planned `fastc-core` modules (`cli`, `log`, `json`, `toml`,
  `http`, `time`; `time` has only `now`) are available through the
  prelude. The eleven `fastc-core-*` repositories, tagged `v0.1.0`,
  contain no code yet; `base64`, `uuid`, `regex`, `crypto-primitives`
  and `sqlite` are not implemented ([#65](https://github.com/fastc-lang/fastC/issues/65)).

### Fixed before release
- **Soundness:** the Z3 tier proved contracts about unsigned
  arithmetic using unbounded-integer reasoning, although unsigned
  arithmetic wraps. Such obligations now keep their runtime check.
- Every fastC program failed to compile on Linux (glibc hid the POSIX
  declarations used by the runtime header under `-std=c11`).
- `fastc build` never ran contract discharge, and functions inside
  `mod` blocks were never discharged.
- `--no-prove` did not disable the syntactic tier as documented.
- Signed negation (`-x`) was not overflow-checked, so `-INT32_MIN` was
  undefined behaviour in the emitted C. It now traps, like signed
  `+`, `-` and `*`.
- The project build cache could serve one project's C to another with
  identical sources in a different directory (wrong `#line` paths), and
  cache files were written non-atomically, so parallel builds could read
  a truncated file. Keys now include the project location (outside
  `--reproducible`), and every cache write is atomic.
- Evaluation order and count in the emitted C. Runtime checks and
  temporaries hoisted out of an expression ran even where fastC would
  not evaluate it, causing spurious traps and stale values:
  - the right operand of `&&` / `||` was checked unconditionally, so
    `(y != 0) && ((x / y) > 1)` trapped when `y` was zero;
  - the checks and temporaries of a `while` condition (any `&&`/`||`,
    or a checked `+ - * / %`) ran once, before the loop, so later
    iterations tested a stale value or skipped the check;
  - `for` loops and `defer` blocks were silently dropped from the
    output. They are now lowered, including `continue` running the
    step and defers running on `return`, `break` and `continue`;
  - a call hoisted out of a later operand ran before an earlier
    argument or operand was read, and a call used as a divisor or as a
    slice index was evaluated twice.
- The build caches were keyed on the version string only, so a compiler
  rebuilt from source could be served C emitted by an older build. They
  now key on the compiler binary's identity too.
- CI had never passed. It now runs on Linux, macOS and Windows, with an
  MSRV job, cargo-deny and a committed `Cargo.lock`.
- Cleared all open security advisories (vite in the playground
  frontend; git2).
- **Data loss:** `fastc fmt` (and `fastc fix`, which runs it) deleted
  every function attribute: `@requires` / `@ensures` contracts,
  `@panics`, `@purity`, `@mem`, `@complexity`, `@noalloc`, `@nodiverg`,
  `@pure` and `@test`. It also dropped generic parameters, the trait of
  `impl Trait for Type`, `//!` module headers, `test { }` blocks, `pub`
  modifiers, doc comments on enums, consts, traits and impls, and every
  comment after the first item; it printed hex/binary/octal literals in
  decimal, and wrote output that no longer parsed for `void` functions,
  `if let` and whole-number float constants. The formatter now
  reproduces everything the parser accepts, keeping attribute order, and
  a round-trip test over every example and the prelude checks that
  formatting changes neither the AST, the code tokens nor the comments.
- An installed `fastc` could not build anything: the generated C
  includes `fastc_runtime.h`, which was only found inside a source
  checkout. The header is now built into the binary and written next to
  the generated C (`build/`, or next to `compile -o FILE`).
  `FASTC_RUNTIME` overrides it and `compile --no-runtime-header` skips
  it. The header now lives inside the crate, so `cargo publish` works
  (#47); `runtime/fastc_runtime.h` is a copy kept identical by a test.
- `fastc add` and git dependency fetches failed on every https URL
  ("no TLS stream available"): the git2 0.21 upgrade lost its `https`
  feature.
- `fastc check` skipped the capability rules that `compile` enforces
  (fabricated capabilities, `caps::init` outside `main`), `@noalloc`,
  annotation and module-header checks.
- `fastc build` and `fastc run` printed "Multiple errors occurred"
  instead of the diagnostics. Errors in module files now point at the
  module file.
- `fastc run` always exited 0. It now exits with the program's code
  (128 + signal number when killed, so 134 on abort).
- A failed runtime contract aborted silently. It now prints
  `fastc: contract violated: @ensures(...) in fn`, and other runtime
  checks print a one-line reason.
- `fastc mcp` answered the `notifications/initialized` notification
  with an error, had no `ping`, and hard-coded `protocolVersion`. It
  now negotiates the protocol version, reports tool failures with
  `isError`, and returns `-32602` for unknown tools.
- Diagnostics print fastC type names and give hints for common first
  mistakes (missing capability argument, implicit numeric conversion,
  bare string literals, untyped or `mut` lets, C-style `int main`,
  chained operators, names that live in a module); JSON diagnostics
  carry line and column.
- `fastc new` pointed at `make` and its `AGENTS.md` at a non-existent
  `fastc-mcp` binary. It now suggests `fastc run`, scaffolds a hello
  world and documents `fastc mcp`.
- Docs: Rust 1.89 (not 1.70), an accurate quick start, no
  `-I /path/to/runtime`, and MCP client setup for Claude Code, Codex
  CLI, Gemini CLI, VS Code, Cursor and OpenCode (#3).
- **Accepted programs always emit valid C.** Several programs that
  `fastc compile` accepted produced C that `cc -std=c11 -Wall -Werror`
  rejected. A new integration test now compiles every example,
  benchmark, demo asset and `fastc new` scaffold (plus regression
  programs) with every installed C compiler, checking both the `.c` and
  the `--emit-header` header. Fixed along the way:
  - `const` items were never emitted, so any use was an undeclared
    identifier. They are now `static T const` declarations with folded
    initializers, scoped by module, and usable in `case` labels and
    array sizes. The typechecker now checks a const's value against its
    declared type and range (`const B: u8 = 300;` is an error).
  - User functions, types, enum variants and consts named like a C
    library or POSIX symbol (`fn pow`, `fn div`, `fn read`, `struct
    stat`) clashed with the system headers (#57). Locals, parameters and
    fields named like a C keyword or macro (`int`, `errno`, `EOF`) broke
    too. Such names are now emitted with an `fc_user_` prefix; all other
    names, `extern "C"` names and `main` are unchanged.
  - `res(T, E)` instantiations were reconstructed from a name string
    split at the first `_`, giving fields like `int32 ok; t_E err;`.
    `opt`/`res`/`slice` structs over pointers, nested generics or user
    types also used undefined names or came before their payload type.
  - `some(x)` whose payload type the lowering couldn't infer emitted
    `opt(void)`, which C rejects (`field has incomplete type 'void'`); it
    now takes its type from the context. Writing `opt(void)`,
    `res(void, E)`, `res(T, void)`, `slice(void)`, `arr(void, N)`, or a
    variable, parameter, struct field or const of type `void`, is now a
    type error with a hint.
  - Unused locals (`let _t = f();`), set-but-unused locals, `if ((a ==
    b))`, and non-void functions ending in an exhaustive `switch` failed
    under `-Wall -Werror`.
  - `extern "C"` functions and `opaque` types from third-party libraries
    were never declared, and libc functions declared with `raw(u8)`
    parameters tripped `-Wpointer-sign`.
  - `bytes("...")` emitted a placeholder instead of a slice; string
    literals with non-ASCII characters used Rust escapes C doesn't have.
  - Generated headers lacked struct forward declarations, the runtime
    include and a valid include guard for file names starting with a
    digit.

### Policy
- Versioning is formally MAJOR.MINOR: no patch releases, bug fixes ship
  in the next minor, and tags are `vMAJOR.MINOR` ([VERSIONING.md](VERSIONING.md)).
  `fastc --version` prints `fastc 1.0`.
- [DIRECTION.md](DIRECTION.md) states what fastC is, what it will not
  become, its design principles and roadmap, and how decisions are made.
  Language changes go through RFCs ([docs/rfcs/](docs/rfcs/)).
- **Documentation overclaimed the standard library.** The README, the
  fastc-core docs page and the `fastc-core-*` package READMEs described
  eleven `fastc-core` packages as shipping with v1.0, with the prelude as
  their implementation. In fact the eleven repositories contain no code;
  `cli`, `log`, `json`, `toml` and `http` work through the prelude, `time`
  offers only `now` (the documented `now_ms`, ISO 8601 and `Duration`
  are planned, [#72](https://github.com/fastc-lang/fastC/issues/72)), and
  `base64`, `uuid`, `regex`, `crypto-primitives` and `sqlite` are not
  implemented anywhere ([#65](https://github.com/fastc-lang/fastC/issues/65)).
  The claims are corrected and each page now carries its status.

### Requirements
- Rust 1.89 or later to build the compiler. A C11 compiler to build
  output. Z3 is optional, for `--prove`.
- Generated C targets POSIX systems; Windows output is not supported
  yet.

## [0.1.0] - unreleased prototype

### Added
- Initial release
- Lexer with all FastC tokens
- Recursive-descent parser
- Name resolution
- Type checking with `unsafe` tracking
- C11 code emission
- Pointer types: `ref(T)`, `mref(T)`, `raw(T)`, `rawm(T)`
- Array types: `arr(T, N)`, `slice(T)`
- Optional type: `opt(T)` with `some`, `none`, `if let`
- Result type: `res(T, E)` with `ok`, `err`
- Struct and enum definitions
- `extern "C"` blocks for FFI
- `@repr(C)` attribute for C-compatible layout
- Header generation with `--emit-header`
- Short-circuit `&&` and `||` operators
- Division by zero runtime checks
- Guaranteed evaluation order

### Security
- Safe/unsafe boundary enforcement
- Bounds checking for array access in safe code

[Unreleased]: https://github.com/fastc-lang/fastc/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/fastc-lang/fastc/releases/tag/v0.1.0
