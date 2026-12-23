### Added
- Sum types and `match` ([RFC 0011](docs/rfcs/0011-sum-types-match.md),
  #243, part of #233). An enum variant may carry data (`Num(i64)`,
  `Add(usize, usize)`), built by calling it (`Expr_Num(5)`); a variant
  without data is still `E_W`. `match e { E_V(x, _) => { ... } E_W => { ... } }`
  is a statement that must handle every variant, or end with a `_` arm
  that covers something: a missing variant is `non-exhaustive match on
  ...: no arm for ...` with the arms to add, and a `_` that covers
  nothing, a duplicate or an arm after `_` are errors. Patterns are one
  level deep (a name or `_` per payload value); binders are copies, so an
  owning payload (`Str`, `Vec`) moves the matched local in that arm and
  can't be bound through a reference. `match` also reads `opt` / `res`
  (`some(x)` / `none`, `ok(v)` / `err(e)`, the same exhaustiveness rule).
  `if let E_V(x, y) = e { } else { }` tests one variant; `is(e, E_V)` is a
  `bool`, usable in contracts. Recursive data is written with an arena
  (`Vec[Node]` and `usize` children); an enum that contains itself by
  value is rejected with that hint. An enum with payloads lowers to a C
  tagged union with an explicit tag enum (`fc_tag_E`) and one constructor
  function per variant; a `match` is an `if` / `else if` chain on the tag.
  The verifier models the tag: `@ensures(is(result, Tok_Eof))` and
  `@requires(is(t, Tok_Num))` are proven or disproved, and `match`
  branches on it; payloads are unmodelled values. Ownership (RFC 0008)
  and escape analysis (RFC 0007) see payloads: an enum with an owning
  payload is owning, and one with a reference payload holds references.
  `fastc fmt`, `fastc doc`, the language server (completion, hover,
  payload types in document symbols) and the Agent Skill know the new
  forms. `match` and `is` are contextual, so they stay usable as names
  (a program's own `fn is` wins over the variant test). With the compact
  bodies of RFC 0010, a `match` scrutinee is a bare condition (a struct
  literal at its top level needs parentheses), a payload literal takes
  the variant's payload type (`Expr_Num(5)`), `let e = Expr_Num(5);`
  infers the enum, and `fastc fmt --compact` rewrites match arms and
  constructor arguments like any other code. `is(e, V)` composes with the
  bounded quantifiers of RFC 0012 (`@ensures(forall(i in 0..n,
  is(result, Tok_Num)))`). The Rocq semantics of VIR does not relate a tag
  to its enum yet, so functions that model one are left out of the formal
  differential run (`vir::sexp::beyond_the_semantics`). VIR models such an
  enum's tag, so a function that takes the address of an enum local is not
  modelled as if its tag could not change (unlike other values VIR doesn't
  track, #245).
- `examples/sum_types.fc`, `examples/expr_interpreter.fc` (a lexer,
  recursive-descent parser into an arena and evaluator for a small
  expression language, with its arithmetic proven at V3) and
  `examples/selfhost-probe/lexer.fc`, a fastC lexer written in fastC whose
  token stream `tests/selfhost_probe.rs` checks against the compiler's own
  on the prelude and several examples (#233).
- Adversarial corpus cases 180 to 187 for sum types: an `if let` without
  else, the last variant behind the tag encoding, a payload assumed in
  range, a reference escaping in a payload, an owning payload bound
  through a reference, a `_` arm that covers nothing, an enum changed
  through a pointer, and an `mref` hidden in an enum payload (the no-alias
  rule of RFC 0016 sees enum payloads).

### Changed
- The function proof cache key (format `fastc-fn-proof-v10`, after the
  solver portfolio's v9) includes every
  enum with payloads and its variants in order: adding, removing or
  reordering a variant can change a verdict about the enum's tag without
  any function's text changing. Old cache entries miss once.
- Generated C writes an `else` that holds only another `if` as
  `} else if (...) {` instead of nesting it. Only the layout of the C
  changes.
- `=>` is a token (RFC 0011); no valid program contained one outside
  strings and comments.

### Fixed
- A `const` of slice type (`const W: slice(u8) = bytes("...");`) was
  initialised with a compound literal, which is not a constant expression
  in ISO C: `gcc -Wpedantic -Werror` and MSVC rejected the generated C. It
  is a brace initializer now (found by the self-hosting probe, #233).
- With two or more slice constants, the static buffers of their
  `bytes("...")` literals were numbered in hash-map order, so the same
  program could compile to differently numbered C from one run to the
  next. They are numbered in constant-name order now.
