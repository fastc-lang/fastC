# Grammar Reference

This is the grammar the fastC parser accepts (`crates/fastc/src/parser/`,
`crates/fastc/src/lexer/token.rs`). It is the one canonical grammar;
[`docs/grammar.md`](https://github.com/fastc-lang/fastC/blob/main/docs/grammar.md)
points here. Where a rule was added after 1.0, a comment gives the
release. Which guide page documents each construct is listed in the
[coverage table](coverage.md).

The grammar describes syntax only. Name resolution, type checking,
capability and contract rules are on the guide pages.

## Notation

| Symbol | Meaning |
|--------|---------|
| `::=` | Definition |
| `|` | Alternative |
| `[ x ]` | Optional |
| `{ x }` | Zero or more |
| `( x )` | Grouping |
| `"text"` | Literal token |
| `(* ... *)` | Comment |
| `IDENT`, `INT_LIT`, ... | Lexical tokens (see [Lexical elements](#lexical-elements)) |

## Design rules

These are part of the syntax, and keep parsing unambiguous:

- **No operator precedence.** A binary expression has one operator, or
  (since 1.6) a chain of one associative operator from `+ * && || & | ^`,
  which groups left to right: `a + b + c` is `(a + b) + c`. Mixing
  operators (`a + b * c`) or chaining any other operator (`a - b - c`) is
  a parse error ("chained binary operators require parentheses"); write
  `(a + (b * c))`. Inside a contract clause (`@requires`, `@ensures`,
  `@assert`, `@invariant`, `@example`, `where`) chains are not accepted
  either. Unary operators apply to the operand that follows them.
- **Membership (2.1 preview, #331).** In a contract or a named predicate,
  `x in {1, 9, 11}` tests equality with any listed integer and
  `x in 0..=3` includes both endpoints. `x in 0..3` excludes 3, so
  `x in 3..3` is always false. Use a single identifier on the
  left and unsigned literal spellings on the right. The literals must
  fit the subject's type. Sets have 1–32 entries and no trailing comma.
  Write `..=` without internal spaces. A reversed range is empty.
  Group the test before combining it with another operator except `==>`.
- **Contract implication (2.1 preview, #331).** `a ==> b` means `!(a) || (b)`.
  Each side can contain one ordinary binary operator, so `x > 0 ==> result > 0`
  needs no extra grouping. Implication groups to the right: `a ==> b ==> c`
  means `a ==> (b ==> c)`. A chain can contain up to 32 arrows. Write
  `==>` without spaces inside the arrow. Named predicates in `.fc` and
  `.fcs` also accept implication. Each side in a predicate can use an
  ordinary operator chain, as in `pred ready(a: bool, b: bool, c: bool) = a && b && c ==> c;`.
  Ordinary function bodies still require `!(a) || (b)`.
- **No C declarators.** Types are written with prefix constructors such as
  `ref(T)`, `slice(T)`, `arr(T, N)`.
- **Every `let` has an initialiser**, and there is no `mut`: every binding
  can be reassigned. Since 1.6 the type may be left out (`let n = e;`):
  it is the initializer's type.
- **Assignment is a statement**, not an expression. Since 1.6 so is
  compound assignment (`x += e;` is `x = (x + e);`). There is no `++`,
  `--`, ternary or comma operator.
- **Conditions are parenthesised or bare**: `if (c)` and, since 1.6,
  `if c`; the block's braces are always required. A bare condition has
  no struct literal at its top level.
- **Every function names its return type**, except that since 1.6 a
  function returning `void` may leave `-> void` out. Spec functions
  (`.fcs`) always name it.

The 1.6 forms are described in [Compact bodies](../language/compact-bodies.md)
(RFC 0010). Each one is parsed or type-checked into the tree of the long
form it abbreviates.

## Files

```text
file            ::= { item | test_block }

test_block      ::= "test" "{" { test_fn } "}"
                  | "test" STRING_LIT block                 (* since 1.5 *)
                  | "test" STRING_LIT "(" test_domain { "," test_domain } ")" block
                                                            (* since 1.6 *)

test_domain     ::= IDENT "in" INT_LIT ".." INT_LIT         (* signed decimal bounds *)

test_fn         ::= { DOC_COMMENT } { fn_annotation } [ "pub" ] [ "unsafe" ] fn_decl
                  | { DOC_COMMENT } [ "pub" ] pred_decl
```

`test` is a contextual keyword: only `test {` and `test "..." {` at the
top level start a test block, so `test` is still usable as a name. Each
function in a `test { }` block is a test, as if it carried `@test`. A
`test "name" { }` block is a test named by the string, whose body is the
block. A test returns `void`; see [fastc test](../cli/test.md).

Since 1.6 a named test may take a *domain*: `test "remainder"(x in -2..2,
d in 1..4) { ... }` binds one to sixteen distinct `i32` names over
half-open ranges. The ordinary runner skips these blocks; `fastc test
--exhaustive` calls the body once per tuple, and the product of the range
sizes is capped at 65,536 ([RFC
0027](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0027-assurance.md)).

## Items

```text
item            ::= { DOC_COMMENT } [ repr_attr ] { fn_annotation } [ "pub" ] item_body

item_body       ::= fn_decl
                  | "unsafe" fn_decl
                  | struct_decl
                  | enum_decl
                  | type_alias                       (* since 1.2 *)
                  | const_decl
                  | opaque_decl
                  | extern_block
                  | use_decl
                  | mod_decl
                  | impl_block
                  | trait_decl
                  | pred_decl                        (* since 1.6 *)

pred_decl       ::= "pred" IDENT "(" [ param_list ] ")" "=" pred_expr ";"
pred_expr       ::= (expr | membership) [ "==>" pred_expr ]
membership      ::= IDENT "in" ("{" integer { "," integer } "}" | integer (".." | "..=") integer)
```

`pred` is contextual: a predicate only where an item starts with `pred`
followed by a name and `(` (RFC 0023). A predicate takes no annotations;
its expression is a specification (quantifiers allowed, calls only to
predicates and pure functions that always return).

Annotations are only meaningful on functions; `@repr` only on `struct` and
`enum`.

### Functions

```text
fn_decl         ::= "fn" IDENT [ type_params ]
                    "(" [ param_list ] ")" [ "->" type ] block
                                         (* "-> type" optional for void since 1.6 *)

param_list      ::= param { "," param } [ "," ]            (* trailing "," since 1.6 *)
param           ::= IDENT ":" type

type_params     ::= "[" type_param { "," type_param } [ "," ] "]"
type_param      ::= IDENT [ ":" IDENT { "+" IDENT } ]      (* trait bounds *)

block           ::= "{" { statement } "}"
```

A function cannot be defined inside another function; closures (below)
are expressions.

### Function annotations

At file scope, annotations precede `pub` and `unsafe` when present.
The parser accepts `@test pub fn` and rejects `pub @test fn`.
Annotations may appear in any order. `@requires` and `@ensures` may repeat; each other
annotation may appear at most once.

```text
fn_annotation   ::= "@requires" "(" expr ")"
                  | "@ensures" "(" expr ")"
                  | "@verify" "(" verify_level ")"        (* since 1.1 *)
                  | "@implements" "(" IDENT "::" IDENT { "::" IDENT } ")"
                                                         (* since 1.4 *)
                  | "@noalloc"
                  | "@alloc" "(" ( "none" | "bounded" ) ")"   (* since 1.6, RFC 0019 *)
                  | "@stack" "(" "<=" INT_LIT ")"        (* since 1.6, RFC 0029: bytes *)
                  | "@decreases" "(" expr { "," expr } ")"
                                                         (* since 1.6, RFC 0018 *)
                  | "@terminates"                        (* since 1.6, RFC 0018 *)
                  | "@validator"                         (* since 1.6, RFC 0025 *)
                  | "@export_checked"                     (* since 1.6, RFC 0024 *)
                  | "@overflow" "(" "wrap" ")"           (* since 1.6, RFC 0033 *)
                  | "@nodiverg"
                  | "@pure"
                  | "@stub"                              (* since 1.6 *)
                  | "@test"
                  | "@mem" "(" "arena" "=" IDENT ")"
                  | "@panics" "(" ( "never" | "no_explicit" | "always" | "on" "=" expr ) ")"
                                                         (* no_explicit since 1.5 *)
                  | "@example" "(" expr ")"              (* since 1.5: name "(" args ")" "==" value *)
                  | "@purity" "(" ( "pure" | "effect" | "io" ) ")"
                  | "@complexity" "(" "O" "(" bigo ")" ")"

verify_level    ::= "V0" | "V1" | "V2" | "V3"

bigo            ::= "1" | "n" | "log" "n" | "n" "log" "n"
                  | "n" "^" INT_LIT | "2" "^" "n"
```

Inside `@ensures`, `result` names the return value. See
[Contracts](../language/contracts.md), [Annotations](../language/annotations.md)
and [Spec files](../language/spec-files.md).

### Structs, enums, aliases, constants

```text
repr_attr       ::= "@repr" "(" ( "C" | "i8" | "u8" | "i16" | "u16"
                                | "i32" | "u32" | "i64" | "u64" ) ")"

struct_decl     ::= "struct" IDENT [ type_params ] "{" [ field { "," field } [ "," ] ] "}"
field           ::= { DOC_COMMENT } IDENT ":" type          (* "///" since 1.6 *)

enum_decl       ::= "enum" IDENT [ type_params ] "{" [ variant { "," variant } [ "," ] ] "}"
                                     (* type_params since 1.6 *)
variant         ::= { DOC_COMMENT } IDENT [ "(" [ type { "," type } [ "," ] ] ")" ]
                                     (* payload and "///" since 1.6 *)

type_alias      ::= "type" IDENT "=" type [ "where" expr ] ";"   (* since 1.2 *)

const_decl      ::= "const" IDENT ":" type "=" const_expr ";"

opaque_decl     ::= "opaque" IDENT ";"
```

Since 1.6 ([RFC 0022](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0022-syntax-for-self-hosting.md))
`///` lines document a struct field or an enum variant (as well as trait
and impl methods and the items of an `extern` block); `///` followed by no
field, variant or item before the closing `}` is an error. A `const` of
type `arr(T, N)` is a *constant table*: its value is an array literal of
constants, and it is read-only (no assignment to its elements, no
`addrm`, no sub-slice).

`type` and `where` are contextual keywords. A `type` alias with `where` is a
[refinement type](../language/refinements.md); `self` in the predicate is
the value. Variant `V` of enum `E` is written `E_V` in expressions; a
variant with a payload is built by calling it, `E_V(a, b)` (since 1.6,
[RFC 0011](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0011-sum-types-match.md)).
An enum can't contain itself by value, and only an enum without
payloads takes `@repr`. See
[Enums with data](../language/structs-enums.md#enums-with-data). A struct
can't contain itself by value either ([Recursive
structs](../language/structs-enums.md#recursive-structs)).

Since 1.6 an enum may have type parameters (`enum Maybe[T] { Nothing,
Just(T) }`), monomorphized per instantiation like a generic struct. Static
rules: each parameter appears in some payload and has no bound; a type
names the enum with one argument per parameter (`Maybe[i32]`); a payload
refers back to the enum, or to a generic type that refers back to it, only
with the enum's own parameters unchanged; an enum in an `extern` block is
not generic. Variants keep their spelling (`Maybe_Just(x)`), and take
their type arguments from the expected type or from their values. See
[Generic enums](../language/structs-enums.md#generic-enums).

Since 1.6 a constant of slice type can be initialized from a data file:
`const WIDTHS: slice(u8) = embed("widths");`, where `fastc.toml` declares
`[embed] widths = "data/widths.bin"`. `embed("name")` is accepted only as
the whole initializer of such a constant. The element type is a
fixed-width integer or a struct of them; the file is decoded at compile
time, its length is known to the verifier, and its SHA-256 is recorded in
`fastc.lock` ([RFC
0026](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0026-embedded-tables.md),
[Embedded data](../language/embedded-data.md)).

### Traits and impls

```text
trait_decl      ::= "trait" IDENT "{" { { DOC_COMMENT } [ "unsafe" ] fn_proto } "}"

impl_block      ::= "impl" type_name [ "for" type_name ] "{" { { DOC_COMMENT } [ "unsafe" ] { fn_annotation } fn_decl } "}"

type_name       ::= IDENT | primitive_type

fn_proto        ::= "fn" IDENT [ type_params ] "(" [ param_list ] ")" [ "->" type ] ";"
extern_fn_proto ::= "fn" IDENT [ type_params ] "(" [ param_list [ "," "..." ] ] ")" [ "->" type ] ";"
                                                         (* "..." since 1.4; optional
                                                            "-> type" since 1.6 *)
```

`impl T { ... }` defines methods on `T`; `impl Tr for T { ... }`
implements trait `Tr`. A method's first parameter is `self: ref(Self)` or
`self: mref(Self)`. Trait methods have no default bodies. See
[Generics, traits and methods](../language/traits-generics.md).

### C interop

```text
extern_block    ::= "extern" STRING_LIT "{" { extern_item } "}"

extern_item     ::= { DOC_COMMENT } extern_entry           (* "///" since 1.6 *)
extern_entry    ::= [ "unsafe" ] extern_fn_proto
                  | [ repr_attr ] struct_decl
                  | [ repr_attr ] enum_decl
                  | opaque_decl
```

The ABI string is `"C"`. Since 1.4 a prototype in an `extern` block may
end in `...` after at least one named parameter, declaring a variadic C
function; arguments past the named ones must be integers, floats, `bool`
or raw pointers. Only extern prototypes can be variadic. See
[Calling C](../c-interop/calling-c.md#variadic-functions).

### Modules

```text
use_decl        ::= "use" IDENT { "::" IDENT } ";"              (* a module, or one item *)
                  | "use" IDENT { "::" IDENT } "::" "*" ";"       (* every public item *)
                  | "use" IDENT { "::" IDENT } "::" "{" IDENT { "," IDENT } [ "," ] "}" ";"

mod_decl        ::= "mod" IDENT ";"                              (* loads IDENT.fc or IDENT/mod.fc *)
                  | "mod" IDENT "{" [ module_header ] { item } "}"

module_header   ::= header_line { header_line }
header_line     ::= "//!" [ "@" header_key "=" header_value ] NEWLINE
header_key      ::= "module" | "owns" | "arch" | "depends" | "threading" | "invariants"
```

Since 1.6, importing an enum by name (`use m::E;` or a list naming `E`)
also imports its variants `E_V`, with the precedence of a glob import: an
item declared in the importing scope, or an explicit import, under a
variant's name wins.

A header value is a quoted or bare string; `owns` and `depends` are
comma-separated lists, and `invariants` may repeat. A module with any `//!`
line must give every key. See [Modules](../language/modules.md).

## Statements

```text
statement       ::= let_stmt
                  | ghost_let_stmt                               (* since 1.2 *)
                  | assign_stmt
                  | expr_stmt
                  | discard_stmt
                  | return_stmt
                  | become_stmt                                  (* since 1.6, RFC 0024 *)
                  | if_stmt
                  | if_let_stmt
                  | match_stmt                                   (* since 1.6 *)
                  | { loop_annotation } while_stmt               (* @invariant since 1.2 *)
                  | { loop_annotation } for_stmt
                  | switch_stmt
                  | "break" ";"
                  | "continue" ";"
                  | defer_stmt
                  | unsafe_block
                  | assert_stmt                                  (* since 1.2 *)
                  | block

let_stmt        ::= "let" IDENT [ ":" type ] "=" expr ";"       (* no type: since 1.6 *)
ghost_let_stmt  ::= "ghost" "let" IDENT ":" type "=" expr ";"
assign_stmt     ::= expr assign_op expr ";"
assign_op       ::= "=" | "+=" | "-=" | "*=" | "/=" | "%="
                  | "&=" | "|=" | "^=" | "<<=" | ">>="          (* op= since 1.6 *)
expr_stmt       ::= expr ";"
discard_stmt    ::= "discard" "(" expr ")" ";"
return_stmt     ::= "return" [ expr ] ";"
become_stmt     ::= "become" path "(" [ expr { "," expr } ] ")" ";"
                    (* a guaranteed tail call to a fastC function *)

if_stmt         ::= "if" condition block [ "else" ( block | if_stmt | if_let_stmt ) ]
condition       ::= "(" expr ")"
                  | expr          (* since 1.6; no struct literal at its top level *)

if_let_stmt     ::= "if" "let" IDENT "=" "unwrap_checked" "(" expr ")" block [ "else" block ]
                  | "if" "let" "some" "(" IDENT ")" "=" scrutinee block [ "else" block ]
                                                                 (* since 1.3 *)
                  | "if" "let" "ok" "(" IDENT ")" "=" scrutinee block
                    [ "else" [ "err" "(" IDENT ")" ] block ]     (* since 1.3 *)
                  | "if" "let" "err" "(" IDENT ")" "=" scrutinee block
                    [ "else" [ "ok" "(" IDENT ")" ] block ]      (* since 1.3 *)
                  | "if" "let" pattern "=" scrutinee block [ "else" block ]
                                                                 (* a variant pattern, since 1.6 *)
scrutinee       ::= expr          (* no struct literal at its top level: write `(P { ... })` *)

match_stmt      ::= "match" scrutinee "{" arm { arm } "}"     (* since 1.6 *)
arm             ::= pattern "=>" block [ "," ]
pattern         ::= "_"
                  | path                                         (* a variant without data: E_W *)
                  | path "(" binder { "," binder } ")"           (* E_V(x, _) *)
                  | "some" "(" binder ")" | "none"
                  | "ok" "(" binder ")" | "err" "(" binder ")"
binder          ::= IDENT | "_"

while_stmt      ::= "while" condition block

for_stmt        ::= "for" "(" [ for_init ] ";" [ expr ] ";" [ for_step ] ")" block
for_init        ::= "let" IDENT [ ":" type ] "=" expr
                  | expr assign_op expr
                  | expr
for_step        ::= expr assign_op expr
                  | expr

invariant       ::= "@invariant" "(" expr ")"
loop_annotation ::= invariant
                  | "@decreases" "(" expr { "," expr } ")"     (* at most one; since 1.6, RFC 0018 *)

switch_stmt     ::= "switch" condition "{" { case_clause | default_clause } "}"
case_clause     ::= "case" const_expr ":" { statement }
default_clause  ::= "default" ":" { statement }

defer_stmt      ::= "defer" block
unsafe_block    ::= "unsafe" block
assert_stmt     ::= "@assert" "(" expr ")" ";"
```

`ghost` is a contextual keyword (only `ghost let` is special). A `switch`
case does not fall through into the next one. A compound assignment
`x op= e` stands for `x = (x op e)`; its target may not contain a call,
because the long form evaluates it twice. The `for` condition is a
plain expression, so a single comparison needs no parentheses of its own:
`for (let i: i32 = 0; i < n; i = (i + 1))`.

`match` is contextual too: it starts a match statement only at the start
of a statement and followed by an expression and `{`, so `match` stays
usable as a name. Its scrutinee follows the rule of a bare condition: no
struct literal at its top level. Patterns are one level deep. A match is
exhaustive: every variant has exactly one arm, or a final `_` arm covers
what is left (and something is left); the type checker enforces this. In
`if let PATTERN = e`, a variant pattern is a path followed by `(` or by
`=` and anything but `unwrap_checked`; `if let x = unwrap_checked(e)`
keeps its meaning. See [Match](../language/structs-enums.md#match).

## Expressions

```text
expr            ::= unary [ binary_op unary { binary_op unary } ]
                    (* more than one operator only as a chain of one of
                       "+" "*" "&&" "||" "&" "|" "^" (since 1.6), grouped
                       left to right; not inside a contract clause *)

binary_op       ::= "+" | "-" | "*" | "/" | "%"
                  | "==" | "!=" | "<" | "<=" | ">" | ">="
                  | "&&" | "||"
                  | "&" | "|" | "^" | "<<" | ">>"

unary           ::= ( "-" | "!" | "~" ) unary
                  | postfix

postfix         ::= primary { "(" [ expr { "," expr } [ "," ] ] ")"   (* call *)
                            | "." IDENT }                             (* field, method *)

primary         ::= INT_LIT | FLOAT_LIT | CHAR_LIT | "true" | "false"   (* CHAR_LIT since 1.6 *)
                  | "[" expr { "," expr } [ "," ] "]"                  (* array literal, since 1.6 *)
                  | "[" expr ";" const_expr "]"                        (* since 1.6 *)
                  | path
                  | path "{" [ IDENT ":" expr { "," IDENT ":" expr } [ "," ] ] "}"
                                                                      (* struct literal *)
                  | "(" expr ")"
                  | closure
                  | builtin

path            ::= IDENT { "::" IDENT }

closure         ::= "|" [ param_list ] "|" [ "->" type ] block   (* trailing "," since 1.6 *)
                  | "||" [ "->" type ] block       (* "-> type" optional for void since 1.6 *)

builtin         ::= "addr" "(" expr ")"            (* ref(T) to a place *)
                  | "addrm" "(" expr ")"           (* mref(T) to a place *)
                  | "deref" "(" expr ")"
                  | "at" "(" expr "," expr ")"     (* bounds-checked index; also a place *)
                  | "at" "(" expr "," expr ".." expr ")"
                                                   (* sub-slice, since 1.6 *)
                  | "cast" "(" type "," expr ")"
                  | "sizeof" "(" type ")"
                  | "cstr" "(" STRING_LIT ")"      (* NUL-terminated raw(u8) *)
                  | "bytes" "(" STRING_LIT ")"     (* slice(u8) *)
                  | "none" "(" type ")"
                  | "null" "(" type ")"            (* type keyword lookahead, see below; since 1.4 *)
                  | "some" "(" expr ")"
                  | "ok" "(" expr ")"
                  | "err" "(" expr ")"
                  | "is_some" "(" expr ")"         (* since 1.3 *)
                  | "is_none" "(" expr ")"         (* since 1.3 *)
                  | "is_ok" "(" expr ")"           (* since 1.3 *)
                  | "is_err" "(" expr ")"          (* since 1.3 *)
                  | "unwrap_or" "(" expr "," expr ")"   (* since 1.3 *)
                  | "is" "(" expr "," path ")"        (* since 1.6: does e hold variant path? *)
                  | "bit_cast" "(" type "," expr ")"    (* since 1.6, RFC 0024 *)
                  | "mul_hi" "(" expr "," expr ")"      (* since 1.6, RFC 0024 *)
                  | quantifier                                          (* since 1.6 *)

quantifier      ::= ( "forall" | "exists" ) "(" IDENT "in" expr ".." expr "," expr ")"

const_expr      ::= const_unary [ binary_op const_unary ]
const_unary     ::= ( "-" | "!" | "~" ) const_unary | const_primary
const_primary   ::= INT_LIT | FLOAT_LIT | CHAR_LIT | "true" | "false" | IDENT
                  | "[" const_expr { "," const_expr } [ "," ] "]"      (* table, since 1.6 *)
                  | "[" const_expr ";" const_expr "]"
                  | "(" const_expr ")"
                  | "cast" "(" type "," const_expr ")"
                  | "cstr" "(" STRING_LIT ")"
                  | "bytes" "(" STRING_LIT ")"
```

A quantifier `forall(i in lo..hi, p)` / `exists(i in lo..hi, p)` (since
1.6, [RFC 0012](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0012-bounded-quantifiers.md))
binds `i` to every integer with `lo <= i < hi`, a half-open range, and
is a `bool`: true when `p` holds for every such `i` (for some, with
`exists`). The type checker allows it only in a specification
(`@requires`, `@ensures`, `@assert`, `@invariant`, and the clauses of a
spec file); see [Contracts](../language/contracts.md#bounded-quantifiers).
Neither `forall`, `exists` nor `in` is a keyword: the form is recognised
by `forall (` or `exists (` followed by a name and `in`, so a function
named `exists` is still called as `exists(x)`.

An array literal (since 1.6, RFC 0022) is an `arr(T, N)`: `[a, b, c]`
has `N = 3`, and `[v; N]` holds `N` copies of `v` (evaluated once; `N` a
constant, at least 1). When the context fixes an array type the elements
are checked against its `T` and there must be exactly `N` of them;
otherwise `T` is the first element's type. There is no empty array
literal, and none in a contract clause. `at(s, lo..hi)` (since 1.6) is the
`slice(T)` of the elements `lo` to `hi - 1` of a slice or an array place;
`lo` and `hi` are `usize`, and it traps unless `lo <= hi <= len`, like an
index, unless the verifier proves it. See
[Arrays and Slices](../language/arrays-slices.md).

`bit_cast(T, x)` reads the bits of the integer `x` as the integer type
`T` of the same width; `mul_hi(a, b)` is the high half of the exact
double-width product of two unsigned integers of one type (since 1.6,
[RFC 0024](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0024-library-boundaries.md);
see [Expressions](../language/expressions.md#integer-building-blocks)).
`become f(args);` returns `f(args)` reusing the caller's frame (see
[Functions](../language/functions.md#guaranteed-tail-calls-become)).

A method call `x.m(args)` is a field access followed by a call. A bare
string literal is not an expression: wrap it in `cstr(...)` or
`bytes(...)`. Generic functions are called without type arguments; they
are inferred from the arguments.

## Types

```text
type            ::= primitive_type
                  | "ref" "(" type ")"           (* shared reference *)
                  | "mref" "(" type ")"          (* mutable reference *)
                  | "raw" "(" type ")"           (* raw pointer *)
                  | "rawm" "(" type ")"          (* mutable raw pointer *)
                  | "untrusted" "(" type ")"
                  | "slice" "(" type ")"
                  | "arr" "(" type "," const_expr ")"
                  | "opt" "(" type ")"
                  | "res" "(" type "," type ")"
                  | [ "unsafe" ] "fn" "(" [ type { "," type } ] ")" "->" type
                  | IDENT [ "[" type { "," type } [ "," ] "]" ]   (* named, or generic instance *)

primitive_type  ::= "i8" | "i16" | "i32" | "i64" | "isize"
                  | "u8" | "u16" | "u32" | "u64" | "usize"
                  | "f32" | "f64" | "bool" | "void"
```

`untrusted(void)`, `slice(void)`, `arr(void, N)`, `opt(void)`, `res(void, E)` and
`res(T, void)` are rejected. A type name cannot be module-qualified
(`m::T`); import it with `use m::T;`. `own` is reserved: since 1.4
`own(T)` is a parse error, because no expression creates an `own(T)`
value ([#174](https://github.com/fastc-lang/fastC/issues/174)); use
`rawm(T)` or an owning prelude type such as `Vec[T]`.

## Spec files (`.fcs`)

Since 1.4. A spec file under `specs/` holds only these items:

```text
spec_file       ::= { { DOC_COMMENT } spec_item }

spec_item       ::= { spec_annotation } "spec" "fn" IDENT [ "[" "]" ] "(" [ param_list ] ")" "->" type ";"
                  | type_alias
                  | "type" IDENT ";"                     (* since 1.6: an opaque type *)
                  | const_decl                           (* since 1.6 *)
                  | pred_decl                            (* since 1.6 *)

spec_annotation ::= "@requires" "(" expr ")"
                  | "@ensures" "(" expr ")"
                  | "@verify" "(" verify_level ")"
                  | "@example" "(" expr ")"              (* since 1.5 *)
                  | "@panics" "(" "never" ")"            (* since 1.5 *)
                  | "@validator"                         (* since 1.6 *)
```

A spec function has no body and no type parameters. The parser accepts
an empty `[]` after its name. Only `@panics(never)` can appear on the
signature; put `@panics(no_explicit)` and other implementation-specific
annotations on the definition in `src/`. A spec file cannot `use` or
`mod`. Since 1.6 its types may include `Vec[T]`, `Str` and its
opaque types (`type Store;`, bound to a type of `src/` by the
implementations), and its clauses may read `s.len` and `at(v, i)` of
vectors and strings. See [Spec files](../language/spec-files.md).

## Lexical elements

```text
IDENT           ::= [a-zA-Z_][a-zA-Z0-9_]*          (* not a keyword *)

INT_LIT         ::= [0-9][0-9_]*
                  | "0x" [0-9a-fA-F][0-9a-fA-F_]*
                  | "0b" [01][01_]*
                  | "0o" [0-7][0-7_]*

FLOAT_LIT       ::= [0-9][0-9_]* "." [0-9][0-9_]* [ ( "e" | "E" ) [ "+" | "-" ] [0-9]+ ]
                  | [0-9][0-9_]* ( "e" | "E" ) [ "+" | "-" ] [0-9]+

STRING_LIT      ::= '"' { any character except '"' and '\' | '\' any character } '"'

CHAR_LIT        ::= "'" ( any character except "'", "\" and a line break | char_escape ) "'"
                                                   (* since 1.6 *)
char_escape     ::= "\n" | "\r" | "\t" | "\0" | "\\" | "\'" | '\"'
                  | "\u{" hex_digit [ hex_digit ... up to 6 ] "}"

COMMENT         ::= "//" { any } NEWLINE
                  | "/*" { any } "*/"
DOC_COMMENT     ::= "///" { any } NEWLINE          (* attaches to the next item *)
INNER_DOC       ::= "//!" { any } NEWLINE          (* module header lines *)
```

`_` separates digits. With nothing to fix its type, an integer literal
has type `i32` and a float literal `f64`. Since 1.6 a literal in code
takes the integer type its context fixes (an annotated `let`, an
assignment, a `return`, a parameter (of a generic function: once the other
arguments fix its type), a struct field, the other
operand of a binary operator), and a float literal `f32` where `f32` is
expected; a literal that does not fit is an error. Elsewhere other types
need `cast(T, ...)`. Inside a contract clause an integer literal takes the
type of the other operand. There are no `c"..."` strings.

A character literal (since 1.6, [RFC 0022](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0022-syntax-for-self-hosting.md))
is an integer literal spelled as a character: `'a'` is 97, `'\n'` is 10,
`'é'` and `'\u{E9}'` are 233. It is typed like any integer literal (the
context's integer type, an error when the value does not fit it, `i32`
with nothing to fix it). `'\u{...}'` must be a Unicode scalar value (not a
surrogate, at most `10FFFF`); `''`, two characters and any other escape
are errors. A trailing `,` is accepted in every comma-separated list except
the fixed-arity builtins (`at`, `cast`, ...) and after a variadic `...`.

### Keywords

```text
fn let const return if else while for switch case default break continue
defer unsafe struct enum opaque extern use mod pub impl trait
void bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 usize isize
ref mref raw rawm own untrusted slice arr opt res
addr addrm deref at cast sizeof cstr bytes discard
none some ok err is_some is_none is_ok is_err unwrap_or unwrap_checked
become bit_cast mul_hi
capture dyn frozen view                              (* since 2.0, reserved for 2.1 *)
unwrap unwrap_err to_raw to_rawm from_raw from_rawm from_raw_unchecked from_rawm_unchecked
true false
```

`capture`, `dyn`, `frozen` and `view` (since 2.0) have no production
yet: they are reserved for 2.1 features ([below](#reserved-for-later-releases)),
cannot be names and are an error wherever they are written, including
the namespaces `frozen::` and `view::`. `fastc fix` renames an old
identifier to `view_2` (the first free suffix), one file at a time.

The words on the second-to-last line (`unwrap`, `unwrap_err`, `to_raw`,
...) are reserved: they cannot be names, and no expression uses them
([#174](https://github.com/fastc-lang/fastC/issues/174)). Since 1.4 using
one where an expression is expected is a parse error that says what to
write instead (`if let some(x) = e`, `unwrap_or(e, d)`,
`cast(raw(T), addr(x))`, ...). `untrusted` (RFC 0025) is a keyword since
1.6; `fastc fix` renames an old identifier to `untrusted_2`, one file at
a time. `type`, `where`,
`ghost`, `test`, `spec`, `match`, `is`, `pred` (since 1.6), `self` and `Self`
are contextual and remain usable as names where the grammar does not expect them, and so is `null` (since
1.4). The parser treats `null(` as a null pointer expression only if the
next token is a primitive type or one of `raw`, `rawm`, `ref`, `mref`, `own`,
`untrusted`, `slice`, `arr`, `opt`, `res`. The type checker accepts only `null(raw(T))`
and `null(rawm(T))`. With an identifier, `null(x)` is an ordinary call.

`...` is a token only at the end of an extern prototype's
parameters. `..` (since 1.6) is a token only in a quantifier's range
and in a sub-slice `at(s, lo..hi)`, and `forall`, `exists` and `in` are
contextual there too. `is(e, V)` is the variant test unless the program
defines a function named `is` (since 1.6). `=>` (since 1.6) separates a
match arm's pattern from its block.

Compound assignment tokens (since 1.6): `+= -= *= /= %= &= |= ^= <<= >>=`.

### Annotation tokens

```text
@requires @ensures @verify @implements @example @assert @invariant
@noalloc @nodiverg @pure @stub @test @mem @panics @purity @complexity @repr
@alloc @stack @decreases @terminates @validator @export_checked @overflow
```

Since 2.0 these annotations are tokens too, reserved for later releases:
each is an error ("`@packed` is reserved for a later release"). Any other
`@name` is an error as well, until a release implements it.

```text
@private @packed @align @bits @depends @globals @declassify
@always @eventually @realtime @draft @step @steps
```

`//! @depends = "..."` in a module header is a comment, not an annotation.

## Reserved for later releases

Since 2.0 ([RFC 0031](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0031-stability.md))
the grammar reserves the syntax that 2.x minors may give a meaning, so
that no valid 2.0 program changes meaning when they do. None of these
forms is accepted today. A reservation accepts no program by itself.

| Reserved | Kind | For |
|---|---|---|
| `capture`, `dyn`, `frozen`, `view` (and `frozen::`, `view::`) | hard keywords | capturing closures, trait objects, frozen values, views and iteration |
| the 13 annotations above | annotation tokens | data layout and privacy, information flow, state machines, real time, draft specs |
| `CapThread`, `CapAlloc`, `CapMemoryPressure`, `CapLocalIpc`, `CapHandleTransfer`, `CapSignalWatch`, `CapExecMemory`, `Handle` | type names: no struct, enum, opaque type, alias, trait or type parameter may use one | capabilities for threads, allocation accounts, memory pressure, local IPC, handle transfer, signals and executable memory; `Handle[T]` |
| `labelled(T, L)`, `secret(T)`, `perm(T, p)`, `caged(T)` | contextual, type position only | information flow, permissions, caged references |
| `machine Name {`, `session Name {` | contextual, item start only | state machines, session-typed channels |
| `ascii "..."` | contextual, pattern position only | byte-string patterns |
| `spec pred`, `spec const`, `spec type`, `use spec path::{...}`, `use spec(pkg) path::{...}` | contextual, declaration and import position only | reusable specs |
| `old(e)`, infix `in`, `..=` | contextual, contract clauses only (`old` in postconditions) | reusable specs |
| `==>` | contract clauses and named predicates | implication |
| `in` | contract clauses and named predicates | integer set or range membership (`lo..hi` excludes `hi`; `lo..=hi` includes it) |
| `in` after the binder in `for x in e` | contextual | iteration |
| postfix `?` and `?[path]` | tokens | error propagation |
| `extern "C" isolated(policy = name)` | contextual | isolated C libraries |

`type`, `where`, `ghost`, `test`, `spec`, `self`, `Self`, `null`, `forall`,
`exists`, `in`, `match`, `pred` and `embed` stay contextual. The words
inside the contextual forms (`old`, `machine`, `session`, `ascii`,
`labelled`, `secret`, `perm`, `caged`, `isolated`) stay ordinary names
everywhere else: a call `match(x)` and an import `use spec::x;` keep
working. `async`, `await`, `spawn`, `join`, `atomic`, `par_for`, `try`,
`share`, `freeze`, `next` and `priv` are not reserved at all.

## See Also

- [Language coverage](coverage.md) - every construct, its guide page and release
- [Types](../language/types.md), [Functions](../language/functions.md),
  [Control Flow](../language/control-flow.md),
  [Expressions and operators](../language/expressions.md)
