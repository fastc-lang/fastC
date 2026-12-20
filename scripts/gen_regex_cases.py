#!/usr/bin/env python3
"""Generate crates/fastc/tests/data/regex_cases.txt for the `regex`
prelude module.

Every case is a pattern and a text. For a valid pattern the expected
result is computed with Python's `re` (`re.search` for `is_match`,
`re.finditer` spans for `find_all`), after translating the one construct
whose meaning differs: fastC's `$` matches only at the end of the text,
which is Python's `\\Z` (Python's `$` also matches before a final
newline). For an invalid pattern the expected result is fastC's error
code and offset, written by hand below, and the script checks that
Python rejects the pattern too, except for the constructs listed in
FASTC_ONLY_ERRORS that Python accepts but fastC deliberately does not.
The few cases in DIVERGENT, where fastC reports a different match end
than Python by design, carry fastC's value and are marked in the last
column.

Cases come from two sources: a hand-written table (HAND) and patterns
drawn at random from the supported grammar with a fixed seed, so the
output is reproducible. Re-run after changing either:

    python3 scripts/gen_regex_cases.py

The output columns are tab-separated: pattern as hex, text as hex,
expected result, and a human-readable repr of the pattern and text.
Expected results are `M <is_match 0|1> <start>,<end> ...` or
`E <code> <pos>`.
"""

from __future__ import annotations

import random
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "crates" / "fastc" / "tests" / "data" / "regex_cases.txt"

# Inputs every hand-written pattern is run against, plus its own list.
COMMON_TEXTS = ["", "a", "ab", "abc", "aab", "ba", "xyz", "a\nb", "abcabc"]

# (pattern, extra texts)
HAND: list[tuple[str, list[str]]] = [
    # literals and concatenation
    ("a", ["bbb", "bab"]),
    ("abc", ["xabcx", "ababc", "abab"]),
    ("hello", ["say hello world", "hell", "hellohello"]),
    # any byte but newline
    (".", ["\n", "\n\n", "x\ny"]),
    ("a.c", ["abc", "a\nc", "a.c", "ac", "axxc"]),
    ("...", ["ab", "abcd", "a\nbcd"]),
    # character classes
    ("[abc]", ["xyz", "cab", "-"]),
    ("[a-z]+", ["the quick brown fox", "ABC def", "123"]),
    ("[A-Za-z0-9_]+", ["foo_bar 42", "--", "a-b"]),
    ("[^a-z]", ["abc", "aBc", "a\nb", "123"]),
    ("[^\n]+", ["line one\nline two", "\n\n"]),
    ("[-a]", ["-", "a", "b-"]),
    ("[a-]", ["-", "a", "b-"]),
    ("[]a]", ["]", "a", "b]"]),
    ("[^]a]", ["]", "a", "b]"]),
    ("[\\]]", ["]", "x]"]),
    ("[\\-x]", ["-", "x", "y"]),
    ("[\\\\]", ["\\", "a\\b"]),
    ("[a-cx-z]+", ["abcxyz", "defw"]),
    ("[.]", [".", "a"]),
    ("[*+?]+", ["a*+?b", "ab"]),
    ("[0-9]+\\.[0-9]+", ["pi is 3.14159", "1.", ".5", "1.2.3"]),
    # anchors
    ("^a", ["ba", "\na"]),
    ("a$", ["ba", "a\n", "ab"]),
    ("^abc$", ["abc\n", "xabc"]),
    ("^", ["", "abc"]),
    ("$", ["", "abc", "abc\n"]),
    ("^$", ["", "\n"]),
    ("a^b", ["ab"]),
    ("(^a|b)+", ["aab", "bab", "abba"]),
    ("(a|$)", ["xa", "x"]),
    # star, plus, question
    ("a*", ["baaa", "aaa", "bbb"]),
    ("a+", ["baaa", "aaa", "bbb", "abaab"]),
    ("a?", ["baaa", "b"]),
    ("ab*c", ["ac", "abc", "abbbc", "abbb"]),
    ("ab+c", ["ac", "abc", "abbbc"]),
    ("ab?c", ["ac", "abc", "abbc"]),
    ("x*", ["axxb", "xx"]),
    (".*", ["abc\ndef", "\n"]),
    (".+", ["abc\ndef", "\n"]),
    ("a.*b", ["axxbyyb", "a\nb", "ab"]),
    # alternation
    ("a|b", ["cab", "c"]),
    ("cat|dog", ["hotdog cat", "cow"]),
    ("a|ab", ["ab"]),
    ("ab|a", ["ab"]),
    ("|a", ["a", "b"]),
    ("a|", ["a", "b"]),
    ("a||b", ["ab"]),
    ("x|y|z", ["zyx", "abc"]),
    # grouping
    ("(ab)+", ["ababab", "abba", "aabab"]),
    ("(a|b)*c", ["abbac", "c", "ab"]),
    ("(a|ab)(c|bcd)", ["abcd", "abc"]),
    ("(a*)(b*)", ["aabb", "bbaa"]),
    ("((a))", ["a"]),
    ("()", ["", "ab"]),
    ("()*", ["ab"]),
    ("(a|)*", ["aa", "b"]),
    ("(|a)*", ["aa", "b"]),
    ("(a?)*", ["aa", "b"]),
    ("(a*)*", ["aa", "b"]),
    ("(a*)+", ["aa", "b"]),
    ("(a+)*", ["aa", "b"]),
    ("(a*)*b", ["aaab", "aaac", "b"]),
    ("(a|aa)*c", ["aaaac", "aaaa"]),
    ("(|a)+", ["aa", "b"]),
    ("(a|)+", ["aa", "b"]),
    ("(|a)*b", ["aab", "b"]),
    ("((|a)+)*", ["aa", "b"]),
    ("((|a)*)+", ["aa", "b"]),
    ("(a*|b)*", ["abba", "ba"]),
    ("(a?b?)*", ["abba", "ba"]),
    ("((a+)+)+", ["aa", "baa"]),
    ("(||||a)+", ["aa", "b"]),
    ("((a|b)(c|d))+", ["acbdad", "abcd"]),
    ("(ab|a)(bc|c)?", ["abc", "ab"]),
    # escapes
    ("\\.", ["a.b", "ab"]),
    ("\\*\\+\\?", ["*+?", "*+"]),
    ("\\(\\)", ["()", "("]),
    ("\\[x\\]", ["[x]", "x"]),
    ("\\\\", ["\\", "a\\\\b"]),
    ("\\|", ["a|b"]),
    ("\\^\\$", ["^$"]),
    ("\\{\\}", ["{}"]),
    ("a\\nb", ["a\nb", "anb"]),
    ("\\t+", ["a\t\tb"]),
    ("\\-", ["-"]),
    ("]", ["]", "a]"]),
    ("a,b", ["a,b"]),
    # realistic
    ("[a-z]+@[a-z]+\\.[a-z]+", ["mail bob@example.com now", "bob@example"]),
    ("[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]", ["on 2026-12-20.", "2026-1-2"]),
    ("(GET|POST) /[a-z/]*", ["GET /index/a HTTP", "PUT /x", "POST /"]),
    ("^[ \t]*#", ["  # comment", "x # no"]),
]

# The one known difference from Python. Both engines report a match for
# exactly the same texts, and the leftmost match starts at the same
# offset, but when a repeated group can match the empty string the END
# of the match can differ: Python's backtracking stops a loop at the
# first empty iteration on the current path, while the Pike VM keeps one
# thread per NFA state, so a state reached by two paths gets the
# higher-priority path's history. (Rust's `regex` differs from Python on
# the same patterns, in other ways.) A random differential run of 20 000
# cases found 8 such differences, all of this shape. The expected values
# below are fastC's; the script checks that Python agrees on `is_match`
# and on the first match's start.
DIVERGENT: dict[tuple[str, str], str] = {
    ("(a*|b)*", "ab"): "M 1 0,2 2,2",
    ("(a*|b)*", "abc"): "M 1 0,2 2,2 3,3",
    ("(a*|b)*", "aab"): "M 1 0,3 3,3",
    ("(a*|b)*", "abcabc"): "M 1 0,2 2,2 3,5 5,5 6,6",
    ("(a*|b)*", "abba"): "M 1 0,2 2,2 2,4 4,4",
}

# Patterns fastC rejects: (pattern, code, pos). Codes are listed in
# `regex::error_message`.
ERRORS: list[tuple[str, int, int]] = [
    (")", 1, 0),
    ("a)", 1, 1),
    ("(a))", 1, 3),
    ("(", 2, 0),
    ("(a", 2, 0),
    ("a(b(c)", 2, 1),
    ("*", 3, 0),
    ("+a", 3, 0),
    ("?", 3, 0),
    ("a|*b", 3, 2),
    ("(*a)", 3, 1),
    ("^*", 3, 1),
    ("$+", 3, 1),
    ("a**", 4, 2),
    ("a+*", 4, 2),
    ("a*?", 4, 2),
    ("a??", 4, 2),
    ("a*+", 4, 2),
    ("[", 5, 0),
    ("[a", 5, 0),
    ("[^", 5, 0),
    ("[]", 5, 0),
    ("[a\\", 5, 2),
    ("[z-a]", 6, 1),
    ("[b-a]", 6, 1),
    ("\\", 7, 0),
    ("a\\", 7, 1),
    ("\\d", 7, 0),
    ("\\w+", 7, 0),
    ("\\s", 7, 0),
    ("\\b", 7, 0),
    ("(a)\\1", 7, 3),
    ("[\\d]", 7, 1),
    ("a{2}", 8, 1),
    ("a{2,3}", 8, 1),
    ("{", 8, 0),
    ("}", 8, 0),
    ("(" * 257 + ")" * 257, 9, 256),
]

# Error cases Python accepts (it has these features, or treats the
# braces as literals); fastC rejects them on purpose.
FASTC_ONLY_ERRORS = {
    "a*?", "a??", "a*+", "\\d", "\\w+", "\\s", "\\b", "(a)\\1", "[\\d]",
    "a{2}", "a{2,3}", "{", "}", "(" * 257 + ")" * 257,
}


def to_python(pattern: str) -> str:
    """Rewrite an unescaped `$` outside a class to `\\Z`."""
    out = []
    i = 0
    in_class = False
    class_start = 0
    while i < len(pattern):
        c = pattern[i]
        if c == "\\" and i + 1 < len(pattern):
            out.append(pattern[i : i + 2])
            i += 2
            continue
        if in_class:
            # `]` right after `[` or `[^` is literal.
            if c == "]" and i > class_start:
                in_class = False
        elif c == "[":
            in_class = True
            class_start = i + 1
            if i + 1 < len(pattern) and pattern[i + 1] == "^":
                class_start = i + 2
        elif c == "$":
            out.append("\\Z")
            i += 1
            continue
        out.append(c)
        i += 1
    return "".join(out)


def expected(pattern: str, text: str) -> str:
    rx = re.compile(to_python(pattern))
    found = 1 if rx.search(text) else 0
    spans = " ".join(f"{m.start()},{m.end()}" for m in rx.finditer(text))
    return f"M {found} {spans}".rstrip()


def random_pattern(rng: random.Random, depth: int = 0) -> str:
    """A random pattern from the supported grammar."""
    def atom() -> str:
        r = rng.random()
        if r < 0.45:
            return rng.choice("abc")
        if r < 0.55:
            return "."
        if r < 0.7:
            body = rng.choice(["a", "b", "ab", "a-c", "bc", "a\n"])
            return "[" + ("^" if rng.random() < 0.4 else "") + body + "]"
        if r < 0.75:
            return rng.choice("^$")
        if depth < 3:
            return "(" + random_pattern(rng, depth + 1) + ")"
        return rng.choice("abc")

    def piece() -> str:
        a = atom()
        if a not in ("^", "$") and rng.random() < 0.4:
            a += rng.choice("*+?")
        return a

    def concat() -> str:
        return "".join(piece() for _ in range(rng.randint(0 if depth else 1, 3)))

    branches = [concat() for _ in range(1 if rng.random() < 0.7 else rng.randint(2, 3))]
    return "|".join(branches)


def random_text(rng: random.Random) -> str:
    return "".join(rng.choice("aabbc\n") for _ in range(rng.randint(0, 8)))


def main() -> int:
    lines = []
    seen = set()

    def add(pattern: str, text: str, result: str, note: str = "") -> None:
        key = (pattern, text)
        if key in seen:
            return
        seen.add(key)
        lines.append(
            f"{pattern.encode().hex()}\t{text.encode().hex()}\t{result}\t"
            f"{pattern!r} {text!r}{note}"
        )

    for pattern, texts in HAND:
        for text in COMMON_TEXTS + texts:
            want = expected(pattern, text)
            ours = DIVERGENT.get((pattern, text))
            if ours is not None:
                py, mine = want.split(), ours.split()
                if py[:2] != mine[:2] or py[2].split(",")[0] != mine[2].split(",")[0]:
                    print(f"{pattern!r} {text!r}: is_match or start differs",
                          file=sys.stderr)
                    return 1
                add(pattern, text, ours, note=f" (Python: {want})")
            else:
                add(pattern, text, want)

    for pattern, code, pos in ERRORS:
        if pattern not in FASTC_ONLY_ERRORS:
            try:
                re.compile(to_python(pattern))
            except re.error:
                pass
            else:
                print(f"Python accepts {pattern!r}; list it in FASTC_ONLY_ERRORS",
                      file=sys.stderr)
                return 1
        add(pattern, "a", f"E {code} {pos}")

    rng = random.Random(65)
    patterns: set[str] = set()
    while len(patterns) < 300:
        pattern = random_pattern(rng)
        if pattern in patterns:
            continue
        patterns.add(pattern)
        for _ in range(4):
            text = random_text(rng)
            add(pattern, text, expected(pattern, text))

    OUT.parent.mkdir(parents=True, exist_ok=True)
    header = (
        "# Generated by scripts/gen_regex_cases.py; do not edit by hand.\n"
        f"# Expected values from Python {sys.version_info.major}.{sys.version_info.minor} `re`.\n"
        "# pattern_hex<TAB>text_hex<TAB>expected<TAB>repr\n"
    )
    OUT.write_text(header + "\n".join(lines) + "\n")
    print(f"wrote {len(lines)} cases to {OUT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
