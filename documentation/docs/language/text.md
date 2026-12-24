# Text: code points, UTF-8, UTF-16 and one-byte strings

*Since 1.6* ([RFC 0021](https://github.com/fastc-lang/fastC/blob/main/docs/rfcs/0021-text-types.md)).
`Str` holds bytes, normally UTF-8. The prelude adds what code that
decodes, encodes or stores text in other forms needs:

| | What it is |
|---|---|
| `unicode::CodePoint` | a Unicode scalar value: a `u32` at most `0x10FFFF` that is not a surrogate (a refined type) |
| `utf8::`, `utf16::` | decode the code point at an index of a `slice(u8)` / `slice(u16)`, give its length, encode into a slice or onto a `Vec`, validate |
| `unicode::Str16`, `str16::` | a 16-bit string: UTF-16 code units, lone surrogates allowed (WTF-16), as JavaScript strings and the DOM hold text |
| `unicode::Latin1`, `latin1::` | a one-byte string: each byte one code point, U+0000 to U+00FF |

Import the types with `use unicode::{CodePoint, Str16, Latin1};`.

## Code points

`CodePoint` is a [refined type](refinements.md):
`u32 where (self <= 0x10FFFF) && ((self < 0xD800) || (self > 0xDFFF))`.
A value flowing into one (a parameter, a `let`, a field, a `return`) is a
`refinement` obligation, proven from the context or checked at run time.
`unicode::is_scalar(c)` (and `is_code_point`, `is_surrogate`,
`is_latin1`) state their result exactly in their `@ensures`, so a guard
proves the flow:

```fastc
use unicode::CodePoint;

/// `c` as a code point, or U+FFFD when it isn't one.
fn scalar_or_replacement(c: u32) -> CodePoint {
    if unicode::is_scalar(c) {
        return c;
    }
    return unicode::REPLACEMENT;
}
```

## Decoding and encoding

The codecs work at an index of a slice, so a tokenizer can decode as it
scans without copying:

| Function | Result |
|---|---|
| `utf8::decode_at(s, i)` | the code point of the well-formed sequence at `s[i]`, or `utf8::INVALID` (`0x110000`) |
| `utf8::len_at(s, i)` | its length, 1 to 4; for an ill-formed sequence, how many bytes one U+FFFD replaces (its *maximal subpart*, as the Unicode Standard, WHATWG and Python decode) |
| `utf8::encode_into(cp, out, i)` | writes the encoding at `out[i..]`, returns its length, or 0 when it doesn't fit |
| `utf8::push(out, cp)`, `utf8::len_of(cp)` | appends it to a `Vec[u8]`; its length |
| `utf8::is_valid(s)`, `utf8::count(s)` | is `s` well-formed; how many code points (each ill-formed part once) |
| `utf16::decode_at(s, i)`, `utf16::len_at(s, i)` | WTF-16: a surrogate pair is one code point; any other unit, a lone surrogate included, is itself |
| `utf16::encode_into`, `utf16::push`, `utf16::len_of` | the same for UTF-16 (a surrogate code point is written as itself) |
| `utf16::is_well_formed(s)`, `utf16::is_high(u)`, `utf16::is_low(u)` | no lone surrogate; the surrogate ranges |

UTF-8 well-formedness is the Unicode Standard's (Table 3-7): no overlong
form, no surrogate, nothing past U+10FFFF, and a sequence cut short by the
end of the slice is ill-formed.

Every one of these functions is proven at V3, `@panics(never)` included,
from the prelude's own source when fastC is built: their C keeps no check
but their `@requires`, and a `@panics(never)` function can call them. Their
`@ensures` are what a caller's proof uses:

<!-- doc-test: level "V3" -->
```fastc
/// The number of code points in `s`, counting each ill-formed part once.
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
    if code_points(bytes("héllo")) == 5 {
        return 0;
    }
    return 1;
}
```

Lossy decoding writes U+FFFD where `decode_at` returns `INVALID` and
moves on by `len_at`:

<!-- doc-test: run-stdout -->
```fastc
fn main() -> i32 {
    let s = bytes("a€😀");
    let i: usize = 0;
    while i < s.len {
        let cp = utf8::decode_at(s, i);
        if cp == utf8::INVALID {
            cp = unicode::REPLACEMENT;
        }
        io::print_i64(cast(i64, cp));
        io::put_char(32);
        i = i + utf8::len_at(s, i);
    }
    io::put_char(10);
    return 0;
}
```

```text
97 8364 128512 
```

## 16-bit and one-byte strings

`Str16` and `Latin1` are owned strings on a `Vec`, made, changed and
released through `str16::` and `latin1::`, like `Str` through `str::`.
The conversions:

| Function | Result |
|---|---|
| `str16::from_str(s)` | UTF-8 to UTF-16; ill-formed bytes become U+FFFD, one per maximal subpart |
| `str16::to_str(s)` | UTF-16 to UTF-8; a lone surrogate becomes U+FFFD |
| `latin1::from_str16(s)`, `latin1::from_str(s)` | `some` when every code point is at most U+00FF |
| `latin1::to_str16(s)`, `latin1::to_str(s)` | widen, or encode as UTF-8 |

<!-- doc-test: run-stdout -->
```fastc
use unicode::{Str16, Latin1};

fn main() -> i32 {
    let text: Str = str::from_cstr(cstr("naïve 😀"));
    let wide: Str16 = str16::from_str(addr(text));
    // 7 code points, the last of them two units.
    io::print_i64(cast(i64, str16::unit_count(addr(wide))));
    io::put_char(10);
    let narrow = latin1::from_str16(addr(wide));
    if is_none(narrow) {
        io::println(cstr("does not fit in one byte per character"));
    }
    if let some(n) = narrow {
        latin1::dispose(addrm(n));
    }
    str16::dispose(addrm(wide));
    str::dispose(addrm(text));
    return 0;
}
```

```text
8
does not fit in one byte per character
```

A `Str16` may hold a lone surrogate (`str16::push_unit`): it stays a
lone surrogate when decoded (`str16::code_point_at`), and
`str16::is_well_formed` says whether the string is UTF-16 as well.

## See also

- [Refinement types](refinements.md), for `CodePoint`.
- `fastc doc utf8` (and `utf16`, `unicode`, `str16`, `latin1`) for every
  signature and contract.
