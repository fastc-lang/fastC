### Added
- Compact function bodies (since 1.6, RFC 0010,
  `docs/rfcs/0010-token-efficient-bodies.md`; supersedes #139). All
  additive: every 1.x program keeps compiling with the same meaning.
  `let x = e;` takes the initializer's type; an integer literal takes the
  integer type its context fixes (an annotated `let`, an assignment, a
  `return`, a parameter, including a generic one the other arguments fix,
  a struct field, an `opt` / `res` payload, the other operand of a binary
  operator), and a float literal `f32` where `f32` is expected, with an
  error for a literal that does not fit; compound assignment
  `+= -= *= /= %= &= |= ^= <<= >>=`; `-> void` may be left out (functions,
  closures, trait and extern prototypes; not spec files); a chain of one
  of `+ * && || & | ^` needs no parentheses; `if`, `while` and `switch`
  take a bare condition (no struct literal at its top level). Contract
  clauses take none of it. Each shorthand is elaborated into the long
  form's tree before verification, so C output, obligation IDs and
  verdicts are identical; `tests/body_shorthand.rs` checks pairs of
  programs and every example. `fastc fmt` keeps whichever form is written;
  `fastc fmt --compact` rewrites bodies into the compact form where the
  program stays the same. LSP hover shows an inferred `let` type. New
  guide page "Compact bodies"; the skill teaches the compact form.

### Fixed
- `fn main() -> void` (and now `fn main() { }`) is a type error,
  "`fn main` must return `i32`": it used to pass `fastc check` and then
  produce C that does not compile.
