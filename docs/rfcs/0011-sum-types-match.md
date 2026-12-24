# RFC: Sum types (enum variants with payloads) and `match`

- Author(s): fastC maintainers
- Discussion: [#243](https://github.com/fastc-lang/fastC/issues/243), [#172](https://github.com/fastc-lang/fastC/issues/172) (payload variants), [#233](https://github.com/fastc-lang/fastC/issues/233) (self-hosting)
- Status: draft (implemented for 1.6 on the `feat/sum-types-match` branch for review). Amended for 1.6 with generic enums and variants imported with their enum ([#292](https://github.com/fastc-lang/fastC/issues/292) items 5 and 6, implemented on `feat/generic-enums`); see [Generic enums](#generic-enums) and [Variants come with their enum](#variants-come-with-their-enum).

## Summary

Enum variants may carry data, and a new `match` statement inspects them, exhaustively:

```fastc
enum Expr {
    Num(i64),
    Add(usize, usize),   // children are indices into an arena
    Neg(usize),
    Empty,
}

fn describe(e: Expr) -> i32 {
    match e {
        Expr_Num(n) => {
            if (n < cast(i64, 0)) {
                return -1;
            }
            return 1;
        }
        Expr_Add(_, _) => {
            return 2;
        }
        Expr_Neg(_) => {
            return 3;
        }
        Expr_Empty => {
            return 0;
        }
    }
    return 0;
}
```

1. **Declaration.** `enum E { V(T1, ..., Tn), W, ... }`: a variant has an ordered list of payload types, or none. Enums whose variants carry no data are unchanged (a C `enum`).
2. **Construction.** `E_V(a1, ..., an)` builds a value (the variant's name, as for unit variants, called like a function); a unit variant of such an enum is `E_W`, as before.
3. **`match`** is a statement: `match e { pattern => { ... } ... }`. A pattern is a variant with one name or `_` per payload value (`E_V(x, _)`), a unit variant (`E_W`), or `_`. It also accepts `some(x)` / `none` on an `opt` and `ok(v)` / `err(e)` on a `res`. **Every match is exhaustive**: a missing variant without a `_` arm is a compile error that lists the missing arms.
4. **`if let E_V(x, y) = e { } else { }`** tests one variant, like `if let some(x) = o`.
5. **`is(e, E_V)`**, a `bool`, tests the variant without binding (in bodies and contracts: `@ensures(is(result, Tok_Eof))`).

Recursive data is written with an **arena**: nodes live in a `Vec[Node]` and refer to each other by index (`usize`). A variant that contains its own enum by value (`Add(Expr, Expr)`, also through a struct, `opt`, `res` or an array) is rejected with that hint. A payload may hold a `Vec[E]` of its own enum: that is a pointer, so the size is finite.

`opt(T)` and `res(T, E)` stay built-in types with their own constructors and C layout; `match` and `if let` work on them, so the source spelling is the same for both.

## Motivation

The first goal of 2.0 is that fastC can write its own front end (#233). A lexer produces tokens of different kinds, some with a payload (an identifier's text, a literal's value); a parser produces a tree whose nodes have different shapes. In 1.5 there is no direct way to write either:

- an enum variant can't carry data (#172 made it an error; before, the C did not compile);
- the workaround, a struct with a unit-enum tag and every payload field side by side, compiles, but nothing stops code from reading `node.lhs` of a `Num` node, every node is as large as the sum of all payloads, and a new node kind is not flagged at the places that need updating;
- `switch` on the tag has a `default:` and no binding, so exhaustiveness is lost as soon as code uses one.

The same gap shows in ordinary programs agents generate: JSON values, commands, protocol messages, state machines with data, error values richer than a unit enum. Agents reach for `enum` with payloads and `match` first (it is how Rust, Swift, Kotlin, OCaml and TypeScript's discriminated unions spell it), and today get an error that points at this RFC.

## Design

### Declarations

```
enum_decl ::= "enum" IDENT "{" [ variant { "," variant } [ "," ] ] "}"
variant   ::= IDENT [ "(" type { "," type } ")" ]
```

The grammar is unchanged from 1.0; the type checker stops rejecting payloads. `V()` with no types is an error (`write the variant without parentheses`). Payload types are any value type: integers, `bool`, floats, structs, other enums, `opt` / `res`, references and slices (subject to RFC 0007), owning types such as `Str` and `Vec[T]` (subject to RFC 0008), raw pointers. Not allowed: `void`, arrays by value (as for `opt` / `res` payloads today), and a type that contains the enum itself by value (infinite size):

```
Type error: enum `Expr` contains itself by value (`Expr_Add` holds a `Expr`), so it has no finite size
help: keep the nodes in an arena (`Vec[Expr]`) and refer to them by index (`usize`), or hold a `Vec[Expr]`
```

An enum may take type parameters (since the 1.6 amendment, see [Generic enums](#generic-enums)). `@repr(...)` on an enum with payloads is an error: its layout is not a C integer.

### Construction

A payload variant `V` of enum `E` is called like a function, `E_V(a1, ..., an)`, with exactly its payload's arity and types. The arguments are checked against the payload types, so they are typed by them like a function's arguments: `ok(..)` / `some(..)` / `err(..)` infer the other side from them, and a literal takes the payload's type (`Expr_Num(5)` for an `i64` payload, RFC 0010's context-typed literals); `fastc fmt --compact` writes `Expr_Num(cast(i64, 5))` as `Expr_Num(5)`, and `let e = Expr_Num(5);` infers `Expr`. A unit variant is the value `E_W`. Both spellings are the ones the C uses. Diagnostics:

| Code | Error |
|---|---|
| `E_Num(1, 2)` | `variant `E_Num` takes 1 value, got 2` |
| `E_Num` as a value | `variant `E_Num` carries data: build it with `E_Num(...)`` |
| `E_Empty()` | `variant `E_Empty` carries no data` (hint: write `E_Empty` without parentheses) |

Values of an enum with payloads can't be compared with `==` / `!=` (the payload may be a float, a `Str`, a reference); use `match` or `is`. `switch` on such a value is an error pointing to `match`.

### `match`

```
match_stmt ::= "match" scrutinee "{" { arm } "}"
arm        ::= pattern "=>" block [ "," ]
pattern    ::= "_"
             | path                              (* unit variant: E_W *)
             | path "(" binder { "," binder } ")"   (* E_V(x, _) *)
             | "some" "(" binder ")" | "none"
             | "ok" "(" binder ")" | "err" "(" binder ")"
binder     ::= IDENT | "_"
```

`match` is a contextual keyword: it starts a match only at the beginning of a statement and followed by an expression and `{`, so `match` stays usable as a name. The scrutinee follows the rule of a bare `if` / `while` / `switch` condition ([RFC 0010](0010-token-efficient-bodies.md)): parentheses are optional (`match e {` and `match (e) {` are the same statement), and a struct literal at its top level is an error that asks for parentheses. Arms are blocks; a trailing comma after an arm is accepted and the formatter removes it.

`match` is a statement, not an expression: fastC has no block expressions. To compute a value, assign it in each arm (`let r: i64 = 0; match e { ... => { r = ...; } }`) or `return` from each arm.

The scrutinee is evaluated once. Its type must be:

- an enum (with or without payloads), or a `ref` / `mref` to one (it is read through the reference, like `p.x` reads a field through one);
- an `opt(T)` or `res(T, E)`, or a reference to one.

Integers are matched with `switch`, as before.

**Exhaustiveness.** Every variant must be matched by exactly one arm, or by a final `_`:

| Situation | Error |
|---|---|
| a variant has no arm and there is no `_` | `non-exhaustive match on `Expr`: no arm for `Expr_Neg(_)`, `Expr_Empty`` (the hint lists the arms to add) |
| a variant has two arms | `variant `Expr_Num` is matched twice` |
| an arm after `_` | `this arm is unreachable: the `_` arm before it matches everything` |
| `_` when every variant already has an arm | `this `_` arm is unreachable: every variant of `Expr` has an arm` |
| a variant of another enum | ``Color_Red` is not a variant of `Expr`` |
| wrong number of binders | `variant `Expr_Add` holds 2 values, the pattern binds 1` |
| `E_W(x)` for a unit variant / `E_V` without binders | `variant `E_W` carries no data` / `variant `E_V` carries 1 value: bind it` (hint: `E_V(_)` to ignore it) |

The unreachable-`_` rule keeps the guarantee useful: a `_` that covers nothing today would silently swallow the variant added tomorrow. With `_` present, adding a variant compiles and the new variant goes to `_`; without it, adding a variant is an error at every `match` that must handle it. The skill tells agents to prefer listing every variant.

**Bindings are by value.** In the arm, each binder is a new local holding a copy of that payload value, in the arm's scope. A binder named `_` binds nothing. There are no reference bindings, nested patterns, guards or or-patterns (see *Alternatives*).

Ownership (RFC 0008) follows from "by value":

- An enum is **owning** when some payload is (a `Str`, a `Vec[T]`, a struct holding one, ...). It is then moved, not copied, like any owning value.
- Matching a **local** (or a field of one) moves it in the arms that bind an owning payload: `match tok { Tok_Ident(name) => { str::dispose(addrm(name)); } Tok_Num(n) => { ... } }` consumes `tok` in the first arm only. Arms that bind nothing owning (`Tok_Ident(_)`, `Tok_Num(n)`) leave it usable.
- Matching **through a reference** (`match deref(p)`, `match p` for `p: ref(Tok)`, a field reached through one) can bind payloads that own nothing; binding an owning payload there is an error, since the memory behind the reference keeps its copy:

```
Type error: cannot move a `Str` value out of memory behind a reference: it would leave two owners of the same buffer
help: ignore it with `_`, match an owned value (which moves it), or keep the data in an arena and match on indices
```

References in payloads (RFC 0007): a binder's provenance is the scrutinee's, so a `ref` taken out of a payload can't outlive what the enum's references pointed to; an enum that has a reference payload "holds references" for every escape rule.

### `if let` with a variant

```
if_let_stmt ::= ... | "if" "let" path [ "(" binder { "," binder } ")" ] "=" scrutinee block [ "else" block ]
```

`if let E_V(x, y) = e { A } else { B }` is the `match` `match e { E_V(x, y) => { A } _ => { B } }`, with no exhaustiveness rule (the else is optional). The `opt` / `res` forms of RFC 0001 are unchanged. A unit variant can be tested with `if let E_W = e` only when the name is a variant; `if let x = unwrap_checked(e)` keeps its meaning.

### `is(e, V)`

`is(e, E_V)` is `true` when `e` holds variant `E_V` (a payload or a unit variant; the payload is not named). It is a `bool` expression allowed in bodies and in `@requires`, `@ensures`, `@assert` and `@invariant`. `is` is contextual: if the program defines a function named `is`, a call `is(...)` calls it.

### `opt` and `res`

They stay built-in: their constructors (`some`, `none(T)`, `ok`, `err`), predicates (`is_some`, ...), the C layout (`fc_opt_T`, `fc_res_T_E`) and VIR's model are unchanged, so no 1.5 program changes meaning. `match` accepts their variants as patterns, which reads the same as an enum match:

```fastc
fn first_or(v: opt(i32), d: i32) -> i32 {
    match v {
        some(x) => {
            return x;
        }
        none => {
            return d;
        }
    }
    return d;
}
```

and is the corresponding `if let` (`if let some(x) = v { } else { }`, `if let ok(v) = r { } else err(e) { }`) for every later pass.

Making them library sum types (`enum opt[T] { some(T), none }`) would need generic enums, a migration of the C layout that FFI code and the runtime use, and buys nothing a program can observe.

### C

An enum with payloads lowers to a tagged union with an explicit tag enum, and one constructor function per variant (a variant without data too, `E_W(void)`):

```c
typedef enum fc_tag_Expr {
    fc_tag_Expr_Num,
    fc_tag_Expr_Add,
    fc_tag_Expr_Neg,
    fc_tag_Expr_Empty
} fc_tag_Expr;

typedef struct Expr {
    fc_tag_Expr tag;
    union {
        struct { int64_t _0; } Num;
        struct { size_t _0; size_t _1; } Add;
        struct { size_t _0; } Neg;
    } as;
} Expr;

Expr Expr_Num(int64_t _0) { return ((Expr){ .tag = fc_tag_Expr_Num, .as.Num._0 = _0 }); }
Expr Expr_Empty(void) { return ((Expr){ .tag = fc_tag_Expr_Empty }); }
```

(`fc_` names are reserved for the compiler, so the tag names can't collide with user names.) A `match` evaluates its scrutinee into a temporary (through a reference, a copy of the value it points to) and becomes an `if` / `else if` chain on the tag (not a C `switch`, so `break` and `continue` in an arm keep meaning the enclosing loop), each arm declaring its binders from `tmp.as.V._i`. The last arm of an exhaustive match is the final `else`. A unit variant `E_W` of such an enum is the call `E_W()`. Constructors zero the whole value first (a compound literal), so the bytes of the unused union members are defined.

Only `match` reads a union member, and only after testing the tag, so no C code reads a member other than the last one written. `unsafe` code that forges a value (a raw-pointer write) can break this, as it can break any invariant.

### Generic enums

```
enum_decl ::= "enum" IDENT [ type_params ] "{" [ variant { "," variant } [ "," ] ] "}"
```

An enum may take type parameters, as a struct does: `enum Maybe[T] { Nothing, Just(T) }`, `enum Either[L, R] { Left(L), Right(R) }`. A type names it with one argument per parameter (`Maybe[i32]`); `Maybe` alone or `Maybe[i32, u8]` is an error, and so is `Shape[i32]` for an enum without parameters.

**Declarations.** Each parameter appears in some payload (an unused one is an error: an instantiation would then be told apart by nothing a value holds, and a unit variant's arguments would be a pure phantom). A parameter has no bound: an enum has no code that could call a trait method, so the bound goes on the functions that need it. An enum in an `extern` block is a C enum and is never generic. The finite-size rule holds through instantiations: `enum Bad[T] { B(Bad[T]) }` contains itself, and so does `enum E { A(G[E]) }` when `G[T]` stores a `T`. Recursion through a pointer type is regular: wherever a generic enum and the generic types it names form a cycle (`enum Tree[T] { Leaf(T), Kids(Vec[Tree[T]]) }`), each reference on the cycle passes type parameters unchanged. `Tree[opt(T)]` inside `Tree[T]` would need `Tree[opt(opt(T))]`, and so on, and is an error: `` `Tree` refers to `Tree[opt(T)]` inside its own definition with new type arguments, so `Tree` would need infinitely many instantiations``. This keeps the set of instantiations of a program finite, so monomorphization ends and so does every analysis that walks payload types.

**Construction.** Variants keep their spelling, `Maybe_Just(x)` and `Maybe_Nothing`; there is no explicit `Maybe_Just[i32](x)`. A constructor's type arguments come from the type the context expects when it names this enum (a `let` with a type, an assignment's target, a return type, a parameter, a field, a payload, an array element), else from its values, by the rules of a generic function's call: each argument is unified with its payload type, and a literal waits for the others and keeps its own type when only it decides (`let m = Maybe_Just(5);` is a `Maybe[i32]`). A unit variant holds no value, so it needs the context:

```
Type error: can't infer the type argument `T` of `Maybe` for `Maybe_Nothing`
help: `Maybe_Nothing` holds no value to infer it from; give it a type from its context: `let v: Maybe[...] = Maybe_Nothing;`, a parameter or a return type
```

A parameter no value fixes (`Either_Left(2)` leaves `R` open) is the same error. A type argument can't be an array or `void`, as for a generic function.

**Inspection.** `match`, `if let` and `is` take an instance (or a reference to one); its variants are the enum's, with payload types substituted, so a binder of `Maybe_Just(x)` on a `Maybe[i64]` is an `i64`. Exhaustiveness and every diagnostic above are unchanged. Instances are distinct types: a `Maybe[i32]` is not a `Maybe[i64]`.

**C.** Monomorphization (with generic functions and structs) emits one tagged union per instantiation the program uses, named by the mangling generic structs use: `Maybe[i32]` is `Maybe_i32`, its tag enum `fc_tag_Maybe_i32`, its constructors `Maybe_i32_Just` and `Maybe_i32_Nothing`; `m::Maybe[Vec[u8]]` is `m__Maybe_Vec_u8`. Inside a generic function the instance is chosen per specialization. Instantiations are emitted in name order (to a fixpoint, since one may name another: `Tree[i32]` holds a `Vec[Tree[i32]]`), and lowering orders the type definitions by dependency. The generic declaration itself emits nothing.

The 2.1 draft on engine data types ([#330](https://github.com/fastc-lang/fastC/issues/330)) keeps these spellings and adds named-field variants, nested patterns, reference binders, `match` expressions, handles for recursion and `opt` / `res` as library enums; none of that is part of this amendment.

### Variants come with their enum

`use m::E;`, or a list naming `E` (`use m::{Item, E};`), also imports every variant `E_V` of the enum, so a program that imports the enum writes its variants as the module that declares it does (`E_V(4)`, the pattern `E_V(n)`, `is(e, E_V)`). Before, the variants needed listing one by one (`use m::{E, E_V, E_W};`), and `use m::{E}; E_V(4)` was `undefined name 'E_V'`. The rule is the same for a generic enum.

The variants come in with a glob import's precedence: an item declared in the importing scope, or an explicit import, under a variant's name takes precedence, and two globs that bring different items under one name make it ambiguous where used. Importing a variant that is already imported is not an error, so the 1.5 spelling `use m::{E, E_V};` keeps compiling (in either order). A module that imports the enum passes its variants on (`mod shop { pub use m::E; }` then `use shop::E;`). Without any `use`, `m::E_V(4)` names the variant by path, as before. `E::V` stays rejected (see *Alternatives*).

This is additive: a name that was undefined is now defined, and a program that defined its own item under a variant's name keeps it.

## Verification and soundness

Soundness rests on three facts:

1. **The tag selects the member.** A payload is read only in the arm of its variant, after the tag test. Constructors write the tag and the member together. Assignment replaces the whole value. Safe code can't write the tag or a member separately (there is no field access on an enum, and no reference binding into a payload), so the tag always names the member that was written.
2. **Ownership, escape and no-alias analysis see payloads.** An enum with an owning payload is owning (RFC 0008's structural rule, extended to variants), so it is moved like a `Str`, and a payload can't be copied out of borrowed memory. An enum with a reference payload holds references (RFC 0007), binders inherit the scrutinee's provenance, and an enum with an `mref` payload can write for the no-alias rule ([RFC 0016](0016-no-alias-mref.md)).
3. **Exhaustiveness is checked before C is emitted**, so the final `else` of a lowered match is reached only by the last variant.

VIR (the verification IR) models the variant of an enum with payloads like it models `opt` / `res` (RFC 0001): by its **tag**, for parameters, locals and `result`; payloads are not modelled. The tag is a `u32` where variant *k* (in declaration order) of *n* is *k*, and every value from *n - 1* up is the last variant, so every value the solver can pick denotes a variant and a counterexample never shows a tag the C can't have. Constructors give their tag constant (their payload is evaluated for its calls and traps, then dropped); a call returning the enum gives an unknown tag, constrained by the callee's `@ensures` where those are assumed; `is(e, E_V)` is `tag == k` (`tag >= n - 1` for the last variant). A `match` branches on the tag, `_` and the last arm of an exhaustive match take the rest, an `if let` without `else` may run no arm, and each binder is an unknown value of its type (an integer or `bool` binder is modelled, with its type's range). So `@ensures(is(result, Tok_Eof))` and `@requires(is(t, Tok_Num))` are proven or disproved with counterexamples, and overflow, bounds and division checks inside arms are discharged like any other code. A match whose scrutinee's tag VIR can't state (read through a reference, a struct field, a vec element, or an enum without payloads) branches on an unknown choice: every arm stays possible, which over-approximates, so a proof still holds, and the function is marked as abstracted, so a counterexample through it is reported as inconclusive (as for #127's abstracted conditions).

`is(e, E_V)` is an ordinary `bool` in clauses, so it composes with the bounded quantifiers of [RFC 0012](0012-bounded-quantifiers.md): `@ensures(forall(i in 0..n, is(result, Tok_Num)))`. The function proof cache keys every enum with payloads and its variants in order, since adding a variant changes what the last tag means without changing any function's text. The formal semantics of VIR ([RFC 0013](0013-verified-compiler.md)) runs the tag as a plain `u32` but doesn't yet state what it means for the enum, so functions that model a tag are left out of the formal differential run.

Arms are scopes, in VIR and in the C (lowering restores its table of local types after each arm), so arms may bind the same name, and VIR's rule that a modelled body declares each name once does not apply to binders; a binder may not reuse a parameter's name in a modelled body.

Dropping payloads from the model is sound for the same reason as in RFC 0001: it removes facts, never adds them. Anything VIR refuses keeps its runtime check.

**Generic enums.** Every pass after monomorphization (VIR, lowering, the allocation, stack and termination analyses, the proof cache) sees each instantiation as an ordinary enum with payloads, so the tag model, the counting of variants for the last tag and every check above hold per instantiation. The type checker's expression types, which VIR reads, are renamed to the instances' names after monomorphization, so a value of `Maybe[i32]` is modelled by its tag like a value of any enum; an instance that holds a `rawm` pointer in a payload is marked so, as a non-generic one is (RFC 0017). A specialization of a generic function is not modelled from the checker's types (as before), so a match in one branches on an unknown choice.

The passes before monomorphization (ownership, escape and no-alias analysis, untrusted data, slice views) read an instance's payloads at its type arguments, never by the parameter's bare name: `Maybe[Str]` is owning, `Maybe[ref(i32)]` holds a reference, `Maybe[mref(i32)]` can write, and a function's result of type `Carry[i32]` can hold a slice view when a payload of `Carry` is a slice. Inside a generic function a payload of type `T` is as opaque as any `T`: binding it through a reference copies a `T`, which is recorded like any copy of a `T` out of borrowed memory, so a call with an owning `T` is an error (#217). Each walker keys the types it has seen by name and arguments; regular recursion makes that set finite.

## Fit with DIRECTION.md

- **Soundness over completeness.** Exhaustive by construction; no reference bindings until there is a rule that keeps a payload from changing variant under a reference; payloads unmodelled rather than approximated.
- **Readable signatures.** A function that returns `Tok` and promises `@ensures(!is(result, Tok_Error))` says what it returns at its declaration.
- **Machine-readable first.** Each error names the missing or extra arm, and the non-exhaustive hint is the code to paste.
- **Not a large language.** One statement, one predicate, and two pattern forms. No nested patterns, guards, or-patterns or match expressions. Each of those can come later, by RFC, if code needs it; self-hosting a front end did not (see the probe in `examples/selfhost-probe/`). Generic enums (the 1.6 amendment) reuse generic structs' type parameters and monomorphization, and add no syntax inside bodies.
- **Portability.** Plain C11: an enum, a struct with an anonymous union of named structs, and compound literals, which GCC, Clang and MSVC (`/std:c11`) all accept.

## Compatibility

Additive, for the next minor (1.6):

- An enum with payloads was rejected since 1.4 (and produced C that did not compile before), so no program changes meaning.
- `match` and `is` are contextual: `match` and `is` remain valid names (a user function `is` wins over the predicate). `=>` is a new token; before, it lexed as `=` then `>`, which no valid program contains (nothing can follow `=` with `>`).
- `if let NAME = unwrap_checked(e)` keeps its meaning; `if let NAME(` and `if let NAME =` followed by anything but `unwrap_checked` are new forms.
- Unit enums keep their C (`typedef enum`), their `switch` and `==`. `match` on them is new and exhaustive.

Stricter: nothing.

## Cost

- Language surface: one statement (`match`), one predicate (`is`), patterns with one level of binders, payload variants.
- Compile time: one more statement kind through every pass; exhaustiveness is linear in arms. VIR adds one integer per enum variable.
- C: one constructor function per payload variant, a tag enum per enum with payloads.

## Alternatives

- **A pointer type for recursion (`box(T)` / `own(T)`).** A tree of boxed nodes is how Rust writes an AST, and RFC 0008's move semantics would cover it. But every node is then an allocation that must be released (fastC has no `Drop` for containers yet, so a whole tree needs a hand-written recursive release), reading a child through the box needs references into heap memory that RFC 0008 deliberately doesn't offer, and `own` is reserved after #174 removed the half-implemented version. Arenas need no new type, release in one call, are cache-friendly, give nodes stable integer IDs (what a compiler wants for side tables: types, spans, symbols), and their bounds checks are what VIR already proves. rustc, Zig and Carbon use arenas or index-based IR for the same reasons. A boxed type stays possible later, on top of this RFC.
- **Reference bindings** (`match p { V(x) => ... }` binding `x: ref(T)` into the payload). Without a borrow checker, the arm could assign the scrutinee a different variant while `x` points into the union, reading one member as another: memory unsafety in safe code. By-value bindings have no such hole; the cost is that an owning payload can only be taken by consuming the value. Reference bindings need a "frozen while borrowed" rule and are left for later.
- **A struct-of-all-payloads layout** (no union). Would make reference bindings safe (every member always valid, possibly empty), at the price of `sizeof` the sum of all payloads. The union is what C programmers write and expect.
- **`match` as an expression.** fastC has no block expressions; adding them for `match` alone would add a second way to write every branch.
- **Guards and or-patterns.** Guards make exhaustiveness depend on boolean conditions (a guarded arm doesn't count), which is easy to get wrong and hard to read in review; a nested `if` in the arm says the same. Or-patterns (`A | B =>`) are a convenience; `_` or duplicated small arms cover the probe programs.
- **`opt` / `res` as library enums.** See *`opt` and `res`* above.
- **`Enum::Variant` spelling.** fastC writes `Enum_Variant`, which is also the C name; a second spelling would be one more thing to learn.
- **Do nothing.** Keep the tag-struct workaround, without exhaustiveness and with no way to verify which shape a value has.

## Evaluation

Implemented on `feat/sum-types-match`:

- **An interpreter** (`examples/expr_interpreter.fc`, about 590 lines): a lexer producing `Tok` values, a recursive-descent parser building `Node`s in an arena (`Vec[Node]`, children by index), and an evaluator with `let` scopes; tokens, nodes, operators and errors are sum types. It builds at V2 and runs its 13 cases clean under AddressSanitizer, LeakSanitizer and UBSan. Its arithmetic (`apply`, a `match` over `Op` with a division-by-zero error, and `in_range`) and the byte classifiers are `@verify(V3)` and proven. They still build under [RFC 0014](0014-v3-no-runtime-traps.md)'s rule that V3 leaves no runtime trap. What stops the rest at V3 is not `match`: it is `vec::get`'s precondition (`i < deref(v).len`, a field VIR doesn't model) and values that flow through `res` payloads (`ok(v)` from a recursive call), which VIR doesn't model either.
- **A self-hosting probe** (`examples/selfhost-probe/lexer.fc`, about 370 lines): a fastC lexer in fastC. `tests/selfhost_probe.rs` builds it and checks that its token stream (kind and byte span of every token) is identical to the compiler's Rust lexer on the whole prelude (about 7,500 lines), on the probe itself and on six examples, plus a file with every token shape. It matched on the first run. Writing it found one compiler bug (a `const` slice emitted C that ISO C and MSVC reject; fixed here).
- **Tests**: golden diagnostics (non-exhaustive match, wrong arity, move out of a reference, an `opt` match without `none`, recursion by value, a payload variant used as a value), runtime programs under sanitizers, verifier verdicts, every repository program through gcc and clang with `-Wpedantic -Werror` (and MSVC in CI), `fastc fmt` round trips, the ownership and escape generators extended with enums that hold a `Vec` and references (150 programs each: 59 and 87 accepted, none touches freed or dead memory), eight adversarial cases (180 to 187), and a deterministic mutation test that the compiler doesn't panic.

Gaps the probe and the interpreter hit on the way to a self-hosted front end (#233), none of them about sum types themselves: no implicit `mref(T)` to `ref(T)` (passing a mutable reference on to a reader needs `addr(deref(p))`); no character literals; no table or array literals and no sub-slices (the probe scans a space-separated `bytes("...")` table); `///` doc comments are rejected on enum variants and struct fields; a trailing comma in a parameter list is a parse error, and `fastc fmt` has no line width; variants are not imported with their enum (`use m::{Shape, Shape_Circle, ...}`); no generic enums; no reference into a `Vec` element or a payload, so trees of owning nodes are read by copying (interned names, index children) and released by popping; Power of 10's loop rule rejects `while (true)` parsing loops; recursion has no depth guarantee, so parsers carry a depth counter; and VIR models neither `Vec` contents nor `res` / enum payloads, which keeps parsers and evaluators at V2. (Character literals, array literals, sub-slices, member doc comments and trailing commas landed with RFC 0022; variants imported with their enum and generic enums with this RFC's 1.6 amendment.)

## Unresolved questions

- Generic enums landed in the 1.6 amendment. An explicit instantiation of a constructor (`Maybe_Just[i32](x)`) is not proposed: the context gives the type everywhere a value can be written.
- Reference bindings with a freeze rule, and a borrowing `vec::get_ref` (RFC 0008's open question), which together would let a tree of owning nodes be read in place.
- Should VIR model integer payloads (`Tok_Num(n)` with `n` known after construction)? It needs a variable per payload slot and is a natural follow-up.
- Or-patterns, if real code shows many identical arms.
