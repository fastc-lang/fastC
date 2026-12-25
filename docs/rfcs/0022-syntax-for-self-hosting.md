# RFC: 1.6 syntax for self-hosting: character literals, array literals and constant tables, sub-slices, trailing commas and a formatter line width, doc comments on fields and variants

- Author(s): fastC maintainers
- Discussion: [#292](https://github.com/fastc-lang/fastC/issues/292) (found by the sum-types work, [#241](https://github.com/fastc-lang/fastC/pull/241)), [#307](https://github.com/fastc-lang/fastC/issues/307) item 1, [#308](https://github.com/fastc-lang/fastC/issues/308) B.10
- Status: draft (implemented for 1.6 on the `feat/text-and-syntax` branch for review). Generic enums and variants imported with their enum (#292 items 5 and 6) build on RFC 0011 and are specified in its 1.6 amendment (implemented on `feat/generic-enums`).

## Summary

Five pieces of syntax that a compiler, a tokenizer or a codec written in fastC needs, landing in 1.6 so that the 2.0 grammar can freeze ([#244](https://github.com/fastc-lang/fastC/issues/244)):

1. **Character literals**: `'a'`, `'\n'`, `'\u{E9}'`. A character literal is an integer literal spelled as a character: its value is the code point, and it is typed like any integer literal.
2. **Array literals and constant tables**: `[1, 2, 3]` and `[0; 64]` wherever an `arr(T, N)` is expected (a local buffer, a field, an argument), and `const KEYWORDS: arr(u8, 4) = ['f', 'n', 'l', 't'];` for read-only tables.
3. **Sub-slices**: `at(s, lo..hi)` is the elements `lo` to `hi - 1` of a slice or an array, as a `slice(T)`. It is checked `lo <= hi <= len` at run time unless the verifier proves it, like an index.
4. **Trailing commas everywhere a list may be broken over lines** (parameters, type parameters, type arguments, closure parameters, array literals, in addition to the arguments, struct fields, struct literals, enum variants and `use` lists that already took one), and **`fastc fmt` keeps to 100 columns**: a parameter list, argument list, struct literal or array literal that would end past column 100 is written one element per line, each followed by a comma (an array of literals is filled, several to a line).
5. **`///` doc comments on struct fields, enum variants, trait and impl methods, and `extern` items**. Before, `///` was kept on top-level items only, and was a parse error inside a struct or an enum (in an `extern` block, 1.6 accepted it but kept nothing, #308 B.10).

```fastc
/// A token of the tokenizer.
struct Token {
    /// The token's kind, one of the `KIND_*` constants.
    kind: u8,
    /// Byte offset of the first byte.
    start: usize,
}

/// Is `c` one of the bytes that end a word?
const STOPS: arr(u8, 4) = [' ', '\t', '\n', ';'];

fn is_stop(c: u8) -> bool {
    let i: usize = 0;
    while i < 4 {
        if at(STOPS, i) == c {
            return true;
        }
        i += 1;
    }
    return false;
}

/// The number of words in `line`.
fn count_words(line: slice(u8)) -> usize {
    let words: usize = 0;
    let in_word = false;
    let i: usize = 0;
    @invariant(words <= i)
    @invariant(i <= line.len)
    while i < line.len {
        let stop = is_stop(at(line, i));
        if !stop && !in_word {
            words += 1;
        }
        in_word = !stop;
        i += 1;
    }
    return words;
}

fn main() -> i32 {
    let buf: arr(u8, 8) = ['a', 'b', ' ', 'c', ';', 0, 0, 0];
    let t = Token { kind: 1, start: 0 };
    let n = count_words(at(buf, 0..5));
    if (n == 2) && (t.start == 0) {
        return 0;
    }
    return 1;
}
```

## Motivation

Writing the self-hosting probe (a lexer for fastC in fastC, on the sum-types branch #241) and the browser's CSS tokenizer (#307) ran into the same gaps:

- **No character literals.** A tokenizer compares bytes with characters on every line. Without literals it compares with numbers (`if (c == 123)`) and a comment saying `{`, or with a constant per character. Reviewers and agents misread the numbers; a constant per character is boilerplate that drifts.
- **No array literals.** A keyword table, a character-class table or a state machine's transition table can't be written; neither can a local buffer, since a `let` needs an initializer and there was nothing to initialize an array with ("Arrays and slices": *a local array can't be declared from scratch*). Tables were built at run time with a `Vec` and a `push` per entry, or kept in C.
- **No sub-slices.** A parser hands a part of its input to a sub-parser; a codec reads a field out of a buffer. With no way to make a slice of part of a slice, every function took `(s, start, end)` and re-proved its own bounds, and there was no conversion from an array to a slice at all.
- **No trailing comma in parameter lists, and no line width in `fmt`.** A signature with five parameters and a contract-friendly name is long; it could not be broken one parameter per line in a way `fmt` kept, so diffs of such signatures were whole-line rewrites and the canonical form was a 160-column line.
- **`///` only on items.** A struct's fields and an enum's variants are where the meaning of a protocol lives (a token kind, an opcode). Documenting them with `//` hides the documentation from `fastc doc`, hover and the formatter's notion of what belongs to what; `///` there was a parse error, and in an `extern "C"` block it was dropped (#308 B.10).

Each of these changes the grammar, so they must land before the grammar freezes in 2.0.

## Design

### Character literals

```text
CHAR_LIT        ::= "'" ( char | escape ) "'"
char            ::= any Unicode scalar value except "'", "\" and a line break
escape          ::= "\n" | "\r" | "\t" | "\0" | "\\" | "\'" | "\""
                  | "\u{" hex [ hex [ hex [ hex [ hex [ hex ] ] ] ] ] "}"
```

- The value of a character literal is its code point: `'a'` is 97, `'\n'` is 10, `'é'` and `'\u{E9}'` are 233, `'€'` is 8364.
- **It is an integer literal.** It is typed exactly like one (RFC 0010): it takes the integer type its context fixes (an annotated `let`, an assignment, a parameter, a struct field, the other operand of a binary operator, a `case` label against the switch's value, a constant's declared type), it is an error when its value does not fit that type (`'€'` as a `u8`), and with nothing to fix its type it is an `i32`. In a contract clause it takes the type of the other operand.
- `'\u{...}'` must name a Unicode scalar value: `'\u{D800}'` (a surrogate) and `'\u{110000}'` are errors that say so. A surrogate or any other value is written as an integer (`0xD800`).
- An empty literal `''`, two characters `'ab'`, an unknown escape `'\x41'` and a missing closing quote are errors at the literal, each with the list of escapes.
- `'é'` as a `u8` is 233: the Latin-1 byte, which is what a one-byte string stores (#308 A.8, RFC 0021). It is *not* the UTF-8 encoding of `é` (two bytes). A byte of UTF-8 text compares with ASCII literals only; the guide says so.
- The formatter keeps the spelling (`'a'` stays `'a'`, `97` stays `97`).

Rejected alternatives for the type are below; the short version is that a separate `char` type would need conversions everywhere a byte is compared, and the code point type of RFC 0021 (`CodePoint`, a refined `u32`) already accepts every character literal with no proof obligation, because a literal is a constant.

### Array literals and constant tables

```text
primary         ::= ... | "[" expr { "," expr } [ "," ] "]" | "[" expr ";" const_expr "]"
const_primary   ::= ... | "[" const_expr { "," const_expr } [ "," ] "]"
                        | "[" const_expr ";" const_expr "]"
```

- `[a, b, c]` is an `arr(T, 3)`; `[v; N]` is an `arr(T, N)` holding `N` copies of `v`, which is evaluated once. `N` is a constant expression fastC evaluates (a literal or an integer `const`), at least 1. There is no empty array literal (`arr(T, 0)` does not exist in C).
- **Types.** When the context fixes an array type `arr(T, N)` (an annotated `let`, an assignment's target, a parameter, a struct field), each element is checked against `T` (so a literal element takes `T`), and the literal must have exactly `N` elements: `let a: arr(u8, 4) = [1, 2];` is an error that says *this array literal has 2 elements, but the type `arr(u8, 4)` needs 4*. Otherwise `T` is the first element's type and `N` the number of elements: `let a = [1, 2, 3];` is an `arr(i32, 3)`.
- `[v; N]` copies `v`, so `v` may not own memory (a `Vec`, a `Str`, a struct holding one; RFC 0008): `[vec::new(0); 4]` is an error that suggests listing the elements.
- Elements are evaluated left to right. In C an array literal is a fresh local array: `T tmp[N] = {a, b, c};` when no element calls a function, else the array is declared and its elements assigned in order (C leaves the order of an initializer list unspecified). `[0; N]` is `= {0}`; `[v; N]` with another `v` is a loop.
- An array literal is not allowed in a contract clause.

**Constant tables.** A `const` whose type is `arr(T, N)` holds an array literal of constants:

```fastc
const HEX: arr(u8, 16) = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f'];
const ZERO_ROW: arr(i32, 8) = [0; 8];
const SQUARES: arr(u32, 4) = [0, 1, 4, 9];
```

- Each element is checked against `T` and evaluated by fastC with the body's rules, like any constant (#163): `const T: arr(i8, 2) = [1, 200];` is an error.
- In C a table is `static T const NAME[N] = {...};`.
- **A table is read-only.** `at(TABLE, i) = v`, `TABLE = ...`, `addrm(TABLE)` and `addrm(at(TABLE, i))` are errors (*cannot assign to part of the constant `TABLE`*), as is a sub-slice of a table, since a slice can be written through (copy the table into a local first: `let t = TABLE;`). `at(TABLE, i)`, `addr(TABLE)`, copying a table into a local or field, and passing it by value (the callee copies it on entry) are fine. Before 1.6 no constant had an array type, so nothing existing changes.
- `at(TABLE, i)` is bounds-checked against `N` like any array index, and a proof removes the check (V2, V3). The verifier does not yet model a table's element values: `at(TABLE, i)` is any value of `T` (a follow-up can bind them, as constants are bound).

### Sub-slices

```text
builtin         ::= ... | "at" "(" expr "," expr ".." expr ")"
```

- `at(s, lo..hi)` is a `slice(T)` of the elements `lo`, `lo + 1`, ..., `hi - 1` of `s`, which is a `slice(T)` or an `arr(T, N)`. `lo` and `hi` are `usize` (literals take it); both bounds are always written (`at(s, 0..n)`, `at(s, i..s.len)`).
- **It traps unless `lo <= hi <= len`**, where `len` is the slice's length or `N`. It is a *bounds* check like an index: the verifier states it as the obligation `lo <= hi <= len` (a new VIR check goal, `sub_range`), and when proven at V2 or V3 the generated C has no check. At V3 an unproven one fails the build, as every unproven check does (RFC 0014).
- The result's length is `hi - lo`, and the verifier knows it, so a callee's `@requires(i < s.len)` is proven from the caller's bounds. Its elements are unknown to the verifier (a fresh SMT array), which is sound because slices may overlap and every write already forgets the elements of every other slice.
- **Arrays.** A sub-slice of an array points into the array, so the array must be a place that can be written: a local, a by-value parameter (the function's own copy), a field or element of one, or an array reached through an `mref` or a slice. Not a constant table, not an array reached through a `ref` (*cannot take a sub-slice of a place reached through a `ref`: it is read-only*), and not a temporary. This is also the first way to turn an array into a slice: `at(a, 0..N)`.
- **Escape analysis** (RFC 0007) treats a sub-slice of an array like `addrm` of the array and a sub-slice of a slice like the slice: `return at(buf, 0..n);` with a local `buf` is an error, as `return addr(buf);` is.
- **Ownership** (RFC 0008): a sub-slice borrows its base; it moves nothing.
- **No aliasing** (RFC 0016): a sub-slice of an array is a shared loan of the array, so it can't be passed to the same call as an `mref` to the array, nor held in a local while an `mref` to it is made. (Before RFC 0022 a slice could only view static data or memory from `unsafe` code, which is why slices are otherwise outside that rule.)
- A sub-slice is not allowed in a contract clause; state the property over the range of the whole slice (`forall(k in lo..hi, ...)`).
- In C: `if (lo > hi || hi > len) fc_trap();` then `(fc_slice_T){ .data = base.data + lo, .len = hi - lo }` (`base + lo` for an array), with the base and each bound evaluated once, left to right.

`s[a..b]` was the other spelling considered. fastC indexes with `at(s, i)`, not `s[i]`, so `s[a..b]` would be the only bracket index in the language and invite `s[i]`; `at(s, a..b)` reads as "the elements of `s` at `a..b`", reuses the half-open range of a quantifier (RFC 0012) and adds no keyword.

### Trailing commas and the line width

A trailing comma is now accepted at the end of:

- a parameter list (`fn`, `extern` prototypes, trait methods, spec functions, closures), except after `...` of a variadic extern;
- a type parameter list (`fn f[T, U,]`) and a type argument list (`Pair[i32, u8,]`);
- an array literal (new) and a constant table.

It was already accepted in call arguments, struct literals, struct fields, enum variants and their payload types, and `use` lists. Fixed-arity builtins (`at`, `cast`, `unwrap_or`, ...) do not take one.

`fastc fmt` keeps to **100 columns**. A parameter list (with the return type and `{` after it), an argument list, a struct literal or an array literal whose line would end past column 100 is written one element per line, indented one level, each followed by a comma; the closing delimiter goes on its own line. An array literal whose elements are all literals or names is *filled*: as many elements per line as fit. The decision depends only on the tree and the indentation, so formatting is idempotent, and a list that fits is joined back onto one line. The width is fixed, not configurable: there is one canonical form.

```fastc
fn parse_header(
    input: slice(u8),
    start: usize,
    end: usize,
    max_fields: usize,
    strict_line_endings: bool,
    allow_obsolete_folding: bool,
) -> i32 {
    return 0;
}
```

### `///` doc comments on fields, variants, methods and `extern` items

```text
struct_decl     ::= "struct" IDENT [ type_params ] "{" [ field { "," field } [ "," ] ] "}"
field           ::= { DOC_COMMENT } IDENT ":" type
variant         ::= { DOC_COMMENT } IDENT [ "(" [ type { "," type } [ "," ] ] ")" ]
extern_item     ::= { DOC_COMMENT } ( ... )
```

- `///` lines directly before a struct field, an enum variant, a trait method, an impl method, an `opaque` declaration or an item of an `extern` block are its documentation: kept in the AST (`Field::doc_comments`, `Variant::doc_comments`, `FnProto::doc_comments`, `OpaqueDecl::doc_comments`), printed back by `fmt`, and shown by the language server's hover on the field (after a `.`, or at its declaration) or the variant (`E_V`).
- `///` with nothing after it before the closing `}` is an error (*a `///` doc comment documents the next field, but none follows*) with the hint to write `//`.

### Diagnostics (#308 B.10)

- A reserved word used as a name (`err: i32` as a field, `bytes: slice(u8)` as a parameter) already reported *expected identifier* with a hint since 1.6; the hint now says the word can't name a variable, parameter or field and lists `bytes` and `opaque` among the reserved words.
- `///` inside an `extern "C"` block documents the next item instead of being dropped.

## Verification and soundness

- **Character literals** are integer literals after lexing: nothing downstream sees them.
- **Array literals** are lowered element by element in fastC's evaluation order, so a call in an element runs exactly where the source says. The verifier evaluates each element for its calls and traps; the array itself is opaque to it (as arrays were). A literal of the wrong length is a type error: before this RFC an array type's length was not compared when one array was assigned to another, and this change also fixes that (`let a: arr(u8, 8) = b;` with `b: arr(u8, 2)` copied 8 bytes out of a 2-byte array); see *Compatibility*.
- **Constant tables** are `static const` in C and every way of writing them is a type error, so a table can't change. Passing one by value casts the `const` away in C only because the callee copies its argument on entry and never writes through it (#153).
- **Sub-slices.** The check `lo <= hi <= len` is a bounds obligation with its own VIR goal, `sub_range(lo, hi, len)`, encoded as `(bvule lo hi) ∧ (bvule hi len)` on 64-bit `usize` (and in both `usize` worlds of #94). The interval tier proves it from the bounds' intervals. The C check is removed only when discharge proved the obligation for exactly that base (`len N`, or `slice s` for a named slice), as for indexes (#88); an unproven sub-slice whose length or bounds VIR can't state is a check VIR lists as unprovable, so V3 never passes over it. The Pancake backend (#260) reports a function with a sub-slice as outside its integer core, as it does for an index.
- Escape analysis and the move checker treat sub-slices as above, so a slice into a local array cannot outlive it.
- Nets: planted faults `vc-subrange-goal-true` (the obligation always holds) and the lowering of the check, killed by `tests/syntax_1_6.rs` (a sub-slice proven out of range, a callee's `@requires` over the length, an off-by-one `hi` caught at run time), and adversarial cases for a sub-slice escaping its array, a sub-slice through a `ref`, a write into a constant table and an array literal of the wrong length.

## Fit with DIRECTION.md

- **Readable by humans and agents**: `'{'` instead of `123`; a table instead of 40 `push` calls; documented fields.
- **No new keyword, no precedence**: `at(s, lo..hi)` reuses `at` and the quantifier's range; character literals are integer literals.
- **Soundness over completeness**: every new runtime check is an obligation, removed only when proven; tables are read-only by construction.
- **One canonical form**: a fixed formatter width, no configuration.

## Compatibility

Additive, for 1.6 ([VERSIONING.md](../../VERSIONING.md)):

- New tokens: `'...'` (a `'` was not valid anywhere before), `[` at the start of an expression (it was an error there), `..` inside `at(...)`. No new keyword.
- Trailing commas and `///` in more places: programs that parsed before parse to the same tree.
- **`fastc fmt` output changes** for lines that are longer than 100 columns because of a parameter list, an argument list, a struct literal or an array literal: `fastc fmt --check` reports such files until they are reformatted once (`fastc fmt` on them). This repository's examples, packages and tests were reformatted in the same change.
- **Stricter**: assigning or passing an array of one length where an array of another length is expected is now a type error (it read or wrote out of bounds before; no example or test relied on it).

## Cost

- Language surface: one literal form, one expression form (`[...]`), one builtin form (`at(s, a..b)`), two more places for `///`, more trailing commas. The grammar reference grows by about ten lines.
- Implementation: the lexer (one token and its validation), the parser, the type checker (array literals and tables, sub-slices, read-only tables, array lengths compared), the C lowering, one VIR check goal through the VC, interval tier, reference evaluator and S-expression printer, the escape and move checks, the formatter's line breaking and the language server's hover.
- Compile time: none measurable; the formatter renders a list at most twice per nesting level.

## Alternatives

- **A `char` type** (Rust): a distinct 32-bit type for character literals. Every comparison with a byte (`at(s, i) == 'a'`) would need a conversion, and a tokenizer over bytes is the main user. A typed literal gets the same readability for free; RFC 0021's `CodePoint` gives code points their own (refined) type where that matters.
- **`b'a'` byte literals** next to `'a'` code points: two literal forms for what an integer literal already expresses with context typing. Not needed while literals take their type from context.
- **`s[a..b]`** for sub-slices: see above. **A function, `slice_of(s, a, b)`**: a new reserved word (or a prelude function that can't be generic over `slice(T)` in C without a per-type instance), and it reads less like `at`.
- **A configurable line width** (`fastc.toml` `[fmt] width`): one canonical form matters more for agents and diffs than a personal width; 100 is what the repository already mostly used.
- **Allowing `[]`**: C has no zero-length arrays; `arr(T, 0)` would need a special case everywhere.
- **Doing nothing**: tokenizers and codecs keep numbers for characters and run-time tables, and the 2.0 grammar freezes without them.

## Unresolved questions

- Whether the verifier should model a constant table's elements (an SMT array with the table's values), so that a decoder driven by a table is proven from it. It is not needed for the bounds of `at(TABLE, i)`, which are proven already.
- Whether `at(s, lo..hi)` should also be allowed in contract clauses, as a value only `.len` and `at` can read.
- Whether `fastc fmt` should break long binary expressions (`&&` chains in contracts) at 100 columns too.
