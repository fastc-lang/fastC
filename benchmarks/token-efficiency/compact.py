#!/usr/bin/env python3
"""Rewrite current fastC into the proposed compact dialect, one candidate
at a time, for static token estimation (RFC 0010, token-efficient bodies).

Each candidate is a function `src -> (new_src, sites)`. None of them
touches the specification layer: anything inside `@requires(...)`,
`@ensures(...)` or another annotation's argument list is left alone, and
only C4 (`-> void`) and C8 (capability parameters) edit a signature at all.

The compact output does not compile with today's fastc; desugar.py turns
the subset that the eval scaffold uses back into current fastC.

    python3 compact.py FILE.fc --candidates C1 C4      # print the rewrite
    python3 compact.py FILE.fc --dialect eval          # the eval subset
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fclex import (ASSOC_OPS, BINOPS, BUILTIN_PAREN, COMPOUND_OPS, NUMERIC_TYPES,  # noqa: E402
                   Group, Tok, build_tree, compact_text, find_chains, is_group,
                   is_tok, lex, literal_fits, mk, sig_items, tree_text)

CAP_FIELDS = {"fs_read", "fs_write", "net_connect", "net_listen", "proc_spawn",
              "time_read", "rand", "env_read"}

# ----- signature table ---------------------------------------------------------


class SigTable:
    """Return types of free functions, keyed by bare and module-qualified
    name. Ambiguous names map to None."""

    def __init__(self) -> None:
        self.ret: dict[str, str | None] = {}
        self.generic: dict[str, bool] = {}      # return type mentions a type parameter
        self.has_params: dict[str, bool] = {}   # declared with [T, ...] at all
        self.params: dict[str, list[str] | None] = {}   # parameter types
        self.tparams: dict[str, list[str]] = {}         # type parameter names

    def add_source(self, src: str) -> None:
        self._walk(build_tree(lex(src)), [], in_impl=False)

    def _put(self, key: str, ret: str, generic: bool, has_params: bool,
             params: list[str] | None = None, tparams: list[str] | None = None) -> None:
        if key in self.ret and (self.ret[key] != ret or self.params.get(key) != params):
            self.ret[key] = None
            self.params[key] = None
        else:
            self.ret[key] = ret
            self.params[key] = params
            self.tparams[key] = tparams or []
        self.generic[key] = self.generic.get(key, False) or generic
        self.has_params[key] = self.has_params.get(key, False) or has_params

    def _walk(self, items: list, mods: list[str], in_impl: bool) -> None:
        sig = sig_items(items)
        for p, i in enumerate(sig):
            node = items[i]
            if is_tok(node, "mod") and p + 2 < len(sig) and is_group(items[sig[p + 2]], "{"):
                self._walk(items[sig[p + 2]].items, mods + [items[sig[p + 1]].text], in_impl)
            elif is_tok(node, "impl") or is_tok(node, "trait"):
                for q in range(p + 1, min(p + 8, len(sig))):
                    if is_group(items[sig[q]], "{"):
                        break
            elif is_tok(node, "fn") and p + 2 < len(sig) and is_tok(items[sig[p + 1]], kind="ident"):
                name = items[sig[p + 1]].text
                q = p + 2
                generics: set[str] = set()
                tnames: list[str] = []
                if is_group(items[sig[q]], "["):
                    g = items[sig[q]]
                    # [K: Hash + Eq, V] -> K, V (bounds dropped)
                    for part in split_level(g.items, ","):
                        if part and is_tok(g.items[part[0]], kind="ident"):
                            tnames.append(g.items[part[0]].text)
                    generics = set(tnames)
                    q += 1
                if q >= len(sig) or not is_group(items[sig[q]], "("):
                    continue
                ptypes = list(parse_params(items[sig[q]]).values())
                q += 1
                ret = "void"
                if q < len(sig) and is_tok(items[sig[q]], "->"):
                    parts = []
                    q += 1
                    while q < len(sig) and not is_group(items[sig[q]], "{") \
                            and not is_tok(items[sig[q]], ";"):
                        parts.append(items[sig[q]])
                        q += 1
                    ret = compact_text(parts)
                uses_generic = bool(generics) and any(
                    re.search(rf"\b{re.escape(g)}\b", ret) for g in generics)
                for k in range(len(mods) + 1):
                    key = "::".join(mods[k:] + [name])
                    self._put(key, ret, uses_generic, bool(generics), ptypes, tnames)

    def is_plain(self, path: str) -> bool:
        """Known, unambiguous and not generic: its parameter types are fixed."""
        return self.ret.get(path) is not None and not self.has_params.get(path, True)

    def call_type(self, path: str, arg_types: list[str | None]) -> str | None:
        """Return type of a call, solving type parameters from the
        argument types when the function is generic."""
        ret = self.ret.get(path)
        if ret is None:
            return None
        if not self.generic.get(path):
            return ret
        params, tnames = self.params.get(path), self.tparams.get(path, [])
        if params is None or len(params) != len(arg_types):
            return None
        binding: dict[str, str] = {}
        for pat, got in zip(params, arg_types):
            if got is None or not any(re.search(rf"\b{t}\b", pat) for t in tnames):
                continue
            rx = re.escape(pat)
            seen = set()
            for t in tnames:
                def repl(m, t=t):
                    if t in seen:
                        return f"(?P={t})"
                    seen.add(t)
                    return f"(?P<{t}>.+?)"
                rx = re.sub(rf"\b{t}\b", repl, rx)
            m = re.fullmatch(rx, got)
            if not m:
                return None
            for t, v in m.groupdict().items():
                if binding.setdefault(t, v) != v:
                    return None
        if any(re.search(rf"\b{t}\b", ret) and t not in binding for t in tnames):
            return None
        for t, v in binding.items():
            ret = re.sub(rf"\b{t}\b", v, ret)
        return ret

    def lookup(self, path: str) -> str | None:
        if self.generic.get(path):
            return None
        return self.ret.get(path)


_SIGS: SigTable | None = None


def default_sigs() -> SigTable:
    """Signature table over the prelude, built once."""
    global _SIGS
    if _SIGS is None:
        _SIGS = SigTable()
        try:
            from corpus import prelude_source
            _SIGS.add_source(prelude_source())
        except Exception:  # noqa: BLE001 - table is best effort
            pass
    return _SIGS


# ----- helpers -----------------------------------------------------------------


def _strip_ws(items: list) -> list:
    sig = sig_items(items)
    if not sig:
        return []
    return items[sig[0]:sig[-1] + 1]


def is_spec_group(items: list, idx: int) -> bool:
    """Is items[idx] the argument list of an annotation (`@requires(...)`)?"""
    sig = sig_items(items)
    pos = sig.index(idx) if idx in sig else -1
    return pos > 0 and is_tok(items[sig[pos - 1]], kind="annot")


def walk_body(items: list, fn: Callable[[list, object], None], owner=None) -> None:
    """Post-order walk over every item list, skipping annotation arguments.
    `owner` is the significant node before the group the list belongs to."""
    sig = sig_items(items)
    for p, i in enumerate(sig):
        it = items[i]
        if isinstance(it, Group):
            if p > 0 and is_tok(items[sig[p - 1]], kind="annot"):
                continue
            walk_body(it.items, fn, items[sig[p - 1]] if p > 0 else None)
    fn(items, owner)


def split_level(items: list, sep: str) -> list[list[int]]:
    """Significant indices of `items`, split at tokens `sep`."""
    parts: list[list[int]] = [[]]
    for i in sig_items(items):
        if is_tok(items[i], sep):
            parts.append([])
        else:
            parts[-1].append(i)
    return parts


def _is_call_group(prev) -> bool:
    if prev is None:
        return False
    if isinstance(prev, Group):
        return prev.open.text == "["
    return prev.kind == "ident" and prev.text not in ("if", "while", "for", "switch",
                                                      "return", "else", "in")


# ----- type inference (C1) -------------------------------------------------------


def infer(nodes: list, env: dict[str, str], sigs: SigTable, full: bool) -> str | None:
    """Type of the expression made of significant nodes, if determinable.
    `full=False` only uses what a reader sees in the initializer itself."""
    if not nodes:
        return None
    if len(nodes) == 1:
        n = nodes[0]
        if isinstance(n, Group):
            if n.open.text == "(":
                return infer([n.items[i] for i in sig_items(n.items)], env, sigs, full)
            return None
        if n.kind == "int":
            return "i32"
        if n.kind == "float":
            return "f64"
        if n.text in ("true", "false"):
            return "bool"
        if full and n.kind == "ident" and n.text in env:
            return env[n.text]
        return None
    if len(nodes) == 2 and is_tok(nodes[0], "-") and is_tok(nodes[1]) and nodes[1].kind in ("int", "float"):
        return "i32" if nodes[1].kind == "int" else "f64"
    if len(nodes) == 2 and is_tok(nodes[0]) and is_group(nodes[1], "("):
        head, grp = nodes[0].text, nodes[1]
        inner = grp.items
        if head == "cast":
            parts = split_level(inner, ",")
            return compact_text([inner[i] for i in parts[0]]) if len(parts) >= 2 else None
        if head == "cstr":
            return "raw(u8)"
        if head == "bytes":
            return "slice(u8)"
        if head in ("addr", "addrm") and full:
            s = sig_items(inner)
            if len(s) == 1 and is_tok(inner[s[0]], kind="ident") and inner[s[0]].text in env:
                w = "ref" if head == "addr" else "mref"
                return f"{w}({env[inner[s[0]].text]})"
            return None
        if full and nodes[0].kind == "ident" and head not in BUILTIN_PAREN:
            return sigs.call_type(head, _arg_types(grp, env, sigs))
        return None
    if len(nodes) == 2 and is_tok(nodes[0], kind="ident") and is_group(nodes[1], "{") \
            and nodes[0].text[:1].isupper():
        return nodes[0].text
    # path call: a :: b :: c (args)
    if full and len(nodes) >= 4 and is_group(nodes[-1], "(") and \
            all(is_tok(x, kind="ident") if j % 2 == 0 else is_tok(x, "::")
                for j, x in enumerate(nodes[:-1])):
        return sigs.call_type(compact_text(nodes[:-1]), _arg_types(nodes[-1], env, sigs))
    # one binary operator
    items = nodes
    sig = list(range(len(items)))
    _, chains = find_chains(items)
    if len(chains) == 1 and len(chains[0].ops) == 1 and chains[0].starts[0] == 0 \
            and chains[0].ends[-1] == len(sig):
        op = chains[0].ops[0]
        if op in ("==", "!=", "<", "<=", ">", ">=", "&&", "||"):
            return "bool"
        if full:
            ch = chains[0]
            left = infer(items[ch.starts[0]:ch.ends[0]], env, sigs, full)
            right = infer(items[ch.starts[1]:ch.ends[1]], env, sigs, full)
            if left and right and left == right:
                return left
            if op not in ("<<", ">>"):
                lit = {"i32", "f64"}
                if left and right is None and left not in lit:
                    return left
                if right and left is None and right not in lit:
                    return right
    return None


def _arg_types(group: Group, env: dict[str, str], sigs: "SigTable") -> list[str | None]:
    parts = [p for p in split_level(group.items, ",") if p]
    return [infer([group.items[i] for i in p], env, sigs, True) for p in parts]


def parse_params(group: Group) -> dict[str, str]:
    env = {}
    for part in split_level(group.items, ","):
        if len(part) >= 3 and is_tok(group.items[part[1]], ":"):
            env[group.items[part[0]].text] = compact_text([group.items[i] for i in part[2:]])
    return env


def c1_let_infer(src: str, full: bool = True, sigs: SigTable | None = None) -> tuple[str, int]:
    """C1: drop `: T` from `let x: T = init` when init's type is T."""
    sigs = sigs or default_sigs()
    tree = build_tree(lex(src))
    count = 0

    def fn_bodies(items: list, sig: list[int]) -> dict[int, dict[str, str]]:
        """sig position of each fn body `{` at this level -> its params."""
        out = {}
        for p in range(len(sig) - 2):
            if not (is_tok(items[sig[p]], "fn") and is_tok(items[sig[p + 1]], kind="ident")):
                continue
            q = p + 2
            if q < len(sig) and is_group(items[sig[q]], "["):
                q += 1
            if q >= len(sig) or not is_group(items[sig[q]], "("):
                continue
            params = parse_params(items[sig[q]])
            for r in range(q + 1, len(sig)):
                if is_group(items[sig[r]], "{"):
                    out[r] = params
                    break
                if is_tok(items[sig[r]], ";"):
                    break
        return out

    def do_level(items: list, env: dict[str, str]) -> None:
        nonlocal count
        sig = sig_items(items)
        bodies = fn_bodies(items, sig)
        p = 0
        while p < len(sig):
            node = items[sig[p]]
            if isinstance(node, Group):
                if p > 0 and is_tok(items[sig[p - 1]], kind="annot"):
                    p += 1
                    continue
                inner_env = env
                if p in bodies:
                    inner_env = dict(bodies[p])
                do_level(node.items, inner_env)
                p += 1
                continue
            if is_tok(node, "let") and p + 3 < len(sig) and is_tok(items[sig[p + 2]], ":"):
                name = items[sig[p + 1]].text
                q = p + 3
                while q < len(sig) and not is_tok(items[sig[q]], "="):
                    q += 1
                if q >= len(sig):
                    p += 1
                    continue
                ty = compact_text([items[sig[j]] for j in range(p + 3, q)])
                e = q + 1
                while e < len(sig) and not is_tok(items[sig[e]], ";"):
                    e += 1
                init = [items[sig[j]] for j in range(q + 1, e)]
                for g in init:   # inner lets/groups
                    if isinstance(g, Group):
                        do_level(g.items, env)
                got = infer(init, env, sigs, full)
                env[name] = ty
                # `ghost let` keeps its type (fastC 1.6: ghost code is
                # verification code).
                ghost = p > 0 and is_tok(items[sig[p - 1]], "ghost")
                if got is not None and got == ty and not ghost:
                    # remove from just after the name up to (not incl.) '='
                    for j in range(sig[p + 1] + 1, sig[q]):
                        items[j] = mk("")
                    items[sig[q]] = mk(" =")
                    count += 1
                p = e
                continue
            p += 1

    do_level(tree, {})
    return tree_text(tree), count


# ----- C2: contextual literal typing -------------------------------------------


def _literal_cast(node_cast, grp) -> tuple[str, str] | None:
    if not (is_tok(node_cast, "cast") and is_group(grp, "(")):
        return None
    parts = split_level(grp.items, ",")
    if len(parts) != 2:
        return None
    ty = compact_text([grp.items[i] for i in parts[0]])
    val = [grp.items[i] for i in parts[1]]
    if ty not in NUMERIC_TYPES:
        return None
    if len(val) == 1 and is_tok(val[0]) and val[0].kind in ("int", "float"):
        lit = val[0].text
    elif len(val) == 2 and is_tok(val[0], "-") and is_tok(val[1]) and val[1].kind in ("int", "float"):
        lit = "-" + val[1].text
    else:
        return None
    if not literal_fits(lit, ty):
        return None
    if ty in ("f32", "f64") and re.fullmatch(r"-?[0-9_]+", lit):
        lit += ".0"
    return ty, lit


def _is_bare_literal(nodes: list) -> bool:
    if len(nodes) == 1 and is_tok(nodes[0]) and nodes[0].kind in ("int", "float"):
        return True
    if len(nodes) == 2 and is_tok(nodes[0], "-") and is_tok(nodes[1]) and nodes[1].kind in ("int", "float"):
        return True
    return len(nodes) == 2 and _literal_cast(nodes[0], nodes[1]) is not None


def c2_literal_typing(src: str, sigs: SigTable | None = None) -> tuple[str, int]:
    """C2: `cast(T, 5)` -> `5` where the context fixes T: the other operand
    of a binary operator, an annotated `let`, an assignment, a `return`,
    or an argument of a known non-generic function. (The draft also
    counted an `at` index; fastC 1.6 leaves it alone, see the RFC.)"""
    sigs = sigs or default_sigs()
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        _, chains = find_chains(items)
        in_chain: dict[int, list] = {}
        for ch in chains:
            for a, b in zip(ch.starts, ch.ends):
                others = [(c, d) for c, d in zip(ch.starts, ch.ends) if c != a]
                in_chain[a] = [b, others]
        args = None
        if _is_call_group(owner):
            name = owner.text if isinstance(owner, Tok) else None
            if name == "at":
                args = "at"
            elif name and name not in BUILTIN_PAREN and sigs.is_plain(name):
                args = "call"
        p = 0
        while p + 1 < len(sig):
            res = _literal_cast(items[sig[p]], items[sig[p + 1]])
            if res is None:
                p += 1
                continue
            ok = False
            prev = items[sig[p - 1]] if p > 0 else None
            nxt = items[sig[p + 2]] if p + 2 < len(sig) else None
            if p in in_chain and in_chain[p][0] == p + 2:
                others = in_chain[p][1]
                ok = any(not _is_bare_literal([items[sig[j]] for j in range(c, d)])
                         for c, d in others)
            elif is_tok(prev, "return") and is_tok(nxt, ";"):
                ok = True
            elif is_tok(prev, "=") and (is_tok(nxt, ";") or nxt is None):
                # annotated let or assignment; an unannotated let has no context
                q = p - 2
                while q >= 0 and not is_tok(items[sig[q]], ";") and not is_tok(items[sig[q]], "let") \
                        and not isinstance(items[sig[q]], Group):
                    q -= 1
                is_let = q >= 0 and is_tok(items[sig[q]], "let")
                ok = (not is_let) or any(is_tok(items[sig[j]], ":") for j in range(q, p))
            elif args and (prev is None or is_tok(prev, ",")) and (nxt is None or is_tok(nxt, ",")):
                # Not an `at` index: it accepts any integer type, so in
                # fastC 1.6 `at(a, 0)` keeps an `i32` index (as in 1.5)
                # rather than meaning `at(a, cast(usize, 0))`.
                ok = args == "call"
            if ok:
                items[sig[p]] = mk(res[1], "int")
                items[sig[p + 1]] = mk("")
                count += 1
            p += 2

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C3: same-operator chains --------------------------------------------------

ADDITIVE = {"+", "-"}


def _flatten_ok(op_outer: str, ops_inner: list[str], family: bool) -> bool:
    if family and op_outer in ADDITIVE and all(o in ADDITIVE for o in ops_inner):
        return True
    return op_outer in ASSOC_OPS and all(o == op_outer for o in ops_inner)


def c3_chains(src: str, family: bool = False) -> tuple[str, int]:
    """C3: `((a + b) + c)` -> `(a + b + c)`. Only left-nested groups are
    flattened: `a + (b + c)` evaluates (and can overflow) differently, so
    it keeps its parentheses. With `family=True`, `+` and `-` mix."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig, chains = find_chains(items)
        for ch in chains:
            s0, e0 = ch.starts[0], ch.ends[0]
            if e0 != s0 + 1 or not is_group(items[sig[s0]], "("):
                continue
            g = items[sig[s0]]
            gsig, gch = find_chains(g.items)
            if len(gch) != 1 or gch[0].starts[0] != 0 or gch[0].ends[-1] != len(gsig):
                continue
            if all(_flatten_ok(op, gch[0].ops, family) for op in ch.ops[:1]) and \
                    all(_flatten_ok(op, gch[0].ops + ch.ops, family) for op in ch.ops):
                items[sig[s0]] = Group(mk(""), _strip_ws(g.items), mk(""))
                count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C4: optional -> void ------------------------------------------------------


def c4_void(src: str) -> tuple[str, int]:
    """C4: drop `-> void` on function declarations, prototypes and closures."""
    toks = lex(src)
    sig = [i for i, t in enumerate(toks) if t.sig]
    count = 0
    for k in range(1, len(sig) - 2):
        a, b, c = toks[sig[k]], toks[sig[k + 1]], toks[sig[k + 2]]
        prev = toks[sig[k - 1]]
        if a.text == "->" and b.text == "void" and c.text in ("{", ";") and prev.text in (")", "|"):
            if c.text == ";" and _in_fn_type(toks, sig, k):
                continue
            for j in range(sig[k - 1] + 1, sig[k + 2]):
                toks[j] = mk("")
            toks[sig[k + 2]] = mk(" " + c.text if c.text == "{" else c.text)
            count += 1
    return "".join(t.text for t in toks), count


def _in_fn_type(toks, sig, k) -> bool:
    """`let f: fn(i32) -> void = ...;` style: a fn type, not a prototype."""
    depth = 0
    for j in range(k - 1, -1, -1):
        t = toks[sig[j]].text
        if t == ")":
            depth += 1
        elif t == "(":
            depth -= 1
            if depth == 0:
                before = toks[sig[j - 1]].text if j > 0 else ""
                return before == "fn"
    return False


# ----- C5: paren-free conditions -------------------------------------------------


def c5_cond_parens(src: str) -> tuple[str, int]:
    """C5: `if (c) {` -> `if c {`, likewise `while` and `switch`."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        for p in range(len(sig) - 2):
            kw, g, body = items[sig[p]], items[sig[p + 1]], items[sig[p + 2]]
            if is_tok(kw) and kw.text in ("if", "while", "switch") and is_group(g, "(") \
                    and is_group(body, "{"):
                inner = _strip_ws(g.items)
                if not inner:
                    continue
                items[sig[p + 1]] = Group(mk(""), inner, mk(""))
                # make sure there is a space on both sides
                if sig[p + 1] == sig[p] + 1:
                    items[sig[p]] = mk(kw.text + " ", "ident")
                if sig[p + 2] == sig[p + 1] + 1:
                    items[sig[p + 2]] = Group(mk(" {"), body.items, body.close)
                count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C6: compact for over ranges -----------------------------------------------


def c6_for_range(src: str) -> tuple[str, int]:
    """C6: `for (let i: T = A; (i < B); i = (i + 1)) {` -> `for i in A..B {`."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        for p in range(len(sig) - 2):
            kw, g = items[sig[p]], items[sig[p + 1]]
            if not (is_tok(kw, "for") and is_group(g, "(") and is_group(items[sig[p + 2]], "{")):
                continue
            parts = split_level(g.items, ";")
            if len(parts) != 3:
                continue
            init = [g.items[i] for i in parts[0]]
            cond = [g.items[i] for i in parts[1]]
            step = compact_text([g.items[i] for i in parts[2]])
            if len(init) < 6 or not is_tok(init[0], "let") or not is_tok(init[2], ":"):
                continue
            var = init[1].text
            eq = next((j for j, x in enumerate(init) if is_tok(x, "=")), None)
            if eq is None:
                continue
            start = tree_text(init[eq + 1:]).strip()
            if len(cond) == 1 and is_group(cond[0], "("):
                cond = [cond[0].items[i] for i in sig_items(cond[0].items)]
            if len(cond) < 3 or not is_tok(cond[0], var) or not is_tok(cond[1]) \
                    or cond[1].text not in ("<", "<="):
                continue
            end = tree_text(cond[2:]).strip()
            if not re.fullmatch(rf"{var}=\({var}\+(1|cast\([a-z0-9]+,1\))\)", step):
                continue
            rng = ".." if cond[1].text == "<" else "..="
            items[sig[p]] = mk(f"for {var} in {start}{rng}{end}", "ident")
            for j in range(sig[p] + 1, sig[p + 1] + 1):
                items[j] = mk("")
            count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C7: implicit & at call sites ----------------------------------------------


def c7_implicit_ref(src: str, include_mref: bool = False) -> tuple[str, int]:
    """C7: `f(addr(x))` -> `f(x)`; with include_mref also `addrm(x)`."""
    tree = build_tree(lex(src))
    count = 0
    wrappers = {"addr", "addrm"} if include_mref else {"addr"}

    def fn(items: list, owner) -> None:
        nonlocal count
        if not _is_call_group(owner) or (isinstance(owner, Tok) and owner.text in BUILTIN_PAREN):
            return
        for part in split_level(items, ","):
            if len(part) == 2 and is_tok(items[part[0]]) and items[part[0]].text in wrappers \
                    and is_group(items[part[1]], "("):
                items[part[0]] = mk("")
                g = items[part[1]]
                items[part[1]] = Group(mk(""), _strip_ws(g.items), mk(""))
                count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C8: capability parameter sugar ---------------------------------------------


def c8_caps(src: str) -> tuple[str, int]:
    """C8: `c: ref(CapFsRead)` -> `c: CapFsRead` in signatures, and
    `addr(caps.fs_read)` -> `caps.fs_read` at call sites. Capabilities
    are only ever passed by shared reference, so the `ref` carries no
    information."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        for p in range(len(sig) - 1):
            a, g = items[sig[p]], items[sig[p + 1]]
            if not (is_tok(a) and is_group(g, "(")):
                continue
            s = sig_items(g.items)
            if a.text == "ref" and len(s) == 1 and g.items[s[0]].text.startswith("Cap"):
                items[sig[p]] = mk("")
                items[sig[p + 1]] = Group(mk(""), [g.items[s[0]]], mk(""))
                count += 1
            elif a.text == "addr" and len(s) >= 3 and g.items[s[-1]].text in CAP_FIELDS \
                    and is_tok(g.items[s[-2]], "."):
                items[sig[p]] = mk("")
                items[sig[p + 1]] = Group(mk(""), _strip_ws(g.items), mk(""))
                count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C9: compound assignment ------------------------------------------------------


def c9_compound(src: str) -> tuple[str, int]:
    """C9: `x = (x + y);` -> `x += y;` (also in a `for` step)."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        for p, i in enumerate(sig):
            if not is_tok(items[i], "="):
                continue
            q = p - 1
            while q >= 0 and not is_tok(items[sig[q]], ";") and not is_group(items[sig[q]], "{") \
                    and not (is_tok(items[sig[q]]) and items[sig[q]].text in ("let", "{", "}")):
                q -= 1
            if q >= 0 and is_tok(items[sig[q]], "let"):
                continue
            lhs = [items[sig[j]] for j in range(q + 1, p)]
            e = p + 1
            while e < len(sig) and not is_tok(items[sig[e]], ";"):
                e += 1
            rhs = [items[sig[j]] for j in range(p + 1, e)]
            if not lhs:
                continue
            if len(rhs) == 1 and is_group(rhs[0], "("):
                inner = rhs[0].items
            else:
                inner = rhs
            isig, ich = find_chains(inner)
            if len(ich) != 1 or len(ich[0].ops) != 1 or ich[0].starts[0] != 0 \
                    or ich[0].ends[-1] != len(isig):
                continue
            ch = ich[0]
            op = ch.ops[0]
            if op not in COMPOUND_OPS:
                continue
            left = [inner[isig[j]] for j in range(ch.starts[0], ch.ends[0])]
            if compact_text(left) != compact_text(lhs):
                continue
            right_txt = tree_text(inner[isig[ch.starts[1]]:isig[ch.ends[1] - 1] + 1]).strip()
            items[i] = mk(f"{op}=")
            for j in range(i + 1, sig[e - 1] + 1):
                items[j] = mk("")
            items[i + 1] = mk(" " + right_txt)
            count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- C10, C11: indexing and deref sugar -------------------------------------------


def c10_index(src: str) -> tuple[str, int]:
    """C10: `at(a, i)` -> `a[i]`."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        for p in range(len(sig) - 1):
            a, g = items[sig[p]], items[sig[p + 1]]
            if is_tok(a, "at") and is_group(g, "("):
                parts = split_level(g.items, ",")
                if len(parts) != 2:
                    continue
                base = tree_text(g.items[parts[0][0]:parts[0][-1] + 1])
                idx = tree_text(g.items[parts[1][0]:parts[1][-1] + 1])
                items[sig[p]] = mk(f"{base}[{idx}]", "ident")
                items[sig[p + 1]] = mk("")
                count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


def c11_deref(src: str) -> tuple[str, int]:
    """C11: `deref(x)` -> `x` when read (not as an assignment target)."""
    tree = build_tree(lex(src))
    count = 0

    def fn(items: list, owner) -> None:
        nonlocal count
        sig = sig_items(items)
        for p in range(len(sig) - 1):
            a, g = items[sig[p]], items[sig[p + 1]]
            nxt = items[sig[p + 2]] if p + 2 < len(sig) else None
            if is_tok(a, "deref") and is_group(g, "(") and not is_tok(nxt, "="):
                s = sig_items(g.items)
                if len(s) == 1 and is_tok(g.items[s[0]], kind="ident"):
                    items[sig[p]] = mk("")
                    items[sig[p + 1]] = Group(mk(""), [g.items[s[0]]], mk(""))
                    count += 1

    walk_body(tree, fn)
    return tree_text(tree), count


# ----- registry ------------------------------------------------------------------------

Transform = Callable[[str], tuple[str, int]]

CANDIDATES: dict[str, tuple[str, Transform, str]] = {
    # id: (title, transform, compatibility)
    "C1a": ("let inference, initializer shows the type (literal, cast, struct literal)",
            lambda s: c1_let_infer(s, full=False), "additive 1.x"),
    "C1": ("let inference, full (also calls, variables, arithmetic)",
           lambda s: c1_let_infer(s, full=True), "additive 1.x"),
    "C2": ("contextual literal typing (`cast(T, 5)` -> `5`)", c2_literal_typing, "additive 1.x"),
    "C3": ("same-operator chains `a + b + c` (left-nested only)", c3_chains, "additive 1.x"),
    "C3b": ("C3 plus mixed `+`/`-` chains", lambda s: c3_chains(s, family=True), "additive 1.x"),
    "C4": ("optional `-> void`", c4_void, "additive 1.x"),
    "C5": ("paren-free `if`/`while`/`switch` conditions", c5_cond_parens, "additive 1.x"),
    "C6": ("`for i in a..b` over ranges", c6_for_range, "additive 1.x"),
    "C7": ("implicit `addr` at call sites (ref only)", c7_implicit_ref, "additive 1.x"),
    "C7m": ("implicit `addr` and `addrm` at call sites",
            lambda s: c7_implicit_ref(s, include_mref=True), "additive 1.x"),
    "C8": ("capability sugar: `c: CapX` params, no `addr` on cap fields", c8_caps,
           "additive 1.x (spec layer)"),
    "C9": ("compound assignment `x += y` (found by hotspot scan)", c9_compound, "additive 1.x"),
    "C10": ("index sugar `a[i]` for `at(a, i)` (found by hotspot scan)", c10_index,
            "additive 1.x"),
    "C11": ("implicit `deref` on reads (found by hotspot scan)", c11_deref, "additive 1.x"),
}

# The dialect the eval scaffold teaches and desugar.py can undo.
EVAL_DIALECT = ["C4", "C9", "C3", "C5", "C1", "C2"]
# Everything, with the wider variant where there are two.
ALL_DIALECT = ["C4", "C9", "C3b", "C5", "C6", "C1", "C2", "C7m", "C8", "C10", "C11"]
DIALECTS = {"eval": EVAL_DIALECT, "all": ALL_DIALECT}


def apply(src: str, ids: list[str]) -> tuple[str, dict[str, int]]:
    sites = {}
    for cid in ids:
        src, n = CANDIDATES[cid][1](src)
        sites[cid] = n
    return src, sites


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("file", type=Path)
    ap.add_argument("--candidates", nargs="*", default=None, choices=sorted(CANDIDATES))
    ap.add_argument("--dialect", choices=sorted(DIALECTS), default=None)
    args = ap.parse_args(argv)
    ids = args.candidates or DIALECTS[args.dialect or "eval"]
    out, sites = apply(args.file.read_text(), ids)
    sys.stdout.write(out)
    print(f"// sites: {sites}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
