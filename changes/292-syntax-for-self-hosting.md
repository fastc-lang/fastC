### Added
- **The 1.6 syntax for self-hosting** (#292, RFC 0022,
  `docs/rfcs/0022-syntax-for-self-hosting.md`):
  - **Character literals**: `'a'`, `'\n'`, `'\''`, `'\u{E9}'`, `'€'`. A
    character literal is an integer literal spelled as a character (its
    code point), typed like any integer literal: `c == 'a'` with `c: u8`
    compares bytes, `'€'` as a `u8` is an error. `''`, two characters, an
    unknown escape and a surrogate (`'\u{D800}'`) are errors that say why.
    `fmt` keeps the spelling.
  - **Array literals**: `[1, 2, 3]` and `[0; 64]` wherever an `arr(T, N)`
    is expected, typed by the context (an element count that differs from
    the type's is an error), evaluated left to right, `[v; N]` evaluating
    `v` once. A local buffer can now be declared.
  - **Constant tables**: `const HEX: arr(u8, 16) = ['0', '1', ...];`,
    emitted as `static T const NAME[N]`. A table is read-only: assigning
    an element, `addrm` of it and a sub-slice of it are errors.
  - **Sub-slices**: `at(s, lo..hi)` is the `slice(T)` of elements `lo` to
    `hi - 1` of a slice or an array, checked `lo <= hi <= len` at run time.
    The check is a bounds obligation (a new VIR goal, `sub_range`) that the
    verifier proves and removes at V2/V3, and the result's length is known
    to it, so a callee's `@requires(i < s.len)` is proven from the bounds.
    A sub-slice of an array needs a writable place, escape analysis
    keeps a sub-slice of a local array from outliving it, and the no-alias
    rule (RFC 0016) treats it as a shared loan of the array.
  - **Trailing commas** in parameter lists (functions, prototypes, trait
    methods, spec functions, closures), type parameter and type argument
    lists, and array literals.
  - **`///` doc comments on struct fields, enum variants, trait and impl
    methods, and `extern` items** (an `extern` block's `///` was a parse
    error, #308 B.10); `fmt` keeps them and the language server shows a
    field's or variant's on hover. `///` that documents nothing is an error.
- **`fastc fmt` keeps to 100 columns** (RFC 0022): a parameter list,
  argument list, struct literal or array literal that would end past column
  100 is written one element per line with trailing commas (an array of
  literals is filled, several to a line), and joined back when it fits.
- `examples/tokenizer_1_6.fc`, a small tokenizer using all of the above,
  and adversarial cases 210 to 214 (a sub-slice past the end, a sub-slice
  of a local escaping, writes into a constant table, an array copied from
  a shorter one, a writable sub-slice through a `ref`), with the fault
  `vc-subrange-goal-true`.

### Changed
- `fastc fmt` output changes for lines over 100 columns made of a long
  parameter list, argument list, struct literal or array literal, so
  `fastc fmt --check` reports such files until they are formatted once.
  This repository's examples and benchmarks were reformatted.
- The hint for a reserved word used as a name now says it can't be the
  name of a variable, a parameter, a field or a function, and lists
  `bytes` and `opaque` (#308 B.10).

### Changed (stricter)
- An array's length is part of its type when one array is assigned,
  passed or returned where another is expected: `let b: arr(u8, 8) = a;`
  with `a: arr(u8, 2)` is now a type error. Before, the copy read past the
  end of the shorter array.
