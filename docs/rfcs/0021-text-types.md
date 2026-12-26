# RFC: Text types: code points, UTF-16 / WTF-16 and one-byte strings, proven UTF-8 and UTF-16 codecs

- Author(s): fastC maintainers
- Discussion: [#323](https://github.com/fastc-lang/fastC/issues/323), from [#307](https://github.com/fastc-lang/fastC/issues/307) item 1 and [#308](https://github.com/fastc-lang/fastC/issues/308) A.8 (rbrowse)
- Status: draft (implemented for 1.6 on the `feat/323-text-types` branch for review)

## Summary

The prelude gains the text types a browser engine (and any parser, tokenizer or protocol stack) builds on:

1. **`unicode::CodePoint`**, a refinement of `u32`: a Unicode scalar value, `<= 0x10FFFF` and not a surrogate. Character literals (RFC 0022) and every value the decoders return as a scalar value are `CodePoint`s with no runtime check.
2. **Proven codecs.** `utf8::` and `utf16::` decode a code point at an index of a `slice(u8)` / `slice(u16)`, give the number of bytes or units it took, and encode a code point into a slice or onto a `Vec`. UTF-16 decoding is WTF-16: a lone surrogate decodes to itself, so every sequence of units round-trips. Every codec function is `@verify(V3)` and `@panics(never)`, **proven from the prelude's own source when fastC is built**: its C has no check left but its `@requires`, and a `@panics(never)` caller can rely on it.
3. **`unicode::Str16`**, a 16-bit string (UTF-16 code units, lone surrogates allowed), and **`unicode::Latin1`**, a one-byte string (each byte one code point, U+0000 to U+00FF), with a `Str`-like API in `str16::` and `latin1::`, and conversions between `Str` (UTF-8), `Str16` and `Latin1` with contracts.

```fastc
use unicode::{CodePoint, Str16};

/// The number of code points in the UTF-8 text `s`, counting each
/// ill-formed sequence once.
@verify(V3)
@panics(never)
@ensures(result <= s.len)
fn code_points(s: slice(u8)) -> usize {
    let i: usize = 0;
    let n: usize = 0;
    @invariant(i <= s.len)
    @invariant(n <= i)
    while i < s.len {
        i = i + utf8::len_at(s, i);
        n = n + 1;
    }
    return n;
}

fn main() -> i32 {
    let e: CodePoint = 233; // 'é' with RFC 0022's character literals
    let s: Str16 = str16::make();
    str16::push_code_point(addrm(s), e);
    str16::push_code_point(addrm(s), 0x1F600);
    let units = str16::unit_count(addr(s));
    str16::dispose(addrm(s));
    // "hé" is three bytes of UTF-8 and two code points.
    if (units == 3) && (code_points(bytes("hé")) == 2) {
        return 0;
    }
    return 1;
}
```

## Motivation

Every area of a browser handles text (#307 item 1): the HTML and CSS tokenizers decode UTF-8 by hand today; JavaScript strings and the DOM are UTF-16 with lone surrogates allowed (WTF-16); every competitive engine stores text that fits in one byte per character as one-byte strings (#308 A.8), since widening everything to 16 bits doubles string memory. Each of these was written per project, in C or in fastC without proofs, and the decoders are exactly the code where an off-by-one reads past a buffer.

The type of a code point is also a language decision: character literals (RFC 0022) need to say what they are, and a refined `u32` must be settled before the 2.0 grammar freezes (#244). Unicode property tables (general category, line break, normalization, ...) ship as data and libraries built on these types land in 2.1; they need the types first.

## Design

### Code points

```text
mod unicode {
    pub type CodePoint = u32 where (self <= 0x10FFFF) && ((self < 0xD800) || (self > 0xDFFF));
    pub const MAX: u32 = 0x10FFFF;
    pub const REPLACEMENT: u32 = 0xFFFD;
    pub fn is_code_point(c: u32) -> bool;    // c <= 0x10FFFF
    pub fn is_surrogate(c: u32) -> bool;     // 0xD800 <= c <= 0xDFFF
    pub fn is_scalar(c: u32) -> bool;        // a CodePoint
    pub fn is_latin1(c: u32) -> bool;        // c <= 0xFF
}
```

`CodePoint` is an ordinary refined type (RFC 0000): a value flowing into a `CodePoint` (a parameter, a `let`, a field, a return) is an obligation, proven from the context or checked at run time. A character literal is an integer literal, so `let c: CodePoint = 'é';` is a constant flow, proven syntactically; `'\u{D800}'` is already a lex error. Each predicate's `@ensures` states it exactly, so a guard `if unicode::is_scalar(c)` proves the flow.

The types live in the module `unicode` (`use unicode::{CodePoint, Str16, Latin1};`) so that the prelude adds no top-level type name a program may already use.

### UTF-8

| Function | Contract |
|---|---|
| `utf8::len_of(cp: CodePoint) -> usize` | 1 to 4, exactly by `cp`'s range |
| `utf8::decode_at(s: slice(u8), i: usize) -> u32` | `@requires(i < s.len)`; the scalar value of the well-formed sequence at `s[i]`, else `utf8::INVALID` (`0x110000`); an ASCII byte decodes to itself |
| `utf8::len_at(s: slice(u8), i: usize) -> usize` | `@requires(i < s.len)`; 1 to 4, at most `s.len - i`: the sequence's length, or for an ill-formed one the length of its *maximal subpart*, which one U+FFFD replaces |
| `utf8::encode_into(cp: CodePoint, out: slice(u8), i: usize) -> usize` | `@requires(i <= out.len)`; the bytes written (1 to 4) at `out[i..]`, or 0 when they don't fit; the 1- and 2-byte results are stated byte by byte |
| `utf8::push(out: mref(Vec[u8]), cp: CodePoint)` | appends the encoding |
| `utf8::is_valid(s: slice(u8)) -> bool` | is all of `s` well-formed |
| `utf8::count(s: slice(u8)) -> usize` | the number of decoding steps, `<= s.len` |

Well-formedness follows the Unicode Standard's Table 3-7 exactly: no overlong forms, no surrogates (`ED A0..BF`), nothing past U+10FFFF (`F4 90..`), and a sequence cut short by the end of the slice is ill-formed. Lossy decoding (`decode_at`, U+FFFD on `INVALID`, advance by `len_at`) replaces each maximal subpart of an ill-formed sequence with one U+FFFD, the Unicode Standard's recommended practice, which the WHATWG Encoding Standard, Python's `errors="replace"` and ICU follow.

`decode_at` and `len_at` are two functions rather than one returning a pair because every result a contract can describe is a scalar: the verifier models integers and slice elements, not struct fields (VIR), so each function's postcondition is proven and usable by its callers.

### UTF-16 and WTF-16

| Function | Contract |
|---|---|
| `utf16::len_of(cp: u32) -> usize` | `@requires(cp <= 0x10FFFF)`; 2 iff `cp > 0xFFFF` |
| `utf16::is_high(u: u16)`, `utf16::is_low(u: u16)` | the surrogate ranges, exactly |
| `utf16::decode_at(s: slice(u16), i: usize) -> u32` | `@requires(i < s.len)`; `<= 0x10FFFF`; a high surrogate followed by a low one is the code point they encode, any other unit (a lone surrogate included) is itself |
| `utf16::len_at(s: slice(u16), i: usize) -> usize` | 1 or 2, at most `s.len - i` |
| `utf16::encode_into(cp: u32, out: slice(u16), i: usize) -> usize` | `@requires(cp <= 0x10FFFF)`; units written (1 or 2) or 0 when they don't fit; a surrogate code point is written as itself |
| `utf16::push(out: mref(Vec[u16]), cp: u32)` | appends the encoding |
| `utf16::is_well_formed(s: slice(u16)) -> bool` | no lone surrogate |

Decoding is total (WTF-16): there is no invalid unit sequence, and decoding then encoding gives the same units back, which is what JavaScript strings and DOM text need. `is_well_formed` says whether a sequence is also UTF-16.

### One-byte and 16-bit strings

```text
mod unicode {
    pub struct Str16 { data: Vec[u16] }   // UTF-16 code units, WTF-16 allowed
    pub struct Latin1 { data: Vec[u8] }   // one byte per code point, U+0000..U+00FF
}
```

`str16::` mirrors `str::`: `make`, `dispose`, `unit_count`, `unit_at`, `push_unit`, `push_code_point`, `code_point_at` and `code_point_len_at` (WTF-16), `is_well_formed`, `eq`. `latin1::` likewise: `make`, `dispose`, `len`, `code_point_at` (`<= 255`), `push` (`@requires(cp <= 255)`), `eq`; `unicode::is_latin1(cp)` says whether a code point fits.

Conversions:

| Function | Meaning |
|---|---|
| `str16::from_str(s: ref(Str)) -> Str16` | UTF-8 to UTF-16; ill-formed bytes become U+FFFD per maximal subpart |
| `str16::to_str(s: ref(Str16)) -> Str` | to UTF-8; a lone surrogate becomes U+FFFD |
| `latin1::from_str16(s: ref(Str16)) -> opt(Latin1)` | `some` when every unit is `<= 0xFF` |
| `latin1::to_str16(s: ref(Latin1)) -> Str16` | one unit per character |
| `latin1::from_str(s: ref(Str)) -> opt(Latin1)` | `some` when the UTF-8 is well-formed and every code point `<= 0xFF` |
| `latin1::to_str(s: ref(Latin1)) -> Str` | to UTF-8, 1 or 2 bytes per character |

The conversions read the strings' buffers through slices that private helpers in `str16::` and `latin1::` make inside each function, while nothing else can change the buffer, and hand them to the proven codecs. No slice over a string's buffer is ever handed to the caller (a slice can be written through; RFC 0017's views are the way to get one).

### Proven when fastC is built

Prelude functions are trusted and skipped by verification. That is not enough for codecs a `@panics(never)` program depends on: their C would keep its bounds checks, and the panics analysis would rightly report that a caller can trap. So the prelude's functions that declare `@verify(V3)` are now **proven when fastC is built**:

- `tests/text_codecs.rs` takes every prelude module with such a function, compiles it from `prelude::PRELUDE_SRC` (renamed, so it doesn't clash with the prelude's own) as a user program, and requires each of them to be proven at V3: every safety check, every contract clause but `@requires`, every call site, a modelled body, and a proven `@panics(never)`. It also checks that the set it proves is exactly the set lowering trusts.
- Lowering compiles those functions with no safety or contract check left but their `@requires`, which stay checked on entry since a caller may not prove them (`prelude::is_proven_by_build`).
- The panics analysis takes them at their word, as it does a verified user function, and a caller's proof that relies on their `@ensures` lists no `callee_runtime_check` assumption (`DischargeReport::proven_by_build`).

The prelude source is compiled into the `fastc` binary, so the proof covers exactly the code a build uses, and a user's build pays nothing for it. The alternative, proving them in every user build that calls them, was rejected: it costs solver time per build (and needs Z3 where a build otherwise doesn't) for a result that never changes.

The codecs (`unicode::is_*`, `utf8::`, `utf16::`) are the first such functions. The string types' functions allocate and stay trusted prelude code, as `str::` is.

## Verification and soundness

- Every codec function is proven at V3 with `@panics(never)` in `tests/text_codecs.rs`, from the prelude's own source, which CI runs on every change. Nothing about them is assumed beyond what any V3 function assumes (stack depth, termination). THREAT_MODEL.md records that their checks are left out on the strength of that test.
- **Differential tests** build the codecs' generated C with every C compiler found (gcc, clang; MSVC and clang-cl in CI) and compare: the UTF-8 decoder against Rust's (`std::str::from_utf8` and `Utf8Error::error_len`, which implement the same maximal-subpart practice) on every one- and two-byte sequence, every three- and four-byte sequence on the boundaries of Table 3-7, every 97th code point followed by a continuation byte, and 20,000 random near-UTF-8 strings; and against Python's codec (`errors="replace"`) on the 13,000 cases of `tests/data/text_reference.txt` (stress cases, boundaries, truncations, random), generated by `scripts/text_reference.py` and checked in so the tests need no Python. The UTF-16 decoder is compared with Rust's `decode_utf16` (an unpaired surrogate kept as itself, i.e. WTF-16) on every single unit, every triple of boundary units and 20,000 random strings, and Python's `surrogatepass` decoding agrees on its cases. Both encoders are compared with Rust's on every value from 0 to `0x110000`.
- A refined `CodePoint` parameter is an obligation at each call, so a caller can't hand the encoders a surrogate or a value past U+10FFFF without a proof or a runtime check.
- `Str16` and `Latin1` hold a `Vec`, so they follow the ownership rules of RFC 0008 (moved, released once).

## Fit with DIRECTION.md

- **Soundness over completeness**: the codecs are proven, not trusted; the conversions that allocate are trusted prelude code like `str::`.
- **Not a large language**: no new type constructor, keyword or syntax; one refined alias and two structs in a module.
- **Readable signatures**: `cp: CodePoint` says what it holds; WTF-16 is explicit where it applies.

## Compatibility

Additive, for 1.6. New prelude modules `unicode`, `utf8`, `utf16`, `str16`, `latin1`: a program with a top-level module of one of those names gets a redefinition error and must rename it. A local type named `CodePoint` can coexist with `unicode::CodePoint`. Import the latter explicitly in modules that use the Unicode refinement. `Str16` and `Latin1` are module structs and add no top-level name.

## Cost

- Compile time: the prelude grows by about 25 KB of source, parsed with the rest; no proof runs in a user's build.
- Implementation: about 700 lines of prelude fastC, two runtime helpers that make a slice over a buffer, the lowering and panics-analysis rule for proven-by-build functions, and the test that proves them.

## Alternatives

- **A `char` type** distinct from `u32`: see RFC 0022; a refined `u32` keeps arithmetic on code points (ranges, offsets) free of conversions.
- **Returning a struct `{ cp, len }` from one decode function**: its fields could not be stated in a postcondition the verifier proves, so callers would get no proven facts.
- **Trusting the prelude codecs** (keeping their checks): a `@panics(never)` caller could never use them.
- **Proving them in every build that calls them**: see *Proven when fastC is built*.
- **A `Vec[u16]` view with the `Str` API instead of `Str16`**: a nominal type keeps "units of a string" apart from "a vector of numbers" in signatures, as `Str` does for bytes.
- **UTF-16 only (no WTF-16)**: JavaScript strings and the DOM may hold lone surrogates; rejecting them would make the type useless for its main user.

## Unresolved questions

- Whether `str::as_bytes` / `vec::as_bytes` (RFC 0017) should be the way to run the codecs on a `Str` directly, or `str::` should grow `utf8_*` wrappers.
- Whether more prelude functions (the `Str` and `Vec` ones that only read) should be proven when fastC is built the same way.
- The Unicode property tables (#307 item 1): their data format and versioning.
