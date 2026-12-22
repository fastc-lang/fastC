#!/usr/bin/env python3
"""Reference data for the prelude's UTF-8 and UTF-16 codecs (RFC 0021).

Writes `crates/fastc/tests/data/text_reference.txt`, which
`crates/fastc/tests/text_codecs.rs` checks fastC's codecs against, so the
tests need no Python. Each line is one case:

    utf8 <hex bytes> -> <hex code points>
    utf16 <hex units> -> <hex code points>

`utf8` cases decode with Python's own UTF-8 codec and `errors="replace"`,
which replaces each maximal subpart of an ill-formed sequence with one
U+FFFD (the Unicode Standard's recommended practice, as the WHATWG
Encoding Standard and ICU do). `utf16` cases decode as WTF-16: Python's
`utf-16-le` codec with `errors="surrogatepass"` keeps a lone surrogate as
its own code point.

The inputs are the classic decoder stress cases (Markus Kuhn's
UTF-8-test.txt sections 2 to 5, the Unicode Standard's Table 3-8
examples), every lead or stray continuation byte before each range boundary,
three- and four-byte sequences at the boundaries of
Table 3-7's ranges, truncations of each at every length, and a fixed
pseudo-random sample (seeded, so the file is reproducible).

Usage: python3 scripts/text_reference.py [--check]
"""

import argparse
import random
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "crates/fastc/tests/data/text_reference.txt"

# The edges of the byte ranges of Table 3-7.
BOUNDARY = [0x41, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC2, 0xF4, 0xFF]


def utf8_cases():
    cases = []
    # Kuhn sections 2-5 and Table 3-8.
    fixed = [
        b"\x00", b"\xc2\x80", b"\xe0\xa0\x80", b"\xf0\x90\x80\x80",
        b"\x7f", b"\xdf\xbf", b"\xef\xbf\xbf", b"\xf4\x8f\xbf\xbf",
        b"\xed\x9f\xbf", b"\xee\x80\x80", b"\xef\xbf\xbd", b"\xf4\x90\x80\x80",
        b"\x80", b"\xbf", b"\x80\xbf", b"\x80\xbf\x80", b"\x80\xbf\x80\xbf",
        bytes(range(0x80, 0xC0)),
        b"\xc0 \xc1 \xc2 \xdf ", b"\xe0 \xef \xf0 \xf7 \xf8 \xfb \xfc \xfd ",
        b"\xc0", b"\xe0\x80", b"\xf0\x80\x80", b"\xf8\x80\x80\x80", b"\xfc\x80\x80\x80\x80",
        b"\xdf", b"\xef\xbf", b"\xf7\xbf\xbf", b"\xfb\xbf\xbf\xbf", b"\xfd\xbf\xbf\xbf\xbf",
        b"\xc0\xe0\x80\xf0\x80\x80\xdf\xef\xbf\xf7\xbf\xbf",
        b"\xfe", b"\xff", b"\xfe\xfe\xff\xff",
        b"\xc0\xaf", b"\xe0\x80\xaf", b"\xf0\x80\x80\xaf", b"\xf8\x80\x80\x80\xaf",
        b"\xc1\xbf", b"\xe0\x9f\xbf", b"\xf0\x8f\xbf\xbf",
        b"\xed\xa0\x80", b"\xed\xad\xbf", b"\xed\xae\x80", b"\xed\xaf\xbf",
        b"\xed\xb0\x80", b"\xed\xbe\x80", b"\xed\xbf\xbf",
        b"\xed\xa0\x80\xed\xb0\x80", b"\xed\xaf\xbf\xed\xbf\xbf",
        b"\xef\xbf\xbe", b"\xef\xbf\xbf",
        b"\x61\xf1\x80\x80\xe1\x80\xc2\x62\x80\x63\x80\xbf\x64",
        b"\x61\xF1\x80\x80\xE1\x80\xC2\x62\x80\x63\x80\xBF\x64",
        b"\xf0\x80\x80\x41", b"\xc0\xaf\xe0\x80\xbf\xf0\x81\x82\x41",
        b"\xed\xa0\x80\xed\xbf\xbf\xed\xaf\x41", b"\xf4\x91\x92\x93\xff\x41\x80\xbf\x42",
        b"\xe1\x80\xe2\xf0\x91\x92\xf1\xbf\x41",
        "héllo wörld € 😀 𐍈".encode(),
    ]
    cases.extend(fixed)
    # Every single byte, and every lead or stray continuation byte before
    # each boundary byte (`text_codecs.rs` also runs every two-byte
    # sequence against Rust's decoder).
    for a in range(256):
        cases.append(bytes([a]))
        if a >= 0x80:
            for b in BOUNDARY:
                cases.append(bytes([a, b]))
    # Three and four bytes at the boundaries, and their truncations.
    for a in range(0xE0, 0xF8):
        for b in BOUNDARY:
            for c in BOUNDARY:
                cases.append(bytes([a, b, c]))
                if a >= 0xF0:
                    for d in (0x41, 0x80, 0xBF, 0xC0):
                        cases.append(bytes([a, b, c, d]))
    rng = random.Random(323)
    pool = BOUNDARY + list(range(0x80, 0xC0, 7)) + [0x20, 0x61]
    for _ in range(2000):
        n = rng.randint(1, 12)
        cases.append(bytes(rng.choice(pool) for _ in range(n)))
    for _ in range(500):
        s = "".join(chr(rng.choice([rng.randint(0, 0x7F), rng.randint(0x80, 0x7FF),
                                    rng.randint(0x800, 0xD7FF), rng.randint(0xE000, 0xFFFF),
                                    rng.randint(0x10000, 0x10FFFF)])) for _ in range(rng.randint(1, 6)))
        b = s.encode()
        # Cut it at a random point, to end inside a sequence.
        cases.append(b[: rng.randint(1, len(b))])
    seen = set()
    out = []
    for c in cases:
        if c not in seen:
            seen.add(c)
            out.append(c)
    return out


def utf16_cases():
    cases = []
    units = [0x0000, 0x0041, 0x007F, 0x00FF, 0x0100, 0xD7FF, 0xD800, 0xD801, 0xDBFF,
             0xDC00, 0xDC01, 0xDFFF, 0xE000, 0xFFFD, 0xFFFF]
    for a in units:
        cases.append([a])
        for b in units:
            cases.append([a, b])
            for c in (0xD800, 0xDC00, 0x0041):
                cases.append([a, b, c])
    rng = random.Random(16)
    for _ in range(1000):
        n = rng.randint(1, 8)
        cases.append([rng.choice(units + [rng.randint(0, 0xFFFF)]) for _ in range(n)])
    return cases


def render():
    lines = []
    for b in utf8_cases():
        cps = [ord(ch) for ch in b.decode("utf-8", errors="replace")]
        lines.append("utf8 %s -> %s" % (b.hex(), " ".join("%x" % c for c in cps)))
    for u in utf16_cases():
        raw = b"".join(x.to_bytes(2, "little") for x in u)
        cps = [ord(ch) for ch in raw.decode("utf-16-le", errors="surrogatepass")]
        lines.append("utf16 %s -> %s" % (" ".join("%04x" % x for x in u),
                                         " ".join("%x" % c for c in cps)))
    return "\n".join(lines) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true", help="fail if the file is out of date")
    args = ap.parse_args()
    text = render()
    if args.check:
        if OUT.read_text() != text:
            print(f"{OUT} is out of date: run scripts/text_reference.py", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(text)
    print(f"wrote {OUT}: {text.count(chr(10))} cases")
    return 0


if __name__ == "__main__":
    sys.exit(main())
