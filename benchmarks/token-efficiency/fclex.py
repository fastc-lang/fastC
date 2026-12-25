"""A small, lossless fastC lexer and bracket tree for source-to-source work.

`lex(src)` returns tokens whose texts concatenate back to `src` exactly, so
every rewrite in compact.py and desugar.py preserves comments, whitespace
and line numbers except where it deliberately edits.

The lexer also knows the compound-assignment and range tokens (`+=`,
`..`, ...) that only the proposed compact dialect uses; on current fastC
they never occur.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field

TOKEN_RE = re.compile(r"""
    (?P<ws>[ \t\r\n]+)
  | (?P<comment>//[^\n]*|/\*[^*]*\*+(?:[^/*][^*]*\*+)*/)
  | (?P<string>"(?:[^"\\\n]|\\.)*")
  | (?P<float>[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9]+)?|[0-9][0-9_]*[eE][+-]?[0-9]+)
  | (?P<int>0x[0-9a-fA-F_]+|0b[01_]+|0o[0-7_]+|[0-9][0-9_]*)
  | (?P<annot>@[A-Za-z_][A-Za-z0-9_]*)
  | (?P<ident>[A-Za-z_][A-Za-z0-9_]*)
  | (?P<punct>\.\.=|<<=|>>=|\.\.|::|->|==|!=|<=|>=|&&|\|\||<<|>>|[-+*/%&|^]=|[-+*/%<>=!&|^~(){}\[\],:;.?])
  | (?P<other>.)
""", re.VERBOSE | re.DOTALL)


@dataclass
class Tok:
    kind: str   # ws comment string float int annot ident punct other
    text: str
    start: int

    @property
    def sig(self) -> bool:
        return self.kind not in ("ws", "comment")


def lex(src: str) -> list[Tok]:
    toks = []
    for m in TOKEN_RE.finditer(src):
        toks.append(Tok(m.lastgroup, m.group(), m.start()))
    return toks


def join(toks) -> str:
    return "".join(t.text for t in toks)


def strip_comments(src: str) -> str:
    """Drop comments and the blank lines they leave; keep indentation."""
    out = "".join(t.text for t in lex(src) if t.kind != "comment")
    lines = [ln.rstrip() for ln in out.split("\n")]
    kept, blank = [], False
    for ln in lines:
        if ln.strip():
            kept.append(ln)
            blank = False
        elif not blank and kept:
            kept.append("")
            blank = True
    return "\n".join(kept).strip("\n") + "\n"


# ----- operators --------------------------------------------------------------

BINOPS = {"||", "&&", "|", "^", "&", "==", "!=", "<", "<=", ">", ">=",
          "<<", ">>", "+", "-", "*", "/", "%"}
# Same-operator chains that are associative *and* whose left-to-right
# reading is the only one a reader could mean.
ASSOC_OPS = {"+", "*", "&&", "||", "&", "|", "^"}
COMPOUND_OPS = {"+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>"}
UNARY = {"!", "-", "~"}

INT_TYPES = {"i8": (-2**7, 2**7 - 1), "i16": (-2**15, 2**15 - 1),
             "i32": (-2**31, 2**31 - 1), "i64": (-2**63, 2**63 - 1),
             "u8": (0, 2**8 - 1), "u16": (0, 2**16 - 1), "u32": (0, 2**32 - 1),
             "u64": (0, 2**64 - 1), "usize": (0, 2**32 - 1), "isize": (-2**31, 2**31 - 1)}
# usize/isize use the 32-bit range: a literal must fit on every target.
FLOAT_TYPES = {"f32", "f64", "f32ieee", "f64ieee"}
NUMERIC_TYPES = set(INT_TYPES) | FLOAT_TYPES

# Keywords that take a parenthesised argument list but are not calls of
# user functions (their parens are not an expression group either).
BUILTIN_PAREN = {"cast", "addr", "addrm", "deref", "at", "sizeof", "cstr", "bytes",
                 "discard", "none", "some", "ok", "err", "is_some", "is_none", "is_ok",
                 "is_err", "unwrap", "unwrap_or", "unwrap_err", "unwrap_checked",
                 "to_raw", "to_rawm", "from_raw", "from_rawm", "from_raw_unchecked",
                 "from_rawm_unchecked", "ref", "mref", "raw", "rawm", "own", "untrusted", "slice",
                 "arr", "opt", "res", "is_nan", "is_finite", "signbit", "bit_cast", "mul_hi"}
STMT_PAREN = {"if", "while", "for", "switch"}
KEYWORDS = {"fn", "let", "const", "return", "if", "else", "while", "for", "switch", "case",
            "default", "break", "continue", "defer", "unsafe", "struct", "enum", "opaque",
            "extern", "use", "mod", "pub", "impl", "trait", "void", "true", "false", "become",
            # Reserved since 2.0 for 2.1 features (RFC 0031): never names.
            "capture", "dyn", "frozen", "view"}


def int_value(text: str) -> int | None:
    t = text.replace("_", "")
    try:
        if t.startswith(("0x", "0X")):
            return int(t, 16)
        if t.startswith("0b"):
            return int(t, 2)
        if t.startswith("0o"):
            return int(t, 8)
        return int(t)
    except ValueError:
        return None


def literal_fits(lit: str, ty: str) -> bool:
    """Can the (possibly negative) literal text become a value of `ty`?"""
    s = lit.replace(" ", "")
    neg = s.startswith("-")
    body = s[1:] if neg else s
    if ty in FLOAT_TYPES:
        return bool(re.fullmatch(r"[0-9][0-9_.eE+-]*", body))
    if ty not in INT_TYPES:
        return False
    v = int_value(body)
    if v is None:
        return False
    v = -v if neg else v
    lo, hi = INT_TYPES[ty]
    return lo <= v <= hi


# ----- bracket tree -----------------------------------------------------------

OPEN = {"(": ")", "[": "]", "{": "}"}


@dataclass
class Group:
    open: Tok
    items: list            # Tok | Group, including ws/comments
    close: Tok | None

    kind = "group"

    @property
    def sig(self) -> bool:
        return True

    @property
    def text(self) -> str:
        return flatten_text(self)


def build_tree(toks: list[Tok]) -> list:
    """Nest tokens into Groups by (), [] and {}. Unbalanced closers stay
    tokens, so the tree is total on any input."""
    root: list = []
    stack: list[tuple[Tok, list]] = []
    cur = root
    for t in toks:
        if t.kind == "punct" and t.text in OPEN:
            stack.append((t, cur))
            cur = []
            continue
        if t.kind == "punct" and t.text in (")", "]", "}") and stack \
                and OPEN[stack[-1][0].text] == t.text:
            opener, parent = stack.pop()
            parent.append(Group(opener, cur, t))
            cur = parent
            continue
        cur.append(t)
    while stack:  # unclosed groups
        opener, parent = stack.pop()
        parent.append(Group(opener, cur, None))
        cur = parent
    return root


def flatten_text(node) -> str:
    if isinstance(node, Tok):
        return node.text
    if isinstance(node, Group):
        return node.open.text + "".join(flatten_text(i) for i in node.items) + \
            (node.close.text if node.close else "")
    return "".join(flatten_text(i) for i in node)


def sig_items(items: list) -> list[int]:
    """Indices of the significant (non-ws, non-comment) items."""
    return [i for i, it in enumerate(items) if isinstance(it, Group) or it.sig]


def is_tok(node, text: str | None = None, kind: str | None = None) -> bool:
    if not isinstance(node, Tok):
        return False
    if text is not None and node.text != text:
        return False
    if kind is not None and node.kind != kind:
        return False
    return True


def is_group(node, opener: str) -> bool:
    return isinstance(node, Group) and node.open.text == opener


def compact_text(node) -> str:
    """Text without whitespace or comments, for comparing expressions."""
    if isinstance(node, list):
        return "".join(compact_text(i) for i in node)
    if isinstance(node, Group):
        return node.open.text + compact_text(node.items) + (node.close.text if node.close else "")
    return "" if not node.sig else node.text


def mk(text: str, kind: str = "punct") -> Tok:
    return Tok(kind, text, -1)


# ----- operand / chain scanning -----------------------------------------------


def _ends_operand(node) -> bool:
    if isinstance(node, Group):
        return node.open.text in "(["
    return node.kind in ("ident", "int", "float", "string") and node.text not in (
        "return", "if", "while", "else", "let", "case", "in")


def scan_operand(items: list, sig: list[int], k: int) -> int | None:
    """Starting at sig position k, consume one operand; return the sig
    position after it, or None if there is no operand at k."""
    n = len(sig)
    while k < n and is_tok(items[sig[k]]) and items[sig[k]].text in UNARY:
        k += 1
    if k >= n:
        return None
    node = items[sig[k]]
    if isinstance(node, Group):
        if node.open.text not in ("(", ""):   # "" = parens removed by a rewrite
            return None
    elif node.kind in ("ident", "int", "float", "string"):
        if node.kind == "ident" and node.text in KEYWORDS - {"true", "false"}:
            return None
    else:
        return None
    k += 1
    # postfix: calls, generic args, field access, paths
    while k < n:
        nxt = items[sig[k]]
        if isinstance(nxt, Group) and nxt.open.text in "([":
            k += 1
        elif is_tok(nxt) and nxt.text in (".", "::") and k + 1 < n \
                and is_tok(items[sig[k + 1]], kind="ident"):
            k += 2
        else:
            break
    return k


@dataclass
class Chain:
    starts: list[int] = field(default_factory=list)   # sig positions of operand starts
    ends: list[int] = field(default_factory=list)     # sig positions just past each operand
    ops: list[str] = field(default_factory=list)


def find_chains(items: list) -> tuple[list[int], list[Chain]]:
    """All maximal `operand (binop operand)+` runs at this level."""
    sig = sig_items(items)
    chains = []
    k = 0
    n = len(sig)
    while k < n:
        # Only start an operand where an operand may begin.
        prev = items[sig[k - 1]] if k > 0 else None
        if prev is not None and _ends_operand(prev):
            k += 1
            continue
        end = scan_operand(items, sig, k)
        if end is None:
            k += 1
            continue
        ch = Chain([k], [end], [])
        j = end
        while j < n and is_tok(items[sig[j]]) and items[sig[j]].text in BINOPS:
            nxt = scan_operand(items, sig, j + 1)
            if nxt is None:
                break
            ch.ops.append(items[sig[j]].text)
            ch.starts.append(j + 1)
            ch.ends.append(nxt)
            j = nxt
        if ch.ops:
            chains.append(ch)
        k = max(j, k + 1)
    return sig, chains


def walk_groups(items: list, fn) -> None:
    """Post-order: call fn(items) on every nested item list, then on items."""
    for it in items:
        if isinstance(it, Group):
            walk_groups(it.items, fn)
    fn(items)


def tree_text(items: list) -> str:
    return flatten_text(items)
